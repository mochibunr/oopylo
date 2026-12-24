# ARCHITECTURE.md

STATUS: INITIALIZED (2026-12-17)

## 1. Overview

- **Name:** oopylo
- **Purpose:** Personal desktop music client for search, streaming playback, queue, playlists, lyrics, downloads, and a local library.
- **Type:** Native Rust desktop application using rust-glass (DEC-0002/0003/0005); Windows verified, Arch Linux verification pending.
- **Primary outputs / deliverables:** `target/release/oopylo.exe` (Windows, current build); `PLAN.md` (plan)
- **Current state:** Search and browse, streaming playback with recovery, smart queue, local library, downloads, synced lyrics, OS media controls, Home feed and local recommendations, and three appearance styles are implemented. Windows checks pass; Arch verification is pending the user's run.

## 2. Stack and tooling

| Area | Tool / language | Version | Where pinned or configured |
|------|-----------------|---------|----------------------------|
| Language | Rust | 1.100.1 used for Windows verification; ≥1.90 required by rust-glass 0.4.0 | `Cargo.toml` |
| UI framework | rust-glass (DEC-0002) | =0.4.0 pinned | `Cargo.toml` / `Cargo.lock` |
| Audio playback | rodio (DEC-0004, Spike B) | =0.23.0 pinned, feature `symphonia-all` | `Cargo.toml` / `Cargo.lock` |
| Provider client | innertube-rs (DEC-0004, Spike C) | =0.14.1 pinned | `Cargo.toml` / `Cargo.lock` |
| Media controls | playwire (SMTC/MPRIS, DEC-0008) | =2.2.0 pinned | `Cargo.toml` / `Cargo.lock` |
| Persistence / images | serde_json (library file), image crate (artwork decode) | serde 1, image 0.25 (png/jpeg) | `Cargo.toml` / `Cargo.lock` |
| TTML lyrics parsing | roxmltree (read-only XML tree, DEC-0027) | 0.21.3 | `Cargo.toml` / `Cargo.lock` |
| SQLite crate | not used (JSON persistence, DEC-0008) | — | — |

Windows manifest: `app.manifest` (PerMonitorV2) embedded at build time by `build.rs` via rc.exe (Windows targets only; skip on Linux).

## 3. Commands

| Purpose | Command | Run from | Last result |
|---------|---------|----------|-------------|
| Install / setup | none (cargo fetches deps on first build) | workspace root | — |
| Build | `cargo build --release --locked` | workspace root | PASS 2026-12-25 (`target/release/oopylo.exe`) |
| Run / start | `.\target\release\oopylo.exe` | workspace root | PASS 2026-12-17 (GUI launch + screenshot; search via Enter) |
| Test | `cargo test --release --locked` | workspace root | PASS 2026-12-25 (116 passed, 1 ignored; includes headless UI sweep and interaction tests) |
| Lint | `cargo clippy --release --all-targets --locked -- -D warnings` | workspace root | PASS 2026-12-25 (0 warnings) |
| Typecheck | covered by clippy + build | workspace root | PASS 2026-12-25 |
| Format | `cargo fmt --check` | workspace root | PASS 2026-12-25 |
| **THE CHECK (everything)** | `cargo fmt --check` + clippy + test + build (sequence above) | workspace root | PASS 2026-12-25 |

**Verification when no automated check exists:** n/a — automated check exists. Note the integration test needs GPU + audio device + network.

## 4. Layout map

```
oopylo/
├── AGENTS.md        # Project operating contract (copy of global AGENTS.md, 2026-12-17)
├── ARCHITECTURE.md  # This file
├── DECISIONS.md     # Append-only decision log (DEC-0001..DEC-0059)
├── PLAN.md          # Product plan, roadmap and legal notes
├── README.md        # Product overview, build/run instructions
├── Cargo.toml / Cargo.lock / build.rs / app.manifest
├── docs/            # PHASE0.md (read/reproduce record, 2026-12-18 audio + UI round), screenshots/
├── src/             # main.rs (state/chrome coordinator), playback.rs, audio.rs, stream.rs,
│                    # transport.rs, provider.rs, track.rs, library.rs, settings.rs,
│                    # settings_page.rs, theme.rs, anim.rs, logging.rs, queue.rs, rows.rs,
│                    # views.rs, sidebar.rs, player.rs, now_playing.rs, lyrics.rs, media.rs,
│                    # home.rs, ui_kit.rs, shortcuts.rs, palette.rs, studio.rs, dsp.rs,
│                    # discovery.rs (preference-based Home picks), titlebar.rs (custom
│                    # Windows chrome), player_ui.rs (shared transport + bar layout),
│                    # seek_bar.rs (Material seek bars + geometry invariants),
│                    # search_page.rs / browse_pages.rs (extracted page arms),
│                    # layout.rs (pure rect math + GPU-free layout tests),
│                    # events.rs (provider/OS-media event handling),
│                    # tests.rs (test module, moved out of main.rs), test_http.rs
└── spikes/          # Phase 0 spike proofs A-D + Arch run packet (see spikes/README.md)
```

- **Entry points:** `src/main.rs` (`fn main` -> `run(options, OopyloApp::new())`)
- **Generated / do-not-edit:**
- **Ignored / vendored:** none found

## 5. Components

Components (built; see `PLAN.md` for the wider plan):

### rust-glass UI (built Phase 1, Windows verified)
- **Responsibility:** Immediate-mode interface built in `App::update`; sidebar, views, player bar.
- **Depends on:** `rust-glass` 0.4.0 (pinned at scaffold).
- **Used by:** End user.
- **Public surface:** `OopyloApp` (`App` impl) in `src/main.rs`.
- **Key files:** `src/main.rs`, `app.manifest`, `build.rs`

### Provider adapter (built Phase 2 core)
- **Responsibility:** Search, browse, stream, artwork, Home feed, country chart, related-track, and lyrics requests behind the provider Command/Event channel. Lyrics use a keyless chain (DEC-0027/0045): LRCLIB -> LastWave Lyrics API -> AMLL TTML API -> YouTube Music by video id, word-sync first, line/plain fallback; TTML parsed by roxmltree, enhanced-LRC word tags supported.
- **Depends on:** External music service APIs; unofficial YouTube via innertube-rs (DEC-0004, anonymous ops proven on Windows; authenticated ops untested).
- **Used by:** Player, library, UI.
- **Public surface:** `provider::spawn` command/event channels consumed by `src/main.rs`.
- **Key files:** `src/provider.rs`, `src/track.rs`

### Home discovery (new 2026-12-20, DEC-0028)
- **Responsibility:** Preference-based Home picks from explicit saves (never history ranking), variant collapse (remix/cover/live), and a seeded weighted sample for variety; related-songs expansion of saved seeds.
- **Depends on:** `library::{Playlist, DownloadRecord}`, `track::{normalize_key, same_song}`, provider `Command::Related` results.
- **Used by:** `src/home.rs` (rendering), `src/main.rs` (recompute fingerprint `HomePicksKey`, exclusions, related seed requests).
- **Public surface:** `discovery::{base_title, is_variant_of, Taste, DiscoveryInput, build_feed}`.
- **Key files:** `src/discovery.rs`

### Audio engine and queue (built Phase 2 core)
- **Responsibility:** Playback state, queue/shuffle/repeat, stream re-resolution on expiry.
- **Depends on:** Provider adapters; rodio (DEC-0004, local playback + MP4 decode proven on Windows).
- **Used by:** UI.
- **Public surface:** `TransportState` and recovery helpers in `src/transport.rs`; pure queue operations in `src/queue.rs`.
- **Key files:** `src/audio.rs` (queue state lives in `src/main.rs`, in-memory)

