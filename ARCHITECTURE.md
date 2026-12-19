# ARCHITECTURE.md

STATUS: INITIALIZED (2026-12-17)

## 1. Overview

- **Name:** oopylo
- **Purpose:** Third-party music client (planned). Intended first use is personal desktop listening on Windows and Arch Linux: search, playback, queue, playlists, and a local library.
- **Type:** Desktop application (Rust + rust-glass decided in DEC-0002; targets/source/audience in DEC-0003; Phase 1/2 built on Windows, DEC-0005)
- **Primary outputs / deliverables:** `target/release/oopylo.exe` (Windows, current build); `PLAN.md` (plan)
- **Current state:** Phases 1–3 core + lyrics + settings built on Windows (2026-12-18). Searchable/playable app with persistent smart queue, playlists/favorites/history/downloads, artwork rows, LRCLIB lyrics, OS media controls, a Settings page, and a buffered audio pipeline with resume-on-recovery. Arch verification pending user run.

## 2. Stack and tooling

| Area | Tool / language | Version | Where pinned or configured |
|------|-----------------|---------|----------------------------|
| Language | Rust | 1.100.1 used for Windows verification; ≥1.90 required by rust-glass 0.4.0 | `Cargo.toml` |
| UI framework | rust-glass (DEC-0002) | =0.4.0 pinned | `Cargo.toml` / `Cargo.lock` |
| Audio playback | rodio (DEC-0004, Spike B) | =0.23.0 pinned, feature `symphonia-all` | `Cargo.toml` / `Cargo.lock` |
| Provider client | innertube-rs (DEC-0004, Spike C) | =0.14.1 pinned | `Cargo.toml` / `Cargo.lock` |
| Media controls | playwire (SMTC/MPRIS, DEC-0008) | =2.2.0 pinned | `Cargo.toml` / `Cargo.lock` |
| Persistence / images | serde_json (library file), image crate (artwork decode) | serde 1, image 0.25 (png/jpeg) | `Cargo.toml` / `Cargo.lock` |
| SQLite crate | not used (JSON persistence, DEC-0008) | — | — |

Windows manifest: `app.manifest` (PerMonitorV2) embedded at build time by `build.rs` via rc.exe (Windows targets only; skip on Linux).

## 3. Commands

| Purpose | Command | Run from | Last result |
|---------|---------|----------|-------------|
| Install / setup | none (cargo fetches deps on first build) | workspace root | — |
| Build | `cargo build --release` | workspace root | PASS 2026-12-17 (`target/release/oopylo.exe`) |
| Run / start | `.\target\release\oopylo.exe` | workspace root | PASS 2026-12-17 (GUI launch + screenshot; search via Enter) |
| Test | `cargo test --release` | workspace root | PASS 2026-12-18 (43 tests: unit + harness + headless UI sweep) |
| Lint | `cargo clippy --release --all-targets` | workspace root | PASS 2026-12-17 (0 warnings) |
| Typecheck | covered by clippy + build | workspace root | PASS 2026-12-17 |
| Format | `cargo fmt` | workspace root | PASS 2026-12-17 |
| **THE CHECK (everything)** | `cargo fmt` + clippy + test + build (sequence above) | workspace root | PASS 2026-12-17 |

**Verification when no automated check exists:** n/a — automated check exists. Note the integration test needs GPU + audio device + network.

## 4. Layout map

