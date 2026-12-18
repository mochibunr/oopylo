use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::track::TrackItem;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Playlist {
    pub name: String,
    #[serde(default)]
    pub tracks: Vec<TrackItem>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub track: TrackItem,
    pub played_at: i64,
}

/// A downloaded track: audio file + optional lyrics file, stored by
/// file name inside the downloads directory.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DownloadRecord {
    pub track: TrackItem,
    pub file_name: String,
    #[serde(default)]
    pub lyrics_file_name: Option<String>,
    #[serde(default)]
    pub size_bytes: u64,
}

impl DownloadRecord {
    pub fn video_id(&self) -> &str {
        &self.track.video_id
    }
}

fn default_volume() -> f32 {
    0.7
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Library {
    #[serde(default)]
    pub queue: Vec<TrackItem>,
    #[serde(default)]
    pub favorites: Vec<TrackItem>,
    #[serde(default)]
    pub history: Vec<HistoryEntry>,
    #[serde(default)]
    pub playlists: Vec<Playlist>,
    #[serde(default = "default_volume")]
    pub volume: f32,
    /// Repeat-one.
    #[serde(default)]
    pub repeat: bool,
    /// Repeat-all (wrap queue at the end). Mutually exclusive with `repeat`
    /// by UI construction (one cycle button: off -> all -> one -> off).
    #[serde(default)]
    pub repeat_all: bool,
    #[serde(default)]
    pub shuffle: bool,
    #[serde(default)]
    pub lyrics_offset: f32,
    /// Most-recent-first submitted search queries (max 8, deduped).
    #[serde(default)]
    pub recent_searches: Vec<String>,
    #[serde(default)]
    pub downloads: Vec<DownloadRecord>,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            queue: Vec::new(),
            favorites: Vec::new(),
            history: Vec::new(),
            playlists: Vec::new(),
            volume: default_volume(),
            repeat: false,
            repeat_all: false,
            shuffle: false,
            lyrics_offset: 0.0,
            recent_searches: Vec::new(),
            downloads: Vec::new(),
        }
    }
}

impl Library {
    pub fn load(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        match serde_json::from_str(&text) {
            Ok(lib) => lib,
            Err(_) => {
                // Damaged file: preserve it as .bak before any later save
                // can overwrite it, then start from an empty library.
                let bak = path.with_extension("json.bak");
                let _ = std::fs::copy(path, &bak);
                Self::default()
            }
        }
    }

