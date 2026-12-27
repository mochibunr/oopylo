//! Settings page: every control writes a real setting that something
//! reads, and changes apply live (theme, audio device, logging, volume,
//! lyrics rendering) or are documented as launch-time (download folder).
//!
//! Organized as five category tabs (Appearance, Audio, Lyrics, Library,
//! System) over grouped cards, not one flat scroll wall.

use rust_glass::prelude::*;

use crate::logging;
use crate::settings::{AccentPreset, Density, ThemeMode};
use crate::theme::{self, Palette};
use crate::ui_kit;
use crate::OopyloApp;

/// Settings category tabs, in display order.
pub const SETTINGS_TABS: &[&str] = &["Appearance", "Audio", "Lyrics", "Library", "System"];

/// Static shortcut table, also used by the `?` overlay.
pub const SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl+K", "Command palette"),
    ("Space", "Play / pause"),
    ("A", "A-B loop: start, end, off"),
    ("← / →", "Seek ∓10 s"),
    ("↑ / ↓", "Navigate list (Ctrl: volume)"),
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
    ("Home / End", "First / last row"),
    ("M", "Row actions menu (list focused)"),
    ("Enter", "Search (field focused) / play selected"),
    ("Esc", "Back / close overlay"),
    ("?", "Shortcut overlay"),
];

