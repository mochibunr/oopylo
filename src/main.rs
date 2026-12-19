// No console window when the release .exe is launched from Explorer.
// Debug builds and tests keep their console output.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod anim;
mod audio;
mod library;
mod logging;
mod lyrics;
mod media;
mod now_playing;
mod playback;
mod player;
mod provider;
mod queue;
mod rows;
mod settings;
mod settings_page;
mod sidebar;
mod stream;
mod theme;
mod track;
mod transport;
mod views;

#[cfg(test)]
mod test_http;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::time::Duration;

use rust_glass::input::Key;
use rust_glass::prelude::*;

use audio::AudioEngine;
use library::Library;
use media::MediaIntegration;
use provider::{Command, Event, ProviderHandle};
use rows::{RowAction, RowKind};
use track::{LyricsData, TrackItem};
use transport::{Recovery, ResumePoint, Transport, TransportState};
use views::{empty_state, track_list, ViewOutcome};

/// oopylo is designed like a macOS app (SwiftUI-style Liquid Glass surfaces)
/// but runs as a native window on Windows and Linux: the OS titlebar/window
/// controls stay native, and the glass chrome lives inside the window.
/// Module map: provider (network, swappable source boundary), audio
/// (rodio), library (JSON persistence), queue (pure queue ops), rows/views
/// (list UI), sidebar/player/lyrics/playback (chrome + transport logic),
/// media (playwire SMTC/MPRIS); this file coordinates state and chrome.
const F_HOME: usize = 0;
const F_SEARCH: usize = 1;
const F_NOWPLAYING: usize = 2;
const F_QUEUE: usize = 3;
const F_LYRICS: usize = 4;
const F_FAVORITES: usize = 5;
const F_HISTORY: usize = 6;
const F_DOWNLOADS: usize = 7;
const F_SETTINGS: usize = 8;
const F_PLAYLIST_BASE: usize = 9;

/// Width of the compact icon rail, in points.
pub(crate) const RAIL_W: f32 = 72.0;

/// Snapshot of whichever collection a destructive action touched,
/// restored exactly by the undo banner. `at` is ctx.time (set when the
/// pending undo lands in `update`).
#[derive(Default)]
struct UndoState {
    label: String,
    queue: Option<(Vec<TrackItem>, Option<usize>)>,
    history: Option<Vec<crate::library::HistoryEntry>>,
    favorites: Option<Vec<TrackItem>>,
    playlist: Option<(usize, Vec<TrackItem>)>,
    downloads: Option<Vec<crate::library::DownloadRecord>>,
    at: f64,
}

/// Fingerprint of home_picks inputs: (day, history, favorites, queue,
/// playlist tracks, downloads, excluded track id).
type HomePicksKey = (u64, usize, usize, usize, usize, usize, Option<String>);

struct OopyloApp {
    query: String,
    results: Vec<TrackItem>,
    /// Local picks shown on the Home page (recomputed when inputs change).
    home_tracks: Vec<TrackItem>,
    library: Library,
    library_path: PathBuf,
    settings: settings::Settings,
    settings_path: PathBuf,
    /// OS appearance, from the window when known (Auto theme follows it).
    os_dark: bool,
    /// Scratch text fields for settings (persist across frames).
    download_folder_edit: String,
    import_path_edit: String,
    confirm_clear_cache: bool,
    confirm_reset: bool,
    /// `?` shortcuts overlay is open.
    show_shortcuts: bool,
    /// Sleep timer deadline in ctx.time seconds (None = off).
    sleep_at: Option<f64>,
    /// Sleep at the end of the current track instead.
    sleep_at_track_end: bool,
    /// Downloads folder for this session (fixed at startup from settings).
    downloads_dir: PathBuf,
    /// Lyrics page is in immersive mode: player and sidebar hidden.
    lyrics_immersive: bool,
    /// The inline queue under the immersive lyrics controls is open.
    lyrics_queue_open: bool,
    /// A restored session waits paused at this position.
    restore_paused: Option<f32>,
    /// One-time startup work (restore page/track) has run.
    startup_done: bool,
    /// Seek bar drag state (the play position must not overwrite it).
    seek_dragging: bool,
    /// Sidebar edge is being dragged (uses a fast spring while true).
    resizing_sidebar: bool,
    /// Raw pointer x from the last sidebar drag frame (decides snap/hide).
    sidebar_drag_raw: f32,
    /// A double-click reset is in progress; ignore the rest of that drag.
    sidebar_reset_drag: bool,
    /// Last live-scrub target, for throttling seeks while dragging.
    last_scrub_seek: f32,
    current_track: Option<TrackItem>,
    queue_pos: Option<usize>,
    status: String,
    loading: bool,
    folder: usize,
    seek_secs: f32,
    transport: TransportState,
    /// Position captured before a source switch, applied once after it.
    resume: ResumePoint,
    /// Recovery budget for the current track (max 3 attempts).
    recovery: Recovery,
    /// ctx.time when the pending recovery retry may be sent (backoff).
    recovery_due: Option<f64>,
    /// Whether the pending recovery retry uses the whole-file download.
    recovery_use_download: bool,
    /// Position where the last recovery resumed; the budget resets only
    /// after 30 s of healthy playback past it.
    healthy_from: Option<Duration>,
    /// Set when a Repeat reload was issued: if the source ends again with no
    /// audible progress, stop instead of reloading forever.
    repeat_guard_id: Option<String>,
    audio: AudioEngine,
    provider: ProviderHandle,
    artwork: HashMap<String, ImageId>,
    artwork_requested: HashSet<String>,
    /// Failed row artwork retried once already (avoids a per-frame retry loop).
    artwork_retried: HashSet<String>,
    art_pending: usize,
    /// High-res art for the current track: (video_id, image).
    hero_art: Option<(String, ImageId)>,
    /// Video id whose hero art request is in flight / done.
    hero_requested: Option<String>,
    shuffle_bag: VecDeque<usize>,
    bag_for_len: usize,
    play_stack: Vec<TrackItem>,
    stack_cursor: Option<usize>,
    pending_record: bool,
    failed_track: Option<TrackItem>,
    end_handled_id: Option<String>,
    lyrics_following: bool,
    lyrics_jump_center: bool,
    search_failed_query: Option<String>,
    /// Rc so each lyrics frame can borrow the data instead of deep-cloning
    /// every line/word string sixty times a second.
    lyrics_data: Option<std::rc::Rc<LyricsData>>,
    lyrics_for_id: Option<String>,
    lyrics_loading: bool,
    /// Cached wrapped lyric rows (stable across the sidebar spring).
    lyrics_wrap_cache: Option<crate::lyrics::LyricsWrapCache>,
    /// Audio output devices, enumerated on entering Settings (not per frame).
    devices_cache: Vec<(String, bool)>,
    /// Fingerprint of the inputs home_picks was last computed from.
    home_key: Option<HomePicksKey>,
    /// Query of the in-flight search (keys the result cache on completion).
    pending_query: Option<String>,
    /// Last completed search: re-submitting it shows results instantly
    /// while the fresh request runs.
    last_search: Option<(String, Vec<TrackItem>)>,
    vol_dragging: bool,
    media: MediaIntegration,
    sidebar_open: bool,
    /// Sidebar is settled in the compact rail: vertical player lives in it
    /// (set every frame in draw from the sidebar target).
    compact_player: bool,
    prev_volume: f32,
    undo: Option<UndoState>,
    pending_undo: Option<UndoState>,
    pending_toast: Option<String>,
    /// Row whose hover actions are showing. Persisted across frames so
    /// the pointer can travel from the row body onto its buttons.
    hover_key: Option<u64>,
    /// Search field (in the sidebar) capture for suggestions/Ctrl+F.
    search_rect: Option<Rect>,
    search_id: Option<Id>,
    search_focused: bool,
    /// Grace frames keeping the recent-search popup alive while a click lands.
    search_suggest_grace: u8,
    /// Debounced live search state.
    live_search_prev: String,
    live_search_due: Option<f64>,
    /// Extracted vibrant accent RGB from the current track's hero artwork.
    adaptive_accent: Option<(u8, u8, u8)>,
    /// Automix fade-in state: `pending` survives Loading/Buffering until Playing.
    automix_pending_fade_in: bool,
    automix_fade_in_at: Option<f64>,
    automix_prefetched_id: Option<String>,
    /// Last track ID for which Smart Queue requested related songs.
    smart_queue_for_id: Option<String>,
    /// Any text field had focus this frame: plain keys (Space, arrows,
    /// '/', '?') must go to the field, not to playback shortcuts.
    text_focus: bool,
    /// Video IDs with a download in flight.
    downloading: HashSet<String>,
    /// Folder value whose playlist name is being edited inline.
    editing_playlist: Option<usize>,
    /// Lyrics corner controls idle tracking (ctx.time of last activity).
    lyrics_last_active: f64,
    prev_folder: usize,
    /// Queue drag-reorder state (handle drags; see rows.rs Drag* actions).
    drag_idx: Option<usize>,
    drag_pointer_y: Option<f32>,
    queue_centers: Vec<(usize, f32)>,
    debug_printed: bool,
    last_screen: (f32, f32),
}

impl OopyloApp {
    fn new() -> Self {
        Self::with_paths(
            data_dir().join("library.json"),
            data_dir().join("settings.json"),
        )
    }

    /// Construct with explicit persistence paths (tests use temp files).
    fn with_paths(library_path: PathBuf, settings_path: PathBuf) -> Self {
        let library = Library::load(&library_path);
        let settings = settings::Settings::load(&settings_path);
        logging::set_verbose_audio(settings.audio.verbose_audio_logging);
        let mut library = library;
        // First run: start from the user's configured defaults.
        if !library_path.exists() {
            library.volume = settings.playback.default_volume;
            library.lyrics_offset = settings.lyrics.default_offset;
        }
        let prev_volume = if library.volume > 0.0 {
            library.volume
        } else {
            settings.playback.default_volume
        };
        let device = settings.audio.output_device.clone();
        let dl_dir = settings
            .storage
            .download_folder
            .clone()
            .unwrap_or_else(downloads_dir);
        Self {
            query: String::new(),
            results: Vec::new(),
            home_tracks: Vec::new(),
            library,
            library_path,
            settings,
            settings_path,
            os_dark: false,
            download_folder_edit: String::new(),
            import_path_edit: String::new(),
            confirm_clear_cache: false,
            confirm_reset: false,
            show_shortcuts: false,
            sleep_at: None,
            sleep_at_track_end: false,
            lyrics_immersive: false,
            lyrics_queue_open: false,
            restore_paused: None,
            startup_done: false,
            seek_dragging: false,
            resizing_sidebar: false,
            sidebar_drag_raw: 0.0,
            sidebar_reset_drag: false,
            last_scrub_seek: 0.0,
            current_track: None,
            queue_pos: None,
            status: String::new(),
            loading: false,
            folder: F_SEARCH,
            seek_secs: 0.0,
            transport: TransportState::new(),
            resume: ResumePoint::default(),
            recovery: Recovery::new(3),
            recovery_due: None,
            recovery_use_download: false,
            healthy_from: None,
            repeat_guard_id: None,
            audio: AudioEngine::new(device.as_deref()),
            provider: provider::spawn(cache_dir(), dl_dir.clone()),
            downloads_dir: dl_dir,
            artwork: HashMap::new(),
            artwork_requested: HashSet::new(),
            artwork_retried: HashSet::new(),
            art_pending: 0,
            hero_art: None,
            hero_requested: None,
            shuffle_bag: VecDeque::new(),
            bag_for_len: 0,
            play_stack: Vec::new(),
            stack_cursor: None,
            pending_record: false,
            failed_track: None,
            end_handled_id: None,
            lyrics_following: true,
            lyrics_jump_center: false,
            search_failed_query: None,
            lyrics_data: None,
            lyrics_for_id: None,
            lyrics_loading: false,
            lyrics_wrap_cache: None,
            devices_cache: Vec::new(),
            home_key: None,
            pending_query: None,
            last_search: None,
            vol_dragging: false,
            media: MediaIntegration::new(),
            sidebar_open: true,
            compact_player: false,
            prev_volume,
            undo: None,
            pending_undo: None,
            pending_toast: None,
            hover_key: None,
            search_rect: None,
            search_id: None,
            search_focused: false,
            search_suggest_grace: 0,
            live_search_prev: String::new(),
            live_search_due: None,
            adaptive_accent: None,
            automix_pending_fade_in: false,
            automix_fade_in_at: None,
            automix_prefetched_id: None,
            smart_queue_for_id: None,
            text_focus: false,
            downloading: HashSet::new(),
            editing_playlist: None,
            lyrics_last_active: 0.0,
            prev_folder: F_SEARCH,
            drag_idx: None,
            drag_pointer_y: None,
            queue_centers: Vec::new(),
            debug_printed: false,
            last_screen: (0.0, 0.0),
        }
    }

    fn save_settings(&self) {
        self.settings.save(&self.settings_path);
    }

    /// Role-based colors for the current appearance.
    pub(crate) fn palette(&self) -> theme::Palette {
        theme::palette(&self.settings.appearance, self.os_dark, self.adaptive_accent)
    }

    /// Motion helper honoring the Reduce motion setting.
    pub(crate) fn motion(&self) -> anim::Motion {
        anim::Motion::new(self.settings.appearance.reduce_motion)
    }

    /// Downloads folder for this session (fixed at startup from settings).
    pub(crate) fn downloads_dir(&self) -> PathBuf {
        self.downloads_dir.clone()
    }

    fn save_library(&self) {
        self.library.save(&self.library_path);
    }

    fn current_track(&self) -> Option<&TrackItem> {
        self.current_track.as_ref()
    }

    fn current_id(&self) -> Option<String> {
        self.current_track.as_ref().map(|t| t.video_id.clone())
    }

    fn can_go_next(&self) -> bool {
        if self.current_track.is_none() {
            return false;
        }
        if self.library.shuffle && self.library.queue.len() > 1 {
            return true;
        }
        match self.queue_pos {
            Some(i) => i + 1 < self.library.queue.len(),
            None => !self.library.queue.is_empty(),
        }
    }

