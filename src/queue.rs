use std::collections::VecDeque;

use crate::track::TrackItem;

// Pure queue-index logic (no UI/audio), kept here so it is unit-testable.
// Positions are indices, not IDs: duplicate tracks in the queue must not
// confuse next/previous (A, B, A, C — finishing the second A goes to C).
// Playback state lives in `playback.rs`; persistence in `library.rs`.

/// Next position after `current_pos` (None = current track not in queue).
pub fn next_index(queue: &[TrackItem], current_pos: Option<usize>) -> Option<usize> {
    if queue.is_empty() {
        return None;
    }
    match current_pos {
        Some(i) => (i + 1 < queue.len()).then_some(i + 1),
        None => Some(0),
    }
}

/// A full shuffled pass over queue indices with `exclude` (the current
/// position) removed: every other track plays exactly once before the
/// bag refills, so shuffle does not keep replaying the same songs.
pub fn shuffle_bag(len: usize, exclude: Option<usize>, seed: u64) -> VecDeque<usize> {
    let mut idx: Vec<usize> = (0..len).collect();
    let mut s = seed ^ 0x9e37_79b9_7f4a_7c15;
    if s == 0 {
        s = 1;
    }
    for i in (1..len).rev() {
        // xorshift64*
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
            duration_secs: None,
            artwork: None,
        }
    }

    #[test]
    fn next_by_position_not_id() {
        // A, B, A, C — the duplicate-A trap.
        let q = vec![track("a"), track("b"), track("a"), track("c")];
        assert_eq!(next_index(&q, Some(0)), Some(1));
        assert_eq!(
            next_index(&q, Some(2)),
            Some(3),
            "second A must go to C, not B"
        );
        assert_eq!(next_index(&q, Some(3)), None);
        assert_eq!(next_index(&q, None), Some(0));
        assert_eq!(next_index(&[], None), None);
    }

    #[test]
    fn shuffle_bag_is_a_full_deck_without_current() {
        let bag = shuffle_bag(5, Some(2), 42);
        assert_eq!(bag.len(), 4);
        let mut sorted: Vec<usize> = bag.iter().copied().collect();
        sorted.sort_unstable();
        assert_eq!(sorted, vec![0, 1, 3, 4], "every other index exactly once");
        let full = shuffle_bag(4, None, 7);
        assert_eq!(full.len(), 4);
    }

    #[test]
    fn remove_only() {
        let mut q = vec![track("a"), track("b"), track("c")];
        assert_eq!(remove(&mut q, 0).unwrap().video_id, "a");
        assert_eq!(q.len(), 2);
        assert!(remove(&mut q, 9).is_none());
    }
}
