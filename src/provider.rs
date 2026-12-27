use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use innertube_rs::{
    FormatFilter, FormatType, Innertube, MusicHomeItem, MusicResponsiveListItemNode,
    MusicSearchFilter, MusicTrackItem, NodeListExt, QualityPreference, SessionOptions,
};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

use crate::logging;
use crate::stream::{Fetcher, StreamBuffer};
use crate::track::{LyricLine, LyricWord, LyricsData, TrackItem};

/// Music-source boundary: everything YouTube-specific lives in this module
/// behind TrackItem/Event types, so the source can be swapped without
/// touching UI/playback code (see DEC-0008/0009).
pub enum Command {
    /// Live search carries a monotonically increasing sequence number so
    /// out-of-order responses (each command runs as its own task) can be
    /// dropped instead of overwriting newer keystrokes' results.
    Search(String, u64),
    SearchAlbums(String, u64),
    SearchArtists(String, u64),
    /// Open an album page by browse id (MPREb_...): tracklist + metadata.
    OpenAlbum(String),
    /// Open an artist page by artist id (UC...): top songs + albums.
    OpenArtist(String),
    /// Cover artwork for an album page header.
    AlbumCover {
        browse_id: String,
        url: String,
    },
    /// Open a buffered stream for playback: resolve a URL, create the
    /// shared buffer and start its fetcher. Playback starts from the buffer.
    OpenStream(TrackItem),
    /// Download the whole track to the local cache (fallback path).
    LoadDownload(TrackItem),
    /// Download the track into the downloads dir (+ its lyrics as .lrc,
    /// using this source order).
    DownloadTrack(TrackItem, Vec<crate::settings::LyricsProvider>),
    Artwork(TrackItem),
    /// High-resolution artwork for the big views (Now Playing, lyrics).
    HeroArtwork(TrackItem),
    /// Fetch lyrics, trying these sources in order.
    Lyrics(TrackItem, Vec<crate::settings::LyricsProvider>),
    /// Warm the stream-URL cache for a likely next track (no audio work).
    Prefetch(TrackItem),
    /// Country charts for Home ("Popular in <region>"): the source's
    /// explore/charts page as served for the session's region.
    Explore,
    /// The YouTube Music Home feed (what EchoMusic's Home shows):
    /// region/account-localized shelves of tracks, albums, artists and
    /// playlists.
    HomeFeed,
    /// Append the next page of the Home feed.
    HomeFeedMore(String),
    /// Fetch songs related to the currently playing track for Smart Queue.
    /// `round` rotates the batch so replaying the same song yields a
    /// different set of additions each time; `taste` is the user's strongest
    /// artists (normalized key, weight) from the local library.
    Related(TrackItem, u64, Vec<(String, u32)>, bool),
    /// Replace the persisted sibling overrides: (original video id, the
    /// video id the user chose to play instead). Stream resolution, the
    /// cache and downloads use the chosen source; track identity in the
    /// UI stays the original (PLAN.md section 7 rule 3).
    SetOverrides(Vec<(String, String)>),
}

pub enum Event {
    SearchDone {
        seq: u64,
        tracks: Vec<TrackItem>,
    },
    AlbumsDone {
        seq: u64,
        albums: Vec<crate::track::AlbumRef>,
    },
    ArtistsDone {
        seq: u64,
        artists: Vec<crate::track::ArtistRef>,
    },
    /// A search (by `seq`) failed; sequenced like the Done events so a
    /// stale failure cannot clobber a newer search's status.
    SearchFailed {
        seq: u64,
        message: String,
    },
    AlbumLoaded {
        browse_id: String,
        title: String,
        artist: Option<String>,
        year: Option<String>,
        thumbnail: Option<String>,
        tracks: Vec<TrackItem>,
    },
    ArtistLoaded {
        browse_id: String,
        name: String,
        subscribers: Option<String>,
        thumbnail: Option<String>,
        top: Vec<TrackItem>,
        albums: Vec<crate::track::AlbumRef>,
    },
    AlbumArt {
        browse_id: String,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    Failed(String),
    /// An album or artist page failed to load; playback is unaffected.
    BrowseFailed(String),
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
    /// Country charts (top songs for the session region) for Home.
    ExploreResults(Vec<TrackItem>),
    /// A page of the YouTube Music Home feed. `append` distinguishes the
    /// "Show more" continuation from a fresh load.
    HomeFeedDone {
        shelves: Vec<HomeShelf>,
        continuation: Option<String>,
        append: bool,
    },
    HomeFeedFailed(String),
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

/// Whether `yt-dlp` was found on PATH at startup (optional external
/// resolver, DEC-0036). False keeps the native-only path.
static YT_DLP_AVAILABLE: AtomicBool = AtomicBool::new(false);

/// Scan PATH once for the yt-dlp executable (no subprocess at startup).
fn find_yt_dlp() -> bool {
    let Some(paths) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&paths).any(|dir| {
        ["yt-dlp.exe", "yt-dlp"]
            .iter()
            .any(|n| dir.join(n).is_file())
    })
}

/// Whether the optional yt-dlp resolver is available (Settings shows it).
pub fn yt_dlp_installed() -> bool {
    YT_DLP_AVAILABLE.load(Ordering::Relaxed)
}

/// First http(s) line of `yt-dlp -g` output.
fn first_stream_url(stdout: &str) -> Option<String> {
    stdout
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("http"))
        .map(str::to_string)
}

fn yt_dlp_stream_url_available() -> bool {
    YT_DLP_AVAILABLE.load(Ordering::Relaxed)
}

/// Resolve a playable audio URL with yt-dlp when it is installed. yt-dlp
/// tracks YouTube's client/signature changes, which the pinned native
/// client can miss; it is only a fallback. None when unavailable or failed.
async fn yt_dlp_stream_url(video_id: &str) -> Option<String> {
    if !YT_DLP_AVAILABLE.load(Ordering::Relaxed) {
        return None;
    }
    let watch = format!("https://music.youtube.com/watch?v={video_id}");
    let mut cmd = tokio::process::Command::new("yt-dlp");
    cmd.args([
        "-g",
        "--no-playlist",
        "--no-warnings",
        // m4a keeps the MP4/AAC path the decoder supports (no Opus).
        "-f",
        "140/bestaudio[ext=m4a]",
        &watch,
    ])
    .stdin(std::process::Stdio::null())
    .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flash
    let out = tokio::time::timeout(Duration::from_secs(25), cmd.output())
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    first_stream_url(&String::from_utf8_lossy(&out.stdout))
}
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