    fn can_go_previous(&mut self) -> bool {
        self.current_track.is_some()
            && (self.queue_pos.map(|i| i > 0).unwrap_or(false)
                || self.stack_cursor.map(|c| c > 0).unwrap_or(false)
                || self.audio.position() > Duration::from_secs(3))
    }

    fn submit_search(&mut self) {
        self.submit_search_impl(true);
    }

    fn submit_search_impl(&mut self, record_history: bool) {
        if std::env::var_os("OOPLYLO_DEBUG_LAYOUT").is_some() {
            eprintln!(
                "DEBUG submit_search query={:?} loading={}",
                self.query, self.loading
            );
        }
        let q = self.query.trim().to_string();
        if q.is_empty() || self.loading {
            return;
        }
        self.live_search_due = None;
        self.live_search_prev = self.query.clone();
        self.folder = F_SEARCH;
        if record_history {
            self.library.push_recent_search(&q);
            self.save_library();
        }
        // Same query as last time: show its results immediately instead of
        // an empty page while the network request runs.
        if let Some((last_q, cached)) = &self.last_search {
            if last_q == &q {
                self.results = cached.clone();
            }
        }
        self.pending_query = Some(q.clone());
        self.loading = true;
        self.search_failed_query = Some(q.clone());
        self.status = format!("Searching for “{q}”...");
        if self.provider.cmd.send(Command::Search(q)).is_err() {
            self.loading = false;
            self.status = "Provider unavailable".to_string();
        }
    }

    fn track_by_id(&self, video_id: &str) -> Option<TrackItem> {
        if let Some(t) = &self.current_track {
            if t.video_id == video_id {
                return Some(t.clone());
            }
        }
        if let Some(t) = self.results.iter().find(|t| t.video_id == video_id) {
            return Some(t.clone());
        }
        if let Some(t) = self.library.queue.iter().find(|t| t.video_id == video_id) {
            return Some(t.clone());
        }
        if let Some(t) = self
            .library
            .favorites
            .iter()
            .find(|t| t.video_id == video_id)
        {
            return Some(t.clone());
        }
        for p in &self.library.playlists {
            if let Some(t) = p.tracks.iter().find(|t| t.video_id == video_id) {
                return Some(t.clone());
            }
        }
        if let Some(t) = self
            .library
            .history
            .iter()
            .find(|h| h.track.video_id == video_id)
            .map(|h| h.track.clone())
        {
            return Some(t);
        }
        self.library
            .downloads
            .iter()
            .find(|r| r.video_id() == video_id)
            .map(|r| r.track.clone())
    }

    fn drain_events(&mut self, ctx: &mut Context) {
        while let Ok(ev) = self.provider.events.try_recv() {
            match ev {
                Event::SearchDone(tracks) => {
                    self.loading = false;
                    self.search_failed_query = None;
                    // Collapse near-duplicates (same title+artist+duration
                    // under different video IDs) into one row.
                    let mut deduped: Vec<TrackItem> = Vec::with_capacity(tracks.len());
                    for t in tracks {
                        if !deduped.iter().any(|s| crate::track::same_song(s, &t)) {
                            deduped.push(t);
                        }
                    }
                    self.status = if deduped.is_empty() {
                        "No songs found. Try different words.".to_string()
                    } else {
                        format!("{} songs", deduped.len())
                    };
                    if let Some(q) = self.pending_query.take() {
                        self.last_search = Some((q, deduped.clone()));
                    }
                    self.results = deduped;
                }
                Event::Failed(msg) => {
                    self.loading = false;
                    self.pending_query = None;
                    if self.transport.state == Transport::Loading {
                        self.transport.state = Transport::Idle;
                    }
                    self.status = msg;
                }
                Event::StreamOpened { video_id, buffer } => {
                    let is_current = self
                        .current_track()
                        .map(|t| t.video_id == video_id)
                        .unwrap_or(false);
                    if !is_current {
                        buffer.abort();
                        continue;
                    }
                    match self.audio.load_buffer(buffer, self.library.volume) {
                        Ok(()) => self.on_source_ready(),
                        Err(e) => {
                            self.begin_stream_fallback(&format!("Streaming failed ({e})"));
                        }
                    }
                }
                Event::TrackReady { video_id, path } => {
                    let is_current = self
                        .current_track()
                        .map(|t| t.video_id == video_id)
                        .unwrap_or(false);
                    if !is_current {
                        continue;
                    }
                    match self.audio.load_file(&path, self.library.volume) {
                        Ok(()) => self.on_source_ready(),
                        Err(e) => {
                            self.loading = false;
                            self.transport.state = Transport::Idle;
                            self.failed_track = self.current_track.clone();
                            self.status = e;
                        }
                    }
                }
                Event::TrackFailed { video_id, message } => {
                    let is_current = self
                        .current_track()
                        .map(|t| t.video_id == video_id)
                        .unwrap_or(false);
                    if is_current {
                        self.loading = false;
                        self.transport.state = Transport::Idle;
                        self.failed_track = self.current_track.clone();
                        self.status = message;
                    }
                }
                Event::LoadProgress {
                    video_id,
                    downloaded,
                    total,
                } => {
                    let is_current = self
                        .current_track()
                        .map(|t| t.video_id == video_id)
                        .unwrap_or(false);
                    if is_current {
                        if let Some(title) = self.current_track().map(|t| t.title.clone()) {
                            self.status = match total {
                                Some(t) if t > 0 => {
                                    format!("Downloading {title}... {}%", downloaded * 100 / t)
                                }
                                _ => format!("Downloading {title}... {} KB", downloaded / 1024),
                            };
                        }
                    }
                }
                Event::Artwork {
                    video_id,
                    width,
                    height,
                    rgba,
                } => {
                    self.art_pending = self.art_pending.saturating_sub(1);
                    if width > 0 && height > 0 && rgba.len() >= (width * height * 4) as usize {
                        let id = ctx.add_image(width, height, rgba);
                        self.artwork.insert(video_id, id);
                    } else if self.artwork_retried.insert(video_id.clone()) {
                        // One retry for a transient failure; more would
                        // re-request every frame on a permanent one.
                        self.artwork_requested.remove(&video_id);
                    }
                }
                Event::HeroArtwork {
                    video_id,
                    width,
                    height,
                    rgba,
                } => {
                    if width > 0 && height > 0 && rgba.len() >= (width * height * 4) as usize {
                        if self.current_id().as_deref() == Some(video_id.as_str()) {
                            self.adaptive_accent = theme::extract_accent_from_rgba(&rgba);
                        }
                        let id = ctx.add_image(width, height, rgba);
                        // Keep exactly one hero image alive.
                        if let Some((_, old)) = self.hero_art.take() {
                            ctx.remove_image(old);
                        }
                        self.hero_art = Some((video_id, id));
                    }
                }
                Event::RelatedResults {
                    for_video_id,
                    tracks,
                } => {
                    if self.settings.playback.smart_queue
                        && self.current_id().as_deref() == Some(for_video_id.as_str())
                    {
                        let mut existing: HashSet<String> = self
                            .library
                            .queue
                            .iter()
                            .map(|t| t.video_id.clone())
                            .collect();
                        existing.insert(for_video_id);
                        let mut added = 0usize;
                        for t in tracks {
                            if added >= 5 {
                                break;
                            }
                            if existing.insert(t.video_id.clone()) {
                                self.library.queue.push(t);
                                added += 1;
                            }
                        }
                        if added > 0 {
                            self.invalidate_bag();
                            self.save_library();
                            self.pending_toast =
                                Some(format!("Smart queue: added {added} similar songs"));
                        }
                    }
                }
                Event::LyricsReady { video_id, data } => {
                    if self.lyrics_for_id.as_deref() == Some(video_id.as_str()) {
                        self.lyrics_data = data.map(std::rc::Rc::new);
                        self.lyrics_loading = false;
                    }
                }
                Event::DownloadDone {
                    video_id,
                    file_name,
                    lyrics_file_name,
                    size_bytes,
                } => {
                    self.downloading.remove(&video_id);
                    if let Some(track) = self.track_by_id(&video_id) {
                        let has_lyrics = lyrics_file_name.is_some();
                        self.library
                            .upsert_download(crate::library::DownloadRecord {
                                track: track.clone(),
                                file_name,
                                lyrics_file_name,
                                size_bytes,
                            });
                        self.save_library();
                        self.pending_toast = Some(if has_lyrics {
                            format!("Downloaded {} (with lyrics)", track.title)
                        } else {
                            format!("Downloaded {}", track.title)
                        });
                    }
                }
                Event::DownloadFailed { video_id, message } => {
                    self.downloading.remove(&video_id);
                    self.pending_toast = Some(format!("Download failed: {message}"));
                }
            }
        }
    }

    fn ensure_artwork(&mut self) {
        // Collect candidate ids only (cheap strings; TrackItems are cloned
        // solely for the few ids actually requested). Runs every frame.
        let mut ids: Vec<String> = Vec::new();
        for t in self.results.iter() {
            if t.artwork.is_some() {
                ids.push(t.video_id.clone());
            }
        }
        for t in self.library.queue.iter() {
            if t.artwork.is_some() {
                ids.push(t.video_id.clone());
            }
        }
        for t in self.library.favorites.iter() {
            if t.artwork.is_some() {
                ids.push(t.video_id.clone());
            }
        }
        for h in self.library.history.iter() {
            if h.track.artwork.is_some() {
                ids.push(h.track.video_id.clone());
            }
        }
        for p in self.library.playlists.iter() {
            for t in p.tracks.iter() {
                if t.artwork.is_some() {
                    ids.push(t.video_id.clone());
                }
            }
        }
        if let Some(cur) = &self.current_track {
            if cur.artwork.is_some() {
                ids.push(cur.video_id.clone());
            }
        }
        for id in ids {
            if !self.artwork.contains_key(&id) && self.artwork_requested.insert(id.clone()) {
                if let Some(t) = self.track_by_id(&id) {
                    self.art_pending += 1;
                    let _ = self.provider.cmd.send(Command::Artwork(t));
                }
            }
        }
        // High-res art for the one big view (Now Playing / lyrics art).
        if let Some(cur) = &self.current_track {
            if cur.artwork.is_some()
                && self.hero_requested.as_deref() != Some(cur.video_id.as_str())
            {
                self.hero_requested = Some(cur.video_id.clone());
                let _ = self.provider.cmd.send(Command::HeroArtwork(cur.clone()));
            }
        }
    }

    /// Best available artwork for a track: the hero image for the current
    /// one, else the 96px row art. Used by the big views only.
    pub(crate) fn hero_or_art(&self, video_id: &str) -> Option<ImageId> {
        if let Some((id, img)) = &self.hero_art {
            if id == video_id {
                return Some(*img);
            }
        }
        self.artwork.get(video_id).copied()
    }
}

impl App for OopyloApp {
    fn window_created(&mut self, window: &rust_glass::winit::window::Window) {
        // Follow the OS appearance for the Auto theme.
        self.os_dark = matches!(window.theme(), Some(rust_glass::winit::window::Theme::Dark));
        if std::env::var_os("OOPLYLO_DEBUG_LAYOUT").is_some() {
            let inner = window.inner_size();
            eprintln!(
                "WINDOW_CREATED inner={}x{} scale={}",
                inner.width,
                inner.height,
                window.scale_factor()
            );
        }
        self.media.init(window);
    }

    fn close_requested(&mut self, ctx: &mut Context) -> bool {
        self.save_library();
        if self.settings.system.remember_window {
            self.settings.window_size = Some((ctx.screen.max.x, ctx.screen.max.y));
        }
        if self.settings.system.remember_page {
            self.settings.last_page = self.folder;
        }
        if let Some(cur) = &self.current_track {
            self.settings.last_track_id = Some(cur.video_id.clone());
            self.settings.last_position_secs = self.seek_secs;
        }
        self.save_settings();
        true
    }

    fn setup(&mut self, ctx: &mut Context) {
        // Theme comes from settings (Auto follows the OS appearance when
        // known). Applied every frame too, so changes are live.
        theme::apply(ctx, &self.settings.appearance, self.os_dark, self.adaptive_accent);
    }

    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        self.text_focus = false;
        // Appearance settings apply live (theme, accent, motion,
        // transparency).
        theme::apply(ctx, &self.settings.appearance, self.os_dark, self.adaptive_accent);
        // Audio tuning from settings (cheap atomics read by the fetcher).
        provider::set_cache_cap_bytes(self.settings.storage.cache_cap_mb * 1_000_000);
        // 256 KiB per second of buffer-ahead: the full 1-30 s slider range
        // stays above the fetcher floor (transport::RESUME_AHEAD).
        provider::set_max_ahead_bytes(self.settings.audio.buffer_ahead_secs as u64 * 256 * 1024);
        self.drain_events(ctx);
        // One-time startup restore: last page and last song (paused).
        if !self.startup_done {
            self.startup_done = true;
            if self.settings.system.remember_page {
                let f = self.settings.last_page;
                self.folder = if f >= F_PLAYLIST_BASE
                    && f - F_PLAYLIST_BASE >= self.library.playlists.len()
                {
                    F_SEARCH
                } else {
                    f
                };
            }
            if self.settings.playback.resume_last_song {
                if let Some(id) = self.settings.last_track_id.clone() {
                    if let Some(track) = self.track_by_id(&id) {
                        self.restore_paused = Some(self.settings.last_position_secs);
                        self.start_track(track, false);
                    }
                }
            }
        }
        // Lyrics corner controls fade when the mouse is idle.
        if self.folder != self.prev_folder {
            self.prev_folder = self.folder;
            self.lyrics_last_active = ctx.time;
            // Immersive lyrics only exist on the Lyrics page.
            if self.folder != F_LYRICS {
                self.lyrics_immersive = false;
            }
            if self.folder == F_SETTINGS {
                self.devices_cache = AudioEngine::output_devices();
            }
            // Page change: restart a short cross-fade.
            ctx.set(
                Id::new("page-fade"),
                rust_glass::animation::Spring::new(0.0),
            );
        }
        let page_fade = ctx.animate(Id::new("page-fade"), 1.0, anim::SLOW);
        if self.folder == F_LYRICS
            && (ctx.input.delta.length() > 0.5 || ctx.input.pressed || ctx.input.released)
        {
            self.lyrics_last_active = ctx.time;
        }
        if self
            .undo
            .as_ref()
            .map(|u| ctx.time - u.at > 8.0)
            .unwrap_or(false)
        {
            if let Some(u) = self.undo.take() {
                if let Some(records) = &u.downloads {
                    self.cleanup_download_trash(records);
                }
            }
        }
        self.drain_media();
        // Sleep timer: pause when the deadline passes.
        if let Some(at) = self.sleep_at {
            if ctx.time >= at {
                self.sleep_at = None;
                if !self.audio.is_paused() {
                    self.audio.pause();
                    self.transport.state = Transport::Paused;
                }
                self.pending_toast = Some("Sleep timer: paused".to_string());
            }
        }
        self.handle_device_errors();
        self.monitor_stream();
        self.check_ended(ctx.time);
        self.flush_recovery_retry(ctx.time);
        // The immersive queue drawer exists only in immersive lyrics; never
        // let its flag leak into other pages (it also gates queue drags).
        if !self.lyrics_immersive {
            self.lyrics_queue_open = false;
        }
        self.ensure_artwork();
        if !self.seek_dragging
            && matches!(
                self.transport.state,
                Transport::Playing | Transport::Paused | Transport::Buffering
            )
        {
            self.seek_secs = self.audio.position().as_secs_f32();
        }
        // Healthy playback for 30 s past a resume clears the recovery
        // budget, so a much later dropout gets its full three attempts.
        if self.transport.state == Transport::Playing {
            if let Some(from) = self.healthy_from {
                if self.audio.position() >= from + Duration::from_secs(30) {
                    self.recovery.reset();
                    self.healthy_from = None;
                }
            }
        }

