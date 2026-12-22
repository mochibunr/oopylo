use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TrackItem {
    pub video_id: String,
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub album_id: Option<String>,
    #[serde(default)]
    pub artist_id: Option<String>,
    #[serde(default)]
    pub duration: Option<String>,
    #[serde(default)]
    pub duration_secs: Option<u32>,
    #[serde(default)]
    pub artwork: Option<String>,
}

impl TrackItem {
    pub fn parse_duration(s: &str) -> Option<u32> {
        s.split(':').try_fold(0u32, |acc, part| {
            part.parse::<u32>().ok().map(|n| acc * 60 + n)
        })
    }

    pub fn duration_text(&self) -> String {
        match (&self.duration, self.duration_secs) {
            (Some(d), _) => d.clone(),
            (None, Some(secs)) => format_time(secs),
            (None, None) => "--:--".to_string(),
        }
    }
}

/// Lowercase alphanumeric form, for duplicate detection.
pub fn normalize_key(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Whether two entries are the same song: same video, or same normalized
/// title+artist and durations within 2 s (a re-uploaded duplicate). A
/// missing duration on either side still counts as the same song.
pub fn same_song(a: &TrackItem, b: &TrackItem) -> bool {
    if a.video_id == b.video_id {
        return true;
    }
    if normalize_key(&a.title) != normalize_key(&b.title)
        || normalize_key(&a.artist) != normalize_key(&b.artist)
    {
        return false;
    }
    match (a.duration_secs, b.duration_secs) {
        (Some(x), Some(y)) => x.abs_diff(y) <= 2,
        _ => true,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct AlbumRef {
    pub browse_id: String,
    pub title: String,
    #[serde(default)]
    pub artist: Option<String>,
    #[serde(default)]
    pub year: Option<String>,
    #[serde(default)]
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub track_count: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct ArtistRef {
    pub browse_id: String,
    pub name: String,
    #[serde(default)]
    pub subscribers: Option<String>,
    #[serde(default)]
    pub thumbnail: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LyricWord {
    pub start: f64,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LyricLine {
    pub start: f64,
    pub text: String,
    #[serde(default)]
    pub words: Vec<LyricWord>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum LyricsData {
    Plain(String),
    Timed(Vec<LyricLine>),
    Instrumental,
}

pub fn format_time(secs: u32) -> String {
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, (secs % 3600) / 60, secs % 60)
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_parse_and_format() {
        assert_eq!(TrackItem::parse_duration("4:19"), Some(259));
        assert_eq!(TrackItem::parse_duration("1:02:03"), Some(3723));
        assert_eq!(TrackItem::parse_duration("abc"), None);
        assert_eq!(format_time(259), "4:19");
        assert_eq!(format_time(65), "1:05");
        assert_eq!(format_time(3723), "1:02:03");
    }

    #[test]
    fn duplicate_detection() {
        let mk = |id: &str, title: &str, artist: &str, dur: Option<u32>| TrackItem {
            video_id: id.to_string(),
            title: title.to_string(),
            artist: artist.to_string(),
            album: None,
            album_id: None,
            artist_id: None,
            duration: None,
            duration_secs: dur,
            artwork: None,
        };
        let a = mk("x", "Stand by Me", "Ben E. King", Some(176));
        let b = mk("y", "Stand By Me", "ben e. king", Some(177));
        let c = mk("z", "Stand By Me (Live)", "Ben E. King", Some(200));
        assert!(
            same_song(&a, &b),
            "case/space/duration variants are one song"
        );
        assert!(!same_song(&a, &c), "live version is a different entry");
        assert!(same_song(&a, &a.clone()));
        assert_eq!(normalize_key("Stand by Me!"), "standbyme");
    }
}
