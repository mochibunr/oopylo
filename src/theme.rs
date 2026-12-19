#![allow(dead_code)] // Token library: the full scale is defined even where a screen does not use every step yet.
//! Design tokens: spacing, radii, type roles, and the light/dark palette.
//!
//! Screen code references these instead of raw numbers where practical.
//! Colors are role names, never literal hues: `Palette::text_secondary`,
//! not `Color::gray(0.45)`. The framework's own `Theme` is configured from
//! here, so rust-glass widgets and our custom painting agree.

use rust_glass::color::Color;
use rust_glass::context::Context;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::settings::{Appearance, Density, ThemeMode};

/// The accent is read by plain-painted code all over the app; a tiny global
/// keeps every surface on the one user-selected accent without threading a
/// palette through every signature. Set once per frame from settings.
static ACCENT_HEX: AtomicU32 = AtomicU32::new(0xFF3B30);

pub fn set_accent(c: Color) {
    ACCENT_HEX.store(c.to_hex(), Ordering::Relaxed);
}

pub fn accent() -> Color {
    Color::hex(ACCENT_HEX.load(Ordering::Relaxed))
}

// Spacing scale.
pub const SPACE_4: f32 = 4.0;
pub const SPACE_8: f32 = 8.0;
pub const SPACE_12: f32 = 12.0;
pub const SPACE_16: f32 = 16.0;
pub const SPACE_24: f32 = 24.0;
pub const SPACE_32: f32 = 32.0;

// Radii: a ladder, not one value everywhere. Nested shapes are concentric:
// outer = inner + inset (Apple's rule, WWDC25 "Get to know the new design
// system"). Capsules are reserved for pills, badges, switches and tracks.
pub const RADIUS_4: f32 = 4.0;
pub const RADIUS_6: f32 = 6.0;
pub const RADIUS_8: f32 = 8.0;
pub const RADIUS_10: f32 = 10.0;
pub const RADIUS_12: f32 = 12.0;
pub const RADIUS_14: f32 = 14.0;
pub const RADIUS_16: f32 = 16.0;
pub const RADIUS_18: f32 = 18.0;
pub const RADIUS_20: f32 = 20.0;
pub const RADIUS_24: f32 = 24.0;

/// Inner radius for a child `inset` points inside a container of
/// `outer` radius, clamped to the ladder's floor.
pub fn concentric(outer: f32, inset: f32) -> f32 {
    (outer - inset).max(RADIUS_4)
}

// Type scale, in points.
pub const TYPE_11: f32 = 11.0;
pub const TYPE_13: f32 = 13.0;
pub const TYPE_15: f32 = 15.0;
pub const TYPE_17: f32 = 17.0;
pub const TYPE_22: f32 = 22.0;
pub const TYPE_28: f32 = 28.0;
pub const TYPE_34: f32 = 34.0;

/// Named text roles over the scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeRole {
    Caption,
    Body,
    RowTitle,
    RowSubtitle,
    PageTitle,
    LyricCurrent,
    LyricOther,
}

pub fn type_size(role: TypeRole) -> f32 {
    match role {
        TypeRole::Caption => TYPE_11,
        TypeRole::Body => TYPE_13,
        TypeRole::RowTitle => TYPE_13,
        TypeRole::RowSubtitle => TYPE_11,
        TypeRole::PageTitle => TYPE_28,
        TypeRole::LyricCurrent => TYPE_34,
        TypeRole::LyricOther => TYPE_17,
    }
}

/// Row height for a density setting.
pub fn row_height(density: Density) -> f32 {
    match density {
        Density::Comfortable => 52.0,
        Density::Compact => 34.0,
    }
}

/// Row metrics derived from density + UI scale, shared with row painting.
#[derive(Clone, Copy, Debug)]
pub struct Metrics {
    pub row_h: f32,
    pub art: f32,
    pub title_dy: f32,
    pub artist_dy: f32,
}

static ROW_H_BITS: AtomicU32 = AtomicU32::new(0);
static ART_BITS: AtomicU32 = AtomicU32::new(0);

impl Metrics {
    pub fn from(a: &Appearance, scale: f32) -> Self {
        let row_h = row_height(a.density) * scale;
        let art = (row_h - 10.0).clamp(22.0, 42.0);
        Self {
            row_h,
            art,
            title_dy: row_h * 0.16,
            artist_dy: row_h * 0.55,
        }
    }
}

pub fn set_metrics(m: Metrics) {
    ROW_H_BITS.store(m.row_h.to_bits(), Ordering::Relaxed);
    ART_BITS.store(m.art.to_bits(), Ordering::Relaxed);
}

pub fn metrics() -> Metrics {
    let row_h = f32::from_bits(ROW_H_BITS.load(Ordering::Relaxed));
    let art = f32::from_bits(ART_BITS.load(Ordering::Relaxed));
    if row_h <= 0.0 {
        let m = Metrics::from(&Appearance::default(), 1.0);
        return m;
    }
    Metrics {
        row_h,
        art,
        title_dy: row_h * 0.16,
        artist_dy: row_h * 0.55,
    }
}

/// Minimum hit target for icon buttons, in points.
pub const HIT_MIN: f32 = 28.0;

fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::hex(((r as u32) << 16) | ((g as u32) << 8) | b as u32)
}

/// Role-based palette for one appearance.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    pub accent: Color,
    pub accent_soft: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_tertiary: Color,
    pub separator: Color,
    pub hover: Color,
    pub pressed: Color,
    pub surface: Color,
    pub surface_raised: Color,
    pub danger: Color,
    pub success: Color,
    pub on_accent: Color,
    pub scrim: Color,
}