        let screen = ctx.screen;
        let pal = self.palette();
        let (bg_top, bg_bottom) = theme::backdrop(&pal);
        ctx.background()
            .gradient(screen.expand(64.0), 0.0, bg_top, bg_bottom, vec2(0.5, 0.5));

        // `screen` is in points (verified: winit inner_size 1375x900 at
        // scale 1.25 -> screen 1100x720; maximized -> 1536x792.8).
        // Sidebar is ~20% of the window, floating with 8px margins;
        // its width springs open/closed and the main column follows.
        // The player is a centered capsule (~70% wide, 56px tall,
        // floating 12px above the bottom). No toolbar: page titles are
        // content headers; only the capsule floats at the bottom.
        let player_h = 84.0;
        let player_y = screen.max.y - 14.0 - player_h;
        // Immersive lyrics (F on the Lyrics page): sidebar and player slide
        // away on springs, leaving only the words.
        let immersive = self.lyrics_immersive && self.folder == F_LYRICS;
        let player_t = ctx.animate(
            Id::new("player-vis"),
            if immersive { 0.0 } else { 1.0 },
            Tuning::new(0.45, 0.78),
        );
        let rail_w = RAIL_W;
        let auto_w = (screen.width() * 0.20).clamp(168.0, 300.0);
        let full_w = self
            .settings
            .appearance
            .sidebar_width
            .unwrap_or(auto_w)
            .clamp(48.0, (screen.width() * 0.6).min(480.0));
        let sidebar_target = if immersive || !self.sidebar_open {
            0.0
        } else if screen.width() <= 820.0 {
            // Narrow windows: an icon rail instead of the full list.
            rail_w
        } else {
            full_w
        };
        // Resizing follows the pointer 1:1 (fast spring); opening and
        // closing keep the soft default.
        let sidebar_tuning = if self.resizing_sidebar {
            Tuning::new(0.06, 1.0)
        } else {
            Tuning::SMOOTH
        };
        let sidebar_w = ctx.animate(Id::new("sidebar-width"), sidebar_target, sidebar_tuning);
        // Compact rail settled: the horizontal capsule hands over to the
        // vertical player inside the rail (see sidebar.rs). The capsule
        // visibility rides the rail's openness so the two crossfade as the
        // sidebar morphs, and the content bottom inset follows.
        let rail_settled = self.sidebar_open
            && !immersive
            && sidebar_target > 0.0
            && sidebar_target <= rail_w + 2.0;
        self.compact_player = rail_settled;
        let rail_openness = ((sidebar_w - rail_w) / 88.0).clamp(0.0, 1.0);
        let capsule_t = player_t * if rail_settled { rail_openness } else { 1.0 };
        // The sidebar runs to the bottom of the window (8pt margins all
        // around, never touching the edge). The player lives to its right.
        let side = rect(8.0, 8.0, sidebar_w, (screen.max.y - 16.0).max(8.0));
        let main_x = if sidebar_w > 2.0 {
            side.max.x + 8.0
        } else {
            8.0
        };
        let main_w = screen.max.x - main_x - 8.0;
        // Content spans the full window height and scrolls underneath
        // the floating capsule; the bottom inset reserves room at the
        // extremes so first/last rows clear the capsule. In immersive mode
        // the inset follows the player out.
        let content = rect(main_x, 0.0, main_w, screen.max.y);
        let top = 8.0;
        let full_bottom = screen.max.y - player_y + 10.0;
        let bottom = 10.0 + (full_bottom - 10.0) * capsule_t;
        // The player fills the content column to the right of the sidebar
        // and slides down/out as immersive mode engages. When the sidebar
        // settles into the rail, the capsule instead morphs (same spring
        // as the sidebar width, so the two moves are one gesture) into the
        // vertical player's zone at the rail's bottom: its contents fade
        // out mid-flight and the rail player takes over on arrival.
        let home_rect = rect(
            main_x,
            player_y + (1.0 - player_t) * (player_h + 24.0),
            main_w,
            player_h,
        );
        let morph_t = if rail_settled {
            (1.0 - rail_openness).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let morph_e = morph_t * morph_t * (3.0 - 2.0 * morph_t);
        let bar_fade = if rail_settled {
            let f = ((morph_e - 0.10) / 0.45).clamp(0.0, 1.0);
            1.0 - f * f * (3.0 - 2.0 * f)
        } else {
            1.0
        };
        let player_rect = if morph_e > 0.0 {
            // Rail player zone: panel content box (14pt panel padding
            // inside the 8pt window margin) at the settled rail width.
            let zone_w = rail_w - 28.0;
            let zone_bottom = screen.max.y - 8.0 - 14.0;
            let rail_rect = Rect {
                min: vec2(8.0 + 14.0, zone_bottom - crate::sidebar::RAIL_PLAYER_H),
                max: vec2(8.0 + 14.0 + zone_w, zone_bottom),
            };
            let lerp = |a: f32, b: f32| a + (b - a) * morph_e;
            Rect {
                min: vec2(
                    lerp(home_rect.min.x, rail_rect.min.x),
                    lerp(home_rect.min.y, rail_rect.min.y),
                ),
                max: vec2(
                    lerp(home_rect.max.x, rail_rect.max.x),
                    lerp(home_rect.max.y, rail_rect.max.y),
                ),
            }
        } else {
            home_rect
        };
        if std::env::var_os("OOPLYLO_DEBUG_LAYOUT").is_some()
            && (screen.max.x, screen.max.y) != self.last_screen
        {
            self.last_screen = (screen.max.x, screen.max.y);
            eprintln!(
                "SCREEN_CHANGE max=({},{}) ppp={}",
                screen.max.x, screen.max.y, ctx.pixels_per_point
            );
        }
        if !self.debug_printed && std::env::var_os("OOPLYLO_DEBUG_LAYOUT").is_some() {
            self.debug_printed = true;
            eprintln!(
                "LAYOUT screen min=({},{}) max=({},{}) ppp={} side=({},{})-({},{}) player=({},{})-({},{}) content=({},{})-({},{})",
                screen.min.x,
                screen.min.y,
                screen.max.x,
                screen.max.y,
                ctx.pixels_per_point,
                side.min.x,
                side.min.y,
                side.max.x,
                side.max.y,
                player_rect.min.x,
                player_rect.min.y,
                player_rect.max.x,
                player_rect.max.y,
                content.min.x,
                content.min.y,
                content.max.x,
                content.max.y,
            );
        }

        // Lyrics atmosphere: blurred artwork fills the WHOLE window
        // (drawn before every panel, so no hard-edged rectangle and no
        // gaps beside it; panels paint over it).
        if self.folder == F_LYRICS && self.settings.appearance.show_art_backdrop {
            if let Some(cur) = &self.current_track {
                if let Some(id) = self.hero_or_art(&cur.video_id) {
                    // Background order: below the Content page layer
                    // regardless of creation order (same-order layers
                    // stack by creation, which would blur the text).
                    let layer = ctx.layer(Id::new("lyrics-backdrop"), Order::Background);
                    let mut p = ctx.painter(layer, Rect::EVERYTHING);
                    // Bleed past the window so the blur samples real pixels
                    // for the edge ones too (a 28px blur inside `screen`
                    // leaves light strips at the sides). Solid black base
                    // first so nothing bright shows through, full-strength
                    // dimming last.
                    let bleed = screen.expand(96.0);
                    let blur = self.settings.lyrics.backdrop_blur;
                    p.fill(bleed, Corner::Radius(0.0), Color::BLACK);
                    p.image(
                        bleed,
                        Corner::Radius(0.0),
                        id,
                        rect(0.0, 0.0, 1.0, 1.0),
                        Color::WHITE,
                    );
                    p.blur(bleed, Corner::Radius(0.0), blur);
                    p.fill(bleed, Corner::Radius(0.0), Color::BLACK.alpha(0.62));
                    // Top/bottom scrims across the WHOLE window (they used
                    // to be painted inside the page rect, which left a
                    // brighter 22px margin at the sides - the seam).
                    let w = screen.width();
                    let top_h = 92.0_f32.min(screen.height());
                    p.gradient(
                        rect(screen.min.x, screen.min.y, w, top_h),
                        Corner::Radius(0.0),
                        Color::BLACK.alpha(0.5),
                        Color::BLACK.alpha(0.0),
                        vec2(0.0, 1.0),
                    );
                    let bot_h = 72.0_f32.min(screen.height());
                    p.gradient(
                        rect(screen.min.x, screen.max.y - bot_h, w, bot_h),
                        Corner::Radius(0.0),
                        Color::BLACK.alpha(0.0),
                        Color::BLACK.alpha(0.5),
                        vec2(0.0, 1.0),
                    );
                    // The blur cannot sample past the framebuffer, so the
                    // outermost pixels stay a little sharper/lighter than
                    // the center. A soft gradient cover (not a hard strip)
                    // hides the transition without creating a band.
                    let edge = 56.0;
                    let a = 0.30;
                    let clear = Color::BLACK.alpha(0.0);
                    let dark = Color::BLACK.alpha(a);
                    let (w, hgt) = (screen.width(), screen.height());
                    p.gradient(
                        rect(screen.min.x, screen.min.y, edge, hgt),
                        Corner::Radius(0.0),
                        dark,
                        clear,
                        vec2(1.0, 0.0),
                    );
                    p.gradient(
                        rect(screen.max.x - edge, screen.min.y, edge, hgt),
                        Corner::Radius(0.0),
                        clear,
                        dark,
                        vec2(1.0, 0.0),
                    );
                    p.gradient(
                        rect(screen.min.x, screen.min.y, w, edge),
                        Corner::Radius(0.0),
                        dark,
                        clear,
                        vec2(0.0, 1.0),
                    );
                    p.gradient(
                        rect(screen.min.x, screen.max.y - edge, w, edge),
                        Corner::Radius(0.0),
                        clear,
                        dark,
                        vec2(0.0, 1.0),
                    );
                }
            }
        }

        if sidebar_w > 2.0 {
            self.draw_sidebar(ctx, side);
        }

        // Drag the sidebar's right edge to resize it (persisted).
        // Pulling below the full width snaps to the compact icon rail, and
        // pulling further resists toward hidden; releasing there hides it.
        // Double-click resets to the automatic ~20% width.
        if sidebar_w > 40.0 || self.resizing_sidebar {
            let layer = ctx.layer(Id::new("sidebar-resize"), Order::Bar);
            let handle = rect(side.max.x, side.min.y, 6.0, side.height());
            let resp = ctx.interact(
                Id::new("sidebar-resize"),
                handle,
                Rect::EVERYTHING,
                layer,
                Sense::Drag,
            );
            self.resizing_sidebar = resp.held && !self.sidebar_reset_drag;
            if resp.hovered || resp.held {
                ctx.cursor = rust_glass::context::Cursor::ResizeHorizontal;
                let mut p = ctx.painter(layer, Rect::EVERYTHING);
                p.fill(
                    rect(
                        side.max.x + 2.0,
                        side.min.y + 8.0,
                        2.0,
                        (side.height() - 16.0).max(0.0),
                    ),
                    Corner::Radius(1.0),
                    pal.accent.alpha(if resp.held { 0.9 } else { 0.5 }),
                );
            }
            if resp.double_clicked {
                // A reset must survive the rest of this drag: the held
                // frames used to write the width right back.
                self.sidebar_reset_drag = true;
                self.settings.appearance.sidebar_width = None;
                self.save_settings();
                self.pending_toast = Some("Sidebar width reset".to_string());
            }
            // Narrow windows force the rail regardless of the persisted
            // width, so drags there must not write a width that only
            // surfaces later when the window widens again.
            if resp.held && !self.sidebar_reset_drag && screen.width() > 820.0 {
                if let Some(pointer) = ctx.input.pointer {
                    let raw = pointer.x - side.min.x;
                    let max = (screen.width() * 0.6).min(480.0);
                    let w = if raw >= 140.0 {
                        raw.clamp(140.0, max)
                    } else if raw >= RAIL_W {
                        // Compact: icon rail.
                        RAIL_W
                    } else {
                        // Rubber band toward hidden: the further you pull,
                        // the less it follows.
                        (RAIL_W - (RAIL_W - raw) * 0.45).max(0.0)
                    };
                    self.sidebar_drag_raw = raw;
                    self.settings.appearance.sidebar_width = Some(w);
                }
            }
            if resp.released {
                if self.sidebar_reset_drag {
                    self.sidebar_reset_drag = false;
                } else if self.sidebar_drag_raw < 48.0 && screen.width() > 820.0 {
                    // Pulled far enough: hide it.
                    self.sidebar_open = false;
                    self.settings.appearance.sidebar_width = None;
                    self.pending_toast = Some("Sidebar hidden".to_string());
                } else if self.sidebar_drag_raw < 140.0 && screen.width() > 820.0 {
                    // Landed in the compact zone: icon rail.
                    self.settings.appearance.sidebar_width = Some(RAIL_W);
                }
                self.sidebar_drag_raw = 0.0;
                self.save_settings();
            }
        }

        let playlist_name_before = if self.folder >= F_PLAYLIST_BASE {
            self.library
                .playlists
                .get(self.folder - F_PLAYLIST_BASE)
                .map(|p| p.name.clone())
        } else {
            None
        };
        // Flags set by headers/corner controls during the page draw,
        // applied after it below.
        let mut sidebar_toggle = false;
        let mut clear_queue_flag = false;
        let mut clear_history_flag = false;
        let mut delete_playlist_flag = false;
        let mut play_playlist_flag = false;
        let mut shuffle_playlist_flag = false;
        let mut download_all_flag = false;
        let mut remove_all_downloads_flag = false;
        // (No toolbar: page titles are content headers, page actions
        // are in the header/corner, search lives in the sidebar.)
        // Search suggestions: recent searches under the focused field,
        // filtered by the current query. Clicking one runs it.
        // Debounced live search: when the user types in the search field,
        // automatically run a search after 400 ms without polluting history.
        if self.query != self.live_search_prev {
            self.live_search_prev = self.query.clone();
            if self.search_focused && self.query.trim().len() >= 2 {
                self.live_search_due = Some(ctx.time + 0.40);
            } else {
                self.live_search_due = None;
            }
        }
        if let Some(due) = self.live_search_due {
            if ctx.time >= due && !self.loading {
                self.live_search_due = None;
                self.submit_search_impl(false);
            } else {
                ctx.request_repaint_after(Duration::from_millis(80));
            }
        }
        // Smart Queue: fetch related songs when nearing the end of the queue.
        if self.settings.playback.smart_queue {
            if let Some(cur) = self.current_track.clone() {
                let remaining = self
                    .queue_pos
                    .map(|p| self.library.queue.len().saturating_sub(p + 1))
                    .unwrap_or(self.library.queue.len());
                if remaining <= 1 && self.smart_queue_for_id.as_deref() != Some(cur.video_id.as_str())
                {
                    self.smart_queue_for_id = Some(cur.video_id.clone());
                    let _ = self.provider.cmd.send(Command::Related(cur));
                }
            }
        }
        // Global queue drag tracking: reads live pointer Y directly (never
        // accumulated delta.y) and commits on pointer release anywhere on screen.
        if self.drag_idx.is_some() {
            if let Some(pointer) = ctx.input.pointer {
                self.drag_pointer_y = Some(pointer.y);
            }
            if ctx.input.released {
                let pending = self.queue_drag_target();
                self.drag_idx = None;
                self.drag_pointer_y = None;
                if let Some((from, to)) = pending {
                    if to != from {
                        self.queue_move(from, to);
                    }
                }
            }
        }
        // Automix: cosine/sine equal-power fade-out before track end, prefetch
        // the next track URL ahead of time, and hold `pending_fade_in` across
        // Loading/Buffering so the fade-in actually runs once Playing resumes.
        if !self.settings.playback.automix {
            if self.automix_fade_in_at.take().is_some() || self.automix_pending_fade_in {
                self.automix_pending_fade_in = false;
                self.audio.set_volume(self.library.volume);
            }
        } else {
            match self.transport.state {
                Transport::Playing => {
                    if self.automix_pending_fade_in {
                        self.automix_pending_fade_in = false;
                        self.automix_fade_in_at = Some(ctx.time);
                        self.audio.set_volume(0.0);
                    }
                    if let Some(t0) = self.automix_fade_in_at {
                        let elapsed = (ctx.time - t0) as f32;
                        let fade_in_dur = 2.0f32;
                        if elapsed >= fade_in_dur {
                            self.automix_fade_in_at = None;
                            self.audio.set_volume(self.library.volume);
                        } else {
                            let u = (elapsed / fade_in_dur).clamp(0.0, 1.0);
                            let k = (u * std::f32::consts::FRAC_PI_2).sin();
                            self.audio.set_volume(self.library.volume * k);
                        }
                    } else {
                        let fade_len = self.settings.playback.automix_secs.clamp(2, 12) as f32;
                        // Prefer real decoded duration over search metadata.
                        let dur_opt = self
                            .audio
                            .total_duration()
                            .map(|d| d.as_secs_f32())
                            .or_else(|| {
                                self.current_track
                                    .as_ref()
                                    .and_then(|t| t.duration_secs)
                                    .map(|s| s as f32)
                            });
                        if let Some(dur) = dur_opt {
                            if dur > fade_len + 6.0 {
                                let pos = self.audio.position().as_secs_f32();
                                let rem = dur - pos;
                                // Warm the next track's URL before the fade begins.
                                if rem <= fade_len + 8.0 && rem > 1.0 && !self.library.repeat {
                                    if let Some(next_i) =
                                        queue::next_index(&self.library.queue, self.queue_pos)
                                    {
                                        if let Some(next_t) =
                                            self.library.queue.get(next_i).cloned()
                                        {
                                            if self.automix_prefetched_id.as_deref()
                                                != Some(next_t.video_id.as_str())
                                            {
                                                self.automix_prefetched_id =
                                                    Some(next_t.video_id.clone());
                                                let _ = self
                                                    .provider
                                                    .cmd
                                                    .send(Command::Prefetch(next_t));
                                            }
                                        }
                                    }
                                }
                                if rem <= 0.35 && rem > -1.0 && !self.library.repeat {
                                    self.automix_pending_fade_in = true;
                                    self.automix_fade_in_at = None;
                                    self.audio.set_volume(0.0);
                                    self.next_track(false);
                                } else if rem <= fade_len && rem > 0.35 {
                                    let u = ((rem - 0.35) / (fade_len - 0.35)).clamp(0.0, 1.0);
                                    let k = (u * std::f32::consts::FRAC_PI_2).sin();
                                    self.audio.set_volume(self.library.volume * k);
                                }
                            }
                        }
                    }
                }
                // Keep `automix_pending_fade_in` alive while the new track loads/buffers.
                Transport::Loading | Transport::Buffering | Transport::Reconnecting => {}
                // Only abort fade-in on deliberate stop/pause/end/failure.
                Transport::Idle | Transport::Paused | Transport::Ended | Transport::Failed => {
                    if self.automix_fade_in_at.take().is_some() || self.automix_pending_fade_in {
                        self.automix_pending_fade_in = false;
                        self.audio.set_volume(self.library.volume);
                    }
                }
            }
        }
        // Search suggestions: keep open briefly after focus leaves so clicking
        // a recent search item always registers before the popup closes.
        if self.search_focused {
            self.search_suggest_grace = 6;
        } else if self.search_suggest_grace > 0 {
            self.search_suggest_grace -= 1;
        }
        let mut suggestion_clicked: Option<String> = None;
        let show_suggest = (self.search_focused || self.search_suggest_grace > 0) && !self.loading;
        if show_suggest {
            if let (Some(srect), Some(sid)) = (self.search_rect, self.search_id) {
                let sugg = self.library.search_suggestions(&self.query, 6);
                if !sugg.is_empty() {
                    ctx.set_popup(sid.with("suggest"), true);
                    let anchor = Rect {
                        min: vec2(srect.min.x, srect.max.y + 6.0),
                        max: vec2(srect.max.x, srect.max.y + 6.0),
                    };
                    popup(ctx, sid.with("suggest"), anchor, 320.0, |ui| {
                        ui.secondary("Recent searches");
                        for s in &sugg {
                            if ui
                                .add(MenuItem::new(s.as_str()).icon(Icon::Search))
                                .clicked()
                            {
                                suggestion_clicked = Some(s.clone());
                            }
                        }
                    });
                }
            }
        }
        if let Some(q) = suggestion_clicked {
            self.search_suggest_grace = 0;
            if let Some(sid) = self.search_id {
                ctx.set_popup(sid.with("suggest"), false);
            }
            self.query = q;
            self.submit_search();
        }
        let fav_ids: HashSet<String> = self
            .library
            .favorites
            .iter()
            .map(|t| t.video_id.clone())
            .collect();
        let playlist_names: Vec<String> = self
            .library
            .playlists
            .iter()
            .map(|p| p.name.clone())
            .collect();
        let download_ids: HashSet<String> = self
            .library
            .downloads
            .iter()
            .map(|r| r.video_id().to_string())
            .collect();
        let current_id_str = self.current_id();
        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let undo_label: Option<String> = self.undo.as_ref().map(|u| u.label.clone());
        let mut undo_clicked = false;
        let mut undo_dismissed = false;
        let mut now_action: Option<RowAction> = None;
        let mut np_outcome: Option<(usize, RowAction)> = None;

        let page_rect = content.shrink2(vec2(14.0, 0.0));
        // Home picks come from local data only (history, favorites,
        // playlists, downloads, queue), scored and rotated daily. The
        // "jump back in" track and the current one are excluded so the
        // page is not just a history list.
        let exclude = self
            .current_track
            .as_ref()
            .map(|t| t.video_id.clone())
            .or_else(|| {
                self.library
                    .history
                    .first()
                    .map(|h| h.track.video_id.clone())
            });
        let day_seed = now_secs as u64 / 86_400 + 1;
        // Home picks are only shown on Home; recompute only when an input
        // changed (the O(n^2) dedupe ran every frame on every page before).
        if self.folder == F_HOME {
            let playlist_tracks: usize =
                self.library.playlists.iter().map(|p| p.tracks.len()).sum();
            let key = (
                day_seed,
                self.library.history.len(),
                self.library.favorites.len(),
                self.library.queue.len(),
                playlist_tracks,
                self.library.downloads.len(),
                exclude.clone(),
            );
            if self.home_key.as_ref() != Some(&key) {
                self.home_key = Some(key);
                self.home_tracks = library::home_picks(
                    &self.library.history,
                    &self.library.favorites,
                    &self.library.queue,
                    &self.library.playlists,
                    &self.library.downloads,
                    exclude.as_deref(),
                    day_seed,
                    30,
                );
            }
        }
        let mut outcome: Option<ViewOutcome> = None;
        region(ctx, "page", page_rect, |ui| {
            ui.opacity = page_fade;
            match self.folder {
                F_HOME => {
                    let subtitle = if self.home_tracks.is_empty() {
                        None
                    } else if self.home_tracks.len() == 1 {
                        Some("1 pick from your listening".to_string())
                    } else {
                        Some(format!(
                            "{} picks from your listening",
                            self.home_tracks.len()
                        ))
                    };
                    views::page_header(
                        ui,
                        "Home",
                        subtitle,
                        self.sidebar_open,
                        &mut sidebar_toggle,
                        |_| {},
                    );
                    if self.home_tracks.is_empty() {
                        empty_state(
                            ui,
                            "Nothing to recommend yet",
                            "Search for music or play a song, and this page fills with picks from your listening.",
                            None,
                        );
                    } else {
                        if let Some(h) = self.library.history.first().cloned() {
                            let pal = self.palette();
                            ui.caption("JUMP BACK IN");
                            ui.space(4.0);
                            ui.horizontal(|ui| {
                                match self.artwork.get(&h.track.video_id).copied() {
                                    Some(id) => {
                                        ui.image(id, vec2(44.0, 44.0), 8.0);
                                    }
                                    None => {
                                        let resp =
                                            ui.allocate_response(vec2(44.0, 44.0), Sense::Hover);
                                        let mut p = ui.painter();
                                        p.fill(resp.rect, Corner::Radius(8.0), pal.surface_raised);
                                        p.icon(
                                            resp.rect.center(),
                                            18.0,
                                            Icon::Music,
                                            pal.text_tertiary,
                                        );
                                    }
                                }
                                ui.space(10.0);
                                ui.vertical((ui.available_width() - 90.0).max(120.0), |ui| {
                                    ui.styled_text(
                                        &crate::rows::truncate(&h.track.title, 48),
                                        TextStyle::new(15.0).weight(Weight::Semibold),
                                        pal.text_primary,
                                    );
                                    ui.caption(&h.track.artist);
                                });
                                ui.horizontal_right(|ui| {
                                    if ui.add(Button::new("Play").small().prominent()).clicked() {
                                        self.play_found_track(h.track.clone());
                                    }
                                });
                            });
                            ui.space(12.0);
                        }
                        ui.caption("MADE FOR YOU");
                        ui.space(4.0);
                        outcome = track_list(
                            ui,
                            RowKind::Home,
                            &self.home_tracks,
                            &self.artwork,
                            &fav_ids,
                            current_id_str.as_deref(),
                            &playlist_names,
                            "home",
                            6.0,
                            bottom,
                            &mut self.hover_key,
                            &download_ids,
                        );
                    }
                }
                F_SEARCH => {
                    let subtitle = if self.loading {
                        Some("Searching…".to_string())
                    } else if !self.results.is_empty() {
                        Some(format!("{} songs", self.results.len()))
                    } else {
                        None
                    };
                    views::page_header(
                        ui,
                        "Search",
                        subtitle,
                        self.sidebar_open,
                        &mut sidebar_toggle,
                        |_| {},
                    );
                    // Narrow window, collapsed sidebar, or compact rail: the
                    // sidebar field is not reachable, so the page carries
                    // its own (compact_player covers the dragged-to-rail
                    // case on a wide window, which the width check misses).
                    let page_search =
                        screen.width() <= 820.0 || !self.sidebar_open || self.compact_player;
                    if page_search {
                        ui.horizontal(|ui| {
                            let w = (ui.available_width().min(420.0) - 84.0).max(120.0);
                            let r = ui.add(TextEdit::new(&mut self.query).hint("Search").width(w));
                            // Same captures as the sidebar field so recent-
                            // search suggestions and Ctrl+F/'/' focus work.
                            self.search_rect = Some(r.rect);
                            self.search_id = Some(r.id);
                            self.search_focused = r.focused;
                            if r.focused {
                                self.text_focus = true;
                            }
                            if ui.button("Search").clicked() {
                                self.submit_search();
                            }
                        });
                        ui.space(6.0);
                    }
                    if self.loading {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(&self.status);
                        });
                    } else if self.results.is_empty() {
                        if !self.status.is_empty() {
                            ui.horizontal(|ui| {
                                ui.label(&self.status);
                                if self.search_failed_query.is_some()
                                    && ui.button("Retry").clicked()
                                {
                                    self.submit_search();
                                }
                            });
                        }
                        empty_state(
                            ui,
                            "Find something to listen to",
                            "Search in the sidebar, then click a song to play it.",
                            Some("Unofficial YouTube source · for personal use."),
                        );
                    } else {
                        outcome = track_list(
                            ui,
                            RowKind::Search,
                            &self.results,
                            &self.artwork,
                            &fav_ids,
                            current_id_str.as_deref(),
                            &playlist_names,
                            "results",
                            6.0,
                            bottom,
                            &mut self.hover_key,
                            &download_ids,
                        );
                    }
                }
                F_QUEUE => {
                    views::page_header(
                        ui,
                        "Queue",
                        None,
                        self.sidebar_open,
                        &mut sidebar_toggle,
                        |ui| {
                            ui.add_enabled(!self.library.queue.is_empty(), |ui| {
                                if ui.add(Button::new("Clear queue").small()).clicked() {
                                    clear_queue_flag = true;
                                }
                            });
                        },
                    );
                    let cur_clone = self.current_track.clone();
                    let start = self.queue_pos.map(|p| p + 1).unwrap_or(0);
                    if cur_clone.is_none() && self.library.queue.is_empty() {
                        ui.label("Queue is empty. Add songs from Search.");
                    } else {
                        ScrollArea::new()
                            .id("queue")
                            .insets(0.0, bottom)
                            .fade(24.0, 24.0)
                            .show(ui, |ui| {
                                if let Some(cur) = &cur_clone {
                                    ui.caption("NOW PLAYING");
                                    ui.space(2.0);
                                    let fav = fav_ids.contains(&cur.video_id);
                                    let art = self.artwork.get(&cur.video_id).copied();
                                    let a = crate::rows::track_row(
                                        ui,
                                        cur,
                                        art,
                                        None,
                                        true,
                                        fav,
                                        download_ids.contains(&cur.video_id),
                                        RowKind::NowPlaying,
                                        &playlist_names,
                                        &mut self.hover_key,
                                        crate::views::row_key(
                                            RowKind::NowPlaying,
                                            0,
                                            &cur.video_id,
                                        ),
                                    );
                                    if a.is_some() {
                                        now_action = a;
                                    }
                                    ui.space(10.0);
                                }
                                ui.caption("UP NEXT");
                                ui.space(2.0);
                                if start >= self.library.queue.len() {
                                    ui.label("Nothing queued after this song.");
                                }
                                // Manual handle drag (ui.reorder's outer
                                // drag interact would steal hover/clicks
                                // from the rows' own buttons).
                                let drag_preview = self.queue_drag_target();
                                let pal = self.palette();
                                self.queue_centers.clear();
                                for qi in start..self.library.queue.len() {
                                    let top_y = ui.next_pos().y;
                                    let center_y = top_y + theme::metrics().row_h / 2.0;
                                    self.queue_centers.push((qi, center_y));
                                    let drop_above = matches!(drag_preview, Some((from, to)) if to == qi && to < from);
                                    let drop_below = matches!(drag_preview, Some((from, to)) if to == qi && to > from);
                                    if drop_above {
                                        let x0 = ui.next_pos().x;
                                        let w = ui.available_width();
                                        let mut p = ui.painter();
                                        p.fill(rect(x0 + 6.0, top_y - 1.0, (w - 12.0).max(20.0), 2.0), Corner::Circular(1.0), pal.accent);
                                        p.fill(rect(x0 + 2.0, top_y - 3.5, 7.0, 7.0), Corner::Circular(3.5), pal.accent);
                                    }
                                    let is_dragged = self.drag_idx == Some(qi);
                                    if is_dragged {
                                        ui.opacity = 0.45;
                                    }
                                    let t = &self.library.queue[qi];
                                    let art = self.artwork.get(&t.video_id).copied();
                                    let fav = fav_ids.contains(&t.video_id);
                                    let key =
                                        crate::views::row_key(RowKind::Queue, qi, &t.video_id);
                                    let a = crate::rows::track_row(
                                        ui,
                                        t,
                                        art,
                                        None,
                                        false,
                                        fav,
                                        download_ids.contains(&t.video_id),
                                        RowKind::Queue,
                                        &playlist_names,
                                        &mut self.hover_key,
                                        key,
                                    );
                                    if is_dragged {
                                        ui.opacity = 1.0;
                                    }
                                    if drop_below {
                                        let bot_y = ui.next_pos().y;
                                        let x0 = ui.next_pos().x;
                                        let w = ui.available_width();
                                        let mut p = ui.painter();
                                        p.fill(rect(x0 + 6.0, bot_y - 1.0, (w - 12.0).max(20.0), 2.0), Corner::Circular(1.0), pal.accent);
                                        p.fill(rect(x0 + 2.0, bot_y - 3.5, 7.0, 7.0), Corner::Circular(3.5), pal.accent);
                                    }
                                    if let Some(a) = a {
                                        outcome = Some(ViewOutcome::Row(qi, a));
                                    }
                                }
                            });
                    }
                }
                F_NOWPLAYING => {
                    np_outcome = self.draw_now_playing(ui, top, bottom, &fav_ids, &playlist_names);
                }
                F_LYRICS => {
                    // No space(top) here: the lyrics scroll viewport spans the
                    // full height under both bars (insets handle the extremes;
                    // draw_lyrics adds space(top) itself for non-scroll states).
                    self.draw_lyrics(ui, 48.0, bottom);
                }
                F_FAVORITES => {
                    let subtitle = if self.library.favorites.is_empty() {
                        None
                    } else {
                        Some(format!("{} songs", self.library.favorites.len()))
                    };
                    views::page_header(
                        ui,
                        "Favorites",
                        subtitle,
                        self.sidebar_open,
                        &mut sidebar_toggle,
                        |_| {},
                    );
                    if self.library.favorites.is_empty() {
                        empty_state(
                            ui,
                            "No favorites yet",
                            "Tap the heart on a song to save it here.",
                            None,
                        );
                    } else {
                        outcome = track_list(
                            ui,
                            RowKind::Favorites,
                            &self.library.favorites,
                            &self.artwork,
                            &fav_ids,
                            current_id_str.as_deref(),
                            &playlist_names,
                            "favorites",
                            6.0,
                            bottom,
                            &mut self.hover_key,
                            &download_ids,
                        );
                    }
                }
                F_HISTORY => {
                    views::page_header(
                        ui,
                        "History",
                        None,
                        self.sidebar_open,
                        &mut sidebar_toggle,
                        |ui| {
                            ui.add_enabled(!self.library.history.is_empty(), |ui| {
                                if ui.add(Button::new("Clear history").small()).clicked() {
                                    clear_history_flag = true;
                                }
                            });
                        },
                    );
                    if self.library.history.is_empty() {
                        empty_state(
                            ui,
                            "Nothing played yet",
                            "Songs you play will show up here.",
                            None,
                        );
                    } else {
                        outcome = views::history_list(
                            ui,
                            &self.library.history,
                            &self.artwork,
                            &fav_ids,
                            current_id_str.as_deref(),
                            &playlist_names,
                            bottom,
                            now_secs,
                            &mut self.hover_key,
                            &download_ids,
                        );
                    }
                }
                F_DOWNLOADS => {
                    let total_bytes: u64 =
                        self.library.downloads.iter().map(|r| r.size_bytes).sum();
                    let subtitle = if self.library.downloads.is_empty() {
                        None
                    } else {
                        Some(format!(
                            "{} songs · {:.1} MB",
                            self.library.downloads.len(),
                            total_bytes as f64 / 1_000_000.0
                        ))
                    };
                    views::page_header(
                        ui,
                        "Downloads",
                        subtitle,
                        self.sidebar_open,
                        &mut sidebar_toggle,
                        |_| {},
                    );
                    if self.library.downloads.is_empty() {
                        empty_state(
                            ui,
                            "No downloads yet",
                            "Download a song from any row's … menu to listen offline.",
                            None,
                        );
                    } else {
                        let tracks: Vec<TrackItem> = self
                            .library
                            .downloads
                            .iter()
                            .map(|r| r.track.clone())
                            .collect();
                        outcome = track_list(
                            ui,
                            RowKind::Downloads,
                            &tracks,
                            &self.artwork,
                            &fav_ids,
                            current_id_str.as_deref(),
                            &playlist_names,
                            "downloads",
                            6.0,
                            bottom,
                            &mut self.hover_key,
                            &download_ids,
                        );
                    }
                }
                F_SETTINGS => {
                    self.draw_settings(ui, bottom);
                }
                _ => {
                    let pal = self.palette();
                    let pi = self.folder - F_PLAYLIST_BASE;
                    let (playlist_name_now, track_count, first_art, total_secs, all_downloaded) =
                        match self.library.playlists.get(pi) {
                            Some(p) => (
                                p.name.clone(),
                                p.tracks.len(),
                                p.tracks
                                    .first()
                                    .and_then(|t| self.artwork.get(&t.video_id).copied()),
                                p.tracks.iter().filter_map(|t| t.duration_secs).sum::<u32>(),
                                !p.tracks.is_empty()
                                    && p.tracks.iter().all(|t| download_ids.contains(&t.video_id)),
                            ),
                            None => (String::new(), 0, None, 0, false),
                        };
                    ui.space(10.0);
                    ui.horizontal(|ui| {
                        views::draw_sidebar_toggle(
                            ui,
                            self.sidebar_open,
                            &mut sidebar_toggle,
                            false,
                        );
                        ui.horizontal_right(|ui| {
                            let check_tip = if all_downloaded {
                                "All downloaded"
                            } else {
                                "Download all"
                            };
                            let chk = crate::rows::plain_icon_button(
                                ui,
                                vec2(28.0, 28.0),
                                check_tip,
                                |p, c, hov, held| {
                                    let col = if all_downloaded {
                                        pal.accent
                                    } else if hov || held {
                                        pal.text_primary
                                    } else {
                                        pal.text_secondary
                                    };
                                    p.icon(c, 16.0, Icon::Check, col);
                                },
                            );
                            if chk.clicked() {
                                download_all_flag = true;
                            }
                            let ell = crate::rows::plain_icon_button(
                                ui,
                                vec2(28.0, 28.0),
                                "Playlist actions",
                                |p, c, hov, held| {
                                    let col = if hov || held {
                                        pal.text_primary
                                    } else {
                                        pal.text_secondary
                                    };
                                    p.icon(c, 16.0, Icon::Ellipsis, col);
                                },
                            );
                            let mut menu_chosen: Option<u8> = None;
                            if ell.clicked() {
                                let mid = ell.id.with("ctx");
                                ui.ctx.set(mid, ell.rect.center());
                                crate::rows::open_menu(ui.ctx, mid);
                            }
                            popup(ui.ctx, ell.id.with("ctx"), ell.rect, 220.0, |ui| {
                                if ui
                                    .add(MenuItem::new("Download all").icon(Icon::Download))
                                    .clicked()
                                {
                                    menu_chosen = Some(1);
                                }
                                if ui
                                    .add(
                                        MenuItem::new("Remove all downloads")
                                            .icon(Icon::Trash)
                                            .destructive(),
                                    )
                                    .clicked()
                                {
                                    menu_chosen = Some(2);
                                }
                            });
                            if let Some(choice) = menu_chosen {
                                ui.ctx.set_popup(ell.id.with("ctx"), false);
                                if choice == 1 {
                                    download_all_flag = true;
                                } else {
                                    remove_all_downloads_flag = true;
                                }
                            }
                        });
                    });
                    ui.space(6.0);
                    let cover = (screen.width() * 0.28).clamp(120.0, 300.0);
                    let avail = ui.available_width();
                    let wide = avail > cover + 280.0;
                    let metadata = format!(
                        "{} songs · {}",
                        track_count,
                        crate::track::format_time(total_secs)
                    );
                    let mut start_edit = false;
                    let mut finish_edit = false;
                    let mut draw_info = |ui: &mut Ui| {
                        ui.caption("PLAYLIST");
                        ui.space(2.0);
                        if pi < self.library.playlists.len() {
                            if self.editing_playlist == Some(self.folder) {
                                ui.horizontal(|ui| {
                                    let name_w = (ui.available_width() - 76.0).clamp(140.0, 300.0);
                                    let r = ui.add(
                                        TextEdit::new(&mut self.library.playlists[pi].name)
                                            .hint("Playlist name")
                                            .width(name_w),
                                    );
                                    if r.focused {
                                        self.text_focus = true;
                                    }
                                    let done = crate::rows::soft_pill_button(
                                        ui,
                                        "Done",
                                        Some(Icon::Check),
                                        false,
                                        false,
                                        false,
                                        "Done renaming",
                                    );
                                    if done.clicked() {
                                        finish_edit = true;
                                    }
                                });
                            } else {
                                ui.horizontal(|ui| {
                                    ui.heading(&playlist_name_now);
                                    if all_downloaded {
                                        let sresp =
                                            ui.allocate_response(vec2(22.0, 22.0), Sense::Hover);
                                        {
                                            let mut p = ui.painter();
                                            p.icon(
                                                sresp.rect.center(),
                                                15.0,
                                                Icon::Star,
                                                crate::theme::accent(),
                                            );
                                        }
                                        let _ = sresp.on_hover_text(ui, "Downloaded");
                                    }
                                    ui.space(4.0);
                                    let pencil = crate::rows::plain_icon_button(
                                        ui,
                                        vec2(24.0, 24.0),
                                        "Rename playlist",
                                        |p, c, hov, held| {
                                            let col = if hov || held {
                                                pal.text_primary
                                            } else {
                                                pal.text_secondary
                                            };
                                            p.icon(c, 14.0, Icon::Pencil, col);
                                        },
                                    );
                                    if pencil.clicked() {
                                        start_edit = true;
                                    }
                                });
                            }
                        } else {
                            ui.heading("Playlist");
                        }
                        ui.space(2.0);
                        ui.caption(&metadata);
                        ui.space(10.0);
                        ui.horizontal(|ui| {
                            let play = crate::rows::soft_pill_button(
                                ui,
                                "Play",
                                Some(Icon::Play),
                                false,
                                false,
                                false,
                                "Play playlist",
                            );
                            if play.clicked() {
                                play_playlist_flag = true;
                            }
                            ui.space(8.0);
                            let sh = crate::rows::soft_pill_button(
                                ui,
                                "Shuffle",
                                None,
                                true,
                                self.library.shuffle,
                                false,
                                "Shuffle play playlist",
                            );
                            if sh.clicked() {
                                shuffle_playlist_flag = true;
                            }
                            ui.space(8.0);
                            let del = crate::rows::soft_pill_button(
                                ui,
                                "Delete",
                                Some(Icon::Trash),
                                false,
                                false,
                                true,
                                "Delete playlist",
                            );
                            if del.clicked() {
                                delete_playlist_flag = true;
                            }
                        });
                    };
                    if wide {
                        ui.horizontal(|ui| {
                            match first_art {
                                Some(id) => {
                                    ui.image(id, vec2(cover, cover), 16.0);
                                }
                                None => {
                                    let resp =
                                        ui.allocate_response(vec2(cover, cover), Sense::Hover);
                                    let r = resp.rect;
                                    let mut p = ui.painter();
                                    p.fill(r, Corner::Radius(16.0), pal.surface_raised);
                                    p.icon(r.center(), cover * 0.3, Icon::Music, pal.text_tertiary);
                                }
                            }
                            ui.space(18.0);
                            ui.vertical((avail - cover - 26.0).max(180.0), |ui| {
                                draw_info(ui);
                            });
                        });
                    } else {
                        match first_art {
                            Some(id) => {
                                ui.image(id, vec2(cover, cover), 16.0);
                            }
                            None => {
                                let resp = ui.allocate_response(vec2(cover, cover), Sense::Hover);
                                let r = resp.rect;
                                let mut p = ui.painter();
                                p.fill(r, Corner::Radius(16.0), pal.surface_raised);
                                p.icon(r.center(), cover * 0.3, Icon::Music, pal.text_tertiary);
                            }
                        }
                        ui.space(12.0);
                        draw_info(ui);
                    }
                    if start_edit {
                        self.editing_playlist = Some(self.folder);
                    }
                    if finish_edit {
                        self.editing_playlist = None;
                    }
                    ui.space(16.0);
                    match self.library.playlists.get(pi) {
                        Some(p) if !p.tracks.is_empty() => {
                            outcome = track_list(
                                ui,
                                RowKind::Playlist,
                                &p.tracks,
                                &self.artwork,
                                &fav_ids,
                                current_id_str.as_deref(),
                                &playlist_names,
                                "playlist",
                                6.0,
                                bottom,
                                &mut self.hover_key,
                                &download_ids,
                            );
                        }
                        _ => {
                            empty_state(
                                ui,
                                "No songs in this playlist",
                                "Add songs with the … menu on any song.",
                                None,
                            );
                        }
                    }
                }
            }
            if let Some(label) = &undo_label {
                ui.in_rect(
                    "undo-bar",
                    rect(
                        page_rect.max.x - 396.0,
                        page_rect.max.y - bottom - 52.0,
                        380.0,
                        40.0,
                    ),
                    |ui| {
                        ui.horizontal(|ui| {
                            ui.label(label);
                            if ui.button("Undo").clicked() {
                                undo_clicked = true;
                            }
                            let x = ui.icon_button(Icon::Close);
                            let x = x.on_hover_text(ui, "Dismiss");
                            if x.clicked() {
                                undo_dismissed = true;
                            }
                        });
                    },
                );
            }
        });
        // Lyrics corner: only the sidebar toggle floats above the text,
        // fading out while the pointer idles. Timing offset lives in
        // Settings (Apple Music keeps it out of the lyrics view too).
        if self.folder == F_LYRICS {
            let idle = ctx.time - self.lyrics_last_active;
            let corner_opacity: f32 = if idle <= 2.5 {
                1.0
            } else {
                (1.0 - (idle - 2.5) / 0.5).clamp(0.0, 1.0) as f32
            };
            if corner_opacity > 0.02 {
                region(
                    ctx,
                    "lyrics-corner",
                    rect(main_x, 6.0, (main_w - 8.0).max(0.0), 36.0),
                    |ui| {
                        ui.opacity = corner_opacity;
                        ui.horizontal(|ui| {
                            views::draw_sidebar_toggle(
                                ui,
                                self.sidebar_open,
                                &mut sidebar_toggle,
                                true,
                            );
                        });
                    },
                );
            }
        }
        if sidebar_toggle {
            self.sidebar_open = !self.sidebar_open;
        }
        if clear_queue_flag && !self.library.queue.is_empty() {
            self.undo = Some(UndoState {
                label: "Queue cleared".to_string(),
                queue: Some((self.library.queue.clone(), self.queue_pos)),
                at: ctx.time,
                ..Default::default()
            });
            self.library.queue.clear();
            self.queue_pos = None;
            self.invalidate_bag();
            self.save_library();
        }
        if clear_history_flag && !self.library.history.is_empty() {
            self.undo = Some(UndoState {
                label: "History cleared".to_string(),
                history: Some(self.library.history.clone()),
                at: ctx.time,
                ..Default::default()
            });
            self.library.history.clear();
            self.save_library();
        }
        if delete_playlist_flag && self.folder >= F_PLAYLIST_BASE {
            let pi = self.folder - F_PLAYLIST_BASE;
            if pi < self.library.playlists.len() {
                self.library.playlists.remove(pi);
            }
            self.folder = F_SEARCH;
            self.save_library();
        }
        if download_all_flag && self.folder >= F_PLAYLIST_BASE {
            let pi = self.folder - F_PLAYLIST_BASE;
            let tracks = self
                .library
                .playlists
                .get(pi)
                .map(|p| p.tracks.clone())
                .unwrap_or_default();
            self.download_all(&tracks);
        }
        if remove_all_downloads_flag {
            self.remove_all_downloads();
        }
        if (play_playlist_flag || shuffle_playlist_flag) && self.folder >= F_PLAYLIST_BASE {
            let pi = self.folder - F_PLAYLIST_BASE;
            let tracks = self
                .library
                .playlists
                .get(pi)
                .map(|p| p.tracks.clone())
                .unwrap_or_default();
            if !tracks.is_empty() {
                if shuffle_playlist_flag {
                    self.library.shuffle = true;
                    self.save_library();
                    let seed = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_nanos() as usize)
                        .unwrap_or(0);
                    let picked = tracks[seed % tracks.len()].clone();
                    self.play_found_track(picked);
                } else {
                    self.play_found_track(tracks[0].clone());
                }
            }
        }
        if let Some(before) = &playlist_name_before {
            let pi = self.folder - F_PLAYLIST_BASE;
            let now_name = self
                .library
                .playlists
                .get(pi)
                .map(|p| p.name.clone())
                .unwrap_or_default();
            if *before != now_name {
                self.save_library();
            }
        }
        if undo_clicked {
            if let Some(u) = self.undo.take() {
                if let Some((q, pos)) = u.queue {
                    self.library.queue = q;
                    self.queue_pos = pos.filter(|p| *p < self.library.queue.len());
                    self.invalidate_bag();
                }
                if let Some(h) = u.history {
                    self.library.history = h;
                }
                if let Some(f) = u.favorites {
                    self.library.favorites = f;
                }
                if let Some((pi, tracks)) = u.playlist {
                    if let Some(p) = self.library.playlists.get_mut(pi) {
                        p.tracks = tracks;
                    }
                }
                if let Some(records) = u.downloads {
                    for rec in &records {
                        self.restore_download_files(rec);
                    }
                    self.library.downloads = records;
                }
                self.save_library();
            }
        } else if undo_dismissed {
            if let Some(u) = self.undo.take() {
                if let Some(records) = &u.downloads {
                    self.cleanup_download_trash(records);
                }
            }
        }
        if let Some(a) = now_action {
            self.apply_row_action(RowKind::NowPlaying, 0, a);
        }
        if let Some(ViewOutcome::Row(idx, action)) = outcome {
            let kind = match self.folder {
                F_HOME => RowKind::Home,
                F_SEARCH => RowKind::Search,
                F_QUEUE => RowKind::Queue,
                F_FAVORITES => RowKind::Favorites,
                F_HISTORY => RowKind::History,
                F_DOWNLOADS => RowKind::Downloads,
                _ => RowKind::Playlist,
            };
            self.apply_row_action(kind, idx, action);
        }

        if let Some((idx, a)) = np_outcome {
            self.apply_row_action(RowKind::Queue, idx, a);
        }
        if let Some(mut u) = self.pending_undo.take() {
            if let Some(old) = self.undo.take() {
                if let Some(records) = &old.downloads {
                    self.cleanup_download_trash(records);
                }
            }
            u.at = ctx.time;
            self.undo = Some(u);
        }
        if let Some(t) = self.pending_toast.take() {
            ctx.toast(None::<Icon>, t);
        }

        // Fade content out under the floating capsule so text never
        // collides with the player controls (scaled by the player's own
        // visibility while it slides away).
        if player_t > 0.01 {
            let fade_h = (bottom + 12.0).min(screen.max.y);
            let (_, bg_bottom) = theme::backdrop(&pal);
            let layer = ctx.layer(Id::new("content-fade"), Order::Content);
            let mut p = ctx.painter(layer, Rect::EVERYTHING);
            let r = rect(0.0, screen.max.y - fade_h, screen.max.x, fade_h);
            p.gradient(
                r,
                Corner::Radius(0.0),
                bg_bottom.alpha(0.0),
                bg_bottom.alpha(0.85 * capsule_t),
                vec2(0.0, 1.0),
            );
        }

        if capsule_t > 0.01 && morph_e < 0.92 {
            self.draw_player_bar(ctx, player_rect, bar_fade);
        }

        // Keyboard shortcuts, checked after widgets: focused widgets
        // (text fields, buttons, sliders) consume their keys first, so
        // these only fire when nothing else took the key.
        if self.show_shortcuts && ctx.input.take_key(Key::Char('?')) {
            self.show_shortcuts = false;
        }
        let ctrl = ctx.input.modifiers.command;
        let ctrl_digit: Option<usize> = if ctrl {
            ctx.input.keys.iter().find_map(|(k, _)| match k {
                Key::Char(c) if ('1'..='9').contains(c) => Some(*c as usize - '1' as usize),
                _ => None,
            })
        } else {
            None
        };
        if !self.show_shortcuts {
            if ctrl && ctx.input.take_key(Key::Right) {
                self.next_track(true);
            } else if ctrl && ctx.input.take_key(Key::Left) {
                self.prev_track();
            } else if ctrl && ctx.input.take_key(Key::Char('b')) {
                self.sidebar_open = !self.sidebar_open;
            } else if ctrl
                && (ctx.input.take_key(Key::Char('s')) || ctx.input.take_key(Key::Char(',')))
            {
                self.folder = F_SETTINGS;
            } else if ctrl && ctx.input.take_key(Key::Char('h')) {
                self.folder = F_HOME;
            } else if ctrl && ctx.input.take_key(Key::Char('f')) {
                if self.folder != F_SEARCH {
                    self.folder = F_SEARCH;
                } else if let Some(sid) = self.search_id {
                    ctx.set_focus(Some(sid));
                }
            } else if ctrl && ctx.input.take_key(Key::Char('l')) {
                self.folder = F_LYRICS;
            } else if ctrl && ctx.input.take_key(Key::Char('q')) {
                self.folder = F_QUEUE;
            } else if ctrl && ctx.input.take_key(Key::Char('n')) {
                self.folder = F_NOWPLAYING;
            } else if let Some(n) = ctrl_digit {
                // Page order matches folder indices 0..8 (Home first).
                ctx.input.take_key(Key::Char((b'1' + n as u8) as char));
                self.folder = n;
            } else if ctx.input.take_key(Key::Escape) {
                if self.lyrics_immersive {
                    self.lyrics_immersive = false;
                } else {
                    self.folder = F_SEARCH;
                }
            } else if !self.text_focus
                && self.folder == F_LYRICS
                && ctx.input.take_key(Key::Char('f'))
            {
                // Immersive lyrics: hide sidebar + player, keep only words.
                self.lyrics_immersive = !self.lyrics_immersive;
            } else if !self.text_focus && ctx.input.take_key(Key::Char('/')) {
                self.folder = F_SEARCH;
                if let Some(sid) = self.search_id {
                    ctx.set_focus(Some(sid));
                }
            } else if !self.text_focus && ctx.input.take_key(Key::Char('?')) {
                self.show_shortcuts = true;
            } else if !self.text_focus && ctx.input.take_key(Key::Space) {
                self.toggle_playback();
            } else if !self.text_focus && ctx.input.take_key(Key::Right) {
                self.seek_by(10.0);
            } else if !self.text_focus && ctx.input.take_key(Key::Left) {
                self.seek_by(-10.0);
            } else if !self.text_focus && ctx.input.take_key(Key::Up) {
                self.set_volume(self.library.volume + 0.1);
            } else if !self.text_focus && ctx.input.take_key(Key::Down) {
                self.set_volume(self.library.volume - 0.1);
            }
        }
        if self.folder < F_SETTINGS && ctx.input.take_key(Key::Enter) {
            self.submit_search();
        }

        if self.show_shortcuts {
            let mut open = true;
            let mut close_modal = false;
            let pal = self.palette();
            rust_glass::widgets::dialog::modal(
                ctx,
                Id::new("shortcuts-modal"),
                &mut open,
                420.0,
                |ui| {
                    ui.heading("Keyboard shortcuts");
                    ui.space(theme::SPACE_8);
                    for (keys, what) in settings_page::SHORTCUTS {
                        ui.horizontal(|ui| {
                            ui.vertical(120.0, |ui| {
                                ui.styled_text(
                                    keys,
                                    TextStyle::new(theme::TYPE_13).weight(Weight::Semibold),
                                    pal.text_primary,
                                );
                            });
                            ui.caption(what);
                        });
                        ui.space(theme::SPACE_4);
                    }
                    ui.space(theme::SPACE_8);
                    ui.horizontal(|ui| {
                        if ui.button("Close").clicked() {
                            close_modal = true;
                        }
                        ui.caption("Esc or ? closes");
                    });
                },
            );
            if !open || close_modal {
                self.show_shortcuts = false;
            }
        }

        // Floating drag pill following the pointer while reordering queue.
        if let (Some(drag_qi), Some(py), Some(ptr)) =
            (self.drag_idx, self.drag_pointer_y, ctx.input.pointer)
        {
            if let Some(t) = self.library.queue.get(drag_qi) {
                let pal = self.palette();
                let gw = 220.0f32.min((screen.width() - 40.0).max(120.0));
                let gx = (ptr.x + 14.0).clamp(12.0, (screen.width() - gw - 12.0).max(12.0));
                let gy = (py - 18.0).clamp(12.0, (screen.height() - 48.0).max(12.0));
                let pill_rect = rect(gx, gy, gw, 36.0);
                let title = crate::rows::truncate(&t.title, 24);
                region(ctx, "drag-ghost", pill_rect, |ui| {
                    let r = ui.max_rect;
                    {
                        let mut p = ui.painter();
                        p.fill(r, Corner::Radius(10.0), pal.surface_raised);
                        p.stroke(r, Corner::Radius(10.0), 1.0, pal.accent.alpha(0.65));
                        p.fill(
                            rect(r.min.x + 6.0, r.min.y + 8.0, 3.0, r.height() - 16.0),
                            Corner::Circular(1.5),
                            pal.accent,
                        );
                    }
                    ui.space(8.0);
                    ui.horizontal(|ui| {
                        ui.space(16.0);
                        ui.styled_text(
                            &title,
                            TextStyle::new(12.5).weight(Weight::Semibold),
                            pal.text_primary,
                        );
                    });
                });
            }
        }
        self.publish_media();
        if self.loading || self.art_pending > 0 {
            ctx.request_repaint_after(Duration::from_millis(120));
        } else if self.transport.state.is_playing() {
            // Faster repaint while lyrics are visible (word highlighting).
            let interval = if self.folder == F_LYRICS { 33 } else { 120 };
            ctx.request_repaint_after(Duration::from_millis(interval));
        } else if self.transport.state.is_stalled() {
            // Buffering/reconnecting: keep the indicator live.
            ctx.request_repaint_after(Duration::from_millis(150));
        }
    }
}

