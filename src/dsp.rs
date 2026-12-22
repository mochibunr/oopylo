//! Pure-Rust audio DSP: variable-rate speed/pitch (Nightcore, Sped Up, Slowed),
//! dedicated bass shelf, 10-band ISO octave biquad equalizer, multi-tap comb
//! reverb/echo, adaptive loudness normalization, and a soft limiter.
//!
//! Zero allocations during playback. Parameter updates go through atomics
//! (`DspParams`) so dragging sliders reacts live without locking or
//! restarting playback.

use std::f32::consts::PI;
use std::num::NonZero;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use rodio::Source;

pub const EQ_BANDS: usize = 10;

/// Standard ISO 10-band center frequencies (Hz).
pub const EQ_FREQS: [f32; EQ_BANDS] = [
    31.25, 62.5, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

/// Short UI labels for each band.
pub const EQ_LABELS: [&str; EQ_BANDS] = [
    "31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k",
];

pub const EQ_MIN_DB: f32 = -12.0;
pub const EQ_MAX_DB: f32 = 12.0;
pub const SPEED_MIN: f32 = 0.50;
pub const SPEED_MAX: f32 = 1.50;

/// Snapshot of every live DSP control for a preset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PresetValues {
    pub bands_db: [f32; EQ_BANDS],
    pub speed: f32,
    pub bass_db: f32,
    pub reverb: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EqPreset {
    #[default]
    Flat,
    Nightcore,
    SpedUp,
    SlowedReverb,
    Reverb,
    BassBoost,
    Vocal,
    Warm,
    LateNight,
    Electronic,
    Acoustic,
    Custom,
}

impl EqPreset {
    #[cfg(test)]
    pub const ALL: &'static [EqPreset] = &[
        EqPreset::Flat,
        EqPreset::Nightcore,
        EqPreset::SpedUp,
        EqPreset::SlowedReverb,
        EqPreset::Reverb,
        EqPreset::BassBoost,
        EqPreset::Vocal,
        EqPreset::Warm,
        EqPreset::LateNight,
        EqPreset::Electronic,
        EqPreset::Acoustic,
        EqPreset::Custom,
    ];

    pub const CLICKABLE: &'static [EqPreset] = &[
        EqPreset::Flat,
        EqPreset::Nightcore,
        EqPreset::SpedUp,
        EqPreset::SlowedReverb,
        EqPreset::Reverb,
        EqPreset::BassBoost,
        EqPreset::Vocal,
        EqPreset::Warm,
        EqPreset::LateNight,
        EqPreset::Electronic,
        EqPreset::Acoustic,
    ];

    pub fn label(self) -> &'static str {
        match self {
            EqPreset::Flat => "Flat",
            EqPreset::Nightcore => "Nightcore",
            EqPreset::SpedUp => "Sped Up",
            EqPreset::SlowedReverb => "Slowed + Reverb",
            EqPreset::Reverb => "Reverb",
            EqPreset::BassBoost => "Bass Boost",
            EqPreset::Vocal => "Vocal",
            EqPreset::Warm => "Warm",
            EqPreset::LateNight => "Late Night",
            EqPreset::Electronic => "Electronic",
            EqPreset::Acoustic => "Acoustic",
            EqPreset::Custom => "Custom",
        }
    }

    /// Full preset parameter set (None for `Custom`, which keeps user values).
    pub fn values(self) -> Option<PresetValues> {
        Some(match self {
            EqPreset::Flat => PresetValues {
                bands_db: [0.0; EQ_BANDS],
                speed: 1.0,
                bass_db: 0.0,
                reverb: 0.0,
            },
            EqPreset::Nightcore => PresetValues {
                // User-tuned curve (2026-12-21).
                bands_db: [3.0, 4.0, 3.0, 0.0, -2.0, -2.0, 1.0, 3.0, 4.0, 3.0],
                speed: 1.25,
                bass_db: 2.0,
                reverb: 0.10,
            },
            EqPreset::SpedUp => PresetValues {
                // User-tuned curve (2026-12-21). The requested -4 dB preamp
                // has no home: the DSP chain has no preamp stage.
                bands_db: [2.0, 3.0, 2.0, -1.0, -2.0, 1.0, 3.0, 4.0, 4.0, 3.0],
                speed: 1.25,
                bass_db: 2.0,
                reverb: 0.05,
            },
            EqPreset::SlowedReverb => PresetValues {
                bands_db: [2.0, 1.5, 1.0, 0.0, -0.5, -1.0, -1.5, -2.0, -2.5, -3.0],
                speed: 0.85,
                bass_db: 2.5,
                reverb: 0.48,
            },
            EqPreset::Reverb => PresetValues {
                bands_db: [0.0; EQ_BANDS],
                speed: 1.0,
                bass_db: 0.0,
                reverb: 0.45,
            },
            EqPreset::BassBoost => PresetValues {
                bands_db: [6.0, 5.0, 3.5, 1.5, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0],
                speed: 1.0,
                bass_db: 4.0,
                reverb: 0.0,
            },
            EqPreset::Vocal => PresetValues {
                bands_db: [-2.0, -1.5, -0.5, 1.0, 3.0, 4.0, 3.5, 2.0, 0.5, -0.5],
                speed: 1.0,
                bass_db: 0.0,
                reverb: 0.0,
            },
            EqPreset::Warm => PresetValues {
                bands_db: [2.5, 2.0, 1.5, 0.5, 0.0, -0.5, -1.0, -1.5, -2.0, -2.5],
                speed: 1.0,
                bass_db: 1.5,
                reverb: 0.0,
            },
            EqPreset::LateNight => PresetValues {
                bands_db: [3.0, 2.0, 0.5, -1.0, -1.5, -0.5, 0.5, 1.0, 0.5, -0.5],
                speed: 1.0,
                bass_db: 1.0,
                reverb: 0.08,
            },
            EqPreset::Electronic => PresetValues {
                bands_db: [4.5, 4.0, 1.5, -0.5, -1.5, 0.5, 1.5, 3.0, 4.0, 3.5],
                speed: 1.0,
                bass_db: 3.0,
                reverb: 0.0,
            },
            EqPreset::Acoustic => PresetValues {
                bands_db: [2.0, 1.5, 1.0, 0.0, 1.0, 1.5, 2.0, 2.5, 2.0, 1.0],
                speed: 1.0,
                bass_db: 0.0,
                reverb: 0.10,
            },
            EqPreset::Custom => return None,
        })
    }
}

