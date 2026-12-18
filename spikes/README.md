# Phase 0 spikes

Throwaway proofs for the `PLAN.md` Phase 0 gates. Product code starts in
Phase 1; these spikes only answer "does this path work?".

Copy the whole `oopylo/` folder to the Arch Linux disk **excluding** every
`target/` directory (Windows build artifacts; also covered by `.gitignore`).
Every spike rebuilds from source on Arch.

## Run order

| Spike | What | Windows result (2026-12-17) | Arch result |
|-------|------|-----------------------------|-------------|
| A `a-rust-glass-win/` | rust-glass 0.4.0 window: sidebar, search field, 10,000-row list, player bar; headless GPU test | PASS — `cargo test --release` headless ok; GUI binary stayed alive 6s, no adapter error | NOT RUN — run `cargo test --release` + `cargo run --release` on Arch, record below |
| B `b-audio-rodio/` | rodio 0.23 playback of a generated WAV: position, pause-freeze, volume, seek, stop | PASS (local file only) — all checks PASS, seek(4s) landed ~4.25s. Remote-HTTP seek and OS media keys NOT covered by this spike | NOT RUN — run `cargo run --release` on Arch (audible tone a few seconds) |
| C `c-innertube-rs/` | innertube-rs 0.14.1 anonymous YouTube Music: search songs/albums/artists/playlists, lyrics, mp4 stream URL + ranged fetch; plus rodio decode of the full track | PASS — all checks PASS, failures=0. Full generic-URL ranged download 4,193,544 bytes (206s), rodio decoded 22,839,296 samples. YTMUSIC-client URL: 403 beyond first 1 MiB. Default container: WebM | NOT RUN — run `cargo run --release` on Arch |
| D `d-matching/` | PLAN section 7 matching scorer vs synthetic decoys (std-only) | PASS synthetic 20/20 — algorithm only, not live accuracy | NOT RUN — `cargo run --release` (fast, no deps) |

## Arch recording

Use `ARCH-RESULTS.md` in this folder: fill in GPU/driver, display session
(`echo $XDG_SESSION_TYPE`), and per-spike output. Vulkan is the Linux path
for rust-glass (per its 0.4.0 docs). If a spike fails on Arch, record the
exact error — that becomes a DECISIONS entry, not a silent workaround.

## Notes

- Spike B found no Opus decoder in rodio's Symphonia 0.5.5 bundle (AAC/MP4,
  FLAC, MP3, Vorbis, WAV present). Spike C therefore resolves `mp4`
  containers explicitly; its default-container check reports what an
  unconstrained choice returns. Preferring decodable containers is a
  Phase 2 resolver rule if that distinction matters in practice.
- Spike C ran fully anonymously — no account, cookies, or credentials used
  or collected. Authenticated library operations remain untested.
- Spike C findings (2026-12-17): use innertube-rs `get_stream_url` (generic
  player) with `container: mp4` for ranged playback/downloads. The
  `get_music_stream_url` (YTMUSIC client) URL worked for the first 1 MiB
  range, then returned 403. `container: None` returned WebM (Opus), which
  the rodio/Symphonia bundle in Spike B cannot decode — prefer mp4.