### Local library (built Phase 3, JSON persistence)
- **Responsibility:** Persistent queue, favorites, history, playlists, downloads, volume/repeat/shuffle settings.
- **Depends on:** serde_json file in the OS data dir (`library.json`); SQLite deferred (DEC-0008).
- **Used by:** Player, UI.
- **Public surface:** `Library::load/save` + mutation helpers in `src/library.rs`; queue-index logic in `src/queue.rs`.
- **Key files:** `src/library.rs`, `src/queue.rs`

### Stream buffer + transport (new 2026-12-18, DEC-0016)
- **Responsibility:** Local-only decoder reads over a growing spool file (range map + condvar), fetcher retry/backoff/re-resolve; pure state machine for playback states, end classification, recovery budget, buffering hysteresis and resume points.
- **Depends on:** std only (`stream.rs`); provider task does the network.
- **Used by:** `audio.rs` (reader), `provider.rs` (fetcher), `playback.rs`/`main.rs` (controller).
- **Public surface:** `StreamBuffer`/`Fetcher`/`BufferReader`; `TransportState`, `classify_end`, `decide_end`, `Recovery`, `ResumePoint`.
- **Key files:** `src/stream.rs`, `src/transport.rs`

### Settings and design system (new 2026-12-18, DEC-0017)
- **Responsibility:** Versioned `settings.json` (appearance, playback, audio, lyrics, storage, system, session), the tabbed Settings page UI (5 categories over grouped cards, `SETTINGS_TABS`), design tokens, motion tokens and shared UI primitives.
- **Depends on:** serde_json; rust-glass theme/springs/card.
- **Used by:** every screen.
- **Public surface:** `settings::Settings`, `theme::{Palette, TypeRole, type_size, apply, metrics}`, `anim::Motion`, `ui_kit::{section_header, settings_card, pill_chip, art_frame}`.
- **Key files:** `src/settings.rs`, `src/settings_page.rs`, `src/theme.rs`, `src/anim.rs`, `src/ui_kit.rs`

### Home
- **Responsibility:** Artwork-first Home page with a greeting and listening stats, a region-localized YouTube Music feed with horizontal shelves and continuation, country charts, local recommendation shelves, quick-access tiles, and keyboard card focus (`home_focus`).
- **Depends on:** provider Home feed and Explore commands, `library::home_picks`, the home-picks fingerprint cache, artwork map, `ui_kit`, `views::page_header`.
- **Used by:** `src/main.rs` (`F_HOME` arm calls `self.draw_home`).
- **Public surface:** `OopyloApp::draw_home` in `src/home.rs`.
- **Key files:** `src/home.rs`

## 6. Data and control flow

Built (Windows-verified 2026-12-17): single Rust process. `App::update` renders from app state and drains provider + OS-media events each frame; a background tokio runtime (`src/provider.rs`) runs each command as its own spawned task (search, stream resolve, cache download, artwork, LRCLIB lyrics — nothing queues behind thumbnails anymore); rodio plays from a shared stream buffer that a provider fetcher fills (the decoder reads local data only) with a whole-file download fallback (controls from the UI thread); playwire publishes SMTC/MPRIS state and forwards OS media commands as events. Queue/playlists/favorites/history/settings persist to `library.json` and `settings.json` in the OS data dir (missing, unreadable, or damaged JSON tries the last good `.bak`; damaged primary files are preserved; saves use temp+rename, volume saves on drag-end); fallback downloads cap the audio cache at 512MB (oldest-first eviction). YouTube-specific types stay inside `src/provider.rs` behind our TrackItem/Event boundary (swappable source).

## 7. External dependencies and integrations