/// Lock-free DSP parameter block shared between the UI thread and audio thread.
pub struct DspParams {
    eq_enabled: AtomicBool,
    normalize: AtomicBool,
    generation: AtomicU32,
    bands_bits: [AtomicU32; EQ_BANDS],
    speed_bits: AtomicU32,
    bass_bits: AtomicU32,
    reverb_bits: AtomicU32,
}

impl Default for DspParams {
    fn default() -> Self {
        Self::new()
    }
}

impl DspParams {
    pub fn new() -> Self {
        Self {
            eq_enabled: AtomicBool::new(false),
            normalize: AtomicBool::new(false),
            generation: AtomicU32::new(1),
            bands_bits: std::array::from_fn(|_| AtomicU32::new(0.0f32.to_bits())),
            speed_bits: AtomicU32::new(1.0f32.to_bits()),
            bass_bits: AtomicU32::new(0.0f32.to_bits()),
            reverb_bits: AtomicU32::new(0.0f32.to_bits()),
        }
    }

    pub fn update(
        &self,
        eq_enabled: bool,
        bands_db: &[f32; EQ_BANDS],
        speed: f32,
        bass_db: f32,
        reverb: f32,
        normalize: bool,
    ) {
        self.eq_enabled.store(eq_enabled, Ordering::Relaxed);
        self.normalize.store(normalize, Ordering::Relaxed);
        for (slot, &db) in self.bands_bits.iter().zip(bands_db.iter()) {
            let clamped = if db.is_finite() {
                db.clamp(EQ_MIN_DB, EQ_MAX_DB)
            } else {
                0.0
            };
            slot.store(clamped.to_bits(), Ordering::Relaxed);
        }
        let spd = if speed.is_finite() {
            speed.clamp(SPEED_MIN, SPEED_MAX)
        } else {
            1.0
        };
        let bass = if bass_db.is_finite() {
            bass_db.clamp(EQ_MIN_DB, EQ_MAX_DB)
        } else {
            0.0
        };
        let rev = if reverb.is_finite() {
            reverb.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.speed_bits.store(spd.to_bits(), Ordering::Relaxed);
        self.bass_bits.store(bass.to_bits(), Ordering::Relaxed);
        self.reverb_bits.store(rev.to_bits(), Ordering::Relaxed);
        self.generation.fetch_add(1, Ordering::Release);
    }

    #[inline]
    fn eq_enabled(&self) -> bool {
        self.eq_enabled.load(Ordering::Relaxed)
    }

    #[inline]
    fn normalize(&self) -> bool {
        self.normalize.load(Ordering::Relaxed)
    }

    #[inline]
    fn generation(&self) -> u32 {
        self.generation.load(Ordering::Acquire)
    }

    fn read_bands(&self) -> [f32; EQ_BANDS] {
        std::array::from_fn(|i| f32::from_bits(self.bands_bits[i].load(Ordering::Relaxed)))
    }

    #[inline]
    fn read_speed(&self) -> f32 {
        f32::from_bits(self.speed_bits.load(Ordering::Relaxed))
    }

    #[inline]
    fn read_bass(&self) -> f32 {
        f32::from_bits(self.bass_bits.load(Ordering::Relaxed))
    }

    #[inline]
    fn read_reverb(&self) -> f32 {
        f32::from_bits(self.reverb_bits.load(Ordering::Relaxed))
    }
}

/// Direct Form II Transposed biquad filter.
#[derive(Clone, Copy, Debug)]
struct BiquadCoeffs {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl BiquadCoeffs {
    fn identity() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
        }
    }