```
oopylo/
├── AGENTS.md        # Project operating contract (copy of global AGENTS.md, 2026-12-17)
├── ARCHITECTURE.md  # This file
├── DECISIONS.md     # Append-only decision log (DEC-0001..DEC-0021)
├── PLAN.md          # Draft build plan for oopylo (Phase 1/2 built on Windows; Phase 3 pending)
├── README.md        # Product overview, build/run instructions
├── Cargo.toml / Cargo.lock / build.rs / app.manifest
├── docs/            # PHASE0.md (read/reproduce record, 2026-12-18 audio + UI round), screenshots/
├── src/             # main.rs (state/chrome coordinator), playback.rs, audio.rs, stream.rs,
│                    # transport.rs, provider.rs, track.rs, library.rs, settings.rs,
│                    # settings_page.rs, theme.rs, anim.rs, logging.rs, queue.rs, rows.rs,
│                    # views.rs, sidebar.rs, player.rs, now_playing.rs, lyrics.rs, media.rs,
│                    # test_http.rs (test-only harness server)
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

### Provider adapters (built Phase 2 core)
- **Responsibility:** Search/browse/playlist/lyrics/stream data behind one trait, per music source.
- **Depends on:** External music service APIs; unofficial YouTube via innertube-rs (DEC-0004, anonymous ops proven on Windows; authenticated ops untested).
- **Used by:** Player, library, UI.
- **Public surface:** `provider::spawn` command/event channels consumed by `src/main.rs`.
- **Key files:** `src/provider.rs`, `src/track.rs`

### Audio engine and queue (built Phase 2 core)
- **Responsibility:** Playback state, queue/shuffle/repeat, stream re-resolution on expiry.
- **Depends on:** Provider adapters; rodio (DEC-0004, local playback + MP4 decode proven on Windows).
- **Used by:** UI.
- **Public surface:** Proposed player state machine in `PLAN.md`.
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
- **Responsibility:** Versioned `settings.json` (appearance, playback, audio, lyrics, storage, system, session), the Settings page UI, design tokens and motion tokens.
- **Depends on:** serde_json; rust-glass theme/springs.
- **Used by:** every screen.
- **Public surface:** `settings::Settings`, `theme::{Palette, apply, metrics}`, `anim::Motion`.
- **Key files:** `src/settings.rs`, `src/settings_page.rs`, `src/theme.rs`, `src/anim.rs`

## 6. Data and control flow

Built (Windows-verified 2026-12-17): single Rust process. `App::update` renders from app state and drains provider + OS-media events each frame; a background tokio runtime (`src/provider.rs`) runs each command as its own spawned task (search, stream resolve, cache download, artwork, LRCLIB lyrics — nothing queues behind thumbnails anymore); rodio plays from a shared stream buffer that a provider fetcher fills (the decoder reads local data only) with a whole-file download fallback (controls from the UI thread); playwire publishes SMTC/MPRIS state and forwards OS media commands as events. Queue/playlists/favorites/history/settings persist to `library.json` in the OS data dir (corrupt-load backs up to `.bak`; saves are atomic temp+rename, volume saves on drag-end); fallback downloads cap the audio cache at 512MB (oldest-first eviction). YouTube-specific types stay inside `src/provider.rs` behind our TrackItem/Event boundary (swappable source).

## 7. External dependencies and integrations

| Dependency / service | Purpose | Integration lives in | Config / env var names |
|----------------------|---------|----------------------|------------------------|
| rust-glass 0.4.0 | Decided UI framework (GPU-rendered, immediate-mode `App::update`) per [docs.rs](https://docs.rs/rust-glass/0.4.0/rust_glass/) | `src/main.rs` | `Cargo.toml` |
| innertube-rs 0.14.1 | YouTube/YouTube Music client (search, stream resolve/download) per [docs.rs](https://docs.rs/innertube-rs/0.14.1/innertube_rs/) | `src/provider.rs` | none (anonymous) |
| rodio 0.23.0 | Audio playback + Symphonia decoding per [docs.rs](https://docs.rs/rodio/0.23.0/rodio/) | `src/audio.rs` | none |
| YouTube Music (unofficial) | Decided v1 source direction (DEC-0003); exact path chosen by Phase 0 spike criteria. `ytmusicapi` documents search, library, playlists, and lyrics features, and states it is "not supported nor endorsed by Google" ([docs](https://ytmusicapi.readthedocs.io/en/stable/)). Rust path: innertube-rs generic player MP4 streams (DEC-0004). | none yet | none yet |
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
| Transport states | `src/transport.rs` (pure), `src/playback.rs` (controller), `src/player.rs`/`now_playing.rs` (display), tests |
| Audio source kinds | `src/audio.rs`, `src/stream.rs`, `src/provider.rs`, recovery in `src/playback.rs` |

## 11. Invariants and hazards

**Invariants:**
- Credentials/tokens must never be stored in plaintext files, logs, or UI state (proposed design rule in `PLAN.md`; v1 runs anonymous, so none exist yet).
- Layout is in screen points (`ctx.screen` is points when winit scale is correct — manifest in section 2). Do not divide by `pixels_per_point` without re-measuring inner_size/scale (see DEC-0006).
- No public multi-user release on Spotify data without meeting the applicable Spotify tier (Personal ≤5 users; Business = registered business + KYB) — Spotify, 8 Dec 2026.

**Hazards / fragile areas:**
- rust-glass 0.4.0 documents Windows as tested by hand on Vulkan and DirectX 12 and Linux (Vulkan) in CI (Rust 1.90+ and a Vulkan/DirectX 12/Metal GPU required) per the [0.4.0 crate page](https://docs.rs/crate/rust-glass/0.4.0); verified on Windows here (Spike A, 2026-12-17: build + headless + GUI launch); on Arch/GPU/drivers/display sessions it remains unverified pending the user's Arch run. 0.x versioning also means breaking changes between minors are possible (unverified — pin and upgrade deliberately).
- Windows DPI: pre-manifest builds cropped at startup on the 125% test display (winit scale 1.0). Manifest fixes scale (verified: inner 1375x900 @1.25, maximized screen 1536x792.8 points). Other displays/OS unverified. Note: screenshots taken from DPI-unaware processes show virtualized coordinates — make the capture process DPI-aware first.
- Library JSON: corrupt load backs the bad file up to `library.json.bak` before falling back to empty (DEC-0009); saves also keep the previous file as `.bak`. Schema changes still need deliberate migration.
- Streaming: the decoder reads only local spool data (`src/stream.rs`); network fetching runs on the provider's tokio runtime. The audio callback thread never performs network I/O (verified in rodio 0.23 source). When starved, the reader waits on a condvar in 100 ms slices while the controller pauses into Buffering.
- Stream recovery keeps the position: `ResumePoint` is captured before switching and applied once after the new source is ready; history/lyrics/queue are not touched. At most 3 attempts, then a visible Retry.
- No audio device never panics: the engine starts silent and the UI shows the error with a retry path; device loss preserves the position.
- Arch Linux is a rolling release: driver/library updates can change build and runtime behavior between spike and release. Record GPU/driver/display session (X11/Wayland) with every spike and manual-checklist result (unverified until run).
- Unofficial YouTube Music access is brittle and not endorsed by Google ([ytmusicapi docs](https://ytmusicapi.readthedocs.io/en/stable/)). Spike C (2026-12-17) found the innertube-rs YTMUSIC-client stream URL returns 403 for ranges beyond 1 MiB while the generic player URL ranges fine — resolver must use the generic URL and prefer MP4 (default WebM/Opus has no decoder in Rodio's Symphonia bundle).
- Stream URLs typically expire; playback must re-resolve instead of assuming a stored URL stays valid (proposed handling in `PLAN.md`).
- Wrong-match audio (same title, wrong version/duration) is the main quality risk of cross-source matching.

- googlevideo intermittently returns 403 on ranged requests (observed 2026-12-18 even on freshly resolved URLs). The fetcher retries with backoff and re-resolves; the controller falls back to the whole-file download path, which resumes at the captured position.
- Stream spool files (`<cache>/*.stream`) are not counted by the cache cap yet; the cache Clear button removes them.
- Settings JSON: corrupt load backs up to `settings.json.bak` and falls back to defaults; unknown/new fields default through serde.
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