| Dependency / service | Purpose | Integration lives in | Config / env var names |
|----------------------|---------|----------------------|------------------------|
| rust-glass 0.4.0 | Decided UI framework (GPU-rendered, immediate-mode `App::update`) per [docs.rs](https://docs.rs/rust-glass/0.4.0/rust_glass/) | `src/main.rs` | `Cargo.toml` |
| innertube-rs 0.14.1 | YouTube/YouTube Music client (search, stream resolve/download) per [docs.rs](https://docs.rs/innertube-rs/0.14.1/innertube_rs/) | `src/provider.rs` | none (anonymous) |
| LastWave Lyrics API | Free, keyless word-synced lyrics (JSON with per-word starts) per [clashgram.org](https://clashgram.org/docs); User-Agent required, rate limited (DEC-0027) | `src/provider.rs` | none |
| AMLL TTML API | Free, keyless TTML word-by-word lyrics per [amll.dev HTTP API](https://amll.dev/reference/http-api/overview); 50 req/s per IP (DEC-0027) | `src/provider.rs` | none |
| LRCLIB | Free, keyless lyrics database; word sync via `lyricsfile` when present (DEC-0009/0027) | `src/provider.rs` | none |
| rodio 0.23.0 | Audio playback + Symphonia decoding per [docs.rs](https://docs.rs/rodio/0.23.0/rodio/) | `src/audio.rs` | none |
| YouTube Music (unofficial) | Search, browse, Home feed, country charts, stream URL resolution, and related tracks via innertube-rs (DEC-0004/0053/0055). | `src/provider.rs` | `SystemSettings.region` is passed to the provider session |
| Spotify Web API (optional, later) | Possible future metadata/playback adapter. Personal tier serves up to 5 users; Business tier requires a registered business + KYB verification per Spotify, 8 Dec 2026 ([post](https://developer.spotify.com/blog/2026-12-08-updates-to-spotify-for-developers)). | none yet | Client ID/secret are user-supplied at runtime in the proposal; names TBD at scaffold |

## 8. Conventions (observed, not aspirational)

- **Naming:** modules are lowercase single words (`playback`, `provider`, `stream`); types are PascalCase; the project name is lowercase `oopylo`.
- **Structure / layering rules:** none observed yet.
- **Formatting / style (and what enforces it):** rustfmt + clippy, enforced by THE CHECK (clean 2026-12-17).
- **Error handling:** functions return `Result<_, String>` for user-facing failures (audio, provider); background tasks log to `oopylo.log`; no `expect` on hardware or user data.
- **Testing / verification style:** THE CHECK in section 3; headless rust-glass integration test (click -> download -> Playing) in `src/main.rs` tests. Needs GPU + audio device + network.
- **Documentation / writing style and terminology:** This file stays factual; proposals live in `PLAN.md` and are marked proposed/unverified.
- **Commit / change-management rules:** git repo at the workspace root; commit at phase boundaries.
- **Reference examples:**
  - New plan doc: copy structure of `PLAN.md`

## 9. Sources of truth

| Fact | Defined in (single source) | Consumed by |
|------|----------------------------|-------------|
| Project status and verified facts | `ARCHITECTURE.md` (this file) | All sessions |
| Decisions | `DECISIONS.md` | All sessions |
| Build plan / proposals | `PLAN.md` | Implementation sessions |
| Constants / config defaults | `src/settings.rs` (Settings + defaults); design values in `src/theme.rs` | App |
| Types / schemas / data models | `src/track.rs` (TrackItem, LyricsData); settings schema in `src/settings.rs` | App, provider |
| Version number | `Cargo.toml` (package version) | App, packaging |
| Dependency versions | `Cargo.toml` pins + `Cargo.lock` | Builds (Windows + Arch) |
| Windows DPI awareness | `app.manifest` (embedded by `build.rs`) | Windows process startup |

## 10. Coupling map ("if you change X, also change Y")

| If you change | You must also check or change |
|---------------|-------------------------------|
| Provider adapter | Fixtures/tests for that adapter, matching/stream logic, `PLAN.md`, this file section 7 |
| Database schema | Migrations, repositories, import/export, this file |
| App state / service result shapes | rust-glass `App::update` state handling, persistence |
| rust-glass version | `Cargo.toml`/`Cargo.lock`, `PLAN.md`, new `DECISIONS.md` entry, this file sections 2/7 |
| Stack/platform decision | `PLAN.md`, new `DECISIONS.md` entry, this file sections 2/3/5 |
| Window size / DPI handling | `app.manifest`, `build.rs`, screen-points layout in `src/main.rs`; re-screenshot at each display scale |
| A settings field | `src/settings.rs` (default + sanitize), `src/settings_page.rs` (control), and the consumer that reads it; add a round-trip test |
| Folder constants (`F_*`) | Sidebar nav, page match arms, Ctrl+1..9 mapping, playlist base, tests |
| Row geometry | `theme::metrics` (density + scale) consumed by `rows.rs`, `views.rs` and queue drag math |
| Lyrics provider chain (DEC-0027) | `src/provider.rs` (`fetch_lyrics` order, `parse_ttml`, `parse_lastwave`), `Cargo.toml` (`roxmltree`), sidecar serializer/parser, tests |
| Home preferences (`HomePrefs`) | `src/settings.rs` (defaults + sanitize), `src/settings_page.rs` (Appearance > Home card), `src/home.rs` (shelf gating/counts), `src/main.rs` (`HomePicksKey` includes variety) |
| Variant/dedupe rules | `src/track.rs` (`normalize_key`, `same_song`), `src/discovery.rs` (`base_title`, `is_variant_of`), duplicate collapse in `src/main.rs` search arm |
| Transport states | `src/transport.rs` (pure), `src/playback.rs` (controller), `src/player.rs`/`now_playing.rs` (display), tests |
| Audio source kinds | `src/audio.rs`, `src/stream.rs`, `src/provider.rs`, recovery in `src/playback.rs` |
| DSP speed / playhead | `src/dsp.rs` (`DspSource` input-frame counter, `try_seek` reset), `src/audio.rs` (`position`), every time consumer (lyrics, seek line, end classification, automix) |
| Smart Queue source | `src/provider.rs` (`Command::Related` arm, `smart_from_related`, `merge_smart_queue`), `src/main.rs` (Smart Queue refill, `refresh_smart_tail` in `src/playback.rs`), tests |
| Lyrics size | `src/settings.rs` (`LyricsSizePct`, migration), `src/settings_page.rs` (slider), `src/lyrics.rs` (`line_metrics`) |
| Theme style (Liquid Glass / Calm / Material 3) | `src/settings.rs` (`UiStyle`, `is_flat`), `src/theme.rs` (`Palette::calm`/`material3`, `panel_material`, `apply`/`palette`/`backdrop`, the M3 OKLCH scheme, WCAG test), `src/settings_page.rs` (Style control), every panel call site and every `is_flat` branch (e.g. the lyrics backdrop blur) |
| Auto-skip guard (`consecutive_failures`/`failed_skip_ids`) | `src/playback.rs` (`skip_failed_track`, `reset_skip_guard`, 2 s healthy reset in `main.rs` update), all `Transport::Failed` cold-stop paths |
| Type scale / `TypeRole` | `src/theme.rs`; every screen + `src/ui_kit.rs` |
| Settings category list (`SETTINGS_TABS`) | `src/settings_page.rs`; `draw_settings` tab bar, Left/Right handling in `src/shortcuts.rs`, tests |
| Search sequence numbers (`search_seq`) | `src/main.rs` (`submit_search_impl`, response guard), `src/provider.rs` (`Search*` commands and `SearchDone`/`AlbumsDone`/`ArtistsDone`/`SearchFailed` events) |
| Home card list | `src/home.rs` (`home_focus` flat index), `src/shortcuts.rs` (arrow/Enter/Esc), `home_focus_len` in `src/main.rs` |
| `RowKind` variants | `src/rows.rs` (enum + row UI), `src/playback.rs` (`apply_row_action`, `row_kind_for_folder`, `current_list_len`), `src/main.rs` outcomes, `src/now_playing.rs`, `src/views.rs` |
| Shared transport (`player_ui.rs`: `transport_row`, `play_button`, `step_button`, `apply_seek`) | Floating bar (`player.rs`), rail player (`sidebar.rs`), Now Playing, immersive lyrics — glyph/morph/disabled rules change there only; seek surfaces keep their own capture locals and call `apply_seek` |
| Bar geometry (`player_ui` layout helpers + `home_rect` in `main.rs`) | `headless_player_geometry_invariants` + sweep screenshots; if bar metrics change, recalibrate undo/menu click coordinates in `src/tests.rs` |
| Search/browse page params (`search_page.rs`, `browse_pages.rs`) | Call sites in `main.rs` `update` (fav_ids/playlist_names/download_ids/bottom/sidebar_toggle/outcome locals) |
| Seek bar settings (`Appearance.seek_bar`) | `src/settings.rs` (defaults + `sanitized()`), `src/settings_page.rs` (Seek bar card incl. live preview), `src/seek_bar.rs` (every style reads it), and each surface's `SeekDrawCtx` (player/rail/Now Playing/lyrics use `seek_ctx`) |
| Seek renderer geometry (`seek_bar.rs`: `track_segments`, `effective_amplitude`, `effective_wavelength`, `stop_dot_x`) | Its `geometry_tests`, the strip sizes at each call site (16pt floating player, 22pt rail/Now Playing/lyrics), and the wave/shimmer painters |
| Window layout (`layout::compute_layout`) | Its invariant tests, the spring values passed from `main.rs` `update`, and `player_ui::player_bar_width/x` |
| `OopyloApp` internals used by extracted modules (`search_response_is_current`, `AlbumPage`, `ArtistPage`, page fields) | `events.rs`, `search_page.rs`, `browse_pages.rs` call sites — keep them `pub(crate)` when moving code out of `main.rs` |
| Region (`SystemSettings.region`) | `provider::spawn` (innertube `SessionOptions.location` at startup), `Command::Explore`/`home_country` shelf, `Command::HomeFeed` (GL-localized feed), Settings > Home control, sanitize + tests |
| Home feed (`provider::HomeShelf`/`HomeItem`) | `map_home_shelves` (provider), `home.rs` carousels + interactions, `events.rs` `HomeFeedDone`/`HomeFeedFailed`, art keying in `ensure_artwork`, `HomePrefs.show_ytm_feed` |
| Buffering thresholds / stall policy (`LOW_AHEAD`, `RESUME_AHEAD`, `should_switch_to_download`) | `src/transport.rs` tests, `monitor_stream` in `src/playback.rs`, `buffering_episodes` reset in `start_track` |

## 11. Invariants and hazards

**Invariants:**
- Credentials/tokens must never be stored in plaintext files, logs, or UI state (proposed design rule in `PLAN.md`; v1 runs anonymous, so none exist yet).
- Layout is in screen points (`ctx.screen` is points when winit scale is correct — manifest in section 2). Do not divide by `pixels_per_point` without re-measuring inner_size/scale (see DEC-0006).
- No public multi-user release on Spotify data without meeting the applicable Spotify tier (Personal ≤5 users; Business = registered business + KYB) — Spotify, 8 Dec 2026.
- The buffer hysteresis stands down at the end of a stream: with `remaining <= LOW_AHEAD` (or the buffer Complete) playback never pauses for buffering, because the resume threshold can never be met again and pausing would oscillate pause/resume until EOF (fixed 2026-12-21; `transport::should_pause_for_buffer`).
- The content fade under the player is scoped to the content column (`main_x..main_x+main_w`); a full-width fade rect also paints over the sidebar and dims its pinned Settings row (fixed 2026-12-22, DEC-0047).

**Hazards / fragile areas:**
- rust-glass 0.4.0 documents Windows as tested by hand on Vulkan and DirectX 12 and Linux (Vulkan) in CI (Rust 1.90+ and a Vulkan/DirectX 12/Metal GPU required) per the [0.4.0 crate page](https://docs.rs/crate/rust-glass/0.4.0); verified on Windows here (Spike A, 2026-12-17: build + headless + GUI launch); on Arch/GPU/drivers/display sessions it remains unverified pending the user's Arch run. 0.x versioning also means breaking changes between minors are possible (unverified — pin and upgrade deliberately).
- Windows DPI: pre-manifest builds cropped at startup on the 125% test display (winit scale 1.0). Manifest fixes scale (verified: inner 1375x900 @1.25, maximized screen 1536x792.8 points). Other displays/OS unverified. Note: screenshots taken from DPI-unaware processes show virtualized coordinates — make the capture process DPI-aware first.
- Library/settings JSON: missing, unreadable, or damaged primary files try the last good `.bak`; a damaged readable primary MOVES to a unique `*.corrupt-<stamp>.json` (never overwritten). Failed recovery reports a notice and falls back to defaults (DEC-0052/0059); saves keep the previous file as `.bak` and return errors surfaced in the UI. Schema changes still need deliberate migration.
- Streaming: the decoder reads only local spool data (`src/stream.rs`); network fetching runs on the provider's tokio runtime. The audio callback thread never performs network I/O (verified in rodio 0.23 source). When starved, the reader waits on a condvar in 100 ms slices while the controller pauses into Buffering.
- Stream recovery keeps the position: `ResumePoint` is captured before switching and applied once after the new source is ready; history/lyrics/queue are not touched. At most 3 attempts, then a visible Retry.
- No audio device never panics: the engine starts silent and the UI shows the error with a retry path; device loss preserves the position.
- Arch Linux is a rolling release: driver/library updates can change build and runtime behavior between spike and release. Record GPU/driver/display session (X11/Wayland) with every spike and manual-checklist result (unverified until run).
- Unofficial YouTube Music access is brittle and not endorsed by Google ([ytmusicapi docs](https://ytmusicapi.readthedocs.io/en/stable/)). Spike C (2026-12-17) found the innertube-rs YTMUSIC-client stream URL returns 403 for ranges beyond 1 MiB while the generic player URL ranges fine — resolver must use the generic URL and prefer MP4 (default WebM/Opus has no decoder in Rodio's Symphonia bundle).
- Stream URLs typically expire; playback must re-resolve instead of assuming a stored URL stays valid (proposed handling in `PLAN.md`).
- Wrong-match audio (same title, wrong version/duration) is the main quality risk of cross-source matching.

- googlevideo intermittently returns 403 on ranged requests (observed 2026-12-18 even on freshly resolved URLs). The fetcher retries with backoff and re-resolves; the controller falls back to the whole-file download path, which resumes at the captured position. Re-investigated 2026-12-21 from the app log (403 at exactly byte 1,048,576 on both streaming and download): a fresh URL served the whole file (206, 4,189,690 bytes), ANDROID_VR/IOS player clients returned 403 where the default client returned 206, and a `range=` query param is ignored by googlevideo (200, not 206). So it is a per-URL/source-side restriction (degraded player response or missing PO token), not a client choice, format choice, or reader bug; oopylo keeps auto-skip + Retry and cannot lift the restriction locally.
- Stream spool files (`<cache>/*.stream`) are counted and evicted by `enforce_cache_cap`, and stale `.stream` files from prior sessions are cleaned at provider startup.
- Settings JSON: missing, unreadable, or corrupt files try `settings.json.bak`; unknown/new fields default through serde.
- Headless UI tests need GPU + audio device + network and must isolate `library.json` and `settings.json` paths (session restore otherwise overrides the test's folder).

**Known pre-existing problems (not caused by current work):**
- none found

## 12. Environments and configuration

- Development workspace observed: Windows (`win32`), path `C:\Users\Administrator\oopylo`.
- Target platforms (DEC-0003): Windows + Arch Linux (committed Linux target; other distros best-effort, not promised). Windows: built and verified here 2026-12-17. Arch Linux: source-ready, verification pending user's run (`spikes/ARCH-RESULTS.md` + product build).
- No env files, secrets, or config found.

## 13. Glossary

| Term | Meaning |
|------|---------|
| oopylo | This project: a third-party music client. |
| rust-glass `App` | Immediate-mode UI entry point: the interface is described every `App::update` call (per docs.rs 0.4.0). |
| Screen points | `ctx.screen` coordinate space for layout (physical inner_size / scale_factor). |
| Provider adapter | Module that talks to one music source behind a common trait. |
| Stream resolution | Turning a catalog track into a playable audio stream at play time. |
| Sibling source | Alternative playable match for the same track, shown when the top match is wrong. |

## 14. Change log of this file

- 2026-12-25: Project map refreshed and JSON recovery updated (DEC-0059): Home/feed, provider, current scope, and decision-log references now match the implementation; library and settings use one backup-aware loader; missing/unreadable primaries can restore `.bak`, and first-run defaults do not replace recovered library values. Added recovery tests and stabilized the parallel audio-log test. Verified: 116 passed / 1 ignored, fmt, clippy, and release build.

- 2026-12-17: Bootstrapped from empty workspace. No code/stack exists; proposed design recorded as unverified and pointing to `PLAN.md`.
- 2026-12-17: Stack decided (DEC-0002): Rust + rust-glass 0.4.0 for UI. `PLAN.md` and this file updated; audio/network/SQLite crates remain TBD by Phase 0 spikes. Nothing scaffolded.
- 2026-12-17: Corrected Windows-support note: rust-glass 0.4.0 crate page states Windows tested by hand on Vulkan and DirectX 12. Earlier "unverified/Linux target" wording rested only on docs.rs's documentation build target. Local-machine verification remains Phase 0 Spike A.
- 2026-12-17: User section-10 answers recorded (DEC-0003): Windows + Arch Linux targets, unofficial YouTube source chosen by spike criteria, single-user scope, remaining scope = plan defaults. `PLAN.md` phases/verification/packaging updated for both OSes.
- 2026-12-17: Phase 0 Windows spikes run (DEC-0004): A PASS, B PASS local, C PASS anonymous + full MP4 decode via generic URL, D synthetic PASS. Arch runs pending user (spikes/ARCH-RESULTS.md); media keys and streaming-seek design carried to Phase 2.
- 2026-12-17: Phase 1 skeleton + Phase 2 core built (DEC-0005): product crate at root, mac-style shell, search/cache/playback working on Windows; THE CHECK defined and passing. Phase 3 (library/SQLite) not yet built.
- 2026-12-17: Corrected DPI diagnosis (DEC-0006): screen is points; manifest was the real startup fix; removed screen/ppp layout workaround (based on DPI-virtualized screenshots). Player bar height 128pt. Layout verified at initial and maximized sizes.
- 2026-12-17: UX overhaul from user review (DEC-0007): player bar default radius + 24pt padding, centered transport/full-width seek/right volume, independent Repeat/Shuffle toggles, Play+seek disabled until selection, deduped empty state, Search/Queue (Layers) labels, trailing toolbar search, neutral backdrop. Verified by screenshots at initial + maximized sizes; THE CHECK clean.
- 2026-12-17: Phase 3 core (DEC-0008): search results separated from user queue (click appends only that track; Play next inserts after current), persistent JSON library (queue reorder/remove/clear, playlists, favorites, history, settings), aligned artwork rows with highlight (no `>` marker), playwire SMTC/MPRIS media controls + keyboard shortcuts, app icon (exe + window). Verified: 4 tests pass, search screenshot shows artwork rows. Arch still pending.
- 2026-12-17: Smart queue + ordered fixes (DEC-0009): Repeat reloads source, position-tracked queue (duplicates safe), shuffle bag + heard-history Previous, corrupt-library `.bak` backup, per-command provider tasks, streaming playback with download fallback + progress + 512MB cache cap, volume save on drag-end, Enter searches from any page, Retry buttons, sidebar/player/playback/lyrics split out of main.rs, debug env renamed OOPLYLO_*, LRCLIB lyrics (Lyricsfile words -> LRC lines -> plain, offset control, 33ms repaint). Verified: 9/9 tests, search + lyrics screenshots. Arch/media-keys live still pending.
- 2026-12-17: Floating-bar scroll layout (DEC-0010): content spans full window height behind the three Panels; search results scroll under toolbar+player via insets (no status line), other views offset by space(top) with bottom inset. Verified by DPI-aware screenshots (rows under both bars; click-to-play started a track, seek advancing).
- 2026-12-17: Lyrics rebuild + early-end fallback (DEC-0011): painted wrapped lyrics (30pt current, word wipe, dots, auto-scroll with manual pause, click-line seek, ±0.1s offset buttons, blurred art backdrop), toolbar search only on Search page, range-reader UA/timeout/status checks + early-end download fallback. Verified: headless screenshots at intro and mid-line (wipe visible), 9/9 tests.
- 2026-12-17: Lyrics floating-scroll layout (DEC-0012): timed/plain lyrics scroll full-height under toolbar+player via insets(top,bottom); offset steppers moved to the toolbar trailing slot on the Lyrics page. Verified by headless screenshot (lines under both bars, no text collision).
- 2026-12-18: UX round 3 (DEC-0013): hover-only row actions, drag-reorder Up next + Now playing split, repeat off/all/one + shuffle beside transport (red-only active), icon play/pause, player favorite/lyrics/queue/mute, day-grouped History, animated collapsible sidebar, 52pt headers with per-page actions, undoable clears, scroll fades, DWM caption color. Verified: 10/10 tests incl. drag-reorder, headless queue/collapsed screenshots, clippy clean.
- 2026-12-18: UX round 4 (DEC-0014): plain hover actions (outline heart + ellipsis menu incl. right-click), manual handle drag replacing ui.reorder (outer drag interact stole inner hover/clicks), persisted hover_key, queue dedupe + toasts, undoable single removes, full-screen Now Playing page, recent-search suggestions popup, Ctrl+F/L/Q/N + Ctrl+1-6 + Esc, lyrics full-window backdrop (Background order) + bar scrims + jump-pill overlay + distance scaling, History clock glyph + timestamps, narrow-width glyph transport/sidebar scroll/search width. Folder indices renumbered: NowPlaying=1, playlists base=6. Verified: 11/11 tests incl. headless ellipsis Remove/Undo, GUI screenshots (rows/menu/Now Playing/lyrics/suggestions/narrow/history), clippy clean.
- 2026-12-18: UX round 5 (DEC-0015): toolbar removed (in-flow page headers 26px title/11px subtitle, playlist big-cover header with soft Play/Shuffle/Delete pills), sidebar search field at top + 20%-width 8px-margin floating panel with 28px rows and tiny playlist art, centered 70% capsule player (icon transport, hover-only volume slider, custom 2px seek line), 44px plain rows (number-or-art, 13/11px type, hairline dividers, ellipsis-only hover with favorites in menu), theme sizes 26/13/11. Verified: 11/11 tests (coordinates recalibrated), GUI screenshots (init/search/hover/volume-hover/queue/playlist-empty header/lyrics corner/narrow), clippy clean.
- 2026-12-18: Audio pipeline rework (DEC-0016): provider-owned stream fetcher into a shared spool buffer; decoder reads local data only (no network on the audio callback thread, verified in rodio source); transport state machine, 2 s end classification, 3-attempt recovery with backoff, resume-never-restart, buffering hysteresis, no device panics. Harness with a local range HTTP server (latency/403/truncation/drop/416) proves the old inline read blocks and the new one does not; docs in PHASE0.md. Verified: 41/41 tests, clippy -D warnings clean.
- 2026-12-18: Design system + settings (DEC-0017): theme.rs tokens/palettes, anim.rs motion tokens, versioned settings.json with migration/backup, Settings page (appearance/playback/audio/lyrics/storage/shortcuts/system/about/reset), native title bar follows the theme. Verified by headless sweep screenshots (every page, light + dark, 900x560).
- 2026-12-18: UX round 6 (DEC-0018): two-row capsule player (time labels, hover time preview, thumb, prominent morphing play, repeat-one badge, volume popover, sleep timer, buffering labels), sidebar rail under 760pt with clear button, sliding selection and pinned Settings, favorite slot + single menu in rows, duplicate collapse in search/queue, theme-aware lyrics with margins, content fade under the capsule. Verified by headless sweep and 41/41 tests.
- 2026-12-18: Docs/icon tidy: PHASE0.md moved to docs/PHASE0.md (content unchanged; DEC-0016's reference is historical); new squircle app icon (app-icon.png 256px + app.ico 16–256) replaces the old icon in README and the exe (via build.rs/rc.exe); README rewritten with screenshots (docs/screenshots/); release workflow added at .github/workflows/release.yml.
- 2026-12-18: Compact rail morph + lyrics perf (DEC-0019): RAIL_W=72 single constant; rows 28→40pt and icons 15→20pt as openness 1→0, icons slide to center; lyrics wrap cache (16pt-quantized width) + offscreen culling. Verified: 43/43 tests, clippy clean, sweep screenshots.
- 2026-12-18: Codebase-scan fixes (DEC-0020): downloaded sidecar lyrics load before the file-play early return and the stale-lyrics shortcut is gone; immersive queue drawer gated to immersive wide layout and reset on exit; wrap-cache key includes font scale; Ended seeking centralized in seek_ended (seek_by/prev/lyrics/player/now-playing); seek_dragging set by immersive transport; Now Playing drag-reorder gate includes F_NOWPLAYING; sidebar highlight sized from the selected row and painted on pinned Settings; buffer-ahead conversion 256KiB/s with RESUME_AHEAD floor (setting now effective); ReconnectStarted from Paused keeps paused intent; recovery backoff honored via recovery_due/flush_recovery_retry; search-field reserve continuous at the fade threshold; home_picks/artwork/devices/lyrics-data per-frame costs cut (fingerprint cache, id collection, per-visit device cache, Rc<LyricsData>); dead fields (lyrics_last_offset, buffering_paused, settings_dirty, url_generation, Playlist.id, DownloadRecord.downloaded_at) removed; log rotation mid-session; media publish signature includes capabilities; fetcher-open failure signals the buffer; artwork failures retryable; F key respects text focus. Verified: 43/43 tests, clippy -D warnings clean, release build, sweep screenshots (Settings highlight visible).
- 2026-12-18: MIT license (LICENSE, code only) + vertical rail player (DEC-0021): settled compact rail reserves a 244pt bottom zone with a stacked player (art/title/seek/times/play/prev/next/shuffle/repeat, tooltips on all); capsule crossfades out via capsule_t tied to rail openness. Verified: 43/43 tests incl. sweep rail-player screenshot + compact_player assertion, clippy clean, release build.
- 2026-12-19: Prior commits `31cd536` (cached-file fast start, URL cache, next-track prefetch, 192 KiB pre-buffer, 512px hero artwork, capsule→rail morph), `cf2b818` (adaptive accent, automix, smart queue, density rework, `h:mm:ss` labels), `4e4f37c` (dropped "personal use only" wording). Phase 1–4 upgrades: `.stream` spool files counted/evicted by cache cap and cleaned at startup; local-time History grouping/timestamps; theme-aware sidebar toggle contrast; pure-Rust `dsp.rs` (10-band ISO octave biquad EQ + presets + adaptive RMS loudness normalization + soft limiter) wired via lock-free atomics; dual-deck equal-power overlapping crossfade in `audio.rs`; `Ctrl+K` Command Palette (`palette.rs`); inline Favorites/History filter bar; extracted `shortcuts.rs` from `main.rs`.
- 2026-12-19: Tier A1 album/artist browse live-verified (`headless_album_artist_browse`, real provider+network; screenshots inspected): search category chips, album/artist pages, Esc back. Fixes: `Event::Failed` clears browse-page loading; stale AlbumLoaded/ArtistLoaded ignored by browse_id; chip-click resubmit not swallowed by in-flight loading; `track_by_id`/`ensure_artwork` cover browse-page tracks; row title offset derives from `metrics.art` (+10 gap, was fixed +46 overlapping art). M3U roundtrip unit test added (live UI roundtrip still unverified). 54/54 tests, clippy clean, release build.
- 2026-12-19: Tier A4 sibling override (DEC-0022): persisted `overrides` in library.json, provider-side effective source id (stream, URL cache, spool, downloads), "Other versions" modal from the row menu, reset. 56/56 tests (incl. `headless_m3u8_export_import_roundtrip` added by a concurrent session), clippy clean, release build.
- 2026-12-19: Tier B1 keyboard list navigation (DEC-0023): arrows focus/move a row on the main lists with an accent focus ring and auto-scroll into view, Home/End, Enter plays, Esc leaves; Ctrl+arrows keep volume. `headless_keyboard_list_navigation` with a ring screenshot. 57/57 tests, clippy clean, release build.
- 2026-12-19: Tier B wrap-up: B2 mini player cut (DEC-0024), B3 verified already covered (cache size + clear cache + adaptive accent), B4 browse-page error state with Retry, B5 measured WCAG contrast test with retuned accent presets and luminance-aware on_accent (DEC-0025). 58/58 tests, clippy clean, release build.
- 2026-12-21: Optional yt-dlp fallback (DEC-0036): detected on PATH at startup; used when innertube resolve fails or a 401/403/410 hits the stream, with `140/bestaudio[ext=m4a]`, 25 s timeout and no console window. Settings > System shows whether it is installed. Test `yt_dlp_output_parsing`.
- 2026-12-20: Artwork quality/coverage: thumbnails are fetched at 192 px (was 96) and the CDN URL is rewritten to that size (`thumbnail_at`, hero 544) before download, so Home cards are no longer upscaled blur; `ensure_artwork` now also covers Home tracks/shelves/related batches, local matches, downloads and the sibling-picker cache (related tracks had no covers at all). Test `thumbnail_urls_are_upscaled_safely`.
- 2026-12-20: Queue behavior (DEC-0035): playlist row click and the Play/Shuffle pills call `play_playlist` (queue = the playlist, position = start); Smart Queue refills at <= 5 remaining with up to 20 additions; `merge_related` leads with the seed artist's song before rotating. Test `playing_from_a_playlist_queues_only_the_playlist`.
- 2026-12-20: Replay freshness (DEC-0034): `smart_queue_for_id` clears on every playback start, `Command::Related` carries a monotonic round, and `merge_related` rotates by it - replaying a song adds a different set instead of the same one.
- 2026-12-20: Related data quality (DEC-0033): `Command::Related` now searches both the artist's own catalog and "<artist> radio" and `merge_related` interleaves them; Home adds a cross-batch artist-presence popularity term; smart-queue additions rotate the batch. Tests `merge_related_interleaves_and_dedupes`, `cross_batch_artists_gain_presence`.
- 2026-12-20: Queue pick anchoring (DEC-0032): explicit picks clear `stack_cursor` and the stale shuffle bag, so Next follows the queue from the picked row instead of resuming an older heard-history walk. Regression test `picking_a_queue_row_keeps_the_queue_and_continues_it`.
- 2026-12-20: Home feed rebuilt (DEC-0031, supersedes the `preference_picks` mechanics of DEC-0028/0030): taste from all saved/played signals with recency-decayed history; played tracks excluded unless saved; related batches for the top 4 taste artists; "Because you like <artist>" shelves (max 2); variant + one-per-artist collapse; seeded jitter scaled by Discovery. Unit tests: variants, one-per-artist, played-not-echoed, because-shelf, seed ranking, determinism.
- 2026-12-20: Home diversity fix (DEC-0030): one card per artist in `preference_picks`, artist taste capped at 3.0, related seeds from favorites -> downloads -> playlists -> queue (one per artist), top 8 related results kept per seed. Reason: a queue full of one act filled the Made For You shelf.
- 2026-12-20: User-ordered lyrics sources (DEC-0029): `LyricsSettings.providers` + Settings > Lyrics > Sources (up/down/remove/add); order is carried by `Command::Lyrics`/`Command::DownloadTrack` into `fetch_lyrics`. Stream stall watchdog: Reconnecting/Buffering with no audio-position progress for 15 s now enters `skip_failed_track` (previously the UI could show "Reconnecting…" forever because the controller had no timeout on those states).
- 2026-12-20: Word-sync lyrics chain (DEC-0027): LRCLIB -> LastWave (`clashgram.org/v1/lyrics`, verified live to return per-word starts) -> AMLL TTML API (`api.amll.dev`, search + get, verified live); `roxmltree` 0.21.3 parses TTML; enhanced-LRC word tags parse and round-trip through `.lrc` sidecars. Unit tests: `parse_ttml_words_spaces_and_roles`, `parse_lastwave_word_json`, extended `lyrics_serialize_roundtrip`.
- 2026-12-20: Preference-based Home (DEC-0028): new `src/discovery.rs` (taste from saves only, history only excludes the last 10 plays, variant collapse by base title, seeded weighted sampling, related-songs expansion of at most 3 favorite seeds); `library::home_picks` and its test removed; `HomePrefs` settings (shelf toggles, cards per shelf, discovery slider) in Settings > Appearance > Home; Reshuffle button; history-based Jump Back In shelf removed per user.
- 2026-12-20: Reliability, live search, Home and Settings overhaul: (1) auto-skip cold-stop paths routed through `skip_failed_track` (provider send errors in `start_track`/`begin_stream_fallback`/`flush_recovery_retry`); the skip guard now resets only after ≥2 s of healthy playback (or a manual play/Retry via `reset_skip_guard`), so a track that loads then dies immediately still counts; decode failure of a cached file retries one fresh download; `skip_failed_track_*` tests. (2) Search responses carry `seq`; stale `SearchDone`/`AlbumsDone`/`ArtistsDone`/`SearchFailed` are dropped (`search_response_is_current`), and instant local matches (`Library::local_matches`, RowKind::Local) show on every keystroke while remote results load. (3) `ui_kit.rs` now compiles: `settings_card` uses framework `Ui::card` (the old painted fill washed over content), `pill_chip` uses widget tint, `art_frame` fixed to the rust-glass `Painter::image(rect, corner, image, uv, tint)` signature; `TypeRole` gains SectionTitle/CardTitle/CardSubtitle/Overline; literal text sizes replaced with `theme::TYPE_*`; `seek_line` takes the palette; ASCII `...` status strings use `…`. (4) `home.rs` wired into `main.rs` (it was an undeclared orphan): greeting, quick tiles, shelves, 2-col focus ring with arrow/Enter/Esc (`home_focus`); `F_HOME` arm replaced by `draw_home`. (5) Settings rebuilt as 5 category tabs (`SETTINGS_TABS`) over `ui_kit::settings_card` groups; Left/Right switch tabs. Queue and Now Playing Up next rows join keyboard navigation (DEC-0026). Verified: 63/63 tests, clippy -D warnings clean, fmt check clean, release build; sweep screenshots inspected (Home light/dark/wide + focus ring, all 5 Settings tabs, wide Settings, live search with local matches, Queue focus ring).
- 2026-12-21: Custom Windows chrome + UI/UX defects (DEC-0037/0038): `src/titlebar.rs` draws a 34pt caption bar (wordmark, minimize/maximize/restore/close) on an undecorated window (drag via WM_NCLBUTTONDOWN/HTCAPTION keeps aero snap; Linux keeps native decorations and headless keeps its exact layout); lyrics font size is a slider; the row heart is only allocated while visible (it used to be an invisible click target); Settings accent swatches read the one accent source (3 of 7 were stale hardcoded hexes); Settings cache-size and log-tail reads are cached at 1 Hz instead of every frame; `M` opens the focused row's menu; Now Playing focus is clamped to drawn Up next rows; History/Home focus scrolls into view; rail playlist rows match nav rows; the sleep badge drops the unsupported emoji; Now Playing hides the volume slider on narrow widths. "UI scale" is relabeled "Layout scale" (it scales layout, not the fixed type scale). Verified: 79/79 tests, clippy -D warnings clean, fmt clean, release build.
- 2026-12-21: Continuous lyrics size, speed-proof playhead, real radio queue (DEC-0039/0040/0041): `LyricsSizePct` (1-100%, old enum names migrate, 100% = old XL); `DspSource` counts input frames into a shared atomic so `AudioEngine::position` is source time at any Audio Studio speed (lyrics/seek/end detection stay synced); `Command::Related` uses the YT Music watch-next panel (`get_up_next`) with the old search merge as fallback. Verified: 81/81 tests, clippy -D warnings clean, fmt clean, release build.
- 2026-12-21: Smart Queue overhaul + reconnect bound (DEC-0042): per-seed served memory (a replay gets disjoint tracks), radio drift when the pool runs low, seeded taste-weighted draws (`Taste::top` travels with `Command::Related`). Fetcher: a ranged request answered with 200 is rejected instead of written at the wrong offset, and reconnect cycles are bounded (8) independently of byte progress so the UI cannot sit in "Reconnecting…" while trickles reset the failure count. Verified: 83/83 tests, clippy -D warnings clean, fmt clean, release build.
- 2026-12-21: Smart Queue source corrected after a live probe (DEC-0043 supersedes DEC-0041): `get_up_next` is broken live (automix errors; plain panel holds only the seed), so `Command::Related` now uses `get_related` (28 real tracks for the probed seed) with the search merge as fallback; the unplayed Smart Queue tail is dropped on a new explicit pick and near-duplicates are rejected against the whole queue. Verified: live probe output, 83/83 tests (1 ignored live probe), clippy -D warnings clean, fmt clean, release build.
- 2026-12-21: Smart Queue now pages the real automix radio (DEC-0044 supersedes DEC-0043): `/next` with the `RDAMVM<id>` playlist through innertube's public session, continuation + queue playlist id stored per seed (`UpNextPage`, `fetch_up_next_page`), related list kept as fallback. Live probe: page 1 = 50 tracks, page 2 = 49 tracks, 0 overlap. Verified: 84/84 tests (1 ignored live probe), clippy -D warnings clean, fmt clean, release build.
- 2026-12-21: YouTube Music lyrics source (DEC-0045): `LyricsProvider::YtMusic` via innertube `get_lyrics(video_id)` (text-only, embedded LRC parsed), ranked last in the chain. Echo's dux-go providers (BetterLyrics, Unison, LyricsPlus, KuGou) are Go-only and not ported. Word engine reviewed against Echo's (`Line{At,Words[]}` + binary search + emphasis): oopylo already interpolates start..end per word, so it was kept. Live probe: YTM returned 2,258 chars of plain text for the seed. Verified: 84/84 tests (1 ignored live probe), clippy -D warnings clean, fmt clean, release build.
- 2026-12-21: Calm theme style (DEC-0046): `Appearance.style` (Liquid Glass default / Calm) in Settings > Appearance; Calm applies the CALMDESIGN.md palette (warm neutrals, sage accent), a flat backdrop, forced reduced transparency, flat opaque panel materials AND flat framework materials (menus, tooltips, toasts, sliders, lens/blob), no lyrics blur, and hides the accent pickers. The calm palette joins the WCAG contrast test. Verified: 84/84 tests (one unrelated headless test flaked once, then passed twice), clippy -D warnings clean, fmt clean, release build.
- 2026-12-22: Floating-player Phase 1 fixes (DEC-0047): content fade scoped to the content column (no longer dims the sidebar Settings row); bar height animates 84pt -> 112pt while Retry shows (`show_retry`/`retry_failed_track` shared helpers in `playback.rs`); equal-wing transport so Play is dead-center, sleep badge width reserved (84pt) with a 1s repaint while counting; seek hover tooltip floats above the strip; rail prev/next guarded + dimmed like the bar, rail Retry replaces the shuffle/repeat row on failure, pinned Settings row gains 6pt bottom padding; artwork radius uses `theme::concentric`, player title/artist fit by measured width. Phases 2-4 (single-row redesign, shared transport extraction/council wiring, `main.rs` split, Arch run) deferred at that point. Verified: 84 passed / 1 ignored, clippy -D warnings clean, fmt clean, release build; sweep screenshots show centered Play at 900x560 and 1400x800 and an unfogged Settings row.
- 2026-12-23: Player bar follows the reference (DEC-0058): full content-column width, two rows - a rounded track chip (artwork + fitted title/artist, opens Now Playing), dead-center transport with a 40pt play button, right action cluster, then elapsed | 22pt seek strip | total. Height 86pt (114 on Retry); top-edge scrub removed; `bar_transport_w` synced to the drawn sizes (the play-center test caught an 11pt drift). Verified: 109 passed / 1 ignored, clippy -D warnings clean, release build; screenshots at 900x560 and 1400x800 inspected.
- 2026-12-22: M3 shape rules in place (DEC-0057): Material 3 selection indicators in the sidebar are full pills (circles in the rail), driven by a `material` flag on `Palette`; no framework swap happens per theme (the shell is rust-glass, and `gpui-material` is not available). Verified: probe screenshot inspected, 109 passed / 1 ignored, clippy clean, release build.
- 2026-12-22: Material 3 style (DEC-0056): `UiStyle::Material3` joins Liquid Glass and Calm. `theme.rs` ports EchoMusic's OKLCH tonal-palette scheme (f64 OKLab math, tonal-spot recipe, standard M3 role tones) into `Palette::material3(dark, seed)`; the accent preset (or adaptive artwork color) is the seed, the primary tone becomes the UI accent, surfaces are flat tonal containers with state-layer hovers, and framework materials flatten like Calm (`UiStyle::is_flat` replaces the `== Calm` checks, including the lyrics backdrop blur). Selection tints stay translucent (the sliding nav highlight paints after its rows). Settings > Appearance offers the three styles and keeps the accent/seed pickers for M3. Verified: WCAG contrast test passes for every accent seed in both themes, probe screenshots (Home/Queue/Settings light+dark) inspected, 109 passed / 1 ignored, clippy -D warnings clean, release build.
- 2026-12-22: Home follows Echo's Home (DEC-0055): the YouTube Music Home feed (`get_home` / `get_home_continuation`, region-localized by the session) renders as horizontal carousel shelves of mixed cards (tracks play; albums/artists open their pages; remote playlists toast), with Show more continuation, loading/error+Retry states and card artwork keyed by art key; local shelves stay below, toggle in Settings > Home. Verified live: 2 shelves returned ("Rain + Feels", "Song mixes"), screenshot inspected; probe removed. 109 passed / 1 ignored, clippy clean.
- 2026-12-22: Performance pass (DEC-0054): release profile gains fat LTO + one codegen unit; `ensure_artwork` and the favorite/playlist/download id snapshots are fingerprint-gated (no per-frame O(library) clones); `row_key` hashes without allocating; `local_matches` scans case-insensitively without per-track Strings; an 8-entry search result cache and a 160 ms debounce make re-queries instant. Measured via a temporary probe (removed): local_matches 2.4x, row_key 1.4x. Verified: 109 passed / 1 ignored (one network-dependent headless test flaked once, passed on rerun), clippy -D warnings clean, release build.
- 2026-12-22: Slow-stream hand-over, country Home, width clamps (DEC-0053): after the second mid-song stall in a track, playback switches once to the whole-file download at the captured position (`should_switch_to_download`, `buffering_episodes`) and `RESUME_AHEAD` rises to 768KiB so each resume starts with a cushion; the innertube session is created with `SessionOptions.location` from `SystemSettings.region` (2-letter, sanitized, from the OS locale or "US"), following Echo's `GL` approach, and Home gains a "Popular in <region>" charts shelf (`Command::Explore` -> explore top songs, toggle in Settings > Home, shown even with an empty library); lyrics artwork and the player scrub rect are clamped inside their columns. Verified: 109 passed / 1 ignored, live probe showed 20 chart tracks and the rendered shelf (probe removed after verification), clippy -D warnings clean, release build.
- 2026-12-22: Brief fixes + automation (DEC-0052): (1) Data safety: damaged `library.json`/`settings.json` now move to unique `*.corrupt-<stamp>.json` files (the old `.bak` copy was clobbered by the next save), `.bak` is tried before defaults, load notices and save errors surface (status line + log); playlist deletion is undoable (whole playlist at its index). (2) Behavior: Next stays enabled under repeat-all and wraps; the trimmed player's hidden controls live in the ellipsis menu (`player_ui::bar_controls`/`overflow_items`, tested as a partition); Enter searches only with the search field focused; Esc steps back through a capped navigation stack instead of jumping to Search; Favorites and History keep separate filters. (3) Layout: rect math extracted to `layout.rs` (`compute_layout`) with GPU-free invariant tests; sidebar spacing made explicit so the pinned Settings row cannot spill; the Undo bar has a surface and shrinks on narrow pages; the content fade is opaque at the bottom edge; the playlist page (header included) scrolls as one area with a page-width cover; row/sidebar/rail truncation is measured (`rows::fit_text`, CJK test). Env var corrected to `OOPYLO_DEBUG_LAYOUT` (history entries keep the old spelling). Lyrics per-line blur bands removed (distance is opacity) and lyrics timestamps lifted to secondary. Label wording left for owner approval. (4) `main.rs` split further: `layout.rs` + `events.rs` (3,214 lines now). (5) CI: release workflow gates on `cargo fmt --check`, clippy `-D warnings --locked`, and `cargo test --release --locked -- --skip headless_`. Screenshot regression on a Linux runner is a documented spike, not run here. Verified: 105 passed / 1 ignored, clippy -D warnings clean, fmt clean, release build.
- 2026-12-22: Missing artwork + lyrics-page defects (DEC-0051): the provider now falls back to `i.ytimg.com/vi/<id>/hqdefault.jpg` when a track carries no thumbnail URL (radio/related items), so rows, the floating player and hero art always load; the player subtitle keeps elapsed/total in a separate right-aligned label; the top-edge scrub tooltip floats above the bar; the inactive seek track is visibly toned. Verified: 99 passed / 1 ignored (incl. `headless_lyrics_art_fallback_and_scrub_tooltip`), clippy -D warnings clean, release build; repro screenshot shows real art + backdrop.
- 2026-12-22: Material seek bars (DEC-0050): `src/seek_bar.rs` replaces `rows::seek_line` as the one renderer for every seek surface (floating player top-edge scrub, rail, Now Playing, immersive lyrics, Settings preview). `SeekBarSettings` under `Appearance` (style Classic/M3/M3Wavy/M3Expressive/M3Dotted, thumb Pill/Circle/Hidden, amplitude, wavelength, speed, thickness, thumb gap, stop dot, flatten-when-paused/while-dragging, buffering animation; sanitized on load, serde-defaulted for old files). Waves are sampled `line()` segments (no polyline in rust-glass 0.4.0), phase accumulates per widget id, amplitude springs and is clamped to the strip, and only animating waves/shimmer request repaints. Settings > Appearance > Seek bar card has a live draggable preview with Playing/Paused/Buffering toggle, style descriptions, conditional controls, presets and reset. Floating-player scrub inset to start after the artwork (16pt strip) so nothing clips. Verified: 98 passed / 1 ignored (incl. geometry invariants + seek-style screenshots), clippy -D warnings clean, fmt clean, release build.
- 2026-12-22: Phases 2-4 executed (DEC-0048, DEC-0049): bar redesigned to a centered ≤860pt, 62pt single row (90pt on Retry) with 44pt concentric artwork, dead-center transport overlay (`player_ui::transport_row`), top-edge 14pt scrub (`seek_line` height/tooltip params), elapsed/total in the subtitle; shared transport consumed by bar/rail/Now Playing/immersive lyrics; Settings > Appearance auto-hide (progress pill) + idle-fade toggles (default off); `.council` taste populated + window title set (ocouncil binary absent — scenario steps stay `shot:`-only, documented in run.json); `headless_player_geometry_invariants` added. `main.rs` split: tests -> `src/tests.rs`, Search arm -> `src/search_page.rs`, Album/Artist arms -> `src/browse_pages.rs` (4,650 -> ~3,530 lines); `headless_row_menu_browse_and_sibling` covers Open album/artist + Other versions modal click (M3U roundtrip already covered). Arch verification still pending the user's Arch run. Verified: 91 passed / 1 ignored, clippy -D warnings clean, fmt clean, release build; sweep screenshots inspected (bar at 900x560 + 1400x800, Now Playing, immersive lyrics, rail, menu, sibling modal).
