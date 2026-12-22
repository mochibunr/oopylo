//! Home discovery feed.
//!
//! Taste comes from everything the user saved or played (favorites,
//! downloads, playlists, queue, recency-decayed history), but history tracks
//! are never recommended back - they only shape the taste profile, the way a
//! real recommender uses listening history. Related-radio batches expand the
//! top artists, variants collapse into the song they derive from, one card
//! per artist keeps a single act from filling a shelf, and a day seed decides
//! the final order.

use std::collections::HashSet;

use crate::library::{DownloadRecord, HistoryEntry, Playlist};
use crate::track::{normalize_key, TrackItem};

// Source weights for a candidate's own merit (0..1).
const SRC_RELATED: f64 = 1.0;
const SRC_FAVORITE: f64 = 0.6;
const SRC_DOWNLOAD: f64 = 0.55;
const SRC_PLAYLIST: f64 = 0.4;
const SRC_QUEUE: f64 = 0.2;
/// Taste score ceiling: one artist repeated fifty times cannot outrank a
/// favorite by more than this.
const TASTE_CAP: f64 = 6.0;

/// Lowercase alnum title with bracketed groups and trailing qualifiers
/// removed: "Deja Vu (Workout Remix) - Someone" -> "dejavu".
pub fn base_title(title: &str) -> String {
    let mut s = title.to_lowercase();
    loop {
        let before = s.len();
        for (open, close) in [('(', ')'), ('[', ']'), ('{', '}')] {
            if let (Some(i), Some(j)) = (s.find(open), s.rfind(close)) {
                if j > i {
                    s.replace_range(i..=j, " ");
                }
            }
        }
        if s.len() == before {
            break;
        }
    }
    if let Some(i) = s.find(" - ") {
        s.truncate(i);
    }
    if let Some(i) = s.find(" feat") {
        s.truncate(i);
    }
    normalize_key(&s)
}

/// Markers that identify a derivative entry (remix, cover, live version...).
fn has_variant_marker(title: &str) -> bool {
    let l = title.to_lowercase();
    [
        "remix",
        "cover",
        "live",
        "sped up",
        "slowed",
        "nightcore",
        "instrumental",
        "karaoke",
        "workout",
        "version",
        " edit",
        "mashup",
        "8d",
        "reverb",
    ]
    .iter()
    .any(|m| l.contains(m))
}

/// Normalized comma-separated artist parts (multi-artist strings split).
fn artist_parts(t: &TrackItem) -> Vec<String> {
    t.artist
        .split(',')
        .map(normalize_key)
        .filter(|p| !p.is_empty())
        .collect()
}

/// Whether two entries share any artist (normalized containment).
pub fn same_artist(a: &TrackItem, b: &TrackItem) -> bool {
    let (pa, pb) = (artist_parts(a), artist_parts(b));
    pa.iter()
        .any(|x| pb.iter().any(|y| x == y || x.contains(y) || y.contains(x)))
}

/// Whether two entries are versions of the same song rather than different
/// songs that happen to share a title: same base title AND (same artist,
/// close duration, or one title carries a variant marker).
pub fn is_variant_of(a: &TrackItem, b: &TrackItem) -> bool {
    if a.video_id == b.video_id {
        return true;
    }
    let (ta, tb) = (base_title(&a.title), base_title(&b.title));
    if ta.is_empty() || ta != tb {
        return false;
    }
    let close_duration = match (a.duration_secs, b.duration_secs) {
        (Some(x), Some(y)) => x.abs_diff(y) <= 5,
        _ => false,
    };
    same_artist(a, b)
        || close_duration
        || has_variant_marker(&a.title)
        || has_variant_marker(&b.title)
}

/// Artist affinity accumulated from the user's signals.
#[derive(Clone, Debug, Default)]
pub struct Taste {
    artists: std::collections::HashMap<String, f64>,
}

impl Taste {
    fn add(&mut self, t: &TrackItem, weight: f64) {
        for key in artist_parts(t) {
            *self.artists.entry(key).or_default() += weight;
        }
    }

