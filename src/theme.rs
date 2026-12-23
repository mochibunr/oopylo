#![allow(dead_code)] // Token library: the full scale is defined even where a screen does not use every step yet.
//! Design tokens: spacing, radii, type roles, and the light/dark palette.
//!
//! Screen code references these instead of raw numbers where practical.
//! Colors are role names, never literal hues: `Palette::text_secondary`,
//! not `Color::gray(0.45)`. The framework's own `Theme` is configured from
//! here, so rust-glass widgets and our custom painting agree.

use rust_glass::color::Color;
use rust_glass::context::Context;
use rust_glass::material::Material;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::settings::{Appearance, Density, ThemeMode, UiStyle};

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

// Type scale, in points. Screen code uses these (via `TypeRole` where a
// named role fits) instead of raw sizes; 11 is the legibility floor for
// metadata text.
pub const TYPE_11: f32 = 11.0;
pub const TYPE_12: f32 = 12.0;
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
    /// Shelf/section heading above a group of cards or rows.
    SectionTitle,
    /// Title inside a grouped card (Settings, Home tiles).
    CardTitle,
    /// Secondary line inside a card.
    CardSubtitle,
    /// Small tracked uppercase label subordinate to a heading.
    Overline,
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
        TypeRole::SectionTitle => TYPE_17,
        TypeRole::CardTitle => TYPE_15,
        TypeRole::CardSubtitle => TYPE_11,
        TypeRole::Overline => TYPE_11,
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

/// WCAG relative luminance of an sRGB color (components are sRGB here).
pub fn rel_luminance(c: Color) -> f32 {
    let lin = |v: f32| {
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

/// WCAG contrast ratio between two opaque colors (1..21).
pub fn contrast_ratio(a: Color, b: Color) -> f32 {
    let (la, lb) = (rel_luminance(a), rel_luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// The text/icon color that reads best on `bg`: black or white, whichever
/// has more contrast (the crossover is at relative luminance ~0.179).
fn on_color(bg: Color) -> Color {
    if rel_luminance(bg) > 0.179 {
        Color::BLACK
    } else {
        Color::WHITE
    }
}

/// Role-based palette for one appearance.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    /// True for the flat Calm system (CALMDESIGN.md).
    pub calm: bool,
    /// Flat (glassless) surface style: Calm and Material 3. Drives the flat
    /// backdrop; Liquid Glass is the only non-flat style.
    pub flat: bool,
    /// Material 3 role palette: M3 shape rules (pill indicators, circular
    /// icon containers) apply where a style can change them.
    pub material: bool,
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
                calm: false,
                flat: false,
                material: false,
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
                on_accent: on_color(accent),
                scrim: Color::BLACK.alpha(0.55),
            }
        } else {
            Self {
                dark,
                calm: false,
                flat: false,
                material: false,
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
                on_accent: on_color(accent),
                scrim: Color::BLACK.alpha(0.35),
            }
        }
    }

    /// The flat Calm system (CALMDESIGN.md): warm neutrals, one sage
    /// accent, hairline separators, no glass. Colors are the document's
    /// tokens, not user accent presets.
    pub fn calm(dark: bool) -> Self {
        if dark {
            Self {
                dark,
                calm: true,
                flat: true,
                material: false,
                accent: Color::hex(0x7B_A896),
                accent_soft: Color::hex(0x1F_2E28),
                text_primary: Color::hex(0xEC_EAE4),
                text_secondary: Color::hex(0xA8_B0AA),
                text_tertiary: Color::hex(0x8C_948E),
                separator: Color::hex(0x2A_302C),
                hover: Color::hex(0x23_2825),
                pressed: Color::hex(0x2A_302C),
                surface: Color::hex(0x14_1715),
                surface_raised: Color::hex(0x1B_1F1D),
                danger: Color::hex(0xE3_948D),
                success: Color::hex(0x7E_C4A2),
                on_accent: Color::hex(0x11_1614),
                scrim: Color::BLACK.alpha(0.45),
            }
        } else {
            Self {
                dark,
                calm: true,
                flat: true,
                material: false,
                accent: Color::hex(0x3D_6B5E),
                accent_soft: Color::hex(0xE7_EFEA),
                text_primary: Color::hex(0x1F_2421),
                text_secondary: Color::hex(0x59_615C),
                text_tertiary: Color::hex(0x63_6A65),
                separator: Color::hex(0xE3_E0D8),
                hover: Color::hex(0xF0_EEE9),
                pressed: Color::hex(0xE7_E4DD),
                surface: Color::hex(0xF8_F7F4),
                surface_raised: Color::hex(0xFF_FFFF),
                danger: Color::hex(0x9E_3B33),
                success: Color::hex(0x2F_6B4F),
                on_accent: Color::WHITE,
                scrim: Color::BLACK.alpha(0.32),
            }
        }
    }

    /// Material 3 (Material You) scheme from the accent as the seed,
    /// following EchoMusic's implementation: OKLCH tonal palettes with
    /// the standard M3 role tones (primary 40/80, surfaces 98/6,
    /// containers, outline roles). Flat tonal surfaces, state-layer
    /// hovers, and a primary accent derived from the seed rather than
    /// the raw accent.
    pub fn material3(dark: bool, seed: Color) -> Self {
        let s = m3_scheme(seed, dark);
        Self {
            dark,
            calm: false,
            flat: true,
            material: true,
            accent: s.primary,
            // Selection tints paint over row content (the sliding nav
            // highlight draws after its rows), so - like the glass
            // palette's 18% accent - they must stay translucent.
            accent_soft: s.primary_container.alpha(0.60),
            text_primary: s.on_surface,
            text_secondary: s.on_surface_variant,
            text_tertiary: s.outline,
            separator: s.outline_variant,
            // M3 state layers: the "on surface" color at 8% / 12%.
            hover: s.on_surface.alpha(if dark { 0.10 } else { 0.08 }),
            pressed: s.on_surface.alpha(if dark { 0.14 } else { 0.12 }),
            surface: s.surface,
            surface_raised: s.surface_container_high,
            danger: s.error,
            success: if dark {
                rgb(0x6D, 0xD5, 0x8F)
            } else {
                rgb(0x1E, 0x7D, 0x4A)
            },
            on_accent: s.on_primary,
            scrim: Color::BLACK.alpha(0.32),
        }
    }
}

