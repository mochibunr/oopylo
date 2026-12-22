//! Floating Audio Studio window: presets (Nightcore, Sped Up, Slowed +
//! Reverb, Reverb, etc.), Speed/Pitch, Bass, Reverb/Echo sliders, and a
//! compact 10-band vertical equalizer rack.

use rust_glass::input::Key;
use rust_glass::prelude::*;

use crate::dsp::{EqPreset, EQ_BANDS, EQ_LABELS, EQ_MAX_DB, EQ_MIN_DB, SPEED_MAX, SPEED_MIN};
use crate::theme::{self, Palette};
use crate::OopyloApp;

/// Draw one interactive vertical EQ fader (drag anywhere on the track).
/// Returns `true` when the user changes `db`.
fn vertical_eq_fader(ui: &mut Ui, pal: &Palette, db: &mut f32, label: &str) -> bool {
    const W: f32 = 42.0;
    const TRACK_H: f32 = 128.0;
    let mut changed = false;

    ui.vertical(W, |ui| {
        // Top live dB readout.
        let val_text = if db.abs() < 0.05 {
            "0".to_string()
        } else if *db > 0.0 {
            format!("+{:.0}", *db)
        } else {
            format!("{:.0}", *db)
        };
        let vl = ui.layout_text(&val_text, &TextStyle::new(theme::TYPE_11));
        let vr = ui.allocate_response(vec2(W, 14.0), Sense::Hover);
        ui.painter().text(
            vec2(vr.rect.center().x - vl.size.x / 2.0, vr.rect.min.y),
            &vl,
            if db.abs() > 0.05 {
                pal.accent
            } else {
                pal.text_tertiary
            },
        );

        let resp = ui.allocate_response(vec2(W, TRACK_H), Sense::Drag);
        let r = resp.rect;
        let pad_y = 8.0;
        let usable_h = (TRACK_H - pad_y * 2.0).max(1.0);
        let top_y = r.min.y + pad_y;
        let mid_y = top_y + usable_h * 0.5;
        let cx = r.center().x;

        if resp.secondary_clicked && db.abs() > 0.01 {
            *db = 0.0;
            changed = true;
        }
        if (resp.held || resp.clicked()) && ui.ctx.input.pointer.is_some() {
            if let Some(p) = ui.ctx.input.pointer {
                let frac = ((top_y + usable_h - p.y) / usable_h).clamp(0.0, 1.0);
                let raw = EQ_MIN_DB + frac * (EQ_MAX_DB - EQ_MIN_DB);
                let snapped = (raw * 2.0).round() / 2.0;
                if (snapped - *db).abs() > 0.01 {
                    *db = snapped;
                    changed = true;
                }
            }
        }

        let norm = ((*db - EQ_MIN_DB) / (EQ_MAX_DB - EQ_MIN_DB)).clamp(0.0, 1.0);
        let thumb_y = top_y + usable_h * (1.0 - norm);

        let mut p = ui.painter();
        // Track rail.
        let rail = rect(cx - 2.0, top_y, 4.0, usable_h);
        p.fill(rail, Corner::Circular(2.0), pal.separator);
        // Subtle 0 dB tick.
        p.fill(
            rect(cx - 8.0, mid_y - 0.5, 16.0, 1.0),
            Corner::Radius(0.0),
            pal.text_tertiary.alpha(0.45),
        );
        // Active fill from 0 dB center line to thumb.
        let fill_top = thumb_y.min(mid_y);
        let fill_h = (thumb_y - mid_y).abs().max(1.0);
        p.fill(
            rect(cx - 2.5, fill_top, 5.0, fill_h),
            Corner::Circular(2.5),
            pal.accent,
        );
        // Thumb.
        let thumb_r = if resp.held || resp.hovered { 6.5 } else { 5.5 };
        p.fill(
            rect(
                cx - thumb_r,
                thumb_y - thumb_r,
                thumb_r * 2.0,
                thumb_r * 2.0,
            ),
            Corner::Circular(thumb_r),
            pal.text_primary,
        );

        // Bottom frequency label.
        let fl = ui.layout_text(label, &TextStyle::new(theme::TYPE_11));
        let fr = ui.allocate_response(vec2(W, 14.0), Sense::Hover);
        ui.painter().text(
            vec2(fr.rect.center().x - fl.size.x / 2.0, fr.rect.min.y + 2.0),
            &fl,
            pal.text_secondary,
        );
    });
    changed
}