    /// Atomic-ish save: back up the current file to .bak, write temp file
    /// in the same directory, then rename over the original.
    pub fn save(&self, path: &Path) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let Ok(text) = serde_json::to_string_pretty(self) else {
            return;
        };
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            if path.exists() {
                let bak = path.with_extension("json.bak");
                let _ = std::fs::copy(path, &bak);
            }
            let _ = std::fs::rename(&tmp, path);
        }
    }

    pub fn toggle_favorite(&mut self, track: &TrackItem) {
        if let Some(pos) = self
            .favorites
            .iter()
            .position(|t| t.video_id == track.video_id)
        {
            self.favorites.remove(pos);
        } else {
            self.favorites.push(track.clone());
        }
    }

    pub fn record_history(&mut self, track: &TrackItem, played_at: i64) {
        self.history.retain(|h| h.track.video_id != track.video_id);
        self.history.insert(
            0,
            HistoryEntry {
                track: track.clone(),
                played_at,
            },
        );
        self.history.truncate(200);
    }

    /// Append unless the track (by video ID or as the same song) is already
    /// queued. Returns false when it was a duplicate and nothing changed.
    pub fn add_to_queue(&mut self, track: &TrackItem) -> bool {
        if self.queue.iter().any(|t| crate::track::same_song(t, track)) {
            return false;
        }
        self.queue.push(track.clone());
        true
    }

    /// Insert after queue position `after_pos` (None = front of queue).
    /// Position-based, not ID-based: duplicates must not confuse it.
    /// Returns false when the track is already queued (deduped).
    pub fn play_next(&mut self, track: &TrackItem, after_pos: Option<usize>) -> bool {
        if self.queue.iter().any(|t| crate::track::same_song(t, track)) {
            return false;
        }
        let idx = after_pos.map(|i| i + 1).unwrap_or(0);
        let idx = idx.min(self.queue.len());
        self.queue.insert(idx, track.clone());
        true
    }

    pub fn push_recent_search(&mut self, query: &str) {
        let q = query.trim();
        if q.is_empty() {
            return;
        }
        self.recent_searches.retain(|r| !r.eq_ignore_ascii_case(q));
        self.recent_searches.insert(0, q.to_string());
        self.recent_searches.truncate(8);
    }

    /// Recent searches matching `query` (empty query = all recents).
    /// Prefix matches rank before substring matches.
    pub fn search_suggestions(&self, query: &str, max: usize) -> Vec<String> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return self.recent_searches.iter().take(max).cloned().collect();
        }
        let mut prefix: Vec<String> = Vec::new();
        let mut contains: Vec<String> = Vec::new();
        for r in &self.recent_searches {
            let lower = r.to_lowercase();
            if lower.starts_with(&q) {
                prefix.push(r.clone());
            } else if lower.contains(&q) {
                contains.push(r.clone());
            }
        }
        prefix.extend(contains);
        prefix.truncate(max);
        prefix
    }

    pub fn queue_index_of(&self, video_id: &str) -> Option<usize> {
        self.queue.iter().position(|t| t.video_id == video_id)
    }

    pub fn download_of(&self, video_id: &str) -> Option<&DownloadRecord> {
        self.downloads.iter().find(|r| r.video_id() == video_id)
    }

    pub fn is_downloaded(&self, video_id: &str) -> bool {
        self.download_of(video_id).is_some()
    }

    /// Insert or replace the record for a track (deduped by video ID).
    pub fn upsert_download(&mut self, record: DownloadRecord) {
        if let Some(existing) = self
            .downloads
            .iter_mut()
            .find(|r| r.video_id() == record.video_id())
        {
            *existing = record;
        } else {
            self.downloads.push(record);
        }
    }

    pub fn remove_download(&mut self, video_id: &str) -> Option<DownloadRecord> {
        let pos = self
            .downloads
            .iter()
            .position(|r| r.video_id() == video_id)?;
        Some(self.downloads.remove(pos))
    }
}

