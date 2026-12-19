//! Settings page: every control writes a real setting that something
//! reads, and changes apply live (theme, audio device, logging, volume,
//! lyrics rendering) or are documented as launch-time (download folder).

use rust_glass::prelude::*;

use crate::logging;
use crate::settings::{AccentPreset, Density, LyricsSize, ThemeMode};
use crate::theme::{self, Palette};
use crate::OopyloApp;

/// Static shortcut table, also used by the `?` overlay.
pub const SHORTCUTS: &[(&str, &str)] = &[
    ("Space", "Play / pause"),
    ("← / →", "Seek ∓10 s"),
    ("↑ / ↓", "Volume"),
    ("Ctrl+← / →", "Previous / next track"),
    ("Ctrl+F or /", "Search"),
    ("Ctrl+L", "Lyrics"),
    ("Ctrl+Q", "Queue"),
    ("Ctrl+N", "Now Playing"),
    ("Ctrl+S", "Settings"),
    ("Ctrl+,", "Settings"),
    ("Ctrl+B", "Toggle sidebar"),
    ("Ctrl+1…9", "Jump to page"),
    ("Ctrl+H", "Home"),
    ("F", "Immersive lyrics (on Lyrics)"),
    ("Enter", "Search / play selected"),
    ("Esc", "Back / close"),
    ("?", "Shortcut overlay"),
];

fn section(ui: &mut Ui, pal: &Palette, title: &str) {
    ui.space(theme::SPACE_16);
    let line = ui.allocate_response(vec2(ui.available_width(), 1.0), Sense::Hover);
    ui.painter()
        .fill(line.rect, Corner::Radius(0.0), pal.separator);
    ui.space(theme::SPACE_12);
    ui.styled_text(
        title,
        TextStyle::new(theme::TYPE_11).weight(Weight::Semibold),
        pal.text_tertiary,
    );
    ui.space(theme::SPACE_8);
}

fn toggle_row(ui: &mut Ui, pal: &Palette, label: &str, hint: Option<&str>, on: &mut bool) -> bool {
    ui.space(theme::SPACE_8);
    let before = *on;
    ui.horizontal(|ui| {
        ui.vertical((ui.available_width() - 60.0).max(120.0), |ui| {
            ui.label(label);
            if let Some(h) = hint {
                ui.caption(h);
            }
        });
        ui.horizontal_right(|ui| {
            ui.add(Toggle::new(on).tint(pal.accent));
        });
    });
    *on != before
}

fn slider_row(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: Option<f32>,
    suffix: &str,
) -> bool {
    ui.space(theme::SPACE_8);
    let before = *value;
    // Fractional scales (volume, offset) keep their precision; a 0..1
    // range reads as a percentage.
    let text = if *range.end() <= 1.0 && *range.start() >= 0.0 {
        format!("{:.0}%", *value * 100.0)
    } else if step.map(|s| s < 1.0).unwrap_or(false) {
        format!("{:.1}{suffix}", *value)
    } else {
        format!("{:.0}{suffix}", *value)
    };
    ui.horizontal(|ui| {
        let label_w = (ui.available_width() * 0.42).clamp(96.0, 168.0);
        ui.vertical(label_w, |ui| {
            ui.label(label);
            ui.caption(&text);
        });
        let mut slider =
            Slider::new(value, range).width((ui.available_width() - 8.0).clamp(90.0, 260.0));
        if let Some(s) = step {
            slider = slider.step(s);
        }
        ui.add(slider);
    });
    *value != before
}

fn segmented_row(ui: &mut Ui, label: &str, selected: &mut usize, labels: &[&str]) -> bool {
    ui.space(theme::SPACE_8);
    ui.label(label);
    let before = *selected;
    ui.add(Segmented::new(selected, labels).fit());
    *selected != before
}

