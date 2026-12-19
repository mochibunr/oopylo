use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use innertube_rs::{FormatFilter, FormatType, Innertube, MusicSearchFilter, QualityPreference};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

use crate::logging;
use crate::stream::{Fetcher, StreamBuffer};
use crate::track::{LyricLine, LyricWord, LyricsData, TrackItem};

/// Music-source boundary: everything YouTube-specific lives in this module
/// behind TrackItem/Event types, so the source can be swapped without
/// touching UI/playback code (see DEC-0008/0009).
pub enum Command {
    Search(String),
    /// Open a buffered stream for playback: resolve a URL, create the
    /// shared buffer and start its fetcher. Playback starts from the buffer.
    OpenStream(TrackItem),
    /// Download the whole track to the local cache (fallback path).
    LoadDownload(TrackItem),
    /// Download the track into the downloads dir (+ its lyrics as .lrc).
    DownloadTrack(TrackItem),
    Artwork(TrackItem),
    /// High-resolution artwork for the big views (Now Playing, lyrics).
    HeroArtwork(TrackItem),
    Lyrics(TrackItem),
    /// Warm the stream-URL cache for a likely next track (no audio work).
    Prefetch(TrackItem),
    /// Fetch songs related to the currently playing track for Smart Queue.
    Related(TrackItem),
}

