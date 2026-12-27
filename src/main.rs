// No console window when the release .exe is launched from Explorer.
// Debug builds and tests keep their console output.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod anim;
mod audio;
mod browse_pages;
mod discovery;
mod dsp;
mod events;
mod home;
mod layout;
mod library;
mod logging;
mod lyrics;
mod lyrics_fx;
mod media;
mod now_playing;
mod palette;
mod playback;
mod player;
mod player_ui;
mod provider;
mod queue;
mod rows;
mod search_page;
mod seek_bar;
mod settings;
mod settings_page;
mod shortcuts;
mod sidebar;
mod stream;
mod studio;
mod theme;
mod titlebar;
mod track;
mod transport;
mod ui_kit;
mod views;
mod ytm;

#[cfg(test)]
mod test_http;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::time::Duration;

use rust_glass::prelude::*;

use audio::AudioEngine;
use library::Library;
use media::MediaIntegration;
use provider::{Command, ProviderHandle};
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
/// Browse pages (provider album/artist) sit above the playlist range so
/// playlist index arithmetic (`folder - F_PLAYLIST_BASE`) never collides.
pub(crate) const F_ALBUM: usize = 100;
pub(crate) const F_ARTIST: usize = 101;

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
    /// A whole deleted playlist and the index it occupied, restored
    /// exactly (name, order and tracks) by Undo.
    deleted_playlist: Option<(usize, crate::library::Playlist)>,
    downloads: Option<Vec<crate::library::DownloadRecord>>,
    at: f64,
}

/// Fingerprint of Home discovery inputs: (day seed, reshuffle nonce,
/// history len for exclusions, favorites, queue, playlist tracks,
/// downloads, related count, variety bits).
type HomePicksKey = (u64, u64, usize, usize, usize, usize, usize, usize, u32);

/// How many artists get a related-radio expansion for Home.
const HOME_RELATED_SEEDS: usize = 4;

/// Whether a search response is still the latest submitted query. Each
/// submit bumps `search_seq`; responses carrying an older sequence are
/// stale (a newer keystroke superseded them) and must be dropped.
pub(crate) fn search_response_is_current(seq: u64, latest_seq: u64) -> bool {
    seq == latest_seq
}

/// Cached per-frame id snapshots: favorites, playlist names, downloaded ids.
type IdSnapshots = (
    std::rc::Rc<HashSet<String>>,
    std::rc::Rc<Vec<String>>,
    std::rc::Rc<HashSet<String>>,
);

