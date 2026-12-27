//! Application settings, persisted separately from the music library in
//! `settings.json` under the OS data dir.
//!
//! Rules: versioned, every field `#[serde(default)]` so old files load,
//! corruption backs the file up to `.bak` and falls back to defaults, saves
//! are atomic (temp + rename) and keep the previous file as `.bak`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::dsp::{EqPreset, EQ_BANDS, EQ_MAX_DB, EQ_MIN_DB, SPEED_MAX, SPEED_MIN};

pub const CURRENT_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    Auto,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Density {
    #[default]
    Comfortable,
    Compact,
}

/// Overall visual language: the Liquid Glass look, the quiet flat
/// "Calm" system from CALMDESIGN.md (warm neutrals, sage accent, no
/// glass), or Material 3 (tonal palette from the accent seed, flat
/// tonal surfaces, state layers - the system EchoMusic's UI follows).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiStyle {
    #[default]
    LiquidGlass,
    Calm,
    Material3,
}

impl UiStyle {
    /// Flat (glassless) styles: solid surfaces, no blur or backdrop
    /// effects. Both Calm and Material 3 are flat by definition.
    pub fn is_flat(self) -> bool {
        !matches!(self, UiStyle::LiquidGlass)
    }
}

/// Lyrics font size as a percentage (1..=100) of the maximum scale.
/// Stored as a plain number; old settings files that held the enum names
/// ("small".."extra_large") are accepted on load so an upgrade keeps the
/// user's choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LyricsSizePct(pub u32);

impl Default for LyricsSizePct {
    fn default() -> Self {
        // The old Medium look (100% of the reference scale).
        Self(71)
    }
}

impl LyricsSizePct {
    /// Scale factor for the lyrics line metrics: 100% is the old Extra
    /// Large (1.4x), so the slider covers every size the enum had.
    pub fn scale(self) -> f32 {
        1.4 * (self.0.clamp(1, 100) as f32) / 100.0
    }

    fn sanitized(self) -> Self {
        Self(self.0.clamp(1, 100))
    }
}

impl Serialize for LyricsSizePct {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(s)
    }
}

impl<'de> Deserialize<'de> for LyricsSizePct {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::{self, Visitor};
        struct V;
        impl Visitor<'_> for V {
            type Value = LyricsSizePct;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a lyrics size percentage or an old size name")
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(LyricsSizePct(v.min(100) as u32).sanitized())
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(LyricsSizePct(v.clamp(1, 100) as u32))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
                Ok(LyricsSizePct(v.round().clamp(1.0, 100.0) as u32))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(match v {
                    "small" => LyricsSizePct(61),
                    "large" => LyricsSizePct(86),
                    "extra_large" => LyricsSizePct(100),
                    _ => LyricsSizePct::default(),
                })
            }
        }
        d.deserialize_any(V)
    }
}

/// Accent presets. `Custom` carries the hex string in the field itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccentPreset {
    #[default]
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Pink,
    Custom,
}

/// Seek bar visual style (Android Material 3 family + the classic
/// flat look). Purely visual: lives under Appearance, not Playback.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeekBarStyle {
    /// Continuous flat track + circular dot thumb (the original look).
    Classic,
    /// Material 3 slider: straight tracks, gap around a pill handle,
    /// optional trailing stop dot.
    M3,
    /// Android media-player squiggle: traveling wave on the played part.
    M3Wavy,
    /// Material 3 Expressive: wave + bold pill + gaps + stop dot.
    #[default]
    M3Expressive,
    /// Wavy played part + dotted remaining track.
    M3Dotted,
}

/// Seek thumb shape, independent of the track style.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeekThumbStyle {
    /// Android vertical capsule; thins/tallens on hover and drag.
    #[default]
    Pill,
    /// Classic circle that grows on hover/drag.
    Circle,
    /// No thumb at rest; fades in only on hover/drag.
    Hidden,
}

/// Customization for every seek bar in the app (floating bar, rail,
/// Now Playing, immersive lyrics, and the Settings preview). Every
/// numeric field is clamped in `sanitized()`; the container
/// `#[serde(default)]` keeps old files loading with these defaults.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SeekBarSettings {
    pub style: SeekBarStyle,
    pub thumb: SeekThumbStyle,
    /// Wave height in points, clamped 1.5..=6.0.
    pub amplitude: f32,
    /// Wave period in points, clamped 16..=56.
    pub wavelength: f32,
    /// Wave scroll speed in cycles/second, clamped 0..=3 (0 = static).
    pub speed: f32,
    /// Track stroke thickness in points, clamped 2..=5.
    pub thickness: f32,
    /// Gap between track ends and the thumb (M3 styles), clamped 0..=8.
    pub thumb_gap: f32,
    /// Trailing stop-indicator dot at the end of the inactive track.
    pub stop_dot: bool,
    /// Smoothly flatten the wave when paused/idle.
    pub flatten_when_paused: bool,
    /// Smoothly flatten the wave under the pointer while scrubbing.
    pub flatten_while_dragging: bool,
    /// Indeterminate shimmer while buffering/reconnecting.
    pub buffering_animation: bool,
}