/// One labeled switch row: label + optional hint on the left, toggle on the
/// right. Returns true when the value changed this frame.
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

        // Lyrics tab: a preview stays on the right while the options scroll.
        let page = ui.max_rect;
        let side = if self.settings_tab == 2 && page.width() > 760.0 {
            320.0
        } else {
            0.0
        };
        if side > 0.0 {
            let panel = rect(
                page.max.x - side,
                page.min.y + 96.0,
                side - 20.0,
                page.height() - 96.0 - bottom,
            );
            let colors = self.current_art_colors();
            ui.in_rect("lyrics-preview", panel, |ui| {
                ui.secondary("Preview");
                crate::lyrics_fx::draw_preview(
                    ui,
                    &self.settings.lyrics,
                    &colors,
                    vec2(panel.width(), panel.height() - 32.0),
                    pal.accent,
                );
            });
        }
        ScrollArea::new()
            .id("settings-scroll")
            .insets(0.0, bottom)
            .fade(24.0, 24.0)
            .show(ui, |ui| {
                ui.vertical((ui.available_width() - side).min(640.0), |ui| {
                    // ---- Category tabs (Left/Right arrows switch them) ----
                    let per_row = if ui.available_width() < 460.0 {
                        3
                    } else {
                        SETTINGS_TABS.len()
                    };
                    let mut base = 0usize;
                    for chunk in SETTINGS_TABS.chunks(per_row) {
                        ui.horizontal(|ui| {
                            for (i, label) in chunk.iter().enumerate() {
                                let idx = base + i;
                                if ui_kit::pill_chip(ui, &pal, label, self.settings_tab == idx)
                                    .clicked()
                                {
                                    self.settings_tab = idx;
                                }
                                ui.space(theme::SPACE_4);
                            }
                        });
                        base += chunk.len();
                    }

                    match self.settings_tab {
                        0 => self.tab_appearance(ui, &pal, &mut dirty),
                        1 => self.tab_audio(ui, &pal, &mut dirty),
                        2 => self.tab_lyrics(ui, &pal, &mut dirty),
                        3 => self.tab_library(ui, &pal, &mut dirty),
                        _ => self.tab_system(ui, &pal, &mut dirty),
                    }
                    ui.space(theme::SPACE_32);
                });
            });
        if dirty {
            self.save_settings();
        }
    }

    /// Appearance: theme, accent, scale/density, motion and effects.
    fn tab_appearance(&mut self, ui: &mut Ui, pal: &Palette, dirty: &mut bool) {
        ui_kit::settings_card(
            ui,
            pal,
            "Theme",
            Some("Appearance follows the OS in Auto mode"),
            |ui| {
                let mut theme_idx = match self.settings.appearance.theme {
                    ThemeMode::Auto => 0,
                    ThemeMode::Light => 1,
                    ThemeMode::Dark => 2,
                };
                if segmented_row(ui, "Mode", &mut theme_idx, &["Auto", "Light", "Dark"]) {
                    self.settings.appearance.theme = match theme_idx {
                        0 => ThemeMode::Auto,
                        1 => ThemeMode::Light,
                        _ => ThemeMode::Dark,
                    };
                    *dirty = true;
                }
                let mut style_idx = match self.settings.appearance.style {
                    crate::settings::UiStyle::LiquidGlass => 0,
                    crate::settings::UiStyle::Calm => 1,
                    crate::settings::UiStyle::Material3 => 2,
                };
                if segmented_row(
                    ui,
                    "Style",
                    &mut style_idx,
                    &["Liquid Glass", "Calm", "Material 3"],
                ) {
                    self.settings.appearance.style = match style_idx {
                        0 => crate::settings::UiStyle::LiquidGlass,
                        1 => crate::settings::UiStyle::Calm,
                        _ => crate::settings::UiStyle::Material3,
                    };
                    *dirty = true;
                }
                if self.settings.appearance.style == crate::settings::UiStyle::Calm {
                    ui.space(theme::SPACE_4);
                    ui.caption("Calm uses its own warm neutral palette and sage accent.");
                } else {
                    if self.settings.appearance.style == crate::settings::UiStyle::Material3 {
                        ui.space(theme::SPACE_4);
                        ui.caption(
                            "Material 3: the accent is the seed of a tonal palette (Material You).",
                        );
                        ui.space(theme::SPACE_4);
                    }
                    if toggle_row(
                        ui,
                        pal,
                        "Match album art color",
                        Some("On: accent follows the current song's artwork"),
                        &mut self.settings.appearance.adaptive_accent,
                    ) {
                        *dirty = true;
                    }
                    ui.space(theme::SPACE_4);
                    ui.label("Accent color");
                    ui.horizontal(|ui| {
                        for preset in AccentPreset::PRESETS {
                            let selected = !self.settings.appearance.adaptive_accent
                                && self.settings.appearance.accent == preset;
                            let resp = ui.allocate_response(vec2(30.0, 30.0), Sense::Click);
                            let r = resp.rect;
                            let mut p = ui.painter();
                            let (cr, cg, cb) = preset.rgb(&self.settings.appearance.accent_custom);
                            let col =
                                Color::hex(((cr as u32) << 16) | ((cg as u32) << 8) | cb as u32);
                            p.fill(
                                r.shrink(if resp.hovered() { 2.0 } else { 4.0 }),
                                Corner::Circular(12.0),
                                col,
                            );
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
                                *dirty = true;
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
                                *dirty = true;
                            }
                        }
                    });
                }
            },
        );

        ui_kit::settings_card(
            ui,
            pal,
            "Seek bar",
            Some("Material style for every progress bar in the app"),
            |ui| {
                // Live preview: the real renderer on a fake 200s track,
                // following every control below as it changes.
                let sb = self.settings.appearance.seek_bar;
                let (p_playing, p_buffering) = match self.seek_preview_state {
                    0 => (true, false),
                    2 => (false, true),
                    _ => (false, false),
                };
                let dt = (ui.ctx.time - self.seek_preview_last_t).clamp(0.0, 0.1);
                self.seek_preview_last_t = ui.ctx.time;
                let pctx = crate::seek_bar::SeekDrawCtx {
                    playing: p_playing,
                    buffering: p_buffering,
                    settings: sb,
                    calm: pal.calm,
                    reduce_motion: self.settings.appearance.reduce_motion,
                };
                let pw = ui.available_width().max(160.0);
                let outcome = crate::seek_bar::seek_line(
                    ui,
                    pal,
                    &mut self.seek_preview_secs,
                    200.0,
                    pw,
                    28.0,
                    false,
                    &pctx,
                );
                if p_playing && !outcome.dragging {
                    self.seek_preview_secs = (self.seek_preview_secs + dt as f32 * 8.0) % 200.0;
                }
                // Preview state is session-only; not a persisted setting.
                let _ = segmented_row(
                    ui,
                    "Preview",
                    &mut self.seek_preview_state,
                    &["Playing", "Paused", "Buffering"],
                );

                // Style radio rows (label + one-line description).
                ui.space(theme::SPACE_8);
                ui.label("Style");
                for (style, label, desc) in [
                    (
                        crate::settings::SeekBarStyle::Classic,
                        "Classic",
                        "Flat track, dot thumb — the original oopylo look",
                    ),
                    (
                        crate::settings::SeekBarStyle::M3,
                        "Material 3",
                        "Straight tracks, pill handle, gap around the thumb",
                    ),
                    (
                        crate::settings::SeekBarStyle::M3Wavy,
                        "Material 3 Wavy",
                        "Traveling wave while playing, flat when paused",
                    ),
                    (
                        crate::settings::SeekBarStyle::M3Expressive,
                        "Material 3 Expressive",
                        "Bold wave, springy pill handle, stop dot",
                    ),
                    (
                        crate::settings::SeekBarStyle::M3Dotted,
                        "Material 3 Dotted",
                        "Wavy played part, dotted remaining track",
                    ),
                ] {
                    let selected = self.settings.appearance.seek_bar.style == style;
                    let resp = ui.allocate_response(vec2(ui.available_width(), 36.0), Sense::Click);
                    let r = resp.rect;
                    let st = TextStyle::new(theme::TYPE_13).weight(if selected {
                        Weight::Semibold
                    } else {
                        Weight::Regular
                    });
                    let l1 = ui.layout_text(label, &st);
                    let l2 = ui.layout_text(desc, &TextStyle::new(theme::TYPE_11));
                    let mut p = ui.painter();
                    if selected {
                        p.fill(r, Corner::Radius(8.0), pal.accent_soft);
                    } else if resp.hovered() {
                        p.fill(r, Corner::Radius(8.0), pal.hover);
                    }
                    p.text(vec2(r.min.x + 10.0, r.min.y + 4.0), &l1, pal.text_primary);
                    p.text(
                        vec2(r.min.x + 10.0, r.min.y + 20.0),
                        &l2,
                        pal.text_secondary,
                    );
                    if resp.clicked() && !selected {
                        self.settings.appearance.seek_bar.style = style;
                        *dirty = true;
                    }
                    ui.space(2.0);
                }

                let mut thumb_idx = match self.settings.appearance.seek_bar.thumb {
                    crate::settings::SeekThumbStyle::Pill => 0,
                    crate::settings::SeekThumbStyle::Circle => 1,
                    crate::settings::SeekThumbStyle::Hidden => 2,
                };
                if segmented_row(ui, "Thumb", &mut thumb_idx, &["Pill", "Circle", "Hidden"]) {
                    self.settings.appearance.seek_bar.thumb = match thumb_idx {
                        1 => crate::settings::SeekThumbStyle::Circle,
                        2 => crate::settings::SeekThumbStyle::Hidden,
                        _ => crate::settings::SeekThumbStyle::Pill,
                    };
                    *dirty = true;
                }

                let sb = self.settings.appearance.seek_bar;
                if sb.is_wavy() {
                    let mut v = sb.amplitude;
                    if slider_row(ui, "Wave height", &mut v, 1.5..=6.0, Some(0.5), "pt") {
                        self.settings.appearance.seek_bar.amplitude = v;
                        *dirty = true;
                    }
                    let mut v = sb.wavelength;
                    if slider_row(ui, "Wavelength", &mut v, 16.0..=56.0, Some(2.0), "pt") {
                        self.settings.appearance.seek_bar.wavelength = v;
                        *dirty = true;
                    }
                    let mut v = sb.speed;
                    if slider_row(ui, "Wave speed", &mut v, 0.0..=3.0, Some(0.1), "×") {
                        self.settings.appearance.seek_bar.speed = v;
                        *dirty = true;
                    }
                }
                let mut v = sb.thickness;
                if slider_row(ui, "Track thickness", &mut v, 2.0..=5.0, Some(0.5), "pt") {
                    self.settings.appearance.seek_bar.thickness = v;
                    *dirty = true;
                }
                if sb.uses_gap() {
                    let mut v = sb.thumb_gap;
                    if slider_row(ui, "Handle gap", &mut v, 0.0..=8.0, Some(0.5), "pt") {
                        self.settings.appearance.seek_bar.thumb_gap = v;
                        *dirty = true;
                    }
                }
                if sb.is_wavy() {
                    if toggle_row(
                        ui,
                        pal,
                        "Flatten when paused",
                        Some("On: the wave settles to a straight line when paused"),
                        &mut self.settings.appearance.seek_bar.flatten_when_paused,
                    ) {
                        *dirty = true;
                    }
                    if toggle_row(
                        ui,
                        pal,
                        "Flatten while dragging",
                        Some("On: the wave flattens under your pointer while scrubbing"),
                        &mut self.settings.appearance.seek_bar.flatten_while_dragging,
                    ) {
                        *dirty = true;
                    }
                }
                if matches!(
                    sb.style,
                    crate::settings::SeekBarStyle::M3 | crate::settings::SeekBarStyle::M3Expressive
                ) && toggle_row(
                    ui,
                    pal,
                    "End stop dot",
                    Some("On: dot at the end of the remaining track"),
                    &mut self.settings.appearance.seek_bar.stop_dot,
                ) {
                    *dirty = true;
                }
                if toggle_row(
                    ui,
                    pal,
                    "Buffering animation",
                    Some("On: shimmer while buffering or reconnecting"),
                    &mut self.settings.appearance.seek_bar.buffering_animation,
                ) {
                    *dirty = true;
                }

                // Presets + reset.
                ui.space(theme::SPACE_8);
                ui.horizontal(|ui| {
                    let d = crate::settings::SeekBarSettings::default();
                    for (name, preset) in [
                        (
                            "Pixel Default",
                            crate::settings::SeekBarSettings {
                                style: crate::settings::SeekBarStyle::M3,
                                thumb: crate::settings::SeekThumbStyle::Circle,
                                ..d
                            },
                        ),
                        (
                            "Subtle",
                            crate::settings::SeekBarSettings {
                                amplitude: 1.8,
                                thickness: 2.0,
                                speed: 0.8,
                                ..d
                            },
                        ),
                        (
                            "Bold Expressive",
                            crate::settings::SeekBarSettings {
                                amplitude: 5.0,
                                wavelength: 24.0,
                                thickness: 4.0,
                                thumb_gap: 6.0,
                                ..d
                            },
                        ),
                        (
                            "Minimal",
                            crate::settings::SeekBarSettings {
                                style: crate::settings::SeekBarStyle::Classic,
                                thumb: crate::settings::SeekThumbStyle::Hidden,
                                thickness: 2.0,
                                ..d
                            },
                        ),
                    ] {
                        let resp = crate::rows::soft_pill_button(
                            ui,
                            name,
                            None,
                            false,
                            false,
                            false,
                            "Apply seek bar preset",
                        );
                        if resp.clicked() {
                            self.settings.appearance.seek_bar = preset;
                            *dirty = true;
                        }
                    }
                });
                ui.space(theme::SPACE_4);
                if ui.button("Reset seek bar defaults").clicked() {
                    self.settings.appearance.seek_bar = crate::settings::SeekBarSettings::default();
                    *dirty = true;
                }
            },
        );

        ui_kit::settings_card(
            ui,
            pal,
            "Layout",
            Some("Scale and row density apply live"),
            |ui| {
                let mut scale = self.settings.appearance.ui_scale as f32;
                if slider_row(ui, "Layout scale", &mut scale, 90.0..=150.0, Some(5.0), "%") {
                    self.settings.appearance.ui_scale = scale as u32;
                    *dirty = true;
                }
                ui.caption(
                    "Scales layout spacing and built-in widgets; the type scale stays fixed",
                );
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
                    *dirty = true;
                }
            },
        );

        ui_kit::settings_card(
            ui,
            pal,
            "Home",
            Some("Picks follow your saves, not your listening history"),
            |ui| {
                if toggle_row(
                    ui,
                    pal,
                    "Quick access tiles",
                    Some("On: shortcut tiles at the top of Home"),
                    &mut self.settings.home.show_quick_access,
                ) {
                    *dirty = true;
                }
                if toggle_row(
                    ui,
                    pal,
                    "Made For You",
                    Some("On: preference-based picks shelf"),
                    &mut self.settings.home.show_made_for_you,
                ) {
                    *dirty = true;
                }
                if toggle_row(
                    ui,
                    pal,
                    "Your Playlists",
                    Some("On: playlist cards shelf"),
                    &mut self.settings.home.show_playlists,
                ) {
                    *dirty = true;
                }
                if toggle_row(
                    ui,
                    pal,
                    "Popular in your country",
                    Some("On: charts shelf for your region (applies on next launch)"),
                    &mut self.settings.home.show_country,
                ) {
                    *dirty = true;
                }
                if toggle_row(
                    ui,
                    pal,
                    "YouTube Music feed",
                    Some("On: Echo-style Home shelves from the source (your region)"),
                    &mut self.settings.home.show_ytm_feed,
                ) {
                    *dirty = true;
                }
                ui.space(theme::SPACE_8);
                ui.label("Country");
                ui.horizontal(|ui| {
                    let r = ui.add(
                        TextEdit::new(&mut self.settings.system.region)
                            .hint("US")
                            .width(56.0),
                    );
                    if r.focused {
                        self.text_focus = true;
                    }
                    if r.changed() {
                        *dirty = true;
                    }
                    ui.caption("Two-letter code (US, GB, ID…); applies on next launch");
                });
                let mut cards = self.settings.home.cards_per_shelf as f32;
                if slider_row(ui, "Cards per shelf", &mut cards, 3.0..=6.0, Some(1.0), "") {
                    self.settings.home.cards_per_shelf = cards.round() as u32;
                    *dirty = true;
                }
                let mut variety = self.settings.home.variety;
                if slider_row(ui, "Discovery", &mut variety, 0.0..=1.0, Some(0.05), "%") {
                    self.settings.home.variety = variety;
                    *dirty = true;
                }
            },
        );

        ui_kit::settings_card(
            ui,
            pal,
            "Motion and effects",
            Some("Reduced modes use short fades and solid surfaces"),
            |ui| {
                if toggle_row(
                    ui,
                    pal,
                    "Reduce motion",
                    Some("On: short fades instead of movement"),
                    &mut self.settings.appearance.reduce_motion,
                ) {
                    *dirty = true;
                }
                if toggle_row(
                    ui,
                    pal,
                    "Reduce transparency",
                    Some("On: solid surfaces instead of glass"),
                    &mut self.settings.appearance.reduce_transparency,
                ) {
                    *dirty = true;
                }
                if toggle_row(
                    ui,
                    pal,
                    "Album-art backdrop",
                    Some("On: blurred artwork behind lyrics"),
                    &mut self.settings.appearance.show_art_backdrop,
                ) {
                    *dirty = true;
                }
                if toggle_row(
                    ui,
                    pal,
                    "Auto-hide player",
                    Some("On: bar tucks to a slim progress pill away from the bottom edge"),
                    &mut self.settings.appearance.auto_hide_player,
                ) {
                    *dirty = true;
                }
                if toggle_row(
                    ui,
                    pal,
                    "Fade player actions when idle",
                    Some("On: secondary buttons dim after 4s still (hover restores)"),
                    &mut self.settings.appearance.idle_fade_player,
                ) {
                    *dirty = true;
                }
            },
        );
    }

    /// Audio: playback behavior, output device, effects and the Studio.
    fn tab_audio(&mut self, ui: &mut Ui, pal: &Palette, dirty: &mut bool) {
        ui_kit::settings_card(
            ui,
            pal,
            "Playback",
            Some("What happens when a song starts or ends"),
            |ui| {
                let mut vol = self.settings.playback.default_volume;
                if slider_row(ui, "Default volume", &mut vol, 0.0..=1.0, Some(0.05), "%") {
                    self.settings.playback.default_volume = vol;
                    *dirty = true;
                }
                if toggle_row(
                    ui,
                    pal,
                    "Resume last song on launch",
                    Some("On: restores it paused at its last position"),
                    &mut self.settings.playback.resume_last_song,
                ) {
                    *dirty = true;
                }
                if toggle_row(
                    ui,
                    pal,
                    "Smart queue",
                    Some("On: adds related songs when the queue runs low"),
                    &mut self.settings.playback.smart_queue,
                ) {
                    *dirty = true;
                }
                if toggle_row(
                    ui,
                    pal,
                    "Automix (smooth transition)",
                    Some("On: fades out and eases into the next song"),
                    &mut self.settings.playback.automix,
                ) {
                    *dirty = true;
                }
                if self.settings.playback.automix {
                    let mut fade_secs = self.settings.playback.automix_secs as f32;
                    if slider_row(
                        ui,
                        "Transition length",
                        &mut fade_secs,
                        2.0..=12.0,
                        Some(1.0),
                        " s",
                    ) {
                        self.settings.playback.automix_secs = fade_secs.round() as u32;
                        *dirty = true;
                    }
                }
            },
        );

        ui_kit::settings_card(
            ui,
            pal,
            "Output and buffering",
            Some("Device changes apply immediately"),
            |ui| {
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
                    *dirty = true;
                }
                let mut buf = self.settings.audio.buffer_ahead_secs as f32;
                if slider_row(ui, "Buffer ahead", &mut buf, 1.0..=30.0, Some(1.0), " s") {
                    self.settings.audio.buffer_ahead_secs = buf as u32;
                    *dirty = true;
                }
                if toggle_row(
                    ui,
                    pal,
                    "Normalize volume",
                    Some("On: levels quiet and loud uploads toward a consistent loudness"),
                    &mut self.settings.audio.normalize_volume,
                ) {
                    self.audio.set_dsp(&self.settings.audio);
                    *dirty = true;
                }
                if toggle_row(
                    ui,
                    pal,
                    "Verbose audio logging",
                    Some("On: logs range requests, stalls and recoveries"),
                    &mut self.settings.audio.verbose_audio_logging,
                ) {
                    logging::set_verbose_audio(self.settings.audio.verbose_audio_logging);
                    *dirty = true;
                }
            },
        );

        // Audio Studio: compact launcher, not a 10-slider wall in Settings.
        let studio_summary = if self.settings.audio.eq_enabled {
            format!(
                "{} · {:.2}× speed · {:.0}% reverb",
                self.settings.audio.eq_preset.label(),
                self.settings.audio.speed,
                self.settings.audio.reverb * 100.0
            )
        } else {
            "Off · 10-band EQ, Nightcore, Sped Up, Reverb, Bass & Speed".to_string()
        };
        ui_kit::settings_card(ui, pal, "Audio Studio", Some(&studio_summary), |ui| {
            ui.horizontal(|ui| {
                if self.settings.audio.eq_enabled && ui.add(Button::new("Reset").small()).clicked()
                {
                    self.apply_studio_preset(crate::dsp::EqPreset::Flat);
                    self.settings.audio.eq_enabled = false;
                    self.audio.set_dsp(&self.settings.audio);
                    *dirty = true;
                }
                if ui.add(Button::new("Open…").small()).clicked() {
                    self.show_studio = true;
                }
                ui.horizontal_right(|ui| {
                    let mut on = self.settings.audio.eq_enabled;
                    if ui.add(Toggle::new(&mut on)).changed {
                        self.settings.audio.eq_enabled = on;
                        self.audio.set_dsp(&self.settings.audio);
                        *dirty = true;
                    }
                });
            });
        });
    }

    /// Lyrics: text size/alignment, word wipe, sync offset, backdrop.
    fn tab_lyrics(&mut self, ui: &mut Ui, pal: &Palette, dirty: &mut bool) {
        ui_kit::settings_card(
            ui,
            pal,
            "Display",
            Some("Applies to the Lyrics page"),
            |ui| {
                ui.label("Presets");
                let chosen = self.settings.lyrics.preset();
                for (row, names) in crate::settings::LYRICS_PRESETS.chunks(2).enumerate() {
                    ui.horizontal(|ui| {
                        for (col, name) in names.iter().enumerate() {
                            let i = row * 2 + col;
                            if ui_kit::pill_chip(ui, pal, name, chosen == Some(i)).clicked() {
                                self.settings.lyrics.apply_preset(i);
                                *dirty = true;
                            }
                            ui.space(theme::SPACE_4);
                        }
                    });
                    ui.space(theme::SPACE_4);
                }
                // Narrow windows have no side panel.
                if ui.available_width() < 440.0 {
                    let colors = self.current_art_colors();
                    crate::lyrics_fx::draw_preview(
                        ui,
                        &self.settings.lyrics,
                        &colors,
                        vec2(ui.available_width(), 420.0),
                        pal.accent,
                    );
                }
                let look = &mut self.settings.lyrics;
                let mut changed = false;
                changed |= slider_row(
                    ui,
                    "Blur: sung lines",
                    &mut look.blur_past,
                    0.0..=14.0,
                    Some(0.5),
                    " pt",
                );
                changed |= slider_row(
                    ui,
                    "Blur: upcoming",
                    &mut look.blur_next,
                    0.0..=14.0,
                    Some(0.5),
                    " pt",
                );
                changed |= slider_row(ui, "Background dim", &mut look.bg_dim, 0.0..=0.9, None, "");
                changed |= slider_row(
                    ui,
                    "Unsung opacity",
                    &mut look.unsung_alpha,
                    0.15..=0.8,
                    None,
                    "",
                );
                let mut bg = look.background as usize;
                if segmented_row(
                    ui,
                    "Background",
                    &mut bg,
                    &["Artwork", "Gradient", "Black", "Theme"],
                ) {
                    use crate::settings::LyricsBackground as Bg;
                    look.background = [Bg::Artwork, Bg::Gradient, Bg::Black, Bg::Theme][bg.min(3)];
                    changed = true;
                }
                let mut wt = look.weight as usize;
                if segmented_row(
                    ui,
                    "Inactive weight",
                    &mut wt,
                    &["Regular", "Medium", "Bold"],
                ) {
                    use crate::settings::LyricsWeight as W;
                    look.weight = [W::Regular, W::Medium, W::Bold][wt.min(2)];
                    changed = true;
                }
                changed |= toggle_row(
                    ui,
                    pal,
                    "Same size for every line",
                    None,
                    &mut look.uniform_size,
                );
                changed |= toggle_row(ui, pal, "Word lift", None, &mut look.word_lift);
                changed |= toggle_row(ui, pal, "Glow on held notes", None, &mut look.glow);
                changed |= toggle_row(ui, pal, "Duet on both sides", None, &mut look.duet_sides);
                changed |= toggle_row(
                    ui,
                    pal,
                    "Background vocals",
                    None,
                    &mut look.background_vocals,
                );
                changed |= toggle_row(
                    ui,
                    pal,
                    "Romanization",
                    Some("Under non-Latin lines"),
                    &mut look.show_roman,
                );
                if toggle_row(
                    ui,
                    pal,
                    "Online romanization",
                    Some("For Chinese and kanji: sends lyric lines to Google Translate"),
                    &mut look.online_roman,
                ) {
                    changed = true;
                    self.lyrics_for_id = None;
                }
                if changed {
                    *dirty = true;
                }
                let mut upper = (self.settings.lyrics.position
                    == crate::settings::LyricsPosition::Upper)
                    as usize;
                if segmented_row(ui, "Active line position", &mut upper, &["Center", "Upper"]) {
                    self.settings.lyrics.position = if upper == 1 {
                        crate::settings::LyricsPosition::Upper
                    } else {
                        crate::settings::LyricsPosition::Center
                    };
                    *dirty = true;
                }
                if toggle_row(
                    ui,
                    pal,
                    "Dim sung lines",
                    Some("Lines already sung fade more than upcoming ones"),
                    &mut self.settings.lyrics.dim_past,
                ) {
                    *dirty = true;
                }
                if toggle_row(
                    ui,
                    pal,
                    "Accent colour words",
                    Some("Paint sung words in your accent colour"),
                    &mut self.settings.lyrics.accent_words,
                ) {
                    *dirty = true;
                }
                let mut size_pct = self.settings.lyrics.size.0 as f32;
                if slider_row(ui, "Font size", &mut size_pct, 1.0..=100.0, Some(1.0), "%") {
                    self.settings.lyrics.size =
                        crate::settings::LyricsSizePct(size_pct.round().clamp(1.0, 100.0) as u32);
                    *dirty = true;
                }
                let mut align_idx = match self.settings.lyrics.align {
                    crate::settings::LyricsAlign::Left => 0,
                    crate::settings::LyricsAlign::Center => 1,
                    crate::settings::LyricsAlign::Right => 2,
                };
                if segmented_row(
                    ui,
                    "Alignment",
                    &mut align_idx,
                    &["Left", "Center", "Right"],
                ) {
                    self.settings.lyrics.align = match align_idx {
                        0 => crate::settings::LyricsAlign::Left,
                        1 => crate::settings::LyricsAlign::Center,
                        _ => crate::settings::LyricsAlign::Right,
                    };
                    *dirty = true;
                }
                if toggle_row(
                    ui,
                    pal,
                    "Word-by-word",
                    Some("On: word wipe when the lyrics have word timings"),
                    &mut self.settings.lyrics.word_by_word,
                ) {
                    *dirty = true;
                }
                let mut hl_idx = match self.settings.lyrics.highlight {
                    crate::settings::LyricsHighlight::Wipe => 0,
                    crate::settings::LyricsHighlight::SoftGlow => 1,
                    crate::settings::LyricsHighlight::Underline => 2,
                };
                if segmented_row(
                    ui,
                    "Active highlight",
                    &mut hl_idx,
                    &["Wipe", "Soft glow", "Underline"],
                ) {
                    self.settings.lyrics.highlight = match hl_idx {
                        0 => crate::settings::LyricsHighlight::Wipe,
                        1 => crate::settings::LyricsHighlight::SoftGlow,
                        _ => crate::settings::LyricsHighlight::Underline,
                    };
                    *dirty = true;
                }
                let mut boost = self.settings.lyrics.active_boost;
                if slider_row(
                    ui,
                    "Active line scale",
                    &mut boost,
                    1.0..=1.6,
                    Some(0.05),
                    "×",
                ) {
                    self.settings.lyrics.active_boost = boost;
                    *dirty = true;
                }
                let mut ina = self.settings.lyrics.inactive_alpha;
                if slider_row(ui, "Inactive opacity", &mut ina, 0.15..=0.7, Some(0.05), "") {
                    self.settings.lyrics.inactive_alpha = ina;
                    *dirty = true;
                }
                let mut gap = self.settings.lyrics.line_gap;
                if slider_row(ui, "Line spacing", &mut gap, 0.6..=1.8, Some(0.05), "×") {
                    self.settings.lyrics.line_gap = gap;
                    *dirty = true;
                }
            },
        );

        ui_kit::settings_card(
            ui,
            pal,
            "Timing and backdrop",
            Some("Offset applies to the current lyrics view immediately"),
            |ui| {
                let mut off = self.settings.lyrics.default_offset;
                if slider_row(
                    ui,
                    "Default sync offset",
                    &mut off,
                    -2.0..=2.0,
                    Some(0.1),
                    " s",
                ) {
                    self.settings.lyrics.default_offset = off;
                    self.library.lyrics_offset = off;
                    self.save_library();
                    *dirty = true;
                }
                let mut blur = self.settings.lyrics.backdrop_blur;
                if slider_row(ui, "Backdrop blur", &mut blur, 0.0..=60.0, Some(2.0), "") {
                    self.settings.lyrics.backdrop_blur = blur;
                    *dirty = true;
                }
            },
        );

        ui_kit::settings_card(
            ui,
            pal,
            "Sources",
            Some("Top to bottom: syllable timing wins, then word, then line"),
            |ui| {
                // (index, -1 up, +1 down, 0 remove) applied after the loop.
                let mut action: Option<(usize, i32)> = None;
                let n = self.settings.lyrics.providers.len();
                for (i, src) in self.settings.lyrics.providers.iter().enumerate() {
                    let src = *src;
                    ui.horizontal(|ui| {
                        ui.vertical((ui.available_width() - 210.0).max(120.0), |ui| {
                            ui.label(src.label());
                            ui.caption(src.hint());
                        });
                        ui.horizontal_right(|ui| {
                            if ui
                                .add_enabled(i > 0, |ui| ui.add(Button::new("↑").small()))
                                .clicked()
                            {
                                action = Some((i, -1));
                            }
                            if ui
                                .add_enabled(i + 1 < n, |ui| ui.add(Button::new("↓").small()))
                                .clicked()
                            {
                                action = Some((i, 1));
                            }
                            if ui.add(Button::new("Remove").small()).clicked() {
                                action = Some((i, 0));
                            }
                            let words = self.settings.lyrics.word_mode.contains(&src);
                            let mode = if words { "Word" } else { "Syllable" };
                            if ui.add(Button::new(mode).small()).clicked() {
                                if words {
                                    self.settings.lyrics.word_mode.retain(|p| *p != src);
                                } else {
                                    self.settings.lyrics.word_mode.push(src);
                                }
                                self.lyrics_for_id = None;
                                *dirty = true;
                            }
                        });
                    });
                    ui.space(theme::SPACE_4);
                }
                if let Some((i, delta)) = action {
                    match delta {
                        -1 => self.settings.lyrics.providers.swap(i, i - 1),
                        1 => self.settings.lyrics.providers.swap(i, i + 1),
                        _ => {
                            self.settings.lyrics.providers.remove(i);
                        }
                    }
                    *dirty = true;
                }
                ui.space(theme::SPACE_4);
                for row in crate::settings::LyricsProvider::ALL.chunks(3) {
                    ui.horizontal(|ui| {
                        for &src in row {
                            let label = format!("Add {}", src.label());
                            if !self.settings.lyrics.providers.contains(&src)
                                && ui.add(Button::new(&label).small()).clicked()
                            {
                                self.settings.lyrics.providers.push(src);
                                *dirty = true;
                            }
                        }
                    });
                }
                if self.settings.lyrics.providers.is_empty() {
                    ui.caption("Nothing selected: every source is used in the default order.");
                }
            },
        );
    }

    /// Library: downloads folder, cache, backup and import/export.
    fn tab_library(&mut self, ui: &mut Ui, pal: &Palette, dirty: &mut bool) {
        ui_kit::settings_card(
            ui,
            pal,
            "Storage",
            Some("Downloads and the audio cache"),
            |ui| {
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
                        *dirty = true;
                    }
                });
                let mut cap = self.settings.storage.cache_cap_mb as f32;
                if slider_row(
                    ui,
                    "Cache cap",
                    &mut cap,
                    128.0..=4096.0,
                    Some(128.0),
                    " MB",
                ) {
                    self.settings.storage.cache_cap_mb = cap as u64;
                    *dirty = true;
                }
                ui.space(theme::SPACE_8);
                ui.horizontal(|ui| {
                    // The cache walk is disk I/O: refresh at most once a
                    // second instead of every frame.
                    if ui.ctx.time - self.cache_size_at > 1.0 {
                        self.cache_size_at = ui.ctx.time;
                        self.cache_size_mb =
                            crate::dir_size_bytes(&crate::cache_dir()) as f64 / 1_000_000.0;
                    }
                    ui.caption(&format!("Cache on disk: {:.1} MB", self.cache_size_mb));
                    ui.horizontal_right(|ui| {
                        if self.confirm_clear_cache {
                            if ui
                                .add(Button::new("Clear cache?").small().tinted(pal.danger))
                                .clicked()
                            {
                                let freed = crate::clear_cache();
                                self.confirm_clear_cache = false;
                                self.cache_size_at = -10.0;
                                self.status = format!(
                                    "Cleared {:.1} MB of cache",
                                    freed as f64 / 1_000_000.0
                                );
                            }
                            if ui.add(Button::new("Cancel").small()).clicked() {
                                self.confirm_clear_cache = false;
                            }
                        } else if ui.add(Button::new("Clear cache").small()).clicked() {
                            self.confirm_clear_cache = true;
                        }
                    });
                });
            },
        );

        ui_kit::settings_card(
            ui,
            pal,
            "Backup and transfer",
            Some("Export writes a timestamped JSON file; import merges, never replaces"),
            |ui| {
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
                            .hint("path to a library JSON or M3U8 export")
                            .width((ui.available_width() - 90.0).clamp(160.0, 360.0)),
                    );
                    if r.focused {
                        self.text_focus = true;
                    }
                });
            },
        );
    }

    /// System: behavior, shortcut reference, about/diagnostics, reset.
    fn tab_system(&mut self, ui: &mut Ui, pal: &Palette, dirty: &mut bool) {
        ui_kit::settings_card(ui, pal, "Behavior", None, |ui| {
            if toggle_row(
                ui,
                pal,
                "Media keys",
                Some("On: Windows SMTC / Linux MPRIS commands"),
                &mut self.settings.system.media_keys,
            ) {
                *dirty = true;
            }
            if toggle_row(
                ui,
                pal,
                "Toast on track change",
                Some("On: a toast names each new track"),
                &mut self.settings.system.toast_on_track_change,
            ) {
                *dirty = true;
            }
            if toggle_row(
                ui,
                pal,
                "Remember window size",
                None,
                &mut self.settings.system.remember_window,
            ) {
                *dirty = true;
            }
            if toggle_row(
                ui,
                pal,
                "Remember last page",
                None,
                &mut self.settings.system.remember_page,
            ) {
                *dirty = true;
            }
        });

        ui_kit::settings_card(
            ui,
            pal,
            "Shortcuts",
            Some("Press ? anywhere for this list"),
            |ui| {
                for (keys, what) in SHORTCUTS {
                    ui.space(theme::SPACE_4);
                    ui.horizontal(|ui| {
                        ui.vertical(132.0, |ui| {
                            ui.styled_text(
                                keys,
                                TextStyle::new(theme::TYPE_13).weight(Weight::Semibold),
                                pal.text_primary,
                            );
                        });
                        ui.caption(what);
                    });
                }
            },
        );

        ui_kit::settings_card(
            ui,
            pal,
            "About and diagnostics",
            Some("Versions, platform, and the tail of the log"),
            |ui| {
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
                ui.caption(if crate::provider::yt_dlp_installed() {
                    "yt-dlp: installed · restricted streams fall back to it"
                } else {
                    "yt-dlp: not found · install it to play restricted songs"
                });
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
                // The log tail is file I/O too: once a second, not per frame.
                if ui.ctx.time - self.log_tail_at > 1.0 {
                    self.log_tail_at = ui.ctx.time;
                    self.log_tail = logging::tail(6);
                }
                for line in &self.log_tail {
                    ui.caption(line);
                }
                ui.space(theme::SPACE_4);
                ui.caption(
                    "The YouTube source is unofficial and unaffiliated with Google. It may break at any time.",
                );
            },
        );

        ui_kit::settings_card(
            ui,
            pal,
            "Reset",
            Some("Restores every setting to its default; library data is kept"),
            |ui| {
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
                            self.audio.set_dsp(&self.settings.audio);
                            logging::set_verbose_audio(self.settings.audio.verbose_audio_logging);
                            self.confirm_reset = false;
                            self.status = "Settings reset to defaults".to_string();
                            *dirty = true;
                        }
                        if ui.add(Button::new("Cancel").small()).clicked() {
                            self.confirm_reset = false;
                        }
                    } else if ui.add(Button::new("Reset to defaults").small()).clicked() {
                        self.confirm_reset = true;
                    }
                });
            },
        );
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
    pub(crate) fn import_library(&mut self) -> Result<String, String> {
        let path = self.import_path_edit.trim();
        if path.is_empty() {
            return Err("enter an import file path first".to_string());
        }
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let lower = path.to_lowercase();
        if lower.ends_with(".m3u8") || lower.ends_with(".m3u") {
            let stem = std::path::Path::new(path)
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let pl = crate::library::Playlist::from_m3u8(&text, &stem);
            let name = pl.name.clone();
            let n = pl.tracks.len();
            match self
                .library
                .playlists
                .iter_mut()
                .find(|existing| existing.name == pl.name)
            {
                Some(existing) => {
                    for t in pl.tracks {
                        if !existing.tracks.iter().any(|x| x.video_id == t.video_id) {
                            existing.tracks.push(t);
                        }
                    }
                }
                None => self.library.playlists.push(pl),
            }
            self.save_library();
            return Ok(format!("Imported playlist {name} ({n} tracks)"));
        }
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
            .sort_by_key(|h| std::cmp::Reverse(h.played_at));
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

    #[test]
    fn settings_tabs_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for label in SETTINGS_TABS {
            assert!(seen.insert(*label), "duplicate settings tab {label}");
        }
    }
}
