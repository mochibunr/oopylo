use std::path::{Path, PathBuf};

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

/// A user-chosen sibling source: when `from_id` plays, use `to` instead
/// (PLAN.md section 7 rule 3). Persisted so the choice survives restarts.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TrackOverride {
    pub from_id: String,
    pub to: TrackItem,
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
    /// User sibling overrides (original id -> chosen source track).
    #[serde(default)]
    pub overrides: Vec<TrackOverride>,
    /// First index of the autoplay/radio section, or None if every entry is
    /// user-owned. Explicit Play next / Add to queue always land before this
    /// boundary (YouTube Music queue model).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub autoplay_from: Option<usize>,
}

/// Aggregated local listening statistics derived from history.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListeningStats {
    pub total_plays: usize,
    pub total_secs: u64,
    pub unique_songs: usize,
    pub top_artist: Option<(String, usize)>,
}

impl Playlist {
    /// Export this playlist as a standard UTF-8 `.m3u8` playlist file.
    pub fn to_m3u8(&self) -> String {
        let mut out = String::from("#EXTM3U\n");
        out.push_str(&format!("#PLAYLIST:{}\n", self.name));
        for t in &self.tracks {
            let secs = t.duration_secs.map(|s| s as i64).unwrap_or(-1);
            out.push_str(&format!("#EXTINF:{},{} - {}\n", secs, t.artist, t.title));
            out.push_str(&format!("https://www.youtube.com/watch?v={}\n", t.video_id));
        }
        out
    }

    /// Parse a UTF-8 `.m3u8`/`.m3u` playlist back into tracks. YouTube
    /// watch URLs carry the video id; EXTINF lines carry artist, title and
    /// duration. Lines without a video id are skipped.
    pub fn from_m3u8(text: &str, fallback_name: &str) -> Playlist {
        let mut name = fallback_name.to_string();
        let mut tracks: Vec<TrackItem> = Vec::new();
        let mut pending: Option<(Option<u32>, String, String)> = None;
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            if let Some(rest) = line.strip_prefix("#PLAYLIST:") {
                let n = rest.trim();
                if !n.is_empty() {
                    name = n.to_string();
                }
            } else if let Some(inf) = line.strip_prefix("#EXTINF:") {
                let body = &inf[..inf.len().min(256)];
                let (secs_s, label) = match body.split_once(',') {
                    Some((s, l)) => (s, l),
                    None => (body, ""),
                };
                let secs = secs_s.trim().parse::<u32>().ok();
                let (artist, title) = match label.split_once(" - ") {
                    Some((a, t)) => (a.trim().to_string(), t.trim().to_string()),
                    None => (String::new(), label.trim().to_string()),
                };
                pending = Some((secs, artist, title));
            } else if line.starts_with('#') {
                continue;
            } else {
                let vid = line.split('?').nth(1).and_then(|q| {
                    q.split('&')
                        .find_map(|kv| kv.strip_prefix("v=").map(|v| v.to_string()))
                });
                if let Some(id) = vid {
                    let (secs, artist, title) =
                        pending
                            .take()
                            .unwrap_or((None, String::new(), String::new()));
                    tracks.push(TrackItem {
                        video_id: id,
                        title,
                        artist,
                        album: None,
                        album_id: None,
                        artist_id: None,
                        duration: None,
                        duration_secs: secs,
                        artwork: None,
                    });
                } else {
                    pending = None;
                }
            }
        }
        Playlist { name, tracks }
    }
}

/// Move a damaged file aside under a unique `*.corrupt-<stamp>.json`
/// name so no later save can overwrite it. Returns the new path. Shared
/// by the library and settings stores (both had the `.bak` overwrite).
pub(crate) fn preserve_corrupt(path: &Path) -> Option<PathBuf> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut target = path.with_extension(format!("corrupt-{stamp}.json"));
    let mut n = 1;
    while target.exists() {
        target = path.with_extension(format!("corrupt-{stamp}-{n}.json"));
        n += 1;
    }
    std::fs::rename(path, &target).ok().map(|_| target)
}

/// Load a JSON store, trying its last good save when the primary file is
/// missing, unreadable, or damaged. A damaged primary is kept under a unique
/// name before recovery so a later save cannot overwrite it.
pub(crate) fn load_json_with_backup<T>(
    path: &Path,
    label: &str,
    fallback: &str,
) -> (T, Option<String>)
where
    T: serde::de::DeserializeOwned + Default,
{
    let mut notice = None;
    match std::fs::read(path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(value) => return (value, None),
            Err(_) => {
                let mut damaged = format!("{label} file was damaged");
                if let Some(corrupt) = preserve_corrupt(path) {
                    damaged.push_str(&format!("; saved as {}", corrupt.display()));
                }
                notice = Some(damaged);
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => notice = Some(format!("Could not read {label} file: {error}")),
    }

    let backup = path.with_extension("json.bak");
    match std::fs::read(&backup) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(value) => {
                let prefix = notice.unwrap_or_else(|| format!("{label} file was missing"));
                (value, Some(format!("{prefix}; restored from the backup")))
            }
            Err(_) => {
                let prefix = notice.unwrap_or_else(|| format!("{label} backup was damaged"));
                (
                    T::default(),
                    Some(format!("{prefix}; backup file was damaged; {fallback}")),
                )
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            (T::default(), notice.map(|n| format!("{n}; {fallback}")))
        }
        Err(error) => {
            let prefix = notice.unwrap_or_else(|| format!("{label} file was missing"));
            (
                T::default(),
                Some(format!(
                    "{prefix}; could not read backup: {error}; {fallback}"
                )),
            )
        }
    }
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
            overrides: Vec::new(),
            autoplay_from: None,
        }
    }
}

/// Case-insensitive substring test without allocating: ASCII needles scan
/// windows with per-byte ASCII folding; anything else falls back to a
/// lowercased copy. `needle` must already be lowercase.
fn contains_fold(hay: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    if !needle.is_ascii() {
        return hay.to_lowercase().contains(needle);
    }
    let h = hay.as_bytes();
    let n = needle.as_bytes();
    if h.len() < n.len() {
        return false;
    }
    for i in 0..=h.len() - n.len() {
        if h[i..i + n.len()]
            .iter()
            .zip(n)
            .all(|(a, b)| a.to_ascii_lowercase() == *b)
        {
            return true;
        }
    }
    false
}