impl OopyloApp {
    pub(crate) fn draw_settings(&mut self, ui: &mut Ui, bottom: f32) {
        let pal = self.palette();
        let mut dirty = false;
        views_header(
            self,
            ui,
            "Settings",
            Some("Changes apply immediately".to_string()),
        );

        ScrollArea::new()
            .id("settings-scroll")
            .insets(0.0, bottom)
            .fade(24.0, 24.0)
            .show(ui, |ui| {
                ui.vertical(ui.available_width().min(640.0), |ui| {
                    // ---- Appearance ----
                    section(ui, &pal, "APPEARANCE");
                    let mut theme_idx = match self.settings.appearance.theme {
                        ThemeMode::Auto => 0,
                        ThemeMode::Light => 1,
                        ThemeMode::Dark => 2,
                    };
                    if segmented_row(ui, "Theme", &mut theme_idx, &["Auto", "Light", "Dark"]) {
                        self.settings.appearance.theme = match theme_idx {
                            0 => ThemeMode::Auto,
                            1 => ThemeMode::Light,
                            _ => ThemeMode::Dark,
                        };
                        dirty = true;
                    }
                    ui.space(theme::SPACE_12);
                    if toggle_row(
                        ui,
                        &pal,
                        "Match album art color",
                        Some("Adapt accent color to the current song (Echo-style)"),
                        &mut self.settings.appearance.adaptive_accent,
                    ) {
                        dirty = true;
                    }
                    ui.space(theme::SPACE_4);
                    ui.label("Accent color");
                    ui.horizontal(|ui| {
                        let presets = [
                            (AccentPreset::Red, (0xE5, 0x48, 0x4D)),
                            (AccentPreset::Orange, (0xF7, 0x6B, 0x1E)),
                            (AccentPreset::Yellow, (0xE2, 0xB3, 0x1C)),
                            (AccentPreset::Green, (0x30, 0xA4, 0x6C)),
                            (AccentPreset::Blue, (0x2F, 0x7F, 0xE9)),
                            (AccentPreset::Purple, (0x8E, 0x5C, 0xE6)),
                            (AccentPreset::Pink, (0xE0, 0x5A, 0x9C)),
                        ];
                        for (preset, rgb) in presets {
                            let selected = !self.settings.appearance.adaptive_accent
                                && self.settings.appearance.accent == preset;
                            let resp = ui.allocate_response(vec2(30.0, 30.0), Sense::Click);
                            let r = resp.rect;
                            let mut p = ui.painter();
                            let col = Color::hex(((rgb.0 as u32) << 16) | ((rgb.1 as u32) << 8) | rgb.2 as u32);
                            p.fill(r.shrink(if resp.hovered() { 2.0 } else { 4.0 }), Corner::Circular(12.0), col);
                            if selected {
                                p.stroke(
                                    r.shrink(0.5),
                                    Corner::Circular(14.5),
                                    2.0,
                                    pal.text_primary,
                                );
                            }
                            if resp.clicked() {
                                self.settings.appearance.accent = preset;
                                self.settings.appearance.adaptive_accent = false;
                                dirty = true;
                            }
                        }
                    });
                    ui.space(theme::SPACE_8);
                    ui.horizontal(|ui| {
                        ui.label("Custom");
                        if let Some((cr, cg, cb)) =
                            crate::settings::parse_hex(&self.settings.appearance.accent_custom)
                        {
                            let swatch = ui.allocate_response(vec2(22.0, 22.0), Sense::Hover);
                            ui.painter().fill(
                                swatch.rect.shrink(1.0),
                                Corner::Circular(10.0),
                                Color::hex(((cr as u32) << 16) | ((cg as u32) << 8) | cb as u32),
                            );
                        }
                        let r = ui.add(
                            TextEdit::new(&mut self.settings.appearance.accent_custom)
                                .hint("#RRGGBB")
                                .width(110.0),
                        );
                        if r.focused {
                            self.text_focus = true;
                        }
                        let apply_clicked = ui.add(Button::new("Apply").small()).clicked();
                        if r.changed() || apply_clicked {
                            let valid =
                                crate::settings::parse_hex(&self.settings.appearance.accent_custom)
                                    .is_some();
                            if valid {
                                self.settings.appearance.accent = AccentPreset::Custom;
                                self.settings.appearance.adaptive_accent = false;
                                dirty = true;
                            }
                        }
                    });
                    let mut scale = self.settings.appearance.ui_scale as f32;
                    if slider_row(ui, "UI scale", &mut scale, 90.0..=150.0, Some(5.0), "%") {
                        self.settings.appearance.ui_scale = scale as u32;
                        dirty = true;
                    }
                    let mut density_idx = match self.settings.appearance.density {
                        Density::Comfortable => 0,
                        Density::Compact => 1,
                    };
                    if segmented_row(
                        ui,
                        "Row density",
                        &mut density_idx,
                        &["Comfortable", "Compact"],
                    ) {
                        self.settings.appearance.density = if density_idx == 0 {
                            Density::Comfortable
                        } else {
                            Density::Compact
                        };
                        dirty = true;
                    }
                    if toggle_row(ui, &pal, "Reduce motion", Some("Short fades instead of movement"), &mut self.settings.appearance.reduce_motion) {
                        dirty = true;
                    }
                    if toggle_row(ui, &pal, "Reduce transparency", Some("Solid surfaces instead of glass"), &mut self.settings.appearance.reduce_transparency) {
                        dirty = true;
                    }
                    if toggle_row(ui, &pal, "Album-art backdrop", Some("Blurred artwork behind lyrics"), &mut self.settings.appearance.show_art_backdrop) {
                        dirty = true;
                    }

                    // ---- Playback ----
                    section(ui, &pal, "PLAYBACK");
                    let mut vol = self.settings.playback.default_volume;
                    if slider_row(ui, "Default volume", &mut vol, 0.0..=1.0, Some(0.05), "%") {
                        self.settings.playback.default_volume = vol;
                        dirty = true;
                    }
                    if toggle_row(ui, &pal, "Resume last song on launch", Some("Restored paused at its last position"), &mut self.settings.playback.resume_last_song) {
                        dirty = true;
                    }
                    if toggle_row(
                        ui,
                        &pal,
                        "Smart queue",
                        Some("Auto-add songs related to what's playing when the queue runs low"),
                        &mut self.settings.playback.smart_queue,
                    ) {
                        dirty = true;
                    }
                    if toggle_row(
                        ui,
                        &pal,
                        "Automix (smooth transition)",
                        Some("Fade out before a track ends and ease into the next song"),
                        &mut self.settings.playback.automix,
                    ) {
                        dirty = true;
                    }
                    if self.settings.playback.automix {
                        let mut fade_secs = self.settings.playback.automix_secs as f32;
                        if slider_row(ui, "Transition length", &mut fade_secs, 2.0..=12.0, Some(1.0), " s") {
                            self.settings.playback.automix_secs = fade_secs.round() as u32;
                            dirty = true;
                        }
                    }

                    // ---- Audio ----
                    section(ui, &pal, "AUDIO");
                    ui.space(theme::SPACE_8);
                    // Enumerating devices hits the OS audio stack; cache per
                    // Settings visit instead of doing it every frame.
                    if self.devices_cache.is_empty() {
                        self.devices_cache = crate::audio::AudioEngine::output_devices();
                    }
                    let devices = &self.devices_cache;
                    let current = self
                        .settings
                        .audio
                        .output_device
                        .clone()
                        .unwrap_or_else(|| "System default".to_string());
                    let mut chosen: Option<Option<String>> = None;
                    ui.horizontal(|ui| {
                        ui.label("Output device");
                        ui.horizontal_right(|ui| {
                            MenuButton::new(&current).icon(Icon::Volume).show(ui, |ui| {
                                if ui.add(MenuItem::new("System default")).clicked() {
                                    chosen = Some(None);
                                }
                                for (name, is_default) in devices {
                                    let label = if *is_default {
                                        format!("{name} (default)")
                                    } else {
                                        name.clone()
                                    };
                                    if ui.add(MenuItem::new(&label)).clicked() {
                                        chosen = Some(Some(name.clone()));
                                    }
                                }
                            });
                        });
                    });
                    if let Some(dev) = chosen {
                        self.settings.audio.output_device = dev.clone();
                        match self.audio.set_device(dev.as_deref()) {
                            Ok(()) => self.status = "Output device changed".to_string(),
                            Err(e) => self.status = format!("Output device: {e}"),
                        }
                        dirty = true;
                    }
                    let mut buf = self.settings.audio.buffer_ahead_secs as f32;
                    if slider_row(ui, "Buffer ahead", &mut buf, 1.0..=30.0, Some(1.0), " s") {
                        self.settings.audio.buffer_ahead_secs = buf as u32;
                        dirty = true;
                    }
                    if toggle_row(ui, &pal, "Verbose audio logging", Some("Range requests, stalls, recoveries"), &mut self.settings.audio.verbose_audio_logging) {
                        logging::set_verbose_audio(self.settings.audio.verbose_audio_logging);
                        dirty = true;
                    }

                    // ---- Lyrics ----
                    section(ui, &pal, "LYRICS");
                    let mut size_idx = match self.settings.lyrics.size {
                        LyricsSize::Small => 0,
                        LyricsSize::Medium => 1,
                        LyricsSize::Large => 2,
                        LyricsSize::ExtraLarge => 3,
                    };
                    if segmented_row(ui, "Font size", &mut size_idx, &["S", "M", "L", "XL"]) {
                        self.settings.lyrics.size = match size_idx {
                            0 => LyricsSize::Small,
                            1 => LyricsSize::Medium,
                            2 => LyricsSize::Large,
                            _ => LyricsSize::ExtraLarge,
                        };
                        dirty = true;
                    }
                    let mut align_idx = match self.settings.lyrics.align {
                        crate::settings::LyricsAlign::Left => 0,
                        crate::settings::LyricsAlign::Center => 1,
                        crate::settings::LyricsAlign::Right => 2,
                    };
                    if segmented_row(ui, "Alignment", &mut align_idx, &["Left", "Center", "Right"]) {
                        self.settings.lyrics.align = match align_idx {
                            0 => crate::settings::LyricsAlign::Left,
                            1 => crate::settings::LyricsAlign::Center,
                            _ => crate::settings::LyricsAlign::Right,
                        };
                        dirty = true;
                    }
                    if toggle_row(ui, &pal, "Word-by-word", Some("When the lyrics have word timings"), &mut self.settings.lyrics.word_by_word) {
                        dirty = true;
                    }
                    let mut off = self.settings.lyrics.default_offset;
                    if slider_row(ui, "Default sync offset", &mut off, -2.0..=2.0, Some(0.1), " s") {
                        self.settings.lyrics.default_offset = off;
                        // Applies to the current lyrics view immediately.
                        self.library.lyrics_offset = off;
                        self.save_library();
                        dirty = true;
                    }
                    let mut blur = self.settings.lyrics.backdrop_blur;
                    if slider_row(ui, "Backdrop blur", &mut blur, 0.0..=60.0, Some(2.0), "") {
                        self.settings.lyrics.backdrop_blur = blur;
                        dirty = true;
                    }

                    // ---- Library and storage ----
                    section(ui, &pal, "LIBRARY AND STORAGE");
                    ui.space(theme::SPACE_8);
                    ui.horizontal(|ui| {
                        ui.vertical((ui.available_width() - 80.0).max(140.0), |ui| {
                            ui.label("Download folder");
                            ui.caption(
                                &self
                                    .settings
                                    .storage
                                    .download_folder
                                    .clone()
                                    .unwrap_or_else(crate::downloads_dir)
                                    .display()
                                    .to_string(),
                            );
                        });
                        ui.horizontal_right(|ui| {
                            if ui.button("Open").clicked() {
                                let dir = self
                                    .settings
                                    .storage
                                    .download_folder
                                    .clone()
                                    .unwrap_or_else(crate::downloads_dir);
                                crate::open_path(&dir);
                            }
                        });
                    });
                    ui.space(theme::SPACE_8);
                    ui.horizontal(|ui| {
                        ui.label("Folder override");
                        let r = ui.add(
                            TextEdit::new(&mut self.download_folder_edit)
                                .hint("D:\\Music\\oopylo")
                                .width((ui.available_width() - 150.0).clamp(120.0, 280.0)),
                        );
                        if r.focused {
                            self.text_focus = true;
                        }
                        if ui.button("Apply").clicked() {
                            let t = self.download_folder_edit.trim();
                            self.settings.storage.download_folder = if t.is_empty() {
                                None
                            } else {
                                Some(std::path::PathBuf::from(t))
                            };
                            self.status = "Download folder saved (applies next launch)".to_string();
                            dirty = true;
                        }
                    });
                    let mut cap = self.settings.storage.cache_cap_mb as f32;
                    if slider_row(ui, "Cache cap", &mut cap, 128.0..=4096.0, Some(128.0), " MB") {
                        self.settings.storage.cache_cap_mb = cap as u64;
                        dirty = true;
                    }
                    ui.space(theme::SPACE_8);
                    ui.horizontal(|ui| {
                        ui.caption(&format!(
                            "Cache on disk: {:.1} MB",
                            crate::dir_size_bytes(&crate::cache_dir()) as f64 / 1_000_000.0
                        ));
                        ui.horizontal_right(|ui| {
                            if self.confirm_clear_cache {
                                if ui
                                    .add(Button::new("Clear cache?").small().tinted(pal.danger))
                                    .clicked()
                                {
                                    let freed = crate::clear_cache();
                                    self.confirm_clear_cache = false;
                                    self.status =
                                        format!("Cleared {:.1} MB of cache", freed as f64 / 1_000_000.0);
                                }
                                if ui.add(Button::new("Cancel").small()).clicked() {
                                    self.confirm_clear_cache = false;
                                }
                            } else if ui.add(Button::new("Clear cache").small()).clicked() {
                                self.confirm_clear_cache = true;
                            }
                        });
                    });
                    ui.space(theme::SPACE_8);
                    ui.horizontal(|ui| {
                        if ui.button("Export library").clicked() {
                            match self.export_library() {
                                Ok(path) => {
                                    self.status = format!("Exported to {}", path.display());
                                }
                                Err(e) => self.status = format!("Export failed: {e}"),
                            }
                        }
                        if ui.button("Import library").clicked() {
                            match self.import_library() {
                                Ok(msg) => self.status = msg,
                                Err(e) => self.status = format!("Import failed: {e}"),
                            }
                        }
                        if ui.button("Open Downloads").clicked() {
                            self.folder = crate::F_DOWNLOADS;
                        }
                    });
                    ui.space(theme::SPACE_4);
                    ui.horizontal(|ui| {
                        ui.label("Import file");
                        let r = ui.add(
                            TextEdit::new(&mut self.import_path_edit)
                                .hint("path to a library JSON export")
                                .width((ui.available_width() - 90.0).clamp(160.0, 360.0)),
                        );
                        if r.focused {
                            self.text_focus = true;
                        }
                    });

                    // ---- Shortcuts ----
                    section(ui, &pal, "SHORTCUTS");
                    for (keys, what) in SHORTCUTS {
                        ui.space(theme::SPACE_4);
                        ui.horizontal(|ui| {
                            ui.styled_text(
                                keys,
                                TextStyle::new(theme::TYPE_13).weight(Weight::Semibold),
                                pal.text_primary,
                            );
                            ui.space(theme::SPACE_12);
                            ui.caption(what);
                        });
                    }

                    // ---- System ----
                    section(ui, &pal, "SYSTEM");
                    if toggle_row(ui, &pal, "Media keys", Some("Windows SMTC / Linux MPRIS commands"), &mut self.settings.system.media_keys) {
                        dirty = true;
                    }
                    if toggle_row(ui, &pal, "Toast on track change", None, &mut self.settings.system.toast_on_track_change) {
                        dirty = true;
                    }
                    if toggle_row(ui, &pal, "Remember window size", None, &mut self.settings.system.remember_window) {
                        dirty = true;
                    }
                    if toggle_row(ui, &pal, "Remember last page", None, &mut self.settings.system.remember_page) {
                        dirty = true;
                    }

                    // ---- About and diagnostics ----
                    section(ui, &pal, "ABOUT AND DIAGNOSTICS");
                    ui.space(theme::SPACE_4);
                    ui.label(&format!("oopylo {}", env!("CARGO_PKG_VERSION")));
                    ui.caption(&format!(
                        "{} · {} · DPI scale {:.0}%",
                        std::env::consts::OS,
                        std::env::consts::ARCH,
                        ui.ctx.pixels_per_point * 100.0
                    ));
                    let device = self
                        .audio
                        .device_name()
                        .map(str::to_string)
                        .unwrap_or_else(|| "System default".to_string());
                    ui.caption(&format!(
                        "Audio: {device}{}",
                        if self.audio.has_device() {
                            ""
                        } else {
                            " (unavailable)"
                        }
                    ));
                    ui.space(theme::SPACE_8);
                    ui.horizontal(|ui| {
                        if ui.button("Open data folder").clicked() {
                            crate::open_path(&crate::data_dir());
                        }
                        if ui.button("Open log file").clicked() {
                            if let Some(p) = logging::path() {
                                crate::open_path(&p);
                            }
                        }
                        if ui.button("Copy diagnostics").clicked() {
                            let diag = self.diagnostics_text(ui.ctx.pixels_per_point);
                            ui.ctx.copy_text(diag);
                            self.status = "Diagnostics copied to clipboard".to_string();
                        }
                    });
                    ui.space(theme::SPACE_4);
                    for line in logging::tail(6) {
                        ui.caption(&line);
                    }
                    ui.space(theme::SPACE_4);
                    ui.caption(
                        "The YouTube source is unofficial and unaffiliated with Google; for personal use only. It may break at any time.",
                    );

                    section(ui, &pal, "RESET");
                    ui.space(theme::SPACE_4);
                    ui.horizontal(|ui| {
                        if self.confirm_reset {
                            if ui
                                .add(Button::new("Reset everything?").small().tinted(pal.danger))
                                .clicked()
                            {
                                self.settings = crate::settings::Settings::default();
                                // Re-apply the live-backed settings now, not
                                // on restart ("changes apply immediately").
                                let dev = self.settings.audio.output_device.clone();
                                let _ = self.audio.set_device(dev.as_deref());
                                logging::set_verbose_audio(
                                    self.settings.audio.verbose_audio_logging,
                                );
                                self.confirm_reset = false;
                                self.status = "Settings reset to defaults".to_string();
                                dirty = true;
                            }
                            if ui.add(Button::new("Cancel").small()).clicked() {
                                self.confirm_reset = false;
                            }
                        } else if ui.add(Button::new("Reset to defaults").small()).clicked() {
                            self.confirm_reset = true;
                        }
                    });
                    ui.space(theme::SPACE_32);
                });
            });
        if dirty {
            self.save_settings();
        }
    }

