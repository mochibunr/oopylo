# HANDOFF
Last updated: 2026-12-19 | Branch: master | Last commit: `4e4f37c` Drop 'personal use only' wording; fix clippy sort_by in library import

## 1. Goal
User approved the improvement plan (MVP gaps Tier A, recorded UX gaps Tier B; Tier C features stay gated per item). Working toward: album/artist pages from search+library, M3U import/export, search category filters, sibling-override picker, keyboard nav/focus rings, plus Tier B polish. "Done" = each item verified with THE CHECK green.

## 2. Current state
- Working (verified 2026-12-19): `cargo fmt`, `cargo clippy --release --all-targets` (0 warnings), `cargo test --release` 54/54 pass, `cargo build --release` Finished.
- Tier A1 LIVE-VERIFIED 2026-12-19: new headless test `headless_album_artist_browse` drives the real provider thread + network (Albums search -> open album -> tracks loaded -> Esc; Artists search -> open artist -> top songs -> Esc; bogus album id terminates instead of spinning). Screenshots saved to %TEMP%\oopylo-test-album.png / -artist.png. Defects found by tracing + screenshots and fixed same session: Event::Failed now clears album/artist page loading (was: spinner forever); AlbumLoaded/ArtistLoaded stale-response guard by browse_id; AlbumsDone/ArtistsDone clear pending_query/search_failed_query; search-chip click clears `loading` so a resubmit is not swallowed by an in-flight search; track_by_id + ensure_artwork now cover album/artist page tracks (row artwork on browse pages); rows.rs title text_x derives from metrics.art (+10 gap) — fixed +46 constant overlapping artwork at Comfortable density on ALL pages.
- Tier A3 search category chips implemented (Songs/Albums/Artists toggles on Search page). M3U: `m3u8_roundtrip_preserves_tracks` unit test and `headless_m3u8_export_import_roundtrip` (another session added it mid-run) pass.
- Tier A4 sibling override DONE 2026-12-19 (DEC-0022): row menu "Other versions" modal lists same-song candidates from local collections + related cache; choice persists in library.json `overrides` and is pushed to the provider (Command::SetOverrides), which resolves streams/cache/downloads by the effective source id while track identity stays the original. Reset button clears it. Unit test `overrides_set_clear_and_never_cycle`. Live picker click flow not driven headlessly (modal coordinates) - code-traced only.
- Concurrent-writer note: another session modified src/settings_page.rs (import_library pub(crate)) and added the m3u8 headless test while this one ran; kept per user instruction.
- Tier B1 DONE 2026-12-19 (DEC-0023): keyboard list navigation + focus ring on the main lists (arrows focus/move, Home/End, Enter plays, Esc leaves; Ctrl+arrows keep volume). Headless test `headless_keyboard_list_navigation` + focus-ring screenshot inspected. Queue / Now Playing Up next / lyrics drawer lists stay pointer-drag for now.
- Tier B2 mini-player tier remains unbuilt (DEC-0024); the shared horizontal player remains full-window at compact sidebar width (DEC-0060).
- Tier B3 already covered, verified 2026-12-19: Settings > Library and storage shows cache size on disk with Clear cache (confirm), and Appearance has the adaptive-accent toggle fed by hero-artwork accent extraction. No code needed.
- Tier B4 partial: browse pages now show "Nothing loaded" + Retry instead of a blank page; player and search Retry already existed. Remaining sweep items (every async surface) not exhaustively audited.
- Tier B5 DONE 2026-12-19 (DEC-0025): measured WCAG contrast test for both palettes x all accent presets; luminance-aware on_accent; Orange/Yellow/Green presets retuned into the pass band.
- Pre-existing uncommitted batch (NOT mine): Phase 1–4 upgrades from an earlier session — 15 modified files (.gitignore, ARCHITECTURE.md, src/{audio,library,lyrics,main,now_playing,playback,player,provider,queue,rows,settings,settings_page,sidebar,track,views}.rs) + untracked src/{dsp,palette,shortcuts,studio}.rs. It broke two headless tests via layout drift; I recalibrated test inputs (see 5) and they pass now.
- Nothing committed; per repo no-commit-without-ask rule everything is uncommitted working tree.