pub(crate) fn downloads_dir() -> PathBuf {
    data_dir().join("downloads")
}

/// Open a folder or file in the OS file manager (best effort).
pub(crate) fn open_path(path: &std::path::Path) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer").arg(path).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}

/// Total bytes of every file under `dir` (missing dir = 0).
pub(crate) fn dir_size_bytes(dir: &std::path::Path) -> u64 {
    let mut total = 0;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            total += dir_size_bytes(&path);
        } else if let Ok(meta) = entry.metadata() {
            total += meta.len();
        }
    }
    total
}

/// Delete every file under the cache dir. Returns the bytes freed.
pub(crate) fn clear_cache() -> u64 {
    fn clear(dir: &std::path::Path) -> u64 {
        let mut freed = 0;
        let Ok(entries) = std::fs::read_dir(dir) else {
            return 0;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                freed += clear(&path);
                let _ = std::fs::remove_dir(&path);
            } else if let Ok(meta) = entry.metadata() {
                if std::fs::remove_file(&path).is_ok() {
                    freed += meta.len();
                }
            }
        }
        freed
    }
    clear(&cache_dir())
}

pub(crate) fn cache_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(base) = std::env::var("LOCALAPPDATA") {
            return PathBuf::from(base).join("oopylo").join("cache");
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(base) = std::env::var("XDG_CACHE_HOME") {
            return PathBuf::from(base).join("oopylo").join("cache");
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join(".cache")
                .join("oopylo")
                .join("cache");
        }
    }
    std::env::temp_dir().join("oopylo-cache")
}