/// Delete oldest cached `.mp4` and `.stream` files (never `keep`) until the
/// cache is within CACHE_CAP_BYTES.
fn enforce_cache_cap(cache_dir: &Path, keep: &Path) {
    let Ok(entries) = std::fs::read_dir(cache_dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, u64, std::time::SystemTime)> = Vec::new();
    let mut total: u64 = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let is_cache_file = matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("mp4" | "stream")
        );
        if !is_cache_file {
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

/// Remove leftover `.stream` spool files from previous sessions on startup.
fn cleanup_stale_spools(cache_dir: &Path) {
    let Ok(entries) = std::fs::read_dir(cache_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("stream") {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// Resolved stream URLs per video id, with their expiry (unix seconds).
/// Signed URLs are valid for hours, so a replay or a prefetched next track
/// skips the extra network round trip before the first byte.
type UrlCache = Arc<std::sync::Mutex<std::collections::HashMap<String, (String, u64)>>>;

/// User sibling overrides: original video id -> source id to play instead.
type Overrides = Arc<std::sync::Mutex<std::collections::HashMap<String, String>>>;

/// Per-seed memory of tracks already handed to Smart Queue, so a replay of
/// the same song serves fresh material instead of the same batch.
type ServedMemory = Arc<std::sync::Mutex<std::collections::HashMap<String, Vec<String>>>>;

/// A YT Music radio that can be continued: its queue playlist, the next
/// page token and the songs it has produced.
struct RadioSession {
    playlist: String,
    token: String,
    members: std::collections::HashSet<String>,
}

type RadioSessions = Arc<std::sync::Mutex<Vec<RadioSession>>>;

/// The video id actually played for `id`: the user's override when one
/// exists, otherwise the id itself.
fn effective_id(overrides: &Overrides, id: &str) -> String {
    overrides
        .lock()
        .ok()
        .and_then(|m| m.get(id).cloned())
        .unwrap_or_else(|| id.to_string())
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

async fn resolve_stream_url(
    yt: &Innertube,
    video_id: &str,
    cache: &UrlCache,
) -> Result<String, String> {
    let now = now_secs();
    if let Ok(mut c) = cache.lock() {
        match c.get(video_id) {
            // A minute of margin: never hand out a URL about to expire.
            Some((url, expires)) if *expires > now + 60 => return Ok(url.clone()),
            Some(_) => {
                c.remove(video_id);
            }
            None => {}
        }
    }
    // Generic player URL (not the YTMUSIC-client one): Spike C showed
    // ranges beyond 1 MiB return 403 on the music-client URL.
    let started = Instant::now();
    let url = match yt.get_stream_url(video_id, &audio_filter()).await {
        Ok(u) if !yt_dlp_stream_url_available() || stream_url_answers(&u).await => u,
        // Refused or failed: anonymous visionOS player, then yt-dlp.
        primary => {
            let mut fallback = match anon_player_url(video_id).await {
                Some(u) if stream_url_answers(&u).await => Some(u),
                _ => None,
            };
            if fallback.is_none() {
                fallback = yt_dlp_stream_url(video_id).await;
            }
            match (fallback, primary) {
                (Some(u), _) | (None, Ok(u)) => u,
                (None, Err(e)) => return Err(format!("stream resolve: {e}")),
            }
        }
    };
    if let Ok(mut c) = cache.lock() {
        c.insert(
            video_id.to_string(),
            (url.clone(), url_expiry(&url).unwrap_or(now + 3600)),
        );
    }
    logging::audio(format!(
        "resolved stream URL in {} ms",
        started.elapsed().as_millis()
    ));
    Ok(url)
}

const VISIONOS_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";

/// Anonymous InnerTube call as the visionOS client, which answers with
/// direct (uncyphered) audio URLs. Client identity follows EchoMusic.
async fn anon_call(
    endpoint: &str,
    visitor: Option<&str>,
    mut payload: serde_json::Value,
) -> Option<serde_json::Value> {
    payload["context"] = serde_json::json!({ "client": {
        "clientName": "VISIONOS", "clientVersion": "1.02",
        "deviceMake": "Apple", "deviceModel": "RealityDevice17,1",
        "osName": "visionOS", "osVersion": "26.5.23O471",
        "userAgent": VISIONOS_UA, "hl": "en", "gl": "US",
    }});
    if let Some(v) = visitor {
        payload["context"]["client"]["visitorData"] = serde_json::json!(v);
    }
    let mut req = stream_client()
        .post(format!(
            "https://music.youtube.com/youtubei/v1/{endpoint}?prettyPrint=false"
        ))
        .timeout(Duration::from_secs(8))
        .header("Content-Type", "application/json")
        .header("User-Agent", VISIONOS_UA)
        .header("Origin", "https://music.youtube.com")
        .header("X-YouTube-Client-Name", "101")
        .header("X-YouTube-Client-Version", "1.02");
    if let Some(v) = visitor {
        req = req.header("X-Goog-Visitor-Id", v);
    }
    let text = req
        .body(payload.to_string())
        .send()
        .await
        .ok()?
        .text()
        .await
        .ok()?;
    serde_json::from_str(&text).ok()
}

async fn anon_player_url(video_id: &str) -> Option<String> {
    let visit = anon_call("visitor_id", None, serde_json::json!({})).await?;
    let visitor = visit.pointer("/responseContext/visitorData")?.as_str()?;
    let player = anon_call(
        "player",
        Some(visitor),
        serde_json::json!({ "videoId": video_id, "contentCheckOk": true, "racyCheckOk": true }),
    )
    .await?;
    if player.pointer("/playabilityStatus/status")?.as_str()? != "OK" {
        return None;
    }
    let formats: Vec<crate::ytm::AudioCandidate> = player
        .pointer("/streamingData/adaptiveFormats")?
        .as_array()?
        .iter()
        .filter_map(|f| {
            let mime = f.get("mimeType")?.as_str()?;
            // The decoder has no Opus support: AAC in MP4 only.
            if !mime.starts_with("audio/mp4") {
                return None;
            }
            Some(crate::ytm::AudioCandidate {
                url: f.get("url")?.as_str()?.to_string(),
                bitrate: f.get("bitrate").and_then(|b| b.as_i64()).unwrap_or(0) as i32,
                mime: mime.to_string(),
                is_drc: f.get("isDrc").and_then(|b| b.as_bool()).unwrap_or(false),
                default_track: f
                    .pointer("/audioTrack/audioIsDefault")
                    .and_then(|b| b.as_bool())
                    .unwrap_or(true),
            })
        })
        .collect();
    crate::ytm::pick_audio_stream(&formats).map(|f| f.url.clone())
}

async fn stream_url_answers(url: &str) -> bool {
    stream_client()
        .get(url)
        .header("Range", "bytes=0-0")
        .timeout(Duration::from_secs(6))
        .send()
        .await
        .is_ok_and(|r| r.status().is_success())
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
/// One shared client, so range requests reuse warm TLS connections.
fn stream_client() -> reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(build_stream_client).clone()
}

fn build_stream_client() -> reqwest::Client {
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
    video_id: String,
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
    // Reconnect cycles are counted separately from generic failures: a
    // server that keeps serving a few bytes between 403s would otherwise
    // reset `failures` forever and the UI could sit in "Reconnecting…".
    let mut reconnects = 0u32;
    // Transport errors get their own, longer budget: a short Wi-Fi drop
    // must not end the song.
    let mut net_failures = 0u32;
    // Size of the encoding being spooled; a different one must not be spliced in.
    let mut known_total: Option<u64> = None;
    // A fresh URL may point at a different encoding; never cache a splice.
    let mut reresolved = false;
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
        let generation = fetcher.seek_generation();
        let resp = client
            .get(&url)
            .header("Range", format!("bytes={}-{}", task.start, task.end))
            .send()
            .await;
        match resp {
            Ok(resp) => {
                let status = resp.status();
                if let Some(total) = parse_content_range_total(resp.headers()) {
                    if status.is_success() && known_total.is_some_and(|k| k != total) {
                        if let Ok(mut c) = url_cache.lock() {
                            c.remove(&video_id);
                        }
                        fetcher.fail("stream changed encoding".to_string());
                        break;
                    }
                    if status.is_success() {
                        known_total = Some(total);
                    }
                    fetcher.set_total(total);
                }
                if status.as_u16() == 416 {
                    // Asked past the end: the stream is complete.
                    fetcher.set_total(task.start);
                    continue;
                }
                if status.as_u16() == 200 && task.start > 0 {
                    // The server ignored the Range header: the body starts
                    // at byte 0 and would be written at the wrong offset.
                    failures += 1;
                    logging::audio_always(format!(
                        "range ignored at {} (200); retrying",
                        task.start
                    ));
                    if failures > 3 {
                        fetcher.fail("server ignored range requests".to_string());
                        break;
                    }
                    fetcher.wait_for_work(backoff(failures));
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
                    let rejected = matches!(status.as_u16(), 401 | 403 | 410);
                    if !rejected && failures > 6 {
                        fetcher.fail(format!("stream fetch failed: {status}"));
                        break;
                    }
                    if matches!(status.as_u16(), 401 | 403 | 410) {
                        reconnects += 1;
                        if reconnects > 8 {
                            logging::audio_always(format!(
                                "giving up after {reconnects} reconnects at byte {}",
                                task.start
                            ));
                            fetcher.fail("stream kept rejecting ranges".to_string());
                            break;
                        }
                        fetcher.set_reconnecting();
                        reresolved = true;
                        // Drop the stale entry so the re-resolve really hits the network.
                        if let Ok(mut c) = url_cache.lock() {
                            c.remove(&video_id);
                        }
                        // Alternate resolvers on successive 403s: neither is
                        // always right (measured 2026-12-21: one yt-dlp URL
                        // 403'd even at byte 0 while another passed 1 MiB,
                        // and a fresh innertube URL served the whole file).
                        // Rotate resolvers: none is always right.
                        let other = match reconnects % 3 {
                            1 => anon_player_url(&video_id).await,
                            2 => yt_dlp_stream_url(&video_id).await,
                            _ => None,
                        };
                        let fresh = match other {
                            Some(u) => Ok(u),
                            None => resolve_stream_url(&yt, &video_id, &url_cache).await,
                        };
                        match fresh {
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
                // Spool each network chunk as it arrives, so the decoder can
                // start long before the whole range has downloaded.
                let mut resp = resp;
                let mut got = 0u64;
                let mut abandoned = false;
                let mut write_error = None;
                loop {
                    let start = task.start + got;
                    if start > task.end {
                        break;
                    }
                    match resp.chunk().await {
                        Ok(Some(bytes)) => {
                            let part = crate::stream::FetchTask {
                                start,
                                end: task.end,
                            };
                            if let Err(e) = fetcher.write(part, &bytes) {
                                write_error = Some(e);
                                break;
                            }
                            got += bytes.len() as u64;
                            if fetcher.should_abandon(task, generation) {
                                abandoned = true;
                                break;
                            }
                        }
                        Ok(None) => break,
                        Err(e) => {
                            logging::audio_always(format!("range {start} body error: {e}"));
                            break;
                        }
                    }
                }
                if let Some(e) = write_error {
                    fetcher.fail(format!("spool write: {e}"));
                    break;
                }
                logging::audio(format!(
                    "range {} got {got} bytes in {} ms",
                    task.start,
                    started.elapsed().as_millis()
                ));
                if got > 0 {
                    failures = 0;
                    net_failures = 0;
                    // A real chunk clears the reconnect streak; trickles do not.
                    if got >= 64 * 1024 {
                        reconnects = 0;
                    }
                } else if !abandoned {
                    failures += 1;
                    if failures > 6 {
                        fetcher.fail("stream body ended early".to_string());
                        break;
                    }
                    fetcher.wait_for_work(backoff(failures));
                }
            }
            Err(e) => {
                net_failures += 1;
                logging::audio_always(format!("range {} network error: {e}", task.start));
                if net_failures > 8 {
                    fetcher.fail(format!("stream network error: {e}"));
                    break;
                }
                fetcher.wait_for_work(backoff(net_failures));
            }
        }
    }
    if !reresolved {
        match buffer.persist() {
            Ok(Some(path)) => {
                if let Some(dir) = path.parent() {
                    enforce_cache_cap(dir, &path);
                }
            }
            Ok(None) => {}
            Err(e) => logging::audio_always(format!("could not cache stream: {e}")),
        }
    }
    logging::audio_always("stream fetcher stopped");
}

/// `video_id` is the effective source id (the override when one exists);
/// `track.video_id` stays the identity used for events and library records.
async fn download_track(
    yt: &Innertube,
    track: &TrackItem,
    video_id: &str,
    cache_dir: &Path,
    ev: &UnboundedSender<Event>,
    url_cache: &UrlCache,
) -> Result<PathBuf, String> {
    let file = cache_dir.join(format!("{}.mp4", sanitize(video_id)));
    if let Ok(meta) = std::fs::metadata(&file) {
        if meta.len() > 1024 {
            return Ok(file);
        }
    }
    std::fs::create_dir_all(cache_dir).map_err(|e| format!("cache dir: {e}"))?;
    let part = cache_dir.join(format!("{}.mp4.part", sanitize(video_id)));
    let filter = audio_filter();

    let client = stream_client();
    let mut last_err = String::new();
    for _attempt in 0..2 {
        let url = resolve_stream_url(yt, video_id, url_cache).await?;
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
            if status.as_u16() == 200 && offset > 0 {
                // Range ignored: appending would corrupt the file.
                last_err = format!("range ignored at byte {offset}");
                failed = true;
                break;
            }
            if !status.is_success() && status.as_u16() != 206 {
                if matches!(status.as_u16(), 401 | 403 | 410) {
                    if let Ok(mut c) = url_cache.lock() {
                        c.remove(video_id);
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
                    if status.as_u16() == 200 || total.is_some_and(|t| offset >= t) {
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
        if total.is_some_and(|t| offset < t) {
            if !failed {
                last_err = format!("download truncated at byte {offset}");
            }
            failed = true;
        }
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
    if let Ok(resp) = yt.download(video_id, &filter).await {
        if resp.status().is_success() {
            if let Ok(bytes) = resp.bytes().await {
                if bytes.len() > 1024 {
                    let part = cache_dir.join(format!("{}.mp4.part", sanitize(video_id)));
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

/// A remote playlist card from the Home feed (not the local library type).
#[derive(Clone, Debug)]
pub struct HomePlaylist {
    pub browse_id: String,
    pub title: String,
    pub author: Option<String>,
    pub track_count: Option<u32>,
    pub thumbnail: Option<String>,
}

/// One mixed card of the YouTube Music Home feed.
#[derive(Clone, Debug)]
pub enum HomeItem {
    Track(TrackItem),
    Album(crate::track::AlbumRef),
    Artist(crate::track::ArtistRef),
    Playlist(HomePlaylist),
}

impl HomeItem {
    /// Stable artwork cache key: the video id for songs, the browse id
    /// for the card types.
    pub fn art_key(&self) -> &str {
        match self {
            HomeItem::Track(t) => &t.video_id,
            HomeItem::Album(a) => &a.browse_id,
            HomeItem::Artist(a) => &a.browse_id,
            HomeItem::Playlist(p) => &p.browse_id,
        }
    }

    pub fn thumbnail(&self) -> Option<&str> {
        match self {
            HomeItem::Track(t) => t.artwork.as_deref(),
            HomeItem::Album(a) => a.thumbnail.as_deref(),
            HomeItem::Artist(a) => a.thumbnail.as_deref(),
            HomeItem::Playlist(p) => p.thumbnail.as_deref(),
        }
    }

    pub fn title(&self) -> &str {
        match self {
            HomeItem::Track(t) => &t.title,
            HomeItem::Album(a) => &a.title,
            HomeItem::Artist(a) => &a.name,
            HomeItem::Playlist(p) => &p.title,
        }
    }

    /// The second card line (what the card is).
    pub fn subtitle(&self) -> String {
        match self {
            HomeItem::Track(t) => t.artist.clone(),
            HomeItem::Album(a) => a.artist.clone().unwrap_or_else(|| "Album".to_string()),
            HomeItem::Artist(a) => a
                .subscribers
                .clone()
                .unwrap_or_else(|| "Artist".to_string()),
            HomeItem::Playlist(p) => {
                let mut s = p.author.clone().unwrap_or_else(|| "Playlist".to_string());
                if let Some(n) = p.track_count {
                    s.push_str(&format!(" · {n} songs"));
                }
                s
            }
        }
    }
}

/// One titled row of Home cards.
#[derive(Clone, Debug)]
pub struct HomeShelf {
    pub title: String,
    pub items: Vec<HomeItem>,
}

/// Map the source's mixed home shelves into our boundary types,
/// dropping empty shelves (they would render as bare headers).
fn map_home_shelves(shelves: Vec<innertube_rs::MusicShelf>) -> Vec<HomeShelf> {
    shelves
        .into_iter()
        .filter_map(|s| {
            let items: Vec<HomeItem> = s
                .items
                .into_iter()
                .map(|i| match i {
                    MusicHomeItem::Track(t) => HomeItem::Track(track_from_item(&t)),
                    MusicHomeItem::Album(a) => HomeItem::Album(crate::track::AlbumRef {
                        browse_id: a.browse_id,
                        title: a.title,
                        artist: a.artist,
                        year: a.year,
                        thumbnail: a.thumbnail,
                        track_count: a.track_count,
                    }),
                    MusicHomeItem::Artist(a) => HomeItem::Artist(crate::track::ArtistRef {
                        browse_id: a.browse_id,
                        name: a.name,
                        subscribers: a.subscribers,
                        thumbnail: a.thumbnail,
                    }),
                    MusicHomeItem::Playlist(p) => HomeItem::Playlist(HomePlaylist {
                        browse_id: p.browse_id,
                        title: p.title,
                        author: p.author,
                        track_count: p.track_count,
                        thumbnail: p.thumbnail,
                    }),
                })
                .collect();
            if items.is_empty() {
                None
            } else {
                Some(HomeShelf {
                    title: s.title,
                    items,
                })
            }
        })
        .collect()
}

/// One provider track (songs search, album/artist pages, related) into our
/// boundary type, carrying album/artist browse ids for page navigation.
fn track_from_item(s: &MusicTrackItem) -> TrackItem {
    TrackItem {
        video_id: s.video_id.clone(),
        title: s.title.clone(),
        artist: s
            .artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", "),
        album: s.album.as_ref().map(|a| a.title.clone()),
        album_id: s.album.as_ref().and_then(|a| a.browse_id.clone()),
        artist_id: s.artists.first().and_then(|a| a.browse_id.clone()),
        duration_secs: s.duration.as_deref().and_then(TrackItem::parse_duration),
        duration: s.duration.clone(),
        artwork: s.thumbnail.clone(),
    }
}

/// Merge an artist's own catalog with radio picks for a related batch:
/// interleaved (own entry first each round), deduped, seed excluded, capped.
/// Keeping both halves is what makes a batch feel like "songs by an artist
/// you like" plus "artists like them" instead of a radio tail.
fn merge_related(
    seed: &TrackItem,
    own: &[TrackItem],
    radio: &[TrackItem],
    round: u64,
) -> Vec<TrackItem> {
    const CAP: usize = 20;
    let mut out: Vec<TrackItem> = Vec::new();
    let mut i = 0;
    while out.len() < CAP && (i < own.len() || i < radio.len()) {
        for t in [own.get(i), radio.get(i)].into_iter().flatten() {
            if out.len() >= CAP || t.video_id == seed.video_id {
                continue;
            }
            if out.iter().any(|x| x.video_id == t.video_id) {
                continue;
            }
            out.push(t.clone());
        }
        i += 1;
    }
    // The lead is always a song by the seed's artist when one exists (the
    // next queued song is by the artist you are hearing); the rest is
    // rotated by the request round so replays add a different set.
    let seed_artist = crate::track::normalize_key(&seed.artist);
    let lead = if seed_artist.is_empty() {
        None
    } else {
        out.iter()
            .position(|t| {
                let a = crate::track::normalize_key(&t.artist);
                !a.is_empty() && (a.contains(&seed_artist) || seed_artist.contains(&a))
            })
            .map(|pos| out.remove(pos))
    };
    if !out.is_empty() {
        let rot = (round % out.len() as u64) as usize;
        out.rotate_left(rot);
    }
    if let Some(t) = lead {
        out.insert(0, t);
    }
    out
}

/// Map the YT Music related list into our boundary type: the actual
/// related pool for the seed song (same genre/vibe neighborhood Google's
/// own UI shows), minus the seed, length outliers (shorts, live sets) and
/// near-duplicates.
fn smart_from_related(seed: &TrackItem, nodes: &[innertube_rs::parser::YTNode]) -> Vec<TrackItem> {
    smart_from_items(seed, nodes.find_music_items().into_iter())
}

/// Recursively find the first object under `key` (the queue panel lives deep
/// inside the /next response).
fn find_key<'a>(v: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
    match v {
        serde_json::Value::Object(map) => {
            if let Some(found) = map.get(key) {
                return Some(found);
            }
            map.values().find_map(|x| find_key(x, key))
        }
        serde_json::Value::Array(items) => items.iter().find_map(|x| find_key(x, key)),
        _ => None,
    }
}

/// The automix preview's watch-playlist payload, when the first /next page
/// carries one instead of the queue (same fallback the web client uses).
fn automix_payload(raw: &serde_json::Value) -> Option<serde_json::Value> {
    let preview = find_key(raw, "automixPreviewVideoRenderer")?;
    let content = preview.get("content")?;
    let automix = content.get("automixPlaylistVideoRenderer")?;
    let endpoint = automix
        .pointer("/navigationEndpoint/watchPlaylistEndpoint")?
        .as_object()?;
    Some(serde_json::Value::Object(endpoint.clone()))
}

/// One page of the automix radio.
struct UpNextPage {
    tracks: Vec<TrackItem>,
    continuation: Option<String>,
    playlist_id: Option<String>,
}

/// One page of the YT Music automix radio for `video_id`: POST /next with
/// the `RDAMVM<id>` playlist, then page with the panel's continuation token.
async fn fetch_up_next_page(
    yt: &Innertube,
    video_id: &str,
    continuation: Option<&str>,
    queue_playlist: Option<&str>,
) -> Result<UpNextPage, String> {
    let mut payload = serde_json::json!({
        "videoId": video_id,
        "playlistId": queue_playlist
            .map(str::to_string)
            .unwrap_or_else(|| format!("RDAMVM{video_id}")),
    });
    if let Some(token) = continuation {
        payload["continuation"] = serde_json::Value::String(token.to_string());
    }
    let raw = post_next(yt, payload).await?;
    if find_panel(&raw).is_none() {
        if let Some(mut automix) = automix_payload(&raw) {
            automix["videoId"] = serde_json::json!(video_id);
            return up_next_from_raw(&post_next(yt, automix).await?);
        }
        return Err("no queue panel in the response".to_string());
    }
    up_next_from_raw(&raw)
}

/// POST one /next payload and decode the JSON body.
async fn post_next(
    yt: &Innertube,
    payload: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let resp = yt
        .session
        .post_innertube_client("YTMUSIC", "/next", payload)
        .await
        .map_err(|e| e.to_string())?;
    let text = resp.text().await.map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

/// The queue panel inside a /next response: `playlistPanelRenderer` on the
/// first page, `playlistPanelContinuation` on later pages.
fn find_panel(v: &serde_json::Value) -> Option<&serde_json::Value> {
    find_key(v, "playlistPanelRenderer").or_else(|| find_key(v, "playlistPanelContinuation"))
}

/// Concatenated text of a `{runs:[..]}` or `{simpleText}` value.
fn run_text(v: &serde_json::Value) -> String {
    match v.get("runs").and_then(|r| r.as_array()) {
        Some(runs) => runs
            .iter()
            .filter_map(|r| r.get("text").and_then(|t| t.as_str()))
            .collect(),
        None => v
            .get("simpleText")
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_string(),
    }
}

/// One queue panel entry. Songs that also have a video version arrive
/// wrapped in `playlistPanelVideoWrapperRenderer`.
fn track_from_panel(entry: &serde_json::Value) -> Option<TrackItem> {
    let r = entry.get("playlistPanelVideoRenderer").or_else(|| {
        entry.pointer(
            "/playlistPanelVideoWrapperRenderer/primaryRenderer/playlistPanelVideoRenderer",
        )
    })?;
    let video_id = r.get("videoId")?.as_str()?.to_string();
    let title = r.get("title").map(run_text).unwrap_or_default();
    if title.trim().is_empty() {
        return None;
    }
    let duration = r.get("lengthText").map(run_text).filter(|d| !d.is_empty());
    let duration_secs = duration.as_deref().and_then(TrackItem::parse_duration);
    if duration_secs.is_some_and(|s| !(45..=1200).contains(&s)) {
        return None;
    }
    // The byline reads "Artist • Album • Year": only the first part is the artist.
    let byline = r.get("longBylineText").or_else(|| r.get("shortBylineText"));
    let text = byline.map(run_text).unwrap_or_default();
    let artist = text.split('•').next().unwrap_or("").trim().to_string();
    let (mut artist_id, mut album, mut album_id) = (None, None, None);
    for run in byline
        .and_then(|b| b.get("runs"))
        .and_then(|r| r.as_array())
        .into_iter()
        .flatten()
    {
        let Some(id) = run
            .pointer("/navigationEndpoint/browseEndpoint/browseId")
            .and_then(|v| v.as_str())
        else {
            continue;
        };
        if crate::ytm::is_album_id(id) {
            album = run.get("text").and_then(|t| t.as_str()).map(str::to_string);
            album_id = Some(id.to_string());
        } else if crate::ytm::is_artist_id(id) && artist_id.is_none() {
            artist_id = Some(id.to_string());
        }
    }
    let artwork = r
        .pointer("/thumbnail/thumbnails")
        .and_then(|t| t.as_array())
        .and_then(|t| t.last())
        .and_then(|t| t.get("url"))
        .and_then(|u| u.as_str())
        .map(str::to_string);
    Some(TrackItem {
        video_id,
        title,
        artist,
        album,
        album_id,
        artist_id,
        duration,
        duration_secs,
        artwork,
    })
}

/// A real radio page keeps YouTube Music's own order: only the seed, songs
/// already handed out and re-uploads are removed.
fn radio_order(seed: &TrackItem, pool: Vec<TrackItem>, served: &mut Vec<String>) -> Vec<TrackItem> {
    let mut out: Vec<TrackItem> = Vec::new();
    for skip_served in [true, false] {
        for t in &pool {
            if t.video_id == seed.video_id
                || crate::track::same_song(t, seed)
                || (skip_served && served.contains(&t.video_id))
                || out
                    .iter()
                    .any(|x| x.video_id == t.video_id || crate::track::same_song(x, t))
            {
                continue;
            }
            out.push(t.clone());
        }
        if out.len() >= 3 {
            break;
        }
    }
    served.extend(out.iter().map(|t| t.video_id.clone()));
    if served.len() > 400 {
        let excess = served.len() - 400;
        served.drain(..excess);
    }
    out
}

/// Tracks, next continuation and queue playlist id from one /next response.
fn up_next_from_raw(raw: &serde_json::Value) -> Result<UpNextPage, String> {
    let panel = find_panel(raw).ok_or_else(|| "no queue panel in the response".to_string())?;
    let items: Vec<TrackItem> = panel
        .get("contents")
        .and_then(|c| c.as_array())
        .map(|arr| arr.iter().filter_map(track_from_panel).collect())
        .unwrap_or_default();
    let continuation = panel
        .get("continuation")
        .and_then(|c| c.as_str())
        .map(str::to_string)
        .or_else(|| {
            panel
                .get("continuations")
                .and_then(|c| c.as_array())
                .and_then(|arr| {
                    arr.iter().find_map(|c| {
                        c.get("nextRadioContinuationData")
                            .or_else(|| c.get("nextContinuationData"))
                            .and_then(|d| d.get("continuation"))
                            .and_then(|v| v.as_str())
                            .map(str::to_string)
                    })
                })
        });
    Ok(UpNextPage {
        tracks: items,
        continuation,
        playlist_id: panel
            .get("playlistId")
            .and_then(|c| c.as_str())
            .map(str::to_string),
    })
}

/// The mapping half of `smart_from_related`, separated so tests can feed
/// list items without building the whole response tree.
fn smart_from_items<'a>(
    seed: &TrackItem,
    items: impl Iterator<Item = &'a MusicResponsiveListItemNode>,
) -> Vec<TrackItem> {
    let mut out: Vec<TrackItem> = Vec::new();
    for item in items {
        let Some(id) = item.id.clone() else {
            continue;
        };
        if id == seed.video_id || item.title.trim().is_empty() {
            continue;
        }
        let duration_secs = item
            .duration
            .as_deref()
            .and_then(TrackItem::parse_duration)
            .or_else(|| item.duration_ms.map(|ms| (ms / 1000) as u32));
        if let Some(s) = duration_secs {
            if !(45..=1200).contains(&s) {
                continue;
            }
        }
        let artwork = item
            .thumbnails
            .thumbnails
            .iter()
            .max_by_key(|t| t.width.unwrap_or(0) * t.height.unwrap_or(0))
            .map(|t| t.url.clone());
        let t = TrackItem {
            video_id: id,
            title: item.title.clone(),
            artist: item
                .artists
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", "),
            album: item.album.clone(),
            album_id: item.album_id.clone(),
            artist_id: item.artists.first().and_then(|a| a.id.clone()),
            duration: item.duration.clone(),
            duration_secs,
            artwork,
        };
        if out.iter().any(|x| crate::track::same_song(x, &t)) {
            continue;
        }
        out.push(t);
    }
    out
}

/// 64-bit FNV-1a, for deterministic per-seed shuffles.
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Park-Miller style step (deterministic, no dependency).
fn next_rand(x: u64) -> u64 {
    x.wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407)
}

/// How strongly an artist matches the user's local taste (0 = unknown).
fn taste_weight(artist: &str, taste: &[(String, u32)]) -> f32 {
    let mut best = 0.0f32;
    for part in artist.split(',').map(crate::track::normalize_key) {
        if part.is_empty() {
            continue;
        }
        for (key, count) in taste {
            if part == *key || part.contains(key.as_str()) || key.contains(part.as_str()) {
                best = best.max(1.0 + (*count as f32 / 25.0).min(4.0));
            }
        }
    }
    best
}

/// Weighted sample without replacement: taste artists are likelier, but the
/// draw stays varied (it never hard-filters to them).
fn pick_weighted(
    mut pool: Vec<TrackItem>,
    want: usize,
    mut rng: u64,
    taste: &[(String, u32)],
) -> Vec<TrackItem> {
    let mut out = Vec::new();
    while out.len() < want && !pool.is_empty() {
        rng = next_rand(rng);
        let total: f32 = pool
            .iter()
            .map(|t| 1.0 + taste_weight(&t.artist, taste))
            .sum();
        let mut r = (rng >> 11) as f32 / (1u64 << 53) as f32 * total;
        let mut idx = 0;
        for (i, t) in pool.iter().enumerate() {
            r -= 1.0 + taste_weight(&t.artist, taste);
            idx = i;
            if r <= 0.0 {
                break;
            }
        }
        out.push(pool.swap_remove(idx));
    }
    out
}

/// Build one Smart Queue batch. The pool is the watch-next radio (plus the
/// artist catalog); `served` is the per-seed memory of what was already
/// handed out, so replaying the same song draws fresh tracks. The draw is a
/// seeded weighted sample (taste artists likelier), led by the seed artist.
/// When the pool has cycled out, the memory resets instead of going silent.
fn merge_smart_queue(
    seed: &TrackItem,
    pool: Vec<TrackItem>,
    own: &[TrackItem],
    taste: &[(String, u32)],
    served: &mut Vec<String>,
    round: u64,
) -> Vec<TrackItem> {
    const CAP: usize = 20;
    // Dedupe by identity and near-duplicate (re-uploads).
    let mut kept: Vec<TrackItem> = Vec::new();
    for t in pool.into_iter().chain(own.iter().cloned()) {
        if t.video_id == seed.video_id {
            continue;
        }
        if kept
            .iter()
            .any(|x| x.video_id == t.video_id || crate::track::same_song(x, &t))
        {
            continue;
        }
        kept.push(t);
    }
    let mut fresh: Vec<TrackItem> = kept
        .iter()
        .filter(|t| !served.iter().any(|s| s == &t.video_id))
        .cloned()
        .collect();
    if fresh.len() < 3 {
        // Everything was served: start a new pass over the whole pool.
        served.clear();
        fresh = kept;
    }
    let rng = fnv1a(seed.video_id.as_bytes()) ^ round.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut out = pick_weighted(fresh, CAP, rng, taste);
    // The next song after the current one should be by the artist you are
    // hearing, when the radio has one to offer.
    let seed_artist = crate::track::normalize_key(&seed.artist);
    if !seed_artist.is_empty() {
        if let Some(pos) = out.iter().position(|t| {
            let a = crate::track::normalize_key(&t.artist);
            !a.is_empty() && (a.contains(&seed_artist) || seed_artist.contains(&a))
        }) {
            let lead = out.remove(pos);
            out.insert(0, lead);
        }
    }
    served.extend(out.iter().map(|t| t.video_id.clone()));
    if served.len() > 400 {
        let excess = served.len() - 400;
        served.drain(..excess);
    }
    out
}

/// Artwork URL for a track: its own thumbnail when the source provided
/// one, else YouTube's canonical thumbnail for the video id. Radio and
/// related-list items often carry no thumbnail URL, which used to leave
/// their rows, hero art and the floating player as placeholder icons.
fn artwork_url(track: &TrackItem) -> String {
    track
        .artwork
        .clone()
        .unwrap_or_else(|| format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", track.video_id))
}

/// Download + decode + downscale a thumbnail to `size`x`size` RGBA. None
/// on any failure.
async fn fetch_artwork(yt: &Innertube, url: &str, size: u32) -> Option<(u32, u32, Vec<u8>)> {
    let resp = yt
        .session
        .http_client
        .get(url)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    let img = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    let img = img.resize_to_fill(size, size, image::imageops::FilterType::Triangle);
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    Some((w, h, rgba.into_raw()))
}

/// Rewrite a thumbnail URL's trailing size spec (`=w120-h120-l90-rj`) to
/// `size`x`size`. Best effort: URLs without a recognizable spec are
/// unchanged (the CDN then serves its default).
///
/// The source often hands back a small thumbnail URL; resizing that up is
/// what made artwork look low quality. Ask the CDN for the size we paint.
fn thumbnail_at(url: &str, size: u32) -> String {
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
    let mut out = format!("{}=w{size}-h{size}", &url[..eq]);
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
            ..Default::default()
        });
    }
    (!out.is_empty()).then_some(out)
}

/// Parse a bracketed/angle-bracketed timestamp: `[mm:ss.xx]` (LRC) or
/// `<mm:ss.xx>` (enhanced LRC word tags) -> (seconds, bytes consumed).
fn parse_tag(s: &str) -> Option<(f64, usize)> {
    let open = s.chars().next()?;
    let close = match open {
        '[' => ']',
        '<' => '>',
        _ => return None,
    };
    let inner_end = s.find(close)?;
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

/// Split a line body into plain text plus enhanced-LRC word timings
/// (`<mm:ss.xx>word`). Lines without word tags yield no words.
fn split_enhanced_words(rest: &str) -> (String, Vec<LyricWord>) {
    let mut text = String::new();
    let mut words: Vec<LyricWord> = Vec::new();
    let mut pending: Option<(f64, String)> = None;
    let mut i = 0usize;
    while i < rest.len() {
        let tail = &rest[i..];
        if tail.starts_with('<') {
            if let Some((t, n)) = parse_tag(tail) {
                if let Some((ws, wt)) = pending.take() {
                    if !wt.is_empty() {
                        words.push(LyricWord {
                            start: ws,
                            text: wt,
                        });
                    }
                }
                pending = Some((t, String::new()));
                i += n;
                continue;
            }
        }
        let ch = tail.chars().next().expect("non-empty tail");
        text.push(ch);
        if let Some((_, wt)) = pending.as_mut() {
            wt.push(ch);
        }
        i += ch.len_utf8();
    }
    if let Some((ws, wt)) = pending.take() {
        if !wt.is_empty() {
            words.push(LyricWord {
                start: ws,
                text: wt,
            });
        }
    }
    (text, words)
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
        let (line_text, words) = split_enhanced_words(rest);
        let line_text = line_text.trim();
        if line_text.is_empty() && words.is_empty() {
            continue;
        }
        for start in starts {
            out.push(LyricLine {
                start,
                text: line_text.to_string(),
                words: words.clone(),
                ..Default::default()
            });
        }
    }
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    out
}

// ---------------------------------------------------------------- lyrics
// Provider chain. Word-sync sources are tried first, in order, and the
// first one with word timings wins; line-synced/plain results are kept as
// a fallback. All sources are free and keyless (DEC-0027).

mod sources;

const LYRICS_UA: &str = "oopylo/0.1 (personal music client)";
const LYRICS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// Normalized containment: "Deja Vu" matches "Deja Vu (Live)".
fn names_overlap(want: &str, got: &str) -> bool {
    let (a, b) = (
        crate::track::normalize_key(want),
        crate::track::normalize_key(got),
    );
    !a.is_empty() && !b.is_empty() && (a.contains(&b) || b.contains(&a))
}

/// Artist match against a possibly comma-joined candidate string.
fn artists_overlap(want: &str, got: &str) -> bool {
    got.split(',').any(|part| names_overlap(want, part)) || names_overlap(want, got)
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// TTML time expression (AMLL spec 4.4): `HH:MM:SS.fff`, `MM:SS.fff`,
/// `SS.fff`, or a seconds value with an `s` suffix.
fn parse_ttml_time(s: &str) -> Option<f64> {
    let s = s.trim();
    if let Some(stripped) = s.strip_suffix('s') {
        return stripped.parse::<f64>().ok();
    }
    let mut secs = 0.0;
    let mut mult = 1.0;
    for part in s.rsplit(':') {
        secs += part.parse::<f64>().ok()? * mult;
        mult *= 60.0;
    }
    Some(secs)
}

/// Concatenated text of a node, skipping translation / romanization /
/// background-vocal spans (`ttm:role`).
fn ttml_text(node: roxmltree::Node) -> String {
    let mut s = String::new();
    for child in node.children() {
        if child.is_text() {
            s.push_str(child.text().unwrap_or(""));
        } else if child.is_element() {
            if child.attributes().any(|a| a.name() == "role") {
                continue;
            }
            s.push_str(&ttml_text(child));
        }
    }
    s
}

/// Parse AMLL-style TTML into lines with word timings (spaces between spans
/// are preserved as part of the word text).
fn parse_ttml(text: &str) -> Option<Vec<LyricLine>> {
    let doc = roxmltree::Document::parse(text).ok()?;
    let mut out = Vec::new();
    let mut lead_voice: Option<&str> = None;
    for p in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "p")
    {
        let Some(start) = p.attribute("begin").and_then(parse_ttml_time) else {
            continue;
        };
        let voice = p
            .attributes()
            .find(|a| a.name() == "agent")
            .map(|a| a.value());
        if lead_voice.is_none() {
            lead_voice = voice;
        }
        let duet = voice.is_some_and(|v| v != "v1000" && Some(v) != lead_voice);
        let (mut background, mut roman) = (String::new(), None);
        let mut words: Vec<LyricWord> = Vec::new();
        let mut space_pending = false;
        for child in p.children() {
            if child.is_text() {
                if child
                    .text()
                    .map(|t| t.chars().any(char::is_whitespace))
                    .unwrap_or(false)
                {
                    space_pending = true;
                }
                continue;
            }
            if !child.is_element() || child.tag_name().name() != "span" {
                continue;
            }
            if let Some(role) = child.attributes().find(|a| a.name() == "role") {
                match role.value() {
                    "x-bg" => background = collapse_ws(&ttml_text(child)),
                    "x-roman" => roman = Some(collapse_ws(&ttml_text(child))),
                    _ => {}
                }
                continue;
            }
            let raw = ttml_text(child);
            let t = collapse_ws(&raw);
            if t.is_empty() {
                continue;
            }
            let Some(wstart) = child.attribute("begin").and_then(parse_ttml_time) else {
                continue;
            };
            let mut wt = String::new();
            if space_pending && !words.is_empty() {
                wt.push(' ');
            }
            wt.push_str(&t);
            words.push(LyricWord {
                start: wstart,
                text: wt,
            });
            space_pending = raw.ends_with(char::is_whitespace);
        }
        let line_text = if words.is_empty() {
            collapse_ws(&ttml_text(p))
        } else {
            words.iter().map(|w| w.text.as_str()).collect::<String>()
        };
        if line_text.is_empty() {
            continue;
        }
        out.push(LyricLine {
            start,
            text: line_text,
            words,
            duet,
            background,
            roman,
        });
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// LRCLIB: word sync via `lyricsfile` when the record has it, else LRC/plain.
async fn fetch_lrclib(client: &reqwest::Client, track: &TrackItem) -> Option<LyricsData> {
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
    let exact = lrclib_json(client, "https://lrclib.net/api/get", &params).await;
    if let Some(data) = exact.as_ref().and_then(lrclib_record) {
        return Some(data);
    }
    // `/api/get` needs the duration within 2 s, so another upload of the
    // same song often misses. Search, then check the match ourselves.
    let query = [
        ("track_name", track.title.as_str()),
        ("artist_name", track.artist.as_str()),
    ];
    let found = lrclib_json(client, "https://lrclib.net/api/search", &query).await?;
    let records = found.as_array()?;
    lrclib_pick(records, track).and_then(lrclib_record)
}

async fn lrclib_json(
    client: &reqwest::Client,
    url: &str,
    params: &[(&str, &str)],
) -> Option<serde_json::Value> {
    let resp = client
        .get(url)
        .query(params)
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

/// Best search hit: same title and artist, length within 3 s (timed lines
/// from a longer or shorter cut would drift), synced lyrics preferred.
fn lrclib_pick<'a>(
    records: &'a [serde_json::Value],
    track: &TrackItem,
) -> Option<&'a serde_json::Value> {
    let text = |v: &serde_json::Value, key: &str| {
        v.get(key)
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string()
    };
    records
        .iter()
        .filter(|v| {
            names_overlap(&track.title, &text(v, "trackName"))
                && artists_overlap(&track.artist, &text(v, "artistName"))
        })
        .filter(|v| match track.duration_secs {
            Some(want) => v
                .get("duration")
                .and_then(|d| d.as_f64())
                .is_some_and(|d| (d - want as f64).abs() <= 3.0),
            None => true,
        })
        .min_by_key(|v| text(v, "syncedLyrics").is_empty())
}

fn lrclib_record(v: &serde_json::Value) -> Option<LyricsData> {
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

/// LastWave Lyrics API (clashgram.org): free, keyless, word-synced JSON.
async fn fetch_lastwave(client: &reqwest::Client, track: &TrackItem) -> Option<LyricsData> {
    let resp = client
        .get("https://clashgram.org/v1/lyrics")
        .query(&[
            ("title", track.title.as_str()),
            ("artist", track.artist.as_str()),
        ])
        .header("User-Agent", LYRICS_UA)
        .timeout(LYRICS_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let v: serde_json::Value = resp.json().await.ok()?;
    parse_lastwave(&v, track)
}

/// LastWave JSON -> lyrics. Pure so the shape is unit-tested without HTTP.
fn parse_lastwave(v: &serde_json::Value, track: &TrackItem) -> Option<LyricsData> {
    let got_title = v.get("title").and_then(|x| x.as_str()).unwrap_or("");
    let got_artist = v.get("artist").and_then(|x| x.as_str()).unwrap_or("");
    if !names_overlap(&track.title, got_title) || !artists_overlap(&track.artist, got_artist) {
        return None;
    }
    let mut out = Vec::new();
    for line in v.get("lines")?.as_array()? {
        let Some(start) = line.get("start").and_then(|x| x.as_f64()) else {
            continue;
        };
        let text = line
            .get("text")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        let words = line
            .get("words")
            .and_then(|w| w.as_array())
            .map(|ws| {
                ws.iter()
                    .filter_map(|w| {
                        Some(LyricWord {
                            start: w.get("start")?.as_f64()? / 1000.0,
                            text: w.get("text")?.as_str()?.to_string(),
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        out.push(LyricLine {
            start: start / 1000.0,
            text,
            words,
            ..Default::default()
        });
    }
    if out.is_empty() {
        return None;
    }
    Some(LyricsData::Timed(out))
}

/// AMLL TTML API (api.amll.dev): free, keyless TTML with word timings.
async fn fetch_amll(client: &reqwest::Client, track: &TrackItem) -> Option<LyricsData> {
    let mut items: Vec<serde_json::Value> = Vec::new();
    for params in [
        vec![
            ("musicName", track.title.as_str()),
            ("artistName", track.artist.as_str()),
        ],
        vec![("q", track.title.as_str())],
    ] {
        let resp = client
            .get("https://api.amll.dev/v1/lyrics/search")
            .query(&params)
            .header("User-Agent", LYRICS_UA)
            .timeout(LYRICS_TIMEOUT)
            .send()
            .await
            .ok()?;
        // Rate limited: stop asking this provider for this track.
        if resp.status().as_u16() == 429 {
            return None;
        }
        if !resp.status().is_success() {
            continue;
        }
        let Ok(v) = resp.json::<serde_json::Value>().await else {
            continue;
        };
        items = v
            .get("data")
            .and_then(|d| d.get("items"))
            .and_then(|i| i.as_array())
            .cloned()
            .unwrap_or_default();
        if !items.is_empty() {
            break;
        }
    }
    let item = items
        .iter()
        .find(|it| {
            let names_ok = it
                .get("musicNames")
                .and_then(|x| x.as_array())
                .map(|ns| {
                    ns.iter().any(|n| {
                        n.as_str()
                            .map(|s| names_overlap(&track.title, s))
                            .unwrap_or(false)
                    })
                })
                .unwrap_or(false);
            let artist_ok = it
                .get("artistNames")
                .and_then(|x| x.as_array())
                .map(|a| {
                    a.iter().any(|n| {
                        n.as_str()
                            .map(|s| artists_overlap(&track.artist, s))
                            .unwrap_or(false)
                    })
                })
                .unwrap_or(false);
            names_ok && artist_ok
        })
        .or_else(|| items.first())?;
    let id = item.get("id")?.as_u64()?;
    let resp = client
        .get("https://api.amll.dev/v1/lyrics/get")
        .query(&[("id", id.to_string())])
        .header("User-Agent", LYRICS_UA)
        .timeout(LYRICS_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let v: serde_json::Value = resp.json().await.ok()?;
    let ttml = v.get("data").and_then(|d| d.get("lyrics"))?.as_str()?;
    let lines = parse_ttml(ttml)?;
    Some(LyricsData::Timed(lines))
}

/// YouTube Music's own lyrics for the video id (the provider Echo uses by
/// id). The endpoint is text-only, but some entries embed LRC timestamps,
/// which are parsed when present.
async fn fetch_ytmusic(yt: &Innertube, track: &TrackItem) -> Option<LyricsData> {
    let got = yt.music().get_lyrics(&track.video_id).await.ok()?;
    let text = got.lyrics_text.trim().to_string();
    if text.is_empty() {
        return None;
    }
    let lines = parse_lrc(&text);
    if lines.is_empty() {
        Some(LyricsData::Plain(text))
    } else {
        Some(LyricsData::Timed(lines))
    }
}

/// Fetch lyrics from the provider chain in the user's saved order
/// (DEC-0027): the first word-synced result wins, the first line/plain
/// result is kept as fallback. An empty order means all sources.
async fn fetch_lyrics(
    yt: &Innertube,
    track: &TrackItem,
    order: &[crate::settings::LyricsProvider],
) -> Option<LyricsData> {
    use crate::settings::LyricsProvider;
    let client = &yt.session.http_client;
    let mut cleaned = track.clone();
    cleaned.title = sources::clean_title(&track.title);
    let track = &cleaned;
    let order: Vec<LyricsProvider> = if order.is_empty() {
        LyricsProvider::ALL.to_vec()
    } else {
        order.to_vec()
    };
    // Ask every source at once, then read the answers in the user's order:
    // the first with syllable timing wins, else word, line, plain.
    let mut pending: std::collections::VecDeque<_> = order
        .into_iter()
        .map(|source| {
            let (yt, track) = (yt.clone(), track.clone());
            let word_only = WORD_MODE.lock().is_ok_and(|l| l.contains(&source));
            tokio::spawn(async move {
                let mut data = fetch_source(&yt, &track, source).await;
                if let Some(d) = data.as_mut().filter(|_| word_only) {
                    merge_syllables(d);
                }
                data
            })
        })
        .collect();
    let mut best: Option<(u8, LyricsData)> = None;
    while let Some(handle) = pending.pop_front() {
        let Ok(Some(data)) = handle.await else {
            continue;
        };
        let rank = sync_rank(&data);
        if !matches!(&best, Some((b, _)) if *b >= rank) {
            best = Some((rank, data));
        }
        if rank == SYLLABLE_RANK {
            break;
        }
    }
    pending.iter().for_each(|h| h.abort());
    let mut data = best.map(|(_, data)| data)?;
    if ONLINE_ROMANIZATION.load(Ordering::Relaxed) {
        if let LyricsData::Timed(lines) = &mut data {
            romanize_online(client, lines).await;
        }
    }
    Some(data)
}

const SYLLABLE_RANK: u8 = 3;

/// 3 syllable, 2 word, 1 line, 0 plain or instrumental.
fn sync_rank(data: &LyricsData) -> u8 {
    match data {
        LyricsData::Timed(lines) if lines.iter().any(LyricLine::has_syllables) => SYLLABLE_RANK,
        LyricsData::Timed(lines) if lines.iter().any(|l| !l.words.is_empty()) => 2,
        LyricsData::Timed(_) => 1,
        _ => 0,
    }
}

async fn fetch_source(
    yt: &Innertube,
    track: &TrackItem,
    source: crate::settings::LyricsProvider,
) -> Option<LyricsData> {
    use crate::settings::LyricsProvider;
    let client = &yt.session.http_client;
    match source {
        LyricsProvider::Lrclib => fetch_lrclib(client, track).await,
        LyricsProvider::Lastwave => fetch_lastwave(client, track).await,
        LyricsProvider::Amll => fetch_amll(client, track).await,
        LyricsProvider::BetterLyrics => sources::fetch_better_lyrics(client, track).await,
        LyricsProvider::Unison => sources::fetch_unison(client, track).await,
        LyricsProvider::LyricsPlus => sources::fetch_lyrics_plus(client, track).await,
        LyricsProvider::Kugou => sources::fetch_kugou(client, track).await,
        LyricsProvider::YtMusic => fetch_ytmusic(yt, track).await,
        LyricsProvider::BiniLyrics => sources::fetch_bini(client, track).await,
        LyricsProvider::QqMusic => sources::fetch_qq(client, track).await,
        LyricsProvider::NetEase => sources::fetch_netease(client, track).await,
    }
}

static ONLINE_ROMANIZATION: AtomicBool = AtomicBool::new(false);
static WORD_MODE: std::sync::Mutex<Vec<crate::settings::LyricsProvider>> =
    std::sync::Mutex::new(Vec::new());

/// `online_roman` is opt-in: it sends non-Latin lyric lines to Google.
pub fn set_lyrics_options(online_roman: bool, word_mode: &[crate::settings::LyricsProvider]) {
    ONLINE_ROMANIZATION.store(online_roman, Ordering::Relaxed);
    if let Ok(mut list) = WORD_MODE.lock() {
        *list = word_mode.to_vec();
    }
}

/// Join syllables back into whole words, for sources in word mode.
fn merge_syllables(data: &mut LyricsData) {
    let LyricsData::Timed(lines) = data else {
        return;
    };
    for line in lines {
        let glue = line.glue();
        let mut words: Vec<LyricWord> = Vec::new();
        let kept = line.words.drain(..).filter(|w| !w.text.trim().is_empty());
        for (word, glued) in kept.zip(glue) {
            match words.last_mut() {
                Some(last) if glued => last.text.push_str(&word.text),
                _ => words.push(word),
            }
        }
        line.words = words;
    }
}

/// Romanize lines that came without one, in batches joined by " | ".
async fn romanize_online(client: &reqwest::Client, lines: &mut [LyricLine]) {
    let wanted: Vec<usize> = (0..lines.len())
        .filter(|&i| {
            lines[i].roman.is_none()
                && lines[i]
                    .text
                    .chars()
                    .any(|c| c.is_alphabetic() && c >= '\u{370}')
        })
        .collect();
    // Small batches keep the request URL short.
    for batch in wanted.chunks(12) {
        let joined = batch
            .iter()
            .map(|&i| lines[i].text.replace('|', " "))
            .collect::<Vec<_>>()
            .join(" | ");
        let Ok(resp) = client
            .get("https://translate.googleapis.com/translate_a/single")
            .query(&[
                ("client", "gtx"),
                ("sl", "auto"),
                ("tl", "en"),
                ("dt", "rm"),
                ("q", joined.as_str()),
            ])
            .timeout(LYRICS_TIMEOUT)
            .send()
            .await
        else {
            return;
        };
        let Ok(text) = resp.text().await else {
            return;
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
            return;
        };
        let roman: String = v
            .get(0)
            .and_then(|a| a.as_array())
            .into_iter()
            .flatten()
            .filter_map(|seg| seg.get(3).and_then(|s| s.as_str()))
            .collect();
        let parts: Vec<&str> = roman.split('|').map(str::trim).collect();
        // A lost separator would misalign every line: drop the batch.
        if parts.len() == batch.len() {
            for (&i, part) in batch.iter().zip(parts) {
                if !part.is_empty() {
                    lines[i].roman = Some(part.to_string());
                }
            }
        }
    }
}

/// `[mm:ss.cc]` / `<mm:ss.cc>` tag for a time in seconds.
fn time_tag(secs: f64, open: char, close: char) -> String {
    let total_cs = (secs.max(0.0) * 100.0).round() as i64;
    let mm = total_cs / 6000;
    let ss = (total_cs % 6000) / 100;
    let cs = total_cs % 100;
    format!("{open}{mm:02}:{ss:02}.{cs:02}{close}")
}

/// Serialize lyrics for a downloaded .lrc sidecar. Word timings are kept
/// as enhanced-LRC tags (`<mm:ss.cc>word`) so they round-trip on load.
pub(crate) fn serialize_lyrics(data: &LyricsData) -> String {
    match data {
        LyricsData::Instrumental => "[oopylo instrumental]\n".to_string(),
        LyricsData::Plain(text) => text.clone(),
        LyricsData::Timed(lines) => {
            let mut out = String::new();
            for line in lines {
                out.push_str(&time_tag(line.start, '[', ']'));
                if line.words.is_empty() {
                    out.push_str(&line.text);
                } else {
                    for w in &line.words {
                        out.push_str(&time_tag(w.start, '<', '>'));
                        out.push_str(&w.text);
                    }
                }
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

pub fn spawn(cache_dir: PathBuf, downloads_dir: PathBuf, region: String) -> ProviderHandle {
    cleanup_stale_spools(&cache_dir);
    YT_DLP_AVAILABLE.store(find_yt_dlp(), Ordering::Relaxed);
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
            // The session's country (YouTube `GL`, like Echo's client):
            // search, radio and the explore charts then follow the user's
            // region instead of the US default.
            let yt = match Innertube::with_options(SessionOptions {
                location: Some(region.clone()),
                ..Default::default()
            })
            .await
            {
                Ok(c) => c,
                Err(e) => {
                    let _ = ev_tx.send(Event::Failed(format!("Provider init failed: {e}")));
                    return;
                }
            };
            // Every command runs as its own task: a slow artwork fetch or
            // download never blocks a click-to-play behind it.
            let url_cache: UrlCache = Arc::new(std::sync::Mutex::new(Default::default()));
            // Sibling overrides, replaced by Command::SetOverrides.
            let overrides: Overrides = Arc::new(std::sync::Mutex::new(Default::default()));
            // What Smart Queue already served per seed (session memory).
            let served: ServedMemory = Arc::new(std::sync::Mutex::new(Default::default()));
            // Where each seed's automix radio page left off.
            let radio: RadioSessions = Arc::new(std::sync::Mutex::new(Vec::new()));
            while let Some(cmd) = cmd_rx.recv().await {
                let yt = yt.clone();
                let ev = ev_tx.clone();
                let cache = cache_dir.clone();
                let downloads = downloads_dir.clone();
                let url_cache = Arc::clone(&url_cache);
                let overrides = Arc::clone(&overrides);
                let served = Arc::clone(&served);
                let radio = Arc::clone(&radio);
                tokio::spawn(async move {
                    match cmd {
                        Command::Search(query, seq) => {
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
                                            album_id: s
                                                .album
                                                .as_ref()
                                                .and_then(|a| a.browse_id.clone()),
                                            artist_id: s
                                                .artists
                                                .first()
                                                .and_then(|a| a.browse_id.clone()),
                                            duration_secs: s
                                                .duration
                                                .as_deref()
                                                .and_then(TrackItem::parse_duration),
                                            duration: s.duration.clone(),
                                            artwork: s.thumbnail.clone(),
                                        })
                                        .collect();
                                    let _ = ev.send(Event::SearchDone { seq, tracks });
                                }
                                Err(e) => {
                                    let _ = ev.send(Event::SearchFailed {
                                        seq,
                                        message: format!("Search failed: {e}"),
                                    });
                                }
                            }
                        }
                        Command::SearchAlbums(query, seq) => {
                            match yt
                                .search_music(&query, Some(MusicSearchFilter::Albums))
                                .await
                            {
                                Ok(r) => {
                                    let albums: Vec<crate::track::AlbumRef> = r
                                        .albums
                                        .iter()
                                        .map(|a| crate::track::AlbumRef {
                                            browse_id: a.browse_id.clone(),
                                            title: a.title.clone(),
                                            artist: a.artist.clone(),
                                            year: a.year.clone(),
                                            thumbnail: a.thumbnail.clone(),
                                            track_count: a.track_count,
                                        })
                                        .collect();
                                    let _ = ev.send(Event::AlbumsDone { seq, albums });
                                }
                                Err(e) => {
                                    let _ = ev.send(Event::SearchFailed {
                                        seq,
                                        message: format!("Search failed: {e}"),
                                    });
                                }
                            }
                        }
                        Command::SearchArtists(query, seq) => {
                            match yt
                                .search_music(&query, Some(MusicSearchFilter::Artists))
                                .await
                            {
                                Ok(r) => {
                                    let artists: Vec<crate::track::ArtistRef> = r
                                        .artists
                                        .iter()
                                        .map(|a| crate::track::ArtistRef {
                                            browse_id: a.browse_id.clone(),
                                            name: a.name.clone(),
                                            subscribers: a.subscribers.clone(),
                                            thumbnail: a.thumbnail.clone(),
                                        })
                                        .collect();
                                    let _ = ev.send(Event::ArtistsDone { seq, artists });
                                }
                                Err(e) => {
                                    let _ = ev.send(Event::SearchFailed {
                                        seq,
                                        message: format!("Search failed: {e}"),
                                    });
                                }
                            }
                        }
                        Command::OpenAlbum(browse_id) => {
                            match yt.get_music_album(&browse_id).await {
                                Ok(v) => {
                                    let tracks: Vec<TrackItem> =
                                        v.tracks.iter().map(track_from_item).collect();
                                    let _ = ev.send(Event::AlbumLoaded {
                                        browse_id,
                                        title: v.title.clone(),
                                        artist: v.artist.clone(),
                                        year: v.year.clone(),
                                        thumbnail: v.thumbnail.clone(),
                                        tracks,
                                    });
                                }
                                Err(e) => {
                                    let _ =
                                        ev.send(Event::BrowseFailed(format!("Album failed: {e}")));
                                }
                            }
                        }
                        Command::OpenArtist(artist_id) => {
                            match yt.get_music_artist(&artist_id).await {
                                Ok(p) => {
                                    let top: Vec<TrackItem> =
                                        p.top_songs.iter().map(track_from_item).collect();
                                    let albums: Vec<crate::track::AlbumRef> = p
                                        .albums
                                        .iter()
                                        .map(|a| crate::track::AlbumRef {
                                            browse_id: a.browse_id.clone(),
                                            title: a.title.clone(),
                                            artist: a.artist.clone(),
                                            year: a.year.clone(),
                                            thumbnail: a.thumbnail.clone(),
                                            track_count: a.track_count,
                                        })
                                        .collect();
                                    let _ = ev.send(Event::ArtistLoaded {
                                        browse_id: artist_id,
                                        name: p.name.clone(),
                                        subscribers: p.subscribers.clone(),
                                        thumbnail: p.thumbnail.clone(),
                                        top,
                                        albums,
                                    });
                                }
                                Err(e) => {
                                    let _ =
                                        ev.send(Event::BrowseFailed(format!("Artist failed: {e}")));
                                }
                            }
                        }
                        Command::AlbumCover { browse_id, url } => {
                            let (w, h, rgba) =
                                fetch_artwork(&yt, &url, 512)
                                    .await
                                    .unwrap_or((0, 0, Vec::new()));
                            let _ = ev.send(Event::AlbumArt {
                                browse_id,
                                width: w,
                                height: h,
                                rgba,
                            });
                        }
                        Command::OpenStream(track) => {
                            // The override decides which source actually
                            // plays; the original id stays the UI identity
                            // (events keep reporting track.video_id).
                            let source_id = effective_id(&overrides, &track.video_id);
                            // A fully cached track plays from disk instantly:
                            // no URL resolve, no stream, no first-byte wait.
                            let cached = cache.join(format!("{}.mp4", sanitize(&source_id)));
                            if let Ok(meta) = std::fs::metadata(&cached) {
                                if meta.len() > 1024 {
                                    let _ = ev.send(Event::TrackReady {
                                        video_id: track.video_id.clone(),
                                        path: cached,
                                    });
                                    return;
                                }
                            }
                            match resolve_stream_url(&yt, &source_id, &url_cache).await {
                                Ok(url) => {
                                    let spool =
                                        cache.join(format!("{}.stream", sanitize(&source_id)));
                                    match StreamBuffer::create(spool) {
                                        Ok(buffer) => {
                                            // Start fetching BEFORE telling the
                                            // UI, then wait until the decoder
                                            // header is local: constructing
                                            // the decoder on the event loop
                                            // froze the app until first bytes.
                                            let yt2 = yt.clone();
                                            let source2 = source_id.clone();
                                            let b2 = buffer.clone();
                                            let url2 = url.clone();
                                            let uc = Arc::clone(&url_cache);
                                            tokio::spawn(async move {
                                                fetch_stream(yt2, source2, b2, url2, uc).await
                                            });
                                            // Wait only for enough bytes to
                                            // build the decoder (moov + first
                                            // frames). Larger pre-buffers
                                            // delayed first audio without
                                            // reducing mid-song stalls; the
                                            // fetcher keeps filling while we
                                            // play. 96 KiB / 4 s is enough
                                            // for typical AAC-in-MP4 headers.
                                            let b3 = buffer.clone();
                                            let _ = tokio::task::spawn_blocking(move || {
                                                b3.wait_prefetched(
                                                    96 * 1024,
                                                    Duration::from_secs(4),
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
                            let source_id = effective_id(&overrides, &track.video_id);
                            let event = match download_track(
                                &yt, &track, &source_id, &cache, &ev, &url_cache,
                            )
                            .await
                            {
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
                        Command::DownloadTrack(track, lyrics_order) => {
                            // Cached under the effective source; the saved
                            // file keeps the original id (library identity).
                            let source_id = effective_id(&overrides, &track.video_id);
                            let result = async {
                                let cached = download_track(
                                    &yt, &track, &source_id, &cache, &ev, &url_cache,
                                )
                                .await?;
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
                                // lyrics view works offline for downloads
                                // (word timings included as enhanced LRC).
                                let lyrics_file_name =
                                    match fetch_lyrics(&yt, &track, &lyrics_order).await {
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
                            // 192 px covers Home cards (~150-172 pt) and
                            // HiDPI rows; 96 was upscaled into blur.
                            let url = thumbnail_at(&artwork_url(&track), 192);
                            // Always reply (width 0 = failure) so the
                            // UI pending counter cannot hang.
                            let (w, h, rgba) =
                                fetch_artwork(&yt, &url, 192)
                                    .await
                                    .unwrap_or((0, 0, Vec::new()));
                            let _ = ev.send(Event::Artwork {
                                video_id: track.video_id.clone(),
                                width: w,
                                height: h,
                                rgba,
                            });
                        }
                        Command::HeroArtwork(track) => {
                            let big = thumbnail_at(&artwork_url(&track), 544);
                            let (w, h, rgba) =
                                fetch_artwork(&yt, &big, 512)
                                    .await
                                    .unwrap_or((0, 0, Vec::new()));
                            let _ = ev.send(Event::HeroArtwork {
                                video_id: track.video_id.clone(),
                                width: w,
                                height: h,
                                rgba,
                            });
                        }
                        Command::Lyrics(track, lyrics_order) => {
                            let data = fetch_lyrics(&yt, &track, &lyrics_order).await;
                            let _ = ev.send(Event::LyricsReady {
                                video_id: track.video_id.clone(),
                                data,
                            });
                        }
                        Command::Prefetch(track) => {
                            // Warm the URL cache for the likely next track;
                            // a failure is silent (the real open retries).
                            let source_id = effective_id(&overrides, &track.video_id);
                            let _ = resolve_stream_url(&yt, &source_id, &url_cache).await;
                        }
                        Command::Explore => {
                            // Country charts: the explore page is served for
                            // the session's region (GL), so its top songs are
                            // what that country listens to. A failure is an
                            // empty shelf, never an error page.
                            let tracks = match yt.music().get_explore().await {
                                Ok(x) => x.top_songs.iter().map(track_from_item).collect(),
                                Err(_) => Vec::new(),
                            };
                            let _ = ev.send(Event::ExploreResults(tracks));
                        }
                        Command::HomeFeed => {
                            // Same source page Echo's Home browses
                            // (FEmusic_home), localized by the session region.
                            match yt.music().get_home().await {
                                Ok(f) => {
                                    let _ = ev.send(Event::HomeFeedDone {
                                        shelves: map_home_shelves(f.shelves),
                                        continuation: f.continuation_token,
                                        append: false,
                                    });
                                }
                                Err(e) => {
                                    let _ = ev.send(Event::HomeFeedFailed(format!("{e}")));
                                }
                            }
                        }
                        Command::HomeFeedMore(token) => {
                            match yt.music().get_home_continuation(&token).await {
                                Ok(f) => {
                                    let _ = ev.send(Event::HomeFeedDone {
                                        shelves: map_home_shelves(f.shelves),
                                        continuation: f.continuation_token,
                                        append: true,
                                    });
                                }
                                Err(e) => {
                                    let _ = ev.send(Event::HomeFeedFailed(format!("{e}")));
                                }
                            }
                        }
                        Command::SetOverrides(list) => {
                            if let Ok(mut map) = overrides.lock() {
                                map.clear();
                                map.extend(list);
                            }
                        }
                        Command::Related(track, round, taste, continue_radio) => {
                            // The YT Music related list is the real
                            // genre/vibe pool for this song (the watch-next
                            // panel proved useless live: automix errors and
                            // the plain panel holds only the seed).
                            let mut pool: Vec<TrackItem> = Vec::new();
                            // 1. The real radio queue: /next with the
                            // RDAMVM playlist, paged with continuations so
                            // replays of the same song go deeper.
                            let session = radio.lock().ok().and_then(|m| {
                                m.iter()
                                    .rev()
                                    .find(|s| continue_radio && s.members.contains(&track.video_id))
                                    .map(|s| (s.token.clone(), s.playlist.clone()))
                            });
                            let (token, queue_pl) = match session {
                                Some((t, p)) => (Some(t), Some(p)),
                                None => (None, None),
                            };
                            let mut page = fetch_up_next_page(
                                &yt,
                                &track.video_id,
                                token.as_deref(),
                                queue_pl.as_deref(),
                            )
                            .await;
                            // A stale token: start the radio over.
                            if page.is_err() && token.is_some() {
                                page = fetch_up_next_page(&yt, &track.video_id, None, None).await;
                            }
                            let mut from_radio = false;
                            match page {
                                Ok(page) => {
                                    let playlist = page
                                        .playlist_id
                                        .or(queue_pl)
                                        .unwrap_or_else(|| format!("RDAMVM{}", track.video_id));
                                    if let (Some(token), Ok(mut m)) =
                                        (page.continuation, radio.lock())
                                    {
                                        let mut members = m
                                            .iter()
                                            .position(|s| s.playlist == playlist)
                                            .map(|i| m.remove(i).members)
                                            .unwrap_or_default();
                                        members.insert(track.video_id.clone());
                                        members
                                            .extend(page.tracks.iter().map(|t| t.video_id.clone()));
                                        m.push(RadioSession {
                                            playlist,
                                            token,
                                            members,
                                        });
                                        if m.len() > 8 {
                                            m.remove(0);
                                        }
                                    }
                                    // The first page often holds only the seed.
                                    from_radio =
                                        page.tracks.iter().any(|t| t.video_id != track.video_id);
                                    if from_radio {
                                        pool = page.tracks;
                                    }
                                }
                                Err(e) => {
                                    logging::audio_always(format!("automix radio unavailable: {e}"))
                                }
                            }
                            // 2. The related list fills in when the radio
                            // gave nothing.
                            if pool.is_empty() {
                                match yt.music().get_related(&track.video_id).await {
                                    Ok(nodes) => pool = smart_from_related(&track, &nodes),
                                    Err(e) => logging::audio_always(format!(
                                        "related list unavailable: {e}"
                                    )),
                                }
                            }
                            let radio_ok = !pool.is_empty();
                            // Drift: when this seed's pool has mostly been
                            // served, expand from the last served track so
                            // the radio moves on instead of repeating.
                            let served_snapshot: Vec<String> = served
                                .lock()
                                .ok()
                                .and_then(|m| m.get(&track.video_id).cloned())
                                .unwrap_or_default();
                            let fresh_count = pool
                                .iter()
                                .filter(|t| !served_snapshot.contains(&t.video_id))
                                .count();
                            if !from_radio && fresh_count < 7 {
                                if let Some(drift_id) = served_snapshot.last() {
                                    if let Ok(nodes) = yt.music().get_related(drift_id).await {
                                        pool.extend(smart_from_related(&track, &nodes));
                                        logging::audio_always(
                                            "smart queue: drifting to the next radio seed",
                                        );
                                    }
                                }
                            }
                            let mut own: Vec<TrackItem> = Vec::new();
                            if !from_radio && pool.len() < 20 && !track.artist.trim().is_empty() {
                                if let Ok(r) = yt
                                    .search_music(&track.artist, Some(MusicSearchFilter::Songs))
                                    .await
                                {
                                    own = r.songs.iter().map(track_from_item).collect();
                                }
                            }
                            let tracks = if radio_ok {
                                let mut guard = served.lock().unwrap_or_else(|p| p.into_inner());
                                let list = guard.entry(track.video_id.clone()).or_default();
                                let out = if from_radio {
                                    radio_order(&track, pool, list)
                                } else {
                                    merge_smart_queue(&track, pool, &own, &taste, list, round)
                                };
                                logging::audio_always(format!(
                                    "smart queue: {} fresh tracks (round {round}, \
                                     {} served so far)",
                                    out.len(),
                                    list.len()
                                ));
                                out
                            } else {
                                // Radio and related both unavailable: the old
                                // search merge.
                                let mut radio_results: Vec<TrackItem> = Vec::new();
                                let query = format!("{} radio", track.artist);
                                if let Ok(r) = yt
                                    .search_music(&query, Some(MusicSearchFilter::Songs))
                                    .await
                                {
                                    radio_results = r.songs.iter().map(track_from_item).collect();
                                }
                                merge_related(&track, &own, &radio_results, round)
                            };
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
                ..Default::default()
            },
            LyricLine {
                start: 63.25,
                text: "Again now".to_string(),
                words: vec![
                    LyricWord {
                        start: 63.25,
                        text: "Again ".to_string(),
                    },
                    LyricWord {
                        start: 64.0,
                        text: "now".to_string(),
                    },
                ]
                .into_iter()
                .collect::<Vec<_>>(),
                ..Default::default()
            },
        ]);
        let text = serialize_lyrics(&data);
        assert!(text.contains("[00:12.50]Hello world"));
        assert!(text.contains("[01:03.25]<01:03.25>Again <01:04.00>now"));
        match parse_downloaded_lyrics(&text) {
            LyricsData::Timed(lines) => {
                assert_eq!(lines.len(), 2);
                assert!((lines[0].start - 12.5).abs() < 1e-9);
                assert!((lines[1].start - 63.25).abs() < 1e-9);
                // Word timings survive the sidecar round trip.
                assert_eq!(lines[1].words.len(), 2);
                assert_eq!(lines[1].words[0].text, "Again ");
                assert!((lines[1].words[1].start - 64.0).abs() < 1e-9);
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
    fn parse_ttml_words_spaces_and_roles() {
        let ttml = r#"<?xml version="1.0" encoding="UTF-8"?>
<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttm="http://www.w3.org/ns/ttml#metadata"
    xmlns:itunes="http://itunes.apple.com/lyric-ttml-extensions" itunes:timing="Word">
<body>
<p begin="00:01.000" end="00:03.500" ttm:agent="v1">
  <span begin="00:01.000" end="00:01.800">Just </span>
  <span begin="00:01.900" end="00:02.300">a</span>
  <span begin="00:02.400" end="00:03.500">test</span>
  <span ttm:role="x-translation" xml:lang="zh-CN">测试</span>
</p>
<p begin="5.5s" end="7s">Line only</p>
</body></tt>"#;
        let lines = parse_ttml(ttml).expect("ttml parses");
        assert_eq!(lines.len(), 2);
        assert!((lines[0].start - 1.0).abs() < 1e-9);
        assert_eq!(lines[0].text, "Just a test");
        assert_eq!(lines[0].words.len(), 3, "translation span is skipped");
        assert_eq!(lines[0].words[0].text, "Just");
        assert_eq!(lines[0].words[1].text, " a", "space rides the next word");
        assert!((lines[0].words[2].start - 2.4).abs() < 1e-9);
        assert!((lines[1].start - 5.5).abs() < 1e-9);
        assert!(lines[1].words.is_empty(), "line-only TTML has no words");
    }

    #[test]
    fn yt_dlp_output_parsing() {
        assert_eq!(
            first_stream_url("https://rr1.googlevideo.com/x?expire=1\n").as_deref(),
            Some("https://rr1.googlevideo.com/x?expire=1")
        );
        // Multiple lines: the first URL wins; noise is ignored.
        assert_eq!(
            first_stream_url("WARNING: x\nhttps://a/one\nhttps://a/two\n").as_deref(),
            Some("https://a/one")
        );
        assert_eq!(first_stream_url("ERROR: nope\n"), None);
    }

    #[test]
    fn thumbnail_urls_are_upscaled_safely() {
        // YT Music thumbnail spec: rewritten to the requested size.
        assert_eq!(
            thumbnail_at(
                "https://lh3.googleusercontent.com/abc=w120-h120-l90-rj",
                192
            ),
            "https://lh3.googleusercontent.com/abc=w192-h192-l90-rj"
        );
        // Non-size query params stay untouched (never corrupt a URL).
        assert_eq!(
            thumbnail_at("https://i.ytimg.com/vi/x/hqdefault.jpg?sqp=abc", 192),
            "https://i.ytimg.com/vi/x/hqdefault.jpg?sqp=abc"
        );
        assert_eq!(thumbnail_at("https://x/y.jpg", 192), "https://x/y.jpg");
    }

    #[test]
    fn merge_related_interleaves_and_dedupes() {
        let mk = |id: &str, artist: &str| TrackItem {
            video_id: id.to_string(),
            title: format!("Song {id}"),
            artist: artist.to_string(),
            album: None,
            album_id: None,
            artist_id: None,
            duration: None,
            duration_secs: None,
            artwork: None,
        };
        let seed = mk("seed", "Seed Artist");
        let own = vec![mk("o1", "Seed Artist"), mk("dup", "Other")];
        let radio = vec![
            mk("r1", "Similar"),
            mk("dup", "Other"),
            mk("o1", "Seed Artist"),
            mk("r2", "Similar2"),
        ];
        let merged = merge_related(&seed, &own, &radio, 0);
        let ids: Vec<&str> = merged.iter().map(|t| t.video_id.as_str()).collect();
        assert_eq!(ids, ["o1", "r1", "dup", "r2"]);
        // A new round yields a different order after the lead: replaying
        // the same song must not add the same songs again.
        let again = merge_related(&seed, &own, &radio, 1);
        let ids2: Vec<&str> = again.iter().map(|t| t.video_id.as_str()).collect();
        assert_eq!(ids2[0], "o1", "the seed artist's song always leads");
        assert_ne!(ids2, ids, "but the rest rotates between replays");
        // The seed itself never comes back as a related track.
        let own = vec![mk("seed", "Seed Artist")];
        assert!(merge_related(&seed, &own, &[], 0).is_empty());
    }

    #[test]
    #[ignore = "live network probe: prints two pages of the automix radio"]
    fn probe_automix_radio() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let yt = Innertube::new().await.unwrap();
            let r = yt
                .search_music("daft punk one more time", Some(MusicSearchFilter::Songs))
                .await
                .unwrap();
            let seed = track_from_item(&r.songs[0]);
            println!("SEED: {} / {} / {}", seed.video_id, seed.title, seed.artist);
            match yt.music().get_lyrics(&seed.video_id).await {
                Ok(l) => println!(
                    "LYRICS: synced={} len={} first={:?}",
                    l.is_synced,
                    l.lyrics_text.len(),
                    l.lyrics_text.lines().next()
                ),
                Err(e) => println!("LYRICS ERR: {e}"),
            }
            let page1 = fetch_up_next_page(&yt, &seed.video_id, None, None)
                .await
                .unwrap();
            let token = page1.continuation.clone();
            let playlist = page1.playlist_id.clone();
            println!(
                "PAGE 1: {} tracks, token {}, playlist {:?}",
                page1.tracks.len(),
                token.is_some(),
                playlist
            );
            for t in page1.tracks.iter().take(10) {
                println!("  {} | {} | {}", t.video_id, t.title, t.artist);
            }
            if let Some(token) = token {
                let page2 =
                    fetch_up_next_page(&yt, &seed.video_id, Some(&token), playlist.as_deref())
                        .await
                        .unwrap();
                println!("PAGE 2: {} tracks", page2.tracks.len());
                let overlap = page2
                    .tracks
                    .iter()
                    .filter(|t| page1.tracks.iter().any(|p| p.video_id == t.video_id))
                    .count();
                println!("OVERLAP page1/page2: {overlap}");
                for t in page2.tracks.iter().take(8) {
                    println!("  {} | {} | {}", t.video_id, t.title, t.artist);
                }
            }
        });
    }

    #[test]
    fn parses_up_next_panel_and_continuation() {
        let raw = serde_json::json!({
            "contents": { "singleColumnMusicWatchNextResultsRenderer": {
                "playlistPanelRenderer": {
                    "contents": [
                        { "playlistPanelVideoRenderer": {
                            "videoId": "seed",
                            "title": { "runs": [ { "text": "Seed" } ] },
                            "lengthText": { "runs": [ { "text": "3:20" } ] }
                        } },
                        { "playlistPanelVideoRenderer": {
                            "videoId": "a1",
                            "title": { "runs": [ { "text": "A1" } ] },
                            "longBylineText": { "runs": [ { "text": "Artist One" } ] },
                            "lengthText": { "runs": [ { "text": "4:01" } ] }
                        } },
                        { "playlistPanelVideoRenderer": {
                            "videoId": "short",
                            "title": { "runs": [ { "text": "Short" } ] },
                            "lengthText": { "runs": [ { "text": "0:15" } ] }
                        } }
                    ],
                    "continuations": [
                        { "nextRadioContinuationData": { "continuation": "tok123" } }
                    ]
                }
            } }
        });
        let page = up_next_from_raw(&raw).unwrap();
        assert_eq!(page.continuation.as_deref(), Some("tok123"));
        assert_eq!(page.playlist_id, None);
        let tracks = page.tracks;
        let ids: Vec<&str> = tracks.iter().map(|t| t.video_id.as_str()).collect();
        assert_eq!(ids, ["seed", "a1"], "shorts are dropped");
        assert_eq!(tracks[1].artist, "Artist One");
        assert_eq!(tracks[1].duration_secs, Some(241));
    }

    #[test]
    fn related_list_maps_and_filters() {
        let mk = |id: &str, artist: &str| TrackItem {
            video_id: id.to_string(),
            title: format!("Song {id}"),
            artist: artist.to_string(),
            album: None,
            album_id: None,
            artist_id: None,
            duration: None,
            duration_secs: None,
            artwork: None,
        };
        let item = |id: &str, dur: &str| MusicResponsiveListItemNode {
            id: Some(id.to_string()),
            title: format!("Song {id}"),
            duration: Some(dur.to_string()),
            ..Default::default()
        };
        let seed = mk("seed", "Seed Artist");
        let nodes = [
            item("seed", "3:20"),  // the seed itself
            item("short", "0:20"), // short: dropped
            item("s1", "3:05"),
            item("s1", "3:05"), // duplicate
            item("s2", "4:10"),
        ];
        let smart = smart_from_items(&seed, nodes.iter());
        let ids: Vec<&str> = smart.iter().map(|t| t.video_id.as_str()).collect();
        assert_eq!(ids, ["s1", "s2"]);
    }

    #[test]
    fn smart_queue_replay_serves_fresh_tracks() {
        let mk = |id: &str, artist: &str| TrackItem {
            video_id: id.to_string(),
            title: format!("Song {id}"),
            artist: artist.to_string(),
            album: None,
            album_id: None,
            artist_id: None,
            duration: None,
            duration_secs: None,
            artwork: None,
        };
        let seed = mk("seed", "Seed Artist");
        let pool: Vec<TrackItem> = (0..30)
            .map(|i| {
                mk(
                    &format!("p{i}"),
                    if i % 3 == 0 { "Liked Artist" } else { "Other" },
                )
            })
            .collect();
        let taste = vec![("likedartist".to_string(), 50u32)];
        let mut served: Vec<String> = Vec::new();
        let first = merge_smart_queue(&seed, pool.clone(), &[], &taste, &mut served, 0);
        assert_eq!(first.len(), 20);
        assert_eq!(served.len(), 20);
        // Replaying the same song serves only tracks the first pass did not.
        let second = merge_smart_queue(&seed, pool.clone(), &[], &taste, &mut served, 1);
        assert_eq!(second.len(), 10);
        for t in &second {
            assert!(
                !first.iter().any(|x| x.video_id == t.video_id),
                "replay must serve fresh tracks"
            );
        }
        // The pool is exhausted: the memory resets instead of going silent.
        let third = merge_smart_queue(&seed, pool.clone(), &[], &taste, &mut served, 2);
        assert!(!third.is_empty());
    }

    #[test]
    fn parse_lastwave_word_json() {
        let track = TrackItem {
            video_id: "x".to_string(),
            title: "Wildest Dreams".to_string(),
            artist: "Taylor Swift".to_string(),
            album: None,
            album_id: None,
            artist_id: None,
            duration: None,
            duration_secs: Some(219),
            artwork: None,
        };
        let v: serde_json::Value = serde_json::from_str(
            r#"{"title":"Wildest Dreams","artist":"Taylor Swift","syncType":"word",
                "lines":[{"start":14386,"end":16564,"text":"He said",
                          "words":[{"text":"He ","start":14386},{"text":"said","start":14478}]}]}"#,
        )
        .unwrap();
        match parse_lastwave(&v, &track) {
            Some(LyricsData::Timed(lines)) => {
                assert_eq!(lines.len(), 1);
                assert!((lines[0].start - 14.386).abs() < 1e-9);
                assert_eq!(lines[0].words.len(), 2);
                assert!((lines[0].words[1].start - 14.478).abs() < 1e-9);
            }
            _ => panic!("expected word-timed lyrics"),
        }
        // A response for a different song is rejected, not displayed.
        let other: serde_json::Value = serde_json::from_str(
            r#"{"title":"Completely Different","artist":"Someone Else","lines":[]}"#,
        )
        .unwrap();
        assert!(parse_lastwave(&other, &track).is_none());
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

    #[test]
    fn cache_cap_evicts_stale_stream_spools() {
        let dir = std::env::temp_dir().join(format!("oopylo-cap-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let old_stream = dir.join("old.stream");
        let keep_stream = dir.join("keep.stream");
        let old_mp4 = dir.join("old.mp4");
        std::fs::write(&old_stream, vec![0u8; 64]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(15));
        std::fs::write(&old_mp4, vec![0u8; 64]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(15));
        std::fs::write(&keep_stream, vec![0u8; 64]).unwrap();

        let prev = CACHE_CAP_SETTING.swap(70, Ordering::Relaxed);
        enforce_cache_cap(&dir, &keep_stream);
        CACHE_CAP_SETTING.store(prev, Ordering::Relaxed);

        assert!(!old_stream.exists(), "oldest .stream should be evicted");
        assert!(!old_mp4.exists(), "oldest .mp4 should be evicted");
        assert!(
            keep_stream.exists(),
            "kept spool file must never be evicted"
        );

        cleanup_stale_spools(&dir);
        assert!(!keep_stream.exists(), "startup cleanup removes .stream");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
