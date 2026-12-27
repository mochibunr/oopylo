//! Playback queue modelled on EchoMusic Desktop `internal/app/queue.go`.
//!
//! Layout:
//! ```text
//! [ user tracks … | NOW | user Up-next … | recommendations … ]
//!                                         ↑ rec_start
//! ```
//!
//! - `rec_start == None` → no recommendation section
//! - `generated` → video IDs that came from radio/autoplay
//! - `play_next_id` → pinned “Play next” target (checked before linear next)

use std::collections::{HashMap, HashSet, VecDeque};

use crate::track::TrackItem;

const AUTOPLAY_QUEUE_LIMIT: usize = 100;
const SAME_SONG_TOLERANCE_SECS: u32 = 3;

/// In-memory queue state (EchoMusic-compatible).
#[derive(Clone, Debug, Default)]
pub struct Queue {
    pub items: Vec<TrackItem>,
    /// Now-playing index.
    pub index: Option<usize>,
    /// First recommendation/autoplay index. `None` = no recommendations.
    pub rec_start: Option<usize>,
    /// Video IDs that were appended by radio/autoplay.
    pub generated: HashSet<String>,
    /// Pinned Play-next video id (empty = none).
    pub play_next_id: String,
}

impl Queue {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    #[cfg(test)]
    pub fn current(&self) -> Option<&TrackItem> {
        self.index.and_then(|i| self.items.get(i))
    }

    #[cfg(test)]
    pub fn remaining(&self) -> usize {
        match self.index {
            Some(i) => self.items.len().saturating_sub(i + 1),
            None => self.items.len(),
        }
    }

    #[cfg(test)]
    /// EchoMusic `limit(autoPlay)`: when autoplay is off and recommendations
    /// exist, next/remaining stop at `rec_start`.
    pub fn limit(&self, autoplay: bool) -> usize {
        if !autoplay {
            if let Some(rs) = self.rec_start {
                return rs;
            }
        }
        self.items.len()
    }

    /// Replace the queue with a list, positioned on `item` (or `index`).
    pub fn replace(
        &mut self,
        item: &TrackItem,
        tracks: Vec<TrackItem>,
        index: usize,
        _source: impl Into<String>,
    ) {
        *self = Queue::new();
        self.items = tracks;
        let mut idx = index;
        if idx >= self.items.len()
            || self
                .items
                .get(idx)
                .map(|t| t.video_id != item.video_id)
                .unwrap_or(true)
        {
            idx = self
                .items
                .iter()
                .position(|t| t.video_id == item.video_id)
                .unwrap_or(usize::MAX);
        }
        if idx == usize::MAX {
            self.items = vec![item.clone()];
            idx = 0;
        }
        self.index = Some(idx);
    }

    #[cfg(test)]
    /// Play a single track as the whole queue (search / home click).
    pub fn play_now(&mut self, item: TrackItem, source: impl Into<String>) {
        self.replace(&item, vec![item.clone()], 0, source);
    }

    #[cfg(test)]
    /// Next index. Honours pinned play-next and the autoplay limit.
    pub fn next(&self, autoplay: bool) -> Option<usize> {
        if !self.play_next_id.is_empty() {
            let start = self.index.map(|i| i + 1).unwrap_or(0);
            for i in start..self.items.len() {
                if self.items[i].video_id == self.play_next_id {
                    return Some(i);
                }
            }
        }
        let limit = self.limit(autoplay);
        let idx = self.index.unwrap_or(0);
        if limit == 0 || idx >= limit {
            return None;
        }
        if idx + 1 < limit {
            return Some(idx + 1);
        }
        None
    }

    #[cfg(test)]
    /// Move playhead to `index`. Recomputes `rec_start` from generated ids.
    pub fn move_to(&mut self, index: usize) -> Option<&TrackItem> {
        if index >= self.items.len() {
            return None;
        }
        self.index = Some(index);
        self.rec_start = self.first_generated_from(index + 1);
        if self.items[index].video_id == self.play_next_id {
            self.play_next_id.clear();
        }
        self.items.get(index)
    }

    fn first_generated_from(&self, from: usize) -> Option<usize> {
        (from..self.items.len()).find(|&i| self.generated.contains(&self.items[i].video_id))
    }

    /// Insert for Add-to-queue / Play-next (EchoMusic `insert`).
    pub fn insert(&mut self, item: TrackItem, play_next: bool, autoplay: bool) -> usize {
        let mut position = self.items.len();
        if let Some(rs) = self.rec_start {
            let idx = self.index.unwrap_or(0);
            if idx < rs {
                position = rs;
            } else {
                position = idx + 1;
                while position < self.items.len() {
                    if self.generated.contains(&self.items[position].video_id) {
                        break;
                    }
                    position += 1;
                }
            }
        }
        if play_next {
            position = self.index.map(|i| i + 1).unwrap_or(0);
        }
        self.insert_at(item.clone(), position);
        if play_next {
            self.play_next_id = item.video_id;
            if !autoplay {
                if let Some(rs) = self.rec_start {
                    if position >= rs {
                        self.rec_start = Some(position + 1);
                    }
                }
            }
        }
        position
    }