/// Draw one clean horizontal effect slider (Speed / Bass / Reverb).
fn fx_slider(
    ui: &mut Ui,
    pal: &Palette,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    readout: String,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.vertical(92.0, |ui| {
            ui.styled_text(
                label,
                TextStyle::new(theme::TYPE_13).weight(Weight::Medium),
                pal.text_primary,
            );
        });
        let w = (ui.available_width() - 68.0).clamp(120.0, 340.0);
        if ui
            .add(Slider::new(value, range).step(step).width(w))
            .changed
        {
            changed = true;
        }
        ui.vertical(60.0, |ui| {
            ui.styled_text(&readout, TextStyle::new(theme::TYPE_11), pal.text_secondary);
        });
    });
    changed
}

impl OopyloApp {
    /// Apply an Audio Studio preset and immediately push it to the live DSP.
    pub(crate) fn apply_studio_preset(&mut self, preset: EqPreset) {
        self.settings.audio.eq_preset = preset;
        if let Some(v) = preset.values() {
            self.settings.audio.eq_bands_db = v.bands_db;
            self.settings.audio.speed = v.speed;
            self.settings.audio.bass_db = v.bass_db;
            self.settings.audio.reverb = v.reverb;
            if preset != EqPreset::Flat {
                self.settings.audio.eq_enabled = true;
            }
        }
        self.audio.set_dsp(&self.settings.audio);
        self.save_settings();
    }

