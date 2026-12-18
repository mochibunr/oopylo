# Arch Linux spike results (fill in on Arch)

- Date:
- Machine:
- GPU + driver:
- Display session (`echo $XDG_SESSION_TYPE`):
- Kernel (`uname -r`):
- Rust (`rustc --version`):

## Spike A — rust-glass window + headless test

Command: `cargo test --release` then `cargo run --release` in `a-rust-glass-win/`

Result: PASS / FAIL (circle one)
Output / error:

## Spike B — rodio local playback

Command: `cargo run --release` in `b-audio-rodio/`

Result: PASS / FAIL
Output:

## Spike C — innertube-rs anonymous provider

Command: `cargo run --release` in `c-innertube-rs/`

Result: PASS / FAIL
Output (no stream URLs or credentials — host/lengths only as printed):

## Spike D — matching scorer (synthetic)

Command: `cargo run --release` in `d-matching/`

Result: PASS / FAIL
Output:
