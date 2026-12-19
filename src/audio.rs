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
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player, Source};

use crate::logging;
use crate::stream::{BufferStatus, StreamBuffer};

#[derive(Clone)]
enum SourceKind {
    File(PathBuf),
    Buffer(Arc<StreamBuffer>),
}

pub struct AudioEngine {
    _sink: Option<MixerDeviceSink>,
    player: Option<Player>,
    source: Option<SourceKind>,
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
            _sink: None,
            player: None,
            source: None,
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
        let was_paused = self
            .player
            .as_ref()
            .map(|p| p.is_paused())
            .unwrap_or(false);
        let player = Player::connect_new(sink.mixer());
        self._sink = Some(sink);
        self.player = Some(player);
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
            self.player = None;
            self._sink = None;
        }
        err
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
                player.append(decoder);
            }
            Some(SourceKind::Buffer(buf)) => {
                let reader = buf
                    .reader()
                    .map_err(|e| format!("open stream buffer: {e}"))?;
                let decoder =
                    Decoder::new_mp4(reader).map_err(|e| format!("decode stream: {e}"))?;
                self.total = decoder.total_duration();
                player.append(decoder);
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
        if let Some(SourceKind::Buffer(b)) = &self.source {
            b.abort();
        }
        if let Some(player) = &self.player {
            player.stop();
        }
        self.source = None;
        self.total = None;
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

    /// Current play position. Once the device is gone, the last known
    /// position is returned so a reopen can resume there.
    pub fn position(&mut self) -> Duration {
        if let Some(p) = &self.player {
            let pos = p.get_pos();
            if pos > self.last_pos {
                self.last_pos = pos;
            }
            pos
        } else {
            self.last_pos
        }
    }

    pub fn seek(&mut self, pos: Duration) -> Result<(), String> {
        let Some(player) = &self.player else {
            return Err("no audio output device".to_string());
        };
        player
            .try_seek(pos)
            .map_err(|e| format!("seek failed: {e:?}"))?;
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
}
