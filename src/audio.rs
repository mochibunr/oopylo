//! Audio engine: rodio player plus the sources it can play.
//!
//! Two source kinds: a local file (cache/download) and a `StreamBuffer`
//! (network stream fetched by the provider's fetcher). The decoder handed to
//! rodio only ever reads local data, so the audio callback thread never
//! performs network I/O (see `stream.rs`).
//!
//! Opening the output device never panics: with no device the engine stays
//! in a "no audio device" state, and playback entry points return an error
//! the UI shows with a retry. If the device dies mid-playback the cpal error
//! callback records it; the controller reopens the device and resumes at the
//! captured position.

use std::fs::File;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player, Source};

use crate::dsp::{DspParams, DspSource};
use crate::logging;
use crate::stream::{BufferStatus, StreamBuffer};

/// Runs seeks in order; while one is waiting, only the newest is kept.
fn spawn_seek_worker(
    pending: Arc<AtomicU64>,
) -> std::sync::mpsc::Sender<(Arc<Player>, Duration)> {
    let (tx, rx) = std::sync::mpsc::channel::<(Arc<Player>, Duration)>();
    std::thread::spawn(move || {
        while let Ok(mut job) = rx.recv() {
            let mut taken = 1;
            while let Ok(newer) = rx.try_recv() {
                job = newer;
                taken += 1;
            }
            if let Err(e) = job.0.try_seek(job.1) {
                logging::audio_always(format!("seek failed: {e:?}"));
            }
            pending.fetch_sub(taken, Ordering::Release);
        }
    });
    tx
}

#[derive(Clone)]
enum SourceKind {
    File(PathBuf),
    Buffer(Arc<StreamBuffer>),
}

/// Fading-out secondary deck during an overlapping equal-power crossfade.
struct OutgoingDeck {
    player: Arc<Player>,
    buffer: Option<Arc<StreamBuffer>>,
    started: Instant,
    duration: Duration,
    start_vol: f32,
}

pub struct AudioEngine {
    sink: Option<MixerDeviceSink>,
    player: Option<Arc<Player>>,
    /// Worker for seeks that may wait on the network.
    seek_tx: Option<std::sync::mpsc::Sender<(Arc<Player>, Duration)>>,
    /// Seeks sent to the worker and not finished yet.
    seeks_pending: Arc<AtomicU64>,
    outgoing: Option<OutgoingDeck>,
    source: Option<SourceKind>,
    /// Shared lock-free DSP params (10-band EQ, loudness normalization).
    dsp: Arc<DspParams>,
    /// Source-time playhead of the active deck (input frames consumed),
    /// shared with its `DspSource`. Independent of the speed setting.
    source_pos: Option<Arc<AtomicU64>>,
    /// Sample rate of the active source (frames -> seconds).
    source_rate: u32,
    /// Duration the decoder reported for the current source, if any.
    total: Option<Duration>,
    /// Last position seen while the player was alive, kept so a device
    /// loss does not lose the play position.
    last_pos: Duration,
    volume: f32,
    device_error: Arc<Mutex<Option<String>>>,
    device_name: Option<String>,
}

impl AudioEngine {
    /// Open the default output device. Never panics; on failure the engine
    /// is usable-but-silent and `device_error` explains why.
    pub fn new(device_name: Option<&str>) -> Self {
        let device_error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let mut engine = Self {
            sink: None,
            player: None,
            seek_tx: None,
            seeks_pending: Arc::new(AtomicU64::new(0)),
            outgoing: None,
            source: None,
            dsp: Arc::new(DspParams::new()),
            source_pos: None,
            source_rate: 44_100,
            total: None,
            last_pos: Duration::ZERO,
            volume: 0.7,
            device_error,
            device_name: device_name.map(str::to_string),
        };
        if let Err(e) = engine.open_device() {
            logging::audio_always(format!("audio device unavailable: {e}"));
            if let Ok(mut slot) = engine.device_error.lock() {
                *slot = Some(e);
            }
        }
        engine
    }

