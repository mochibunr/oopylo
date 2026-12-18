# PHASE0.md — read and reproduce

Date: 2026-12-18. Workspace: `C:\Users\Administrator\oopylo` (Windows 11, Rust 1.100.1).

## Baseline (before any change in this round)

| Check | Command | Result |
|---|---|---|
| Build (dev) | `cargo build` | PASS — 5m23s cold (deps), incremental after |
| Lint | `cargo clippy --all-targets` | PASS — 0 warnings (7m22s cold) |
| Format | `cargo fmt` | clean |
| Tests (recorded in ARCHITECTURE.md before this round) | `cargo test --release` | PASS 11/11 (2026-12-18) |
| Tests (targeted after new modules) | `cargo test -- settings:: transport:: logging:: stream::` | PASS 26/26 |

The full release build/test of this round is recorded in the final report.

## Audio path map

`src/audio.rs::AudioEngine` owns a rodio `MixerDeviceSink` + `Player`. Two source
kinds are appended to the player: a local file (`SourceKind::File`, used for cache
downloads and saved downloads) and, before this round, an HTTP `RangeReader` over
the remote MP4 (`SourceKind::Stream`). `src/provider.rs` resolves the stream URL
(generic player URL, audio-only MP4, `get_stream_url`) and downloads whole files
for the fallback path. Playback control lives in `src/playback.rs`; the UI polls
`App::update` in `src/main.rs`.

**Threading (verified from rodio 0.23.0 source):** the cpal output callback runs
`samples.next()` on the audio callback thread
(`rodio-0.23.0/src/stream.rs:522-531`); that pulls `MixerSource::next`
(`mixer.rs:150-157`), which pulls each appended source, i.e. the rodio `Player`'s
queue wrapper (`player.rs:121-158`) and therefore `SymphoniaDecoder::next`
(`decoder/symphonia.rs:300-313`). Symphonia reads from the `MediaSourceStream`,
which wraps `read_seek_source.rs` (`:57 self.inner.read(buf)`) around our
reader. **Conclusion: the old `RangeReader::read()` performed blocking HTTP on
the audio callback thread.** A paused rodio source does not pull its inner
source at all (`source/pausable.rs:85-97`), which is what makes the
pause-into-Buffering design safe.

## What was reproduced

- The blocking read: the harness (`src/stream.rs` `mod harness` +
  `src/test_http.rs`) serves a local range HTTP endpoint with 300 ms latency.
  The old inline design (same request inside `read()`) blocks the caller for
  ≥250 ms; the new `BufferReader` reads already-buffered local data in <200 ms
  while the fetcher absorbs the latency. Test:
  `harness_new_reader_reads_locally_while_old_reader_blocks`.
- The restart-from-zero: the old early-end path reloaded the source
  (`audio.load_file` → `append_source` starts at 0 → `on_playback_started`
  resets `seek_secs`, history, lyrics) without carrying the position. Encoded
  as a regression test in `src/transport.rs`: the old policy targets 0, the new
  `ResumePoint` returns the captured 1:48 position exactly once.
- 403 recovery, truncated body and seek retargeting: harness tests pass with
  every byte intact (`harness_recovers_from_403_by_resolving_again`,
  `harness_recovers_from_truncated_body_and_drop`,
  `harness_seek_retargets_and_reads_local`).

## rust-glass 0.4.0 capabilities used (read from the crate source)

- `Context::animate` / `animate_bool` / `animate_vec2` and `Spring`/`Tuning`
  (`src/animation.rs`, `src/context.rs:721-748`): all motion, with `Tuning`
  presets SNAP/SMOOTH/PRESS/BOUNCY.
- `Theme` fields `dark`, `accent`, `reduce_motion`, `reduce_transparency`,
  `increase_contrast`, sizes (`src/theme.rs:8-52`).
- `Painter`: fill, gradient, stroke, image, text, icon, arc, line, blur, shadow,
  clip and masks (`src/paint.rs:315-365+`).
- `ScrollArea` with `insets`, `fade`, `fade_sides`, `show_rows`, and
  `scroll_offset`/`set_scroll_offset` (`src/widgets/scroll.rs`).
- Popups/menus/context menus, focus (`set_focus`, `shows_focus`), toasts, drag
  and drop (`start_drag`/`dragged`/`drag_over`/`take_drop`), clipboard
  (`copy_text`), and `morph` for shared-layout animation
  (`src/context.rs:754-1321`).
- Widgets: `Toggle`, `Segmented`, `Slider`, `TextEdit`, `MenuButton`,
  `MenuItem`, `Button`, `Panel`, `dialog::modal`, `popup`.
- Headless mode (`src/headless.rs`) for GPU-rendered tests and screenshots.

## Unconfirmed / limits

- Audio quality and actual audible behavior cannot be verified here; only the
  data-path and state machine are proven by tests and logs.
- Arch Linux behavior remains unverified (no Arch machine in this session).
- The real CDN's throttling behavior is represented by the harness's injected
  faults, not observed live.