    fn peaking(sample_rate: f32, freq: f32, q: f32, gain_db: f32) -> Self {
        if gain_db.abs() < 0.05 || freq >= sample_rate * 0.49 {
            return Self::identity();
        }
        let a = 10.0f32.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * freq / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);
        let a0 = 1.0 + alpha / a;
        Self {
            b0: (1.0 + alpha * a) / a0,
            b1: (-2.0 * cos_w0) / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: (-2.0 * cos_w0) / a0,
            a2: (1.0 - alpha / a) / a0,
        }
    }

    fn low_shelf(sample_rate: f32, freq: f32, gain_db: f32) -> Self {
        if gain_db.abs() < 0.05 || freq >= sample_rate * 0.49 {
            return Self::identity();
        }
        let a = 10.0f32.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * freq / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / 2.0 * 2.0f32.sqrt();
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
        let a0 = (a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
        Self {
            b0: (a * ((a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha)) / a0,
            b1: (2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0)) / a0,
            b2: (a * ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha)) / a0,
            a1: (-2.0 * ((a - 1.0) + (a + 1.0) * cos_w0)) / a0,
            a2: ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha) / a0,
        }
    }

    fn high_shelf(sample_rate: f32, freq: f32, gain_db: f32) -> Self {
        if gain_db.abs() < 0.05 || freq >= sample_rate * 0.49 {
            return Self::identity();
        }
        let a = 10.0f32.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * freq / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / 2.0 * 2.0f32.sqrt();
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
        let a0 = (a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
        Self {
            b0: (a * ((a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha)) / a0,
            b1: (-2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0)) / a0,
            b2: (a * ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha)) / a0,
            a1: (2.0 * ((a - 1.0) - (a + 1.0) * cos_w0)) / a0,
            a2: ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha) / a0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct BiquadState {
    z1: f32,
    z2: f32,
}

impl BiquadState {
    #[inline]
    fn process(&mut self, x: f32, c: BiquadCoeffs) -> f32 {
        let y = c.b0 * x + self.z1;
        self.z1 = c.b1 * x - c.a1 * y + self.z2;
        self.z2 = c.b2 * x - c.a2 * y;
        if y.is_finite() {
            y
        } else {
            self.z1 = 0.0;
            self.z2 = 0.0;
            0.0
        }
    }
}

/// One damped feedback comb filter used by the reverb tank.
struct CombFilter {
    buf: Vec<f32>,
    idx: usize,
    lp: f32,
}

impl CombFilter {
    fn new(len: usize) -> Self {
        Self {
            buf: vec![0.0; len.max(16)],
            idx: 0,
            lp: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, input: f32, feedback: f32, damp: f32) -> f32 {
        let out = self.buf[self.idx];
        self.lp = out * (1.0 - damp) + self.lp * damp;
        self.buf[self.idx] = input + self.lp * feedback;
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        out
    }

    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.idx = 0;
        self.lp = 0.0;
    }
}

/// Lightweight 4-tap damped Schroeder-style stereo reverb/echo.
struct ReverbTank {
    combs: [[CombFilter; 4]; 2],
}

impl ReverbTank {
    fn new(sample_rate: f32) -> Self {
        let scale = (sample_rate / 44_100.0).max(0.25);
        let lens = |spread: usize| {
            [
                ((1283 + spread) as f32 * scale) as usize,
                ((1637 + spread) as f32 * scale) as usize,
                ((1931 + spread) as f32 * scale) as usize,
                ((2269 + spread) as f32 * scale) as usize,
            ]
        };
        let l = lens(0);
        let r = lens(23);
        Self {
            combs: [
                [
                    CombFilter::new(l[0]),
                    CombFilter::new(l[1]),
                    CombFilter::new(l[2]),
                    CombFilter::new(l[3]),
                ],
                [
                    CombFilter::new(r[0]),
                    CombFilter::new(r[1]),
                    CombFilter::new(r[2]),
                    CombFilter::new(r[3]),
                ],
            ],
        }
    }

    #[inline]
    fn process(&mut self, ch: usize, x: f32, wet: f32) -> f32 {
        let bank = &mut self.combs[ch & 1];
        let fb = 0.62 + wet * 0.24; // lush echo tail up to 0.86
        let damp = 0.28;
        let sum = bank[0].process(x, fb, damp)
            + bank[1].process(x, fb, damp)
            + bank[2].process(x, fb, damp)
            + bank[3].process(x, fb, damp);
        let reverb_out = sum * 0.25;
        x * (1.0 - wet * 0.45) + reverb_out * (wet * 0.85)
    }

    fn clear(&mut self) {
        for bank in &mut self.combs {
            for c in bank {
                c.clear();
            }
        }
    }
}

/// Soft knee limiter keeping samples safely inside [-1.0, 1.0].
#[inline]
pub fn soft_limit(x: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    const KNEE: f32 = 0.90;
    let abs = x.abs();
    if abs <= KNEE {
        x
    } else {
        let excess = abs - KNEE;
        let compressed = KNEE + (1.0 - KNEE) * (excess / (1.0 - KNEE)).tanh();
        compressed.copysign(x)
    }
}

const MAX_CH: usize = 8;

/// Rodio `Source` wrapper applying speed/pitch resampling, bass shelf,
/// 10-band EQ, stereo reverb/echo, adaptive loudness normalization, and a soft
/// limiter.
pub struct DspSource<S> {
    inner: S,
    params: Arc<DspParams>,
    channels: usize,
    sample_rate: f32,
    cur_ch: usize,
    seen_gen: u32,
    /// Cached live scalar values refreshed once per frame on generation bump.
    speed: f32,
    reverb_wet: f32,
    bass_coeffs: BiquadCoeffs,
    bass_states: [BiquadState; MAX_CH],
    coeffs: [BiquadCoeffs; EQ_BANDS],
    states: [[BiquadState; EQ_BANDS]; MAX_CH],
    reverb: ReverbTank,
    /// Variable-rate linear-interpolation resampler state.
    prev_frame: [f32; MAX_CH],
    next_frame: [f32; MAX_CH],
    frac: f32,
    primed: bool,
    eof: bool,
    /// Adaptive loudness state (RMS envelope -> smooth gain trim).
    rms_sq: f32,
    norm_gain: f32,
    /// Input frames consumed, in source time. Shared with the audio engine
    /// so the UI clock is independent of the speed setting (a 1.25x speed
    /// changes how many output samples each source second produces, which
    /// breaks rodio's output-counted position for lyrics/seeks).
    pos_frames: Arc<AtomicU64>,
}

impl<S: Source<Item = f32>> DspSource<S> {
    pub fn new(inner: S, params: Arc<DspParams>) -> Self {
        let channels = (inner.channels().get() as usize).clamp(1, MAX_CH);
        let sample_rate = inner.sample_rate().get() as f32;
        let mut s = Self {
            inner,
            params,
            channels,
            sample_rate,
            cur_ch: 0,
            seen_gen: 0,
            speed: 1.0,
            reverb_wet: 0.0,
            bass_coeffs: BiquadCoeffs::identity(),
            bass_states: [BiquadState::default(); MAX_CH],
            coeffs: [BiquadCoeffs::identity(); EQ_BANDS],
            states: [[BiquadState::default(); EQ_BANDS]; MAX_CH],
            reverb: ReverbTank::new(sample_rate),
            prev_frame: [0.0; MAX_CH],
            next_frame: [0.0; MAX_CH],
            frac: 1.0,
            primed: false,
            eof: false,
            rms_sq: 0.04,
            norm_gain: 1.0,
            pos_frames: Arc::new(AtomicU64::new(0)),
        };
        s.refresh_coeffs();
        s
    }

    /// The source-time playhead counter (input frames consumed).
    pub fn position_frames(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.pos_frames)
    }

    fn refresh_coeffs(&mut self) {
        let gen = self.params.generation();
        if gen == self.seen_gen {
            return;
        }
        self.seen_gen = gen;
        if !self.params.eq_enabled() {
            self.speed = 1.0;
            self.reverb_wet = 0.0;
            self.bass_coeffs = BiquadCoeffs::identity();
            self.coeffs = [BiquadCoeffs::identity(); EQ_BANDS];
            return;
        }
        self.speed = self.params.read_speed().clamp(SPEED_MIN, SPEED_MAX);
        self.reverb_wet = self.params.read_reverb().clamp(0.0, 1.0);
        let bass_db = self.params.read_bass().clamp(EQ_MIN_DB, EQ_MAX_DB);
        self.bass_coeffs = BiquadCoeffs::low_shelf(self.sample_rate, 80.0, bass_db);
        let bands = self.params.read_bands();
        for (i, &freq) in EQ_FREQS.iter().enumerate() {
            let db = bands[i];
            self.coeffs[i] = match i {
                0 => BiquadCoeffs::low_shelf(self.sample_rate, freq, db),
                last if last == EQ_BANDS - 1 => {
                    BiquadCoeffs::high_shelf(self.sample_rate, freq, db)
                }
                _ => BiquadCoeffs::peaking(self.sample_rate, freq, 1.41, db),
            };
        }
    }

    fn read_input_frame(&mut self) -> Option<[f32; MAX_CH]> {
        let mut frame = [0.0; MAX_CH];
        for slot in frame.iter_mut().take(self.channels) {
            match self.inner.next() {
                Some(v) => *slot = v,
                None => {
                    self.eof = true;
                    return None;
                }
            }
        }
        self.pos_frames.fetch_add(1, Ordering::Relaxed);
        Some(frame)
    }

    fn next_resampled_sample(&mut self, ch: usize) -> Option<f32> {
        // Fast path: 1.0x speed reads straight through with zero interpolation.
        if (self.speed - 1.0).abs() < 0.002 && !self.primed {
            if ch == 0 {
                self.pos_frames.fetch_add(1, Ordering::Relaxed);
            }
            return self.inner.next();
        }
        if ch == 0 {
            if !self.primed {
                self.prev_frame = self.read_input_frame()?;
                self.next_frame = self.read_input_frame().unwrap_or(self.prev_frame);
                self.frac = 0.0;
                self.primed = true;
            } else {
                self.frac += self.speed;
                while self.frac >= 1.0 {
                    self.frac -= 1.0;
                    self.prev_frame = self.next_frame;
                    if let Some(f) = self.read_input_frame() {
                        self.next_frame = f;
                    } else if self.eof {
                        return None;
                    }
                }
            }
        }
        if self.eof {
            return None;
        }
        let a = self.prev_frame[ch];
        let b = self.next_frame[ch];
        Some(a + (b - a) * self.frac)
    }
}

