//! Application settings, persisted separately from the music library in
//! `settings.json` under the OS data dir.
//!
//! Rules: versioned, every field `#[serde(default)]` so old files load,
//! corruption backs the file up to `.bak` and falls back to defaults, saves
//! are atomic (temp + rename) and keep the previous file as `.bak`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LyricsSize {
    Small,
    #[default]
    Medium,
    Large,
    ExtraLarge,
}

impl LyricsSize {
    pub fn scale(self) -> f32 {
        match self {
            LyricsSize::Small => 0.85,
            LyricsSize::Medium => 1.0,
            LyricsSize::Large => 1.2,
            LyricsSize::ExtraLarge => 1.4,
        }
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub theme: ThemeMode,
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
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Auto,
            accent: AccentPreset::Red,
            accent_custom: "#E5484D".to_string(),
            ui_scale: 100,
            density: Density::Comfortable,
            reduce_motion: false,
            reduce_transparency: false,
            show_art_backdrop: true,
            adaptive_accent: true,
            sidebar_width: None,
        }
    }
}

impl Appearance {
    /// Accent RGB for the current preset.
    pub fn accent_rgb(&self) -> (u8, u8, u8) {
        match self.accent {
            AccentPreset::Red => (0xE5, 0x48, 0x4D),
            AccentPreset::Orange => (0xF7, 0x6B, 0x1E),
            AccentPreset::Yellow => (0xE2, 0xB3, 0x1C),
            AccentPreset::Green => (0x30, 0xA4, 0x6C),
            AccentPreset::Blue => (0x2F, 0x7F, 0xE9),
            AccentPreset::Purple => (0x8E, 0x5C, 0xE6),
            AccentPreset::Pink => (0xE0, 0x5A, 0x9C),
            AccentPreset::Custom => parse_hex(&self.accent_custom).unwrap_or((0xE5, 0x48, 0x4D)),
        }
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
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            output_device: None,
            buffer_ahead_secs: 5,
            verbose_audio_logging: false,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LyricsSettings {
    pub size: LyricsSize,
    /// How lyric lines are aligned in their column.
    pub align: LyricsAlign,
    pub word_by_word: bool,
    pub default_offset: f32,
    pub backdrop_blur: f32,
}

impl Default for LyricsSettings {
    fn default() -> Self {
        Self {
            size: LyricsSize::Medium,
            align: LyricsAlign::Left,
            word_by_word: true,
            default_offset: 0.0,
            backdrop_blur: 28.0,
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
}

impl Default for SystemSettings {
    fn default() -> Self {
        Self {
            media_keys: true,
            toast_on_track_change: false,
            remember_window: true,
            remember_page: true,
        }
    }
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
            last_page: 0,
            window_size: None,
            last_track_id: None,
            last_position_secs: 0.0,
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        match serde_json::from_str::<Self>(&text) {
            Ok(mut s) => {
                s.migrate();
                s.sanitize();
                s
            }
            Err(_) => {
                // Preserve the damaged file before a save can overwrite it.
                let bak = path.with_extension("json.bak");
                let _ = std::fs::copy(path, &bak);
                Self::default()
            }
        }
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
        self.audio.buffer_ahead_secs = self.audio.buffer_ahead_secs.clamp(1, 30);
        self.lyrics.default_offset = self.lyrics.default_offset.clamp(-5.0, 5.0);
        self.lyrics.backdrop_blur = self.lyrics.backdrop_blur.clamp(0.0, 60.0);
        self.storage.cache_cap_mb = self.storage.cache_cap_mb.clamp(64, 8192);
    }

    /// Atomic-ish save that keeps the previous file as `.bak`.
    pub fn save(&self, path: &Path) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let Ok(text) = serde_json::to_string_pretty(self) else {
            return;
        };
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            if path.exists() {
                let _ = std::fs::copy(path, path.with_extension("json.bak"));
            }
            let _ = std::fs::rename(&tmp, path);
        }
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
        assert_eq!(s.audio.buffer_ahead_secs, 5, "new fields take defaults");
        assert_eq!(s.storage.cache_cap_mb, 512);
    }

    #[test]
    fn corrupt_file_is_backed_up() {
        let dir = std::env::temp_dir().join(format!("oopylo-settings-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, "{nope").unwrap();
        let s = Settings::load(&path);
        assert_eq!(s, Settings::default());
        let bak = path.with_extension("json.bak");
        assert_eq!(std::fs::read_to_string(&bak).unwrap(), "{nope");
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
        s.save(&path);
        let back = Settings::load(&path);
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
}