    pub fn insert_at(&mut self, item: TrackItem, mut position: usize) {
        position = position.min(self.items.len());
        self.items.insert(position, item);
        if let Some(idx) = self.index {
            if position <= idx {
                self.index = Some(idx + 1);
            }
        }
        if let Some(rs) = self.rec_start {
            if position <= rs {
                self.rec_start = Some(rs + 1);
            }
        }
    }

    /// Remove a non-current row. Returns false if index is current or OOB.
    pub fn remove_at(&mut self, index: usize) -> bool {
        if index >= self.items.len() || self.index == Some(index) {
            return false;
        }
        let id = self.items[index].video_id.clone();
        self.items.remove(index);
        if let Some(idx) = self.index {
            if index < idx {
                self.index = Some(idx - 1);
            }
        }
        if id == self.play_next_id {
            self.play_next_id.clear();
        }
        self.generated.remove(&id);
        if let Some(rs) = self.rec_start {
            if index < rs {
                self.rec_start = Some(rs - 1);
            }
            if self.rec_start.is_some_and(|r| r >= self.items.len()) {
                self.rec_start = None;
            }
        }
        true
    }

    #[cfg(test)]
    /// Drop everything after the current track.
    pub fn clear_upcoming(&mut self) -> bool {
        let Some(idx) = self.index else {
            if self.items.is_empty() {
                return false;
            }
            self.items.clear();
            self.play_next_id.clear();
            self.rec_start = None;
            self.generated.clear();
            return true;
        };
        if self.remaining() < 1 {
            return false;
        }
        self.items.truncate(idx + 1);
        self.play_next_id.clear();
        self.rec_start = None;
        self.generated.clear();
        true
    }

    /// Append radio/autoplay tracks with EchoMusic dedupe rules.
    pub fn append_generated(&mut self, items: &[TrackItem]) {
        let mut seen: HashSet<String> = self
            .items
            .iter()
            .filter_map(|t| {
                if t.video_id.is_empty() {
                    None
                } else {
                    Some(t.video_id.clone())
                }
            })
            .collect();
        let mut versions: HashMap<(String, String), Vec<u32>> = HashMap::new();
        for queued in &self.items {
            note_version(&mut versions, queued);
        }

        let mut fresh: Vec<TrackItem> = Vec::new();
        for item in items {
            if item.video_id.is_empty() {
                continue;
            }
            if !seen.insert(item.video_id.clone()) {
                continue;
            }
            if has_version(&versions, item) {
                continue;
            }
            note_version(&mut versions, item);
            fresh.push(item.clone());
            if fresh.len() > AUTOPLAY_QUEUE_LIMIT {
                break;
            }
        }

        if self.generated.len() + fresh.len() > AUTOPLAY_QUEUE_LIMIT {
            if let Some(played) = self.index {
                if played > 0 {
                    for queued in &self.items[..played] {
                        self.generated.remove(&queued.video_id);
                    }
                    self.items = self.items[played..].to_vec();
                    self.index = Some(0);
                    if let Some(rs) = self.rec_start {
                        self.rec_start = Some(rs.saturating_sub(played));
                    }
                }
            }
        }

        for item in fresh {
            if self.generated.len() >= AUTOPLAY_QUEUE_LIMIT {
                break;
            }
            if self.rec_start.is_none() {
                self.rec_start = Some(self.items.len());
            }
            self.generated.insert(item.video_id.clone());
            self.items.push(item);
        }
    }

    /// Move row `from` → `to`.
    pub fn move_row(&mut self, from: usize, to: usize) {
        let len = self.items.len();
        if from >= len || to >= len || from == to {
            return;
        }
        let item = self.items.remove(from);
        self.items.insert(to, item);
        self.index = match self.index {
            Some(p) if p == from => Some(to),
            Some(p) if from < p && to >= p => Some(p - 1),
            Some(p) if from > p && to <= p => Some(p + 1),
            other => other,
        };
        self.rec_start = self
            .index
            .map(|i| self.first_generated_from(i + 1))
            .unwrap_or_else(|| self.first_generated_from(0));
    }

    pub fn next_index_linear(tracks: &[TrackItem], current: Option<usize>) -> Option<usize> {
        if tracks.is_empty() {
            return None;
        }
        match current {
            Some(i) => (i + 1 < tracks.len()).then_some(i + 1),
            None => Some(0),
        }
    }

    pub fn shuffle_bag(len: usize, exclude: Option<usize>, seed: u64) -> VecDeque<usize> {
        let mut idx: Vec<usize> = (0..len).collect();
        let mut s = seed ^ 0x9e37_79b9_7f4a_7c15;
        if s == 0 {
            s = 1;
        }
        for i in (1..len).rev() {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            let j = (s % (i as u64 + 1)) as usize;
            idx.swap(i, j);
        }
        if let Some(ex) = exclude {
            idx.retain(|&x| x != ex);
        }
        idx.into()
    }
}