impl Default for SeekBarSettings {
    fn default() -> Self {
        Self {
            style: SeekBarStyle::M3Expressive,
            thumb: SeekThumbStyle::Pill,
            amplitude: 3.5,
            wavelength: 28.0,
            speed: 1.2,
            thickness: 3.0,
            thumb_gap: 4.0,
            stop_dot: true,
            flatten_when_paused: true,
            flatten_while_dragging: true,
            buffering_animation: true,
        }
    }
}

impl SeekBarSettings {
    /// Clamp every numeric field to its supported range (non-finite
    /// values fall back to the default), like the other sanitizers.
    pub fn sanitized(self) -> Self {
        let finite_or = |v: f32, d: f32| if v.is_finite() { v } else { d };
        Self {
            amplitude: finite_or(self.amplitude, 3.5).clamp(1.5, 6.0),
            wavelength: finite_or(self.wavelength, 28.0).clamp(16.0, 56.0),
            speed: finite_or(self.speed, 1.2).clamp(0.0, 3.0),
            thickness: finite_or(self.thickness, 3.0).clamp(2.0, 5.0),
            thumb_gap: finite_or(self.thumb_gap, 4.0).clamp(0.0, 8.0),
            ..self
        }
    }

    /// Styles whose played track is a wave.
    pub fn is_wavy(&self) -> bool {
        matches!(
            self.style,
            SeekBarStyle::M3Wavy | SeekBarStyle::M3Expressive | SeekBarStyle::M3Dotted
        )
    }

    /// Styles with a visible gap between track ends and thumb.
    pub fn uses_gap(&self) -> bool {
        self.style != SeekBarStyle::Classic
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub theme: ThemeMode,
    /// Liquid Glass or Calm (CALMDESIGN.md).
    pub style: UiStyle,
    pub accent: AccentPreset,
    /// Hex color used when `accent == Custom` ("#RRGGBB").
    pub accent_custom: String,
    /// UI scale in percent, clamped to 90..=150.
    pub ui_scale: u32,
    pub density: Density,
    pub reduce_motion: bool,
    pub reduce_transparency: bool,
    pub show_art_backdrop: bool,
    /// Adapt the accent color from the currently playing track's album art.
    pub adaptive_accent: bool,
    /// Sidebar width in points; None = automatic (~20% of the window).
    pub sidebar_width: Option<f32>,
    /// Tuck the floating player down to a slim progress pill while the
    /// pointer is away from the bottom edge (reveals on approach).
    pub auto_hide_player: bool,
    /// Fade the player's secondary actions after 4s without pointer
    /// movement (hover snaps them back).
    pub idle_fade_player: bool,
    /// Seek bar style customization (every seek surface reads this).
    pub seek_bar: SeekBarSettings,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Auto,
            style: UiStyle::LiquidGlass,
            accent: AccentPreset::Red,
            accent_custom: "#E5484D".to_string(),
            ui_scale: 100,
            density: Density::Comfortable,
            reduce_motion: false,
            reduce_transparency: false,
            show_art_backdrop: true,
            adaptive_accent: true,
            sidebar_width: None,
            auto_hide_player: false,
            idle_fade_player: false,
            seek_bar: SeekBarSettings::default(),
        }
    }
}

impl AccentPreset {
    /// Selectable presets in display order (Custom is edited by its hex
    /// field, not a swatch).
    pub const PRESETS: [AccentPreset; 7] = [
        AccentPreset::Red,
        AccentPreset::Orange,
        AccentPreset::Yellow,
        AccentPreset::Green,
        AccentPreset::Blue,
        AccentPreset::Purple,
        AccentPreset::Pink,
    ];

    /// Canonical RGB for this preset. The one source the theme, the audio
    /// accent extraction clamp and the Settings swatches all read.
    pub fn rgb(self, custom: &str) -> (u8, u8, u8) {
        match self {
            AccentPreset::Red => (0xE5, 0x48, 0x4D),
            // Orange and Yellow sit in the luminance band that keeps the
            // accent at least 3:1 on BOTH light and dark surfaces (WCAG
            // non-text contrast; measured in theme.rs tests). Brighter
            // originals failed on light, darker ones failed on dark.
            AccentPreset::Orange => (0xCF, 0x5A, 0x0F),
            AccentPreset::Yellow => (0xB0, 0x7A, 0x0C),
            // Darkened like Orange/Yellow: the original green measured
            // 2.96:1 on the light surface.
            AccentPreset::Green => (0x1E, 0x8E, 0x4F),
            AccentPreset::Blue => (0x2F, 0x7F, 0xE9),
            AccentPreset::Purple => (0x8E, 0x5C, 0xE6),
            AccentPreset::Pink => (0xE0, 0x5A, 0x9C),
            AccentPreset::Custom => parse_hex(custom).unwrap_or((0xE5, 0x48, 0x4D)),
        }
    }
}

impl Appearance {
    /// Accent RGB for the current preset.
    pub fn accent_rgb(&self) -> (u8, u8, u8) {
        self.accent.rgb(&self.accent_custom)
    }
}

