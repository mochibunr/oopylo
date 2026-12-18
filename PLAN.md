# oopylo — build plan (DRAFT)

- **Date:** 2026-12-17
- **Status:** Audio pipeline reworked 2026-12-18 (DEC-0016): buffered stream, resume-on-recovery, bounded retries, no audio-thread network I/O, no device panics. Settings page + design tokens built (DEC-0017), UX round 6 (DEC-0018). Arch verification pending user run.
- **Deliverable of this doc:** A buildable, verifiable plan for a third-party music client called "oopylo".

## 1. Decisions for v1

| # | Decision | Choice for v1 | Tradeoff in one line |
|---|----------|---------------|----------------------|
| 1 | Platform | **Windows + Linux (Arch Linux especially)** (DEC-0003) | One Rust codebase, two targets from Phase 0; Linux is Vulkan per rust-glass docs, driver/session variance is a spike item. |
| 2 | Music source (v1) | **Unofficial YouTube access — best working path chosen by Phase 0 spike criteria** (DEC-0003), behind a provider-adapter interface | Catalog is proven; the exact Rust access path is not — the spike picks it on working criteria, the adapter contains breakage. |
| 3 | Stack (v1) | **Rust + rust-glass 0.4.0 for UI (decided, DEC-0002)** | Single native process, no web stack; cost: audio/network/SQLite crates are not provided by rust-glass and must be spiked (section 2). |
| 4 | Audience | **Personal use only** (DEC-0003) | Avoids public-release access and legal gates below. |
| 5 | Spotify | Deferred, optional BYO adapter later (agent default) | Spotify access is tiered (see section 2); do not found v1 on it. |

Platform, source direction, stack, and audience are decided (DEC-0002/DEC-0003). Remaining scope choices are the agent defaults in section 10 item 4 unless you change them.

## 2. Constraints found (verified 2026-12-17)