impl Library {
    /// Load the library. Returns it plus a human-readable notice when a
    /// damaged file was preserved and/or a backup was restored.
    ///
    /// A damaged file is moved to `library.corrupt-<stamp>.json` (a
    /// unique name that later saves can never overwrite), then the last
    /// good `.bak` is tried before falling back to an empty library. The
    /// backup is also tried if the primary file is missing or unreadable.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        load_json_with_backup(path, "Library", "starting empty")
    }

    /// Atomic-ish save: back up the current file to .bak, write temp file
    /// in the same directory, then rename over the original. Errors are
    /// returned so the caller can surface them instead of losing data
    /// silently.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
        let text =
            serde_json::to_string_pretty(self).map_err(|e| format!("serialize library: {e}"))?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| format!("write {}: {e}", tmp.display()))?;
        if path.exists() {
            let bak = path.with_extension("json.bak");
            std::fs::copy(path, &bak).map_err(|e| format!("back up {}: {e}", bak.display()))?;
        }
        std::fs::rename(&tmp, path).map_err(|e| format!("replace {}: {e}", path.display()))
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

    /// Instant local search matches for live search: case-insensitive
    /// substring on title/artist over favorites, queue, history, and
    /// playlist tracks, deduped by video ID in that source order.
    /// Pure and cheap (a few hundred tracks); empty query matches nothing.
    pub fn local_matches(&self, query: &str) -> Vec<TrackItem> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        let mut out: Vec<TrackItem> = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut consider = |t: &TrackItem, out: &mut Vec<TrackItem>| {
            if out.len() >= 12 || seen.contains(&t.video_id) {
                return;
            }
            // Allocation-free for ASCII needles (the common case): the
            // old code built a lowercased "title artist" String per track
            // on EVERY keystroke.
            if contains_fold(&t.title, &q) || contains_fold(&t.artist, &q) {
                seen.insert(t.video_id.clone());
                out.push(t.clone());
            }
        };
        for t in &self.favorites {
            consider(t, &mut out);
        }
        for t in &self.queue {
            consider(t, &mut out);
        }
        for h in &self.history {
            consider(&h.track, &mut out);
        }
        for p in &self.playlists {
            for t in &p.tracks {
                consider(t, &mut out);
            }
        }
        out
    }

    /// Append to the user section (before autoplay). False if already queued.
    pub fn add_to_queue(&mut self, track: &TrackItem) -> bool {
        let mut q = crate::queue::Queue {
            items: std::mem::take(&mut self.queue),
            index: None,
            rec_start: self.autoplay_from,
            ..crate::queue::Queue::new()
        };
        if let Some(rs) = self.autoplay_from {
            for t in q.items.iter().skip(rs) {
                q.generated.insert(t.video_id.clone());
            }
        }
        if q.items.iter().any(|t| crate::track::same_song(t, track)) {
            self.queue = q.items;
            return false;
        }
        q.insert(track.clone(), false, true);
        self.autoplay_from = q.rec_start;
        self.queue = q.items;
        true
    }

    /// Play next: insert after current (EchoMusic pin). Returns final index.
    pub fn play_next(&mut self, track: &TrackItem, after_pos: Option<usize>) -> Option<usize> {
        let mut q = crate::queue::Queue {
            items: std::mem::take(&mut self.queue),
            index: after_pos,
            rec_start: self.autoplay_from,
            ..crate::queue::Queue::new()
        };
        if let Some(rs) = self.autoplay_from {
            for t in q.items.iter().skip(rs) {
                q.generated.insert(t.video_id.clone());
            }
        }
        // Move an already-queued copy of the song instead of duplicating it
        // (YouTube Music / Spotify behavior).
        if let Some(existing) = q
            .items
            .iter()
            .position(|t| crate::track::same_song(t, track))
        {
            if !q.remove_at(existing) {
                // The same song is the current track; nothing to move.
                self.autoplay_from = q.rec_start;
                self.queue = q.items;
                return Some(existing);
            }
        }
        let pos = q.insert(track.clone(), true, true);
        self.autoplay_from = q.rec_start;
        self.queue = q.items;
        Some(pos)
    }

    /// Replace the queue (playlist/album/play-now). Clears autoplay.
    pub fn replace_queue(&mut self, tracks: Vec<TrackItem>, start: usize) -> usize {
        if tracks.is_empty() {
            self.queue.clear();
            self.autoplay_from = None;
            return 0;
        }
        let start = start.min(tracks.len() - 1);
        let item = tracks[start].clone();
        let mut q = crate::queue::Queue::new();
        q.replace(&item, tracks, start, "");
        self.autoplay_from = None;
        let idx = q.index.unwrap_or(0);
        self.queue = q.items;
        idx
    }

    /// Drop the radio/autoplay tail only.
    pub fn clear_autoplay(&mut self) {
        if let Some(af) = self.autoplay_from {
            if af < self.queue.len() {
                self.queue.truncate(af);
            }
            self.autoplay_from = None;
        }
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

    #[cfg(test)]
    pub fn queue_index_of(&self, video_id: &str) -> Option<usize> {
        self.queue.iter().position(|t| t.video_id == video_id)
    }

    pub fn download_of(&self, video_id: &str) -> Option<&DownloadRecord> {
        self.downloads.iter().find(|r| r.video_id() == video_id)
    }

    pub fn is_downloaded(&self, video_id: &str) -> bool {
        self.download_of(video_id).is_some()
    }

    /// Compute local listening stats from history.
    pub fn listening_stats(&self) -> ListeningStats {
        let mut unique = std::collections::HashSet::new();
        let mut artist_counts: std::collections::HashMap<&str, usize> =
            std::collections::HashMap::new();
        let mut total_secs: u64 = 0;
        for h in &self.history {
            unique.insert(h.track.video_id.as_str());
            total_secs += h.track.duration_secs.unwrap_or(0) as u64;
            let artist = h.track.artist.trim();
            if !artist.is_empty() {
                *artist_counts.entry(artist).or_insert(0) += 1;
            }
        }
        let top_artist = artist_counts
            .into_iter()
            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0)))
            .map(|(name, count)| (name.to_string(), count));
        ListeningStats {
            total_plays: self.history.len(),
            total_secs,
            unique_songs: unique.len(),
            top_artist,
        }
    }

    /// Shuffle upcoming queue tracks starting at `start` in place (leaves the
    /// currently playing track untouched). Returns `true` if reordered.
    pub fn shuffle_upcoming(&mut self, start: usize, seed: u64) -> bool {
        if start + 1 >= self.queue.len() {
            return false;
        }
        let slice = &mut self.queue[start..];
        let mut state = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        for i in (1..slice.len()).rev() {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let j = (state as usize) % (i + 1);
            slice.swap(i, j);
        }
        true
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

    /// The user's chosen source for `video_id`, if any.
    pub fn override_for(&self, video_id: &str) -> Option<&TrackItem> {
        self.overrides
            .iter()
            .find(|o| o.from_id == video_id)
            .map(|o| &o.to)
    }

    /// Save `to` as the source for `from`. Any override pointing the other
    /// way is dropped so a pair can never ping-pong.
    pub fn set_override(&mut self, from: &TrackItem, to: TrackItem) {
        self.overrides
            .retain(|o| o.from_id != from.video_id && o.from_id != to.video_id);
        self.overrides.push(TrackOverride {
            from_id: from.video_id.clone(),
            to,
        });
    }

    pub fn clear_override(&mut self, video_id: &str) -> bool {
        let before = self.overrides.len();
        self.overrides.retain(|o| o.from_id != video_id);
        self.overrides.len() != before
    }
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
            album_id: None,
            artist_id: None,
            duration: Some("4:19".to_string()),
            duration_secs: Some(259),
            artwork: Some("https://example.com/art.jpg".to_string()),
        }
    }

    fn mk(id: &str, title: &str, artist: &str) -> TrackItem {
        TrackItem {
            video_id: id.to_string(),
            title: title.to_string(),
            artist: artist.to_string(),
            album: None,
            album_id: None,
            artist_id: None,
            duration: None,
            duration_secs: None,
            artwork: None,
        }
    }

    #[test]
    fn local_matches_and_stale_seq_drop() {
        let mut lib = Library::default();
        lib.favorites.push(mk("f1", "Blue Sky", "Some Artist"));
        lib.queue.push(mk("q1", "Skyline", "Other"));
        // Same video in history must not duplicate the favorite hit.
        lib.history.push(HistoryEntry {
            track: mk("f1", "Blue Sky", "Some Artist"),
            played_at: 3,
        });
        lib.history.push(HistoryEntry {
            track: mk("h1", "Under Blue Belgian Sky", "X"),
            played_at: 2,
        });
        lib.playlists.push(Playlist {
            name: "P".to_string(),
            tracks: vec![mk("p1", "Cloudy", "Blue Band")],
        });

        let hits = lib.local_matches("blue");
        let ids: Vec<&str> = hits.iter().map(|t| t.video_id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["f1", "h1", "p1"],
            "favorite, history, playlist hits; deduped"
        );

        let hits = lib.local_matches("SKY");
        let ids: Vec<&str> = hits.iter().map(|t| t.video_id.as_str()).collect();
        assert_eq!(ids, vec!["f1", "q1", "h1"], "case-insensitive on title");

        assert!(lib.local_matches("").is_empty());
        assert!(lib.local_matches("zzz-no-match").is_empty());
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
        // add_to_queue still dedupes; play_next moves an existing entry
        // (YouTube Music / Spotify) instead of rejecting it.
        assert!(lib.play_next(&sample(), None).is_some());
        assert!(!lib.add_to_queue(&sample()));
        assert_eq!(lib.queue.len(), 1);
        let mut other = sample();
        other.video_id = "def456".to_string();
        other.title = "Don't Look Back in Anger".to_string();
        other.duration_secs = Some(276);
        assert_eq!(lib.play_next(&other, None), Some(0));
        assert_eq!(lib.queue.len(), 2);
        // A re-upload of the same song under a different video ID is
        // deduped by add_to_queue (normalized title+artist, duration within 2 s).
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
        lib.save(&path).unwrap();
        let (loaded, _) = Library::load(&path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(loaded.downloads.len(), 1);
        assert_eq!(loaded.queue.len(), 2);
        assert_eq!(loaded.history.len(), 1);
        assert_eq!(loaded.queue[0].title, "Don't Look Back in Anger");
        assert!(loaded.queue.iter().any(|t| t.title == "Wonderwall"));
    }

    #[test]
    fn stats_m3u8_and_shuffle_upcoming() {
        let mut lib = Library::default();
        let t1 = TrackItem {
            video_id: "id1".into(),
            title: "Song One".into(),
            artist: "Artist A".into(),
            album: None,
            album_id: None,
            artist_id: None,
            duration: None,
            duration_secs: Some(180),
            artwork: None,
        };
        let mut t2 = t1.clone();
        t2.video_id = "id2".into();
        t2.title = "Song Two".into();
        t2.artist = "Artist B".into();
        t2.duration_secs = Some(240);
        lib.record_history(&t1, 100);
        lib.record_history(&t2, 200);
        // Re-playing t1 moves it to the front instead of duplicating it.
        lib.record_history(&t1, 300);
        assert_eq!(lib.history.len(), 2);

        let stats = lib.listening_stats();
        assert_eq!(stats.total_plays, 2);
        assert_eq!(stats.total_secs, 420);
        assert_eq!(stats.unique_songs, 2);
        assert_eq!(stats.top_artist, Some(("Artist A".into(), 1)));

        let pl = Playlist {
            name: "Roadtrip".into(),
            tracks: vec![t1.clone(), t2.clone()],
        };
        let m3u = pl.to_m3u8();
        assert!(m3u.starts_with("#EXTM3U\n#PLAYLIST:Roadtrip\n"));
        assert!(m3u.contains("#EXTINF:180,Artist A - Song One\n"));
        assert!(m3u.contains("https://www.youtube.com/watch?v=id2\n"));

        lib.queue = vec![t1.clone(), t2.clone(), t1.clone(), t2.clone()];
        assert!(lib.shuffle_upcoming(1, 42));
        assert_eq!(lib.queue[0].video_id, "id1", "current track stays put");
    }

    #[test]
    fn overrides_set_clear_and_never_cycle() {
        let mut lib = Library::default();
        let mk = |id: &str| TrackItem {
            video_id: id.to_string(),
            title: format!("Song {id}"),
            artist: "A".to_string(),
            album: None,
            album_id: None,
            artist_id: None,
            duration: None,
            duration_secs: None,
            artwork: None,
        };
        let a = mk("a");
        let b = mk("b");
        lib.set_override(&a, b.clone());
        assert_eq!(lib.override_for("a").unwrap().video_id, "b");
        // Choosing the other way drops the first mapping (no ping-pong).
        lib.set_override(&b, a.clone());
        assert!(lib.override_for("a").is_none());
        assert_eq!(lib.override_for("b").unwrap().video_id, "a");
        assert!(lib.clear_override("b"));
        assert!(!lib.clear_override("b"));
        assert!(lib.override_for("b").is_none());
    }

    #[test]
    fn m3u8_roundtrip_preserves_tracks() {
        let pl = Playlist {
            name: "Roadtrip".into(),
            tracks: vec![
                TrackItem {
                    video_id: "abc123".into(),
                    title: "Wonderwall".into(),
                    artist: "Oasis".into(),
                    album: None,
                    album_id: None,
                    artist_id: None,
                    duration: None,
                    duration_secs: Some(259),
                    artwork: None,
                },
                TrackItem {
                    video_id: "def456".into(),
                    title: "No Duration Song".into(),
                    artist: "Someone".into(),
                    album: None,
                    album_id: None,
                    artist_id: None,
                    duration: None,
                    duration_secs: None,
                    artwork: None,
                },
            ],
        };
        let parsed = Playlist::from_m3u8(&pl.to_m3u8(), "fallback");
        assert_eq!(parsed.name, "Roadtrip");
        assert_eq!(parsed.tracks.len(), 2);
        assert_eq!(parsed.tracks[0].video_id, "abc123");
        assert_eq!(parsed.tracks[0].title, "Wonderwall");
        assert_eq!(parsed.tracks[0].artist, "Oasis");
        assert_eq!(parsed.tracks[0].duration_secs, Some(259));
        assert_eq!(parsed.tracks[1].video_id, "def456");
        assert_eq!(parsed.tracks[1].title, "No Duration Song");
        assert_eq!(parsed.tracks[1].duration_secs, None);
    }

    #[test]
    fn corrupt_file_is_preserved_across_saves() {
        let dir =
            std::env::temp_dir().join(format!("oopylo-library-corrupt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("library.json");
        std::fs::write(&path, "{not json").unwrap();
        let (loaded, notice) = Library::load(&path);
        assert!(loaded.queue.is_empty());
        assert!(
            notice.unwrap_or_default().contains("damaged"),
            "load recovery must be reported"
        );
        // Two saves (the second backs the first up to .bak) must not
        // destroy the preserved original - the old .bak slot was
        // overwritten by the very next save.
        loaded.save(&path).unwrap();
        loaded.save(&path).unwrap();
        let corrupt = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .find(|e| e.file_name().to_string_lossy().contains("corrupt"))
            .expect("damaged file kept under a unique name");
        assert_eq!(
            std::fs::read_to_string(corrupt.path()).unwrap(),
            "{not json"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn damaged_file_recovers_from_backup() {
        let dir = std::env::temp_dir().join(format!("oopylo-library-bak-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("library.json");
        let good = Library {
            queue: vec![TrackItem {
                video_id: "abc123".into(),
                title: "Kept".into(),
                artist: "Backup".into(),
                album: None,
                album_id: None,
                artist_id: None,
                duration: None,
                duration_secs: Some(200),
                artwork: None,
            }],
            ..Default::default()
        };
        std::fs::write(
            path.with_extension("json.bak"),
            serde_json::to_string(&good).unwrap(),
        )
        .unwrap();
        std::fs::write(&path, "{damaged").unwrap();
        let (loaded, notice) = Library::load(&path);
        assert_eq!(loaded.queue.len(), 1, "backup content restored");
        assert!(notice.unwrap_or_default().contains("backup"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_library_restores_from_backup() {
        let dir =
            std::env::temp_dir().join(format!("oopylo-library-missing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("library.json");
        let backup = Library {
            volume: 0.37,
            ..Default::default()
        };
        std::fs::write(
            path.with_extension("json.bak"),
            serde_json::to_vec(&backup).unwrap(),
        )
        .unwrap();

        let (loaded, notice) = Library::load(&path);
        assert_eq!(loaded.volume, backup.volume);
        assert!(notice
            .unwrap_or_default()
            .contains("restored from the backup"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unreadable_library_restores_from_backup() {
        let dir =
            std::env::temp_dir().join(format!("oopylo-library-unreadable-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("library.json");
        std::fs::create_dir(&path).unwrap();
        let backup = Library {
            volume: 0.37,
            ..Default::default()
        };
        std::fs::write(
            path.with_extension("json.bak"),
            serde_json::to_vec(&backup).unwrap(),
        )
        .unwrap();

        let (loaded, notice) = Library::load(&path);
        assert_eq!(loaded.volume, backup.volume);
        assert!(notice
            .unwrap_or_default()
            .contains("restored from the backup"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
