//! Word-synced lyric sources besides LRCLIB, LastWave and AMLL: Better
//! Lyrics, Unison, LyricsPlus and KuGou. The provider set and endpoints
//! follow what Echo Music Desktop uses through dux-go (MIT,
//! github.com/duxlabs-dev/dux-go); this is a separate Rust implementation.

use std::io::Read;

use base64::Engine;
use serde_json::Value;

use super::{
    artists_overlap, names_overlap, parse_lrc, parse_ttml, LyricLine, LyricWord, LyricsData,
    TrackItem, LYRICS_TIMEOUT, LYRICS_UA,
};

/// XOR key of KuGou's KRC container.
const KRC_KEY: [u8; 16] = [
    64, 71, 97, 119, 94, 50, 116, 71, 81, 54, 49, 45, 206, 210, 110, 105,
];
/// Cap on an inflated KRC document.
const KRC_MAX_BYTES: u64 = 1 << 20;

async fn get_json(client: &reqwest::Client, url: &str, query: &[(&str, &str)]) -> Option<Value> {
    let resp = client
        .get(url)
        .query(query)
        .header("User-Agent", LYRICS_UA)
        .timeout(LYRICS_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Query pairs for one track, under each API's own parameter names.
fn track_query<'a>(
    track: &'a TrackItem,
    duration: &'a str,
    names: [&'a str; 4],
) -> Vec<(&'a str, &'a str)> {
    let mut query = vec![
        (names[0], track.title.as_str()),
        (names[1], track.artist.as_str()),
    ];
    if let Some(album) = &track.album {
        query.push((names[2], album.as_str()));
    }
    if !duration.is_empty() {
        query.push((names[3], duration));
    }
    query
}

fn duration_param(track: &TrackItem) -> String {
    track
        .duration_secs
        .map(|d| d.to_string())
        .unwrap_or_default()
}

fn timed(lines: Vec<LyricLine>) -> Option<LyricsData> {
    (!lines.is_empty()).then_some(LyricsData::Timed(lines))
}

pub(super) async fn fetch_better_lyrics(
    client: &reqwest::Client,
    track: &TrackItem,
) -> Option<LyricsData> {
    let duration = duration_param(track);
    let query = track_query(track, &duration, ["s", "a", "al", "d"]);
    let v = get_json(client, "https://lyrics-api.boidu.dev/getLyrics", &query).await?;
    parse_ttml(v.get("ttml")?.as_str()?).and_then(timed)
}

pub(super) async fn fetch_unison(
    client: &reqwest::Client,
    track: &TrackItem,
) -> Option<LyricsData> {
    let duration = duration_param(track);
    let query = track_query(track, &duration, ["song", "artist", "album", "duration"]);
    let v = get_json(client, "https://unison.betterlyrics.org/lyrics", &query).await?;
    let data = v.get("data")?;
    let text = data.get("lyrics")?.as_str()?;
    if data.get("format").and_then(|f| f.as_str()) == Some("ttml") {
        parse_ttml(text).and_then(timed)
    } else {
        timed(parse_lrc(text))
    }
}

pub(super) async fn fetch_lyrics_plus(
    client: &reqwest::Client,
    track: &TrackItem,
) -> Option<LyricsData> {
    let duration = duration_param(track);
    let query = track_query(track, &duration, ["title", "artist", "album", "duration"]);
    let v = get_json(
        client,
        "https://lyricsplus.binimum.org/v2/lyrics/get",
        &query,
    )
    .await?;
    timed(parse_lyrics_plus(&v))
}

fn parse_lyrics_plus(v: &Value) -> Vec<LyricLine> {
    let kind = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
    if kind != "Word" && kind != "Line" {
        return Vec::new();
    }
    let Some(lines) = v.get("lyrics").and_then(|l| l.as_array()) else {
        return Vec::new();
    };
    let seconds = |v: &Value| v.get("time").and_then(|t| t.as_f64()).map(|ms| ms / 1000.0);
    let mut out = Vec::new();
    for line in lines {
        let Some(start) = seconds(line) else {
            continue;
        };
        // Background vocals are left out: a line here has a single voice.
        let words: Vec<LyricWord> = line
            .get("syllabus")
            .and_then(|s| s.as_array())
            .filter(|_| kind == "Word")
            .map(|syllables| {
                syllables
                    .iter()
                    .filter(|s| s.get("isBackground").and_then(|b| b.as_bool()) != Some(true))
                    .filter_map(|s| {
                        Some(LyricWord {
                            start: seconds(s)?,
                            text: s.get("text")?.as_str()?.to_string(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let text = if words.is_empty() {
            line.get("text")
                .and_then(|t| t.as_str())
                .unwrap_or("")
                .to_string()
        } else {
            words.iter().map(|w| w.text.as_str()).collect::<String>()
        };
        if !text.trim().is_empty() {
            out.push(LyricLine { start, text, words });
        }
    }
    out
}

pub(super) async fn fetch_kugou(client: &reqwest::Client, track: &TrackItem) -> Option<LyricsData> {
    let keyword = format!("{} {}", track.title, track.artist);
    let songs = get_json(
        client,
        "https://mobileservice.kugou.com/api/v3/search/song",
        &[
            ("version", "9108"),
            ("plat", "0"),
            ("pagesize", "8"),
            ("showtype", "0"),
            ("keyword", keyword.as_str()),
        ],
    )
    .await?;
    let hashes: Vec<&str> = songs
        .get("data")?
        .get("info")?
        .as_array()?
        .iter()
        .filter(|s| kugou_matches(track, s, "songname", "singername", 1.0))
        .filter_map(|s| s.get("hash")?.as_str())
        .take(3)
        .collect();
    for hash in hashes {
        let found = get_json(
            client,
            "https://lyrics.kugou.com/search",
            &[
                ("ver", "1"),
                ("man", "yes"),
                ("client", "pc"),
                ("hash", hash),
            ],
        )
        .await?;
        let Some(candidate) = found
            .get("candidates")
            .and_then(|c| c.as_array())
            .and_then(|c| {
                c.iter()
                    .find(|c| kugou_matches(track, c, "song", "singer", 1000.0))
            })
        else {
            continue;
        };
        let id = candidate.get("id")?.as_str()?;
        let key = candidate.get("accesskey")?.as_str()?;
        let doc = get_json(
            client,
            "https://lyrics.kugou.com/download",
            &[
                ("ver", "1"),
                ("client", "pc"),
                ("charset", "utf8"),
                ("fmt", "krc"),
                ("id", id),
                ("accesskey", key),
            ],
        )
        .await?;
        let data = base64::engine::general_purpose::STANDARD
            .decode(doc.get("content")?.as_str()?)
            .ok()?;
        return timed(parse_krc(&decode_krc(&data)?));
    }
    None
}

/// Same title, artist and (within 3 s) length. `per_second` is the unit of
/// the record's `duration` field.
fn kugou_matches(
    track: &TrackItem,
    v: &Value,
    title_key: &str,
    artist_key: &str,
    per_second: f64,
) -> bool {
    let text = |key: &str| v.get(key).and_then(|x| x.as_str()).unwrap_or("");
    let length_ok = match (
        track.duration_secs,
        v.get("duration").and_then(|d| d.as_f64()),
    ) {
        (Some(want), Some(got)) => (got / per_second - want as f64).abs() <= 3.0,
        _ => true,
    };
    length_ok
        && names_overlap(&track.title, text(title_key))
        && text(artist_key)
            .split('、')
            .any(|a| artists_overlap(&track.artist, a))
}

/// `krc1`, then zlib data XORed with a fixed key.
fn decode_krc(data: &[u8]) -> Option<String> {
    let body = data.strip_prefix(b"krc1")?;
    let compressed: Vec<u8> = body
        .iter()
        .enumerate()
        .map(|(i, b)| b ^ KRC_KEY[i % KRC_KEY.len()])
        .collect();
    let mut text = String::new();
    flate2::read::ZlibDecoder::new(compressed.as_slice())
        .take(KRC_MAX_BYTES)
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}

/// Lines look like `[start,len]<offset,len,0>word<offset,len,0>word` in ms.
fn parse_krc(text: &str) -> Vec<LyricLine> {
    let number = |s: &str| s.split(',').next()?.trim().parse::<f64>().ok();
    let mut out: Vec<LyricLine> = Vec::new();
    for raw in text.lines() {
        let Some((head, rest)) = raw
            .trim_start_matches('\u{feff}')
            .strip_prefix('[')
            .and_then(|l| l.split_once(']'))
        else {
            continue;
        };
        let Some(start) = number(head) else {
            continue; // metadata tag such as [ar:...]
        };
        let words: Vec<LyricWord> = rest
            .split('<')
            .skip(1)
            .filter_map(|part| {
                let (span, word) = part.split_once('>')?;
                Some(LyricWord {
                    start: (start + number(span)?) / 1000.0,
                    text: unescape(word),
                })
            })
            .collect();
        let line: String = words.iter().map(|w| w.text.as_str()).collect();
        // KuGou opens with "title - artist" and "role: name" credit lines.
        let credit =
            out.is_empty() && (line.contains(':') || line.contains('：') || line.contains(" - "));
        if !line.trim().is_empty() && !credit {
            out.push(LyricLine {
                start: start / 1000.0,
                text: line,
                words,
            });
        }
    }
    out
}

fn unescape(s: &str) -> String {
    s.replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// Drop upload noise such as "(Official Video)" that makes a search miss.
pub(super) fn clean_title(title: &str) -> String {
    const NOISE: [&str; 5] = ["official", "video", "lyric", "visualizer", "audio"];
    let mut out = title.to_string();
    for (open, close) in [('(', ')'), ('[', ']')] {
        let mut from = 0;
        while let Some(a) = out[from..].find(open).map(|i| i + from) {
            let Some(b) = out[a..].find(close).map(|i| i + a) else {
                break;
            };
            let inside = out[a..b].to_lowercase();
            if NOISE.iter().any(|n| inside.contains(n)) {
                out.replace_range(a..=b, "");
                from = a;
            } else {
                from = b + 1;
            }
        }
    }
    let cleaned = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        title.to_string()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn krc_words_are_absolute_and_credits_dropped() {
        let lines = parse_krc(
            "[ar:x]\n[0,500]<0,500,0>Song - Artist\n[1000,900]<0,400,0>I&apos;m <400,500,0>here",
        );
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "I'm here");
        assert!((lines[0].words[1].start - 1.4).abs() < 1e-9);
    }

    #[test]
    fn lyrics_plus_skips_background_vocals() {
        let v = serde_json::json!({"type": "Word", "lyrics": [{
            "time": 1000, "text": "hi there",
            "syllabus": [
                {"time": 1000, "text": "hi "},
                {"time": 1200, "text": "(oh)", "isBackground": true},
                {"time": 1500, "text": "there"}
            ]
        }]});
        let lines = parse_lyrics_plus(&v);
        assert_eq!(lines[0].text, "hi there");
        assert_eq!(lines[0].words.len(), 2);
    }

    #[test]
    fn title_noise_is_removed() {
        assert_eq!(clean_title("Song (Official Video)"), "Song");
        assert_eq!(clean_title("Song (Live)"), "Song (Live)");
    }
}