- **Spotify is tiered.** Personal tier: hobby/personal use, up to 5 users. Business tier: any registered business can apply, subject to KYB verification; the previous 250K-MAU requirement was removed. Spotify's updated Terms/Policy take effect for existing developers 2027-01-07 ([Spotify, 8 Dec 2026](https://developer.spotify.com/blog/2026-12-08-updates-to-spotify-for-developers)). Earlier (Feb 2026) Spotify also reduced Development Mode scope: Premium account required, one Client ID per developer, up to five authorized users ([Spotify, 6 Feb 2026](https://developer.spotify.com/blog/2026-02-06-update-on-developer-access-and-platform-security) — verify current endpoint/playback rights against live docs in Phase 0, because tier names/rules were refreshed in Dec 2026).
- **YouTube Music access via `ytmusicapi` is unofficial.** It emulates YouTube Music web requests, is "not supported nor endorsed by Google", and documents search, artist/album browsing, library, playlists, and lyrics ([ytmusicapi docs](https://ytmusicapi.readthedocs.io/en/stable/)). `ytmusicapi` is a Python library, so a Rust process cannot call it directly — the Rust access path (native client, sidecar, or other) is a Phase 0 spike decision, not an assumption.
- **rust-glass 0.4.0 is a UI framework only.** Per its docs it is a "GPU rendered UI framework in the style of Apple's Liquid Glass, with an immediate mode API": the interface is described every frame in `App::update`, widgets return a `Response`, and modules cover window hosting, input, text, themes/materials, painting, accessibility, and a headless mode for scripted tests/screenshots ([rust-glass 0.4.0 docs](https://docs.rs/rust-glass/0.4.0/rust_glass/)). No audio playback, networking, or database module appears in the opened crate items — those are separate Rust crates to select in Phase 0.
- **Provider + audio path proven on Windows (2026-12-17 spikes in `spikes/`, DEC-0004):** `innertube-rs` 0.14.1 anonymous YouTube Music search/lyrics/stream worked; audio-only **mp4 via the generic `get_stream_url`** ranged-downloaded fully (206 responses) and decoded in Rodio/Symphonia (22,839,296 samples for a 4:19 track). The YTMUSIC-client URL (`get_music_stream_url`) returned 403 for ranges beyond the first 1 MiB — do not use it for ranged playback. The default container choice returned WebM, and Rodio's Symphonia bundle showed no Opus decoder — prefer mp4.
- **Unverified until spiked:** rust-glass 0.4.0 on our Windows and Arch Linux machines/GPU/drivers (upstream documents Windows tested by hand on Vulkan/DirectX 12 and Linux on Vulkan in CI, requiring Rust 1.90+ — see [0.4.0 crate page](https://docs.rs/crate/rust-glass/0.4.0)), a Rust audio backend meeting section 3 on both OSes (codecs, seek/range, media keys, no UI stalls), scrolling long track lists in immediate mode, and the Rust provider-access path above. Phase 0 gates on each.
- **Windows DPI/layout finding (corrected 2026-12-17, DEC-0006):** `ctx.screen` is in points (winit inner 1375x900 @1.25 -> screen 1100x720; maximized 1536x792.8). Pre-manifest startup cropping was winit scale 1.0; the embedded PerMonitorV2 manifest (`app.manifest` via `build.rs`/rc.exe) plus runtime awareness fix it. Layout directly in screen points — an earlier `screen/ppp` workaround was based on DPI-virtualized screenshot coordinates from an unaware capture process and has been removed.
- **Legal/ToS risk is real for unofficial audio extraction and any public release.** This plan assumes personal use with the user's own account, no redistribution of audio, and a legal review gate before any public release. It does not design around circumventing DRM or paywalls.

## 3. Goal and MVP definition of done

oopylo v1 is done when, on Windows and on Arch Linux, a user can:

1. Search tracks, albums, artists, and playlists (debounced, paginated).
2. Play a track and control it: play/pause, seek, volume, next/previous, shuffle, repeat-one/all/off, keyboard + OS media keys.
3. Open album/playlist/artist pages from search and library.
4. Build and edit **local** playlists (create, rename, add/remove/reorder), like tracks, and see play history/recently played.
5. Import/export playlists as M3U (and JSON export of the local DB selection).
6. Survive stream expiry by re-resolving the track instead of failing silently, and skip unavailable tracks with a visible notice.
7. View plain lyrics when the provider supplies them; show a clean empty state when it does not.
8. Configure: audio quality preference, cache size cap, theme. All settings persist.
9. Run from packaged Windows and Arch Linux builds produced by the project's own build commands.

Explicitly **not** v1: cloud accounts/sync, podcasts, recommendations/radio, provider-side playlist/like mutation sync, downloads manager, Android/iOS, public multi-user release.

## 4. Phases (estimates are dev-time ranges, not calendar promises)

### Phase 0 — Decisions and spikes (gate before real build)
- [x] User decisions recorded in section 10 (DEC-0003): Windows + Arch Linux, unofficial YouTube chosen by spike criteria, personal use, remaining scope = plan defaults.
- [~] Spike A (rust-glass on Windows + Arch Linux): **Windows PASS 2026-12-17** (build + headless GPU test + GUI launch); Arch result pending user run (`spikes/ARCH-RESULTS.md`). pinned `rust-glass 0.4.0` builds and runs on both OSes in this setup (Windows Vulkan/DirectX 12 documented tested by hand; Linux Vulkan in upstream CI); `App::update` skeleton with sidebar, search text input, long scrolling track list, and player bar on each; headless screenshot/scripted-input test works. Record GPU/driver and, on Arch, display session (X11/Wayland). Pass/fail per OS.
- [~] Spike B (Rust audio backend — rodio 0.23): **local-file PASS on Windows 2026-12-17** (device/position/pause/volume/seek/stop); remote-range streaming-to-device and OS media keys remain Phase 2 items. candidate crate(s) play local + remote audio with codec support, seek/range behavior, background playback, media-key/media-session handling on Windows and Arch Linux, and **no stalls in the UI update path**. Pass/fail recorded.
- [x] Spike C (provider in Rust — innertube-rs 0.14.1): **PASS anonymous on Windows 2026-12-17** (search songs/albums/artists/playlists, lyrics, generic mp4 stream full ranged download + decode; music-client URL 403 beyond 1 MiB — use generic URL). Authenticated library ops untested (not needed for v1 local playlists). search, album, playlist, lyrics, and stream resolution against the chosen source from Rust (candidates scored on: search/album/playlist/lyrics/stream resolution all working, auth needs, failure behavior, maintenance activity; native Rust client vs sidecar vs other decided here and recorded in DECISIONS) with **your own** account/credentials; record exactly which operations work unauthenticated, which need a Google account, and failure modes. No credential harvesting; prefer OAuth where the source supports it.
- [~] Spike D (matching): **synthetic PASS 20/20 2026-12-17**; live-provider accuracy is a Phase 2 fixture exercise. for 20 known tracks, score top match by normalized title/artist + duration difference (+ ISRC exact match when available). Pass = ≥18/20 correct top matches; siblings list works for the rest.
- [ ] Re-read live Spotify/YouTube terms pages if either adapter is in scope; record tier limits in `DECISIONS.md`.
- **Exit gate:** spikes pass, or the failing path is cut/replaced and `PLAN.md` + `DECISIONS.md` updated in the same change. A rust-glass failure on either target OS here stops that target for a new decision — it does not silently fall back to another stack. Windows core spikes pass (DEC-0004), so Phase 1 skeleton may start; Arch confirmation and media-key/streaming-seek details are carried as explicit pending items, not silently assumed.

### Phase 1 — Skeleton
- [x] Repo init (git, uncommitted), Cargo project with pinned deps + `Cargo.lock`, rustfmt + clippy configured; Windows build verified, Arch build pending user run.
- Baseline rules: no webview/IPC layer exists in this stack — the equivalent discipline is that credentials never enter UI state, logs, or plain config files (no credentials are used in v1 anonymous mode; OS-backed storage deferred until authenticated features exist).
- [x] App shell built in `src/main.rs` (mac-style design, DEC-0005/DEC-0007): glass sidebar, toolbar with trailing search, results/queue views, two-row player bar (default panel radius, 24pt padding, centered transport, independent Repeat/Shuffle toggles, Play/seek disabled until a track is selected).
- [~] SQLite schema + settings persistence deferred to Phase 3 (queue/settings currently in-memory; audio cache files on disk).
- [x] **THE CHECK:** `cargo fmt` + `cargo clippy --release --all-targets` + `cargo test --release` + `cargo build --release` — clean 2026-12-17. Exact commands in `ARCHITECTURE.md` section 3.

### Phase 2 — Provider and playback core (the hard part, first)
- Provider module (`src/provider.rs`, background thread + event channel): search songs and track load (resolve + cache download) implemented; album/artist/playlist/lyrics operations remain later phases.
- First adapter (unofficial YouTube, access path from Spike C) in the Rust service layer; credentials stay in the credential store, never in UI state.
- Stream resolver: resolve at play time via the generic player URL with audio-only **mp4** preferred (music-client URL ranges failed beyond 1 MiB in Spike C; default WebM/Opus has no decoder in the Rodio/Symphonia bundle), confidence-scored candidates, sibling fallback list, manual "choose another source" in UI. Never persist raw stream URLs as truth. Ranged download falls back to sequential whole-stream download on 403 (observed in the integration test).
- Audio engine (rodio from Spike B; cache-first file playback chosen — seek operates on the cached file) driven by the player service; if the chosen backend needs an HTTP/range source, a loopback-only local proxy (ephemeral port + per-session token) is added then — not before it's needed.
- Player state machine + queue logic as pure, unit-tested modules (queue ops, shuffle/repeat, skip-on-unavailable, re-resolve-and-retry on 403/expiry via provider fallback). Covered by the headless integration test `headless_row_click_plays_track`.
- Local-files adapter is not in v1 scope (agent default, section 10 item 4); the trait keeps the seat available later.

### Phase 3 — Library, playlists, history
- [x] Persistent queue (Play next / Add to queue / remove / move up-down / clear; survives restart), favorites (heart), listening history (auto-recorded, clearable), saved playlists (create/rename via toolbar field/delete, add via row More menu, remove rows) — JSON file via `src/library.rs` (DEC-0008).
- [x] Aligned artwork track rows (art | title/artist | duration | actions) with current-row highlight (no `>` marker); scroll bottom inset.
- [x] OS media controls via playwire (SMTC on Windows, MPRIS on Linux) + in-app keyboard shortcuts.
- [x] Smart queue (DEC-0009/DEC-0013): position-tracked queue (duplicates safe), shuffle bag (full pass, no repeats until exhausted), Previous follows actually-heard history stack, Repeat reloads the source instead of seeking a finished decoder, Retry button for failed loads/searches, hover-only row actions, drag-to-reorder Up next, Now playing/Up next split, undoable clears, Repeat off/all/one + Shuffle beside transport, day-grouped History. Round 4 (DEC-0014): plain non-glass hover actions (outline/red heart + one ellipsis menu, also right-click), handle drag replaces ui.reorder (which stole inner clicks), queue dedupe with toasts, undoable single removes, persisted hover state. Round 5 (DEC-0015): no toolbar (in-flow 26px page headers, playlist big-cover header with soft pills), 20% floating sidebar with top search field, centered capsule player with 2px seek line and hover-only volume, plain 44px rows (number-or-art, hairlines, ellipsis-only hover).
- [x] Lyrics view (DEC-0009/DEC-0011): LRCLIB fetch in its own task, Lyricsfile word timings when `hasWordSync`, else LRC line timings, else plain; painted wrapped text (no word pills), 30pt current line with sung-word wipe, distance-scaled/faded neighbors (DEC-0014), auto-scroll (pause on manual scroll, jump-to-current pill overlay), pulsing dots for intros/gaps, click-line-to-seek, ±0.1s offset toolbar menu, full-window blurred-art backdrop (Background order) with gradient scrims under both bars, 33ms repaint while visible. Full-screen Now Playing view (large art, transport, Up next), recent-search suggestions popup, day-grouped History with clock glyph + timestamps, Ctrl+F/L/Q/N + Ctrl+1-6 + Esc shortcuts (DEC-0014). Early stream ends fall back to download once per track instead of looping.
- [ ] Still pending: search filters, M3U import/export, provider mapping table/manual sibling override, album/artist pages, gapless playback (explicitly later per user).

### Phase 4 — Polish
- Lyrics view done (DEC-0009, LRCLIB); remaining polish: artwork-dominant theme accents via rust-glass materials/theme, cache-size visibility/settings.
- Global media shortcuts and OS media-session integration (mechanism TBD by Phase 0/2 spikes on Windows and Arch Linux), mini/compact player state if cheap.
- Error/empty/loading states everywhere; friendly notices for "no playable match" with sibling picker.

### Phase 5 — Personal release
- Packaging per OS: Windows portable binary first (installer if justified); Arch Linux package route decided at packaging time (e.g. PKGBUILD/AUR vs plain binary + `.desktop` file — follow then-current Arch practice and record in DECISIONS). Pinned dependencies/`Cargo.lock`; signed Windows build only if you decide the cost/process is worth it (unverified — check at the time).
- README with personal-use/legal disclaimer, export-backup instructions, known-limitations list.
- Full verification run: THE CHECK + manual playback checklist (section 8).

### Phase 6 — Post-MVP (only on approval, each is its own plan)
- Android app reusing provider/player/service logic; UI shell is a new decision gate (rust-glass mobile support is unverified — check current docs before promising reuse).
- Spotify adapter: BYO Client ID under Personal tier (≤5 users) for personal use; Business tier only if a registered business + KYB path is deliberately chosen.
- Provider sync (likes/playlists mutations), offline download manager, radio/recommendations.

## 5. Proposed architecture

```
Single Rust process
  rust-glass App ── immediate-mode UI built in App::update from app state
    │  calls services, renders returned state — never blocks on network/disk/audio
    ├─ ProviderManager ── adapters: YouTubeMusic (v1), LocalFiles (opt.), Spotify (later)
    ├─ StreamResolver ─── candidates + confidence → chosen stream / siblings
    ├─ AudioEngine ────── crate selected in Spike B; player/queue state machine beside it
    ├─ LibraryService ─── SQLite repositories (crate TBD by spike)
    └─ CredentialStore ── OS-backed secret storage (TBD by spike); never plaintext/UI state
  External music APIs reached by the Rust network path selected in Spike C.
  Cache files on disk; if the audio backend needs an HTTP source, a loopback-only
  proxy (127.0.0.1, ephemeral port + per-session token, range support) is added.
```

Rules: the UI update path must not block on I/O (background work returns results into app state; exact task/channel mechanism follows the rust-glass guide/API verified in Phase 0); shared types defined once; secrets referenced by env/config name in docs, values only in OS credential storage.

## 6. Data model (JSON library file v1; SQLite schema below remains the target if the library outgrows JSON — DEC-0008)

- `tracks` (id, title, duration_ms, provider, provider_track_id, isrc NULL, artwork_url)
- `track_artists` (track_id, artist_name, position)
- `albums`, `artists` (provider ids + display names)
- `playlists` (id, name, created_at, updated_at), `playlist_tracks` (playlist_id, track_id, sort_index)
- `likes` (track_id, created_at), `play_history` (track_id, played_at, completed_flag)
- `provider_mappings` (track_id, source_type, source_id, confidence, is_user_override, updated_at)
- `settings` (key, value_json)
- Cache files on disk (audio/artwork) referenced by hash; DB stores metadata only, never raw stream URLs as durable truth.
- Implemented v1 persistence is a single JSON file (`src/library.rs`: queue, favorites, history, playlists, volume/repeat/shuffle) under the OS data dir, saved atomically (temp + rename) on every mutation and on close.

## 7. Matching and stream-resolution rules (v1, deliberately simple)

1. Normalize title/artist: lowercase, strip bracketed suffixes `(official video)`, `feat.` variants kept as separate tokens.
2. Score candidates: ISRC exact = big boost; else title+artist token overlap minus duration-difference penalty; prefer official audio types.
3. Always return ranked siblings; UI exposes "other versions" picker; user choice saved as override.
4. On stream failure/expiry: re-resolve once, then try next sibling, then skip with notice. Never loop.

## 8. Verification (what proves each phase)

- **Automated (THE CHECK):** fmt-check, clippy, unit tests (queue/shuffle/repeat, matching scorer, playlist ops), release builds for Windows and Arch Linux where runners/local machines allow (record which targets each run covered). Provider parsers tested with recorded, redacted JSON fixtures (no live calls, no secrets in CI). UI behavior tested via rust-glass headless mode (scripted input, screenshots) where applicable.
- **Live provider tests:** opt-in, local only, your credentials, never in CI.
- **Manual playback checklist (run separately on Windows and Arch Linux):** play/pause/seek/volume, next/prev at queue edges, shuffle+repeat matrix, media keys, minimize/restore, window resize, typing in search, long-list scrolling, network drop mid-track, expired-stream retry, unavailable-track skip, wrong-match sibling swap, cache-cap eviction, restart persistence (queue/playlists/settings survive).
- **Security pass:** grep repo for secrets/cookies/tokens, confirm no plaintext credentials in config/logs/UI state, and (if a proxy is added) that it binds loopback only.

## 9. Risk register

| Risk | Impact | Mitigation |
|------|--------|-----------|
| rust-glass 0.4.0 immature; local Windows/Arch GPU, drivers, and display session unverified | Stack doesn't run well on a target | Upstream documents Windows (Vulkan/DirectX 12, manual) + Linux Vulkan CI; Spike A verifies per OS/GPU/session; pinned 0.4.0; failure on a target triggers a new decision for that target |
| rust-glass provides UI only — audio/network/SQLite gaps | Missing core capabilities | Spike B/C select crates before build; adapter/trait isolation keeps replacements local |
| Python-only provider library (`ytmusicapi`) | No direct Rust access path | Spike C decides native client vs sidecar vs other; recorded in DECISIONS before Phase 2 |
| Immediate-mode UI complexity (long lists, async results) | Jank, lost state, stale results | Spike A long-list/input checks; UI never blocks on I/O; headless tests for state behaviors |
| Unofficial source or innertube-rs (0.14.x) changes/breaks | Playback/search stops | Adapter isolation, parser fixtures, fast-patch path; pin crate version, upgrade deliberately |
| Account/ToS exposure | Account restriction; legal exposure if public | Personal use, own account, no redistribution, legal gate before any public release |
| Spotify tier rules shift again | Adapter unusable at target scale | Deferred/optional; recheck live terms at Phase 0 and before starting Phase 6 item |
| Wrong-match audio | Wrong version/duration plays | Confidence scoring, siblings + manual override, duration penalty |
| Stream URLs expire | Playback failures | Resolve at play time, re-resolve-once-then-fallback rule |
| rust-glass Windows DPI mismatch (screen rect vs points) | Layout cropped on fractional-scaling displays | Embedded manifest + layout in screen points; verify visually per display scale/OS |
| YouTube private-interface/ToS exposure (innertube-rs, audio caching) | Source blocked or app forced to change; distribution risk | Source isolated behind `src/provider.rs` (own TrackItem/Event types; no innertube types leak into UI/playback); personal use only; legal review before any distribution |
| Scope creep (mobile, sync, social) | v1 never ships | Section 3 non-goals; each post-MVP item needs its own approved plan |
| Packaging friction (Windows signing/antivirus; Arch package route) | Can't install cleanly on a target | Windows portable first; Arch route (PKGBUILD/AUR vs binary) decided in Phase 5; OS signing deferred with costs checked then |

## 10. Decisions recorded (2026-12-17, DEC-0003)

1. **Platform:** Windows + Linux, Arch Linux especially. Arch is the committed Linux target for v1; other distros are best-effort, not a promise. Both OSes are in Phase 0 spikes, Phase 1 builds, and the section 8 checklist from the start.
2. **Source:** unofficial YouTube access — whichever path works best against the Spike C criteria (search/album/playlist/lyrics/stream resolution all working, auth and failure behavior understood, maintained). No library is pre-chosen; the result is recorded as a new DECISIONS entry after Phase 0.
3. **Audience:** personal use only (own account, no public multi-user release; the legal gate in section 2 still applies).
4. **Must-haves:** agent's choice → planned defaults stand: no local folder import, no provider sync, no downloads manager, no synced lyrics in v1 (plain lyrics only if the provider supplies them; Spotify deferred per section 1).

## 11. Sources

1. rust-glass 0.4.0 documentation (docs.rs) — <https://docs.rs/rust-glass/0.4.0/rust_glass/>
2. innertube-rs 0.14.1 documentation (docs.rs) — <https://docs.rs/innertube-rs/0.14.1/innertube_rs/>
3. rodio 0.23.0 documentation (docs.rs) — <https://docs.rs/rodio/0.23.0/rodio/>
4. Spotify for Developers, "Updates to Spotify for Developers", 8 Dec 2026 — <https://developer.spotify.com/blog/2026-12-08-updates-to-spotify-for-developers>
5. Spotify for Developers, "Update on Developer Access and Platform Security", 6 Feb 2026 — <https://developer.spotify.com/blog/2026-02-06-update-on-developer-access-and-platform-security>
6. ytmusicapi documentation — <https://ytmusicapi.readthedocs.io/en/stable/>
