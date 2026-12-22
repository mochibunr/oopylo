# DECISIONS.md

Append-only log of choices that shape this project. Its job: stop agents (and humans) from re-debating, undoing, or "improving" deliberate choices, and explain why things are the way they are.

## Rules

1. **Append only.** Never edit or delete an existing entry. The one allowed change to an old entry is updating its `Status` line to `Superseded by DEC-XXXX`.
2. **Number sequentially.** Next ID = highest existing ID + 1. Never reuse an ID.
3. **Newest at the bottom.**
4. **Log a decision when** any of these happen:
   - A technology, library, tool, format, or service is chosen or rejected
   - A structural or architectural approach is chosen over alternatives
   - A tradeoff is knowingly accepted (speed vs. safety, scope cut, known limitation)
   - The user overrides a default or an earlier decision
   - A conflict between `AGENTS.md`, `ARCHITECTURE.md`, and a request is resolved
   - A convention is established that is not obvious from the code
   - Something is deliberately **not** done, and a future reader would wonder why
5. **Do not log** routine implementation details, bug fixes with no design impact, or anything already obvious from the code.
6. **Be specific and short.** Each entry should be readable in under a minute. Include the alternatives that were rejected and why, because that is the part people forget.
7. **Respect decisions.** Before changing anything an `Accepted` decision covers, stop and ask the user. If they agree, add a new entry that supersedes the old one.
8. **Agents may propose** entries. When the user states a decision in conversation, the agent records it in the same change that implements it.
9. `Status` is one of: `Accepted`, `Superseded by DEC-XXXX`, `Deprecated`.

## Entry template

```
### DEC-XXXX: <short decision title>
- **Date:** YYYY-MM-DD
- **Status:** Accepted
- **Decided by:** <user / agent proposal approved by user / etc.>
- **Context:** <the situation and constraints that forced a choice>
- **Decision:** <what was chosen, stated plainly>
- **Alternatives rejected:** <option: reason; option: reason>
- **Consequences:** <what this makes easier, harder, or off-limits; what to watch>
- **Affects:** <files, components, or areas>
```

---

## Log

### DEC-0001: Adopt the AGENTS.md / ARCHITECTURE.md / DECISIONS.md workflow
- **Date:** 2026-12-17
- **Status:** Accepted
- **Decided by:** User
- **Context:** AI agents working across sessions lose project understanding, change one place and miss dependents, repeat mistakes, and claim completion without proof. Prose reminders in chat do not persist. Stack and tool vary across projects, and work includes non-code tasks, so the mechanism must be universal.
- **Decision:** Three root files govern all agent work. `AGENTS.md` is the universal operating contract (understand, plan, execute with impact analysis, verify with evidence, report). `ARCHITECTURE.md` is the verified project map including commands, sources of truth, and the coupling map. `DECISIONS.md` is this append-only log of choices. Agents read all three at session start, bootstrap `ARCHITECTURE.md` when it is marked UNINITIALIZED, and update the files in the same change that makes them stale.
- **Alternatives rejected:** Per-tool rules files only (not portable across tools or stacks); one large combined file (bloated, partially ignored, mixes universal rules with project facts); chat-only instructions (do not persist between sessions).
- **Consequences:** Every agent session starts with a read step and ends with a verification report. Project facts must be kept current or the system degrades. `AGENTS.md` stays project-agnostic so it can be copied unchanged to any project; only its Lessons section grows.
- **Affects:** `AGENTS.md`, `ARCHITECTURE.md`, `DECISIONS.md`, and all agent-driven work in this project.

