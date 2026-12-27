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
            out.push(LyricLine {
                start,
                text,
                words,
                ..Default::default()
            });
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
                ..Default::default()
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

/// The catalogue entry matching title, artist and length.
fn same_recording(track: &TrackItem, title: &str, artist: &str, secs: f64) -> bool {
    names_overlap(&track.title, title)
        && artists_overlap(&track.artist, artist)
        && track
            .duration_secs
            .is_none_or(|d| (f64::from(d) - secs).abs() <= 3.0)
}

pub(super) async fn fetch_bini(client: &reqwest::Client, track: &TrackItem) -> Option<LyricsData> {
    let duration = duration_param(track);
    let query = track_query(track, &duration, ["track", "artist", "album", "duration"]);
    let v = get_json(client, "https://lyrics-api.binimum.org/", &query).await?;
    let text = |r: &Value, k: &str| r.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let best = v
        .get("results")?
        .as_array()?
        .iter()
        .filter(|r| {
            let secs = r.get("duration").and_then(|d| d.as_f64()).unwrap_or(0.0);
            same_recording(track, &text(r, "track_name"), &text(r, "artist_name"), secs)
        })
        .min_by_key(|r| text(r, "timing_type") != "word")?;
    let url = text(best, "lyricsUrl");
    if !url.starts_with("https://") {
        return None;
    }
    let resp = client
        .get(&url)
        .header("User-Agent", LYRICS_UA)
        .timeout(LYRICS_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    parse_ttml(&resp.text().await.ok()?).and_then(timed)
}

pub(super) async fn fetch_qq(client: &reqwest::Client, track: &TrackItem) -> Option<LyricsData> {
    let duration = duration_param(track);
    let query = track_query(track, &duration, ["s", "a", "al", "d"]);
    let v = get_json(client, "https://lyrics-api.boidu.dev/qq/getLyrics", &query).await?;
    timed(parse_qrc(v.get("lyrics")?.as_str()?))
}

/// Split `text(a,b)text(a,b)` (QRC) or `(a,b,0)text(a,b,0)text` (YRC) into
/// timed words. `before` says the text precedes its tag.
fn timed_words(body: &str, before: bool) -> Vec<LyricWord> {
    // Byte ranges and start times of every well-formed tag.
    let mut tags: Vec<(usize, usize, f64)> = Vec::new();
    for (open, _) in body.match_indices('(') {
        let Some(len) = body[open + 1..].find(')') else {
            continue;
        };
        let inner = &body[open + 1..open + 1 + len];
        let nums: Vec<&str> = inner.split(',').collect();
        if (2..=3).contains(&nums.len()) && nums.iter().all(|n| n.trim().parse::<u64>().is_ok()) {
            if let Ok(ms) = nums[0].trim().parse::<f64>() {
                tags.push((open, open + len + 2, ms / 1000.0));
            }
        }
    }
    let mut words = Vec::new();
    let mut last_end = 0;
    for (i, &(open, end, start)) in tags.iter().enumerate() {
        let text = if before {
            &body[last_end..open]
        } else {
            &body[end..tags.get(i + 1).map_or(body.len(), |t| t.0)]
        };
        last_end = end;
        if !text.is_empty() {
            words.push(LyricWord {
                start,
                text: text.to_string(),
            });
        }
    }
    words
}

/// `[start,duration]` lines, shared by QRC and YRC.
fn timed_lines(text: &str, before: bool) -> Vec<LyricLine> {
    let mut out: Vec<LyricLine> = Vec::new();
    for raw in text.lines() {
        let Some((head, body)) = raw.strip_prefix('[').and_then(|l| l.split_once(']')) else {
            continue;
        };
        let Some(start) = head.split(',').next().and_then(|n| n.parse::<f64>().ok()) else {
            continue; // [ti:...] and friends
        };
        let words = timed_words(body, before);
        let line: String = words.iter().map(|w| w.text.as_str()).collect();
        // Credit lines such as "Composed by：...".
        if line.trim().is_empty() || line.contains('：') || (out.is_empty() && line.contains(" - "))
        {
            continue;
        }
        out.push(LyricLine {
            start: start / 1000.0,
            text: line,
            words,
            ..Default::default()
        });
    }
    out
}

/// The lyrics sit in an XML attribute with raw quotes and newlines, which an
/// XML parser would reject or flatten.
fn parse_qrc(xml: &str) -> Vec<LyricLine> {
    let Some((_, rest)) = xml.split_once("LyricContent=\"") else {
        return Vec::new();
    };
    let content = rest.rsplit_once("\"/>").map_or(rest, |(c, _)| c);
    timed_lines(&unescape(content), true)
}

pub(super) async fn fetch_netease(
    client: &reqwest::Client,
    track: &TrackItem,
) -> Option<LyricsData> {
    let keyword = format!("{} {}", track.title, track.artist);
    let found = get_json(
        client,
        "https://music.163.com/api/search/get",
        &[("s", keyword.as_str()), ("type", "1"), ("limit", "10")],
    )
    .await?;
    let id = found
        .pointer("/result/songs")?
        .as_array()?
        .iter()
        .find(|s| {
            let title = s.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let artist = s
                .pointer("/artists/0/name")
                .and_then(|n| n.as_str())
                .unwrap_or("");
            let secs = s.get("duration").and_then(|d| d.as_f64()).unwrap_or(0.0) / 1000.0;
            same_recording(track, title, artist, secs)
        })?
        .get("id")?
        .as_u64()?
        .to_string();
    let v = get_json(
        client,
        "https://music.163.com/api/song/lyric/v1",
        &[
            ("id", id.as_str()),
            ("lv", "0"),
            ("yv", "0"),
            ("tv", "0"),
            ("rv", "0"),
        ],
    )
    .await?;
    let words = v
        .pointer("/yrc/lyric")
        .and_then(|l| l.as_str())
        .map(|l| timed_lines(l, false))
        .unwrap_or_default();
    if !words.is_empty() {
        return timed(words);
    }
    timed(parse_lrc(v.pointer("/lrc/lyric")?.as_str()?))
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
    fn parses_qrc_and_yrc_words() {
        let qrc = parse_qrc(
            "<Lyric_1 LyricContent=\"[ti:x]\n[27672,2784]I've (27672,200)been(27872,144)\"/>",
        );
        assert_eq!(qrc[0].text, "I've been");
        assert_eq!(qrc[0].words[1].start, 27.872);
        let yrc = timed_lines("[27360,1290](27360,240,0)I've (27600,90,0)been (Oh)", false);
        assert_eq!(yrc[0].words.len(), 2);
        assert_eq!(yrc[0].text, "I've been (Oh)");
    }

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