pub(crate) fn data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(base) = std::env::var("LOCALAPPDATA") {
            return PathBuf::from(base).join("oopylo");
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(base) = std::env::var("XDG_DATA_HOME") {
            return PathBuf::from(base).join("oopylo");
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("oopylo");
        }
    }
    std::env::temp_dir().join("oopylo")
}

#[cfg(windows)]
fn set_dpi_awareness() {
    // Per-monitor-V2 awareness (context -4) must be set before any window
    // is created; the embedded app.manifest carries the same setting for
    // packaged builds. See DEC-0006.
    unsafe {
        extern "system" {
            fn SetProcessDpiAwarenessContext(context: isize) -> i32;
        }
        let _ = SetProcessDpiAwarenessContext(-4);
    }
}

#[cfg(not(windows))]
fn set_dpi_awareness() {}

fn load_window_icon() -> Option<rust_glass::WindowIcon> {
    let bytes = include_bytes!("../app-icon.png");
    let img = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    let rgba = img.to_rgba8();
    let (width, height) = (rgba.width(), rgba.height());
    Some(rust_glass::WindowIcon {
        width,
        height,
        rgba: rgba.into_raw(),
    })
}

fn main() -> Result<(), String> {
    set_dpi_awareness();
    logging::init(&data_dir());
    let settings_path = data_dir().join("settings.json");
    let settings = settings::Settings::load(&settings_path);
    logging::set_verbose_audio(settings.audio.verbose_audio_logging);
    logging::log(
        "app",
        format!(
            "oopylo {} starting on {} ({})",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        ),
    );
    let size = if settings.system.remember_window {
        settings.window_size.unwrap_or((1100.0, 720.0))
    } else {
        (1100.0, 720.0)
    };
    let options = Options {
        title: "oopylo".into(),
        size,
        min_size: (760.0, 520.0),
        icon: load_window_icon(),
        // Native caption follows the app appearance (light / dark).
        title_bar_follows_theme: true,
        title_bar_colors: Some([Color::gray(0.96), Color::gray(0.08)]),
        ..Default::default()
    };
    run(options, OopyloApp::new())
}