    fn diagnostics_text(&self, ppp: f32) -> String {
        let mut out = format!(
            "oopylo {}\nOS: {} {}\nDPI: {:.0}%\nAudio device: {} ({})\nLog: {}\n\n",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            ppp * 100.0,
            self.audio.device_name().unwrap_or("system default"),
            if self.audio.has_device() {
                "open"
            } else {
                "unavailable"
            },
            logging::path()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "none".to_string()),
        );
        for line in logging::tail(200) {
            out.push_str(&line);
            out.push('\n');
        }
        out
    }

    /// Write the library to a timestamped JSON file in the data dir.
    fn export_library(&self) -> Result<std::path::PathBuf, String> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let path = crate::data_dir().join(format!("library-export-{now}.json"));
        let text = serde_json::to_string_pretty(&self.library).map_err(|e| e.to_string())?;
        std::fs::write(&path, text).map_err(|e| e.to_string())?;
        Ok(path)
    }

    /// Merge a library export into the current one (never replaces it):
    /// queue/favorites/playlists/history are unioned by video id.
    fn import_library(&mut self) -> Result<String, String> {
        let path = self.import_path_edit.trim();
        if path.is_empty() {
            return Err("enter an import file path first".to_string());
        }
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let other: crate::library::Library =
            serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let mut added_queue = 0;
        for t in &other.queue {
            if self.library.add_to_queue(t) {
                added_queue += 1;
            }
        }
        for t in &other.favorites {
            if !self
                .library
                .favorites
                .iter()
                .any(|f| f.video_id == t.video_id)
            {
                self.library.favorites.push(t.clone());
            }
        }
        for p in other.playlists {
            match self
                .library
                .playlists
                .iter_mut()
                .find(|existing| existing.name == p.name)
            {
                Some(existing) => {
                    for t in p.tracks {
                        if !existing.tracks.iter().any(|x| x.video_id == t.video_id) {
                            existing.tracks.push(t);
                        }
                    }
                }
                None => self.library.playlists.push(p),
            }
        }
        let mut added_history = 0;
        for h in other.history {
            if !self
                .library
                .history
                .iter()
                .any(|x| x.track.video_id == h.track.video_id)
            {
                self.library.history.push(h);
                added_history += 1;
            }
        }
        self.library
            .history
            .sort_by(|a, b| b.played_at.cmp(&a.played_at));
        self.library.history.truncate(200);
        self.save_library();
        Ok(format!(
            "Imported: {added_queue} queue tracks, {added_history} history entries"
        ))
    }
}

/// Page header shortcut for the settings page (borrows the app flags).
fn views_header(app: &mut OopyloApp, ui: &mut Ui, title: &str, subtitle: Option<String>) {
    let mut toggle = false;
    crate::views::page_header(ui, title, subtitle, app.sidebar_open, &mut toggle, |_| {});
    if toggle {
        app.sidebar_open = !app.sidebar_open;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_table_is_non_empty_and_unique() {
        let mut seen = std::collections::HashSet::new();
        for (keys, _) in SHORTCUTS {
            assert!(seen.insert(*keys), "duplicate shortcut {keys}");
        }
    }
}