impl<S: Source<Item = f32>> Iterator for DspSource<S> {
    type Item = f32;

    #[inline]
    fn next(&mut self) -> Option<f32> {
        let ch = self.cur_ch;
        if ch == 0 {
            self.refresh_coeffs();
        }
        let mut sample = self.next_resampled_sample(ch)?;
        self.cur_ch = (self.cur_ch + 1) % self.channels;

        if self.params.eq_enabled() && ch < MAX_CH {
            sample = self.bass_states[ch].process(sample, self.bass_coeffs);
            let st = &mut self.states[ch];
            for (band, c) in self.coeffs.iter().enumerate() {
                sample = st[band].process(sample, *c);
            }
            if self.reverb_wet > 0.005 {
                sample = self.reverb.process(ch, sample, self.reverb_wet);
            }
        }
        if self.params.normalize() {
            const TARGET_RMS: f32 = 0.20;
            const ALPHA: f32 = 0.0002;
            const GAIN_SMOOTH: f32 = 0.0004;
            self.rms_sq = self.rms_sq * (1.0 - ALPHA) + sample * sample * ALPHA;
            let rms = self.rms_sq.sqrt().max(0.02);
            let target_gain = (TARGET_RMS / rms).clamp(0.35, 2.2);
            self.norm_gain = self.norm_gain * (1.0 - GAIN_SMOOTH) + target_gain * GAIN_SMOOTH;
            sample *= self.norm_gain;
        } else {
            self.norm_gain = 1.0;
        }
        Some(soft_limit(sample))
    }
}