## 3. What changed this session (all uncommitted, on top of the batch)
- src/track.rs: TrackItem new serde-default fields `album_id: Option<String>`, `artist_id: Option<String>`; new types AlbumRef/ArtistRef (browse_id, title/name, artist, year, thumbnail, track_count / subscribers).
- src/provider.rs: Command::{SearchAlbums,SearchArtists,OpenAlbum(String browse_id),OpenArtist(String artist_id),AlbumCover{browse_id,url}}; Event::{AlbumsDone,ArtistsDone,AlbumLoaded{...},ArtistLoaded{...},AlbumArt{browse_id,w,h,rgba}}; spawn arms call innertube search_music filtered Albums/Artists, get_music_album/get_music_artist; track_from_item(&MusicTrackItem)->TrackItem helper populates album_id/artist_id; search/related closures now carry ids.
- src/rows.rs: RowAction::{OpenAlbum(String),OpenArtist(String)} (Copy removed from derive); RowKind::{Album,ArtistTop} variants; row_menu gained album_id/artist_id params + menu items "Open album" (Icon::Folder) / "Open artist" (Icon::User) after Remove; #[allow(clippy::too_many_arguments)] on row_menu.
- src/playback.rs apply_row_action: OpenAlbum/OpenArtist arms call open_album_page/open_artist_page; RowKind::Album reads album_page.tracks[idx], RowKind::ArtistTop reads artist_page.top[idx].
- src/main.rs: SearchCat enum (Songs default); AlbumPage/ArtistPage structs; state fields search_cat, album_results, artist_results, album_page, artist_page, album_art: HashMap<String,ImageId>, album_art_requested, browse_from; const F_ALBUM=100, F_ARTIST=101 (above F_PLAYLIST_BASE=9 so playlist arithmetic never collides); folder match arms F_ALBUM/F_ARTIST before playlist `_` arm (header/title/artist/year, Play pill -> album_play_first, track_list RowKind::Album/"album", artist TOP SONGS RowKind::ArtistTop + ALBUMS buttons -> album_open_flag); Esc closes browse page back to browse_from (shortcuts.rs); Search page category chips (soft_pill_button active tint) re-run submit_search per cat; Albums results render buttons -> album_open_flag, Artists -> artist_open_flag; outcome kind mapping F_ALBUM=>RowKind::Album F_ARTIST=>RowKind::ArtistTop; drain_events arms for new Events (AlbumArt uploads ctx.add_image into album_art; artist cover keyed "artist:{id}"); open_album_page/open_artist_page methods send commands, set folder, loading page; startup restore guards F_ALBUM/F_ARTIST -> F_SEARCH; close_requested saves last_page only when folder < F_ALBUM; playlist ell menu "Export .m3u8" choice 3 -> export_playlist_flag writes p.to_m3u8() to downloads_dir/{safe}.m3u8 with toast path.
- src/library.rs: Playlist::from_m3u8(text, fallback_name) parser (#PLAYLIST name, #EXTINF secs,Artist - Title, watch URLs v= param; lines without v= skipped); removed #[allow(dead_code)] from to_m3u8 (now wired).
- src/settings_page.rs import_library: path ending .m3u8/.m3u (case-insensitive) -> Playlist::from_m3u8, merge by name (existing merge by video_id else push), save_library, Ok("Imported playlist {name} ({n} tracks)"); JSON path unchanged.
- Test recalibration in src/main.rs tests (batch layout drift): drag start (258,205)->(258,238) dy range 20..=140->20..=160; ellipsis hover (400,110)->(400,140), ellipsis click (1078,112)->(1078,140), menu item (960,226)->(960,258); search row click (360,94)->(360,166) because chips shifted Search rows (first Search row rect y140-192 center 166 measured via temporary eprintln, removed).

## 4. Decisions & reasoning
- Browse pages as high folder constants (100/101) instead of new sidebar folders: avoids renumbering F_* / Ctrl+1..9 coupling map (ARCHITECTURE.md coupling: folder constants touch sidebar nav, page match arms, Ctrl mapping, playlist base, tests).
- Esc closes browse page to browse_from (folder at open time); browse pages not saved as last_page so restart can't land on empty album page (guard added anyway).
- Cover art: AlbumLoaded thumbnail url triggers Command::AlbumCover keyed browse_id -> Event::AlbumArt stores ImageId in album_art map; artist art keyed "artist:{id}" reusing same map/command to avoid a second upload path.
- TrackItem ids serde #[serde(default)]: old persisted library.json entries load with None ids, so "Open album/artist from library" works only for tracks added after this change (search results carry ids). Old-data rows hide the menu items. Report as partial MVP #3 for old data.
- M3U import merges into playlist by exact name (same rule as JSON import merge) instead of always creating duplicates.
- RowAction lost Copy (OpenAlbum(String) payload); all match sites updated; clippy clean.

## 5. Failed attempts / gotchas
- Edit tool inserted my F_ALBUM/F_ARTIST arms into the inner `match self.library.playlists.get(pi)` (Option match) instead of the outer folder match: E0308 mismatched types usize vs Option<&Playlist>. Fix: cut block, re-insert before outer `_ => {` at the playlist branch; verify with cargo check.
- PowerShell 5.1 has no `tail`; use Select-Object -Last N (pipeline wrapper prints NativeCommandError noise but output is fine).
- TrackItem field addition broke 17 struct literals (E0063 missing album_id/artist_id); fixed via replaceAll `album: None,` -> same-line `album: None, album_id: None, artist_id: None,` then cargo fmt; Some(...) sites edited individually.
- clippy redundant closure: `.map(|s| track_from_item(s))` -> `.map(track_from_item)` (2 sites provider.rs ~929/~948 after fmt reflow).
- Dead fields AlbumPage.thumbnail/ArtistPage.thumbnail never read -> removed fields + initializers (clippy field-never-read).
- Headless coordinate drift: batch shifted rows ~+4..+46px; measure real rects with temporary eprintln in rows.rs (HANDLE/ROW/ELL/REMOVE prints) then revert prints before finishing; recalibration follows DEC-0015 pattern, assertions untouched.
- stash -u to prove HEAD clean (3/3 headless pass on HEAD; batch broke 2) then stash pop — worked, no conflicts.

## 6. Next steps (ordered)
1. ~~Live-verify Tier A1~~ DONE 2026-12-19 via `headless_album_artist_browse` (real network, screenshots inspected; row … menu Open album/artist on search rows still not click-driven headlessly — covered only by code trace + clippy).
2. M3U roundtrip: export a playlist via playlist page … menu -> Export .m3u8, then Settings > Library import that file; confirm toast and merged playlist. Roundtrip unit test now exists (`m3u8_roundtrip_preserves_tracks`); live UI roundtrip still unverified.
3. ~~Tier A4 sibling override picker~~ DONE 2026-12-19 (DEC-0022). Live click-through of the modal (row menu -> Other versions -> pick) not driven headlessly; candidates/reset logic unit-tested, UI code-traced.
4. ~~Tier B1 keyboard list navigation~~ DONE 2026-12-19 (DEC-0023). Remaining: Queue/Now Playing Up next/lyrics drawer lists.
5. ~~Tier B2~~ cut (DEC-0024). ~~B3~~ already covered. B4 partial (browse-page Retry added; full async-surface audit left). ~~B5~~ done (DEC-0025, measured contrast test).
6. Tier C features remain gated per PLAN.md §6: each needs its own approved plan; Spotify terms recheck at start; do not start without per-item approval.
7. THE CHECK after every step; commit only when user explicitly asks.

## 7. Open questions
- Does the user want the in-flight batch + this session's work committed at a phase boundary? (repo convention ARCHITECTURE.md §8 commits at phase boundaries; AGENTS.md says commit only when asked — conflict unresolved, nothing committed.)
- Tier B2 mini player: evaluate cost spike before committing (plan said cut if capsule+rail already covers it).
- Arch Linux verification run still pending user (spikes/ARCH-RESULTS.md) — any cross-platform polish claims stay unverified.

## 8. How to run / test
From workspace root C:\Users\Administrator\Downloads\oopylo (PowerShell):
- THE CHECK order: `cargo fmt` ; `cargo clippy --release --all-targets` ; `cargo test --release` ; `cargo build --release`
- Headless tests need GPU + audio device + network (ARCHITECTURE.md §3 note); single test: `cargo test --release headless_row_click_plays_track`
- OOPYLO_DEBUG_LAYOUT=1 env prints screen/sidebar/player rects for coordinate debugging.

## 9. Key files map
- src/main.rs — coordinator OopyloApp, folder match arms (F_ALBUM/F_ARTIST branches ~line 2260+), search chips ~line 1895, drain_events ~line 515-700, tests at bottom (~2830-3560).
- src/provider.rs — Command/Event boundary + spawn arms (~line 810-1000); track_from_item ~line 560.
- src/rows.rs — track_row menu plumbing, row_menu ~line 399, RowAction/RowKind enums top of file.
- src/playback.rs — apply_row_action ~line 834 handles RowAction incl. OpenAlbum/OpenArtist.
- src/library.rs — Playlist to_m3u8/from_m3u8 ~line 81-150.
- src/settings_page.rs — import_library ~line 709 (M3U branch first), export_library ~line 698.
- src/track.rs — TrackItem + AlbumRef/ArtistRef types.
- src/shortcuts.rs — Esc/close-browse-page logic ~line 63.
- ARCHITECTURE.md — project facts, coupling map, THE CHECK definition (STATUS: INITIALIZED).
- PLAN.md — phase plans; Tier A/B/C map to PLAN Phase 3/4/6.