/// "#RRGGBB" (leading # optional) -> rgb.
pub fn parse_hex(s: &str) -> Option<(u8, u8, u8)> {
    let s = s.trim().trim_start_matches('#');
    // Byte length and ASCII only: slicing a multibyte string would panic.
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some((r, g, b))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaybackSettings {
    pub default_volume: f32,
    pub resume_last_song: bool,
    /// Smoothly fade out and advance before a track ends.
    pub automix: bool,
    /// Fade-out duration in seconds (clamped 2..=12).
    pub automix_secs: u32,
    /// Automatically queue tracks related to the currently playing song.
    pub smart_queue: bool,
}

impl Default for PlaybackSettings {
    fn default() -> Self {
        Self {
            default_volume: 0.7,
            resume_last_song: true,
            automix: false,
            automix_secs: 5,
            smart_queue: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioSettings {
    /// Output device name; None = system default.
    pub output_device: Option<String>,
    /// Target buffered-ahead audio in seconds.
    pub buffer_ahead_secs: u32,
    pub verbose_audio_logging: bool,
    /// Enable the 10-band biquad equalizer.
    pub eq_enabled: bool,
    /// Active EQ preset (`Custom` retains `eq_bands_db`).
    pub eq_preset: EqPreset,
    /// 10-band ISO octave gains in dB (-12..=12).
    pub eq_bands_db: [f32; EQ_BANDS],
    /// Playback speed / pitch multiplier (0.50..=1.50; Nightcore ~1.25).
    pub speed: f32,
    /// Dedicated 80 Hz low-shelf bass boost/cut in dB (-12..=12).
    pub bass_db: f32,
    /// Stereo reverb/echo wet mix (0.0..=1.0).
    pub reverb: f32,
    /// Adaptive RMS loudness normalization.
    pub normalize_volume: bool,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            output_device: None,
            // 8 s of ahead (~2 MiB at 256 KiB/s model) gives a real
            // cushion against mid-song stalls without making the first
            // load feel heavy; the fetcher still starts playback after
            // only ~96 KiB of header data.
            buffer_ahead_secs: 8,
            verbose_audio_logging: false,
            eq_enabled: false,
            eq_preset: EqPreset::Flat,
            eq_bands_db: [0.0; EQ_BANDS],
            speed: 1.0,
            bass_db: 0.0,
            reverb: 0.0,
            normalize_volume: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LyricsAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// Where the active line rests in the lyrics view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LyricsPosition {
    #[default]
    Center,
    Upper,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LyricsBackground {
    /// Blurred cover art.
    #[default]
    Artwork,
    /// Drifting washes of the cover's colours.
    Gradient,
    Black,
    /// The app theme's own surface.
    Theme,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LyricsWeight {
    #[default]
    Regular,
    Medium,
    Bold,
}

/// How the active lyric line is emphasized.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LyricsHighlight {
    /// Word-by-word wipe (or full-line color when no word timings).
    #[default]
    Wipe,
    /// Soft glow / elevated opacity on the whole active line.
    SoftGlow,
    /// Thin underline under the active line.
    Underline,
}

/// Lyrics sources, tried in the user's saved order. The first result with
/// word timings wins; a line/plain result is kept only as fallback
/// (DEC-0027).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LyricsProvider {
    BetterLyrics,
    Unison,
    LyricsPlus,
    Kugou,
    Lrclib,
    Lastwave,
    Amll,
    YtMusic,
    BiniLyrics,
    QqMusic,
    NetEase,
}

impl LyricsProvider {
    pub const ALL: [LyricsProvider; 11] = [
        Self::Lrclib,
        Self::BetterLyrics,
        Self::Unison,
        Self::BiniLyrics,
        Self::LyricsPlus,
        Self::QqMusic,
        Self::NetEase,
        Self::Amll,
        Self::Lastwave,
        Self::Kugou,
        Self::YtMusic,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::BetterLyrics => "Better Lyrics",
            Self::Unison => "Unison",
            Self::LyricsPlus => "LyricsPlus",
            Self::Kugou => "KuGou",
            Self::Lrclib => "LRCLIB",
            Self::Lastwave => "LastWave",
            Self::Amll => "AMLL TTML",
            Self::YtMusic => "YouTube Music",
            Self::BiniLyrics => "BiniLyrics",
            Self::QqMusic => "QQ Music",
            Self::NetEase => "NetEase Cloud Music",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::BetterLyrics => "Word-timed TTML",
            Self::Unison => "Community lyrics, TTML or LRC",
            Self::LyricsPlus => "Syllable-level timings",
            Self::Kugou => "Large karaoke catalog, strong on Asian music",
            Self::Lrclib => "Open lyrics database; word sync when available",
            Self::Lastwave => "Word-level timings, keyless",
            Self::Amll => "Community TTML with word timings",
            Self::YtMusic => "Official catalog lyrics by video id; text only",
            Self::BiniLyrics => "Apple-style TTML catalogue",
            Self::QqMusic => "Word timings, via Better Lyrics",
            Self::NetEase => "Word timings, strong on Asian music",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LyricsSettings {
    pub size: LyricsSizePct,
    /// How lyric lines are aligned in their column.
    pub align: LyricsAlign,
    pub word_by_word: bool,
    pub default_offset: f32,
    pub backdrop_blur: f32,
    /// Sources tried top to bottom; empty means all in the default order.
    pub providers: Vec<LyricsProvider>,
    /// Which set of sources the saved list has seen (0 = the first four).
    #[serde(default)]
    pub providers_rev: u32,
    /// Extra scale applied only to the active line (1.0 = same as neighbors
    /// at dist 0; 1.15 ≈ previous hard-coded look). Clamped 1.0..=1.6.
    #[serde(default = "default_active_boost")]
    pub active_boost: f32,
    /// Base opacity for distant (inactive) lines. Clamped 0.15..=0.7.
    #[serde(default = "default_inactive_alpha")]
    pub inactive_alpha: f32,
    /// Multiplier on the vertical gap between lines. Clamped 0.6..=1.8.
    #[serde(default = "default_line_gap")]
    pub line_gap: f32,
    /// How the currently sung line is emphasized.
    #[serde(default)]
    pub highlight: LyricsHighlight,
    pub position: LyricsPosition,
    /// Fade lines that were already sung more than upcoming ones.
    pub dim_past: bool,
    /// Paint sung words in the accent colour.
    pub accent_words: bool,
    /// Gaussian blur of lines already sung and still to come, in points.
    pub blur_past: f32,
    pub blur_next: f32,
    pub background: LyricsBackground,
    pub bg_dim: f32,
    /// Opacity of the not-yet-sung part of the active line.
    pub unsung_alpha: f32,
    pub weight: LyricsWeight,
    /// Every line the same size, as Apple Music does.
    pub uniform_size: bool,
    pub word_lift: bool,
    pub glow: bool,
    pub show_roman: bool,
    pub online_roman: bool,
    pub duet_sides: bool,
    pub background_vocals: bool,
    /// Sources shown word by word even when they time syllables.
    pub word_mode: Vec<LyricsProvider>,
}

pub const LYRICS_PRESETS: [&str; 6] = [
    "Apple Music",
    "Apple Music Refined",
    "Karaoke",
    "Cinema",
    "Minimal",
    "Classic",
];

impl LyricsSettings {
    /// Change only the look; sources, offset and romanization are kept.
    pub fn apply_preset(&mut self, i: usize) {
        let d = LyricsSettings::default();
        let mut p = d.clone();
        match i {
            // Big uniform bold text, depth blur, moving cover colours.
            0 => {
                p.size = LyricsSizePct(90);
                p.uniform_size = true;
                p.weight = LyricsWeight::Bold;
                p.position = LyricsPosition::Upper;
                p.inactive_alpha = 0.36;
                p.unsung_alpha = 0.36;
                p.line_gap = 1.2;
                p.blur_past = 8.0;
                p.blur_next = 8.0;
                p.background = LyricsBackground::Gradient;
                p.bg_dim = 0.35;
                p.word_lift = true;
                p.glow = true;
            }
            // Same, but you can read ahead and contrast is higher.
            1 => {
                p.size = LyricsSizePct(84);
                p.uniform_size = true;
                p.weight = LyricsWeight::Bold;
                p.position = LyricsPosition::Upper;
                p.inactive_alpha = 0.46;
                p.unsung_alpha = 0.46;
                p.line_gap = 1.3;
                p.blur_past = 8.0;
                p.blur_next = 4.5;
                p.dim_past = true;
                p.background = LyricsBackground::Gradient;
                p.bg_dim = 0.5;
                p.word_lift = true;
                p.glow = true;
            }
            2 => {
                p.size = LyricsSizePct(86);
                p.align = LyricsAlign::Center;
                p.weight = LyricsWeight::Bold;
                p.active_boost = 1.3;
                p.accent_words = true;
                p.highlight = LyricsHighlight::SoftGlow;
                p.blur_past = 5.0;
                p.blur_next = 5.0;
                p.background = LyricsBackground::Gradient;
                p.glow = true;
            }
            3 => {
                p.size = LyricsSizePct(92);
                p.align = LyricsAlign::Center;
                p.uniform_size = true;
                p.inactive_alpha = 0.25;
                p.blur_past = 10.0;
                p.blur_next = 10.0;
                p.bg_dim = 0.75;
            }
            4 => {
                p.align = LyricsAlign::Center;
                p.uniform_size = true;
                p.inactive_alpha = 0.22;
                p.line_gap = 1.4;
                p.background = LyricsBackground::Black;
            }
            5 => {}
            _ => return,
        }
        self.size = p.size;
        self.align = p.align;
        self.active_boost = p.active_boost;
        self.inactive_alpha = p.inactive_alpha;
        self.line_gap = p.line_gap;
        self.highlight = p.highlight;
        self.position = p.position;
        self.dim_past = p.dim_past;
        self.accent_words = p.accent_words;
        self.blur_past = p.blur_past;
        self.blur_next = p.blur_next;
        self.background = p.background;
        self.bg_dim = p.bg_dim;
        self.unsung_alpha = p.unsung_alpha;
        self.weight = p.weight;
        self.uniform_size = p.uniform_size;
        self.word_lift = p.word_lift;
        self.glow = p.glow;
    }

    /// The preset matching the current look, if any.
    pub fn preset(&self) -> Option<usize> {
        (0..LYRICS_PRESETS.len()).find(|&i| {
            let mut same = self.clone();
            same.apply_preset(i);
            same == *self
        })
    }
}

fn default_active_boost() -> f32 {
    1.15
}
fn default_inactive_alpha() -> f32 {
    0.40
}
fn default_line_gap() -> f32 {
    1.0
}

impl Default for LyricsSettings {
    fn default() -> Self {
        Self {
            size: LyricsSizePct::default(),
            align: LyricsAlign::Left,
            word_by_word: true,
            default_offset: 0.0,
            backdrop_blur: 28.0,
            providers: LyricsProvider::ALL.to_vec(),
            providers_rev: 2,
            active_boost: default_active_boost(),
            inactive_alpha: default_inactive_alpha(),
            line_gap: default_line_gap(),
            highlight: LyricsHighlight::default(),
            position: LyricsPosition::default(),
            dim_past: false,
            accent_words: false,
            blur_past: 0.0,
            blur_next: 0.0,
            background: LyricsBackground::Artwork,
            bg_dim: 0.62,
            unsung_alpha: 0.4,
            weight: LyricsWeight::Regular,
            uniform_size: false,
            word_lift: false,
            glow: false,
            show_roman: true,
            online_roman: false,
            duet_sides: true,
            background_vocals: true,
            word_mode: Vec::new(),
        }
    }
}

/// Home page personalization: which shelves show and how adventurous the
/// picks are. Picks are preference-based, never history-based.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HomePrefs {
    pub show_quick_access: bool,
    pub show_made_for_you: bool,
    pub show_playlists: bool,
    /// "Popular in <region>" shelf fed by the source's country charts.
    pub show_country: bool,
    /// The YouTube Music Home feed (Echo-style browse sections) at the
    /// top of Home.
    pub show_ytm_feed: bool,
    /// Maximum cards drawn per shelf (3..=6).
    pub cards_per_shelf: u32,
    /// 0 = stay close to your strongest saves, 1 = explore more.
    pub variety: f32,
}

impl Default for HomePrefs {
    fn default() -> Self {
        Self {
            show_quick_access: true,
            show_made_for_you: true,
            show_playlists: true,
            show_country: true,
            show_ytm_feed: true,
            cards_per_shelf: 6,
            variety: 0.45,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StorageSettings {
    /// Download folder override; None = default inside the data dir.
    pub download_folder: Option<PathBuf>,
    /// Cache cap in MB (default 512).
    pub cache_cap_mb: u64,
}

impl Default for StorageSettings {
    fn default() -> Self {
        Self {
            download_folder: None,
            cache_cap_mb: 512,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SystemSettings {
    pub media_keys: bool,
    pub toast_on_track_change: bool,
    pub remember_window: bool,
    pub remember_page: bool,
    /// ISO 3166 alpha-2 country code sent to the source (YouTube `GL`),
    /// so search, radio and the Home charts follow the user's country.
    /// Defaults from the OS locale when readable, else "US".
    pub region: String,
}

impl Default for SystemSettings {
    fn default() -> Self {
        Self {
            media_keys: true,
            toast_on_track_change: false,
            remember_window: true,
            remember_page: true,
            region: default_region(),
        }
    }
}

/// Best-effort country from the environment: `LANG`/`LC_ALL` like
/// `en_GB.UTF-8` or `id_ID` carry the region after the underscore.
/// Windows GUI apps usually have neither, so "US" (the source default)
/// remains the fallback; the user can change it in Settings > System.
fn default_region() -> String {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(v) = std::env::var(key) {
            let base = v.split('.').next().unwrap_or("");
            if let Some(region) = base.split(['_', '-']).nth(1) {
                let r = region.trim().to_ascii_uppercase();
                if r.len() == 2 && r.chars().all(|c| c.is_ascii_alphabetic()) {
                    return r;
                }
            }
        }
    }
    "US".to_string()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub version: u32,
    pub appearance: Appearance,
    pub playback: PlaybackSettings,
    pub audio: AudioSettings,
    pub lyrics: LyricsSettings,
    pub storage: StorageSettings,
    pub system: SystemSettings,
    pub home: HomePrefs,
    /// Last visited page folder value (for "remember page").
    pub last_page: usize,
    /// Last window size in points (for "remember window").
    pub window_size: Option<(f32, f32)>,
    /// Last played track id + position, for "resume last song".
    pub last_track_id: Option<String>,
    pub last_position_secs: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: CURRENT_VERSION,
            appearance: Appearance::default(),
            playback: PlaybackSettings::default(),
            audio: AudioSettings::default(),
            lyrics: LyricsSettings::default(),
            storage: StorageSettings::default(),
            system: SystemSettings::default(),
            home: HomePrefs::default(),
            last_page: 0,
            window_size: None,
            last_track_id: None,
            last_position_secs: 0.0,
        }
    }
}

impl Settings {
    /// Load settings. Returns them plus a notice when a damaged file was
    /// preserved and/or a backup was restored. A damaged file moves to
    /// `settings.corrupt-<stamp>.json` (unique, never overwritten by a
    /// later save), then the last good `.bak` is tried before defaults.
    /// The backup is also tried if the primary file is missing or unreadable.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        let (mut settings, notice) =
            crate::library::load_json_with_backup::<Self>(path, "Settings", "using defaults");
        settings.migrate();
        settings.sanitize();
        (settings, notice)
    }

    /// Bring older files forward. Each step is additive so a file from any
    /// past version loads.
    pub fn migrate(&mut self) {
        // v0 = pre-versioning (defaults filled every missing field through
        // serde); a file from a newer build keeps what parses.
        self.version = if self.version == 0 {
            1
        } else {
            self.version.min(CURRENT_VERSION)
        };
    }

    /// Clamp values that came from a file a human may have edited.
    pub fn sanitize(&mut self) {
        self.appearance.ui_scale = self.appearance.ui_scale.clamp(90, 150);
        self.appearance.sidebar_width = self.appearance.sidebar_width.map(|w| w.clamp(48.0, 480.0));
        self.playback.default_volume = self.playback.default_volume.clamp(0.0, 1.0);
        // Lyrics sources: dedupe keeping the user's order; an empty list
        // means "all, in the default order".
        let mut providers: Vec<LyricsProvider> = Vec::new();
        for p in self.lyrics.providers.drain(..) {
            if !providers.contains(&p) {
                providers.push(p);
            }
        }
        if providers.is_empty() {
            providers = LyricsProvider::ALL.to_vec();
        }
        for blur in [&mut self.lyrics.blur_past, &mut self.lyrics.blur_next] {
            *blur = blur.clamp(0.0, 14.0);
        }
        self.lyrics.bg_dim = self.lyrics.bg_dim.clamp(0.0, 0.9);
        self.lyrics.unsung_alpha = self.lyrics.unsung_alpha.clamp(0.15, 0.8);
        // A list saved before the new sources existed gains them once.
        if self.lyrics.providers_rev < 2 {
            for p in LyricsProvider::ALL {
                if !providers.contains(&p) {
                    providers.push(p);
                }
            }
            self.lyrics.providers_rev = 2;
        }
        self.lyrics.providers = providers;
        self.home.cards_per_shelf = self.home.cards_per_shelf.clamp(3, 6);
        self.home.variety = if self.home.variety.is_finite() {
            self.home.variety.clamp(0.0, 1.0)
        } else {
            0.45
        };
        self.audio.buffer_ahead_secs = self.audio.buffer_ahead_secs.clamp(1, 30);
        for db in &mut self.audio.eq_bands_db {
            *db = if db.is_finite() {
                db.clamp(EQ_MIN_DB, EQ_MAX_DB)
            } else {
                0.0
            };
        }
        self.audio.speed = if self.audio.speed.is_finite() {
            self.audio.speed.clamp(SPEED_MIN, SPEED_MAX)
        } else {
            1.0
        };
        self.audio.bass_db = if self.audio.bass_db.is_finite() {
            self.audio.bass_db.clamp(EQ_MIN_DB, EQ_MAX_DB)
        } else {
            0.0
        };
        self.audio.reverb = if self.audio.reverb.is_finite() {
            self.audio.reverb.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.lyrics.default_offset = self.lyrics.default_offset.clamp(-5.0, 5.0);
        self.lyrics.active_boost = if self.lyrics.active_boost.is_finite() {
            self.lyrics.active_boost.clamp(1.0, 1.6)
        } else {
            default_active_boost()
        };
        self.lyrics.inactive_alpha = if self.lyrics.inactive_alpha.is_finite() {
            self.lyrics.inactive_alpha.clamp(0.15, 0.7)
        } else {
            default_inactive_alpha()
        };
        self.lyrics.line_gap = if self.lyrics.line_gap.is_finite() {
            self.lyrics.line_gap.clamp(0.6, 1.8)
        } else {
            default_line_gap()
        };
        self.appearance.seek_bar = self.appearance.seek_bar.sanitized();
        // Region: a 2-letter uppercase ASCII code, else the source default.
        let r = self.system.region.trim().to_ascii_uppercase();
        self.system.region = if r.len() == 2 && r.chars().all(|c| c.is_ascii_alphabetic()) {
            r
        } else {
            "US".to_string()
        };
        self.lyrics.backdrop_blur = self.lyrics.backdrop_blur.clamp(0.0, 60.0);
        self.lyrics.size = self.lyrics.size.sanitized();
        self.storage.cache_cap_mb = self.storage.cache_cap_mb.clamp(64, 8192);
    }

    /// Atomic-ish save that keeps the previous file as `.bak`. Errors are
    /// returned so the caller can surface them instead of losing data
    /// silently.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
        let text =
            serde_json::to_string_pretty(self).map_err(|e| format!("serialize settings: {e}"))?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| format!("write {}: {e}", tmp.display()))?;
        if path.exists() {
            let bak = path.with_extension("json.bak");
            std::fs::copy(path, &bak).map_err(|e| format!("back up {}: {e}", bak.display()))?;
        }
        std::fs::rename(&tmp, path).map_err(|e| format!("replace {}: {e}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_roundtrip() {
        let s = Settings::default();
        assert_eq!(s.version, CURRENT_VERSION);
        assert_eq!(s.appearance.theme, ThemeMode::Auto);
        assert_eq!(s.playback.default_volume, 0.7);
        let text = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn old_file_loads_with_defaults_for_new_fields() {
        // A minimal "old" file: only volume and theme, no version.
        let text = r#"{"appearance":{"theme":"dark"},"playback":{"default_volume":0.4}}"#;
        let mut s: Settings = serde_json::from_str(text).unwrap();
        s.migrate();
        s.sanitize();
        assert_eq!(s.version, CURRENT_VERSION);
        assert_eq!(s.appearance.theme, ThemeMode::Dark);
        assert_eq!(s.playback.default_volume, 0.4);
        assert_eq!(s.audio.buffer_ahead_secs, 8, "new fields take defaults");
        assert_eq!(s.storage.cache_cap_mb, 512);
        assert_eq!(
            s.lyrics.providers,
            LyricsProvider::ALL.to_vec(),
            "missing lyrics sources default to all"
        );
        assert_eq!(
            s.appearance.seek_bar,
            SeekBarSettings::default(),
            "missing seek bar settings take defaults"
        );
    }

    #[test]
    fn region_sanitizes_and_roundtrips() {
        let mut s = Settings::default();
        s.system.region = " id ".to_string();
        s.sanitize();
        assert_eq!(s.system.region, "ID", "trimmed + uppercased");
        s.system.region = "Narnia".to_string();
        s.sanitize();
        assert_eq!(
            s.system.region, "US",
            "invalid falls back to the source default"
        );
        s.system.region = "GB".to_string();
        let text = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(back.system.region, "GB");
        // Old files without the field get the locale-derived default.
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(old.system.region, default_region());
    }

    #[test]
    fn seek_bar_settings_roundtrip_and_sanitize() {
        // Defaults are the Material 3 Expressive look.
        let d = SeekBarSettings::default();
        assert_eq!(d.style, SeekBarStyle::M3Expressive);
        assert_eq!(d.thumb, SeekThumbStyle::Pill);
        assert!(d.is_wavy() && d.uses_gap());
        assert!(!SeekBarSettings {
            style: SeekBarStyle::Classic,
            ..d
        }
        .is_wavy());
        assert!(!SeekBarSettings {
            style: SeekBarStyle::Classic,
            ..d
        }
        .uses_gap());

        // Every enum variant round-trips through JSON.
        for style in [
            SeekBarStyle::Classic,
            SeekBarStyle::M3,
            SeekBarStyle::M3Wavy,
            SeekBarStyle::M3Expressive,
            SeekBarStyle::M3Dotted,
        ] {
            let s = SeekBarSettings {
                style,
                ..SeekBarSettings::default()
            };
            let text = serde_json::to_string(&s).unwrap();
            let back: SeekBarSettings = serde_json::from_str(&text).unwrap();
            assert_eq!(back.style, style, "style round-trip via {text}");
        }
        for thumb in [
            SeekThumbStyle::Pill,
            SeekThumbStyle::Circle,
            SeekThumbStyle::Hidden,
        ] {
            let s = SeekBarSettings {
                thumb,
                ..SeekBarSettings::default()
            };
            let text = serde_json::to_string(&s).unwrap();
            let back: SeekBarSettings = serde_json::from_str(&text).unwrap();
            assert_eq!(back.thumb, thumb, "thumb round-trip via {text}");
        }

        // Out-of-range and non-finite values clamp in sanitize().
        let mut s = Settings::default();
        s.appearance.seek_bar = SeekBarSettings {
            amplitude: 99.0,
            wavelength: 1.0,
            speed: f32::NAN,
            thickness: 0.0,
            thumb_gap: -3.0,
            ..SeekBarSettings::default()
        };
        s.sanitize();
        let sb = s.appearance.seek_bar;
        assert_eq!(sb.amplitude, 6.0);
        assert_eq!(sb.wavelength, 16.0);
        assert_eq!(sb.speed, 1.2, "NaN speed falls back to the default");
        assert_eq!(sb.thickness, 2.0);
        assert_eq!(sb.thumb_gap, 0.0);

        // Full-settings round-trip preserves a customized seek bar.
        let mut s = Settings::default();
        s.appearance.seek_bar = SeekBarSettings {
            style: SeekBarStyle::M3Dotted,
            thumb: SeekThumbStyle::Hidden,
            amplitude: 5.0,
            speed: 0.0,
            stop_dot: false,
            ..SeekBarSettings::default()
        };
        let text = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(back.appearance.seek_bar, s.appearance.seek_bar);
    }

    #[test]
    fn old_lyrics_size_names_migrate_to_percent() {
        // Old enum strings load as the equivalent percentage.
        let old: Settings = serde_json::from_str(r#"{"lyrics":{"size":"large"}}"#).unwrap();
        assert_eq!(old.lyrics.size, LyricsSizePct(86));
        let old: Settings = serde_json::from_str(r#"{"lyrics":{"size":"extra_large"}}"#).unwrap();
        assert_eq!(old.lyrics.size, LyricsSizePct(100));
        // Numbers are percentages, clamped on load.
        let num: Settings = serde_json::from_str(r#"{"lyrics":{"size":42}}"#).unwrap();
        assert_eq!(num.lyrics.size, LyricsSizePct(42));
        let num: Settings = serde_json::from_str(r#"{"lyrics":{"size":0}}"#).unwrap();
        assert_eq!(num.lyrics.size, LyricsSizePct(1));
        // Saved back as a plain number.
        let text = serde_json::to_string(&Settings::default()).unwrap();
        assert!(text.contains("\"size\":71"));
    }

    #[test]
    fn lyrics_provider_order_roundtrip_and_sanitize() {
        let mut s = Settings::default();
        s.lyrics.providers = vec![
            LyricsProvider::Amll,
            LyricsProvider::Lrclib,
            LyricsProvider::Lrclib,
        ];
        s.sanitize();
        assert_eq!(
            s.lyrics.providers,
            vec![LyricsProvider::Amll, LyricsProvider::Lrclib],
            "deduped, user order kept"
        );
        let text = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(back.lyrics.providers, s.lyrics.providers);
        // An empty selection means all sources (never "lyrics disabled").
        s.lyrics.providers.clear();
        s.sanitize();
        assert_eq!(s.lyrics.providers, LyricsProvider::ALL.to_vec());
    }

    #[test]
    fn corrupt_file_is_preserved_across_saves() {
        let dir = std::env::temp_dir().join(format!("oopylo-settings-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, "{nope").unwrap();
        let (s, notice) = Settings::load(&path);
        assert_eq!(s, Settings::default());
        assert!(notice.unwrap_or_default().contains("damaged"));
        // Two saves must not destroy the preserved original.
        s.save(&path).unwrap();
        s.save(&path).unwrap();
        let corrupt = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .find(|e| e.file_name().to_string_lossy().contains("corrupt"))
            .expect("damaged settings kept under a unique name");
        assert_eq!(std::fs::read_to_string(corrupt.path()).unwrap(), "{nope");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_settings_restores_from_backup() {
        let dir =
            std::env::temp_dir().join(format!("oopylo-settings-missing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let backup = Settings {
            playback: PlaybackSettings {
                default_volume: 0.37,
                ..Default::default()
            },
            ..Default::default()
        };
        std::fs::write(
            path.with_extension("json.bak"),
            serde_json::to_vec(&backup).unwrap(),
        )
        .unwrap();

        let (loaded, notice) = Settings::load(&path);
        assert_eq!(loaded.playback.default_volume, 0.37);
        assert!(notice
            .unwrap_or_default()
            .contains("restored from the backup"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_load_roundtrip_and_sanitize() {
        let dir = std::env::temp_dir().join(format!("oopylo-settings-rt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");
        let mut s = Settings::default();
        s.appearance.ui_scale = 999;
        s.audio.buffer_ahead_secs = 999;
        s.sanitize();
        assert_eq!(s.appearance.ui_scale, 150);
        assert_eq!(s.audio.buffer_ahead_secs, 30);
        s.save(&path).unwrap();
        let (back, _) = Settings::load(&path);
        assert_eq!(back.appearance.ui_scale, 150);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hex_parsing() {
        assert_eq!(parse_hex("#E5484D"), Some((0xE5, 0x48, 0x4D)));
        assert_eq!(parse_hex("30a46c"), Some((0x30, 0xA4, 0x6C)));
        assert_eq!(parse_hex("#xyz"), None);
        assert_eq!(parse_hex(""), None);
        // Multibyte input must not panic (it used to slice mid-char).
        assert_eq!(parse_hex("aééx"), None);
        assert_eq!(parse_hex("#日本語"), None);
    }

    #[test]
    fn eq_roundtrip_and_sanitize() {
        let mut s = Settings::default();
        s.audio.eq_enabled = true;
        s.audio.eq_preset = EqPreset::Custom;
        s.audio.eq_bands_db[0] = 99.0;
        s.audio.eq_bands_db[9] = -99.0;
        s.audio.eq_bands_db[4] = f32::NAN;
        s.audio.normalize_volume = true;
        s.sanitize();
        assert_eq!(s.audio.eq_bands_db[0], EQ_MAX_DB);
        assert_eq!(s.audio.eq_bands_db[9], EQ_MIN_DB);
        assert_eq!(s.audio.eq_bands_db[4], 0.0);
        let text = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert!(back.audio.eq_enabled);
        assert_eq!(back.audio.eq_preset, EqPreset::Custom);
        assert!(back.audio.normalize_volume);
        assert_eq!(back.audio.eq_bands_db, s.audio.eq_bands_db);
    }
}