pub enum Event {
    SearchDone(Vec<TrackItem>),
    Failed(String),
    StreamOpened {
        video_id: String,
        buffer: Arc<StreamBuffer>,
    },
    TrackReady {
        video_id: String,
        path: PathBuf,
    },
    TrackFailed {
        video_id: String,
        message: String,
    },
    LoadProgress {
        video_id: String,
        downloaded: u64,
        total: Option<u64>,
    },
    Artwork {
        video_id: String,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    HeroArtwork {
        video_id: String,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    RelatedResults {
        for_video_id: String,
        tracks: Vec<TrackItem>,
    },
    LyricsReady {
        video_id: String,
        data: Option<LyricsData>,
    },
    DownloadDone {
        video_id: String,
        file_name: String,
        lyrics_file_name: Option<String>,
        size_bytes: u64,
    },
    DownloadFailed {
        video_id: String,
        message: String,
    },
}

/// How far ahead of the playhead the fetcher keeps the buffer filled.
/// Adjustable from Settings > Audio (buffer-ahead target).
const DEFAULT_MAX_AHEAD_BYTES: u64 = 4 * 1024 * 1024;

/// Default cache cap (Settings > Library and storage overrides it).
const DEFAULT_CACHE_CAP_BYTES: u64 = 512 * 1024 * 1024;

static CACHE_CAP_SETTING: AtomicU64 = AtomicU64::new(DEFAULT_CACHE_CAP_BYTES);
static MAX_AHEAD_SETTING: AtomicU64 = AtomicU64::new(DEFAULT_MAX_AHEAD_BYTES);

/// Apply Settings > Library and storage (cache cap, in bytes).
pub fn set_cache_cap_bytes(v: u64) {
    CACHE_CAP_SETTING.store(v.max(64 * 1000 * 1000), Ordering::Relaxed);
}

/// Apply Settings > Audio (buffer-ahead target, in bytes). The fetcher
/// never runs with less than the buffering resume threshold
/// (transport::RESUME_AHEAD) so that threshold is always reachable; the
/// settings conversion (256 KiB per second) keeps the whole 1-30 s slider
/// range above this floor.
pub fn set_max_ahead_bytes(v: u64) {
    MAX_AHEAD_SETTING.store(v.max(crate::transport::RESUME_AHEAD), Ordering::Relaxed);
}

fn max_ahead_bytes() -> u64 {
    MAX_AHEAD_SETTING.load(Ordering::Relaxed)
}

fn audio_filter() -> FormatFilter {
    FormatFilter {
        format_type: FormatType::AudioOnly,
        quality: QualityPreference::Highest,
        container: Some("mp4".to_string()),
    }
}

pub struct ProviderHandle {
    pub cmd: UnboundedSender<Command>,
    pub events: UnboundedReceiver<Event>,
}

fn sanitize(id: &str) -> String {
    id.chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn parse_content_range_total(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    let value = headers.get("content-range")?.to_str().ok()?;
    value.rsplit('/').next()?.trim().parse().ok()
}

/// Delete oldest cached .mp4 files (never `keep`) until the cache is
/// within CACHE_CAP_BYTES.
fn enforce_cache_cap(cache_dir: &Path, keep: &Path) {
    let Ok(entries) = std::fs::read_dir(cache_dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, u64, std::time::SystemTime)> = Vec::new();
    let mut total: u64 = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().map(|e| e != "mp4").unwrap_or(true) {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            total += meta.len();
            files.push((
                path,
                meta.len(),
                meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH),
            ));
        }
    }
    files.sort_by_key(|(_, _, modified)| *modified);
    for (path, len, _) in files {
        if total <= CACHE_CAP_SETTING.load(Ordering::Relaxed) {
            break;
        }
        if path == keep {
            continue;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

/// Resolved stream URLs per video id, with their expiry (unix seconds).
/// Signed URLs are valid for hours, so a replay or a prefetched next track
/// skips the extra network round trip before the first byte.
type UrlCache = Arc<std::sync::Mutex<std::collections::HashMap<String, (String, u64)>>>;

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

async fn resolve_stream_url(
    yt: &Innertube,
    track: &TrackItem,
    cache: &UrlCache,
) -> Result<String, String> {
    let now = now_secs();
    if let Ok(mut c) = cache.lock() {
        match c.get(&track.video_id) {
            // A minute of margin: never hand out a URL about to expire.
            Some((url, expires)) if *expires > now + 60 => return Ok(url.clone()),
            Some(_) => {
                c.remove(&track.video_id);
            }
            None => {}
        }
    }
    // Generic player URL (not the YTMUSIC-client one): Spike C showed
    // ranges beyond 1 MiB return 403 on the music-client URL.
    let started = Instant::now();
    let url = yt
        .get_stream_url(&track.video_id, &audio_filter())
        .await
        .map_err(|e| format!("stream resolve: {e}"))?;
    if let Ok(mut c) = cache.lock() {
        c.insert(
            track.video_id.clone(),
            (url.clone(), url_expiry(&url).unwrap_or(now + 3600)),
        );
    }
    logging::audio(format!(
        "resolved stream URL in {} ms",
        started.elapsed().as_millis()
    ));
    Ok(url)
}

/// Signed stream URLs carry `expire=<unix seconds>`. Log only that value,
/// never the URL itself (it is a signed, sensitive link).
fn url_expiry(url: &str) -> Option<u64> {
    url.split(['&', '?'])
        .find_map(|part| part.strip_prefix("expire="))
        .and_then(|v| v.parse().ok())
}

fn backoff(attempt: u32) -> Duration {
    Duration::from_millis(250u64.saturating_mul(1 << (attempt.saturating_sub(1)).min(4)))
}

/// Browser-like client for googlevideo range requests. The innertube
/// session client 403s on some stream URLs; the old range reader used this
/// UA successfully, so the stream fetch keeps it.
fn stream_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .connect_timeout(Duration::from_secs(10))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36")
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

/// Fill a `StreamBuffer` from the network. Runs on the provider's tokio
/// runtime, never on the audio thread. Retries a bounded number of times,
/// re-resolves the URL on 401/403/410, and reports the final failure into
/// the buffer so the UI can recover and resume.
async fn fetch_stream(
    yt: Innertube,
    track: TrackItem,
    buffer: Arc<StreamBuffer>,
    mut url: String,
    url_cache: UrlCache,
) {
    let mut fetcher = match Fetcher::open(&buffer) {
        Ok(f) => f,
        Err(e) => {
            // Signal the buffer: without this the reader waits forever on a
            // fetcher that will never run.
            logging::audio_always(format!("stream fetcher open failed: {e}"));
            buffer.fail(format!("stream buffer unavailable: {e}"));
            return;
        }
    };
    if let Some(expire) = url_expiry(&url) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        logging::audio_always(format!(
            "stream URL expires in {} s",
            expire.saturating_sub(now)
        ));
    }
    let mut failures = 0u32;
    let client = stream_client();
    loop {
        let Some(task) = fetcher.next_task(max_ahead_bytes()) else {
            if fetcher.is_finished() {
                break;
            }
            fetcher.wait_for_work(Duration::from_millis(250));
            continue;
        };
        let started = Instant::now();
        let resp = client
            .get(&url)
            .header("Range", format!("bytes={}-{}", task.start, task.end))
            .send()
            .await;
        match resp {
            Ok(resp) => {
                let status = resp.status();
                if let Some(total) = parse_content_range_total(resp.headers()) {
                    fetcher.set_total(total);
                }
                if status.as_u16() == 416 {
                    // Asked past the end: the stream is complete.
                    fetcher.set_total(task.start);
                    continue;
                }
                if !status.is_success() && status.as_u16() != 206 {
                    failures += 1;
                    let body = resp.text().await.unwrap_or_default();
                    logging::audio_always(format!(
                        "range {} status {} after {} ms: {}",
                        task.start,
                        status,
                        started.elapsed().as_millis(),
                        body.chars().take(160).collect::<String>()
                    ));
                    if failures > 3 {
                        fetcher.fail(format!("stream fetch failed: {status}"));
                        break;
                    }
                    if matches!(status.as_u16(), 401 | 403 | 410) {
                        fetcher.set_reconnecting();
                        // Drop the stale entry so the re-resolve really hits the network.
                        if let Ok(mut c) = url_cache.lock() {
                            c.remove(&track.video_id);
                        }
                        match resolve_stream_url(&yt, &track, &url_cache).await {
                            Ok(fresh) => {
                                url = fresh;
                                fetcher.set_filling();
                                logging::audio_always("re-resolved stream URL");
                            }
                            Err(e) => {
                                // No usable URL: report the failure so the
                                // controller can fall back or offer Retry.
                                logging::audio_always(format!("re-resolve failed: {e}"));
                                fetcher.fail(format!("stream URL unavailable: {e}"));
                                break;
                            }
                        }
                    }
                    fetcher.wait_for_work(backoff(failures));
                    continue;
                }
                match resp.bytes().await {
                    Ok(bytes) if !bytes.is_empty() => {
                        logging::audio(format!(
                            "range {}..{} status {} bytes {} in {} ms",
                            task.start,
                            task.start + bytes.len() as u64,
                            status,
                            bytes.len(),
                            started.elapsed().as_millis()
                        ));
                        if let Err(e) = fetcher.write(task, &bytes) {
                            fetcher.fail(format!("spool write: {e}"));
                            break;
                        }
                        failures = 0;
                    }
                    _ => {
                        failures += 1;
                        if failures > 3 {
                            fetcher.fail("stream body ended early");
                            break;
                        }
                        fetcher.wait_for_work(backoff(failures));
                    }
                }
            }
            Err(e) => {
                failures += 1;
                logging::audio_always(format!("range {} network error: {e}", task.start));
                if failures > 3 {
                    fetcher.fail(format!("stream network error: {e}"));
                    break;
                }
                fetcher.wait_for_work(backoff(failures));
            }
        }
    }
    logging::audio_always("stream fetcher stopped");
}

async fn download_track(
    yt: &Innertube,
    track: &TrackItem,
    cache_dir: &Path,
    ev: &UnboundedSender<Event>,
    url_cache: &UrlCache,
) -> Result<PathBuf, String> {
    let file = cache_dir.join(format!("{}.mp4", sanitize(&track.video_id)));
    if let Ok(meta) = std::fs::metadata(&file) {
        if meta.len() > 1024 {
            return Ok(file);
        }
    }
    std::fs::create_dir_all(cache_dir).map_err(|e| format!("cache dir: {e}"))?;
    let part = cache_dir.join(format!("{}.mp4.part", sanitize(&track.video_id)));
    let filter = audio_filter();

    let client = stream_client();
    let mut last_err = String::new();
    for _attempt in 0..2 {
        let url = resolve_stream_url(yt, track, url_cache).await?;
        let mut out = std::fs::File::create(&part).map_err(|e| format!("cache file: {e}"))?;
        use std::io::Write;
        let mut offset: u64 = 0;
        let chunk: u64 = 1 << 20;
        let mut total: Option<u64> = None;
        let mut failed = false;
        loop {
            let end = offset + chunk - 1;
            let resp = match client
                .get(&url)
                .header("Range", format!("bytes={offset}-{end}"))
                .send()
                .await
            {
                Ok(r) => r,
                Err(e) => {
                    last_err = format!("download: {e}");
                    failed = true;
                    break;
                }
            };
            if total.is_none() {
                total = parse_content_range_total(resp.headers());
            }
            let status = resp.status();
            if status.as_u16() == 416 && offset > 0 {
                break;
            }
            if !status.is_success() && status.as_u16() != 206 {
                if matches!(status.as_u16(), 401 | 403 | 410) {
                    if let Ok(mut c) = url_cache.lock() {
                        c.remove(&track.video_id);
                    }
                }
                last_err = format!("download status {status} at byte {offset}");
                failed = true;
                break;
            }
            match resp.bytes().await {
                Ok(bytes) if !bytes.is_empty() => {
                    if out.write_all(&bytes).is_err() {
                        last_err = "cache write failed".to_string();
                        failed = true;
                        break;
                    }
                    offset += bytes.len() as u64;
                    let _ = ev.send(Event::LoadProgress {
                        video_id: track.video_id.clone(),
                        downloaded: offset,
                        total,
                    });
                    if total.is_some_and(|t| offset >= t) {
                        break;
                    }
                }
                Ok(_) => break,
                Err(e) => {
                    last_err = format!("download body: {e}");
                    failed = true;
                    break;
                }
            }
        }
        drop(out);
        if !failed && offset > 1024 {
            std::fs::rename(&part, &file).map_err(|e| format!("cache rename: {e}"))?;
            enforce_cache_cap(cache_dir, &file);
            return Ok(file);
        }
        let _ = std::fs::remove_file(&part);
    }
    // Fallback: sequential whole-stream download (no Range). Observed
    // googlevideo returning 403 on later ranges for some sessions/URLs
    // while download() returns the full file (Spike C, 2026-12-17).
    if let Ok(resp) = yt.download(&track.video_id, &filter).await {
        if resp.status().is_success() {
            if let Ok(bytes) = resp.bytes().await {
                if bytes.len() > 1024 {
                    let part = cache_dir.join(format!("{}.mp4.part", sanitize(&track.video_id)));
                    if std::fs::write(&part, &bytes).is_ok() {
                        if let Ok(()) = std::fs::rename(&part, &file) {
                            enforce_cache_cap(cache_dir, &file);
                            return Ok(file);
                        }
                    }
                }
            }
        }
    }
    Err(format!("stream download failed: {last_err}"))
}

/// Download + decode + downscale a thumbnail to `size`x`size` RGBA. None
/// on any failure.
async fn fetch_artwork(yt: &Innertube, url: &str, size: u32) -> Option<(u32, u32, Vec<u8>)> {
    let resp = yt.session.http_client.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    let img = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    let img = img.resize_exact(size, size, image::imageops::FilterType::Triangle);
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    Some((w, h, rgba.into_raw()))
}

/// Rewrite a thumbnail URL's trailing size spec (`=w120-h120-l90-rj`) to a
/// large one. Best effort: URLs without a recognizable spec are unchanged
/// (the CDN then serves its default, still better than the 96px row art).
fn hi_res_thumbnail(url: &str) -> String {
    let Some(eq) = url.rfind('=') else {
        return url.to_string();
    };
    let spec = &url[eq + 1..];
    let mut parts = spec.split('-');
    let (Some(w), Some(h)) = (parts.next(), parts.next()) else {
        return url.to_string();
    };
    if !w.starts_with('w') || !h.starts_with('h') {
        return url.to_string();
    }
    let mut out = format!("{}=w544-h544", &url[..eq]);
    for rest in parts {
        out.push('-');
        out.push_str(rest);
    }
    out
}

#[derive(serde::Deserialize)]
struct YamlWord {
    text: String,
    start_ms: Option<u64>,
}

#[derive(serde::Deserialize)]
struct YamlLine {
    text: String,
    start_ms: Option<u64>,
    #[serde(default)]
    words: Vec<YamlWord>,
}

#[derive(serde::Deserialize)]
struct YamlDoc {
    lines: Vec<YamlLine>,
}

fn parse_lyricsfile(text: &str) -> Option<Vec<LyricLine>> {
    let doc: YamlDoc = serde_yaml::from_str(text).ok()?;
    let mut out = Vec::new();
    for line in doc.lines {
        // Skip lines without a start instead of discarding the whole parse.
        let Some(start_ms) = line.start_ms else {
            continue;
        };
        let words = line
            .words
            .iter()
            .map(|w| LyricWord {
                start: w.start_ms.unwrap_or(start_ms) as f64 / 1000.0,
                text: w.text.clone(),
            })
            .collect();
        out.push(LyricLine {
            start: start_ms as f64 / 1000.0,
            text: line.text,
            words,
        });
    }
    (!out.is_empty()).then_some(out)
}

fn parse_tag(s: &str) -> Option<(f64, usize)> {
    // "[mm:ss.xx]rest" -> (seconds, bytes consumed including brackets)
    let inner_end = s.find(']')?;
    let inner = &s[1..inner_end];
    let (min_s, sec_s) = inner.split_once(':')?;
    let mins: f64 = min_s.trim().parse().ok()?;
    let (secs_s, frac) = match sec_s.split_once('.') {
        Some((a, b)) => (a, b),
        None => (sec_s, ""),
    };
    let secs: f64 = secs_s.trim().parse().ok()?;
    let frac_val: f64 = if frac.is_empty() {
        0.0
    } else {
        let digits: String = frac.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() {
            return None;
        }
        digits.parse::<f64>().ok()? / 10f64.powi(digits.len() as i32)
    };
    Some((mins * 60.0 + secs + frac_val, inner_end + 1))
}

fn parse_lrc(text: &str) -> Vec<LyricLine> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let mut rest = raw;
        let mut starts = Vec::new();
        while rest.starts_with('[') {
            match parse_tag(rest) {
                Some((t, n)) => {
                    starts.push(t);
                    rest = &rest[n..];
                }
                None => break,
            }
        }
        let line_text = rest.trim();
        if line_text.is_empty() {
            continue;
        }
        for start in starts {
            out.push(LyricLine {
                start,
                text: line_text.to_string(),
                words: Vec::new(),
            });
        }
    }
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    out
}

async fn fetch_lyrics(yt: &Innertube, track: &TrackItem) -> Option<LyricsData> {
    let dur_string;
    let mut params: Vec<(&str, &str)> = vec![
        ("track_name", track.title.as_str()),
        ("artist_name", track.artist.as_str()),
    ];
    if let Some(album) = &track.album {
        params.push(("album_name", album.as_str()));
    }
    if let Some(d) = track.duration_secs {
        if (1..=3600).contains(&d) {
            dur_string = d.to_string();
            params.push(("duration", dur_string.as_str()));
        }
    }
    let resp = yt
        .session
        .http_client
        .get("https://lrclib.net/api/get")
        .query(&params)
        .header("User-Agent", "oopylo/0.1 (personal music client)")
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    if v.get("instrumental").and_then(|x| x.as_bool()) == Some(true) {
        return Some(LyricsData::Instrumental);
    }
    if v.get("hasWordSync").and_then(|x| x.as_bool()) == Some(true) {
        if let Some(yaml) = v.get("lyricsfile").and_then(|x| x.as_str()) {
            if let Some(lines) = parse_lyricsfile(yaml) {
                if !lines.is_empty() {
                    return Some(LyricsData::Timed(lines));
                }
            }
        }
    }
    if let Some(synced) = v.get("syncedLyrics").and_then(|x| x.as_str()) {
        let lines = parse_lrc(synced);
        if !lines.is_empty() {
            return Some(LyricsData::Timed(lines));
        }
    }
    if let Some(plain) = v.get("plainLyrics").and_then(|x| x.as_str()) {
        if !plain.trim().is_empty() {
            return Some(LyricsData::Plain(plain.to_string()));
        }
    }
    None
}

/// Serialize lyrics for a downloaded .lrc sidecar (line timings;
/// word timings round-trip to plain line text on load).
pub(crate) fn serialize_lyrics(data: &LyricsData) -> String {
    match data {
        LyricsData::Instrumental => "[oopylo instrumental]\n".to_string(),
        LyricsData::Plain(text) => text.clone(),
        LyricsData::Timed(lines) => {
            let mut out = String::new();
            for line in lines {
                let total_cs = (line.start * 100.0).round() as i64;
                let mm = total_cs / 6000;
                let ss = (total_cs % 6000) / 100;
                let cs = total_cs % 100;
                out.push_str(&format!("[{mm:02}:{ss:02}.{cs:02}]{}", line.text));
                out.push('\n');
            }
            out
        }
    }
}

/// Parse a downloaded .lrc sidecar back into LyricsData.
pub(crate) fn parse_downloaded_lyrics(text: &str) -> LyricsData {
    if text.contains("[oopylo instrumental]") {
        return LyricsData::Instrumental;
    }
    let lines = parse_lrc(text);
    if !lines.is_empty() {
        return LyricsData::Timed(lines);
    }
    LyricsData::Plain(text.to_string())
}

pub fn spawn(cache_dir: PathBuf, downloads_dir: PathBuf) -> ProviderHandle {
    let (cmd_tx, mut cmd_rx) = unbounded_channel::<Command>();
    let (ev_tx, ev_rx) = unbounded_channel::<Event>();
    std::thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
        {
            Ok(r) => r,
            Err(_) => return,
        };
        runtime.block_on(async move {
            let yt = match Innertube::new().await {
                Ok(c) => c,
                Err(e) => {
                    let _ = ev_tx.send(Event::Failed(format!("Provider init failed: {e}")));
                    return;
                }
            };
            // Every command runs as its own task: a slow artwork fetch or
            // download never blocks a click-to-play behind it.
            let url_cache: UrlCache = Arc::new(std::sync::Mutex::new(Default::default()));
            while let Some(cmd) = cmd_rx.recv().await {
                let yt = yt.clone();
                let ev = ev_tx.clone();
                let cache = cache_dir.clone();
                let downloads = downloads_dir.clone();
                let url_cache = Arc::clone(&url_cache);
                tokio::spawn(async move {
                    match cmd {
                        Command::Search(query) => {
                            match yt
                                .search_music(&query, Some(MusicSearchFilter::Songs))
                                .await
                            {
                                Ok(r) => {
                                    let tracks: Vec<TrackItem> = r
                                        .songs
                                        .iter()
                                        .map(|s| TrackItem {
                                            video_id: s.video_id.clone(),
                                            title: s.title.clone(),
                                            artist: s
                                                .artists
                                                .iter()
                                                .map(|a| a.name.as_str())
                                                .collect::<Vec<_>>()
                                                .join(", "),
                                            album: s.album.as_ref().map(|a| a.title.clone()),
                                            duration_secs: s
                                                .duration
                                                .as_deref()
                                                .and_then(TrackItem::parse_duration),
                                            duration: s.duration.clone(),
                                            artwork: s.thumbnail.clone(),
                                        })
                                        .collect();
                                    let _ = ev.send(Event::SearchDone(tracks));
                                }
                                Err(e) => {
                                    let _ = ev.send(Event::Failed(format!("Search failed: {e}")));
                                }
                            }
                        }
                        Command::OpenStream(track) => {
                            // A fully cached track plays from disk instantly:
                            // no URL resolve, no stream, no first-byte wait.
                            let cached = cache.join(format!("{}.mp4", sanitize(&track.video_id)));
                            if let Ok(meta) = std::fs::metadata(&cached) {
                                if meta.len() > 1024 {
                                    let _ = ev.send(Event::TrackReady {
                                        video_id: track.video_id.clone(),
                                        path: cached,
                                    });
                                    return;
                                }
                            }
                            match resolve_stream_url(&yt, &track, &url_cache).await {
                                Ok(url) => {
                                    let spool =
                                        cache.join(format!("{}.stream", sanitize(&track.video_id)));
                                    match StreamBuffer::create(spool) {
                                        Ok(buffer) => {
                                            // Start fetching BEFORE telling the
                                            // UI, then wait until the decoder
                                            // header is local: constructing
                                            // the decoder on the event loop
                                            // froze the app until first bytes.
                                            let yt2 = yt.clone();
                                            let track2 = track.clone();
                                            let b2 = buffer.clone();
                                            let url2 = url.clone();
                                            let uc = Arc::clone(&url_cache);
                                            tokio::spawn(async move {
                                                fetch_stream(yt2, track2, b2, url2, uc).await
                                            });
                                            let b3 = buffer.clone();
                                            let _ = tokio::task::spawn_blocking(move || {
                                                b3.wait_prefetched(
                                                    192 * 1024,
                                                    Duration::from_secs(8),
                                                )
                                            })
                                            .await;
                                            let _ = ev.send(Event::StreamOpened {
                                                video_id: track.video_id.clone(),
                                                buffer,
                                            });
                                        }
                                        Err(e) => {
                                            let _ = ev.send(Event::TrackFailed {
                                                video_id: track.video_id.clone(),
                                                message: format!("stream buffer: {e}"),
                                            });
                                        }
                                    }
                                }
                                Err(message) => {
                                    let _ = ev.send(Event::TrackFailed {
                                        video_id: track.video_id.clone(),
                                        message,
                                    });
                                }
                            }
                        }
                        Command::LoadDownload(track) => {
                            let event =
                                match download_track(&yt, &track, &cache, &ev, &url_cache).await {
                                    Ok(path) => Event::TrackReady {
                                        video_id: track.video_id.clone(),
                                        path,
                                    },
                                    Err(message) => Event::TrackFailed {
                                        video_id: track.video_id.clone(),
                                        message,
                                    },
                                };
                            let _ = ev.send(event);
                        }
                        Command::DownloadTrack(track) => {
                            let result = async {
                                let cached =
                                    download_track(&yt, &track, &cache, &ev, &url_cache).await?;
                                std::fs::create_dir_all(&downloads)
                                    .map_err(|e| format!("downloads dir: {e}"))?;
                                let file_name = format!("{}.mp4", sanitize(&track.video_id));
                                let dest = downloads.join(&file_name);
                                let size_bytes =
                                    std::fs::metadata(&cached).map(|m| m.len()).unwrap_or(0);
                                if cached != dest {
                                    std::fs::copy(&cached, &dest)
                                        .map_err(|e| format!("download copy: {e}"))?;
                                }
                                // Lyrics sidecar next to the audio so the
                                // lyrics view works offline for downloads.
                                // Line timings only (word timings are a
                                // network-fetch enhancement).
                                let lyrics_file_name = match fetch_lyrics(&yt, &track).await {
                                    Some(data) => {
                                        let name = format!("{}.lrc", sanitize(&track.video_id));
                                        let text = serialize_lyrics(&data);
                                        if std::fs::write(downloads.join(&name), text).is_ok() {
                                            Some(name)
                                        } else {
                                            None
                                        }
                                    }
                                    None => None,
                                };
                                Ok::<_, String>((file_name, lyrics_file_name, size_bytes))
                            }
                            .await;
                            let event = match result {
                                Ok((file_name, lyrics_file_name, size_bytes)) => {
                                    Event::DownloadDone {
                                        video_id: track.video_id.clone(),
                                        file_name,
                                        lyrics_file_name,
                                        size_bytes,
                                    }
                                }
                                Err(message) => Event::DownloadFailed {
                                    video_id: track.video_id.clone(),
                                    message,
                                },
                            };
                            let _ = ev.send(event);
                        }
                        Command::Artwork(track) => {
                            if let Some(url) = track.artwork.clone() {
                                // Always reply (width 0 = failure) so the
                                // UI pending counter cannot hang.
                                let (w, h, rgba) = fetch_artwork(&yt, &url, 96).await.unwrap_or((
                                    0,
                                    0,
                                    Vec::new(),
                                ));
                                let _ = ev.send(Event::Artwork {
                                    video_id: track.video_id.clone(),
                                    width: w,
                                    height: h,
                                    rgba,
                                });
                            }
                        }
                        Command::HeroArtwork(track) => {
                            if let Some(url) = track.artwork.clone() {
                                let big = hi_res_thumbnail(&url);
                                let (w, h, rgba) = fetch_artwork(&yt, &big, 512).await.unwrap_or((
                                    0,
                                    0,
                                    Vec::new(),
                                ));
                                let _ = ev.send(Event::HeroArtwork {
                                    video_id: track.video_id.clone(),
                                    width: w,
                                    height: h,
                                    rgba,
                                });
                            }
                        }
                        Command::Lyrics(track) => {
                            let data = fetch_lyrics(&yt, &track).await;
                            let _ = ev.send(Event::LyricsReady {
                                video_id: track.video_id.clone(),
                                data,
                            });
                        }
                        Command::Prefetch(track) => {
                            // Warm the URL cache for the likely next track;
                            // a failure is silent (the real open retries).
                            let _ = resolve_stream_url(&yt, &track, &url_cache).await;
                        }
                        Command::Related(track) => {
                            let query = format!("{} radio", track.artist);
                            let mut tracks: Vec<TrackItem> = match yt
                                .search_music(&query, Some(MusicSearchFilter::Songs))
                                .await
                            {
                                Ok(r) => r
                                    .songs
                                    .iter()
                                    .map(|s| TrackItem {
                                        video_id: s.video_id.clone(),
                                        title: s.title.clone(),
                                        artist: s
                                            .artists
                                            .iter()
                                            .map(|a| a.name.as_str())
                                            .collect::<Vec<_>>()
                                            .join(", "),
                                        album: s.album.as_ref().map(|a| a.title.clone()),
                                        duration_secs: s
                                            .duration
                                            .as_deref()
                                            .and_then(TrackItem::parse_duration),
                                        duration: s.duration.clone(),
                                        artwork: s.thumbnail.clone(),
                                    })
                                    .collect(),
                                Err(_) => Vec::new(),
                            };
                            if tracks.is_empty() && !track.artist.trim().is_empty() {
                                if let Ok(r) = yt
                                    .search_music(&track.artist, Some(MusicSearchFilter::Songs))
                                    .await
                                {
                                    tracks = r
                                        .songs
                                        .iter()
                                        .map(|s| TrackItem {
                                            video_id: s.video_id.clone(),
                                            title: s.title.clone(),
                                            artist: s
                                                .artists
                                                .iter()
                                                .map(|a| a.name.as_str())
                                                .collect::<Vec<_>>()
                                                .join(", "),
                                            album: s.album.as_ref().map(|a| a.title.clone()),
                                            duration_secs: s
                                                .duration
                                                .as_deref()
                                                .and_then(TrackItem::parse_duration),
                                            duration: s.duration.clone(),
                                            artwork: s.thumbnail.clone(),
                                        })
                                        .collect();
                                }
                            }
                            let _ = ev.send(Event::RelatedResults {
                                for_video_id: track.video_id.clone(),
                                tracks,
                            });
                        }
                    }
                });
            }
        });
    });
    ProviderHandle {
        cmd: cmd_tx,
        events: ev_rx,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_lrc_lines_and_tags() {
        let lines =
            parse_lrc("[00:12.50]Hello world\n[01:03.25][02:00.00]Repeated\nno tag\n[00:01.00] ");
        assert_eq!(lines.len(), 3);
        assert!((lines[0].start - 12.5).abs() < 1e-9);
        assert_eq!(lines[0].text, "Hello world");
        assert!((lines[1].start - 63.25).abs() < 1e-9);
        assert!((lines[2].start - 120.0).abs() < 1e-9);
        assert_eq!(lines[1].text, "Repeated");
    }

    #[test]
    fn lyrics_serialize_roundtrip() {
        let data = LyricsData::Timed(vec![
            LyricLine {
                start: 12.5,
                text: "Hello world".to_string(),
                words: Vec::new(),
            },
            LyricLine {
                start: 63.25,
                text: "Again".to_string(),
                words: Vec::new(),
            },
        ]);
        let text = serialize_lyrics(&data);
        assert!(text.contains("[00:12.50]Hello world"));
        assert!(text.contains("[01:03.25]Again"));
        match parse_downloaded_lyrics(&text) {
            LyricsData::Timed(lines) => {
                assert_eq!(lines.len(), 2);
                assert!((lines[0].start - 12.5).abs() < 1e-9);
                assert!((lines[1].start - 63.25).abs() < 1e-9);
            }
            _ => panic!("expected timed"),
        }
        assert!(matches!(
            parse_downloaded_lyrics("just words\nmore words"),
            LyricsData::Plain(_)
        ));
        assert!(matches!(
            parse_downloaded_lyrics("[oopylo instrumental]\n"),
            LyricsData::Instrumental
        ));
    }

    #[test]
    fn parse_lyricsfile_words() {
        let yaml = "version: '1.0'\nmetadata:\n  title: 'X'\nlines:\n  - text: 'A synchronized lyric line'\n    start_ms: 12000\n    end_ms: 15500\n    words:\n      - text: 'A '\n        start_ms: 12000\n      - text: 'line'\n        start_ms: 14000\n";
        let lines = parse_lyricsfile(yaml).expect("lyricsfile parses");
        assert_eq!(lines.len(), 1);
        assert!((lines[0].start - 12.0).abs() < 1e-9);
        assert_eq!(lines[0].words.len(), 2);
        assert_eq!(lines[0].words[1].text, "line");
        assert!((lines[0].words[1].start - 14.0).abs() < 1e-9);
    }
}
