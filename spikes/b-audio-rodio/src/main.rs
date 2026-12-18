use std::fs::File;
use std::io::{BufWriter, Write};
use std::time::Duration;

use rodio::{Decoder, DeviceSinkBuilder, Player};

/// Phase 0 Spike B: can rodio play a local file on the default device and
/// report/control playback (position, pause, volume, seek) from another
/// thread's point of view? Run: cargo run --release
/// Expected: a quiet tone plays for a few seconds; each check prints PASS/FAIL.
fn write_tone_wav(path: &str, secs: u32, freq: f32) -> std::io::Result<()> {
    let rate: u32 = 44_100;
    let samples = rate * secs;
    let data_len = samples * 2;
    let mut w = BufWriter::new(File::create(path)?);
    w.write_all(b"RIFF")?;
    w.write_all(&(36 + data_len).to_le_bytes())?;
    w.write_all(b"WAVEfmt ")?;
    w.write_all(&16u32.to_le_bytes())?;
    w.write_all(&1u16.to_le_bytes())?; // PCM
    w.write_all(&1u16.to_le_bytes())?; // mono
    w.write_all(&rate.to_le_bytes())?;
    w.write_all(&(rate * 2).to_le_bytes())?;
    w.write_all(&2u16.to_le_bytes())?;
    w.write_all(&16u16.to_le_bytes())?;
    w.write_all(b"data")?;
    w.write_all(&data_len.to_le_bytes())?;
    for n in 0..samples {
        let t = n as f32 / rate as f32;
        let s = (t * freq * 2.0 * std::f32::consts::PI).sin() * 0.2;
        w.write_all(&((s * i16::MAX as f32) as i16).to_le_bytes())?;
    }
    w.flush()
}

fn report(ok: bool, label: &str, failures: &mut u32) {
    println!("{} {label}", if ok { "PASS" } else { "FAIL" });
    if !ok {
        *failures += 1;
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut failures = 0u32;
    let wav = "spike-tone.wav";
    write_tone_wav(wav, 6, 440.0)?;

    let handle = match DeviceSinkBuilder::open_default_sink() {
        Ok(h) => h,
        Err(e) => {
            println!("FAIL open default sink: {e}");
            return Ok(());
        }
    };
    report(true, "open default audio sink", &mut failures);

    let player = Player::connect_new(&handle.mixer());
    player.set_volume(0.5);
    let file = File::open(wav)?;
    let decoder = Decoder::try_from(file).map_err(|e| format!("decode: {e}"))?;
    player.append(decoder);

    std::thread::sleep(Duration::from_millis(500));
    let pos1 = player.get_pos();
    report(
        pos1 > Duration::ZERO,
        &format!("position advances (pos={pos1:?})"),
        &mut failures,
    );

    player.pause();
    std::thread::sleep(Duration::from_millis(300));
    let pos_pause1 = player.get_pos();
    std::thread::sleep(Duration::from_millis(300));
    let pos_pause2 = player.get_pos();
    report(player.is_paused(), "pause() engages", &mut failures);
    report(
        pos_pause1 == pos_pause2,
        "position frozen while paused",
        &mut failures,
    );

    player.play();
    player.set_volume(0.25);
    report(
        (player.volume() - 0.25).abs() < f32::EPSILON,
        "set/get volume",
        &mut failures,
    );

    match player.try_seek(Duration::from_secs(4)) {
        Ok(()) => {
            std::thread::sleep(Duration::from_millis(250));
            let p = player.get_pos();
            report(
                p >= Duration::from_millis(3800),
                &format!("try_seek(4s) lands near 4s (pos={p:?})"),
                &mut failures,
            );
        }
        Err(e) => {
            // Recorded, not hidden: seek support decides Phase 2 design.
            println!("SEEK-UNSUPPORTED/ERROR {e:?} (decode-from-reader path)");
            failures += 1;
        }
    }

    player.stop();
    let mut emptied = false;
    for _ in 0..20 {
        if player.empty() {
            emptied = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    report(
        emptied,
        "stop() empties queue (polled up to 1s)",
        &mut failures,
    );

    println!("failures={failures}");
    if failures > 0 {
        std::process::exit(1);
    }
    Ok(())
}