    /// Raw (capped) affinity for an artist string.
    pub fn score(&self, artist: &str) -> f64 {
        artist
            .split(',')
            .map(normalize_key)
            .filter(|p| !p.is_empty())
            .filter_map(|p| self.artists.get(&p).copied())
            .fold(0.0, f64::max)
            .min(TASTE_CAP)
    }

    /// Affinity mapped to 0..1 for scoring.
    fn normalized(&self, artist: &str) -> f64 {
        (self.score(artist) / TASTE_CAP).clamp(0.0, 1.0)
    }

    /// The strongest artists as (normalized key, integer weight), for
    /// consumers outside the feed (Smart Queue ranks radio picks by these).
    pub fn top(&self, n: usize) -> Vec<(String, u32)> {
        let mut v: Vec<(&String, &f64)> = self.artists.iter().collect();
        v.sort_by(|a, b| b.1.partial_cmp(a.1).unwrap_or(std::cmp::Ordering::Equal));
        v.into_iter()
            .take(n)
            .map(|(k, w)| (k.clone(), (w * 10.0).round() as u32))
            .collect()
    }
}

/// Everything the feed may read. Related batches are `(seed, its related
/// tracks)`; the seed supplies the "Because you like ..." shelf title.
pub struct DiscoveryInput<'a> {
    pub favorites: &'a [TrackItem],
    pub queue: &'a [TrackItem],
    pub playlists: &'a [Playlist],
    pub downloads: &'a [DownloadRecord],
    pub history: &'a [HistoryEntry],
    pub related: &'a [(TrackItem, Vec<TrackItem>)],
    pub current_id: Option<&'a str>,
    /// Day seed (optionally xored with a reshuffle nonce).
    pub seed: u64,
    /// 0 = familiar, 1 = adventurous.
    pub variety: f32,
    pub max_cards: usize,
}

impl DiscoveryInput<'_> {
    /// Weighted taste profile. History is recency-decayed: the newest play is
    /// worth the most, older ones fade (never zero, so a long history still
    /// counts).
    pub fn taste(&self) -> Taste {
        let mut t = Taste::default();
        for f in self.favorites {
            t.add(f, 3.0);
        }
        for d in self.downloads {
            t.add(&d.track, 2.0);
        }
        for p in self.playlists {
            for tr in &p.tracks {
                t.add(tr, 1.5);
            }
        }
        for q in self.queue {
            t.add(q, 0.4);
        }
        let n = self.history.len().max(1) as f64;
        for (i, h) in self.history.iter().enumerate() {
            let recency = 1.0 - 0.7 * (i as f64 / n);
            t.add(&h.track, recency);
        }
        t
    }
}

/// One shelf of the Home feed.
#[derive(Clone, Debug, Default)]
pub struct HomeFeed {
    /// Mixed preference picks.
    pub made_for_you: Vec<TrackItem>,
    /// `(artist, tracks)` shelves: "Because you like <artist>".
    pub because: Vec<(String, Vec<TrackItem>)>,
}

/// Deterministic per-track jitter in 0..1 (stable for a given seed).
fn jitter(seed: u64, video_id: &str) -> f64 {
    let mut h = seed ^ 0xcbf2_9ce4_8422_2325;
    for b in video_id.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^= h >> 33;
    (h >> 11) as f64 / (1u64 << 53) as f64
}

/// Representative tracks for related-radio expansion: one per top-taste
/// artist, best artist first, skipping seeds already requested.
pub fn related_seeds(
    input: &DiscoveryInput,
    requested: &HashSet<String>,
    limit: usize,
) -> Vec<TrackItem> {
    let taste = input.taste();
    let mut all: Vec<&TrackItem> = Vec::new();
    all.extend(input.favorites);
    all.extend(input.downloads.iter().map(|d| &d.track));
    for p in input.playlists {
        all.extend(p.tracks.iter());
    }
    all.extend(input.queue);
    all.extend(input.history.iter().map(|h| &h.track));
    // One representative per artist, then rank by taste.
    let mut seen: HashSet<String> = HashSet::new();
    let mut pool: Vec<(&TrackItem, f64)> = all
        .into_iter()
        .filter(|t| !requested.contains(&t.video_id))
        .filter_map(|t| {
            let parts = artist_parts(t);
            if parts.is_empty() || parts.iter().any(|p| seen.contains(p)) {
                return None;
            }
            for p in &parts {
                seen.insert(p.clone());
            }
            Some((t, taste.score(&t.artist)))
        })
        .collect();
    pool.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    pool.into_iter()
        .take(limit)
        .map(|(t, _)| t.clone())
        .collect()
}

/// How many related batches mention each artist. The source exposes no
/// play counts, so an artist recurring across the radio lists of several
/// artists you like is the available popularity/centrality proxy.
pub fn artist_presence(
    batches: &[(TrackItem, Vec<TrackItem>)],
) -> std::collections::HashMap<String, usize> {
    let mut freq: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (_, tracks) in batches {
        let mut seen_here: HashSet<String> = HashSet::new();
        for t in tracks {
            for p in artist_parts(t) {
                if seen_here.insert(p.clone()) {
                    *freq.entry(p).or_insert(0) += 1;
                }
            }
        }
    }
    freq
}

/// Build the Home feed: a mixed "Made For You" shelf plus up to two
/// "Because you like <artist>" shelves from the related batches.
pub fn build_feed(input: &DiscoveryInput) -> HomeFeed {
    let taste = input.taste();
    let presence = artist_presence(input.related);
    let popularity = |artist: &str| -> f64 {
        let best = artist
            .split(',')
            .map(normalize_key)
            .filter(|p| !p.is_empty())
            .map(|p| presence.get(&p).copied().unwrap_or(0))
            .max()
            .unwrap_or(0);
        (best.min(3) as f64) / 3.0
    };
    let played: HashSet<&str> = input
        .history
        .iter()
        .map(|h| h.track.video_id.as_str())
        .collect();
    let saved = |id: &str| {
        input.favorites.iter().any(|t| t.video_id == id)
            || input.downloads.iter().any(|d| d.video_id() == id)
    };

    // ---- Candidates with a preference-shaped score ----
    let mut cands: Vec<(TrackItem, f64)> = Vec::new();
    let push = |t: &TrackItem, source: f64, cands: &mut Vec<(TrackItem, f64)>| {
        if input.current_id == Some(t.video_id.as_str()) {
            return;
        }
        // Already played: keep it out of recommendations unless it is an
        // explicit save (favorites/downloads stay reachable).
        if played.contains(t.video_id.as_str()) && !saved(&t.video_id) {
            return;
        }
        let base =
            0.55 * taste.normalized(&t.artist) + 0.30 * source + 0.15 * popularity(&t.artist);
        // Seeded jitter rotates the feed daily; variety widens it.
        let amp = 0.15 + 0.5 * input.variety.clamp(0.0, 1.0) as f64;
        let score = base * (1.0 - amp + 2.0 * amp * jitter(input.seed, &t.video_id));
        if let Some(e) = cands.iter_mut().find(|(x, _)| x.video_id == t.video_id) {
            e.1 = e.1.max(score);
        } else {
            cands.push((t.clone(), score));
        }
    };
    for f in input.favorites {
        push(f, SRC_FAVORITE, &mut cands);
    }
    for d in input.downloads {
        push(&d.track, SRC_DOWNLOAD, &mut cands);
    }
    for p in input.playlists {
        for t in &p.tracks {
            push(t, SRC_PLAYLIST, &mut cands);
        }
    }
    for q in input.queue {
        push(q, SRC_QUEUE, &mut cands);
    }
    for (_, tracks) in input.related {
        for t in tracks {
            push(t, SRC_RELATED, &mut cands);
        }
    }

    // ---- Collapse variants and one card per artist ----
    cands.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.video_id.cmp(&b.0.video_id))
    });
    let mut kept: Vec<(TrackItem, f64)> = Vec::new();
    for (t, s) in cands {
        if kept
            .iter()
            .any(|(k, _)| crate::track::same_song(k, &t) || is_variant_of(k, &t))
        {
            continue;
        }
        if kept.iter().any(|(k, _)| same_artist(k, &t)) {
            continue;
        }
        kept.push((t, s));
    }
    let made_for_you: Vec<TrackItem> = kept
        .into_iter()
        .take(input.max_cards)
        .map(|(t, _)| t)
        .collect();

    // ---- "Because you like X" shelves, most relevant artist first ----
    let mut batches: Vec<&(TrackItem, Vec<TrackItem>)> = input.related.iter().collect();
    batches.sort_by(|a, b| {
        taste
            .score(&b.0.artist)
            .partial_cmp(&taste.score(&a.0.artist))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut because: Vec<(String, Vec<TrackItem>)> = Vec::new();
    for (seed, tracks) in batches {
        if because.len() >= 2 || tracks.is_empty() {
            continue;
        }
        if because.iter().any(|(a, _)| a == &seed.artist) {
            continue;
        }
        let mut shelf: Vec<TrackItem> = Vec::new();
        for t in tracks {
            if shelf.len() >= input.max_cards {
                break;
            }
            let already = made_for_you
                .iter()
                .chain(because.iter().flat_map(|(_, v)| v.iter()))
                .any(|x| {
                    x.video_id == t.video_id || crate::track::same_song(x, t) || is_variant_of(x, t)
                });
            if already || shelf.iter().any(|x| same_artist(x, t)) {
                continue;
            }
            shelf.push(t.clone());
        }
        if !shelf.is_empty() {
            because.push((seed.artist.clone(), shelf));
        }
    }

    HomeFeed {
        made_for_you,
        because,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(id: &str, title: &str, artist: &str, dur: Option<u32>) -> TrackItem {
        TrackItem {
            video_id: id.to_string(),
            title: title.to_string(),
            artist: artist.to_string(),
            album: None,
            album_id: None,
            artist_id: None,
            duration: None,
            duration_secs: dur,
            artwork: None,
        }
    }

    fn hist(t: TrackItem) -> HistoryEntry {
        HistoryEntry {
            track: t,
            played_at: 1,
        }
    }

    fn input<'a>(
        favorites: &'a [TrackItem],
        queue: &'a [TrackItem],
        history: &'a [HistoryEntry],
        related: &'a [(TrackItem, Vec<TrackItem>)],
    ) -> DiscoveryInput<'a> {
        DiscoveryInput {
            favorites,
            queue,
            playlists: &[],
            downloads: &[],
            history,
            related,
            current_id: None,
            seed: 42,
            variety: 0.4,
            max_cards: 6,
        }
    }

    #[test]
    fn base_title_strips_variants() {
        assert_eq!(base_title("Deja Vu"), "dejavu");
        assert_eq!(base_title("Deja Vu (Workout Remix)"), "dejavu");
        assert_eq!(base_title("Deja Vu - Olivia Rodrigo"), "dejavu");
        assert_eq!(base_title("Deja Vu [Live] feat. Someone"), "dejavu");
        assert_ne!(base_title("Deja Vu"), base_title("Blank Space"));
    }

    #[test]
    fn variants_collapse_into_the_saved_original() {
        let original = mk("orig", "Deja Vu", "Olivia Rodrigo", Some(202));
        let remix = mk(
            "remix",
            "Deja Vu (Workout Remix)",
            "Workout Crew",
            Some(240),
        );
        let favorites = vec![original];
        let related = vec![(mk("seed", "Some Song", "Someone", None), vec![remix])];
        let feed = build_feed(&input(&favorites, &[], &[], &related));
        assert!(feed.made_for_you.iter().any(|t| t.video_id == "orig"));
        assert!(!feed.made_for_you.iter().any(|t| t.video_id == "remix"));
    }

    #[test]
    fn one_card_per_artist() {
        let queue: Vec<TrackItem> = (0..8)
            .map(|i| {
                mk(
                    &format!("r{i}"),
                    &format!("Hardstyle Anthem {i}"),
                    "Rexanthony",
                    None,
                )
            })
            .collect();
        let feed = build_feed(&input(&[], &queue, &[], &[]));
        assert_eq!(
            feed.made_for_you
                .iter()
                .filter(|t| t.artist == "Rexanthony")
                .count(),
            1,
            "a single artist must not fill the shelf"
        );
        assert!(same_artist(&queue[0], &queue[3]));
        assert!(!same_artist(
            &queue[0],
            &mk("o", "Wonderwall", "Oasis", None)
        ));
    }

    #[test]
    fn played_tracks_are_not_recommended_back() {
        let played = mk("p1", "Played Song", "Artist A", None);
        let history = vec![hist(played.clone())];
        let queue = vec![played.clone(), mk("q1", "Queued Song", "Artist A", None)];
        let feed = build_feed(&input(&[], &queue, &history, &[]));
        assert!(
            !feed.made_for_you.iter().any(|t| t.video_id == "p1"),
            "history shapes taste but is not echoed back"
        );
        // Same artist as the played track is still allowed (different song).
        assert!(feed.made_for_you.iter().any(|t| t.video_id == "q1"));
        // A favorite that was played stays reachable.
        let favorites = vec![played];
        let feed = build_feed(&input(&favorites, &[], &history, &[]));
        assert!(feed.made_for_you.iter().any(|t| t.video_id == "p1"));
    }

    #[test]
    fn because_shelf_uses_related_batch_and_seed_artist() {
        let seed = mk("seed", "Wonderwall", "Oasis", None);
        let related = vec![(
            seed.clone(),
            vec![
                mk("r1", "Don't Look Back In Anger", "Oasis", None),
                mk("r2", "Mr. Brightside", "The Killers", None),
                mk("r3", "Some Other Oasis Song", "Oasis", None),
            ],
        )];
        let favorites = vec![seed];
        let feed = build_feed(&input(&favorites, &[], &[], &related));
        assert_eq!(feed.because.len(), 1);
        assert_eq!(feed.because[0].0, "Oasis");
        // One per artist inside the shelf.
        assert_eq!(
            feed.because[0]
                .1
                .iter()
                .filter(|t| t.artist == "Oasis")
                .count(),
            1
        );
    }

    #[test]
    fn cross_batch_artists_gain_presence() {
        let batches = vec![
            (
                mk("s1", "X", "Seed One", None),
                vec![mk("a1", "A", "Shared Artist", None)],
            ),
            (
                mk("s2", "Y", "Seed Two", None),
                vec![
                    mk("a2", "B", "Shared Artist", None),
                    mk("c1", "C", "Solo Artist", None),
                ],
            ),
        ];
        let p = artist_presence(&batches);
        assert_eq!(p.get("sharedartist"), Some(&2));
        assert_eq!(p.get("soloartist"), Some(&1));
    }

    #[test]
    fn related_seeds_prefer_top_taste_artists() {
        let favorites = vec![mk("f1", "Song", "Favorite Artist", None)];
        let queue = vec![mk("q1", "Other", "Queued Artist", None)];
        let input = input(&favorites, &queue, &[], &[]);
        let seeds = related_seeds(&input, &HashSet::new(), 2);
        assert_eq!(seeds[0].artist, "Favorite Artist");
        let mut requested = HashSet::new();
        requested.insert("f1".to_string());
        let seeds = related_seeds(&input, &requested, 2);
        assert!(!seeds.iter().any(|t| t.video_id == "f1"));
    }

    #[test]
    fn feed_is_deterministic_per_seed() {
        let queue: Vec<TrackItem> = (0..20)
            .map(|i| {
                mk(
                    &format!("t{i}"),
                    &format!("Song {i}"),
                    &format!("Artist {}", i % 7),
                    None,
                )
            })
            .collect();
        let a = build_feed(&input(&[], &queue, &[], &[]));
        let b = build_feed(&input(&[], &queue, &[], &[]));
        assert_eq!(
            a.made_for_you
                .iter()
                .map(|t| &t.video_id)
                .collect::<Vec<_>>(),
            b.made_for_you
                .iter()
                .map(|t| &t.video_id)
                .collect::<Vec<_>>()
        );
    }
}