### DEC-0002: v1 stack is Rust with rust-glass 0.4.0 for UI
- **Date:** 2026-12-17
- **Status:** Accepted
- **Decided by:** User
- **Context:** The draft `PLAN.md` proposed Electron + React + TypeScript. The user directed a change to Rust with `rust-glass` (https://docs.rs/rust-glass/0.4.0/rust_glass/). The opened 0.4.0 docs describe a GPU-rendered, immediate-mode UI framework (`App::update`, widgets returning `Response`, headless test mode) with no audio, networking, or database modules in the crate items.
- **Decision:** Build oopylo v1 as a single-process Rust desktop app; use rust-glass pinned at 0.4.0 for UI. Audio backend, network/provider access, SQLite, and credential-storage crates are TBD by Phase 0 spikes in `PLAN.md` — rust-glass provides UI only. The Rust provider-access path is also TBD by spike (`ytmusicapi` is Python and cannot be called directly from Rust).
- **Alternatives rejected:** Electron + React + TypeScript (previous draft proposal — superseded at user direction; its JS ecosystem advantage does not override the explicit Rust choice); Tauri / Flutter / .NET (not selected for v1).
- **Consequences:** No renderer, webview, or IPC layer; UI state is rebuilt each `App::update`, so long I/O must stay off the update path. Phase 0 must verify rust-glass 0.4.0 on Windows, a Rust audio backend, and a Rust provider path before Phase 1 — failure triggers a new decision, not a silent fallback. 0.x pin means upgrades are deliberate, lockfile-committed events.
- **Affects:** `PLAN.md` (stack, phases, architecture, verification, risks), `ARCHITECTURE.md` sections 1/2/4/5/6/7/10/11/13/14, and all future implementation.

### DEC-0003: v1 targets Windows + Arch Linux; unofficial YouTube by spike; single-user scope
- **Date:** 2026-12-17
- **Status:** Accepted
- **Decided by:** User (section 10 answers, 2026-12-17); item 4 scope defaults are agent choices accepted by "whatever you want"
- **Context:** `PLAN.md` section 10 asked platform, source, audience, and must-haves. User answered: (1) Windows and Linux, especially Arch Linux; (2) unofficial YouTube client or whatever works and is good; (3) single-user scope; (4) agent's choice for remaining must-haves.
- **Decision:** Target platforms are Windows + Arch Linux (Arch is the committed Linux target; other distros best-effort, not promised). Source is unofficial YouTube access, with the exact Rust access path chosen by Phase 0 Spike C criteria — no library pre-chosen; the result gets its own DECISIONS entry after the spike. Audience is a single user with their own account. Must-haves beyond the MVP: none added — plan defaults stand (no local folder import, provider sync, downloads manager, or synced lyrics in v1; plain lyrics only if supplied; Spotify deferred).
- **Alternatives rejected:** Windows-only (user wants Linux too); pre-choosing `ytmusicapi`/a Python sidecar or any named client before spiking (user delegated to "whatever works"); public/multi-user release (user chose single-user scope at the time); adding the listed must-haves to v1 (user delegated scope to agent defaults).
- **Consequences:** Phase 0 spikes, Phase 1 builds, section 8 manual checks, and Phase 5 packaging must cover both OSes; rust-glass Linux support is Vulkan-based per its 0.4.0 docs, so Arch GPU/driver/display-session variance is a recorded spike variable. Provider choice is deferred to evidence, but the adapter trait boundary is fixed now. Personal-use/legal gate from `PLAN.md` section 2 remains.
- **Affects:** `PLAN.md` sections 1/2/3/4/5/8/9/10, `ARCHITECTURE.md` sections 1/4/5/7/11/12/14, and all future implementation.

### DEC-0004: Phase 0 Windows results — innertube-rs + rodio path proven
- **Date:** 2026-12-17
- **Status:** Accepted
- **Decided by:** Agent spike results, under user DEC-0003 mandate ("whatever works and is good")
- **Context:** Phase 0 spikes ran on Windows (Rust 1.100.1, GTX 1650 + AMD iGPU). Spike A: rust-glass 0.4.0 release build, headless GPU test, and GUI launch PASS. Spike B: rodio 0.23.0 local WAV playback PASS (device, position, pause-freeze, volume, seek, stop). Spike C: innertube-rs 0.14.1 anonymous search/lyrics PASS; generic-player MP4 stream full ranged download (206s, 4,193,544 bytes) + rodio decode (22,839,296 samples) PASS; YTMUSIC-client stream URL returned 403 beyond the first 1 MiB; default container returned WebM with no Opus decoder in rodio's Symphonia bundle. Spike D: matching scorer synthetic 20/20. Arch runs pending user execution on their Arch disk (no WSL/Docker installed, per user instruction); OS media keys and streaming-reader seek design remain Phase 2 items; authenticated provider ops untested.
- **Decision:** Provider path is innertube-rs 0.14.1 (pinned), using generic-player audio-only **mp4** stream URLs for ranged playback/download. Audio engine is rodio 0.23.0 with `symphonia-all`. Phase 1 skeleton may start on this evidence; Arch confirmation is still required before any Arch release claim.
- **Alternatives rejected:** Python sidecar (`ytmusicapi` + `yt-dlp` subprocess) — unnecessary now that a native Rust client passes anonymously; YTMUSIC-client stream URLs for ranged playback — 403 beyond 1 MiB observed; default-container (WebM/Opus) streams — no Opus decoder in the rodio bundle; kira — game-oriented, not spiked, rodio already passes the needed controls.
- **Consequences:** No Python/Node/subprocess dependency for the provider. Resolver must prefer mp4 and the generic URL, re-resolve on expiry/403, and treat innertube-rs 0.14.x as a pinned, deliberately-upgraded dependency behind the adapter trait. Windows-only until Arch spike results are recorded.
- **Affects:** `PLAN.md` sections 2/4/8/9/11, `ARCHITECTURE.md` sections 2/4/5/7/11/14, `spikes/` (A–D + README/ARCH-RESULTS), and Phase 1/2 implementation.

### DEC-0005: macOS-style design on native windows; DPI visible-area layout
- **Date:** 2026-12-17
- **Status:** Accepted
- **Decided by:** User (mac-app look direction for the rust-glass UI); agent implementation
- **Context:** User asked for an app that looks built for macOS (SwiftUI/Liquid Glass, button placement) while running on Windows/Linux. Empirically at 125% Windows scaling, rust-glass/winit created the window at the literal Options size in physical pixels while rendering at points x scale, cropping the bottom/right — the player bar landed off-window (verified by screenshot + layout debug print: screen 1100x720, ppp 1.25, player y642).
- **Decision:** Design language follows macOS (floating glass sidebar source list, unified toolbar with trailing search, capsule two-row player bar, segmented playback modes, Enter-to-search) inside the native window chrome — no fake traffic lights on Windows/Linux. Ship an embedded PerMonitorV2 manifest (`app.manifest` via `build.rs`/rc.exe) plus runtime DPI awareness, and lay out within the visible point area (`screen / pixels_per_point`) on Windows. Provider downloads fall back from ranged to sequential whole-stream on 403.
- **Alternatives rejected:** Fake macOS traffic-light buttons on Windows/Linux (wrong platform chrome); single-row player bar (overflowed/clipped at visible widths — verified by screenshot); YTMUSIC-client stream URLs for ranges (403 beyond 1 MiB, DEC-0004).
- **Consequences:** Correctness at other fractional scales and on Arch is unverified until run there; changing window sizing/DPI requires re-screenshotting. Phase 1 skeleton + Phase 2 core are built on this design (search/cache/playback verified on Windows, including the headless integration test).
- **Affects:** `src/main.rs` (layout/design), `src/provider.rs` (download fallback), `app.manifest`, `build.rs`, `PLAN.md` sections 2/4/9, `ARCHITECTURE.md` sections 3/5/6/10/11/13/14.

### DEC-0006: Correct DPI diagnosis — layout in screen points
- **Date:** 2026-12-17
- **Status:** Accepted
- **Decided by:** Agent diagnostics (initial vs maximized window measurement), prompted by user screenshot
- **Context:** DEC-0005's visible-area (`screen / pixels_per_point`) layout came from screenshots captured by a DPI-unaware PowerShell process, whose `GetWindowRect` returns virtualized coordinates that were then treated as physical pixels. New diagnostics: `WINDOW_CREATED inner=1375x900 scale=1.25`, initial screen 1100x720 points, maximized screen 1536x792.8 points — `ctx.screen` is in points. The user's maximized screenshot showed the workaround shrinking the layout (right-side gap). Pre-manifest startup cropping was real but caused by winit scale 1.0, which the embedded manifest fixes.
- **Decision:** Lay out directly in screen points; remove the `screen/ppp` workaround. Keep the embedded PerMonitorV2 manifest and runtime DPI awareness. Player bar height is 128pt with 6pt panel spacing so the seek row is not clipped. This corrects the DPI/layout paragraph of DEC-0005; its mac-design and download-fallback decisions stand.
- **Alternatives rejected:** Keeping `screen/ppp` (double-divides after maximize — right-side gap in user screenshot); scaling Options size by DPI (worked around the wrong layer, distorts on correct systems).
- **Consequences:** Correct at 100% and 125% on the test display at initial and maximized sizes (verified by DPI-aware screenshots). Other displays/OS (Arch fractional scaling) still unverified. Screenshot verification must use a DPI-aware capture process or physical coordinates from the app's own debug output.
- **Affects:** `src/main.rs` (layout, debug prints), `PLAN.md` sections 2/9, `ARCHITECTURE.md` sections 10/11/13/14.

### DEC-0007: UX overhaul — player bar layout, independent toggles, deduped copy
- **Date:** 2026-12-17
- **Status:** Accepted
- **Decided by:** User review of screenshots (serious layout/logic defects first, then wording/labels, then polish)
- **Context:** User judged the Phase 1 shell unfriendly: capsule player radius cut into text, transport sat left of center with seek stopping halfway and volume floating, segmented Off/Repeat/Shuffle wrongly implied mutual exclusion, Play looked enabled with nothing selected, empty state repeated one message three times, Listen/Star labels misled, radii inconsistent, header cramped with dead space, gray text faint, slider thumbs oversized, purple gradient generic (contrast judged by eye, unmeasured).
- **Decision:** Player bar uses the default panel radius (same as sidebar/toolbar) with 24pt padding; three columns (track info | centered transport | right-aligned volume) over a full-width seek row with explicit slider width. Repeat and Shuffle are independent toggle switches (`repeat`/`shuffle` bools); Play and seek are disabled until a track is selected. Empty state is one heading, one instruction line, one small caption notice; initial status is empty. Sidebar page renamed Listen -> Search (magnifier), Queue icon Star -> Layers. Toolbar is a 64pt grid with trailing search. Backdrop is neutral dark gray (was indigo); sidebar uses the THICK material vs REGULAR toolbar/player for hierarchy. This supersedes the capsule/segmented parts of DEC-0005.
- **Alternatives rejected:** Capsule player radius (clips content — user screenshot); segmented playback control (false mutual exclusion); keeping Listen/Star labels (misleading); restyling colors/glass before fixing layout (user priority order).
- **Consequences:** Slider thumb size is framework-fixed (no thumb-sizing builder found in the guide/docs examples) — not changed. Contrast was improved by using primary label styles for instructions/status, not measured numerically. Verified by DPI-aware screenshots at initial and maximized sizes plus THE CHECK.
- **Affects:** `src/main.rs` (sidebar, toolbar, empty state, player bar, playback state), `PLAN.md` section 4, `ARCHITECTURE.md` sections 1/5/14, `README.md` controls.

### DEC-0008: Separate search results from user queue; persistent library; artwork rows; OS media controls
- **Date:** 2026-12-17
- **Status:** Accepted
- **Decided by:** User review (identity confusion, auto-filled queue, lozenge rows, no art, `>` marker, guillotined last row, placeholder titlebar icon) + user's ordered feature list (separate results with Play next/Add to queue; reorderable persistent queue; media keys + Windows media controls; saved playlists/favorites/history; loading/error/no-results states + shortcuts; synced lyrics/gapless later)
- **Context:** The queue was cloned from search results on click, so it filled with unrelated songs sharing a title. Rows were intrinsic-width buttons (tag-cloud look) with no artwork. Nothing persisted. Harmonoid-class competitors already ship SMTC, synced lyrics, persistent playlists, gapless, and a built-in YouTube Music client.
- **Decision:** Search results are separate from the user queue: clicking a result plays it and appends only that track; **Play next** inserts after the current track; **+ Queue** appends. Queue supports move up/down, remove, and clear, and persists across restarts. Persistence is a single JSON library file (`src/library.rs`: queue, favorites, history, playlists, volume/repeat/shuffle; atomic temp+rename saves) — SQLite deferred until the library outgrows JSON. Rows are aligned custom rows (artwork 40pt | title/artist | duration | actions incl. heart + More menu with Add-to-playlist), current track highlighted by fill (no `>` marker), scroll area bottom-inset 16pt. Artwork comes from innertube thumbnails, downloaded/decoded (96px) on the provider thread and uploaded via `ctx.add_image`. OS media controls use playwire (SMTC on Windows with HWND from `window_created` + process AppUserModelID; MPRIS on Linux via zbus) publishing deduped state and forwarding events; in-app keyboard shortcuts are checked after widgets so focused fields keep their keys. Toolbar heading follows the selected page (identity fix). App icon ships as exe resource + `WindowIcon` (`app-icon.png`/`app.ico`, generated by `scripts/make_icon.py`).
- **Alternatives rejected:** Auto-filling the queue from search results (the bug); SQLite/rusqlite for v1 persistence (heavier build, JSON suffices at this scale); drag-reorder for the queue (up/down buttons are reliable and accessible; drag can come later); Python sidecar artwork (native image crate instead); hand-rolled SMTC (playwire covers SMTC+MPRIS behind one API).
- **Consequences:** `library.json` corruption currently falls back to an empty library (recorded hazard in ARCHITECTURE.md). SMTC flyout name/icon may still show generically until packaging registers the AppUserModelID on a Start Menu shortcut. Synced lyrics and gapless remain later items per user. Modules: `queue.rs` (pure ops), `rows.rs`/`views.rs` (list UI), `media.rs` (playwire), `library.rs` (persistence); `main.rs` coordinates.
- **Affects:** `src/main.rs`, `src/rows.rs`, `src/views.rs`, `src/queue.rs`, `src/media.rs`, `src/library.rs`, `src/provider.rs`, `src/track.rs`, `src/audio.rs`, `build.rs`, `app.manifest`, `app.ico`, `app-icon.png`, `scripts/make_icon.py`, `PLAN.md` sections 4/6, `ARCHITECTURE.md`, `README.md`.

### DEC-0009: Ordered fixes, smart queue, LRCLIB lyrics
- **Date:** 2026-12-17
- **Status:** Accepted
- **Decided by:** User review (ordered defect list + additions + lyrics source verdicts)
- **Context:** Repeat sought to zero on a finished rodio source (no-op, silent Playing loop); queue position was found by video ID (duplicates trap); corrupt library.json loaded as empty and was overwritten on next save; one provider loop serialized clicks behind thumbnail downloads; playback waited for full downloads with an unbounded cache; volume drags rewrote the library per change; Enter only searched from the Search page; playlists listed twice in the sidebar; debug env var spelled OOPLYO; main.rs had grown to 1,233 lines. User also raised the YouTube private-API/ToS elephant (keep the source swappable) and chose LRCLIB first for lyrics (Lyricsfile word timing -> LRC line timing -> plain), skipping account-sharing proxies, with Musixmatch commercial and AMLL unchecked.
- **Decision:** (1) Repeat reloads the source (file reopen or stream restart) with an ended-guard so failures cannot loop; seeking from Ended reloads first. (2) Queue position is tracked as an index (`queue_pos`), never by ID lookup. (3) Corrupt library loads back up to `library.json.bak` first; saves keep the previous file as `.bak`. (4) Every provider command runs as its own tokio task (search/load/download/artwork/lyrics in parallel). (5) Playback streams via an HTTP range reader (seek via Range) with whole-download fallback, progress events, and a 512MB cache cap with oldest-first eviction. (6) Volume saves on drag-end (audio updates live). (7) Enter searches from any page. Sidebar no longer duplicates playlists. Debug env renamed `OOPLYLO_DEBUG_LAYOUT`. Code split: `playback.rs`, `sidebar.rs`, `player.rs`, `lyrics.rs` (main.rs is now the coordinator). Smart queue: shuffle bag (full pass without repeats, current excluded, regenerated on exhaustion/mutation), Previous follows the actually-heard stack, Retry buttons for failed loads/searches. Lyrics: LRCLIB `/api/get` by title/artist/album/duration in its own task; Lyricsfile words when `hasWordSync`, else LRC lines, else plain; own view with centered current line, click-to-seek (line and word), ±2s offset control, 33ms repaint while visible. The YouTube source stays behind `src/provider.rs` (own TrackItem/Event types) as the swap boundary.
- **Alternatives rejected:** Seek-to-zero for Repeat (proven no-op on finished sources); ID-based queue position (duplicate trap); silent corrupt-load default (data loss); proxies (account-sharing/ethics per user), Musixmatch (commercial), AMLL TTML DB (coverage/license unchecked — possible second source later).
- **Consequences:** Streaming reads block the rodio audio thread on network fetches (underrun risk on slow links; download fallback covers decode failures). Shuffle bag/queue mutations invalidate the bag. SMTC flyout name/icon may still need Start Menu shortcut registration at packaging. Lyrics coverage/licensing for distribution are unverified (user-reported: one personal library saw word timings on 314/495 tracks — not our measurement). Gapless remains later.
- **Affects:** `src/main.rs`, `src/playback.rs`, `src/sidebar.rs`, `src/player.rs`, `src/lyrics.rs`, `src/rows.rs`, `src/views.rs`, `src/queue.rs`, `src/media.rs`, `src/library.rs`, `src/provider.rs`, `src/track.rs`, `src/audio.rs`, `PLAN.md`, `ARCHITECTURE.md`, `README.md`.

### DEC-0010: Content scrolls under floating glass bars (full-height content + insets)
- **Date:** 2026-12-17
- **Status:** Accepted
- **Decided by:** User (specific layout scheme + code)
- **Context:** Content stopped short of the toolbar/player Panels, so they read as boxes in slots over a flat background. Panels themselves stay (bare controls over songs would clash with titles/buttons).
- **Decision:** Main content spans the full window height behind the three Panels. Search results use scroll `insets(top, bottom)` with no status line above the list, so songs slide under the toolbar at the top and under the player at the bottom. Queue/Favorites/History/Playlists/Lyrics branches start with `ui.space(top)` (clearing the toolbar for their header buttons) and pass `insets(0, bottom)`. Loading/empty states also get `ui.space(top)`. Lyrics plain-text scrolling uses a matching 164pt bottom inset.
- **Alternatives rejected:** Bare controls without Panels (title/button collisions); content boxed between bars (the slot look).
- **Consequences:** First/last rows can scroll fully clear of the bars; verification needs DPI-aware screenshots (see DEC-0006). Verified at initial and scrolled states: rows blur under the player glass and pass under the toolbar.
- **Affects:** `src/main.rs` (content rect/top/bottom), `src/views.rs` (`track_list` insets params), `src/lyrics.rs` (plain-scroll inset).

### DEC-0011: Lyrics as painted text (no word pills); early-stream-end fallback
- **Date:** 2026-12-17
- **Status:** Accepted
- **Decided by:** User review (lyrics UI built from per-word buttons; mid-song audio cut-offs restarting)
- **Context:** Lyrics rendered every word as its own button pill with no clear current position, a headline offset slider, and no auto-scroll. Separately, some songs cut off mid-song and restarted: the HTTP range reader did not check response status (403 error pages could masquerade as EOF) and used a bare client, so a dying stream looked like track end and Repeat/reload looped from the top.
- **Decision:** Lyrics are painted text: wrapped lines, current line 30pt semibold white, neighbors at 35% white; sung words white, upcoming gray(0.4), active word gets a clip-rect wipe; whole line is one click-to-seek area. Auto-scroll follows via `set_scroll_offset` (current line ~1/3 from top, glide per frame, snap on seeks), pausing on manual scroll with a Jump-to-current button. Intro/gap pulses use three dots. Offset is demoted to −0.1s/+0.1s step buttons. Backdrop is blurred/dimmed artwork when present. Toolbar search field only shows on the Search page. Streaming: range reader gets UA+timeouts and status checks (416 = EOF); an end arriving >2s before known duration is treated as stream failure and falls back once per track to the cache-download path instead of advancing/repeating.
- **Alternatives rejected:** Per-word buttons (the ransom note); headline offset slider; auto-scroll without manual-scroll pause; treating every early end as track end.
- **Consequences:** Word-wipe precision is per-word (next word start bounds the active word); line-timed lyrics highlight per line. Lyricsfile format is draft (LRCLIB docs) — parser is tolerant (missing end_ms falls back to next-word timing). Stream stalls on very slow networks can still glitch; the fallback now recovers audibly instead of looping.
- **Affects:** `src/lyrics.rs`, `src/audio.rs` (RangeReader), `src/playback.rs` (early-end fallback), `src/main.rs` (toolbar search scoping, lyrics state), `src/track.rs` (lyric types), `PLAN.md`, `ARCHITECTURE.md`, `README.md`.

### DEC-0012: Lyrics scroll under floating bars; offset controls move to the toolbar
- **Date:** 2026-12-17
- **Status:** Accepted
- **Decided by:** User (apply DEC-0010 floating-scroll scheme to the lyrics UI)
- **Context:** Timed/plain lyrics scrolled in a viewport boxed between the toolbar and player, so lines stopped short of the glass bars instead of sliding underneath. An in-flow offset row also competed with the first lines.
- **Decision:** The lyrics scroll viewport spans the full content height with `insets(top, bottom)` (same `top`/`bottom` values as the track lists), so lines slide under the toolbar and player. Auto-scroll targets include the top inset. The ±0.1s offset steppers move into the toolbar's trailing slot on the Lyrics page (where the search field is hidden), instead of floating over the text. Non-scroll lyrics states (loading/empty/instrumental/no-current) keep an explicit `space(top)`. Panels remain — no bare controls over songs.
- **Alternatives rejected:** Floating offset overlay over the text (collided with passing lines — verified by screenshot); keeping a boxed viewport (the slots problem again).
- **Consequences:** Verified by headless screenshots (intro dots, mid-line wipe, offset in toolbar, lines under both bars). Auto-scroll glides at 8pt/frame and snaps on large jumps; manual scroll pauses following as before.
- **Affects:** `src/lyrics.rs` (scroll insets/viewport math), `src/main.rs` (toolbar Lyrics offset controls, lyrics branch spacing).

### DEC-0013: UX round 3 — hover actions, drag queue, transport shuffle/repeat, undo, grouped history
- **Date:** 2026-12-18
- **Status:** Accepted
- **Decided by:** User review (button confetti, all-filled hearts, sidebar toggles, word Pause, huge headers, brown titlebar, plus ordered additions)
- **Context:** Every row showed four action buttons in all states; favorites were indistinguishable (framework heart glyph is filled in both states); Repeat/Shuffle lived in the sidebar as switches with the system green clashing with the red accent; Play was a text word between icons; headers were tall and mostly empty; the Windows caption color clashed with the dark app; the queue mixed current and upcoming tracks; History was a flat list with a calendar icon; no undo for destructive clears.
- **Decision:** Row actions render only while their row is hovered (space always reserved, so layout never shifts; hover tracked per row-key including over the actions). Favorites: red filled heart = yes, gray = no (single accent color red everywhere active). Repeat (off/all/one cycle) and Shuffle (toggle) move beside Previous/Next in the player bar as tinted-when-active buttons; Play/Pause is an icon-only prominent button. Player bar gains favorite, Lyrics, Queue, and mute buttons. Queue page splits into Now playing (highlighted row) and Up next (drag-reorder via `ui.reorder` over index entries, remove on hover, Clear in the toolbar). Clear queue/history are undoable via an 8s undo banner (snapshots restored exactly). History groups by UTC day (Today/Yesterday/date) with the Backward (rewind) icon — rust-glass has no clock glyph. Headers shrink to 52pt with per-page trailing actions (Clear/Delete/Offset menu/lyrics offset steppers in a menu with reset). Sidebar collapses/expands with a spring-animated width (content flows into the freed space; Ctrl+B or toolbar toggle). Scroll areas fade at both edges. Windows caption color is set to the app background via DWM (best-effort, Windows only). Sidebar gains a shortcuts footer; icon buttons carry tooltips. Lyrics lines already had click-to-seek; jump-to-follow snaps to a glide/snap scroll keeping the line centered.
- **Alternatives rejected:** Always-visible row actions (confetti); up/down reorder buttons (replaced by drag); green switch accent (single red active color); fake clock icon (none exists in the set).
- **Consequences:** Drag-reorder uses index entries (queue_pos stays positional; permutation applied only when no row action consumed the frame). Undo snapshots are in-memory only (restart loses the undo, not the data). DWM caption color is Windows-only best effort. Verified by headless tests (drag reorders, sidebar collapse screenshot) and GUI search screenshots; live SMTC/Arch still pending.
- **Affects:** `src/rows.rs`, `src/views.rs`, `src/sidebar.rs`, `src/player.rs`, `src/playback.rs`, `src/main.rs`, `src/library.rs`, `src/queue.rs`, `PLAN.md`, `ARCHITECTURE.md`, `README.md`.

### DEC-0014: UX round 4 — plain hover actions with one menu, handle drag (not ui.reorder), full Now Playing, recents, lyrics distance scaling
- **Date:** 2026-12-18
- **Status:** Accepted
- **Decided by:** User review (button farm + glass in content layer, identical hearts, 2010 arrows, no undo, duplicate rows, toolbar void; lyrics backdrop/scrims/pill/offset/scaling; accent colors, playlists hole, calendar-for-history, narrow clipping) + ordered additions (hover+menu, drag+Up next, undo, tooltips/press states, full-screen Now Playing, suggestions/recents, shortcuts)
- **Context:** Round 3 still showed Play next/+Queue/labelled-More glass buttons per row on hover; hearts used the fill-only Heart glyph in gray or red. Two latent bugs surfaced during verification: (1) the per-frame `hover_key` local meant buttons vanished the instant the pointer left the row body for the buttons (unreachable); (2) `ui.reorder`'s outer drag interact wins the framework's single-hover hit test, so inner row clicks/buttons inside it never fire. Lyrics backdrop drawn in the page layer stacked above the text layer (same Order, later creation) and blurred the words invisible in the real GUI while headless (backdrop layer created first in a fresh context) looked fine; the Jump pill was an in-flow row poking above the toolbar; the suggestions popup was never opened (`popup` needs `set_popup`).
- **Decision:** Row actions are plain (no glass surface; hover/held fill only): outline heart (parametric curve stroked with `painter.line` — the built-in Heart is fill-only) or red fill, plus one ellipsis button per row, shown only on hover with space reserved. Play next / Add to queue / Add to playlist / Remove live in that one menu, also opened by right-click (`context_menu` on the row response; ellipsis sets the same popup id/anchor). Queue add/play-next dedupe by video ID with a toast (`ctx.toast`); single removes (queue/playlist/favorites) snapshot for the 8s undo banner like clears did. Drag-reorder is manual handle drag (drag-handle strip with Sense::Drag, caller tracks dy/centers, drop by center crossing) replacing `ui.reorder`; `hover_key` persists in app state. Full-screen Now Playing page (large art capped by viewport height, transport/seek/volume/favorite/lyrics, Up next list, one scroll area under the bars) at folder index 1 (playlists shift to base 6). Search recents (persisted, max 8) shown as a popup under the focused field, filtered by query. Shortcuts: Ctrl+F/L/Q/N, Ctrl+1-6 pages, Esc back (existing Space/arrows/Ctrl+B/arrows kept). Lyrics: backdrop fills the whole window on Order::Background (below the page layer), gradient scrims painted over text under both bars, Jump pill as an overlay rect above the player, lines scale/fade by distance from current (30pt/24/21/19, alpha 1/.62/.45/.32), offset stays a toolbar menu. History: drawn clock glyph (no clock in the icon set; custom sidebar nav), day groups, played-at time in the artist line. Narrow widths: icon-glyph shuffle/repeat below 300pt columns, adaptive search width, sidebar body scrolls as one area, plain player heart.
- **Alternatives rejected:** Glass MenuButton for rows (content-layer glass, the original complaint); `ui.reorder` (steals inner hover/clicks — verified headlessly); per-frame hover state (buttons unreachable); duplicating the current track in Add-to-queue (deduped instead, per user "dedupe or ask"); filled gray heart for non-favorites (indistinguishable from filled white).
- **Consequences:** Row click-to-play and buttons now work inside Up next too (they did not under ui.reorder). Undo snapshots are in-memory only. Suggestions are recents only (no provider suggestions API called). Verified: 11/11 tests incl. headless ellipsis->Remove->Undo and handle drag, GUI screenshots (clean/hover rows, right-click menu, populated Now Playing, lyrics mid-song + jump pill, suggestions popup, narrow 760pt, History groups/timestamps), clippy clean. Arch/media-keys live still pending.
- **Affects:** `src/rows.rs`, `src/playback.rs`, `src/player.rs`, `src/sidebar.rs`, `src/lyrics.rs`, `src/views.rs`, `src/now_playing.rs` (new), `src/library.rs`, `src/main.rs`, `PLAN.md`, `ARCHITECTURE.md`, `README.md`.

### DEC-0015: UX round 5 — no toolbar, capsule player, plain 44px rows, 20% sidebar with search
- **Date:** 2026-12-18
- **Status:** Accepted
- **Decided by:** User review (toolbar pill shouting the page name, banner player with text Pause/labelled volume/bloated seek thumb, button-farm rows, fat sidebar rows) + build list (13px rows/sidebar, 11px gray secondary, 22-28px titles; ~20% floating sidebar with top search and tiny playlist art; centered 70% capsule player ~50px with icon transport left, lyrics/queue/volume right, hover volume, 2px progress; Now Playing-style page headers with big cover and soft Play/Shuffle pills; 44px plain rows with hairline dividers; single red accent; lists scroll under floating bars via insets)
- **Context:** The 52px glass toolbar + full-width banner player + 56px rows with heart+ellipsis contradicted the reference look; theme body size was 15px-class. Search lived in the toolbar, playlist rename in the toolbar, page actions in an empty trailing grid cell.
- **Decision:** Toolbar panel removed. Page titles are in-flow content headers (toggle + 26px bold title + 11px gray subtitle + trailing small actions); playlist pages get a big-cover header (cover ~28% of window width clamped, editable name field, song-count/duration metadata, soft gray Play/Shuffle pills with red icons + red Delete pill; Play plays the first track, Shuffle enables shuffle and plays a random one). Search field moves to the sidebar top (suggestions/Ctrl+F capture now via app fields). Sidebar is 20% of window width (clamped 168-300) at 8px margins, radius 14, 28px rows with small gray icons, red icon + soft red fill when selected, tiny-art playlist rows. Player is a centered capsule (70% clamped 420-940, 56px, floating 12px, Capsule corner): 28px art, truncated 13/11px title stack, glyph/icon transport (shuffle/prev/play/next/repeat), right cluster favorite/lyrics/queue/now-playing/volume-icon with the slider revealed only while hovered/dragging, and a custom 2px seek line (Sense::Drag strip, no slider thumb) along the bottom; Now Playing's seek uses the same line. Rows are 44px plain text: drag handle (queue) or number-or-art leading, 13px title, 11px gray artist/duration, hairline divider at 8% white, ellipsis-only hover (favorites moved into the row menu; heart remains in player/Now Playing). Theme sizes: title 26, body 13, caption 11. Lyrics keep full-height scroll; their corner controls (toggle + offset menu) float as an overlay region.
- **Alternatives rejected:** Keeping a slimmed toolbar panel (user: replace it); framework Slider for capsule progress (bloated thumb per user); heart button on rows (user: number/title/duration/"..." only); fixed 220px sidebar (spec ~20% of window).
- **Consequences:** Page actions live in headers (Clear/Delete/Offset) instead of the old toolbar trailing cell; Enter still searches from anywhere; Ctrl+F focuses the sidebar field (no-op when collapsed). Folder indices unchanged. Verified: 11/11 tests (headless coordinates recalibrated: search click y94, handle drag (258,205), ellipsis menu remove/undo), GUI screenshots (init/search/hover/volume-hover/Favorites/empty playlist header + pills/Lyrics corner/Narrow/Queue), clippy clean. Populated-playlist cover branch not GUI-visible (user's playlists are empty; placeholder branch verified, image branch identical to other cover code). Arch/media-keys live still pending.
- **Affects:** `src/main.rs` (layout/headers/flags), `src/player.rs` (capsule rewrite), `src/rows.rs` (44px rows, seek_line, soft pills), `src/sidebar.rs` (search top, 28px rows, tiny art), `src/views.rs` (44px list, page_header), `src/now_playing.rs` (glyph transport, seek line, red artist, queue button, toggle), `PLAN.md`, `ARCHITECTURE.md`, `README.md`.

### DEC-0016: Buffered stream playback with resume, bounded recovery, no audio-thread network I/O
- **Date:** 2026-12-18
- **Status:** Accepted
- **Decided by:** User (one-shot master prompt: fix the mid-song cut-outs and restart-from-zero bug)
- **Context:** The old `RangeReader` did blocking HTTP inside `read()`, which rodio pulls from the cpal audio callback thread (verified: `rodio-0.23.0/src/stream.rs:522-531` -> `mixer.rs:150-157` -> `decoder/symphonia.rs:300-313`). A dying stream ended early, and the fallback path reloaded the source at 0:00 (file reopen always starts at zero), then reset seek/history/lyrics. `.expect("open default audio device")` panicked without hardware.
- **Decision:** Network fetching moved to a provider-owned tokio task filling a shared spool buffer (`src/stream.rs`: range map, condvar, retry/backoff, URL re-resolve on 401/403/410); the decoder reads only local data. A pure transport module (`src/transport.rs`) owns the state machine (Idle/Loading/Buffering/Playing/Paused/Reconnecting/Ended/Failed), end classification (real/early/unknown within 2 s), a 3-attempt recovery budget with backoff, buffering hysteresis, and a ResumePoint applied exactly once after a source switch. Recovery prefers whole-file download when nothing has played yet or after a second failure. Audio device opening returns an error instead of panicking; device loss preserves position. Duration falls back to the decoder's total_duration.
- **Alternatives rejected:** Keeping the blocking reader with a bigger timeout (still stalls the callback thread); restarting the source and seeking by UI position only (loses history/lyrics/queue semantics and races the decoder); unbounded retries (loops forever on a dead URL).
- **Consequences:** The audio thread never performs network I/O; it may wait briefly on the local spool when starved, which the UI shows as Buffering and the controller pauses into. Ranged CDN 403s can still happen (observed intermittently today); the download fallback covers them. `.stream` spool files live in the cache dir and are not yet counted by the cache cap.
- **Affects:** `src/audio.rs`, `src/stream.rs`, `src/provider.rs`, `src/playback.rs`, `src/transport.rs`, `src/main.rs`, `src/logging.rs`, `PHASE0.md`, `ARCHITECTURE.md`, `PLAN.md`.

### DEC-0017: App design tokens, motion tokens and a versioned settings file
- **Date:** 2026-12-18
- **Status:** Accepted
- **Decided by:** User (one-shot master prompt: design system, Settings page, dark window chrome)
- **Context:** Screens used ad-hoc numbers and colors; there was no settings surface; the Windows caption was forced light by a manual DWM call even in a dark app.
- **Decision:** `src/theme.rs` holds spacing/radii/type scale, role palettes for light and dark, and a global accent used by plain-painted code. `src/anim.rs` holds spring motion tokens (fast/base/slow) honoring Reduce motion. `src/settings.rs` persists `settings.json` (versioned, `#[serde(default)]` everywhere, migration + sanitize, atomic save, `.bak` on corruption); `src/settings_page.rs` is the Settings UI (appearance, playback, audio, lyrics, storage, shortcuts, system, about/diagnostics, reset). The native title bar follows the theme through rust-glass (`title_bar_follows_theme`, `title_bar_colors`) instead of a manual always-light DWM override.
- **Alternatives rejected:** Keeping constants inline (drift); one giant settings struct in `library.json` (mixes data with preferences and complicates backup/import); leaving the DWM override (caption never dark).
- **Consequences:** Accent/theme/motion/reduce-transparency/density/scale apply live; download-folder changes apply on next launch (documented in the page). Some older screens still use literal colors; the palette adoption is partial and tracked.
- **Affects:** `src/theme.rs` (new), `src/anim.rs` (new), `src/settings.rs` (new), `src/settings_page.rs` (new), `src/main.rs`, `src/sidebar.rs`, `src/player.rs`, `src/rows.rs`, `src/lyrics.rs`, `src/views.rs`, `ARCHITECTURE.md`, `README.md`.

### DEC-0018: UX round 6 - player capsule, sidebar rail, lyrics margins, duplicate collapse
- **Date:** 2026-12-18
- **Status:** Accepted
- **Decided by:** User (one-shot master prompt screenshots review)
- **Context:** The capsule had no time labels, an ungrabable progress line, an icon-only volume, and identical repeat states; the sidebar carried a shortcuts blob and a mystery glyph; lyrics touched the right edge and were white-on-white in light mode without artwork; search/queue showed near-duplicates.
- **Decision:** Capsule is two rows (transport centered, title stack left, trimmed actions right; elapsed/seek-with-hover-preview/total below), with a prominent play button that morphs, a repeat "1" badge, a volume popover (slider + mute), a sleep-timer menu and Buffering/Reconnecting labels. Sidebar collapses to an icon rail below 760 pt, has a search field with a clear button, a sliding selection highlight, Settings pinned at the bottom, and no shortcuts blob (they live in Settings and the `?` overlay). Rows reserve a favorite slot (filled accent when saved, outline on hover) and one ellipsis menu; dividers match the highlight. Search results and queue additions collapse near-duplicates by normalized title+artist and duration within 2 s. Lyrics get side margins, theme-aware text (white only over the dark artwork backdrop) and full-width scrims. Content fades under the capsule.
- **Alternatives rejected:** A third player row (taller chrome over content); keeping the shortcuts footer (the owner asked for it gone); dedupe by video ID only (re-uploads still duplicate).
- **Consequences:** Folder indices shift (Settings = 7, playlists base = 8; Ctrl+1..8). Hover-only affordances remain pointer-only; keyboard list navigation and focus rings on custom rows are still open.
- **Affects:** `src/player.rs`, `src/sidebar.rs`, `src/rows.rs`, `src/lyrics.rs`, `src/main.rs`, `src/library.rs`, `src/track.rs`, `src/views.rs`, `src/transport.rs`, `README.md`, `PLAN.md`.

### DEC-0019: Sidebar compact rail morphs with the collapse; lyrics wrap cache quantized for animation
- **Date:** 2026-12-18
- **Status:** Accepted
- **Decided by:** User (compact icons too tiny; F-key immersive transition laggy/choppy)
- **Context:** The 64pt rail used 15pt icons in 28pt rows, and pressing F re-wrapped and re-blurred every lyric line on every frame of the sidebar spring, causing visible choppiness.
- **Decision:** Rail width is a single constant (RAIL_W = 72 in src/main.rs). As openness goes 1->0, nav rows grow 28->40pt, icons grow 15->20pt, icons slide to the row center, and the selection highlight morphs in width/height with the row. Lyrics wrapping is cached (LyricsWrapCache, keyed by track/quantized-width/line-count/word-setting; width quantized to 16pt steps so hits survive the spring) and offscreen lines are culled before shaping/painting/blur (heights still allocated for scroll math).
- **Alternatives rejected:** A fixed larger rail icon size (pops on collapse instead of following it); exact-width cache key (misses every frame while the sidebar springs); virtualizing the whole lyrics list (scroll math complexity for a smaller win).
- **Consequences:** Row breaks can differ from the drawn width by <16pt during animation (settles exact). The drag-to-hide rubber band and compact snap thresholds reference RAIL_W — change the constant, not the literals.
- **Affects:** `src/sidebar.rs`, `src/main.rs`, `src/lyrics.rs`.

### DEC-0020: Codebase-scan triage — sidecar lyrics, Ended seek, recovery honesty, per-frame costs
- **Date:** 2026-12-18
- **Status:** Accepted
- **Decided by:** User (summoned @codebase-scan after the DEC-0019 build; scan findings verified by reading code before fixing)
- **Context:** The scan found confirmed broken paths: downloaded-track .lrc sidecars were skipped on the file-load success path (previous track's lyrics could show, offline sidecars unreachable); the immersive queue drawer leaked into non-immersive lyrics and was a dead button in narrow layout; Ended-state seeking was wrong in seek_by/prev/lyrics surfaces; the buffer-ahead slider could never beat the fetcher's 1MiB floor (entire range inert); recovery backoff was computed and discarded; a stream dying while paused auto-played after recovery; plus per-frame home_picks/artwork-clone/device-enumeration/lyrics-clone costs. DEC-0019 wording also drifted: wrap-width quantization is permanent (keyed at the rounded width), and the 140/48 drag thresholds intentionally remain literals (they are gesture thresholds, not the rail width).
- **Decision:** Load sidecars before the early return and key 'already have lyrics' solely on lyrics_for_id. Gate the immersive drawer to immersive wide lyrics, reset its flag whenever not immersive, and make the narrow queue button navigate to Queue. Centralize Ended seeking in playback::seek_ended (reload + resume-captured target, applied sync or via on_source_ready). Honor recovery backoff with a due-time gate (recovery_due/flush_recovery_retry). Buffer-ahead converts at 256KiB/s with the fetcher floor lowered to transport::RESUME_AHEAD. ReconnectStarted from Paused records paused intent. Sidebar highlight sizes from the selected row and paints on the pinned Settings row. Cut per-frame work: home_picks behind an input fingerprint on Home only, artwork scans collect ids (TrackItem cloned only when requested), devices enumerated per Settings visit, lyrics stored as Rc<LyricsData>. Remove dead fields (lyrics_last_offset, buffering_paused, settings_dirty, StreamBuffer.url_generation, Playlist.id, DownloadRecord.downloaded_at) and dead duplicated toggle/badge logic in now_playing.
- **Alternatives rejected:** Tiny patches per surface for Ended seek (the five copies had already drifted — that is how the bugs arose); dropping the buffer-ahead slider (now effective with honest units); keeping a permanent quantized-width apology in DEC-0019 (superseded by this entry's note; entry left unedited per append-only rules).
- **Consequences:** Wrap-cache key now includes font scale, so size changes rewrap once. seek_ended on the async-download path lands via the existing resume machinery. Dead persisted fields simply stop being written; old JSON values are ignored on load. Theme tokens with no readers remain reserved per DEC-0017.
- **Affects:** `src/playback.rs`, `src/lyrics.rs`, `src/main.rs`, `src/sidebar.rs`, `src/provider.rs`, `src/transport.rs`, `src/settings_page.rs`, `src/now_playing.rs`, `src/player.rs`, `src/library.rs`, `src/logging.rs`, `src/media.rs`, `src/stream.rs`, `ARCHITECTURE.md`, `README.md`.

### DEC-0021: MIT license for the code; vertical rail player replaces the capsule in the compact sidebar
- **Date:** 2026-12-18
- **Status:** Accepted
- **Decided by:** User
- **Context:** The repo had no LICENSE. In the compact rail the bottom of the sidebar was dead space and the only player was the horizontal capsule in the content column, which is far from the nav controls and wastes the rail width.
- **Decision:** License the source under MIT (standard text, Copyright (c) 2026 oopylo contributors); the license covers code only, not the unofficial YouTube source or audio (README legal unchanged on that). When the sidebar is settled in the compact rail (persisted rail width or narrow-window forced rail), a vertical player occupies the reserved bottom zone of the rail (artwork → title/artist → seek → elapsed/total → large play → prev/next → shuffle/repeat, all with tooltips), grows in over the second half of the collapse (zone reservation scales with openness), and the horizontal capsule crossfades out on the same openness curve (capsule_t), including the content bottom inset.
- **Alternatives rejected:** GPL/AGPL (heavier obligations than wanted for a personal client; MIT chosen for comfort); keeping the capsule plus a mini duplicate in the rail (two players fighting over seek state); showing the rail player whenever the rail is merely narrow during animation (zone keyed to the settled target avoids pops on expand).
- **Consequences:** Volume/sleep/favorite stay in the capsule, so they are reachable by expanding the sidebar or on pages where the capsule shows. The rail zone (244pt) reduces the nav scroll viewport in the rail. Narrow-window users now always get the rail player.
- **Affects:** `LICENSE` (new), `src/sidebar.rs`, `src/main.rs`, `README.md`, `ARCHITECTURE.md`, `DECISIONS.md`.

### DEC-0022: Sibling override is a provider-side source mapping persisted in library.json
- **Date:** 2026-12-19
- **Status:** Accepted
- **Decided by:** User (approved improvement plan, Tier A4) + agent design
- **Context:** PLAN.md section 7 rule 3 wants an "other versions" picker whose choice is saved as an override. Two designs were possible: replace the track identity everywhere, or map only the source used for playback.
- **Decision:** `TrackOverride { from_id, to }` entries live in `library.json` (`overrides`, `#[serde(default)]`). The provider keeps a map replaced by `Command::SetOverrides` and uses the effective id for stream resolution, the URL cache, spool/cache file names, and downloaded content. Track identity in the UI, queue, history, lyrics and download records stays the original. The picker is the row menu's "Other versions" modal; candidates are same-song entries from search results, browse pages, home picks, queue, favorites, history, playlists, downloads, the current track, and the related-songs cache. Setting B as A's source drops any A-as-B's-source mapping, so no cycles.
- **Alternatives rejected:** Swapping the `TrackItem` in queue/favorites/history/playlists (identity churn: highlights, history, lyrics and downloads are all keyed by video id); applying the override only at UI play time (stream events carry the source video id and are checked against the current track, so a mismatch aborts the buffer).
- **Consequences:** A downloaded file keeps the original id (library identity) while its content comes from the chosen source; changing the override after a download does not re-download automatically. Old cache entries under the original id are ignored and evicted by the cap eventually. The override applies on the next source open, never mid-playback.
- **Affects:** `src/provider.rs`, `src/library.rs`, `src/main.rs`, `src/rows.rs`, `src/playback.rs`.

### DEC-0023: Arrow keys navigate the track list; Ctrl+arrows keep volume
- **Date:** 2026-12-19
- **Status:** Accepted
- **Decided by:** Agent proposal, part of the user-approved Tier B1 (keyboard list navigation)
- **Context:** rust-glass reserves Tab for its own widget-focus cycling (`Context` consumes `Key::Tab` before the app sees it), so Tab cannot enter the list. Plain Up/Down already meant volume. DEC-0018 listed keyboard list navigation as an open gap.
- **Decision:** On pages with a track list, plain Up/Down focus and move a row (ring in the accent color), Home/End jump, Enter plays the focused row, Esc leaves the list. Ctrl+Up/Down keep changing volume, and on pages without a list plain arrows keep their old volume meaning. Scope is the main list of Home, Search (songs), Favorites, History, Downloads, Playlists, Album and Artist pages; the Queue, Now Playing Up next, and the lyrics queue drawer stay pointer/drag-only for now.
- **Alternatives rejected:** Requiring Tab to enter the list (impossible: framework consumes it); a dedicated key like `j`/`k` (less discoverable, another shortcut to document); taking arrows for the list everywhere (would silently remove volume from Settings/Lyrics).
- **Consequences:** The focused row auto-scrolls into view using the previous frame's scroll offset. README and the Settings shortcut table document the new meaning. Focused-row index resets on page change.
- **Affects:** `src/shortcuts.rs`, `src/playback.rs`, `src/main.rs`, `src/rows.rs`, `src/views.rs`, `src/settings_page.rs`, `README.md`.

### DEC-0024: No separate mini player (Tier B2 evaluated and cut)
- **Date:** 2026-12-19
- **Status:** Accepted
- **Decided by:** Agent evaluation under the user-approved improvement plan (PLAN.md: "mini/compact player state if cheap", "evaluate cost spike before committing")
- **Context:** The plan left a mini player conditional on being cheap. The app already has a floating capsule player (transport, seek line with hover preview, volume popover, sleep timer) on every page, a vertical player in the compact sidebar rail, and OS media controls (SMTC/MPRIS) for the flyout.
- **Decision:** No third mini-player state is built. The capsule plus the rail player are the compact players; Tier B2 is closed as not needed.
- **Alternatives rejected:** A picture-in-picture overlay player (duplicates the capsule, fights it for seek state and bottom inset); a separate "mini mode" toggle (no user need demonstrated, adds a state machine branch for no new capability).
- **Consequences:** Nothing coded. Revisit only if a concrete use case appears (for example a fullscreen-only mode that still needs transport).
- **Affects:** none (decision only).

### DEC-0025: Palette contrast is measured against WCAG; accents tuned into the pass band
- **Date:** 2026-12-19
- **Status:** Accepted
- **Decided by:** Agent implementation of the user-approved Tier B5 (DEC-0007 noted contrast was judged by eye, unmeasured)
- **Context:** No numeric contrast check existed. Measuring the light and dark palettes found three preset accents below the 3:1 non-text floor on at least one surface (Green 2.96:1 on light, Orange 2.81:1 and Yellow 2.95:1 on dark), and white `on_accent` on the Red accent was only 3.66:1 for normal-size text.
- **Decision:** `theme.rs` gains `rel_luminance`/`contrast_ratio` and a test asserting, for both themes and every accent preset on `surface` and `surface_raised`: primary text >= 7:1, secondary >= 4.5:1, tertiary/accent/danger/success >= 3:1, and `on_accent` on the accent >= 4.5:1. `on_accent` is now black or white by the accent's luminance (crossover at 0.179) instead of always white. The Orange, Yellow and Green preset hexes were moved into the luminance band that passes on both light and dark surfaces.
- **Alternatives rejected:** Lowering the thresholds to fit the existing colors (the measurement would then prove nothing); keeping white `on_accent` for aesthetics (fails AA on red, far worse on yellow).
- **Consequences:** The play button and other accent fills now use dark glyphs for bright accents. Changing an accent preset or a palette role can now fail the test - that is the point. Material/glass alpha surfaces are not measured (only opaque roles).
- **Affects:** `src/theme.rs`, `src/settings.rs`.

### DEC-0026: Queue and Now Playing Up next rows join keyboard navigation
- **Date:** 2026-12-20
- **Status:** Accepted
- **Decided by:** User (reliability/UI overhaul plan: accessibility audit asked for focus rings on Queue and Up next)
- **Context:** DEC-0023 left the Queue, Now Playing Up next, and the lyrics drawer pointer/drag-only. The accessibility audit flagged the missing focus path as high severity: those lists draw the same `track_row`, so the ring and activation plumbing already exist, only the folder mapping was excluded.
- **Decision:** `row_kind_for_folder` maps `F_QUEUE` and `F_NOWPLAYING` to `RowKind::Queue`, and `current_list_len` returns the queue length for both. Arrow/Home/End move `list_focus` over queue indices, Enter plays the focused queue entry, Esc leaves, and a shared `views::scroll_focused_into_view` keeps the focused row visible (using the previous frame's row centers). The lyrics queue drawer remains pointer-only (it is a transient overlay, not a page).
- **Alternatives rejected:** Leaving Queue/Up next pointer-only (audit's HIGH; no technical blocker remained); adding a separate queue-focus state (the existing `list_focus` already addresses rows by index and queue actions already go through `apply_row_action(RowKind::Queue, ..)`).
- **Consequences:** Queue drag-reorder still works; focus is index-based so a queue mutation can move the ring to a different song until the next arrow press. Now Playing focus addresses queue indices, including entries before the Up next start (Enter then restarts that entry).
- **Affects:** `src/playback.rs`, `src/main.rs`, `src/now_playing.rs`, `src/views.rs`, `src/shortcuts.rs`.

### DEC-0027: Lyrics provider chain - word-sync sources first, all free and keyless
- **Date:** 2026-12-20
- **Status:** Accepted
- **Decided by:** User (asked for more word-by-word providers that are free and need no sign-in or key; approved the plan and `roxmltree`)
- **Context:** Lyrics came only from LRCLIB, which returns word timings only when its `lyricsfile` (with `hasWordSync`) exists. Live checks on 2026-12-20: LastWave's `/v1/lyrics` returned word-level JSON for a mainstream English song with no key; AMLL's TTML API answered keyless searches (community DB of ~3.5k TTML files with word timings); lrcmux advertises keyless aggregation but its endpoint docs were not confirmed. TTML is XML, and the project had no XML parser.
- **Decision:** Fetch word-synced lyrics through a chain, in order: LRCLIB (`lyricsfile`) -> LastWave Lyrics API (`clashgram.org/v1/lyrics`, User-Agent required) -> AMLL TTML API (`api.amll.dev/v1/lyrics/search` then `/get`). The first source with word timings wins; the first line-synced or plain result is kept as fallback. Every request carries `oopylo/0.1` as User-Agent and a 5 s timeout; HTTP 429 stops that provider for the track. TTML is parsed with `roxmltree` 0.21 (read-only XML tree). Enhanced-LRC word tags (`<mm:ss.xx>`) are parsed and written back into downloaded `.lrc` sidecars, so word timings survive offline.
- **Alternatives rejected:** Musixmatch richsync (API key/commercial); Genius (no timing, token required); direct KuGou KRC / NetEase YRC scraping (extra search + custom decode, most brittle); lrcmux (endpoint not verified at decision time - can be added later as another chain entry).
- **Consequences:** Lyrics quality/coverage now depends on three third-party services, each able to change or rate-limit without notice; the chain degrades to line/plain, never to an error. Matching uses normalized title/artist containment, so a same-named different artist can still slip through the first item fallback. All sources are unofficial aggregators; lyrics remain the rights holders' content.
- **Affects:** `src/provider.rs`, `Cargo.toml` (`roxmltree`), `ARCHITECTURE.md` sections 2/7/10/14.

### DEC-0028: Home discovery is preference-based, variant-aware and seeded
- **Date:** 2026-12-20
- **Status:** Accepted
- **Decided by:** User (reported Home should be preference-shaped, not history-based, and should never surface a remix variant like "Deja Vu (Workout Remix)" for a saved song; approved plan, chose "no Jump Back In")
- **Context:** `library::home_picks` scored listening history first (recency up to 3.0) and deduped only by exact title+artist+duration, so derivative uploads appeared as separate picks. `home.rs` had been written but was never declared in `main.rs`, so Home still used the old flat list.
- **Decision:** New pure `src/discovery.rs` computes a taste profile from explicit saves only (favorites 3.0, downloads 2.0, playlist tracks 1.5, queue 0.5) - listening history is never a ranking input, only an exclusion list (last 10 plays, current track, failed skip ids). Candidates are the saved tracks plus provider related-songs expansion (at most 3 favorite seeds per session, results keyed by seed) and are collapsed by variant detection: same normalized base title (brackets and ` - qualifier` stripped) and (same artist, duration within 5 s, or a remix/cover/live-style marker). Ordering is a seeded weighted sample without replacement, with a Discovery slider flattening the weights. `HomePrefs` (shelf toggles, cards per shelf, variety) persist in `settings.json` under Settings > Appearance > Home; a Reshuffle button changes the seed nonce. The history-based "Jump Back In" shelf is removed.
- **Alternatives rejected:** Keeping history in the score with a lower weight (user explicitly wants preferences, not history); real genre metadata (TrackItem carries no genre; the related-songs graph is the available similarity signal); fixed top-N ordering (repeats the same page every time); keeping Jump Back In as a toggle (user said no).
- **Consequences:** Similarity is artist/related-graph based, not true genre tags. Related expansion needs the network and fails soft (saved tracks still fill Home). Exclusion is capped at 10 recent plays so a small library never empties Home. A variant saved directly by the user is kept (it is the highest-scored member of its group).
- **Affects:** `src/discovery.rs` (new), `src/home.rs`, `src/main.rs`, `src/library.rs` (`home_picks` removed), `src/settings.rs`, `src/settings_page.rs`, `ARCHITECTURE.md`.

### DEC-0029: Lyrics sources are user-ordered and user-filtered
- **Date:** 2026-12-20
- **Status:** Accepted
- **Decided by:** User (asked to customize the lyrics provider in the lyrics UI or its settings page)
- **Context:** DEC-0027 fixed the chain order in code. The user wants to choose which sources are used and in what order.
- **Decision:** `LyricsSettings.providers: Vec<LyricsProvider>` (`Lrclib`, `Lastwave`, `Amll`) persists the order. Settings > Lyrics > Sources lists them with up/down/remove and add buttons. The order travels with each lyrics request (`Command::Lyrics(track, order)`) and each download (`Command::DownloadTrack(track, order)` for its sidecar), so `fetch_lyrics` tries exactly that order; the first word-synced result wins and the first line/plain result stays as fallback. An empty list means all sources in the default order (lyrics are never disabled by this setting).
- **Alternatives rejected:** A single "provider" dropdown (loses the chain fallback); provider reading settings directly (the provider thread has no settings access; passing the order per command keeps it a pure boundary).
- **Consequences:** Reordering takes effect on the next lyrics request, not the current track. Removing every source silently restores all of them (sanitize) - a deliberate "never break lyrics" choice.
- **Affects:** `src/settings.rs`, `src/settings_page.rs`, `src/provider.rs`, `src/playback.rs`.

### DEC-0030: Home shows at most one card per artist; related seeds come from saved things then the queue
- **Date:** 2026-12-20
- **Status:** Accepted
- **Decided by:** Agent fix after user reported "Made For You" filled with one obscure artist
- **Context:** User library had 0 favorites, 57 queued tracks and 18 plays of one hardstyle act. Every queued track by that act raised its artist weight, so the Made For You shelf was five cards of the same artist. Related expansion was also seeded only from favorites, so with none it never ran.
- **Decision:** `preference_picks` keeps one card per artist (highest score wins; `discovery::same_artist` normalizes comma-joined artist strings). The taste artist score is capped at 3.0 so repetition cannot snowball past a favorite. Related seed selection uses favorites, then downloads, playlist tracks, and queue tracks (one per artist), still capped at 3 seeds per session, and only the first 8 related results per seed are kept (search relevance order).
- **Alternatives rejected:** Removing queue tracks as candidates (leaves Home empty for queue-only users); recommending exactly the queue (not a recommendation); using history to rank (rejected earlier by the user).
- **Consequences:** A very prolific artist appears once per Home visit. "Popularity" is approximated by search relevance order, not a real popularity metric.
- **Affects:** `src/discovery.rs`, `src/main.rs`.

### DEC-0031: Home feed rebuilt Spotify/YTM-style - history shapes taste, never recommendations
- **Date:** 2026-12-20
- **Status:** Accepted
- **Decided by:** User ("scrap the existing made-for-you mechanics and make a new one that is evenly better and evenly like Spotify or YouTube Music")
- **Context:** The previous picks scored saved tracks only and expanded related radio from saved/queued artists. With a real library (0 favorites, 57 queued, 61 history entries) the shelf was one obscure artist repeated. Real recommenders learn from listening history; the earlier "never use history" rule (DEC-0028) left the recommender blind.
- **Decision:** `discovery::build_feed` replaces `preference_picks`. Taste = favorites 3.0 + downloads 2.0 + playlist tracks 1.5 + queue 0.4 + recency-decayed history plays (1.0 -> 0.3 across the list), capped at 6.0 per artist. Played tracks are excluded from recommendations unless they are favorites/downloads - history shapes taste but is never echoed back. Related-radio batches expand the top 4 taste artists (`related_seeds`, one track per artist), keep the top 8 results each, and become "Because you like <artist>" shelves (max 2). Scoring mixes 0.65 normalized affinity + 0.35 source merit, with a seeded jitter whose amplitude is the Discovery setting. Variants and duplicate artists collapse before the `cards_per_shelf` cut.
- **Alternatives rejected:** Keeping history out of taste (the blind recommender above); collaborative filtering (no server or multi-user data); a real popularity metric (the source gives none - search relevance order is the proxy); showing only saved tracks (not a recommender).
- **Consequences:** History now influences what Home suggests by artist, which reverses the earlier user rule; it never brings back an already-played track. "Popular" remains approximate. Because shelves depend on network related batches and appear only when those arrive.
- **Affects:** `src/discovery.rs`, `src/main.rs`, `src/home.rs`.

### DEC-0032: An explicit track pick anchors the queue (drops the old heard-history walk)
- **Date:** 2026-12-20
- **Status:** Accepted
- **Decided by:** Agent fix after user reported that picking a song in the queue "resets the queue"
- **Context:** With shuffle off, `next_track` first followed the heard-history cursor (`stack_cursor` over `play_stack`) before the queue, so after clicking a queue row the next song could come from an older walk instead of the row after the pick; with shuffle on, a stale shuffle bag did the same. The queue itself was never modified, which is why the report sounded like a reset.
- **Decision:** `anchor_to_selection()` (clears `stack_cursor`, invalidates the shuffle bag) runs on explicit picks: `apply_row_action(Queue, Play)` and `play_found_track`. Next then continues from the picked position in queue order (or a freshly generated shuffle bag excluding it); Previous falls back to the queue position instead of the old heard stack.
- **Alternatives rejected:** Keeping the heard-history cursor after a jump (Next ignores the visible queue); clearing the queue (the reported symptom, but destructive and wrong).
- **Consequences:** After an explicit jump, Previous no longer walks the pre-jump heard history. Regression test `picking_a_queue_row_keeps_the_queue_and_continues_it`.
- **Affects:** `src/playback.rs`.

### DEC-0033: Related batches mix the artist's own catalog with radio; popularity is cross-batch presence
- **Date:** 2026-12-20
- **Status:** Accepted
- **Decided by:** User (queue/Home should feel random but anchored to listened songs and popular artists); agent implementation
- **Context:** `Command::Related` only searched "<artist> radio", whose tail is deep cuts by unknown acts, and Home/smart queue consumed that list in fixed order. The source exposes no play counts (only album/artist metadata and artist subscribers), so real popularity numbers are unavailable.
- **Decision:** The Related task now runs two searches - the artist's own name (their catalog in relevance order) and "<artist> radio" - and `merge_related` interleaves them (own entry first each round), dedupes and drops the seed. Cross-batch artist presence (`discovery::artist_presence`) feeds 15% of a Home candidate's score as the popularity/centrality proxy. Smart-queue additions rotate the batch by a moment-dependent offset instead of always taking the first five.
- **Alternatives rejected:** Fetching each artist page for subscriber counts (2 extra network calls per candidate); a real popularity API (none in the stack); pure random additions (user still wants it tied to what they listen to).
- **Consequences:** Batches are half the artist's catalog and half similar artists; obscure acts still appear but no longer dominate. Popularity remains approximate, and Home rotation is seeded (Reshuffle or the next day changes it).
- **Affects:** `src/provider.rs`, `src/discovery.rs`, `src/main.rs`.

### DEC-0034: Replaying a song requests a fresh rotated related batch (smart-queue guard resets per start)
- **Date:** 2026-12-20
- **Status:** Accepted
- **Decided by:** User (replaying the same song must change the Queue)
- **Context:** `smart_queue_for_id` was set when Smart Queue requested related songs and never cleared, so replaying the same track sent no new request and the queue received the identical additions. DEC-0033's rotation used the arrival time, which can repeat within a second.
- **Decision:** The guard clears in `on_playback_started`, so every (re)start may request once. `Command::Related` carries a monotonic `round`; the provider rotates the merged batch by `round` before returning, so successive replays lead with different tracks. Smart Queue still adds at most 5 not-yet-queued tracks and only when Up next has ≤ 1 track.
- **Alternatives rejected:** Random shuffling of additions at the client (non-reproducible, untestable); adding tracks regardless of queue length (queue spam).
- **Consequences:** A finite batch is exhausted after a few replays of the same song; the queue then stays until a new seed or batch arrives. Rotation is deterministic and unit-tested (`merge_related_interleaves_and_dedupes`).
- **Affects:** `src/provider.rs`, `src/main.rs`, `src/playback.rs`.

### DEC-0035: Playing from a playlist replaces the queue; Smart Queue refills up to 20 and leads with the artist
- **Date:** 2026-12-20
- **Status:** Accepted
- **Decided by:** User (queue should show the artist's song next, smart queue should hold up to ~20, and playing a playlist song should queue only that playlist)
- **Context:** Playlist rows went through `play_found_track`, which appends to the existing queue, so the queue kept unrelated songs. Smart Queue added only 5 at the last moment (Up next = 1). Rotation could put a similar artist's deep cut first.
- **Decision:** `play_playlist(index, start, shuffle)` makes the queue exactly the playlist's tracks in order with `start` current; it backs the playlist row click and the header Play/Shuffle pills (shuffle picks a random start and turns shuffle on). Smart Queue now refills when Up next has <= 5 tracks and adds up to 20 (the provider batch cap). `merge_related` always hoists a track by the seed's artist to the front, then rotates the remainder by the request round.
- **Alternatives rejected:** Appending the playlist to the queue (the report); adding only the clicked song (queue then empties); keeping the 5-song refill (runs dry mid-song).
- **Consequences:** Playing one playlist song discards the previous queue (the user asked for exactly this). Smart Queue can grow the queue by 20 per refill; duplicates are skipped. Refill requests stop when the batch is exhausted but are re-issued once per track start.
- **Affects:** `src/playback.rs`, `src/main.rs`, `src/provider.rs`.

### DEC-0036: Optional yt-dlp fallback for stream resolution
- **Date**: 2026-12-21
- **Status:** Accepted
- **Decided by:** User ("just use yt-dlp?" then "yes")
- **Context:** Some stream URLs are restricted by the source (403 at 1 MiB, degraded player responses); investigation showed client choice and range style do not help (ARCHITECTURE.md §11). yt-dlp tracks YouTube's client/signature changes and is the pragmatic resolver. DEC-0004 chose a native provider path partly to avoid a subprocess dependency.
- **Decision:** yt-dlp is an *optional* fallback, detected once by scanning PATH at startup (`find_yt_dlp`). When installed, a failed innertube resolve and a 401/403/410 during streaming re-resolve go through `yt-dlp -g --no-playlist -f "140/bestaudio[ext=m4a]"` (25 s timeout, no console window, m4a only because the decoder has no Opus). When absent, behavior is unchanged and Settings > System says how to install it. No binary is bundled.
- **Alternatives rejected:** Bundling yt-dlp (30 MB per OS, updates go stale); a mandatory Python sidecar (DEC-0004); doing nothing (restricted tracks stay unplayable).
- **Consequences:** Amends DEC-0004's "no subprocess dependency" consequence but not its core (innertube remains primary). Playback of restricted tracks depends on the user's yt-dlp version; a resolution costs 1-3 s on the provider thread.
- **Affects:** `src/provider.rs`, `src/settings_page.rs`.

### DEC-0037: Custom Windows window chrome; Linux keeps native decorations
- **Date:** 2026-12-21
- **Status:** Accepted
- **Decided by:** User ("make a custom window (like the window that has x, square, -)")
- **Context:** The app shipped inside the native title bar (DWM-colored, DEC-0017). The user wants the caption drawn by the app. rust-glass 0.4.0 exposes the winit window only in `window_created` and has no drag/minimize/maximize helpers; `raw-window-handle` 0.6 is already a dependency.
- **Decision:** On Windows the window is made undecorated in `window_created` and `src/titlebar.rs` draws a 34 pt caption bar (wordmark, minimize/maximize/restore/close). Dragging forwards `WM_NCLBUTTONDOWN`/`HTCAPTION` through the HWND so Windows keeps its own move loop (aero snap and double-click maximize included); the buttons call `ShowWindow`/`PostMessage(WM_CLOSE)` so `close_requested` still saves the session. The layout starts below the bar. Linux keeps native decorations and draws no bar (`title_bar_height` is 0 without an HWND), so headless tests keep their exact coordinates.
- **Alternatives rejected:** Drawing a bar while keeping native decorations (double caption); re-implementing window dragging with `SetWindowPos` (feedback loop between cursor position and window movement); custom chrome on Linux before it can be verified on Arch.
- **Consequences:** The window loses the native shadow/caption; Windows 11 corners are rounded best-effort via `DWMWA_WINDOW_CORNER_PREFERENCE`. Resizing rides the invisible `WS_SIZEBOX` border. `Options.title_bar_colors` now has no effect on Windows.
- **Affects:** `src/titlebar.rs` (new), `src/main.rs`.

### DEC-0038: Home quick access is the queue + playlists, never recommendation picks
- **Date:** 2026-12-21
- **Status:** Accepted
- **Decided by:** User ("Sure? if it look good") after the duplicate-content report
- **Context:** The quick tiles took the first four `home_tracks`, the same list the Made For You shelf shows, so every Home visit showed the same songs twice. History was not an option: the user removed Jump Back In and DEC-0028/0031 keep history out of recommendation surfaces.
- **Decision:** Quick tiles show up to four queue entries from the current position, then playlists up to six total. Clicking a queue tile jumps to it exactly like picking a queue row (anchor + start); a playlist tile opens the playlist.
- **Alternatives rejected:** Recently played tiles (reintroduces history on Home against the user's earlier choice); removing the tiles entirely (loses a useful shortcut); leaving the duplication (looks broken).
- **Consequences:** Tiles change as the queue changes; with an empty queue they are playlists only.
- **Affects:** `src/home.rs`.

### DEC-0039: Lyrics font size is a continuous 1-100% setting
- **Date:** 2026-12-21
- **Status:** Accepted
- **Decided by:** User ("the lyrics slider should be not fixed, the user can change it from 1% to 100%")
- **Context:** The size was a four-value enum (Small/Medium/Large/ExtraLarge) stored as a string in settings.json, so the slider could only snap between four looks.
- **Decision:** `LyricsSizePct(u32)` (1..=100) replaces the enum. 100% equals the old Extra Large (1.4x line metrics) so the slider covers everything the enum had; the default is 71% (the old Medium). A custom deserializer accepts the old enum strings so existing settings files keep their choice; the value serializes back as a number.
- **Alternatives rejected:** A percent of the old Medium base (Large/XL would silently shrink); a new field next to the old enum (dead schema weight).
- **Consequences:** Every screen that reads `lyrics.size.scale()` is unchanged. The slider range starts at 1% (unreadably small) exactly as the user asked.
- **Affects:** `src/settings.rs`, `src/settings_page.rs`, `src/lyrics.rs` (reader unchanged).

### DEC-0040: The playhead is source time counted by the DSP, not rodio's output position
- **Date:** 2026-12-21
- **Status:** Accepted
- **Decided by:** User ("if user set audio studio to be fast (sped up or nightcore) the lyrics will adapt and sync itself") + agent diagnosis
- **Context:** rodio's `Player::get_pos` counts OUTPUT samples. The DspSource resampler emits `speed` output frames per source frame, so at 1.25x every consumer of `position()` (lyrics, seek line, end classification, automix remaining time) ran 25% fast and desynced after a seek (rodio resets its counter to the seek target).
- **Decision:** `DspSource` counts consumed INPUT frames in an `Arc<AtomicU64>` (reset to the seek target on `try_seek`); `AudioEngine::position` returns that counter divided by the source sample rate. All consumers keep calling `position()` and now get the song's own timeline, independent of speed, pitch, pause or seek.
- **Alternatives rejected:** Dividing rodio's position by speed (wrong after any seek, and wrong while the speed changes mid-playback); re-implementing the position clock from wall time (pause/buffer handling).
- **Consequences:** Lyrics, the seek bar and end detection stay correct at any Audio Studio speed. The counter is ~3 frames ahead (interpolation lookahead). The outgoing crossfade deck keeps its own counter, so it cannot pollute the active playhead.
- **Affects:** `src/dsp.rs`, `src/audio.rs`; every `audio.position()` consumer (`src/lyrics.rs`, `src/main.rs`, `src/playback.rs`, `src/player.rs`, `src/now_playing.rs`, `src/sidebar.rs`).

### DEC-0041: Smart Queue prefers the YT Music watch-next radio
- **Date:** 2026-12-21
- **Status:** Superseded by DEC-0043
- **Decided by:** User ("i want the queue to be actually smart ... not a queue that has a random song that uploaded by some random shit")
- **Context:** `Command::Related` built its batch from text searches ("<artist>" + "<artist> radio"), whose tail is random uploads. innertube-rs 0.14.1 exposes `get_up_next(video_id, automix)` (the YT Music watch-next panel), i.e. Google's own genre/vibe-aware radio for the song.
- **Decision:** The Related task first calls the watch-next panel and maps its items (seed removed, 45 s..20 min window, near-duplicates collapsed). The seed artist's catalog tops it up and the list rotates per request round. Only when the panel is unavailable does it fall back to the old two-search merge.
- **Alternatives rejected:** Keeping text search only (the complaint); ranking local "most played" artists into the batch (the panel already reflects popularity, and the provider has no library access); using `get_related` (a looser list than the radio panel).
- **Consequences:** Queue additions follow the same radio YT Music would play; they carry no artwork URL (the panel parser exposes none), so those rows show the fallback icon until played. `get_up_next` is an extra network call on the provider thread, replacing the two searches in the common case.
- **Affects:** `src/provider.rs` (`Command::Related` arm, `smart_from_panel`, `merge_smart_queue`, test `smart_queue_prefers_the_watch_next_radio`).

### DEC-0042: Smart Queue serves fresh tracks on every replay (served memory + drift + taste)
- **Date:** 2026-12-21
- **Status:** Accepted
- **Decided by:** User ("scrap this existing queue mechanics, i want if i keep playing the same song the queue should be fucking very different")
- **Context:** DEC-0034 rotated one fixed watch-next batch by round. The panel is deterministic per seed, so a replay re-served the same 20 songs and all were dropped as already queued - the queue did not change.
- **Decision:** The provider keeps session-scoped per-seed served memory. Each `Command::Related` drops already-served tracks, drifts by fetching the watch-next panel of the last served track when fewer than 7 fresh tracks remain, and draws up to 20 with a seeded weighted sample. Local taste (`Taste::top` from the library, sent with the command) weights familiar artists higher without hard-filtering to them; a track by the seed artist still leads when present. When the pool cycles out, the memory resets instead of going silent.
- **Alternatives rejected:** Keeping pure rotation (same membership every replay); plain random shuffle with no memory (can repeat); restricting the batch to taste artists (echo chamber, contradicts DEC-0031's no-echo rule).
- **Consequences:** Successive replays of one song get disjoint batches until the pool is exhausted, then a new cycle. Draws are deterministic per (seed, round, pool). Drift costs one extra panel call only when needed. Taste is a per-request snapshot.
- **Affects:** `src/provider.rs`, `src/discovery.rs` (`Taste::top`), `src/main.rs` (`taste_artists`, both `Command::Related` send sites).

### DEC-0043: Smart Queue uses the YT Music related list (watch-next superseded)
- **Date:** 2026-12-21
- **Status:** Superseded by DEC-0044
- **Decided by:** Agent, after a live probe prompted by the user reporting that the queue still served unrelated songs
- **Context:** DEC-0041 assumed `get_up_next(video_id, automix)` was the YT Music radio. A live probe on 2026-12-21 (Daft Punk "One More Time") showed automix=true fails with "Automix item not found" and automix=false returns a single-item panel holding only the seed. The code therefore fell back to the old text-search radio - exactly the random-upload behavior the user heard. The same probe showed `get_related(video_id)` returns the real YT Music related pool (28 mapped tracks: Martin Solveig, Boney M., OutKast, The Verve, …) carrying artist, album and thumbnail metadata.
- **Decision:** `Command::Related` calls `get_related`, maps `MusicResponsiveListItemNode`s through `smart_from_related`/`smart_from_items`, keeps the DEC-0042 served-memory/drift/taste draw, and keeps the old search merge only as a fallback when the related call fails. Drift uses `get_related` of the last served track.
- **Alternatives rejected:** `get_up_next` (proven broken live); text search (the complaint); restricting the pool to taste artists (echo chamber).
- **Consequences:** Smart Queue additions now carry real artists and artwork. Durations are often absent in the related list, so those rows show `--:--`. The queue's unplayed Smart Queue tail is refreshed on a new explicit pick (`refresh_smart_tail`), so a replay does not inherit the old radio. An ignored live probe (`probe_related_radio`) documents the endpoint.
- **Affects:** `src/provider.rs`, `src/playback.rs`, `src/main.rs`.

### DEC-0044: Smart Queue pages the YT Music automix radio (/next + continuations)
- **Date:** 2026-12-21
- **Status:** Accepted
- **Decided by:** User (angry that the queue still repeated and served unrelated artists; pointed to EchoMusicApp/Desktop's queue mechanics)
- **Context:** DEC-0043's related list is a finite fixed pool (~28 tracks), not a queue, and it never continues. Reading Echo's Go client (`internal/youtube/upnext.go`, `internal/player/player.go`) showed the real mechanic: POST `/next` with `playlistId = "RDAMVM"+videoId`, read the `playlistPanelRenderer`, store the panel's queue playlist id, and page with its continuation (`playlistPanelContinuation` on later pages). Live probes here confirmed it: page 1 = 50 tracks, page 2 = 49 tracks, 0 overlap.
- **Decision:** `fetch_up_next_page` posts `/next` through innertube's public session (YT Music client), follows the automix-preview payload when the first page carries one, and pages per seed with stored `(continuation, playlist id)`. Every Smart Queue request advances that seed's radio page; the unplayed Smart Queue tail is dropped on a new explicit pick. The related list remains the fallback if the radio fails.
- **Alternatives rejected:** Related list only (finite pool, no continuity); text-search radio (random uploads); `get_up_next` (broken live: automix errors, plain panel holds only the seed).
- **Consequences:** Queue additions are the same radio YT Music itself plays and do not repeat across pages (measured 0 overlap). Continuation state is session-only, so a restart begins at page 1. The first page includes the seed, which `merge_smart_queue` drops.
- **Affects:** `src/provider.rs` (`UpNextPage`, `fetch_up_next_page`, `up_next_from_raw`, `post_next`, `find_panel`, `automix_payload`), `src/playback.rs` (`refresh_smart_tail`), `src/main.rs`.

### DEC-0045: YouTube Music joins the lyrics chain as a text-only source; the word engine stays
- **Date:** 2026-12-21
- **Status:** Accepted
- **Decided by:** User ("add more lyrics providers that echomusic have ... see the word-by-word mechanics by echomusic and maybe follow it and make it better")
- **Context:** Echo's lyrics engine (`internal/danklyrics` over the Go `dux-go` library) tries BetterLyrics, Unison, LyricsPlus and LRCLIB (fast), KuGou (slow), plus YouTube Music by video id. oopylo had LRCLIB, LastWave and AMLL. Echo's word model is `Line{At, Words[]}` indexed by binary search with per-word rich-text emphasis; oopylo already stores per-word start AND end, interpolates the clip wipe between them, scales/fades lines by distance, caches wrapping, and parses TTML and enhanced LRC.
- **Decision:** Add `LyricsProvider::YtMusic` using innertube's `get_lyrics(video_id)` (text-only; embedded LRC timestamps are parsed), placed last in the default chain. Keep oopylo's word engine: it already matches Echo's per-word timing and adds the interpolated wipe, so there is nothing to gain by replacing it. The dux-go providers (BetterLyrics, Unison, LyricsPlus, KuGou) are Go implementations; porting them needs their endpoints and could not be verified here, so they are not added.
- **Alternatives rejected:** Replacing the word engine with Echo's binary-search model (oopylo's per-frame cost is already cached and its wipe is richer); adding provider names without working implementations.
- **Consequences:** One more fallback in the chain (plain text never beats a synced source); the Settings > Lyrics > Sources list gains a fourth row.
- **Affects:** `src/settings.rs` (`LyricsProvider`), `src/provider.rs` (`fetch_ytmusic`, chain arm).

### DEC-0046: A "Style" setting - Liquid Glass (default) or Calm
- **Date:** 2026-12-21
- **Status:** Accepted
- **Decided by:** User ("add 2 modes of theme, one is liquid glass and one is calm, for the calm one please see ~/CALMDESIGN.md")
- **Context:** The app has one look: glass panels with the user's accent. CALMDESIGN.md defines a quiet flat system - warm neutrals, a single sage accent, hairline separators, tonal hierarchy instead of borders/shadows, gentle motion.
- **Decision:** `Appearance.style: UiStyle` (`LiquidGlass` default, serde default keeps old files). Calm swaps the palette to the CALMDESIGN tokens (its own sage accent; accent presets and adaptive extraction do not apply), flattens the backdrop, forces reduced transparency, and paints the sidebar/player panels with an optically flat opaque material instead of glass. Settings > Appearance > Theme offers the choice; the accent controls hide while Calm is selected.
- **Alternatives rejected:** Keeping the accent presets with calm neutrals (the document specifies one restrained accent); a second theme system outside `theme.rs` (the framework theme is already configured there); retuning motion springs per style (Reduce motion already exists and motion was not the complaint).
- **Consequences:** Calm is a complete look, not a tint. Framework popups/dialogs become solid via reduced transparency but keep framework colors. The calm palette is covered by the same WCAG contrast test as the glass palettes.
- **Affects:** `src/settings.rs` (`UiStyle`), `src/theme.rs` (`Palette::calm`, `panel_material`, `apply`/`palette`/`backdrop`), `src/settings_page.rs` (Style control), `src/sidebar.rs`, `src/player.rs`.

### DEC-0047: Floating-player Phase 1 fixes — scoped fade, dynamic retry height, equal-wing centering, rail guards
- **Date:** 2026-12-22
- **Status:** Accepted
- **Decided by:** User (audit report listing layout/player bugs + a phased redesign plan; Phase 1 implemented now, Phases 2-4 deferred)
- **Context:** Verified against the current tree: the content fade spanned the full window width and dimmed the sidebar's pinned Settings row; the fixed 84pt bar clipped its own Retry row; the sleep badge had no width budget and its countdown never repainted while paused/idle; left/right wing estimates differed so Play drifted right of center; the seek hover tooltip covered the track; the rail player's prev/next were unguarded with no Retry on failure; artwork radius ignored the concentric rule; title truncation guessed chars-per-point.
- **Decision:** (1) Content fade is scoped to the content column (`main_x..main_x+main_w`). (2) Bar height animates 84pt -> 112pt while `show_retry()` (new shared helper in `playback.rs`, also used by `retry_failed_track()`) so the Retry row always fits. (3) Right-wing width now counts exact spacing plus an 84pt sleep-badge reserve, and the left wing mirrors it (+12 for the center-column slack) so Play is centered at every width. Sleep-active frames request a 1s repaint. (4) Seek tooltip floats 2pt above the drag strip. (5) Rail prev/next get the same `add_enabled` guards and dimming as the bar, and Retry replaces the shuffle/repeat row on failure (same height, so the reserved rail zone never grows). (6) The pinned Settings row gains 6pt breathing room above the panel corner. (7) Artwork radius is `theme::concentric(RADIUS_18, 8)`; player title/artist fit by measured text width (`fit_text` binary search), not a char-ratio guess.
- **Alternatives rejected:** Growing the rail zone for Retry (would permanently shrink rail nav scroll; swapping the row keeps the zone constant); the single-row 62pt/860pt redesign, shared `player_ui.rs` extraction, auto-hide modes, `.council` wiring, and splitting `main.rs` (Phases 2-4 of the report — each needs its own visual/refactor pass; Arch verification still requires the user's Arch run).
- **Consequences:** With a sleep timer on at wide widths the left wing caps at 320pt and Play sits slightly left of center until the badge clears (Phase 2's absolute centering removes this). Shuffle/repeat are unavailable in the rail while a track is failed (Retry owns that row). `cargo fmt` + clippy -D warnings + 84 tests + release build green 2026-12-22; sweep screenshots show centered Play and an unfogged Settings row.
- **Affects:** `src/main.rs` (fade rect, animated `player_h`), `src/player.rs` (wings, sleep reserve/repaint, `fit_text`, artwork radius, shared retry call), `src/sidebar.rs` (guards, Retry row, Settings padding, hover tint), `src/rows.rs` (seek tooltip), `src/playback.rs` (`show_retry`, `retry_failed_track`).

### DEC-0048: Floating bar redesign + shared transport + auto-hide (report Phases 2-3)
- **Date:** 2026-12-22
- **Status:** Accepted
- **Decided by:** User ("continue, don't stop at a phase" — supersedes DEC-0047's deferral of Phases 2-4; DEC-0047's Phase 1 fixes stand)
- **Context:** The audit's Phase 2 wanted a slim centered bar (62pt, ≤860pt, 44pt artwork, dead-center transport, top-edge scrub) and Phase 3 wanted one shared transport implementation plus optional auto-hide/idle modes and automated geometry checks. The two-row 84pt slab could not meet the height/centering targets by tuning alone.
- **Decision:** (1) Bar: single row, 62pt (90pt while Retry shows), width `(main_w-32).clamp(120,860)` centered in the content column, 12pt above the bottom, 44×44 artwork at `concentric(18,8)=10`. (2) Transport is an `in_rect` overlay centered on the bar's exact center (`player_ui::transport_row`), so wing widths can never drift Play again; modes by bar width (Full ≥720 / Compact ≥500 / Mini) trim right actions and shuffle/repeat via the pure `transport_is_full` clearance rule. (3) Scrub hugs the top edge (14pt strip, hover preview below the track via new `seek_line(height, tooltip_below)` params); elapsed/total stay visible in the subtitle (`Artist · 0:42 / 3:20`), stalled state replaces the subtitle inline. (4) Shared `src/player_ui.rs`: `tint`, `TransportView::collect`, individual guarded buttons, morphing `play_button`, `transport_row`, throttled `apply_seek`, and pure layout helpers with unit tests — consumed by the bar, rail player, Now Playing, and immersive lyrics (the latter through a palette clone whose text roles follow the artwork backdrop). (5) Settings > Appearance gains `auto_hide_player` (bar tucks to a 6pt progress pill after 1.5s with the pointer away from the bottom edge; reveals on approach/movement) and `idle_fade_player` (secondary actions dim to 35% after 4s still, hover snaps back); both default off. (6) `.council/taste/_shared.md` populated with the audit's dislikes/non-negotiables; `run.json` window title set to `oopylo` (ocouncil binary/docs are absent in the dev environment, so scenario steps stay at the verified `shot:` syntax — see run.json comment). (7) `headless_player_geometry_invariants` asserts width ≤860, Play centered ≤2pt, sleep badge clear of transport/title, fade x ≥ sidebar right edge, Retry inside the expanded bar (rects captured under `#[cfg(test)]`).
- **Alternatives rejected:** Equal-wing centering from Phase 1 (sacrifices title width and breaks with the sleep badge; the overlay centers by construction); a slim bottom scrub row (cannot fit 62pt with 44pt art); per-surface play buttons (the duplication being removed — morph + dimmed-empty now everywhere, including the rail); auto-hide on scroll velocity (no scroll-velocity signal reaches the coordinator; pointer dwell away from the bottom edge is the available proxy and also covers wheel-scrolling with a stationary pointer).
- **Consequences:** Elapsed/total moved from flanking captions into the subtitle line; the old bottom seek row is gone. Auto-hide does not yet reveal on track change (pointer movement/approach reveals; the pill keeps progress visible meanwhile). During the rail morph the transport overlay follows the morphing rect while fading out, as the flow version did. Verified: 91 tests, clippy -D warnings clean, sweep screenshots (bar, Now Playing, immersive lyrics, rail) inspected.
- **Affects:** `src/player.rs` (rewritten bar), `src/player_ui.rs` (new), `src/main.rs` (bar rect/height, pointer tracking, pill, auto-hide target), `src/settings.rs` + `src/settings_page.rs` (Appearance toggles), `src/rows.rs` (`seek_line` params), `src/sidebar.rs`, `src/now_playing.rs`, `src/lyrics.rs` (shared transport), `.council/`, `src/tests.rs` (geometry test).

### DEC-0049: main.rs split into page modules + tests.rs; menu-flow headless coverage (report Phase 4)
- **Date:** 2026-12-22
- **Status:** Accepted
- **Decided by:** User (same "continue" instruction; Phase 4 of the audit report)
- **Context:** `src/main.rs` was 4,650 lines (~20% of the repo): ~1,020 lines of tests plus the Search and Album/Artist page arms inline in `update`. HANDOFF.md also listed uncovered flows: row-menu Open album/artist clicks, the sibling-override modal, and the M3U UI roundtrip (the last already has `headless_m3u8_export_import_roundtrip` driving the real export menu + `import_library()` merge — verified in `src/tests.rs`, so no new test was needed there).
- **Decision:** (1) Tests move verbatim to `src/tests.rs` (`#[cfg(test)] mod tests;` in main.rs). (2) Search arm -> `src/search_page.rs::draw_search_page`; Album/Artist arms -> `src/browse_pages.rs::draw_album_page/draw_artist_page`; arms in `update` are now one-line calls passing the same locals they used before (behavior identical). `main.rs` drops to ~3,530 lines. (3) New `headless_row_menu_browse_and_sibling` drives the real ellipsis menu: Open album -> `F_ALBUM`, Open artist -> `F_ARTIST`, Other versions -> modal -> candidate click -> `overrides` contains a->a2 and the picker closes (coordinates measured from its saved screenshots, the established recalibration pattern; assertions unchanged).
- **Alternatives rejected:** Splitting `OopyloApp` state or the event drain (state stays in the coordinator by design; the page arms were the separable rendering bulk); hand-copied extraction (mechanical line moves with compiler/test verification instead, backups kept in %TEMP% during the move).
- **Consequences:** Page rendering changes now land in focused files; `SearchCat` is `pub(crate)` for `search_page.rs`. The remaining `main.rs` bulk is state, layout/chrome coordination, event draining, and the other page arms (Queue/History/Downloads/Playlists stay inline — they share the region's outcome plumbing most tightly). Arch Linux verification still requires the user's Arch run (`spikes/ARCH-RESULTS.md`) — not done here.
- **Affects:** `src/main.rs` (mod decls, call sites), `src/tests.rs` (new, moved tests + menu/sibling test), `src/search_page.rs` (new), `src/browse_pages.rs` (new).

### DEC-0050: One Material-3 seek bar suite for every seek surface, customizable in Settings
- **Date:** 2026-12-22
- **Status:** Accepted
- **Decided by:** User (asked for the full Android Material 3 / Expressive seek bar family, applied uniformly and fully customizable with live preview)
- **Context:** `rows::seek_line` was one flat 4px track + dot thumb shared by four surfaces. rust-glass 0.4.0 `Painter` has no polyline/path primitive (only `line` with round ends, fills, arcs), so curved waveforms must be sampled segments. The `Context` provides per-id typed storage (`get/set`) for phase, and springs via `animate`. Settings already load through `migrate` + `sanitize` with serde defaults.
- **Decision:** New `src/seek_bar.rs` owns `SeekOutcome`, `SeekDrawCtx { playing, buffering, settings, calm, reduce_motion }`, the renderer, and pure geometry helpers. `SeekBarSettings` lives in `Appearance` (visual, not behavioral): five styles (Classic, M3, M3Wavy, M3Expressive default, M3Dotted), three thumbs (Pill default, Circle, Hidden), amplitude 1.5-6, wavelength 16-56, speed 0-3, thickness 2-5, thumb gap 0-8, plus stop-dot, flatten-on-pause, flatten-on-drag and buffering-animation toggles; `sanitized()` clamps on load. Waves are `line()` samples every `(wavelength/8).clamp(3,6)`pt, phase accumulated per widget id (speed changes never jump), amplitude springs toward 0 on pause/drag per settings, tapers over the last 8pt before the thumb gap, and is hard-clamped to `(height - thickness - 2)/2`; narrow widths soften it. Repaints are requested only while a wave or shimmer actually animates and never under reduce-motion (phase freezes). Calm softens amplitude by 0.65 and relies on the sage palette. The floating player's scrub is inset to start after the 44pt artwork on a 16pt strip so tall pills and wave peaks cannot collide with art/title/transport. Settings > Appearance > Seek bar shows a live draggable preview (session-only Playing/Paused/Buffering toggle; not persisted), style radio rows with descriptions, conditional sliders/toggles, four presets and reset.
- **Alternatives rejected:** Styles as separate widgets per surface (drift); seven-segment "Android 13 squiggle" exact bitmap reproduction (no reference assets; a sine with the M3 feel is the verifiable approximation); a gradient-based shimmer (hard-edged two-stop gradients cannot fade both sides, so nested fills instead); keeping the wave at full amplitude in the 44pt rail (spiky and illegible); persisting the preview's simulated state (it is a preview, not a setting).
- **Consequences:** Every seek surface changes look by default (M3 Expressive + pill). The M3Wavy/M3Expressive distinction is thickness/gap/dot emphasis plus thumb, not a different wave engine. Wave drawing costs up to ~250 line pushes per wide surface per animated frame (step floors at 3pt; the headless tests do not animate continuously). `settings.json` gains `appearance.seek_bar`; old files load with defaults (tested). Tooltip placement stays `tooltip_below`-driven per surface.
- **Affects:** `src/seek_bar.rs` (new), `src/settings.rs` (`SeekBarSettings`, enums, sanitize, tests), `src/settings_page.rs` (Seek bar card), `src/rows.rs` (renderer removed), `src/player.rs`, `src/sidebar.rs`, `src/now_playing.rs`, `src/lyrics.rs`, `src/main.rs` (mod + preview fields), `src/tests.rs` (`headless_seek_bar_styles`), `ARCHITECTURE.md`, `README.md`.

### DEC-0051: Artwork falls back to the video-id thumbnail; player subtitle keeps times; scrub tooltip above the bar
- **Date:** 2026-12-22
- **Status:** Accepted
- **Decided by:** User (reported missing song images and the broken lyrics-page screenshot)
- **Context:** Verified from the code and a headless repro: radio/related-list tracks carry no `artwork` URL, and the provider's `Artwork`/`HeroArtwork` commands replied with nothing when it was `None`, so their rows, the floating player and the big lyrics/Now Playing art stayed placeholder icons forever. The player subtitle put elapsed/total at the end of one string, so truncating a long artist hid the times entirely. The top-edge scrub's hover tooltip was drawn below the strip, landing on top of the title row. The inactive seek track used `pal.separator` (8% white), nearly invisible on dark.
- **Decision:** (1) `provider::artwork_url` uses the track's own thumbnail when present, else `https://i.ytimg.com/vi/<id>/hqdefault.jpg`; both artwork commands always reply, and `ensure_artwork` no longer filters candidates by their own URL (hero art is requested unconditionally). (2) The subtitle draws the artist/state fitted to the remaining width and elapsed/total as a separate right-aligned tertiary label, so truncation can never hide them. (3) The player scrub passes `tooltip_below = false`: the hover bubble floats above the card instead of covering the title. (4) The inactive seek track and dotted remainder use `text_tertiary` at 40% instead of the hairline separator.
- **Alternatives rejected:** Looking up a URL from another library entry with the same id (the `track_by_id` copy can still lack one, and the deterministic thumbnail URL covers every case); keeping the tooltip below and shifting it into the title row (it still collides); a full elapsed/total widget row (the bar is one 62pt row by DEC-0048).
- **Consequences:** Every track with a valid YouTube id gets artwork even when its source gave none (a non-YouTube local id just 404s into the existing one-retry path). The regression test `headless_lyrics_art_fallback_and_scrub_tooltip` needs network and waits up to 10 s in real time for the fetch (headless settle is simulated time).
- **Affects:** `src/provider.rs` (`artwork_url`, both artwork arms), `src/main.rs` (`ensure_artwork`), `src/player.rs` (subtitle, scrub tooltip), `src/seek_bar.rs` (inactive tone), `src/tests.rs`.

### DEC-0052: Data-safety, behavior, layout and automation pass from the 22 Dec brief
- **Date:** 2026-12-22
- **Status:** Accepted
- **Decided by:** User (full implementation brief: "don't stop at a phase")
- **Context:** The brief listed data loss (damaged files overwritten by the `.bak` rotation), broken behavior (Next disabled under repeat-all, hidden player controls unreachable, Enter/Esc misrouting, a shared list filter), layout defects (sidebar spill, floating Undo bar, content under the player, non-scrolling playlist header, char-count truncation) and missing automation (CI had no test gate). Each was checked in code before changing it; two items were explicitly deferred (label wording needs owner approval; the Linux screenshot spike needs a Linux runner).
- **Decision:** (1) `Library::load`/`Settings::load` return a recovery notice, move damaged files to a unique `*.corrupt-<stamp>.json`, and try `.bak` before defaults; `save` returns `Result` surfaced as a status line and log entry. Playlist deletion records the removed playlist and index in `UndoState`. (2) `can_go_next` honors repeat-all; `bar_controls` drives both the bar and its overflow menu (`overflow_items`, partition-tested); Enter submits only when `search_focused`; Esc exits immersive, leaves browse pages, else pops a capped `back_stack`; `favorites_filter`/`history_filter` replace `library_filter`. (3) `layout::compute_layout` holds the rect math (pure, invariant-tested across 7 widths x 3 heights x 3 sidebar states); the sidebar zeroes implicit spacing so its arithmetic is exact; the Undo bar paints a surface and clamps to the page; the content fade ends opaque; the playlist page is one scroll area with a page-width cover and exact focus scrolling; `rows::fit_text` measures truncation (CJK headless test proves the old guess overflowed); `OOPLYLO_DEBUG_LAYOUT` corrected to `OOPYLO_DEBUG_LAYOUT`. Lyrics: per-line blur bands removed, timestamps secondary. (4) `events.rs` extracted from `main.rs`. (5) `release.yml` gates on fmt/clippy/tests before building.
- **Alternatives rejected:** Rewriting the existing corrupt-file test to keep asserting `.bak` preservation (it encoded the data-loss design); Esc back implemented as always-Search (the reported bug); keeping the blur with a padded band (still smears neighbors); `show_rows` virtualization for the playlist page (cannot host a scrollable header without duplicating the row loop; playlists are modest lists).
- **Consequences:** Old `.bak` files from previous versions may hold a damaged library; the new unique files are additive. Save failures now set `status` (and require `&mut self` on the save helpers). The playlist page is no longer virtualized. `rail_openness`/`player_y` are test-read fields with `#[allow(dead_code)]`. Fixed-coordinate click tests still exist; only the new geometry/menu tests address rects. The Linux-runner screenshot regression and the label cleanup remain open.
- **Affects:** `src/library.rs`, `src/settings.rs`, `src/main.rs`, `src/shortcuts.rs`, `src/player.rs`, `src/player_ui.rs`, `src/sidebar.rs`, `src/rows.rs`, `src/lyrics.rs`, `src/layout.rs` (new), `src/events.rs` (new), `src/tests.rs`, `.github/workflows/release.yml`, `README.md`, `HANDOFF.md` (env rename), `ARCHITECTURE.md`.
