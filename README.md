<p align="center">
  <img src="app-icon.png" width="96" alt="oopylo app icon">
</p>

<h1 align="center">oopylo</h1>

<p align="center">
  A personal music client for Windows and Linux — streaming playback, smart queue,
  synced lyrics, and a Liquid Glass interface in a macOS-app design language.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-1.90%2B-dea584?style=flat-square" alt="Rust 1.90+">
  <img src="https://img.shields.io/badge/Windows%20%7C%20Linux-native%20window-4f8dd9?style=flat-square" alt="Windows and Linux">
  <img src="https://img.shields.io/badge/UI-rust--glass%200.4-8250df?style=flat-square" alt="rust-glass 0.4">
  <img src="https://img.shields.io/badge/license-MIT-green?style=flat-square" alt="MIT License">
</p>

<p align="center">
  <img src="docs/screenshots/home.png" width="32%" alt="Home page with recommendations">
  <img src="docs/screenshots/lyrics-immersive.png" width="32%" alt="Immersive lyrics">
  <img src="docs/screenshots/settings.png" width="32%" alt="Settings page">
</p>

---

## Features

| Area | Highlights |
|---|---|
| **Playback** | Buffered streaming with resume-on-recovery (a dead stream reconnects at the same position, never restarts at 0:00), cache/download fallback, device-loss handling |
| **Queue** | Persistent queue with drag-to-reorder, shuffle bag (full pass, no repeats), heard-history Previous, Repeat off → all → one |
| **Lyrics** | LRCLIB synced lyrics — word-by-word wipe when timings exist, otherwise line-synced; active line stays centered, distance blur, click-to-seek, lyrics offset adjustable in Settings, immersive mode (press `F`) with transport under the artwork |
| **Home** | Local recommendations only — scored from favorites, history, playlists, and downloads; no account, no tracking |
| **Library** | Playlists, favorites, auto-recorded history, downloads — all persisted across restarts |
| **Player** | Full-width floating bar: rounded track chip (artwork + title), dead-center transport with a large play button, action cluster, and a times-flanked seek row; volume popover, sleep timer, Buffering/Reconnecting states; optional auto-hide pill and idle-fade in Settings > Appearance; seek bars use the Material 3 style family (Classic, M3, Wavy, Expressive, Dotted) with customizable thumb, wave, gap and stop dot — live-previewed in Settings > Appearance > Seek bar |
| **Sidebar** | Morphing collapse to an icon rail, draggable edge (snap to rail, pull to hide, double-click to reset), sliding selection highlight; in the rail a vertical player fills the bottom space (artwork, seek, transport, shuffle/repeat) in place of the capsule |
| **System** | OS media keys and flyout (Windows SMTC, Linux MPRIS), full Settings page (theme, accent, audio device, buffer, lyrics, cache, diagnostics) |

## Quick start

### Run a build

```powershell
# Windows (after building, see below)
target\release\oopylo.exe
```

### Build from source

```bash
cargo build --release   # binary: target/release/oopylo[.exe]
cargo run --release     # build and launch
```

**Requirements:** Rust ≥ 1.90 (rust-glass 0.4.0), a Vulkan/DirectX 12 GPU on
Windows (Vulkan on Linux), an audio output device, and internet access.

**Development checks:**

```bash
cargo fmt
cargo clippy --release --all-targets   # zero warnings expected
cargo test --release                   # unit + harness + headless UI sweep screenshots
```

Pushing to `master` (or a `v*` tag) runs `.github/workflows/release.yml`: it
tests, builds `--release`, and publishes `oopylo.exe` to a GitHub Release whose
notes are the commit message, verbatim.

## Using oopylo

1. Type in the sidebar search field and press **Enter**, then click a song to
   play it. Hover (or right-click) a row for its **…** menu: favorite,
   Play next / Add to queue / Add to playlist / Remove.
2. The **Queue** page shows Now playing and Up next — drag rows by their
   handles to reorder, clear from the toolbar (undoable).
3. On the **Lyrics** page, the current line stays in the middle of the screen
   and auto-scrolls; scroll manually to pause following, or use
   **Jump to current line** to resume. Press `F` for immersive mode —
   sidebar and floating player slide away, transport moves under the artwork.
4. The sidebar edge is draggable: pull below full width to snap to the icon
   rail, pull further (it resists) and release to hide it. Double-click the
   edge to reset to the automatic width. Below 820 pt window width the sidebar
   is always the rail.
5. Everything — queue, playlists, favorites, history, settings — persists in
   `library.json` and `settings.json` in the OS data dir (with `.bak` backups
   that survive corruption).

### Pages

| Page | What it is |
|---|---|
| **Home** | Picks from your listening: Jump back in + Made for you |
| **Search** | Results with artwork; recent searches suggest as you type |
| **Now Playing** | Large artwork, transport, and Up next |
| **Queue** | Now playing + reorderable Up next |
| **Lyrics** | Synced lyrics over a blurred-artwork backdrop |
| **Favorites / History / Downloads** | Your saved, played, and downloaded tracks |
| **Playlists** | Your own collections; add via any row's **…** menu |
| **Settings** | Pinned at the bottom of the sidebar: appearance, playback, audio, lyrics, storage, shortcuts, diagnostics |

### Shortcuts

| Key | Action |
|---|---|
| `Space` | Play / pause |
| `←` / `→` | Seek ∓/± 10 s |
| `↑` / `↓` | Navigate the track list (`Ctrl` + arrows: volume) |
| `Home` / `End` | First / last row in the list |
| `Enter` (list focused) | Play the focused row |
| `Ctrl` + `←` / `→` | Previous / next track |
| `Ctrl` + `B` | Collapse / expand sidebar |
| `Ctrl` + `H` / `F` / `L` / `Q` / `N` / `S` / `,` | Home / Search / Lyrics / Queue / Now Playing / Settings |
| `Ctrl` + `1`–`9` | Jump to page |
| `/` | Search |
| `F` (on Lyrics) | Immersive lyrics on/off |
| `?` | Shortcut overlay |
| `Esc` | Exit immersive, leave a browse page, else step back one page |
| `Enter` | Search while the search field is focused; play the focused row in a list |

Plain keys never steal input while a text field has focus.

## Status

Core is built and verified on Windows: search with artwork rows, streaming
playback with recovery, persistent smart queue, playlists, favorites, history,
synced lyrics, OS media controls, keyboard shortcuts, and the app icon.
Arch Linux verification is pending — see `spikes/ARCH-RESULTS.md`.

Not yet built: gapless playback, installers. (Album/artist pages and
M3U import/export are built.)

## Project docs

- `ARCHITECTURE.md` — the verified project map (commands, layout, coupling)
- `DECISIONS.md` — append-only log of design/engineering choices
- `PLAN.md` — roadmap and legal notes · `docs/PHASE0.md` — streaming research record

## Legal

This client's source code is MIT licensed (see `LICENSE`). That license
covers the code only — not the unofficial YouTube source or any audio.
Use your own account and network. The unofficial YouTube source is
not endorsed by Google, can break at any time, and is isolated behind
`src/provider.rs` for swapping. Do not redistribute audio. See `PLAN.md`
section 2.