fn song_key(item: &TrackItem) -> (String, String) {
    (normalize_name(&item.title), normalize_name(&item.artist))
}

fn normalize_name(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn note_version(versions: &mut HashMap<(String, String), Vec<u32>>, item: &TrackItem) {
    let key = song_key(item);
    if key.0.is_empty() {
        return;
    }
    versions
        .entry(key)
        .or_default()
        .push(item.duration_secs.unwrap_or(0));
}

fn has_version(versions: &HashMap<(String, String), Vec<u32>>, item: &TrackItem) -> bool {
    let key = song_key(item);
    if key.0.is_empty() {
        return false;
    }
    let d = item.duration_secs.unwrap_or(0);
    versions.get(&key).is_some_and(|list| {
        list.iter()
            .any(|&o| d == 0 || o == 0 || d.abs_diff(o) <= SAME_SONG_TOLERANCE_SECS)
    })
}

pub fn next_index(queue: &[TrackItem], current_pos: Option<usize>) -> Option<usize> {
    Queue::next_index_linear(queue, current_pos)
}

pub fn shuffle_bag(len: usize, exclude: Option<usize>, seed: u64) -> VecDeque<usize> {
    Queue::shuffle_bag(len, exclude, seed)
}

pub fn remove(queue: &mut Vec<TrackItem>, idx: usize) -> Option<TrackItem> {
    if idx < queue.len() {
        Some(queue.remove(idx))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: &str) -> TrackItem {
        TrackItem {
            video_id: id.to_string(),
            title: id.to_string(),
            artist: "A".to_string(),
            album: None,
            album_id: None,
            artist_id: None,
            duration: None,
            duration_secs: Some(180),
            artwork: None,
        }
    }

    #[test]
    fn play_now_and_next() {
        let mut q = Queue::new();
        q.play_now(track("a"), "search");
        assert_eq!(q.current().unwrap().video_id, "a");
        assert_eq!(q.next(true), None);
        q.append_generated(&[track("b"), track("c")]);
        assert_eq!(q.rec_start, Some(1));
        assert_eq!(q.next(true), Some(1));
        q.move_to(1);
        assert_eq!(q.next(true), Some(2));
    }

    #[test]
    fn play_next_pins_id() {
        let mut q = Queue::new();
        q.play_now(track("a"), "search");
        q.append_generated(&[track("r1"), track("r2")]);
        let pos = q.insert(track("x"), true, true);
        assert_eq!(pos, 1);
        assert_eq!(q.play_next_id, "x");
        assert_eq!(q.next(true), Some(1));
    }

    #[test]
    fn add_before_recommendations() {
        let mut q = Queue::new();
        q.play_now(track("a"), "search");
        q.append_generated(&[track("r1")]);
        q.insert(track("user"), false, true);
        assert_eq!(
            q.items
                .iter()
                .map(|t| t.video_id.as_str())
                .collect::<Vec<_>>(),
            ["a", "user", "r1"]
        );
        assert_eq!(q.rec_start, Some(2));
    }

    #[test]
    fn clear_upcoming() {
        let mut q = Queue::new();
        q.replace(
            &track("a"),
            vec![track("a"), track("b"), track("c")],
            0,
            "pl",
        );
        assert!(q.clear_upcoming());
        assert_eq!(q.len(), 1);
        assert!(q.rec_start.is_none());
    }

    #[test]
    fn next_by_position_not_id() {
        let q = vec![track("a"), track("b"), track("a"), track("c")];
        assert_eq!(next_index(&q, Some(0)), Some(1));
        assert_eq!(next_index(&q, Some(2)), Some(3));
        assert_eq!(next_index(&q, Some(3)), None);
    }

    #[test]
    fn shuffle_bag_full_deck() {
        let bag = shuffle_bag(5, Some(2), 42);
        assert_eq!(bag.len(), 4);
        let mut sorted: Vec<usize> = bag.iter().copied().collect();
        sorted.sort_unstable();
        assert_eq!(sorted, vec![0, 1, 3, 4]);
    }

    #[test]
    fn remove_only() {
        let mut q = vec![track("a"), track("b"), track("c")];
        assert_eq!(remove(&mut q, 0).unwrap().video_id, "a");
        assert!(remove(&mut q, 9).is_none());
    }

    #[test]
    fn append_generated_dedupes_same_song() {
        let mut q = Queue::new();
        q.play_now(track("a"), "s");
        let mut b = track("b");
        b.title = "Hello".into();
        b.artist = "World".into();
        q.append_generated(&[b.clone()]);
        let mut b2 = track("b2");
        b2.title = "Hello".into();
        b2.artist = "World".into();
        b2.duration_secs = Some(181);
        q.append_generated(&[b2]);
        assert_eq!(q.len(), 2, "same song under another id is skipped");
    }
}