/// Content-based Home picks: score every known track by affinity
/// (favorites, recent plays, playlists, downloads, queue), add a
/// deterministic per-day exploration jitter, and take the best `limit`.
/// Local data only - no network, no scraping.
#[allow(clippy::too_many_arguments)]
pub fn home_picks(
    history: &[HistoryEntry],
    favorites: &[TrackItem],
    queue: &[TrackItem],
    playlists: &[Playlist],
    downloads: &[DownloadRecord],
    exclude_video_id: Option<&str>,
    seed: u64,
    limit: usize,
) -> Vec<TrackItem> {
    let mut scored: Vec<(TrackItem, f64)> = Vec::new();
    let add = |t: &TrackItem, score: f64, scored: &mut Vec<(TrackItem, f64)>| {
        if Some(t.video_id.as_str()) == exclude_video_id {
            return;
        }
        if let Some(existing) = scored
            .iter_mut()
            .find(|(x, _)| crate::track::same_song(x, t))
        {
            existing.1 += score;
        } else {
            scored.push((t.clone(), score));
        }
    };
    for (i, h) in history.iter().enumerate() {
        // Recency: the newest play is worth the most, fading with age.
        let recency = (3.0 - i as f64 * 0.08).max(0.4);
        add(&h.track, recency, &mut scored);
    }
    for t in favorites {
        add(t, 4.0, &mut scored);
    }
    for pl in playlists {
        for t in &pl.tracks {
            add(t, 1.2, &mut scored);
        }
    }
    for d in downloads {
        add(&d.track, 1.5, &mut scored);
    }
    for t in queue {
        add(t, 0.6, &mut scored);
    }
    // Exploration: deterministic jitter seeded per day, so the list
    // rotates daily without reshuffling on every frame.
    let mut rng = seed | 1;
    for (_, s) in scored.iter_mut() {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        *s += (rng % 1000) as f64 / 1000.0 * 1.8;
    }
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scored.into_iter().take(limit).map(|(t, _)| t).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::TrackItem;

    fn sample() -> TrackItem {
        TrackItem {
            video_id: "abc123".to_string(),
            title: "Wonderwall".to_string(),
            artist: "Oasis".to_string(),
            album: Some("(What's the Story) Morning Glory?".to_string()),
            duration: Some("4:19".to_string()),
            duration_secs: Some(259),
            artwork: Some("https://example.com/art.jpg".to_string()),
        }
    }

    #[test]
    fn json_roundtrip_and_ops() {
        let mut lib = Library::default();
        assert_eq!(lib.volume, 0.7);
        lib.add_to_queue(&sample());
        lib.toggle_favorite(&sample());
        assert_eq!(lib.favorites.len(), 1);
        lib.toggle_favorite(&sample());
        assert!(lib.favorites.is_empty());
        lib.record_history(&sample(), 42);
        lib.record_history(&sample(), 99);
        assert_eq!(lib.history.len(), 1);
        assert_eq!(lib.history[0].played_at, 99);
        // Dedupe: the same video ID never enters the queue twice.
        assert!(!lib.play_next(&sample(), None));
        assert!(!lib.add_to_queue(&sample()));
        assert_eq!(lib.queue.len(), 1);
        let mut other = sample();
        other.video_id = "def456".to_string();
        other.title = "Don't Look Back in Anger".to_string();
        other.duration_secs = Some(276);
        assert!(lib.play_next(&other, None));
        assert_eq!(lib.queue.len(), 2);
        // A re-upload of the same song under a different video ID is
        // deduped too (normalized title+artist, duration within 2 s).
        let mut dup = sample();
        dup.video_id = "ghi789".to_string();
        dup.duration_secs = Some(260);
        assert!(!lib.add_to_queue(&dup), "same song, different video ID");
        // play_next with after_pos=None inserts at the front.
        assert_eq!(lib.queue_index_of("def456"), Some(0));
        assert_eq!(lib.queue_index_of("abc123"), Some(1));
        // Recent searches: deduped (case-insensitive), most recent first.
        lib.push_recent_search("Oasis");
        lib.push_recent_search("radiohead");
        lib.push_recent_search("oasis");
        assert_eq!(lib.recent_searches, vec!["oasis", "radiohead"]);
        assert_eq!(lib.search_suggestions("", 5), vec!["oasis", "radiohead"]);
        assert_eq!(lib.search_suggestions("rad", 5), vec!["radiohead"]);
        assert_eq!(lib.search_suggestions("ADI", 5), vec!["radiohead"]);
        // Downloads: upsert dedupes by video ID, remove returns the record.
        lib.upsert_download(DownloadRecord {
            track: sample(),
            file_name: "abc123.mp4".to_string(),
            lyrics_file_name: Some("abc123.lrc".to_string()),
            size_bytes: 12345,
        });
        lib.upsert_download(DownloadRecord {
            track: sample(),
            file_name: "abc123.mp4".to_string(),
            lyrics_file_name: None,
            size_bytes: 999,
        });
        assert_eq!(lib.downloads.len(), 1);
        assert_eq!(lib.download_of("abc123").unwrap().size_bytes, 999);
        assert!(lib.is_downloaded("abc123"));
        let removed = lib.remove_download("abc123").unwrap();
        assert_eq!(removed.file_name, "abc123.mp4");
        assert!(!lib.is_downloaded("abc123"));
        assert!(lib.remove_download("abc123").is_none());

        lib.upsert_download(DownloadRecord {
            track: sample(),
            file_name: "abc123.mp4".to_string(),
            lyrics_file_name: Some("abc123.lrc".to_string()),
            size_bytes: 12345,
        });
        let path =
            std::env::temp_dir().join(format!("oopylo-library-test-{}.json", std::process::id()));
        lib.save(&path);
        let loaded = Library::load(&path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(loaded.downloads.len(), 1);
        assert_eq!(loaded.queue.len(), 2);
        assert_eq!(loaded.history.len(), 1);
        assert_eq!(loaded.queue[0].title, "Don't Look Back in Anger");
        assert!(loaded.queue.iter().any(|t| t.title == "Wonderwall"));
    }

    #[test]
    fn home_picks_score_dedupe_exclude_and_limit() {
        let mk = |id: &str, title: &str| TrackItem {
            video_id: id.to_string(),
            title: title.to_string(),
            artist: "A".to_string(),
            album: None,
            duration: None,
            duration_secs: None,
            artwork: None,
        };
        let hist = vec![
            HistoryEntry {
                track: mk("h1", "Recent one"),
                played_at: 30,
            },
            HistoryEntry {
                track: mk("h2", "Recent two"),
                played_at: 20,
            },
        ];
        let favs = vec![mk("f1", "Fav one"), mk("h1", "Recent one")];
        let queue = vec![mk("q1", "Queued")];
        let playlists = vec![Playlist {
            name: "P".into(),
            tracks: vec![mk("p1", "From playlist")],
        }];
        let downloads = vec![DownloadRecord {
            track: mk("d1", "Downloaded"),
            file_name: "d1.mp4".into(),
            lyrics_file_name: None,
            size_bytes: 1,
        }];
        let picks = home_picks(
            &hist,
            &favs,
            &queue,
            &playlists,
            &downloads,
            Some("h2"),
            42,
            10,
        );
        let ids: Vec<&str> = picks.iter().map(|t| t.video_id.as_str()).collect();
        assert!(!ids.contains(&"h2"), "current track excluded");
        assert_eq!(
            ids.iter().filter(|id| **id == "h1").count(),
            1,
            "deduped across sources"
        );
        for expected in ["f1", "q1", "p1", "d1"] {
            assert!(ids.contains(&expected), "{expected} missing: {ids:?}");
        }
        // A favorite (4.0) outranks a merely queued track (0.6).
        let pos = |id: &str| ids.iter().position(|x| *x == id).unwrap();
        assert!(pos("f1") < pos("q1"));
        // Deterministic for a seed.
        let again = home_picks(
            &hist,
            &favs,
            &queue,
            &playlists,
            &downloads,
            Some("h2"),
            42,
            10,
        );
        assert_eq!(
            again.iter().map(|t| &t.video_id).collect::<Vec<_>>(),
            picks.iter().map(|t| &t.video_id).collect::<Vec<_>>()
        );
        // Limit and empty input.
        assert_eq!(
            home_picks(&hist, &favs, &queue, &playlists, &downloads, None, 7, 2).len(),
            2
        );
        assert!(home_picks(&[], &[], &[], &[], &[], None, 1, 5).is_empty());
    }

    #[test]
    fn corrupt_file_is_backed_up_not_wiped() {
        let path = std::env::temp_dir().join(format!(
            "oopylo-library-corrupt-{}.json",
            std::process::id()
        ));
        std::fs::write(&path, "{not json").unwrap();
        let loaded = Library::load(&path);
        assert!(loaded.queue.is_empty());
        let bak = path.with_extension("json.bak");
        let backed_up = std::fs::read_to_string(&bak).unwrap_or_default();
        assert_eq!(
            backed_up, "{not json",
            "corrupt file must be preserved in .bak"
        );
        // A later save must not destroy the backup either.
        loaded.save(&path);
        let bak_after = std::fs::read_to_string(&bak).unwrap_or_default();
        assert_eq!(bak_after, "{not json");
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&bak);
    }
}