impl Palette {
    pub fn new(dark: bool, accent: Color) -> Self {
        if dark {
            Self {
                dark,
                accent,
                accent_soft: accent.alpha(0.18),
                text_primary: Color::gray(0.97),
                text_secondary: Color::gray(0.72),
                text_tertiary: Color::gray(0.58),
                separator: Color::WHITE.alpha(0.10),
                hover: Color::WHITE.alpha(0.07),
                pressed: Color::WHITE.alpha(0.12),
                surface: Color::gray(0.10),
                surface_raised: Color::gray(0.16),
                danger: rgb(0xF0, 0x5A, 0x5F),
                success: rgb(0x46, 0xC2, 0x80),
                on_accent: Color::WHITE,
                scrim: Color::BLACK.alpha(0.55),
            }
        } else {
            Self {
                dark,
                accent,
                accent_soft: accent.alpha(0.10),
                text_primary: Color::gray(0.10),
                text_secondary: Color::gray(0.42),
                text_tertiary: Color::gray(0.52),
                separator: Color::BLACK.alpha(0.08),
                hover: Color::BLACK.alpha(0.04),
                pressed: Color::BLACK.alpha(0.08),
                surface: Color::gray(0.97),
                surface_raised: Color::WHITE,
                danger: rgb(0xC0, 0x2A, 0x30),
                success: rgb(0x1E, 0x7D, 0x4A),
                on_accent: Color::WHITE,
                scrim: Color::BLACK.alpha(0.35),
            }
        }
    }
}

/// Resolve the effective appearance: Auto follows the OS.
pub fn is_dark(mode: ThemeMode, os_dark: bool) -> bool {
    match mode {
        ThemeMode::Auto => os_dark,
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
    }
}

pub fn accent_color(a: &Appearance, adaptive: Option<(u8, u8, u8)>) -> Color {
    let (r, g, b) = if a.adaptive_accent {
        adaptive.unwrap_or_else(|| a.accent_rgb())
    } else {
        a.accent_rgb()
    };
    rgb(r, g, b)
}

/// Extract a vibrant, readable accent RGB from RGBA artwork bytes (Echo-style).
pub fn extract_accent_from_rgba(rgba: &[u8]) -> Option<(u8, u8, u8)> {
    let pixels = rgba.len() / 4;
    if pixels == 0 {
        return None;
    }
    let step = (pixels / 2048).max(1);
    let mut bins = [(0.0f32, 0.0f32, 0.0f32, 0.0f32); 12];
    for idx in (0..pixels).step_by(step) {
        let base = idx * 4;
        if rgba[base + 3] < 200 {
            continue;
        }
        let r = rgba[base] as f32 / 255.0;
        let g = rgba[base + 1] as f32 / 255.0;
        let b = rgba[base + 2] as f32 / 255.0;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let d = max - min;
        if d < 0.14 || max < 0.18 || min > 0.88 {
            continue;
        }
        let sat = d / max;
        let hue = if (max - r).abs() < 1e-6 {
            ((g - b) / d).rem_euclid(6.0)
        } else if (max - g).abs() < 1e-6 {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        let bin = ((hue * 2.0) as usize).min(11);
        let w = sat * sat;
        bins[bin].0 += r * w;
        bins[bin].1 += g * w;
        bins[bin].2 += b * w;
        bins[bin].3 += w;
    }
    let best = bins
        .iter()
        .max_by(|a, b| a.3.partial_cmp(&b.3).unwrap_or(std::cmp::Ordering::Equal))?;
    if best.3 < 1.0 {
        return None;
    }
    let mut r = best.0 / best.3;
    let mut g = best.1 / best.3;
    let mut b = best.2 / best.3;
    // Clamp perceived brightness so white text on accent stays readable.
    let luma = 0.299 * r + 0.587 * g + 0.114 * b;
    let target = luma.clamp(0.38, 0.72);
    if luma > 0.01 && (luma - target).abs() > 0.01 {
        let scale = target / luma;
        r = (r * scale).clamp(0.0, 1.0);
        g = (g * scale).clamp(0.0, 1.0);
        b = (b * scale).clamp(0.0, 1.0);
    }
    Some(((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8))
}

/// Configure the framework theme from settings (called every frame; cheap).
pub fn apply(ctx: &mut Context, a: &Appearance, os_dark: bool, adaptive: Option<(u8, u8, u8)>) {
    let dark = is_dark(a.theme, os_dark);
    ctx.theme.dark = dark;
    ctx.theme.accent = accent_color(a, adaptive);
    set_accent(ctx.theme.accent);
    ctx.theme.reduce_motion = a.reduce_motion;
    ctx.theme.reduce_transparency = a.reduce_transparency;
    let scale = a.ui_scale as f32 / 100.0;
    ctx.theme.title_size = TYPE_28 * scale;
    ctx.theme.body_size = TYPE_13 * scale;
    ctx.theme.caption_size = TYPE_11 * scale;
    set_metrics(Metrics::from(a, scale));
}

/// The palette for the current frame.
pub fn palette(a: &Appearance, os_dark: bool, adaptive: Option<(u8, u8, u8)>) -> Palette {
    Palette::new(is_dark(a.theme, os_dark), accent_color(a, adaptive))
}

/// App background gradient for the current theme.
pub fn backdrop(p: &Palette) -> (Color, Color) {
    if p.dark {
        (Color::gray(0.12), Color::gray(0.06))
    } else {
        // Bright and nearly flat: the old 0.97->0.89 ramp read as a dark
        // cast over the content next to the bright sidebar.
        (Color::gray(0.97), Color::gray(0.935))
    }
}