/// FNV-1a over bytes: cheap fingerprints for the per-frame caches.
fn fnv1a(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Search results category on the Search page.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum SearchCat {
    #[default]
    Songs,
    Albums,
    Artists,
}

/// Open album page (browse id) state.
pub(crate) struct AlbumPage {
    browse_id: String,
    title: String,
    artist: Option<String>,
    year: Option<String>,
    tracks: Vec<TrackItem>,
    loading: bool,
}

/// Open artist page state.
pub(crate) struct ArtistPage {
    browse_id: String,
    name: String,
    subscribers: Option<String>,
    top: Vec<TrackItem>,
    albums: Vec<crate::track::AlbumRef>,
    loading: bool,
}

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
    /// Native window handle when we own the chrome (Windows). None in
    /// headless tests and on Linux, which keeps native decorations.
    hwnd: Option<isize>,
    /// Scratch text fields for settings (persist across frames).
    download_folder_edit: String,
    import_path_edit: String,
    confirm_clear_cache: bool,
    confirm_reset: bool,
    /// `?` shortcuts overlay is open.
    show_shortcuts: bool,
    /// `Ctrl+K` command palette state.
    show_palette: bool,
    palette_query: String,
    palette_sel: usize,
    palette_focus_next: bool,
    /// Floating Audio Studio modal (EQ, Nightcore, Sped Up, Reverb, Speed, Bass).
    show_studio: bool,
    /// Inline filter text for Favorites and History pages.
    /// Per-page list filters: each page keeps its own text, so a filter
    /// typed on Favorites does not carry into History.
    favorites_filter: String,
    history_filter: String,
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
    /// True once the current track has attempted the whole-file download fallback.
    track_tried_download: bool,
    /// Mid-song stall count for the current track: after the second one
    /// the stream is clearly too slow and playback switches to the
    /// whole-file download instead of oscillating buffer/pause.
    buffering_episodes: u32,
    /// Auto-skip loop guard: consecutive failed tracks & their video IDs.
    /// Cleared only after >= 2 s of healthy playback past `skip_reset_at`,
    /// or by a manual play/Retry (see `reset_skip_guard`).
    consecutive_failures: usize,
    failed_skip_ids: HashSet<String>,
    skip_reset_at: Option<Duration>,
    /// Position where the last recovery resumed; the budget resets only
    /// after 30 s of healthy playback past it.
    healthy_from: Option<Duration>,
    /// Stall watchdog: (ctx.time, audio position) of the last progress
    /// while Reconnecting/Buffering. Cleared whenever playback is healthy.
    stall_check: Option<(f64, Duration, u64)>,
    radio_retries: u8,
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
    /// Scroll spring velocity of the lyrics page, points per second.
    lyrics_velocity: f32,
    /// Queue page: list every earlier song, not only the last few.
    queue_show_history: bool,
    /// Cover colours per track, for the moving lyrics background.
    art_colors: HashMap<String, [(f32, f32, f32); 4]>,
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
    /// Cached Settings-page disk readouts: (value, ctx.time when refreshed).
    cache_size_mb: f64,
    cache_size_at: f64,
    log_tail: Vec<String>,
    log_tail_at: f64,
    /// Previous frame's card/row centers for keyboard focus scrolling.
    focus_centers: Vec<(usize, f32)>,
    /// Fingerprint of the inputs Home discovery was last computed from.
    home_key: Option<HomePicksKey>,
    /// Related-radio batches for Home, in request order: (seed, tracks).
    home_related: Vec<(TrackItem, Vec<TrackItem>)>,
    /// "Because you like X" shelves from the latest feed build.
    home_because: Vec<(String, Vec<TrackItem>)>,
    /// Seeds already requested (never re-fetch the same seed).
    home_related_requested: HashSet<String>,
    /// Reshuffle nonce mixed into the day seed.
    home_seed_nonce: u64,
    /// Country charts for the "Popular in <region>" shelf (empty until
    /// the provider answers).
    home_country: Vec<TrackItem>,
    /// YouTube Music Home feed (what Echo's Home shows): mixed shelves.
    home_feed: Vec<crate::provider::HomeShelf>,
    /// Continuation token for "Show more", and the request state.
    home_feed_token: Option<String>,
    home_feed_loading: bool,
    home_feed_error: Option<String>,
    home_feed_requested: bool,
    /// The charts were requested this session (one request is enough:
    /// the region only changes through Settings + restart of the session).
    country_requested: bool,
    /// Query of the in-flight search (keys the result cache on completion).
    pending_query: Option<String>,
    /// Recent completed searches, newest first (max 8): re-submitting a
    /// query - including one you just backspaced into - shows its results
    /// instantly while the fresh request runs.
    search_cache: Vec<(String, Vec<TrackItem>)>,
    /// Per-frame id snapshots (favorites, playlist names, downloaded ids),
    /// rebuilt only when the library fingerprint changes.
    ids_cache: Option<(u64, IdSnapshots)>,
    /// Fingerprint of the artwork sources at the last scan: an unchanged
    /// page does no per-frame id collection at all.
    art_scan_fp: u64,
    /// Search category: Songs rows, Albums cards, or Artists cards.
    search_cat: SearchCat,
    album_results: Vec<crate::track::AlbumRef>,
    artist_results: Vec<crate::track::ArtistRef>,
    /// Open album page (browse id) state.
    album_page: Option<AlbumPage>,
    /// Open artist page state.
    artist_page: Option<ArtistPage>,
    /// Cover art uploaded for album pages, keyed by browse id.
    album_art: HashMap<String, ImageId>,
    album_art_requested: HashSet<String>,
    /// Folder to return to when closing a browse page with Esc.
    browse_from: usize,
    /// Keyboard focus inside the current page's track list (visible index).
    list_focus: Option<usize>,
    /// Keyboard focus over Home's cards (flat index across quick tiles and
    /// shelves), the count drawn last frame, and a one-shot Enter flag.
    home_focus: Option<usize>,
    home_focus_len: usize,
    home_activate: bool,
    /// Selected Settings category tab (index into SETTINGS_TABS).
    settings_tab: usize,
    /// Visible index -> library index for pages that filter (Favorites,
    /// History). Empty means identity.
    list_focus_map: Vec<usize>,
    vol_dragging: bool,
    media: MediaIntegration,
    sidebar_open: bool,
    /// Sidebar is settled in the compact rail (also used for narrow Search).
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
    /// Debounced live search state (decoupled from audio `loading`).
    search_loading: bool,
    search_in_flight: usize,
    /// Monotonic search sequence: only the latest response is applied.
    search_seq: u64,
    /// Instant local matches for the current query (recomputed per
    /// keystroke), shown while remote results are still loading.
    local_matches: Vec<TrackItem>,
    live_search_prev: String,
    live_search_due: Option<f64>,
    /// Extracted vibrant accent RGB from the current track's hero artwork.
    adaptive_accent: Option<(u8, u8, u8)>,
    /// Automix fade-in state: `pending` survives Loading/Buffering until Playing.
    automix_pending_fade_in: bool,
    automix_fade_in_at: Option<f64>,
    automix_prefetched_id: Option<String>,
    /// A-B loop: (track id, start secs, end secs once set).
    ab_loop: Option<(String, f64, Option<f64>)>,
    /// Last track ID for which Smart Queue requested related songs (cleared
    /// on every playback start so a replay requests a fresh, rotated batch).
    /// Per-seed memory of tracks Smart Queue already handed to the queue,
    /// so a replay serves fresh material (provider-side).
    smart_queue_for_id: Option<String>,
    /// Queue entries added by Smart Queue in this listening cycle. A new
    /// explicit pick removes the unplayed remainder so the queue really
    /// changes instead of growing forever.
    smart_added: HashSet<String>,
    /// Monotonic Smart Queue request counter: rotates each related batch so
    /// replaying one song keeps yielding different additions.
    smart_queue_round: u64,
    /// Related songs last fetched, keyed by the track they were for:
    /// candidate sources for the "other versions" picker.
    related_cache: Option<(String, Vec<TrackItem>)>,
    /// The track whose "other versions" picker is open, and its candidates.
    sibling_target: Option<TrackItem>,
    sibling_picks: Vec<TrackItem>,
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
    /// Navigation history for Esc (most recent last, capped): Esc steps
    /// back instead of always jumping to Search.
    back_stack: Vec<usize>,
    /// Queue drag-reorder state (handle drags; see rows.rs Drag* actions).
    drag_idx: Option<usize>,
    drag_pointer_y: Option<f32>,
    queue_centers: Vec<(usize, f32)>,
    debug_printed: bool,
    last_screen: (f32, f32),
    /// Pointer activity tracking for the player's idle fade (last
    /// position seen and when it last moved, in ctx.time seconds).
    last_pointer_pos: Option<(f32, f32)>,
    pointer_idle_since: f64,
    /// Right-hand action block rect from the last bar draw (idle-fade
    /// hover snap-back checks the previous frame's rect).
    player_right_rect: Option<Rect>,
    /// Settings > Seek bar live preview: drag position (seconds of a
    /// fake 200s track), simulated transport state index
    /// (0 Playing / 1 Paused / 2 Buffering), and the last frame time
    /// used to advance the preview while "playing".
    seek_preview_secs: f32,
    seek_preview_state: usize,
    seek_preview_last_t: f64,
    /// Geometry captures for layout-invariant tests (test builds only).
    #[cfg(test)]
    last_player_rect: Option<Rect>,
    #[cfg(test)]
    last_play_rect: Option<Rect>,
    #[cfg(test)]
    last_sleep_rect: Option<Rect>,
    #[cfg(test)]
    last_title_rect: Option<Rect>,
    #[cfg(test)]
    last_retry_rect: Option<Rect>,
    #[cfg(test)]
    last_fade_rect: Option<Rect>,
    #[cfg(test)]
    last_side_rect: Option<Rect>,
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
        // First run means "no file before loading": a damaged file is moved
        // aside during load, which must not make us overwrite the volume of
        // a library that was just restored from its backup.
        let first_run = !library_path.exists() && !library_path.with_extension("json.bak").exists();
        let (library, library_notice) = Library::load(&library_path);
        let (settings, settings_notice) = settings::Settings::load(&settings_path);
        logging::set_verbose_audio(settings.audio.verbose_audio_logging);
        for n in [&library_notice, &settings_notice].into_iter().flatten() {
            logging::log("load", n);
        }
        let startup_notice = [library_notice, settings_notice]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
        let mut library = library;
        // First run: start from the user's configured defaults.
        if first_run {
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
        let region = settings.system.region.clone();
        let audio = AudioEngine::new(device.as_deref());
        audio.set_dsp(&settings.audio);
        Self {
            query: String::new(),
            results: Vec::new(),
            home_tracks: Vec::new(),
            library,
            library_path,
            settings,
            settings_path,
            os_dark: false,
            hwnd: None,
            download_folder_edit: String::new(),
            import_path_edit: String::new(),
            confirm_clear_cache: false,
            confirm_reset: false,
            show_shortcuts: false,
            show_palette: false,
            palette_query: String::new(),
            palette_sel: 0,
            palette_focus_next: false,
            show_studio: false,
            favorites_filter: String::new(),
            history_filter: String::new(),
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
            status: startup_notice,
            loading: false,
            folder: F_SEARCH,
            seek_secs: 0.0,
            transport: TransportState::new(),
            resume: ResumePoint::default(),
            recovery: Recovery::new(3),
            recovery_due: None,
            recovery_use_download: false,
            track_tried_download: false,
            buffering_episodes: 0,
            consecutive_failures: 0,
            failed_skip_ids: HashSet::new(),
            skip_reset_at: None,
            healthy_from: None,
            stall_check: None,
            radio_retries: 0,
            repeat_guard_id: None,
            audio,
            provider: provider::spawn(cache_dir(), dl_dir.clone(), region),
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
            lyrics_velocity: 0.0,
            queue_show_history: false,
            art_colors: HashMap::new(),
            lyrics_jump_center: false,
            search_failed_query: None,
            lyrics_data: None,
            lyrics_for_id: None,
            lyrics_loading: false,
            lyrics_wrap_cache: None,
            devices_cache: Vec::new(),
            cache_size_mb: 0.0,
            cache_size_at: -10.0,
            log_tail: Vec::new(),
            log_tail_at: -10.0,
            focus_centers: Vec::new(),
            home_key: None,
            home_related: Vec::new(),
            home_country: Vec::new(),
            country_requested: false,
            home_feed: Vec::new(),
            home_feed_token: None,
            home_feed_loading: false,
            home_feed_error: None,
            home_feed_requested: false,
            home_because: Vec::new(),
            home_related_requested: HashSet::new(),
            home_seed_nonce: 0,
            pending_query: None,
            search_cache: Vec::new(),
            ids_cache: None,
            art_scan_fp: 0,
            search_cat: SearchCat::default(),
            album_results: Vec::new(),
            artist_results: Vec::new(),
            album_page: None,
            artist_page: None,
            album_art: HashMap::new(),
            album_art_requested: HashSet::new(),
            browse_from: F_SEARCH,
            list_focus: None,
            list_focus_map: Vec::new(),
            home_focus: None,
            home_focus_len: 0,
            home_activate: false,
            settings_tab: 0,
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
            search_loading: false,
            search_in_flight: 0,
            search_seq: 0,
            local_matches: Vec::new(),
            live_search_prev: String::new(),
            live_search_due: None,
            adaptive_accent: None,
            automix_pending_fade_in: false,
            automix_fade_in_at: None,
            automix_prefetched_id: None,
            ab_loop: None,
            smart_queue_for_id: None,
            smart_added: HashSet::new(),
            smart_queue_round: 0,
            related_cache: None,
            sibling_target: None,
            sibling_picks: Vec::new(),
            text_focus: false,
            downloading: HashSet::new(),
            editing_playlist: None,
            lyrics_last_active: 0.0,
            prev_folder: F_SEARCH,
            back_stack: Vec::new(),
            drag_idx: None,
            drag_pointer_y: None,
            queue_centers: Vec::new(),
            debug_printed: false,
            last_screen: (0.0, 0.0),
            last_pointer_pos: None,
            pointer_idle_since: 0.0,
            player_right_rect: None,
            seek_preview_secs: 84.0,
            seek_preview_state: 0,
            seek_preview_last_t: 0.0,
            #[cfg(test)]
            last_player_rect: None,
            #[cfg(test)]
            last_play_rect: None,
            #[cfg(test)]
            last_sleep_rect: None,
            #[cfg(test)]
            last_title_rect: None,
            #[cfg(test)]
            last_retry_rect: None,
            #[cfg(test)]
            last_fade_rect: None,
            #[cfg(test)]
            last_side_rect: None,
        }
    }

    fn save_settings(&mut self) {
        if let Err(e) = self.settings.save(&self.settings_path) {
            logging::log("settings", &e);
            self.status = format!("Could not save settings: {e}");
        }
    }

    /// Role-based colors for the current appearance.
    pub(crate) fn palette(&self) -> theme::Palette {
        theme::palette(
            &self.settings.appearance,
            self.os_dark,
            self.adaptive_accent,
        )
    }

    /// Motion helper honoring the Reduce motion setting.
    pub(crate) fn motion(&self) -> anim::Motion {
        anim::Motion::new(self.settings.appearance.reduce_motion)
    }

    /// Downloads folder for this session (fixed at startup from settings).
    pub(crate) fn downloads_dir(&self) -> PathBuf {
        self.downloads_dir.clone()
    }

    fn save_library(&mut self) {
        if let Err(e) = self.library.save(&self.library_path) {
            logging::log("library", &e);
            self.status = format!("Could not save library: {e}");
        }
    }

    fn current_track(&self) -> Option<&TrackItem> {
        self.current_track.as_ref()
    }

    fn current_id(&self) -> Option<String> {
        self.current_track.as_ref().map(|t| t.video_id.clone())
    }

    /// Delete a playlist and remember it (with its index) for Undo.
    fn delete_playlist(&mut self, pi: usize, now: f64) {
        if pi < self.library.playlists.len() {
            let removed = self.library.playlists.remove(pi);
            self.undo = Some(UndoState {
                label: format!("Playlist “{}” deleted", removed.name),
                deleted_playlist: Some((pi, removed)),
                at: now,
                ..Default::default()
            });
        }
    }

    /// Restore whatever the undo banner holds (exactly, in place).
    fn apply_undo(&mut self) {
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
            if let Some((pi, playlist)) = u.deleted_playlist {
                // Restore at the original index; clamp if the library
                // shrank in the meantime.
                let at = pi.min(self.library.playlists.len());
                self.library.playlists.insert(at, playlist);
                self.folder = F_PLAYLIST_BASE + at;
            }
            if let Some(records) = u.downloads {
                for rec in &records {
                    self.restore_download_files(rec);
                }
                self.library.downloads = records;
            }
            self.save_library();
        }
    }

    fn can_go_next(&self) -> bool {
        if self.current_track.is_none() {
            return false;
        }
        if self.library.shuffle && self.library.queue.len() > 1 {
            return true;
        }
        // Repeat-all wraps to the first track (next_track does), so Next
        // must stay enabled on the last one.
        if self.library.repeat_all && !self.library.queue.is_empty() {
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

    /// Open the album page for a browse id (row menu / album cards).
    pub(crate) fn open_album_page(&mut self, browse_id: &str) {
        self.browse_from = self.folder;
        self.folder = F_ALBUM;
        self.album_page = Some(AlbumPage {
            browse_id: browse_id.to_string(),
            title: String::new(),
            artist: None,
            year: None,
            tracks: Vec::new(),
            loading: true,
        });
        let _ = self
            .provider
            .cmd
            .send(Command::OpenAlbum(browse_id.to_string()));
    }

    /// Open the artist page for an artist id.
    pub(crate) fn open_artist_page(&mut self, artist_id: &str) {
        self.browse_from = self.folder;
        self.folder = F_ARTIST;
        self.artist_page = Some(ArtistPage {
            browse_id: artist_id.to_string(),
            name: String::new(),
            subscribers: None,
            top: Vec::new(),
            albums: Vec::new(),
            loading: true,
        });
        let _ = self
            .provider
            .cmd
            .send(Command::OpenArtist(artist_id.to_string()));
    }

    /// Everything the Home feed reads, borrowed from the app for one call.
    fn discovery_input(&self, day_seed: u64) -> crate::discovery::DiscoveryInput<'_> {
        crate::discovery::DiscoveryInput {
            favorites: &self.library.favorites,
            queue: &self.library.queue,
            playlists: &self.library.playlists,
            downloads: &self.library.downloads,
            history: &self.library.history,
            related: &self.home_related,
            current_id: self.current_track.as_ref().map(|t| t.video_id.as_str()),
            seed: day_seed ^ self.home_seed_nonce,
            variety: self.settings.home.variety,
            max_cards: self.settings.home.cards_per_shelf as usize,
        }
    }

    /// Strongest artists from the local library, for Smart Queue taste
    /// ranking (the provider has no library access of its own).
    fn taste_artists(&self) -> Vec<(String, u32)> {
        self.discovery_input(0).taste().top(12)
    }

    fn submit_search_impl(&mut self, record_history: bool) {
        if std::env::var_os("OOPYLO_DEBUG_LAYOUT").is_some() {
            eprintln!(
                "DEBUG submit_search query={:?} loading={}",
                self.query, self.loading
            );
        }
        let q = self.query.trim().to_string();
        if q.is_empty() {
            self.search_loading = false;
            self.local_matches.clear();
            return;
        }
        self.search_seq += 1;
        let seq = self.search_seq;
        self.local_matches = self.library.local_matches(&self.query);
        self.live_search_due = None;
        self.live_search_prev = self.query.clone();
        self.folder = F_SEARCH;
        if record_history {
            self.library.push_recent_search(&q);
            self.save_library();
        }
        // A query seen recently (even just backspaced into): show its
        // results immediately instead of an empty page while the network
        // request runs.
        if let Some((_, cached)) = self.search_cache.iter().find(|(cq, _)| cq == &q) {
            self.results = cached.clone();
        }
        self.pending_query = Some(q.clone());
        self.search_loading = true;
        self.search_in_flight += 1;
        self.search_failed_query = Some(q.clone());
        self.status = format!("Searching for “{q}”…");
        let cmd = match self.search_cat {
            SearchCat::Songs => Command::Search(q.clone(), seq),
            SearchCat::Albums => Command::SearchAlbums(q.clone(), seq),
            SearchCat::Artists => Command::SearchArtists(q.clone(), seq),
        };
        if self.provider.cmd.send(cmd).is_err() {
            self.search_in_flight = self.search_in_flight.saturating_sub(1);
            self.search_loading = self.search_in_flight > 0;
            self.status = "Provider unavailable — try again.".to_string();
        }
    }

    /// Per-frame id snapshots (favorite ids, playlist names, downloaded
    /// ids), rebuilt only when a cheap library fingerprint changes.
    fn library_snapshots(&mut self) -> IdSnapshots {
        let mut fp = 0xcbf2_9ce4_8422_2325u64;
        for n in [
            self.library.favorites.len(),
            self.library.downloads.len(),
            self.library.playlists.len(),
        ] {
            fp = fnv1a(fp, &(n as u64).to_le_bytes());
        }
        for p in &self.library.playlists {
            fp = fnv1a(fp, p.name.as_bytes());
        }
        if let Some(t) = self.library.favorites.last() {
            fp = fnv1a(fp, t.video_id.as_bytes());
        }
        if let Some(d) = self.library.downloads.last() {
            fp = fnv1a(fp, d.track.video_id.as_bytes());
        }
        if self.ids_cache.as_ref().map(|c| c.0) != Some(fp) {
            let fav = std::rc::Rc::new(
                self.library
                    .favorites
                    .iter()
                    .map(|t| t.video_id.clone())
                    .collect(),
            );
            let names = std::rc::Rc::new(
                self.library
                    .playlists
                    .iter()
                    .map(|p| p.name.clone())
                    .collect(),
            );
            let dl = std::rc::Rc::new(
                self.library
                    .downloads
                    .iter()
                    .map(|r| r.video_id().to_string())
                    .collect(),
            );
            self.ids_cache = Some((fp, (fav, names, dl)));
        }
        let (fav, names, dl) = &self.ids_cache.as_ref().unwrap().1;
        (
            std::rc::Rc::clone(fav),
            std::rc::Rc::clone(names),
            std::rc::Rc::clone(dl),
        )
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
        if let Some(page) = &self.album_page {
            if let Some(t) = page.tracks.iter().find(|t| t.video_id == video_id) {
                return Some(t.clone());
            }
        }
        if let Some(page) = &self.artist_page {
            if let Some(t) = page.top.iter().find(|t| t.video_id == video_id) {
                return Some(t.clone());
            }
        }
        self.library
            .downloads
            .iter()
            .find(|r| r.video_id() == video_id)
            .map(|r| r.track.clone())
    }

    fn ensure_artwork(&mut self) {
        // Fingerprint the sources first: on an unchanged page this is a
        // few length reads instead of collecting every visible id (with a
        // String clone each) every frame. A failure event resets the
        // fingerprint so the one retry still happens.
        let mut fp = 0xcbf2_9ce4_8422_2325u64;
        for n in [
            self.results.len(),
            self.library.queue.len(),
            self.library.favorites.len(),
            self.home_tracks.len(),
            self.home_country.len(),
            self.home_because.len(),
            self.home_related.len(),
            self.local_matches.len(),
            self.library.history.len(),
            self.library.playlists.len(),
            self.library.downloads.len(),
            self.album_page
                .as_ref()
                .map(|p| p.tracks.len())
                .unwrap_or(0),
            self.artist_page.as_ref().map(|p| p.top.len()).unwrap_or(0),
        ] {
            fp = fnv1a(fp, &(n as u64).to_le_bytes());
        }
        if let Some(t) = &self.current_track {
            fp = fnv1a(fp, t.video_id.as_bytes());
        }
        if let Some((_, tracks)) = &self.related_cache {
            fp = fnv1a(fp, &(tracks.len() as u64).to_le_bytes());
        }
        for shelf in &self.home_feed {
            fp = fnv1a(fp, &(shelf.items.len() as u64).to_le_bytes());
        }
        if fp == self.art_scan_fp && self.art_pending == 0 {
            return;
        }
        self.art_scan_fp = fp;
        // Every visible entry is a candidate: the provider synthesizes a
        // thumbnail URL from the video id when the source gave none
        // (radio/related items used to stay placeholder icons). Ids are
        // cheap strings; TrackItems are cloned only for the ids actually
        // requested.
        let mut ids: Vec<String> = Vec::new();
        let mut add = |list: &[TrackItem]| {
            for t in list {
                ids.push(t.video_id.clone());
            }
        };
        add(&self.results);
        add(&self.library.queue);
        add(&self.library.favorites);
        add(&self.home_tracks);
        add(&self.home_country);
        for (_, tracks) in &self.home_because {
            add(tracks);
        }
        for (_, tracks) in &self.home_related {
            add(tracks);
        }
        add(&self.local_matches);
        if let Some((_, tracks)) = &self.related_cache {
            add(tracks);
        }
        if let Some(cur) = &self.current_track {
            add(std::slice::from_ref(cur));
        }
        // Album/artist browse pages: their rows use the same artwork map,
        // and track_by_id resolves their tracks too.
        if let Some(page) = &self.album_page {
            add(&page.tracks);
        }
        if let Some(page) = &self.artist_page {
            add(&page.top);
        }
        drop(add);
        for h in &self.library.history {
            ids.push(h.track.video_id.clone());
        }
        for p in &self.library.playlists {
            for t in &p.tracks {
                ids.push(t.video_id.clone());
            }
        }
        for d in &self.library.downloads {
            ids.push(d.track.video_id.clone());
        }
        for id in ids {
            if !self.artwork.contains_key(&id) && self.artwork_requested.insert(id.clone()) {
                if let Some(t) = self.track_by_id(&id) {
                    self.art_pending += 1;
                    let _ = self.provider.cmd.send(Command::Artwork(t));
                }
            }
        }
        // Home-feed cards (songs, albums, artists, playlists): their art is
        // keyed by the card's own art key and fetched straight from the
        // card thumbnail (no TrackItem in the library knows these ids).
        for shelf in &self.home_feed {
            for item in &shelf.items {
                let Some(url) = item.thumbnail() else {
                    continue;
                };
                let key = item.art_key().to_string();
                if self.artwork.contains_key(&key) || !self.artwork_requested.insert(key.clone()) {
                    continue;
                }
                self.art_pending += 1;
                let _ = self.provider.cmd.send(Command::Artwork(TrackItem {
                    video_id: key,
                    title: String::new(),
                    artist: String::new(),
                    album: None,
                    album_id: None,
                    artist_id: None,
                    duration: None,
                    duration_secs: None,
                    artwork: Some(url.to_string()),
                }));
            }
        }
        // High-res art for the one big view (Now Playing / lyrics art).
        if let Some(cur) = &self.current_track {
            if self.hero_requested.as_deref() != Some(cur.video_id.as_str()) {
                self.hero_requested = Some(cur.video_id.clone());
                let _ = self.provider.cmd.send(Command::HeroArtwork(cur.clone()));
            }
        }
    }

    /// Best available artwork for a track: the hero image for the current
    /// one, else the 96px row art. Used by the big views only.
    pub(crate) fn current_art_colors(&self) -> [(f32, f32, f32); 4] {
        self.current_track
            .as_ref()
            .and_then(|t| self.art_colors.get(&t.video_id))
            .copied()
            .unwrap_or(lyrics_fx::DEFAULT_ART)
    }

    pub(crate) fn hero_or_art(&self, video_id: &str) -> Option<ImageId> {
        if let Some((id, img)) = &self.hero_art {
            if id == video_id {
                return Some(*img);
            }
        }
        self.artwork.get(video_id).copied()
    }

    /// Every local or fetched entry that is the same song as `target`
    /// under a different video id: the candidates for "Other versions".
    /// Sources: search results, browse pages, home picks, queue, favorites,
    /// history, playlists, downloads, the current track, and the related
    /// songs cached for this track.
    fn sibling_candidates(&self, target: &TrackItem) -> Vec<TrackItem> {
        let mut all: Vec<&TrackItem> = Vec::new();
        all.extend(self.results.iter());
        all.extend(self.home_tracks.iter());
        if let Some(page) = &self.album_page {
            all.extend(page.tracks.iter());
        }
        if let Some(page) = &self.artist_page {
            all.extend(page.top.iter());
        }
        all.extend(self.library.queue.iter());
        all.extend(self.library.favorites.iter());
        all.extend(self.library.history.iter().map(|h| &h.track));
        for p in &self.library.playlists {
            all.extend(p.tracks.iter());
        }
        all.extend(self.library.downloads.iter().map(|d| &d.track));
        all.extend(self.current_track.iter());
        if let Some((for_id, related)) = &self.related_cache {
            if for_id == &target.video_id {
                all.extend(related.iter());
            }
        }
        let mut out: Vec<TrackItem> = Vec::new();
        for t in all {
            if t.video_id != target.video_id
                && crate::track::same_song(t, target)
                && !out.iter().any(|o| o.video_id == t.video_id)
            {
                out.push(t.clone());
            }
        }
        out
    }

    /// The "Other versions" modal: pick which source plays for a track.
    /// The choice is persisted in the library and pushed to the provider,
    /// so stream resolution, the cache and downloads use it from then on.
    fn draw_sibling_picker(&mut self, ctx: &mut Context) {
        let Some(target) = self.sibling_target.clone() else {
            return;
        };
        let pal = self.palette();
        let current_override = self.library.override_for(&target.video_id).cloned();
        let picks = self.sibling_picks.clone();
        let mut open = true;
        let mut close = false;
        let mut chosen: Option<TrackItem> = None;
        let mut reset = false;
        rust_glass::widgets::dialog::modal(
            ctx,
            Id::new("sibling-picker"),
            &mut open,
            560.0,
            |ui| {
                ui.heading("Other versions");
                ui.space(theme::SPACE_4);
                ui.caption(&format!("{} · {}", target.title, target.artist));
                if let Some(cur) = &current_override {
                    ui.space(theme::SPACE_4);
                    ui.styled_text(
                        &format!("Now using: {} ({})", cur.title, cur.video_id),
                        TextStyle::new(theme::TYPE_11),
                        pal.accent,
                    );
                }
                ui.space(theme::SPACE_8);
                if picks.is_empty() {
                    ui.caption(
                        "No other versions found yet. Play or search this song first, \
                         then try again.",
                    );
                }
                for p in picks.iter() {
                    let label = format!("{} · {}", p.title, p.artist);
                    if ui.button(label.as_str()).clicked() {
                        chosen = Some(p.clone());
                    }
                }
                ui.space(theme::SPACE_8);
                ui.horizontal(|ui| {
                    if current_override.is_some() && ui.button("Reset override").clicked() {
                        reset = true;
                    }
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            },
        );
        if let Some(pick) = chosen {
            self.library.set_override(&target, pick.clone());
            self.save_library();
            let _ = self.provider.cmd.send(Command::SetOverrides(
                self.library
                    .overrides
                    .iter()
                    .map(|o| (o.from_id.clone(), o.to.video_id.clone()))
                    .collect(),
            ));
            self.pending_toast = Some(format!("Using {} as the source", pick.title));
            close = true;
        }
        if reset {
            self.library.clear_override(&target.video_id);
            self.save_library();
            let _ = self.provider.cmd.send(Command::SetOverrides(
                self.library
                    .overrides
                    .iter()
                    .map(|o| (o.from_id.clone(), o.to.video_id.clone()))
                    .collect(),
            ));
            self.pending_toast = Some("Sibling override reset".to_string());
            close = true;
        }
        if !open || close {
            self.sibling_target = None;
            self.sibling_picks.clear();
        }
    }
}

impl App for OopyloApp {
    fn window_created(&mut self, window: &rust_glass::winit::window::Window) {
        // Follow the OS appearance for the Auto theme.
        self.os_dark = matches!(window.theme(), Some(rust_glass::winit::window::Theme::Dark));
        // Own the chrome: draw the caption ourselves (titlebar.rs) and drop
        // the native title bar. The resize border stays (winit keeps
        // WS_SIZEBOX on an undecorated resizable window).
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = window.window_handle() {
                if let RawWindowHandle::Win32(h) = handle.as_raw() {
                    self.hwnd = Some(h.hwnd.get());
                    window.set_decorations(false);
                    titlebar::round_corners(h.hwnd.get());
                }
            }
        }
        if std::env::var_os("OOPYLO_DEBUG_LAYOUT").is_some() {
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
        if self.settings.system.remember_page && self.folder < F_ALBUM {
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
        // Sibling overrides persisted in the library apply from the start.
        let _ = self.provider.cmd.send(Command::SetOverrides(
            self.library
                .overrides
                .iter()
                .map(|o| (o.from_id.clone(), o.to.video_id.clone()))
                .collect(),
        ));
        // Theme comes from settings (Auto follows the OS appearance when
        // known). Applied every frame too, so changes are live.
        theme::apply(
            ctx,
            &self.settings.appearance,
            self.os_dark,
            self.adaptive_accent,
        );
    }

    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        self.text_focus = false;
        // Appearance settings apply live (theme, accent, motion,
        // transparency).
        theme::apply(
            ctx,
            &self.settings.appearance,
            self.os_dark,
            self.adaptive_accent,
        );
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
                    || f == F_ALBUM
                    || f == F_ARTIST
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
            // Remember where we came from so Esc can step back (capped;
            // the oldest entry falls off).
            self.back_stack.push(self.prev_folder);
            if self.back_stack.len() > 16 {
                self.back_stack.remove(0);
            }
            self.prev_folder = self.folder;
            self.lyrics_last_active = ctx.time;
            // Keyboard list focus belongs to one page only.
            self.list_focus = None;
            self.list_focus_map.clear();
            self.home_focus = None;
            self.home_activate = false;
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
        self.tick_ab_loop();
        self.check_ended(ctx.time);
        self.watch_stream_stall(ctx.time);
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
            // >= 2 s healthy past the load/resume point clears the auto-skip
            // guard, so an unrelated later failure starts a fresh budget.
            if let Some(at) = self.skip_reset_at {
                if self.audio.position() >= at + Duration::from_secs(2) {
                    self.reset_skip_guard();
                }
            }
        }

        let screen = ctx.screen;
        let pal = self.palette();
        let (bg_top, bg_bottom) = theme::backdrop(&pal);
        ctx.background()
            .gradient(screen.expand(64.0), 0.0, bg_top, bg_bottom, vec2(0.5, 0.5));
        // Custom caption bar (Windows); 0 height elsewhere, so the layout
        // below is unchanged in headless tests and on Linux.
        let title_h = self.title_bar_height();
        self.draw_title_bar(ctx, screen);

        // `screen` is in points (verified: winit inner_size 1375x900 at
        // scale 1.25 -> screen 1100x720; maximized -> 1536x792.8).
        // All rectangle math lives in `layout::compute_layout` (pure,
        // unit-tested); this block only drives the springs that feed it.
        // The player spans the window: two rows (track chip +
        // transport + actions, then times + seek), 140pt tall, floating
        // 12pt above the bottom. It grows by 28pt while Retry shows so
        // the failure row never clips (DEC-0016 recovery path). No
        // toolbar: page titles are content headers; only the player
        // floats at the bottom.
        let player_h = ctx.animate(
            Id::new("player-h"),
            if self.show_retry() { 168.0 } else { 140.0 },
            Tuning::SMOOTH,
        );
        // Immersive lyrics (F on the Lyrics page): sidebar and player slide
        // away on springs, leaving only the words.
        let immersive = self.lyrics_immersive && self.folder == F_LYRICS;
        // Pointer-idle tracking drives the player's auto-hide and idle
        // fade (Settings > Appearance). Any pointer movement resets the
        // idle clock; the bar also reveals whenever the pointer is near
        // the bottom edge.
        let pointer_now = ctx.input.pointer;
        let pointer_moved = match (self.last_pointer_pos, pointer_now) {
            (Some((lx, ly)), Some(p)) => (lx - p.x).abs() > 0.5 || (ly - p.y).abs() > 0.5,
            (None, Some(_)) => true,
            _ => false,
        };
        if pointer_moved {
            self.pointer_idle_since = ctx.time;
        }
        if let Some(p) = pointer_now {
            self.last_pointer_pos = Some((p.x, p.y));
        }
        let pointer_idle = ctx.time - self.pointer_idle_since;
        let near_bottom = pointer_now
            .map(|p| p.y > screen.max.y - 72.0)
            .unwrap_or(false);
        let auto_hidden = self.settings.appearance.auto_hide_player
            && !immersive
            && !near_bottom
            && pointer_idle > 1.5;
        if self.settings.appearance.auto_hide_player
            && !near_bottom
            && pointer_idle > 1.0
            && pointer_idle <= 1.5
        {
            // Wake at the threshold so the tuck starts on time.
            ctx.request_repaint_after(Duration::from_millis(300));
        }
        let player_t = ctx.animate(
            Id::new("player-vis"),
            if immersive || auto_hidden { 0.0 } else { 1.0 },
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
        // All rects come from the pure layout module (see layout.rs):
        // sidebar/title/player springs are the only state it needs.
        let layout = layout::compute_layout(layout::LayoutInput {
            screen,
            title_h,
            sidebar_w,
            sidebar_target,
            rail_w,
            player_h,
            player_t,
        });
        let layout::LayoutRects {
            side,
            main_x,
            main_w,
            content,
            top,
            bottom,
            player_rect,
            capsule_t,
            rail_settled,
            morph_e,
            bar_fade,
            ..
        } = layout;
        self.compact_player = rail_settled;
        if std::env::var_os("OOPYLO_DEBUG_LAYOUT").is_some()
            && (screen.max.x, screen.max.y) != self.last_screen
        {
            self.last_screen = (screen.max.x, screen.max.y);
            eprintln!(
                "SCREEN_CHANGE max=({},{}) ppp={}",
                screen.max.x, screen.max.y, ctx.pixels_per_point
            );
        }
        if !self.debug_printed && std::env::var_os("OOPYLO_DEBUG_LAYOUT").is_some() {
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
        if self.folder == F_LYRICS
            && self.settings.lyrics.background == settings::LyricsBackground::Artwork
            && self.settings.appearance.show_art_backdrop
        {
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
                    let blur = if self.settings.appearance.style.is_flat() {
                        // Calm: no blur effect, just the dimmed art.
                        0.0
                    } else {
                        self.settings.lyrics.backdrop_blur
                    };
                    p.fill(bleed, Corner::Radius(0.0), Color::BLACK);
                    p.image(
                        bleed,
                        Corner::Radius(0.0),
                        id,
                        rect(0.0, 0.0, 1.0, 1.0),
                        Color::WHITE,
                    );
                    if blur > 0.5 {
                        p.blur(bleed, Corner::Radius(0.0), blur);
                    }
                    p.fill(
                        bleed,
                        Corner::Radius(0.0),
                        Color::BLACK.alpha(self.settings.lyrics.bg_dim),
                    );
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

        if self.folder == F_LYRICS {
            use settings::LyricsBackground as Bg;
            let kind = self.settings.lyrics.background;
            if matches!(kind, Bg::Gradient | Bg::Black) {
                let layer = ctx.layer(Id::new("lyrics-ambient"), Order::Background);
                let time = ctx.time;
                let colors = self.current_art_colors();
                let mut ctx_repaint = false;
                let mut p = ctx.painter(layer, Rect::EVERYTHING);
                if kind == Bg::Gradient {
                    // Keep drifting while paused too.
                    ctx_repaint = true;
                    lyrics_fx::draw_ambient(
                        &mut p,
                        screen,
                        &colors,
                        time,
                        self.settings.lyrics.bg_dim,
                    );
                } else {
                    p.fill(screen, Corner::Radius(0.0), Color::BLACK);
                }
                if ctx_repaint {
                    ctx.request_repaint_after(Duration::from_millis(33));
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
        let mut album_play_first = false;
        let mut album_open_flag: Option<String> = None;
        let mut artist_open_flag: Option<String> = None;
        let mut download_all_flag = false;
        let mut remove_all_downloads_flag = false;
        let mut export_playlist_flag: Option<usize> = None;
        let mut local_outcome: Option<crate::views::ViewOutcome> = None;
        // (No toolbar: page titles are content headers, page actions
        // are in the header/corner, search lives in the sidebar.)
        // Search suggestions: recent searches under the focused field,
        // filtered by the current query. Clicking one runs it.
        // Debounced live search: triggers 220 ms after typing stops,
        // decoupled from audio track loading so buffering never blocks search.
        if self.query != self.live_search_prev {
            self.live_search_prev = self.query.clone();
            // Instant local feedback on every keystroke (cheap local scan),
            // before the debounced remote request fires.
            self.local_matches = self.library.local_matches(&self.query);
            if self.search_focused && self.query.trim().len() >= 2 {
                // 160 ms: the local matches already paint on the keystroke,
                // so the remote request can start sooner without spamming.
                self.live_search_due = Some(ctx.time + 0.16);
                self.folder = F_SEARCH;
            } else {
                self.live_search_due = None;
            }
        }
        if let Some(due) = self.live_search_due {
            if ctx.time >= due {
                self.live_search_due = None;
                self.submit_search_impl(false);
            } else {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
        }
        // Smart Queue: fetch related songs when nearing the end of the queue.
        if self.settings.playback.smart_queue {
            if let Some(cur) = self.current_track.clone() {
                let remaining = self
                    .queue_pos
                    .map(|p| self.library.queue.len().saturating_sub(p + 1))
                    .unwrap_or(self.library.queue.len());
                // Refill early and big: the related / RDAMVM radio batch can
                // supply a full ~20-song tail. Trigger at ≤7 remaining so
                // the network round-trip never lands after the queue has
                // already emptied (previous threshold of 5 still left a
                // gap on slow links). Also re-request when the previous
                // seed's batch has been fully consumed even if remaining
                // is still above the floor (fresh radio, not a stale tail).
                let already_requested =
                    self.smart_queue_for_id.as_deref() == Some(cur.video_id.as_str());
                // Repeat modes loop what is queued; autoplay would prevent that.
                let looping = self.library.repeat || self.library.repeat_all;
                let need_refill = remaining <= 7 && !already_requested && !looping;
                if need_refill {
                    self.smart_queue_for_id = Some(cur.video_id.clone());
                    let round = self.smart_queue_round;
                    self.smart_queue_round = self.smart_queue_round.wrapping_add(1);
                    let taste = self.taste_artists();
                    let _ = self
                        .provider
                        .cmd
                        .send(Command::Related(cur, round, taste, true));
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
        // Advance any active dual-deck crossfade.
        if self.audio.tick_crossfade() {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
        // Automix: true dual-deck equal-power crossfade before track end,
        // prefetch the next track URL ahead of time, and hold
        // `pending_fade_in` across Loading/Buffering so the fade-in runs once
        // Playing resumes.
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
                                if rem <= fade_len
                                    && rem > -1.0
                                    && !self.library.repeat
                                    && self.can_go_next()
                                {
                                    self.automix_pending_fade_in = true;
                                    self.automix_fade_in_at = None;
                                    self.audio
                                        .begin_crossfade(Duration::from_secs_f32(fade_len));
                                    self.next_track(false);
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
        let show_suggest =
            (self.search_focused || self.search_suggest_grace > 0) && !self.search_loading;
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
        // Id snapshots come from a fingerprint-keyed cache: rebuilding
        // three collections (with string clones) every frame was pure
        // waste on an unchanged library. Rc clones keep the borrows local
        // so the page closure can still take &mut self.
        let (fav_ids_rc, playlist_names_rc, download_ids_rc) = self.library_snapshots();
        let fav_ids: &HashSet<String> = &fav_ids_rc;
        let playlist_names: &[String] = &playlist_names_rc;
        let download_ids: &HashSet<String> = &download_ids_rc;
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
        // Home feed (discovery.rs): taste from everything saved/played,
        // related-radio expansion of top artists, variants and duplicate
        // artists collapsed, seeded daily rotation.
        let day_seed = now_secs as u64 / 86_400 + 1;
        if self.folder == F_HOME {
            // Country charts for the "Popular in <region>" shelf: one
            // request per session (the region is fixed at provider
            // startup), and only when the shelf is enabled.
            if !self.country_requested && self.settings.home.show_country {
                self.country_requested = true;
                let _ = self.provider.cmd.send(Command::Explore);
            }
            // The YouTube Music Home feed (Echo's Home): loaded once on the
            // first Home visit; "Show more" pages it.
            if self.settings.home.show_ytm_feed
                && !self.home_feed_requested
                && !self.home_feed_loading
            {
                self.home_feed_requested = true;
                self.home_feed_loading = true;
                let _ = self.provider.cmd.send(Command::HomeFeed);
            }
            // Expand the taste graph first (bounded, once per seed). The
            // requested set - not the result count - bounds this, so a
            // failing provider is never re-asked with fresh seeds forever.
            let seeds_left = HOME_RELATED_SEEDS.saturating_sub(self.home_related.len());
            if seeds_left > 0 {
                let seeds = crate::discovery::related_seeds(
                    &self.discovery_input(day_seed),
                    &self.home_related_requested,
                    seeds_left,
                );
                for seed in seeds {
                    self.home_related_requested.insert(seed.video_id.clone());
                    self.home_related.push((seed.clone(), Vec::new()));
                    // Round 0: Home batches are requested once per seed.
                    let taste = self.taste_artists();
                    let _ = self
                        .provider
                        .cmd
                        .send(Command::Related(seed, 0, taste, false));
                }
            }

            let related_tracks: usize = self.home_related.iter().map(|(_, t)| t.len()).sum();
            let playlist_tracks: usize =
                self.library.playlists.iter().map(|p| p.tracks.len()).sum();
            let key: HomePicksKey = (
                day_seed,
                self.home_seed_nonce,
                self.library.history.len(),
                self.library.favorites.len(),
                self.library.queue.len(),
                playlist_tracks,
                self.library.downloads.len(),
                related_tracks,
                self.settings.home.variety.to_bits(),
            );
            if self.home_key.as_ref() != Some(&key) {
                self.home_key = Some(key);
                let feed = crate::discovery::build_feed(&self.discovery_input(day_seed));
                self.home_tracks = feed.made_for_you;
                self.home_because = feed.because;
            }
        }
        let mut outcome: Option<ViewOutcome> = None;
        region(ctx, "page", page_rect, |ui| {
            ui.opacity = page_fade;
            match self.folder {
                F_HOME => {
                    self.draw_home(ui, bottom, now_secs, &mut sidebar_toggle);
                }
                F_SEARCH => {
                    self.draw_search_page(
                        ui,
                        bottom,
                        screen.width(),
                        fav_ids,
                        playlist_names,
                        download_ids,
                        current_id_str.as_deref(),
                        &mut sidebar_toggle,
                        &mut album_open_flag,
                        &mut artist_open_flag,
                        &mut outcome,
                        &mut local_outcome,
                    );
                }
                F_QUEUE => {
                    let start = self.queue_pos.map(|p| p + 1).unwrap_or(0);
                    let up_next_count = self.library.queue.len().saturating_sub(start);
                    let rem_secs: u32 = self
                        .library
                        .queue
                        .iter()
                        .skip(start)
                        .map(|t| t.duration_secs.unwrap_or(0))
                        .sum();
                    let q_subtitle = if up_next_count == 0 {
                        None
                    } else if rem_secs > 0 {
                        Some(format!(
                            "{up_next_count} up next · {} left",
                            track::format_time(rem_secs)
                        ))
                    } else {
                        Some(format!("{up_next_count} up next"))
                    };
                    let mut shuffle_upcoming_flag = false;
                    views::page_header(
                        ui,
                        "Queue",
                        q_subtitle,
                        self.sidebar_open,
                        &mut sidebar_toggle,
                        |ui| {
                            ui.add_enabled(up_next_count > 1, |ui| {
                                if ui.add(Button::new("Shuffle").small()).clicked() {
                                    shuffle_upcoming_flag = true;
                                }
                            });
                            ui.add_enabled(!self.library.queue.is_empty(), |ui| {
                                if ui.add(Button::new("Clear queue").small()).clicked() {
                                    clear_queue_flag = true;
                                }
                            });
                        },
                    );
                    if shuffle_upcoming_flag {
                        let seed = now_secs as u64 ^ (self.library.queue.len() as u64);
                        if self.library.shuffle_upcoming(start, seed) {
                            self.invalidate_bag();
                            self.save_library();
                            self.pending_toast = Some("Shuffled upcoming queue".to_string());
                        }
                    }
                    let cur_clone = self.current_track.clone();
                    if cur_clone.is_none() && self.library.queue.is_empty() {
                        ui.label("Queue is empty. Add songs from Search.");
                    } else {
                        ScrollArea::new()
                            .id("queue")
                            .insets(0.0, bottom)
                            .fade(24.0, 24.0)
                            .show(ui, |ui| {
                                // Songs before the current one stay listed, so
                                // jumping ahead never hides them.
                                let played = self.queue_pos.unwrap_or(0).min(self.library.queue.len());
                                if played > 0 {
                                    ui.caption("EARLIER IN QUEUE");
                                    ui.space(2.0);
                                    if played > 3 {
                                        let label = if self.queue_show_history {
                                            "Show fewer".to_string()
                                        } else {
                                            format!("Show all {played}")
                                        };
                                        if ui.add(Button::new(&label).small()).clicked() {
                                            self.queue_show_history = !self.queue_show_history;
                                        }
                                    }
                                    let from = if self.queue_show_history {
                                        0
                                    } else {
                                        played.saturating_sub(3)
                                    };
                                    for qi in from..played {
                                        let t = &self.library.queue[qi];
                                        let art = self.artwork.get(&t.video_id).copied();
                                        let key =
                                            crate::views::row_key(RowKind::Queue, qi, &t.video_id);
                                        ui.opacity = 0.6;
                                        let a = crate::rows::track_row(
                                            ui,
                                            t,
                                            art,
                                            None,
                                            false,
                                            fav_ids.contains(&t.video_id),
                                            download_ids.contains(&t.video_id),
                                            RowKind::Queue,
                                            playlist_names,
                                            &mut self.hover_key,
                                            key,
                                            false,
                                        );
                                        ui.opacity = 1.0;
                                        if let Some(a) = a {
                                            outcome = Some(ViewOutcome::Row(qi, a));
                                        }
                                    }
                                    ui.space(10.0);
                                }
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
                                        playlist_names,
                                        &mut self.hover_key,
                                        crate::views::row_key(
                                            RowKind::NowPlaying,
                                            0,
                                            &cur.video_id,
                                        ),
                                        false,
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
                                // Keep the keyboard-focused row in view
                                // (last frame's centers; then refill).
                                crate::views::scroll_focused_into_view(
                                    ui,
                                    "queue",
                                    &self.queue_centers,
                                    self.list_focus,
                                    bottom,
                                );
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
                                        playlist_names,
                                        &mut self.hover_key,
                                        key,
                                        self.list_focus == Some(qi),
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
                    np_outcome = self.draw_now_playing(ui, top, bottom, fav_ids, playlist_names);
                }
                F_LYRICS => {
                    // No space(top) here: the lyrics scroll viewport spans the
                    // full height under both bars (insets handle the extremes;
                    // draw_lyrics adds space(top) itself for non-scroll states).
                    self.draw_lyrics(ui, 48.0, bottom);
                }
                F_FAVORITES => {
                    let fq = self.favorites_filter.trim().to_lowercase();
                    let fav_indices: Vec<usize> = self
                        .library
                        .favorites
                        .iter()
                        .enumerate()
                        .filter(|(_, t)| {
                            fq.is_empty()
                                || t.title.to_lowercase().contains(&fq)
                                || t.artist.to_lowercase().contains(&fq)
                        })
                        .map(|(i, _)| i)
                        .collect();
                    // Keyboard focus addresses visible rows; keep the
                    // visible -> library index map for activation.
                    self.list_focus_map = fav_indices.clone();
                    let subtitle = if self.library.favorites.is_empty() {
                        None
                    } else if fq.is_empty() {
                        Some(format!("{} songs", self.library.favorites.len()))
                    } else {
                        Some(format!(
                            "{} of {} songs",
                            fav_indices.len(),
                            self.library.favorites.len()
                        ))
                    };
                    views::page_header(
                        ui,
                        "Favorites",
                        subtitle,
                        self.sidebar_open,
                        &mut sidebar_toggle,
                        |ui| {
                            if !self.library.favorites.is_empty() {
                                let r = ui.add(
                                    TextEdit::new(&mut self.favorites_filter)
                                        .hint("Filter…")
                                        .width(150.0),
                                );
                                if r.focused {
                                    self.text_focus = true;
                                }
                            }
                        },
                    );
                    if self.library.favorites.is_empty() {
                        empty_state(
                            ui,
                            "No favorites yet",
                            "Tap the heart on a song to save it here.",
                            None,
                        );
                    } else if fav_indices.is_empty() {
                        empty_state(ui, "No matches", "Try a different filter.", None);
                    } else {
                        let shown: Vec<TrackItem> = fav_indices
                            .iter()
                            .map(|&i| self.library.favorites[i].clone())
                            .collect();
                        outcome = track_list(
                            ui,
                            RowKind::Favorites,
                            &shown,
                            &self.artwork,
                            fav_ids,
                            current_id_str.as_deref(),
                            playlist_names,
                            "favorites",
                            6.0,
                            bottom,
                            &mut self.hover_key,
                            download_ids,
                            self.list_focus,
                        )
                        .map(|views::ViewOutcome::Row(i, a)| {
                            views::ViewOutcome::Row(fav_indices[i], a)
                        });
                    }
                }
                F_HISTORY => {
                    let hq = self.history_filter.trim().to_lowercase();
                    let hist_indices: Vec<usize> = self
                        .library
                        .history
                        .iter()
                        .enumerate()
                        .filter(|(_, h)| {
                            hq.is_empty()
                                || h.track.title.to_lowercase().contains(&hq)
                                || h.track.artist.to_lowercase().contains(&hq)
                        })
                        .map(|(i, _)| i)
                        .collect();
                    self.list_focus_map = hist_indices.clone();
                    views::page_header(
                        ui,
                        "History",
                        None,
                        self.sidebar_open,
                        &mut sidebar_toggle,
                        |ui| {
                            if !self.library.history.is_empty() {
                                let r = ui.add(
                                    TextEdit::new(&mut self.history_filter)
                                        .hint("Filter…")
                                        .width(140.0),
                                );
                                if r.focused {
                                    self.text_focus = true;
                                }
                            }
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
                    } else if hist_indices.is_empty() {
                        empty_state(ui, "No matches", "Try a different filter.", None);
                    } else {
                        let shown: Vec<library::HistoryEntry> = hist_indices
                            .iter()
                            .map(|&i| self.library.history[i].clone())
                            .collect();
                        outcome = views::history_list(
                            ui,
                            &shown,
                            &self.artwork,
                            fav_ids,
                            current_id_str.as_deref(),
                            playlist_names,
                            bottom,
                            now_secs,
                            &mut self.hover_key,
                            download_ids,
                            self.list_focus,
                            &mut self.focus_centers,
                        )
                        .map(|views::ViewOutcome::Row(i, a)| {
                            views::ViewOutcome::Row(hist_indices[i], a)
                        });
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
                            fav_ids,
                            current_id_str.as_deref(),
                            playlist_names,
                            "downloads",
                            6.0,
                            bottom,
                            &mut self.hover_key,
                            download_ids,
                            self.list_focus,
                        );
                    }
                }
                F_SETTINGS => {
                    self.draw_settings(ui, bottom);
                }
                F_ALBUM => {
                    outcome = self.draw_album_page(
                        ui,
                        bottom,
                        fav_ids,
                        playlist_names,
                        download_ids,
                        current_id_str.as_deref(),
                        &mut sidebar_toggle,
                        &mut album_open_flag,
                        &mut album_play_first,
                    );
                }
                F_ARTIST => {
                    outcome = self.draw_artist_page(
                        ui,
                        bottom,
                        fav_ids,
                        playlist_names,
                        download_ids,
                        current_id_str.as_deref(),
                        &mut sidebar_toggle,
                        &mut artist_open_flag,
                        &mut album_open_flag,
                    );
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
                    // The whole playlist page (header included) lives in
                    // one scroll area: the header scrolls away with the
                    // list instead of pinning the tracks to a small
                    // remainder. Insets keep rows clear of the floating
                    // bars at the extremes.
                    ScrollArea::new()
                        .id("playlist-page")
                        .insets(8.0, bottom)
                        .fade(24.0, 24.0)
                        .show(ui, |ui| {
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
                                        if ui
                                            .add(MenuItem::new("Export .m3u8").icon(Icon::Download))
                                            .clicked()
                                        {
                                            menu_chosen = Some(3);
                                        }
                                    });
                                    if let Some(choice) = menu_chosen {
                                        ui.ctx.set_popup(ell.id.with("ctx"), false);
                                        if choice == 1 {
                                            download_all_flag = true;
                                        } else if choice == 2 {
                                            remove_all_downloads_flag = true;
                                        } else if choice == 3 {
                                            export_playlist_flag = Some(pi);
                                        }
                                    }
                                });
                            });
                            ui.space(6.0);
                            // Page width, not window width: the cover belongs to
                            // the content column beside the sidebar.
                            let avail = ui.available_width();
                            let cover = (avail * 0.28).clamp(120.0, 300.0);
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
                                            let name_w =
                                                (ui.available_width() - 76.0).clamp(140.0, 300.0);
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
                                                let sresp = ui.allocate_response(
                                                    vec2(22.0, 22.0),
                                                    Sense::Hover,
                                                );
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
                                            let resp = ui.allocate_response(
                                                vec2(cover, cover),
                                                Sense::Hover,
                                            );
                                            let r = resp.rect;
                                            let mut p = ui.painter();
                                            p.fill(r, Corner::Radius(16.0), pal.surface_raised);
                                            p.icon(
                                                r.center(),
                                                cover * 0.3,
                                                Icon::Music,
                                                pal.text_tertiary,
                                            );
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
                                        let resp =
                                            ui.allocate_response(vec2(cover, cover), Sense::Hover);
                                        let r = resp.rect;
                                        let mut p = ui.painter();
                                        p.fill(r, Corner::Radius(16.0), pal.surface_raised);
                                        p.icon(
                                            r.center(),
                                            cover * 0.3,
                                            Icon::Music,
                                            pal.text_tertiary,
                                        );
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
                            // Rows drawn directly inside the page scroll (no
                            // nested scroll area); the playlist list needs no
                            // drag-reorder, only the shared row UI.
                            if self
                                .library
                                .playlists
                                .get(pi)
                                .map(|p| !p.tracks.is_empty())
                                .unwrap_or(false)
                            {
                                let focus = self.list_focus;
                                if let Some(fi) = focus {
                                    // Exact focus scroll: the rows' content-space
                                    // top is the current cursor plus the scroll
                                    // offset already applied.
                                    let row_h = crate::theme::metrics().row_h;
                                    let off = rust_glass::widgets::scroll::scroll_offset(
                                        ui,
                                        "playlist-page",
                                    );
                                    let rows_top = ui.next_pos().y + off.y;
                                    let view_h = (ui.available_height() - bottom).max(row_h);
                                    let top = rows_top + fi as f32 * row_h;
                                    let y = if top < off.y {
                                        top
                                    } else if top + row_h > off.y + view_h {
                                        top + row_h - view_h
                                    } else {
                                        off.y
                                    };
                                    if y != off.y {
                                        rust_glass::widgets::scroll::set_scroll_offset(
                                            ui,
                                            "playlist-page",
                                            vec2(off.x, y),
                                        );
                                    }
                                }
                                let n = self.library.playlists[pi].tracks.len();
                                for i in 0..n {
                                    let t = self.library.playlists[pi].tracks[i].clone();
                                    let art = self.artwork.get(&t.video_id).copied();
                                    let favored = fav_ids.contains(&t.video_id);
                                    let current =
                                        current_id_str.as_deref() == Some(t.video_id.as_str());
                                    if let Some(a) = crate::rows::track_row(
                                        ui,
                                        &t,
                                        art,
                                        Some(i + 1),
                                        current,
                                        favored,
                                        download_ids.contains(&t.video_id),
                                        RowKind::Playlist,
                                        playlist_names,
                                        &mut self.hover_key,
                                        views::row_key(RowKind::Playlist, i, &t.video_id),
                                        focus == Some(i),
                                    ) {
                                        outcome = Some(ViewOutcome::Row(i, a));
                                    }
                                }
                            } else {
                                empty_state(
                                    ui,
                                    "No songs in this playlist",
                                    "Add songs with the … menu on any song.",
                                    None,
                                );
                            }
                        });
                }
            }
            if let Some(label) = &undo_label {
                // Floats over the list, so it carries its own surface;
                // on narrow pages it shrinks instead of running off-page.
                let pal = self.palette();
                let x = (page_rect.max.x - 396.0).max(page_rect.min.x + 12.0);
                let w = 380.0_f32.min(page_rect.max.x - 12.0 - x);
                ui.in_rect(
                    "undo-bar",
                    rect(x, page_rect.max.y - bottom - 52.0, w, 40.0),
                    |ui| {
                        let r = ui.max_rect;
                        let mut p = ui.painter();
                        p.fill(r, Corner::Radius(10.0), pal.surface_raised);
                        p.stroke(r, Corner::Radius(10.0), 1.0, pal.separator);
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
            self.delete_playlist(pi, ctx.time);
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
        if let Some(pi3) = export_playlist_flag {
            if let Some(p) = self.library.playlists.get(pi3) {
                let text = p.to_m3u8();
                let safe: String = p
                    .name
                    .chars()
                    .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
                    .collect();
                let path = self.downloads_dir().join(format!("{safe}.m3u8"));
                if std::fs::write(&path, text).is_ok() {
                    self.pending_toast = Some(format!("Exported {}", path.display()));
                } else {
                    self.pending_toast = Some("Export failed".to_string());
                }
            }
        }
        if (play_playlist_flag || shuffle_playlist_flag) && self.folder >= F_PLAYLIST_BASE {
            let pi = self.folder - F_PLAYLIST_BASE;
            let len = self
                .library
                .playlists
                .get(pi)
                .map(|p| p.tracks.len())
                .unwrap_or(0);
            if len > 0 {
                // Both pills queue the whole playlist; shuffle picks a
                // random starting song and turns shuffle on.
                let start = if shuffle_playlist_flag {
                    let seed = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_nanos() as usize)
                        .unwrap_or(0);
                    seed % len
                } else {
                    0
                };
                self.play_playlist(pi, start, shuffle_playlist_flag);
            }
        }
        if album_play_first {
            if let Some(page) = self.album_page.as_ref() {
                if !page.tracks.is_empty() {
                    self.play_track_list(page.tracks.clone(), 0, false);
                }
            }
        }
        if let Some(id) = album_open_flag {
            self.open_album_page(&id);
        }
        if let Some(id) = artist_open_flag {
            self.open_artist_page(&id);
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
            self.apply_undo();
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
                F_ALBUM => RowKind::Album,
                F_ARTIST => RowKind::ArtistTop,
                _ => RowKind::Playlist,
            };
            self.apply_row_action(kind, idx, action);
        }
        if let Some(crate::views::ViewOutcome::Row(idx, action)) = local_outcome {
            self.apply_row_action(RowKind::Local, idx, action);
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
            // Scoped to the content column: a full-width fade also smears
            // over the sidebar and dims its pinned Settings row.
            let r = rect(main_x, screen.max.y - fade_h, main_w, fade_h);
            #[cfg(test)]
            {
                self.last_fade_rect = Some(r);
                self.last_side_rect = Some(side);
            }
            // Opaque at the bottom edge: text scrolling into the strip
            // under the floating player must be fully masked, not just
            // dimmed (rows still slide under the bar by design).
            p.gradient(
                r,
                Corner::Radius(0.0),
                bg_bottom.alpha(0.0),
                bg_bottom.alpha(capsule_t),
                vec2(0.0, 1.0),
            );
        }

        if capsule_t > 0.01 {
            self.draw_player_bar(ctx, player_rect, bar_fade);
        }

        // Auto-hide pill: while the bar is tucked away it leaves a slim
        // 6pt progress pill at the bottom edge (same x/width as the bar)
        // so progress stays visible; approaching the bottom edge or any
        // pointer movement reveals the full bar again.
        if self.settings.appearance.auto_hide_player
            && !immersive
            && morph_e < 0.05
            && player_t < 0.85
        {
            let alpha = ((0.85 - player_t) / 0.45).clamp(0.0, 1.0);
            if alpha > 0.01 {
                let dur = self
                    .current_track
                    .as_ref()
                    .and_then(|t| t.duration_secs)
                    .map(|s| s as f32)
                    .or_else(|| self.audio.total_duration().map(|d| d.as_secs_f32()))
                    .unwrap_or(0.0);
                let frac = if dur > 0.0 {
                    (self.seek_secs / dur).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let pill = rect(
                    player_rect.min.x,
                    screen.max.y - 18.0,
                    player_rect.width(),
                    6.0,
                );
                let layer = ctx.layer(Id::new("player-pill"), Order::Bar);
                let mut p = ctx.painter(layer, Rect::EVERYTHING);
                p.fill(pill, Corner::Radius(3.0), pal.separator.alpha(alpha));
                if frac > 0.0 {
                    p.fill(
                        rect(pill.min.x, pill.min.y, pill.width() * frac, 6.0),
                        Corner::Radius(3.0),
                        pal.accent.alpha(alpha),
                    );
                }
            }
        }

        self.handle_shortcuts(ctx);
        self.draw_sibling_picker(ctx);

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
            let interval = if self.folder == F_LYRICS { 16 } else { 120 };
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
    let (settings, settings_notice) = settings::Settings::load(&settings_path);
    if let Some(n) = &settings_notice {
        logging::log("settings", n);
    }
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
mod tests;