#[cfg(test)]
mod tests {
    use rust_glass::headless::Headless;
    use rust_glass::input::Event;

    use super::*;

    #[test]
    fn headless_row_click_plays_track() {
        let lib_path =
            std::env::temp_dir().join(format!("oopylo-test-library-{}.json", std::process::id()));
        let set_path =
            std::env::temp_dir().join(format!("oopylo-test-settings-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&lib_path);
        let _ = std::fs::remove_file(&set_path);
        let mut app = OopyloApp::with_paths(lib_path.clone(), set_path.clone());
        app.library = Library::default();
        app.library_path = lib_path;
        // No session restore in tests: they drive the app from a known state.
        app.settings.system.remember_page = false;
        app.settings.playback.resume_last_song = false;
        app.results = vec![TrackItem {
            video_id: "hpSrLjc5SMs".to_string(),
            title: "Wonderwall".to_string(),
            artist: "Oasis".to_string(),
            album: None,
            duration: Some("4:19".to_string()),
            duration_secs: Some(259),
            artwork: None,
        }];
        let mut h = Headless::new(1100, 720, 1.0).expect("headless GPU context");
        app.setup(&mut h.ctx);
        h.settle(&mut app, 1.0);
        h.step(
            &mut app,
            1.0 / 60.0,
            &[Event::PointerMoved(vec2(360.0, 94.0))],
        );
        h.step(&mut app, 1.0 / 60.0, &[Event::PointerDown]);
        h.step(&mut app, 1.0 / 60.0, &[Event::PointerUp]);
        h.settle(&mut app, 0.5);
        assert!(app.current_track.is_some(), "row click should select track");
        assert!(
            app.loading
                || matches!(
                    app.transport.state,
                    Transport::Loading | Transport::Buffering | Transport::Playing
                ),
            "row click should start loading (loading={}, state={:?})",
            app.loading,
            app.transport.state
        );
        // Provider thread resolves/downloads in the background (real
        // network + wall-clock); step frames until playback starts.
        for _ in 0..300 {
            h.step(&mut app, 1.0 / 60.0, &[]);
            if app.transport.state == Transport::Playing {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(
            app.transport.state,
            Transport::Playing,
            "track should reach Playing (status: {})",
            app.status
        );
        assert_eq!(
            app.library.queue.len(),
            1,
            "clicked track joins the queue exactly once (results are not auto-queued)"
        );
        assert_eq!(app.library.history.len(), 1, "play should record history");
        std::thread::sleep(Duration::from_millis(600));
        h.step(&mut app, 1.0 / 60.0, &[]);
        assert!(
            app.audio.position() > Duration::ZERO,
            "playback position should advance"
        );
        // Queue view: drag the first Up next row down past the others.
        app.library.queue = ["a", "b", "c"]
            .iter()
            .map(|id| TrackItem {
                video_id: id.to_string(),
                title: format!("Track {id}"),
                artist: "Queue Tester".to_string(),
                album: None,
                duration: Some("3:00".to_string()),
                duration_secs: Some(180),
                artwork: None,
            })
            .collect();
        app.queue_pos = None;
        app.folder = F_QUEUE;
        h.settle(&mut app, 0.5);
        {
            let pixels = h.pixels();
            if let Some(buf) =
                image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(1100, 720, pixels)
            {
                let img = image::DynamicImage::ImageRgba8(buf);
                let mut cursor = std::io::Cursor::new(Vec::new());
                if img.write_to(&mut cursor, image::ImageFormat::Png).is_ok() {
                    let _ = std::fs::write(
                        std::env::temp_dir().join("oopylo-test-queue.png"),
                        cursor.into_inner(),
                    );
                }
            }
        }
        // Drag by the handle (left strip of the first Up next row).
        h.step(
            &mut app,
            1.0 / 60.0,
            &[Event::PointerMoved(vec2(258.0, 205.0))],
        );
        h.step(&mut app, 1.0 / 60.0, &[Event::PointerDown]);
        for dy in (20..=140).step_by(20) {
            h.step(
                &mut app,
                1.0 / 60.0,
                &[Event::PointerMoved(vec2(258.0, 205.0 + dy as f32))],
            );
        }
        h.step(&mut app, 1.0 / 60.0, &[Event::PointerUp]);
        h.settle(&mut app, 0.5);
        assert_ne!(
            app.library.queue[0].video_id, "a",
            "dragging first Up next row down should reorder the queue"
        );

        // Sidebar collapse: settle the spring open->closed, capture, restore.
        app.sidebar_open = false;
        h.settle(&mut app, 1.5);
        {
            let pixels = h.pixels();
            if let Some(buf) =
                image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(1100, 720, pixels)
            {
                let img = image::DynamicImage::ImageRgba8(buf);
                let mut cursor = std::io::Cursor::new(Vec::new());
                if img.write_to(&mut cursor, image::ImageFormat::Png).is_ok() {
                    let _ = std::fs::write(
                        std::env::temp_dir().join("oopylo-test-collapsed.png"),
                        cursor.into_inner(),
                    );
                }
            }
        }
        app.sidebar_open = true;
        h.settle(&mut app, 1.0);

        // Lyrics: requested automatically on playback start; poll until done.
        for _ in 0..300 {
            h.step(&mut app, 1.0 / 60.0, &[]);
            if !app.lyrics_loading {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(!app.lyrics_loading, "lyrics request should complete");
        assert!(
            app.lyrics_data.is_some(),
            "Wonderwall should have LRCLIB lyrics"
        );
        // Render the lyrics view headlessly and save a screenshot for
        // manual inspection (layout/word-highlight check).
        app.folder = F_LYRICS;
        h.settle(&mut app, 0.5);
        let pixels = h.pixels();
        if let Some(buf) =
            image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(1100, 720, pixels)
        {
            let img = image::DynamicImage::ImageRgba8(buf);
            let mut cursor = std::io::Cursor::new(Vec::new());
            if img.write_to(&mut cursor, image::ImageFormat::Png).is_ok() {
                let _ = std::fs::write(
                    std::env::temp_dir().join("oopylo-test-lyrics.png"),
                    cursor.into_inner(),
                );
            }
        }
        // Seek mid-song and capture again: current line at 30pt with
        // sung/upcoming word colors should be visible.
        let _ = app.audio.seek(Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(800));
        h.settle(&mut app, 0.5);
        let pixels2 = h.pixels();
        if let Some(buf) =
            image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(1100, 720, pixels2)
        {
            let img = image::DynamicImage::ImageRgba8(buf);
            let mut cursor = std::io::Cursor::new(Vec::new());
            if img.write_to(&mut cursor, image::ImageFormat::Png).is_ok() {
                let _ = std::fs::write(
                    std::env::temp_dir().join("oopylo-test-lyrics2.png"),
                    cursor.into_inner(),
                );
            }
        }
        let _ = std::fs::remove_file(&app.library_path);
    }

    #[test]
    fn headless_ellipsis_remove_and_undo() {
        fn click(h: &mut Headless, app: &mut OopyloApp, x: f32, y: f32) {
            h.step(app, 1.0 / 60.0, &[Event::PointerMoved(vec2(x, y))]);
            h.step(app, 1.0 / 60.0, &[Event::PointerDown]);
            h.step(app, 1.0 / 60.0, &[Event::PointerUp]);
        }
        let mut app = OopyloApp::with_paths(
            std::env::temp_dir().join(format!("oopylo-test-undo-lib-{}.json", std::process::id())),
            std::env::temp_dir().join(format!("oopylo-test-undo-set-{}.json", std::process::id())),
        );
        app.library = Library::default();
        app.library_path =
            std::env::temp_dir().join(format!("oopylo-test-undo-{}.json", std::process::id()));
        app.settings.system.remember_page = false;
        app.settings.playback.resume_last_song = false;
        app.library.queue = ["a", "b", "c"]
            .iter()
            .map(|id| TrackItem {
                video_id: id.to_string(),
                title: format!("Track {id}"),
                artist: "Queue Tester".to_string(),
                album: None,
                duration: Some("3:00".to_string()),
                duration_secs: Some(180),
                artwork: None,
            })
            .collect();
        app.queue_pos = None;
        app.folder = F_QUEUE;
        let mut h = Headless::new(1100, 720, 1.0).expect("headless GPU context");
        app.setup(&mut h.ctx);
        h.settle(&mut app, 0.5);
        // Hover the first Up next row, then click its ellipsis button.
        h.step(
            &mut app,
            1.0 / 60.0,
            &[Event::PointerMoved(vec2(400.0, 110.0))],
        );
        h.settle(&mut app, 0.4);
        click(&mut h, &mut app, 1078.0, 112.0);
        h.settle(&mut app, 0.8);
        {
            let pixels = h.pixels();
            if let Some(buf) =
                image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(1100, 720, pixels)
            {
                let img = image::DynamicImage::ImageRgba8(buf);
                let mut cursor = std::io::Cursor::new(Vec::new());
                if img.write_to(&mut cursor, image::ImageFormat::Png).is_ok() {
                    let _ = std::fs::write(
                        std::env::temp_dir().join("oopylo-test-menu.png"),
                        cursor.into_inner(),
                    );
                }
            }
        }
        // Menu "Remove from queue" item (below the ellipsis anchor).
        click(&mut h, &mut app, 960.0, 226.0);
        h.settle(&mut app, 0.6);
        assert_eq!(
            app.library.queue.len(),
            2,
            "ellipsis Remove should shrink queue"
        );
        assert!(app.undo.is_some(), "remove should offer undo");
        // Undo banner button (bar sits above the taller player).
        click(&mut h, &mut app, 912.0, 594.0);
        h.settle(&mut app, 0.6);
        assert_eq!(app.library.queue.len(), 3, "undo should restore the queue");
        let _ = std::fs::remove_file(&app.library_path);
    }

    fn sweep_track(id: &str, title: &str) -> TrackItem {
        TrackItem {
            video_id: id.to_string(),
            title: title.to_string(),
            artist: "Sweep Artist".to_string(),
            album: Some("Sweep Album".to_string()),
            duration: Some("3:20".to_string()),
            duration_secs: Some(200),
            artwork: None,
        }
    }

    fn save_png(pixels: &[u8], w: u32, h: u32, name: &str) {
        if let Some(buf) =
            image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(w, h, pixels.to_vec())
        {
            let img = image::DynamicImage::ImageRgba8(buf);
            let mut cursor = std::io::Cursor::new(Vec::new());
            if img.write_to(&mut cursor, image::ImageFormat::Png).is_ok() {
                let _ = std::fs::write(std::env::temp_dir().join(name), cursor.into_inner());
            }
        }
    }

    /// Render every page at the minimum window size in both themes and save
    /// screenshots for inspection. Proves nothing panics or clips to black
    /// at 900x560; the images are the visual evidence.
    #[test]
    fn headless_screen_sweep() {
        use crate::settings::ThemeMode;
        let lib =
            std::env::temp_dir().join(format!("oopylo-sweep-lib-{}.json", std::process::id()));
        let set =
            std::env::temp_dir().join(format!("oopylo-sweep-set-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&lib);
        let _ = std::fs::remove_file(&set);
        let mut app = OopyloApp::with_paths(lib.clone(), set.clone());
        app.library = Library::default();
        app.settings.system.remember_page = false;
        app.settings.playback.resume_last_song = false;
        app.results = vec![sweep_track("a", "Alpha"), sweep_track("b", "Beta")];
        app.library.queue = vec![
            sweep_track("a", "Alpha"),
            sweep_track("b", "Beta"),
            sweep_track("c", "Gamma"),
            sweep_track("d", "Delta"),
        ];
        app.library.favorites = vec![sweep_track("a", "Alpha")];
        app.library.history = vec![crate::library::HistoryEntry {
            track: sweep_track("a", "Alpha"),
            played_at: 1_700_000_000,
        }];
        app.library.playlists = vec![crate::library::Playlist {
            name: "Road trip".to_string(),
            tracks: Vec::new(),
        }];
        app.current_track = Some(sweep_track("a", "Alpha"));
        app.queue_pos = Some(0);
        app.lyrics_data = Some(std::rc::Rc::new(LyricsData::Timed(
            (0..40)
                .map(|i| crate::track::LyricLine {
                    start: i as f64 * 5.0,
                    text: format!("Line {i} of a long song with words that vary in length"),
                    words: Vec::new(),
                })
                .collect(),
        )));
        app.lyrics_for_id = Some("a".to_string());
        app.seek_secs = 42.0;
        // Pretend we are 100 s into the song so the active line is mid-list
        // (audio position is 0 in tests; the offset stands in for it).
        app.library.lyrics_offset = 100.0;
        let mut h = Headless::new(900, 560, 1.0).expect("headless GPU context");
        app.setup(&mut h.ctx);
        // A synthetic artwork so the blurred backdrop path is exercised
        // (the sweep used to run with no images at all).
        {
            let n = 64u32;
            let mut rgba = Vec::with_capacity((n * n * 4) as usize);
            for y in 0..n {
                for x in 0..n {
                    rgba.extend_from_slice(&[(x * 4) as u8, (y * 4) as u8, 160, 255]);
                }
            }
            let img = h.ctx.add_image(n, n, rgba);
            app.artwork.insert("a".to_string(), img);
        }
        let pages: &[(&str, usize)] = &[
            ("home", F_HOME),
            ("search", F_SEARCH),
            ("queue", F_QUEUE),
            ("lyrics", F_LYRICS),
            ("nowplaying", F_NOWPLAYING),
            ("favorites", F_FAVORITES),
            ("history", F_HISTORY),
            ("downloads", F_DOWNLOADS),
            ("settings", F_SETTINGS),
            ("playlist", F_PLAYLIST_BASE),
        ];
        for (mode_name, mode) in [("light", ThemeMode::Light), ("dark", ThemeMode::Dark)] {
            app.settings.appearance.theme = mode;
            for (name, folder) in pages {
                app.folder = *folder;
                h.settle(&mut app, 0.35);
                let pixels = h.pixels();
                assert!(
                    pixels.iter().any(|&b| b != 0),
                    "{mode_name}/{name}: frame is entirely black"
                );
                save_png(
                    &pixels,
                    900,
                    560,
                    &format!("oopylo-sweep-{mode_name}-{name}.png"),
                );
            }
        }
        // Lyrics special cases: centered alignment and immersive mode.
        app.settings.appearance.theme = ThemeMode::Light;
        app.folder = F_LYRICS;
        app.settings.lyrics.align = crate::settings::LyricsAlign::Center;
        h.settle(&mut app, 0.35);
        save_png(
            &h.pixels(),
            900,
            560,
            "oopylo-sweep-light-lyrics-center.png",
        );
        // Wide layout: the artwork column should sit centered in its
        // column, not pinned to the top.
        let mut h2 = Headless::new(1400, 800, 1.0).expect("headless GPU context");
        app.setup(&mut h2.ctx);
        h2.settle(&mut app, 0.6);
        save_png(
            &h2.pixels(),
            1400,
            800,
            "oopylo-sweep-light-lyrics-wide.png",
        );
        // Immersive wide: the hidden player's controls should appear under
        // the artwork.
        app.lyrics_immersive = true;
        h2.settle(&mut app, 0.9);
        save_png(
            &h2.pixels(),
            1400,
            800,
            "oopylo-sweep-light-lyrics-wide-immersive.png",
        );
        // Queue drawer open under the controls.
        app.lyrics_queue_open = true;
        h2.settle(&mut app, 0.9);
        save_png(
            &h2.pixels(),
            1400,
            800,
            "oopylo-sweep-light-lyrics-wide-queue.png",
        );
        // Drag the first Up next row down past the second one; the queue
        // order must change (handle rects from the layout: 30px rows).
        let before = app.library.queue[1].video_id.clone();
        h2.step(
            &mut app,
            1.0 / 60.0,
            &[Event::PointerMoved(vec2(39.0, 686.0))],
        );
        h2.step(&mut app, 1.0 / 60.0, &[Event::PointerDown]);
        for dy in (10..=60).step_by(10) {
            h2.step(
                &mut app,
                1.0 / 60.0,
                &[Event::PointerMoved(vec2(39.0, 686.0 + dy as f32))],
            );
        }
        h2.step(&mut app, 1.0 / 60.0, &[Event::PointerUp]);
        h2.settle(&mut app, 0.5);
        assert_ne!(
            app.library.queue[1].video_id, before,
            "drawer drag should reorder the queue"
        );
        // The same helper the right-click menu uses keeps `queue_pos` on the
        // same track after a move.
        let current = app.library.queue[0].video_id.clone();
        app.queue_move(0, 2);
        assert_eq!(app.library.queue[2].video_id, current);
        assert_eq!(app.queue_pos, Some(2), "queue_pos follows the moved track");
        app.lyrics_queue_open = false;
        app.lyrics_immersive = false;
        h2.settle(&mut app, 0.5);
        app.lyrics_immersive = true;
        h.settle(&mut app, 0.9);
        save_png(
            &h.pixels(),
            900,
            560,
            "oopylo-sweep-light-lyrics-immersive.png",
        );
        app.lyrics_immersive = false;
        app.settings.lyrics.align = crate::settings::LyricsAlign::Left;
        // Mid-collapse: sidebar content should morph with the panel, not
        // vanish at the end. Restore the sidebar first (the immersive shot
        // left it collapsed), settle it open, then capture partway through
        // the closing spring.
        app.sidebar_open = true;
        h.settle(&mut app, 1.2);
        app.folder = F_HOME;
        h.settle(&mut app, 0.5);
        app.sidebar_open = false;
        for _ in 0..15 {
            h.step(&mut app, 1.0 / 60.0, &[]);
        }
        save_png(&h.pixels(), 900, 560, "oopylo-sweep-light-sidebar-mid.png");
        app.sidebar_open = true;
        h.settle(&mut app, 0.8);
        // Drag the sidebar's right edge to resize it (persisted width).
        h.step(
            &mut app,
            1.0 / 60.0,
            &[Event::PointerMoved(vec2(190.0, 300.0))],
        );
        h.step(&mut app, 1.0 / 60.0, &[Event::PointerDown]);
        for dx in (20..=70).step_by(10) {
            h.step(
                &mut app,
                1.0 / 60.0,
                &[Event::PointerMoved(vec2(190.0 + dx as f32, 300.0))],
            );
        }
        h.step(&mut app, 1.0 / 60.0, &[Event::PointerUp]);
        h.settle(&mut app, 0.5);
        assert_eq!(
            app.settings.appearance.sidebar_width,
            Some(252.0),
            "dragging the sidebar edge should set and persist its width"
        );
        // Double-click resets to automatic and must survive the drag.
        for _ in 0..2 {
            h.step(
                &mut app,
                1.0 / 60.0,
                &[Event::PointerMoved(vec2(262.0, 300.0))],
            );
            h.step(&mut app, 1.0 / 60.0, &[Event::PointerDown]);
            h.step(&mut app, 1.0 / 60.0, &[Event::PointerUp]);
        }
        h.settle(&mut app, 0.5);
        assert_eq!(
            app.settings.appearance.sidebar_width, None,
            "double-click resets the sidebar width"
        );
        // Pulling below the full width snaps to the compact rail...
        h.step(
            &mut app,
            1.0 / 60.0,
            &[Event::PointerMoved(vec2(191.0, 300.0))],
        );
        h.step(&mut app, 1.0 / 60.0, &[Event::PointerDown]);
        h.step(
            &mut app,
            1.0 / 60.0,
            &[Event::PointerMoved(vec2(108.0, 300.0))],
        );
        h.step(&mut app, 1.0 / 60.0, &[Event::PointerUp]);
        h.settle(&mut app, 0.5);
        assert_eq!(
            app.settings.appearance.sidebar_width,
            Some(RAIL_W),
            "compact drag lands on the icon rail"
        );
        // Settled rail: the vertical player takes over from the capsule.
        h.settle(&mut app, 0.8);
        assert!(
            app.compact_player,
            "settled compact rail activates the vertical rail player"
        );
        save_png(&h.pixels(), 900, 560, "oopylo-sweep-light-rail-player.png");
        // ...and pulling further hides it entirely.
        h.step(
            &mut app,
            1.0 / 60.0,
            &[Event::PointerMoved(vec2(83.0, 300.0))],
        );
        h.step(&mut app, 1.0 / 60.0, &[Event::PointerDown]);
        h.step(
            &mut app,
            1.0 / 60.0,
            &[Event::PointerMoved(vec2(30.0, 300.0))],
        );
        h.step(&mut app, 1.0 / 60.0, &[Event::PointerUp]);
        h.settle(&mut app, 0.5);
        assert!(
            !app.sidebar_open,
            "dragging past the rail hides the sidebar"
        );
        let _ = std::fs::remove_file(&lib);
        let _ = std::fs::remove_file(&set);
    }
}