    /// Output device names as (name, is_default). Empty when the host
    /// cannot enumerate (never an error the UI must handle).
    pub fn output_devices() -> Vec<(String, bool)> {
        use rodio::cpal::traits::{DeviceTrait, HostTrait};
        let host = rodio::cpal::default_host();
        let Ok(devices) = host.output_devices() else {
            return Vec::new();
        };
        let default = host.default_output_device();
        devices
            .map(|d| {
                let name = d
                    .description()
                    .ok()
                    .map(|desc| desc.name().to_string())
                    .unwrap_or_else(|| "Unknown output".to_string());
                let is_default = default
                    .as_ref()
                    .map(|def| def.id() == d.id())
                    .unwrap_or(false);
                (name, is_default)
            })
            .collect()
    }

    /// (Re)open the output device, restoring the current source at the last
    /// position if one is loaded.
    pub fn open_device(&mut self) -> Result<(), String> {
        use rodio::cpal::traits::{DeviceTrait, HostTrait};
        let host = rodio::cpal::default_host();
        let device = match &self.device_name {
            Some(want) => host
                .output_devices()
                .ok()
                .and_then(|mut list| {
                    list.find(|d| {
                        d.description()
                            .map(|desc| desc.name() == want.as_str())
                            .unwrap_or(false)
                    })
                })
                .or_else(|| host.default_output_device()),
            None => host.default_output_device(),
        }
        .ok_or_else(|| "no audio output device".to_string())?;
        let slot = Arc::clone(&self.device_error);
        let builder = DeviceSinkBuilder::from_device(device)
            .map_err(|e| format!("open output device: {e}"))?
            .with_error_callback(move |err| {
                logging::audio_always(format!("output device error: {err}"));
                if let Ok(mut s) = slot.lock() {
                    *s = Some(err.to_string());
                }
            });
        let sink = builder
            .open_sink_or_fallback()
            .map_err(|e| format!("open output stream: {e}"))?;
        let was_paused = self.player.as_ref().map(|p| p.is_paused()).unwrap_or(false);
        let player = Player::connect_new(sink.mixer());
        self.outgoing = None;
        self.sink = Some(sink);
        self.player = Some(Arc::new(player));
        if let Ok(mut s) = self.device_error.lock() {
            *s = None;
        }
        logging::audio_always(format!(
            "audio device opened: {}",
            self.device_name.as_deref().unwrap_or("system default")
        ));
        // A source was loaded when the device died/changed: reopen it and
        // resume where we were (without auto-playing a paused track).
        if self.source.is_some() {
            let resume = self.last_pos;
            self.append_source()?;
            if resume > Duration::ZERO {
                let _ = self.seek(resume);
            }
            if was_paused {
                if let Some(p) = &self.player {
                    p.pause();
                }
            }
        }
        Ok(())
    }

    /// Switch the configured device and reopen. Device names are the ones
    /// from `output_devices`; None means the system default.
    pub fn set_device(&mut self, name: Option<&str>) -> Result<(), String> {
        self.device_name = name.map(str::to_string);
        self.open_device()
    }

    pub fn has_device(&self) -> bool {
        self.player.is_some()
    }

    pub fn device_name(&self) -> Option<&str> {
        self.device_name.as_deref()
    }

    /// Drain the last device error recorded by the cpal callback.
    pub fn take_device_error(&mut self) -> Option<String> {
        let err = self
            .device_error
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        if err.is_some() {
            // The stream is dead; drop the player so every call is safe and
            // the UI can offer a reopen.
            self.last_pos = self.position();
            self.outgoing = None;
            self.player = None;
            self.sink = None;
        }
        err
    }

    /// Update live Audio Studio DSP parameters (lock-free).
    pub fn set_dsp(&self, a: &crate::settings::AudioSettings) {
        self.dsp.update(
            a.eq_enabled,
            &a.eq_bands_db,
            a.speed,
            a.bass_db,
            a.reverb,
            a.normalize_volume,
        );
    }

    /// True while a previous track is still fading out on the outgoing deck.
    pub fn is_crossfading(&self) -> bool {
        self.outgoing.is_some()
    }