// ---- Material 3 tonal scheme (OKLCH, Echo-style) ----
// Computed in f64: the OKLab matrices are standard double-precision
// constants, and f32 literals cannot represent them exactly.

fn srgb_to_linear(v: f64) -> f64 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(v: f64) -> f64 {
    if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// sRGB color -> OKLab (l, a, b).
fn color_to_oklab(c: Color) -> (f64, f64, f64) {
    let [r, g, b, _] = c.to_array();
    let r = srgb_to_linear(r as f64);
    let g = srgb_to_linear(g as f64);
    let b = srgb_to_linear(b as f64);
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    (
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    )
}

/// OKLab -> linear sRGB.
fn oklab_to_linear(l: f64, a: f64, b: f64) -> (f64, f64, f64) {
    let lc = l + 0.3963377774 * a + 0.2158037573 * b;
    let mc = l - 0.1055613458 * a - 0.0638541728 * b;
    let sc = l - 0.0894841775 * a - 1.2914855480 * b;
    let (lc, mc, sc) = (lc * lc * lc, mc * mc * mc, sc * sc * sc);
    (
        4.0767416621 * lc - 3.3077115913 * mc + 0.2309699292 * sc,
        -1.2684380046 * lc + 2.6097574011 * mc - 0.3413193965 * sc,
        -0.0041960863 * lc - 0.7034186147 * mc + 1.7076147010 * sc,
    )
}

fn in_gamut(r: f64, g: f64, b: f64) -> bool {
    const EPS: f64 = 1e-4;
    let ok = |v: f64| (-EPS..=1.0 + EPS).contains(&v);
    ok(r) && ok(g) && ok(b)
}

/// OKLCH -> sRGB, reducing chroma by bisection until the color is in
/// gamut (the standard approach; hue and lightness are preserved).
fn oklch_to_color(l: f64, c: f64, h: f64) -> Color {
    if l <= 0.0 {
        return Color::BLACK;
    }
    if l >= 1.0 {
        return Color::WHITE;
    }
    let rad = h.to_radians();
    let (cos, sin) = (rad.cos(), rad.sin());
    let (mut r, mut g, mut b) = oklab_to_linear(l, c * cos, c * sin);
    if !in_gamut(r, g, b) {
        let (mut lo, mut hi) = (0.0f64, c);
        for _ in 0..22 {
            let mid = (lo + hi) / 2.0;
            let (mr, mg, mb) = oklab_to_linear(l, mid * cos, mid * sin);
            if in_gamut(mr, mg, mb) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let (rr, gg, bb) = oklab_to_linear(l, lo * cos, lo * sin);
        r = rr;
        g = gg;
        b = bb;
    }
    let to8 = |v: f64| (linear_to_srgb(v.clamp(0.0, 1.0)).clamp(0.0, 1.0) * 255.0).round() as u8;
    rgb(to8(r), to8(g), to8(b))
}

/// M3 tone (0-100, L*) -> OKLab lightness.
fn tone_to_lightness(t: f32) -> f64 {
    let t = t.clamp(0.0, 100.0) as f64;
    let y = if t > 8.0 {
        let v = (t + 16.0) / 116.0;
        v * v * v
    } else {
        t / 903.2963
    };
    y.cbrt()
}

/// One tonal palette (hue + chroma) sampled at Material tones.
#[derive(Clone, Copy)]
struct TonalPalette {
    hue: f32,
    chroma: f32,
}

impl TonalPalette {
    fn tone(self, t: f32) -> Color {
        oklch_to_color(tone_to_lightness(t), self.chroma as f64, self.hue as f64)
    }
}

/// The M3 roles oopylo paints with.
struct M3Scheme {
    primary: Color,
    on_primary: Color,
    primary_container: Color,
    surface: Color,
    surface_container_high: Color,
    on_surface: Color,
    on_surface_variant: Color,
    outline: Color,
    outline_variant: Color,
    error: Color,
}

/// Tonal-spot scheme (M3's baseline style; Echo's default recipe).
fn m3_scheme(seed: Color, dark: bool) -> M3Scheme {
    let (_, a, b) = color_to_oklab(seed);
    let hue = (b.atan2(a).to_degrees() + 360.0) % 360.0;
    let primary = TonalPalette {
        hue: hue as f32,
        chroma: 0.125,
    };
    let neutral = TonalPalette {
        hue: hue as f32,
        chroma: 0.008,
    };
    let neutral_variant = TonalPalette {
        hue: hue as f32,
        chroma: 0.017,
    };
    let error = TonalPalette {
        hue: 29.0,
        chroma: 0.19,
    };
    let pick = |light: f32, dark_t: f32| if dark { dark_t } else { light };
    M3Scheme {
        primary: primary.tone(pick(40.0, 80.0)),
        on_primary: primary.tone(pick(100.0, 20.0)),
        primary_container: primary.tone(pick(90.0, 30.0)),
        surface: neutral.tone(pick(98.0, 6.0)),
        surface_container_high: neutral.tone(pick(92.0, 17.0)),
        on_surface: neutral.tone(pick(10.0, 90.0)),
        on_surface_variant: neutral_variant.tone(pick(30.0, 80.0)),
        outline: neutral_variant.tone(pick(50.0, 60.0)),
        outline_variant: neutral_variant.tone(pick(80.0, 30.0)),
        error: error.tone(pick(40.0, 80.0)),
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
    let seed = accent_color(a, adaptive);
    // Styles that replace the accent presets with their own palette
    // (Calm: fixed sage; Material 3: tonal primary from the seed).
    let style_pal = match a.style {
        UiStyle::Calm => Some(Palette::calm(dark)),
        UiStyle::Material3 => Some(Palette::material3(dark, seed)),
        UiStyle::LiquidGlass => None,
    };
    let accent = style_pal.map(|p| p.accent).unwrap_or(seed);
    ctx.theme.dark = dark;
    ctx.theme.accent = accent;
    set_accent(accent);
    ctx.theme.reduce_motion = a.reduce_motion;
    // Flat styles are glassless by definition (Calm per CALMDESIGN,
    // Material 3 per its tonal-surface system).
    let flat_style = a.style.is_flat();
    ctx.theme.reduce_transparency = a.reduce_transparency || flat_style;
    // Every framework material flattens too (menus, tooltips, toasts,
    // sliders, panels). Switching back restores the Liquid Glass presets.
    if let Some(sp) = style_pal.filter(|_| flat_style) {
        let flat = flat_material(sp.surface_raised);
        ctx.theme.regular = flat;
        ctx.theme.clear = flat;
        ctx.theme.thick = flat;
        ctx.theme.lens = flat;
        ctx.theme.blob = flat;
        ctx.theme.blob_labels = flat;
    } else {
        let d = rust_glass::Theme::default();
        ctx.theme.regular = d.regular;
        ctx.theme.clear = d.clear;
        ctx.theme.thick = d.thick;
        ctx.theme.lens = d.lens;
        ctx.theme.blob = d.blob;
        ctx.theme.blob_labels = d.blob_labels;
    }
    let scale = a.ui_scale as f32 / 100.0;
    ctx.theme.title_size = TYPE_28 * scale;
    ctx.theme.body_size = TYPE_13 * scale;
    ctx.theme.caption_size = TYPE_11 * scale;
    set_metrics(Metrics::from(a, scale));
}

/// The palette for the current frame.
pub fn palette(a: &Appearance, os_dark: bool, adaptive: Option<(u8, u8, u8)>) -> Palette {
    let dark = is_dark(a.theme, os_dark);
    match a.style {
        UiStyle::Calm => Palette::calm(dark),
        UiStyle::Material3 => Palette::material3(dark, accent_color(a, adaptive)),
        UiStyle::LiquidGlass => Palette::new(dark, accent_color(a, adaptive)),
    }
}

/// Panel material for a style: the glass preset, or a flat opaque sheet in
/// Calm (no blur, refraction, rim or shadow; just the surface color).
pub fn panel_material(style: UiStyle, pal: &Palette) -> Material {
    match style {
        UiStyle::LiquidGlass => Material::THICK,
        UiStyle::Calm | UiStyle::Material3 => flat_material(pal.surface_raised),
    }
}

/// An optically flat, opaque material: only the tint remains.
fn flat_material(tint: Color) -> Material {
    let mut m = Material::REGULAR;
    m.refraction = 0.0;
    m.depth = 0.0;
    m.outer_refraction = 0.0;
    m.outer_depth = 0.0;
    m.pinch = 0.0;
    m.pinch_width = 0.0;
    m.sideways = 0.0;
    m.dispersion = 0.0;
    m.corner_dispersion = 0.0;
    m.blur = 0.0;
    m.magnify = 1.0;
    m.rim = 0.0;
    m.rim_width = 0.0;
    m.rim_base = 0.0;
    m.dark_edge = 0.0;
    m.light_spill = 0.0;
    m.inner_glow = 0.0;
    m.inner_shadow = 0.0;
    m.shadow = 0.0;
    m.shadow_radius = 0.0;
    m.shadow_y = 0.0;
    m.shadow_tint = 0.0;
    m.tint = Some(tint);
    m.tint_follow = 0.0;
    m.glass_tint_response = 0.0;
    m.liquidity = 0.0;
    m
}

/// App background for the current theme.
pub fn backdrop(p: &Palette) -> (Color, Color) {
    if p.calm {
        // Flat warm canvas: only a whisper of vertical shift.
        return if p.dark {
            (Color::hex(0x15_1816), Color::hex(0x12_1413))
        } else {
            (Color::hex(0xF9_F8F5), Color::hex(0xF3_F1EC))
        };
    }
    if p.flat {
        // Material 3: the canvas is the surface role itself, flat.
        return (p.surface, p.surface);
    }
    if p.dark {
        (Color::gray(0.12), Color::gray(0.06))
    } else {
        // Bright and nearly flat: the old 0.97->0.89 ramp read as a dark
        // cast over the content next to the bright sidebar.
        (Color::gray(0.97), Color::gray(0.935))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{AccentPreset, Appearance};

    fn accents() -> Vec<Color> {
        [
            AccentPreset::Red,
            AccentPreset::Orange,
            AccentPreset::Yellow,
            AccentPreset::Green,
            AccentPreset::Blue,
            AccentPreset::Purple,
            AccentPreset::Pink,
            AccentPreset::Custom,
        ]
        .iter()
        .map(|p| {
            let a = Appearance {
                accent: *p,
                ..Default::default()
            };
            let (r, g, b) = a.accent_rgb();
            rgb(r, g, b)
        })
        .collect()
    }

    /// Measured WCAG contrast (DEC-0007 asked for numbers, not eyeballing).
    /// Thresholds: primary text AAA (7:1), secondary AA (4.5:1), tertiary and
    /// accent/semantic colors the non-text/large-text floor (3:1), and
    /// on_accent AA against its accent fill.
    #[test]
    fn contrast_meets_wcag() {
        fn check(p: &Palette) {
            for bg in [p.surface, p.surface_raised] {
                for (name, fg, min) in [
                    ("text_primary", p.text_primary, 7.0),
                    ("text_secondary", p.text_secondary, 4.5),
                    ("text_tertiary", p.text_tertiary, 3.0),
                    ("accent", p.accent, 3.0),
                    ("danger", p.danger, 3.0),
                    ("success", p.success, 3.0),
                ] {
                    let r = contrast_ratio(fg, bg);
                    assert!(
                        r >= min,
                        "{name} on {} (dark={}) = {r:.2} < {min}",
                        bg.to_hex(),
                        p.dark
                    );
                }
            }
            let r = contrast_ratio(p.on_accent, p.accent);
            assert!(
                r >= 4.5,
                "on_accent on accent {:?} = {r:.2} < 4.5",
                p.accent
            );
        }
        for dark in [false, true] {
            for accent in accents() {
                check(&Palette::new(dark, accent));
                // Material 3 derives its roles from the accent as a seed;
                // every seed must still meet the same floors.
                check(&Palette::material3(dark, accent));
            }
            // Calm has its own fixed palette; it must meet the same floors.
            check(&Palette::calm(dark));
        }
    }
}
