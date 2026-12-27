//! Small YouTube Music rules, following EchoMusic Desktop's behaviour:
//! browse-id shapes, the hero label and which audio stream to play.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    Album,
    Artist,
}

pub fn hero_label(kind: TargetKind) -> &'static str {
    match kind {
        TargetKind::Album => "Album",
        TargetKind::Artist => "Artist",
    }
}

pub fn is_album_id(id: &str) -> bool {
    id.starts_with("MPR") || id.contains("privately_owned_release")
}

pub fn is_artist_id(id: &str) -> bool {
    id.starts_with("UC") || id.contains("privately_owned_artist")
}

#[derive(Clone, Debug)]
pub struct AudioCandidate {
    pub url: String,
    pub bitrate: i32,
    pub mime: String,
    pub is_drc: bool,
    pub default_track: bool,
}

/// Best audio URL: skip DRC and non-default language tracks and take the
/// highest bitrate.
pub fn pick_audio_stream(formats: &[AudioCandidate]) -> Option<&AudioCandidate> {
    formats
        .iter()
        .filter(|f| {
            f.mime.starts_with("audio/") && !f.url.is_empty() && !f.is_drc && f.default_track
        })
        .max_by_key(|f| f.bitrate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_best_playable_stream() {
        let mk = |url: &str, bitrate, is_drc| AudioCandidate {
            url: url.to_string(),
            bitrate,
            mime: "audio/mp4".to_string(),
            is_drc,
            default_track: true,
        };
        let all = [
            mk("low", 64, false),
            mk("drc", 320, true),
            mk("high", 128, false),
        ];
        assert_eq!(
            pick_audio_stream(&all).map(|f| f.url.as_str()),
            Some("high")
        );
        assert!(is_album_id("MPREb_x") && is_artist_id("UCx"));
    }
}