    /// Move the active deck into the outgoing fade-out slot and spin up a
    /// fresh active deck on the same mixer so the next track overlaps with an
    /// equal-power cosine/sine crossfade.
    pub fn begin_crossfade(&mut self, duration: Duration) {
        let Some(sink) = &self.sink else {
            return;
        };
        let Some(old_player) = self.player.take() else {
            return;
        };
        let old_buf = match self.source.take() {
            Some(SourceKind::Buffer(b)) => Some(b),
            _ => None,
        };
        if let Some(prev) = self.outgoing.take() {
            prev.player.stop();
            if let Some(b) = prev.buffer {
                b.abort();
            }
        }
        self.outgoing = Some(OutgoingDeck {
            player: old_player,
            buffer: old_buf,
            started: Instant::now(),
            duration: duration.max(Duration::from_millis(200)),
            start_vol: self.volume,
        });
        let fresh = Player::connect_new(sink.mixer());
        fresh.set_volume(0.0);
        self.player = Some(Arc::new(fresh));
        self.total = None;
        self.source_pos = None;
        self.last_pos = Duration::ZERO;
    }

    /// Drive any active outgoing crossfade deck. Returns `true` while a
    /// crossfade is still animating (so the UI requests another repaint).
    pub fn tick_crossfade(&mut self) -> bool {
        let Some(out) = self.outgoing.as_ref() else {
            return false;
        };
        let p = (out.started.elapsed().as_secs_f32() / out.duration.as_secs_f32()).clamp(0.0, 1.0);
        let fade_out = (p * std::f32::consts::FRAC_PI_2).cos();
        out.player.set_volume(out.start_vol * fade_out);
        if p >= 1.0 || out.player.empty() {
            if let Some(done) = self.outgoing.take() {
                done.player.stop();
                if let Some(b) = done.buffer {
                    b.abort();
                }
            }
            return false;
        }
        true
    }

    fn append_source(&mut self) -> Result<(), String> {
        let Some(player) = &self.player else {
            return Err("no audio output device".to_string());
        };
        player.stop();
        match &self.source {
            Some(SourceKind::File(path)) => {
                let file = File::open(path).map_err(|e| format!("open audio file: {e}"))?;
                let decoder =
                    Decoder::try_from(file).map_err(|e| format!("decode audio file: {e}"))?;
                self.total = decoder.total_duration();
                let wrapped = DspSource::new(decoder, Arc::clone(&self.dsp));
                self.source_pos = Some(wrapped.position_frames());
                self.source_rate = wrapped.sample_rate().get().max(1);
                player.append(wrapped);
            }
            Some(SourceKind::Buffer(buf)) => {
                let reader = buf
                    .reader()
                    .map_err(|e| format!("open stream buffer: {e}"))?;
                let decoder =
                    Decoder::new_mp4(reader).map_err(|e| format!("decode stream: {e}"))?;
                self.total = decoder.total_duration();
                let wrapped = DspSource::new(decoder, Arc::clone(&self.dsp));
                self.source_pos = Some(wrapped.position_frames());
                self.source_rate = wrapped.sample_rate().get().max(1);
                player.append(wrapped);
            }
            None => return Err("no audio source loaded".to_string()),
        }
        player.set_volume(self.volume);
        player.play();
        Ok(())
    }

    /// Play a local file (cache or download).
    pub fn load_file(&mut self, path: &std::path::Path, volume: f32) -> Result<(), String> {
        // Never leave a previous stream's fetcher running.
        if let Some(SourceKind::Buffer(old)) = &self.source {
            old.abort();
        }
        self.source = Some(SourceKind::File(path.to_path_buf()));
        self.volume = volume;
        self.last_pos = Duration::ZERO;
        self.append_source()
    }

    /// Play a network stream through its shared buffer. All fetching is done
    /// by the provider; the decoder only reads local spool data.
    pub fn load_buffer(&mut self, buffer: Arc<StreamBuffer>, volume: f32) -> Result<(), String> {
        if let Some(SourceKind::Buffer(old)) = &self.source {
            old.abort();
        }
        self.source = Some(SourceKind::Buffer(buffer));
        self.volume = volume;
        self.last_pos = Duration::ZERO;
        self.append_source()
    }

    /// The decoder-reported duration of the current source, if known.
    pub fn total_duration(&self) -> Option<Duration> {
        self.total
    }