    /// Render the floating Audio Studio modal window when `self.show_studio` is true.
    pub(crate) fn draw_audio_studio(&mut self, ctx: &mut Context) {
        if !self.show_studio {
            return;
        }
        let mut open = true;
        let mut close_btn = false;
        let mut dirty = false;
        let pal: Palette = self.palette();

        if ctx.input.take_key(Key::Escape) {
            open = false;
        }

        rust_glass::widgets::dialog::modal(
            ctx,
            Id::new("audio-studio-modal"),
            &mut open,
            560.0,
            |ui| {
                // Header row: title + status + enable switch.
                ui.horizontal(|ui| {
                    ui.heading("Audio Studio");
                    ui.space(theme::SPACE_8);
                    ui.caption(self.settings.audio.eq_preset.label());
                    ui.horizontal_right(|ui| {
                        let mut on = self.settings.audio.eq_enabled;
                        if ui.add(Toggle::new(&mut on)).changed {
                            self.settings.audio.eq_enabled = on;
                            dirty = true;
                        }
                    });
                });
                ui.space(theme::SPACE_8);

                // Preset chips (two compact rows so nothing overflows).
                let mut picked: Option<EqPreset> = None;
                let row1 = &EqPreset::CLICKABLE[..5];
                let row2 = &EqPreset::CLICKABLE[5..];
                for row in [row1, row2] {
                    ui.horizontal(|ui| {
                        for &preset in row {
                            let active = self.settings.audio.eq_preset == preset;
                            let resp = ui.add(Button::new(preset.label()).small());
                            if active {
                                let mut p = ui.painter();
                                p.fill(resp.rect, Corner::Radius(theme::RADIUS_8), pal.accent_soft);
                                p.stroke(
                                    resp.rect,
                                    Corner::Radius(theme::RADIUS_8),
                                    1.5,
                                    pal.accent,
                                );
                            }
                            if resp.clicked() {
                                picked = Some(preset);
                            }
                        }
                    });
                    ui.space(4.0);
                }
                if let Some(preset) = picked {
                    self.settings.audio.eq_preset = preset;
                    if let Some(v) = preset.values() {
                        self.settings.audio.eq_bands_db = v.bands_db;
                        self.settings.audio.speed = v.speed;
                        self.settings.audio.bass_db = v.bass_db;
                        self.settings.audio.reverb = v.reverb;
                        if preset != EqPreset::Flat {
                            self.settings.audio.eq_enabled = true;
                        }
                    }
                    dirty = true;
                }

                ui.space(theme::SPACE_12);
                // Effects sliders: Speed / Pitch, Bass, Reverb / Echo.
                let spd_readout = format!("{:.2}×", self.settings.audio.speed);
                if fx_slider(
                    ui,
                    &pal,
                    "Speed / Pitch",
                    &mut self.settings.audio.speed,
                    SPEED_MIN..=SPEED_MAX,
                    0.05,
                    spd_readout,
                ) {
                    self.settings.audio.eq_enabled = true;
                    self.settings.audio.eq_preset = EqPreset::Custom;
                    dirty = true;
                }
                // One-tap speed chips for Slowed / Normal / Sped Up / Nightcore.
                ui.horizontal(|ui| {
                    ui.space(92.0);
                    for (lbl, spd) in [
                        ("0.85×", 0.85f32),
                        ("1.00×", 1.0),
                        ("1.15×", 1.15),
                        ("1.25×", 1.25),
                    ] {
                        let active = (self.settings.audio.speed - spd).abs() < 0.01;
                        let r = ui.add(Button::new(lbl).small());
                        if active {
                            let mut p = ui.painter();
                            p.fill(r.rect, Corner::Radius(theme::RADIUS_8), pal.accent_soft);
                            p.stroke(r.rect, Corner::Radius(theme::RADIUS_8), 1.0, pal.accent);
                        }
                        if r.clicked() {
                            self.settings.audio.speed = spd;
                            self.settings.audio.eq_enabled = (spd - 1.0).abs() > 0.01
                                || self.settings.audio.bass_db.abs() > 0.05
                                || self.settings.audio.reverb > 0.01
                                || self
                                    .settings
                                    .audio
                                    .eq_bands_db
                                    .iter()
                                    .any(|b| b.abs() > 0.05);
                            self.settings.audio.eq_preset = EqPreset::Custom;
                            dirty = true;
                        }
                    }
                });
                ui.space(4.0);
                let bass_readout = format!("{:+.1} dB", self.settings.audio.bass_db);
                if fx_slider(
                    ui,
                    &pal,
                    "Bass boost",
                    &mut self.settings.audio.bass_db,
                    EQ_MIN_DB..=EQ_MAX_DB,
                    0.5,
                    bass_readout,
                ) {
                    self.settings.audio.eq_enabled = true;
                    self.settings.audio.eq_preset = EqPreset::Custom;
                    dirty = true;
                }
                ui.space(4.0);
                let rev_readout = format!("{:.0}%", self.settings.audio.reverb * 100.0);
                if fx_slider(
                    ui,
                    &pal,
                    "Reverb / Echo",
                    &mut self.settings.audio.reverb,
                    0.0..=1.0,
                    0.02,
                    rev_readout,
                ) {
                    self.settings.audio.eq_enabled = true;
                    self.settings.audio.eq_preset = EqPreset::Custom;
                    dirty = true;
                }

                ui.space(theme::SPACE_12);
                // 10-band vertical equalizer rack inside a soft rounded frame.
                let rack_w = ui.available_width();
                let top_pos = ui.next_pos();
                let rack_bg = rect(top_pos.x, top_pos.y, rack_w, 174.0);
                ui.painter()
                    .fill(rack_bg, Corner::Radius(theme::RADIUS_12), pal.hover);
                ui.space(8.0);
                let mut band_changed = false;
                ui.horizontal(|ui| {
                    let total_faders_w = EQ_BANDS as f32 * 42.0 + (EQ_BANDS - 1) as f32 * 4.0;
                    let lead = ((rack_w - total_faders_w) * 0.5).max(4.0);
                    ui.space(lead);
                    for i in 0..EQ_BANDS {
                        if vertical_eq_fader(
                            ui,
                            &pal,
                            &mut self.settings.audio.eq_bands_db[i],
                            EQ_LABELS[i],
                        ) {
                            band_changed = true;
                        }
                    }
                });
                if band_changed {
                    self.settings.audio.eq_enabled = true;
                    self.settings.audio.eq_preset = EqPreset::Custom;
                    dirty = true;
                }

                ui.space(theme::SPACE_12);
                ui.horizontal(|ui| {
                    if ui.button("Reset Flat").clicked() {
                        self.settings.audio.eq_preset = EqPreset::Flat;
                        self.settings.audio.eq_bands_db = [0.0; EQ_BANDS];
                        self.settings.audio.speed = 1.0;
                        self.settings.audio.bass_db = 0.0;
                        self.settings.audio.reverb = 0.0;
                        dirty = true;
                    }
                    ui.space(theme::SPACE_8);
                    ui.caption("Right-click a band to reset");
                    ui.horizontal_right(|ui| {
                        if ui.button("Done").clicked() {
                            close_btn = true;
                        }
                    });
                });
            },
        );

        if dirty {
            self.audio.set_dsp(&self.settings.audio);
            self.save_settings();
        }
        if !open || close_btn {
            self.show_studio = false;
        }
    }
}