impl<S: Source<Item = f32>> Source for DspSource<S> {
    fn current_span_len(&self) -> Option<usize> {
        self.inner.current_span_len()
    }

    fn channels(&self) -> NonZero<u16> {
        self.inner.channels()
    }

    fn sample_rate(&self) -> NonZero<u32> {
        self.inner.sample_rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        self.bass_states = [BiquadState::default(); MAX_CH];
        self.states = [[BiquadState::default(); EQ_BANDS]; MAX_CH];
        self.reverb.clear();
        self.primed = false;
        self.eof = false;
        self.cur_ch = 0;
        self.frac = 0.0;
        // The playhead counter follows a SUCCESSFUL seek: rodio seeks the
        // source timeline, which is the time the counter measures.
        let result = self.inner.try_seek(pos);
        if result.is_ok() {
            self.pos_frames.store(
                (pos.as_secs_f64() * self.sample_rate as f64) as u64,
                Ordering::Relaxed,
            );
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Sine {
        freq: f32,
        sr: u32,
        idx: usize,
        len: usize,
    }

    impl Iterator for Sine {
        type Item = f32;
        fn next(&mut self) -> Option<f32> {
            if self.idx >= self.len {
                return None;
            }
            let t = self.idx as f32 / self.sr as f32;
            self.idx += 1;
            Some(0.3 * (2.0 * PI * self.freq * t).sin())
        }
    }

    impl Source for Sine {
        fn current_span_len(&self) -> Option<usize> {
            Some(self.len - self.idx)
        }
        fn channels(&self) -> NonZero<u16> {
            NonZero::new(1).unwrap()
        }
        fn sample_rate(&self) -> NonZero<u32> {
            NonZero::new(self.sr).unwrap()
        }
        fn total_duration(&self) -> Option<Duration> {
            Some(Duration::from_secs_f32(self.len as f32 / self.sr as f32))
        }
    }

    fn rms(samples: &[f32]) -> f32 {
        let sum: f32 = samples.iter().map(|s| s * s).sum();
        (sum / samples.len().max(1) as f32).sqrt()
    }

    #[test]
    fn flat_passthrough() {
        let params = Arc::new(DspParams::new());
        let dry: Vec<f32> = Sine {
            freq: 440.0,
            sr: 48_000,
            idx: 0,
            len: 2048,
        }
        .collect();
        let wet: Vec<f32> = DspSource::new(
            Sine {
                freq: 440.0,
                sr: 48_000,
                idx: 0,
                len: 2048,
            },
            params,
        )
        .collect();
        assert_eq!(dry.len(), wet.len());
        for (a, b) in dry.iter().zip(wet.iter()) {
            assert!((a - b).abs() < 1e-6);
        }
    }

    #[test]
    fn eq_boost_changes_band_energy() {
        let params = Arc::new(DspParams::new());
        let mut bands = [0.0; EQ_BANDS];
        bands[5] = 9.0; // +9 dB at 1 kHz
        params.update(true, &bands, 1.0, 0.0, 0.0, false);
        let dry: Vec<f32> = Sine {
            freq: 1000.0,
            sr: 48_000,
            idx: 0,
            len: 4800,
        }
        .collect();
        let wet: Vec<f32> = DspSource::new(
            Sine {
                freq: 1000.0,
                sr: 48_000,
                idx: 0,
                len: 4800,
            },
            params,
        )
        .collect();
        assert!(rms(&wet[480..]) > rms(&dry[480..]) * 1.8);
    }

    #[test]
    fn speed_and_reverb_process_cleanly() {
        let params = Arc::new(DspParams::new());
        let n = EqPreset::Nightcore.values().unwrap();
        params.update(true, &n.bands_db, n.speed, n.bass_db, n.reverb, false);
        let out: Vec<f32> = DspSource::new(
            Sine {
                freq: 440.0,
                sr: 48_000,
                idx: 0,
                len: 4800,
            },
            params,
        )
        .collect();
        // 1.25x speed should produce roughly 4800 / 1.25 = 3840 samples.
        assert!(out.len() > 3500 && out.len() < 4100, "got {}", out.len());
        assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
    }

    #[test]
    fn playhead_counts_source_frames_not_output_samples() {
        let params = Arc::new(DspParams::new());
        let n = EqPreset::Nightcore.values().unwrap(); // 1.25x speed
        params.update(true, &n.bands_db, n.speed, n.bass_db, n.reverb, false);
        let mut src = DspSource::new(
            Sine {
                freq: 440.0,
                sr: 48_000,
                idx: 0,
                len: 48_000,
            },
            params,
        );
        let pos = src.position_frames();
        // 4800 output frames at 1.25x consume ~6000 source frames.
        let _ = (&mut src).take(4800).count();
        let frames = pos.load(Ordering::Relaxed) as f32;
        assert!(
            (frames - 6000.0).abs() < 40.0,
            "playhead must be source time, got {frames}"
        );
        // A failed seek must not move the playhead (the audio did not move).
        let before = pos.load(Ordering::Relaxed);
        let _ = src.try_seek(Duration::from_secs(10));
        assert_eq!(pos.load(Ordering::Relaxed), before);
    }

    #[test]
    fn limiter_clamps_peaks() {
        assert_eq!(soft_limit(f32::NAN), 0.0);
        assert_eq!(soft_limit(f32::INFINITY), 0.0);
        assert!(soft_limit(5.0) <= 1.0);
        assert!(soft_limit(-5.0) >= -1.0);
        assert!((soft_limit(0.5) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn preset_curves_in_range() {
        for preset in EqPreset::ALL {
            if let Some(v) = preset.values() {
                for db in v.bands_db {
                    assert!((EQ_MIN_DB..=EQ_MAX_DB).contains(&db));
                }
                assert!((SPEED_MIN..=SPEED_MAX).contains(&v.speed));
                assert!((EQ_MIN_DB..=EQ_MAX_DB).contains(&v.bass_db));
                assert!((0.0..=1.0).contains(&v.reverb));
            }
        }
    }
}