    /// The stream buffer behind the current source, if any.
    pub fn buffer(&self) -> Option<Arc<StreamBuffer>> {
        match &self.source {
            Some(SourceKind::Buffer(b)) => Some(Arc::clone(b)),
            _ => None,
        }
    }

    /// Restart the current source from the beginning by reopening it.
    /// (Seeking a finished rodio source to zero is a no-op in 0.23.)
    pub fn reload(&mut self, volume: f32) -> Result<(), String> {
        self.volume = volume;
        self.last_pos = Duration::ZERO;
        self.append_source()
    }

    /// Drop the current source entirely (track change). Aborts the stream
    /// fetcher so a switched-away track stops downloading.
    pub fn release(&mut self) {
        if let Some(out) = self.outgoing.take() {
            out.player.stop();
            if let Some(b) = out.buffer {
                b.abort();
            }
        }
        if let Some(SourceKind::Buffer(b)) = &self.source {
            b.abort();
        }
        if let Some(player) = &self.player {
            player.stop();
        }
        self.source = None;
        self.total = None;
        self.source_pos = None;
        self.last_pos = Duration::ZERO;
    }

    pub fn play(&self) {
        if let Some(p) = &self.player {
            p.play();
        }
    }

    pub fn toggle(&self) {
        if let Some(p) = &self.player {
            if p.is_paused() {
                p.play();
            } else {
                p.pause();
            }
        }
    }

    pub fn pause(&self) {
        if let Some(p) = &self.player {
            p.pause();
        }
    }

    pub fn is_paused(&self) -> bool {
        self.player.as_ref().map(|p| p.is_paused()).unwrap_or(true)
    }

    pub fn stop(&self) {
        if let Some(p) = &self.player {
            p.stop();
        }
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume;
        if let Some(p) = &self.player {
            p.set_volume(volume);
        }
    }

    /// Current play position in SOURCE time (the song's own timeline).
    /// Counted by the DSP source in input frames, so a speed change in Audio
    /// Studio never desyncs lyrics, the seek bar or end detection. Once the
    /// device is gone, the last known position is returned so a reopen can
    /// resume there.
    pub fn position(&mut self) -> Duration {
        // Show the target until the threaded seek lands.
        if self.seeks_pending.load(Ordering::Acquire) > 0 {
            return self.last_pos;
        }
        if let Some(frames) = &self.source_pos {
            let secs = frames.load(Ordering::Relaxed) as f64 / self.source_rate.max(1) as f64;
            let pos = Duration::from_secs_f64(secs);
            if pos > self.last_pos {
                self.last_pos = pos;
            }
            return pos;
        }
        self.last_pos
    }

    pub fn seek(&mut self, pos: Duration) -> Result<(), String> {
        let Some(player) = &self.player else {
            return Err("no audio output device".to_string());
        };
        // `try_seek` blocks until the audio thread has seeked. On a partly
        // downloaded stream that thread may be waiting for the network, so
        // the wait happens on a worker instead of the UI thread.
        let streaming = self
            .buffer()
            .is_some_and(|b| b.status() != BufferStatus::Complete);
        if streaming {
            let player = Arc::clone(player);
            let pending = &self.seeks_pending;
            let tx = self
                .seek_tx
                .get_or_insert_with(|| spawn_seek_worker(Arc::clone(pending)));
            pending.fetch_add(1, Ordering::Release);
            tx.send((player, pos))
                .map_err(|_| "seek worker stopped".to_string())?;
        } else {
            player
                .try_seek(pos)
                .map_err(|e| format!("seek failed: {e:?}"))?;
        }
        self.last_pos = pos;
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.player.as_ref().map(|p| p.empty()).unwrap_or(true)
    }

    /// Stream health for the UI: (status, buffered ahead, playhead).
    pub fn buffer_health(&self) -> Option<(BufferStatus, u64, u64)> {
        let buf = self.buffer()?;
        Some((buf.status(), buf.ahead(), buf.playhead()))
    }

    /// Bytes left in the stream from the playhead, when the size is known.
    pub fn buffer_remaining(&self) -> Option<u64> {
        self.buffer().and_then(|b| b.remaining())
    }
}
