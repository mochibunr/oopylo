//! Material-style seek bars for every seek surface in the app.
//!
//! One renderer (`seek_line`) behind five track styles (Classic, M3,
//! M3 Wavy, M3 Expressive, M3 Dotted) and three thumb shapes, driven
//! entirely by `settings::SeekBarSettings`. rust-glass `Painter` has
//! no polyline/path primitive, so waves are sampled short `line()`
//! segments (round ends make the joints invisible at a 3-6pt step).
//! Pure geometry helpers at the bottom are unit-tested invariants.

use std::time::Duration;

use rust_glass::paint::Painter;
use rust_glass::prelude::*;

use crate::settings::{SeekBarSettings, SeekBarStyle, SeekThumbStyle};
use crate::theme::{self, Palette};
use crate::track::format_time;
use crate::transport::Transport;
use crate::OopyloApp;

/// Result of one seek-bar interaction.
#[derive(Clone, Copy, Debug, Default)]
pub struct SeekOutcome {
    /// The pointer is holding the line this frame.
    pub dragging: bool,
    /// A live position while dragging (apply throttled seeks).
    pub live: Option<f32>,
    /// The final position when the pointer is released.
    pub released: Option<f32>,
}

/// Per-frame draw context for one seek surface. `settings` is owned
/// (it is `Copy`) so call sites can build the context inside `Ui`
/// closures that also borrow the app mutably for the value.
#[derive(Clone, Copy)]
pub(crate) struct SeekDrawCtx {
    /// Strictly `Transport::Playing` (Buffering counts as buffering).
    pub playing: bool,
    /// `Transport::Buffering | Reconnecting` (Loading excluded).
    pub buffering: bool,
    pub settings: SeekBarSettings,
    pub calm: bool,
    pub reduce_motion: bool,
}

impl OopyloApp {
    /// Seek draw context from current transport + settings. `calm`
    /// comes from the caller's palette (already style-adjusted).
    pub(crate) fn seek_ctx(&self, calm: bool) -> SeekDrawCtx {
        let st = self.transport.state;
        SeekDrawCtx {
            playing: st == Transport::Playing,
            buffering: matches!(st, Transport::Buffering | Transport::Reconnecting),
            settings: self.settings.appearance.seek_bar,
            calm,
            reduce_motion: self.settings.appearance.reduce_motion,
        }
    }
}

/// Accumulated wave phase for one seek instance (stored per widget id
/// via `ctx.get/set` so speed changes never jump the wave).
#[derive(Clone, Copy, Default)]
struct WaveState {
    phase: f64,
    last_t: f64,
}

/// Gap between track ends and the thumb: M3-family styles only.
pub(crate) fn effective_gap(s: &SeekBarSettings) -> f32 {
    if s.uses_gap() {
        s.thumb_gap
    } else {
        0.0
    }
}

/// Wave amplitude after Calm softening, narrow-width scaling, and the
/// hard strip-height clamp: the wave plus track stroke can never
/// exceed `height - 2`.
pub(crate) fn effective_amplitude(
    s: &SeekBarSettings,
    calm: bool,
    height: f32,
    thickness: f32,
    width: f32,
) -> f32 {
    let mut amp = s.amplitude * if calm { 0.65 } else { 1.0 };
    // Narrow surfaces (the 44pt rail) get a proportionally gentler
    // wave so it stays a ripple instead of spikes.
    amp *= (width / 120.0).clamp(0.35, 1.0);
    let max_amp = ((height - thickness - 2.0) / 2.0).max(0.0);
    amp.min(max_amp)
}

/// Wavelength after the narrow-width floor (below 80pt wide the wave
/// stretches so at least ~half a period fits legibly).
pub(crate) fn effective_wavelength(s: &SeekBarSettings, width: f32) -> f32 {
    if width < 80.0 {
        s.wavelength.max(width / 2.0).max(18.0)
    } else {
        s.wavelength
    }
}

/// Visible active/inactive x-ranges (strip-local) around the thumb at
/// `frac`, with `gap` clear on both sides. Ranges never invert and
/// never leave `[0, width]`; an empty side is `None`.
/// One visible track side as a strip-local x-range.
type SegRange = Option<(f32, f32)>;

pub(crate) fn track_segments(
    width: f32,
    frac: f32,
    gap: f32,
    thumb_half: f32,
) -> (SegRange, SegRange) {
    let cx = width * frac.clamp(0.0, 1.0);
    let active_end = (cx - thumb_half - gap).max(0.0);
    let inactive_start = (cx + thumb_half + gap).min(width);
    let active = if active_end > 0.5 {
        Some((0.0, active_end))
    } else {
        None
    };
    let inactive = if width - inactive_start > 0.5 {
        Some((inactive_start, width))
    } else {
        None
    };
    (active, inactive)
}

/// Stop-dot center (strip-local) at the inactive track's end, or
/// `None` when the remaining track is too short to hold it clear of
/// the thumb gap.
pub(crate) fn stop_dot_x(inactive: (f32, f32), dot_r: f32) -> Option<f32> {
    let (start, end) = inactive;
    let cx = end - dot_r - 1.0;
    if cx - dot_r > start + dot_r {
        Some(cx)
    } else {
        None
    }
}

/// Wave envelope: 1 across the track, smoothly tapering to 0 over the
/// last 8pt before the active track ends at the thumb gap, so the
/// wave lands flat instead of jabbing into the handle.
fn wave_envelope(x: f32, active_end: f32) -> f32 {
    let t = ((active_end - x) / 8.0).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Thumb half-extents at the current grow amount. Pill thins and
/// tallens as it grows (the M3 Expressive handle spring); the circle
/// radius follows the original oopylo look.
fn thumb_half_extents(s: &SeekBarSettings, grow: f32, height: f32) -> (f32, f32) {
    match s.thumb {
        SeekThumbStyle::Pill => {
            let half_w = (4.0 * (1.0 - 0.3 * grow)).max(2.0) / 2.0;
            let half_h = ((16.0 * (1.0 + 0.2 * grow)) / 2.0).min((height - 2.0).max(2.0) / 2.0);
            (half_w, half_h)
        }
        SeekThumbStyle::Circle | SeekThumbStyle::Hidden => {
            let r = 3.5 + 2.5 * grow;
            (r, r)
        }
    }
}

/// Paint the played wave as sampled round-ended segments.
#[allow(clippy::too_many_arguments)]
fn paint_wave(
    p: &mut Painter,
    x0: f32,
    x1: f32,
    cy: f32,
    amp: f32,
    wavelength: f32,
    phase: f64,
    thickness: f32,
    color: Color,
) {
    if amp < 0.05 || x1 - x0 < 1.0 {
        p.line(vec2(x0, cy), vec2(x1, cy), thickness, color);
        return;
    }
    let step = (wavelength / 8.0).clamp(3.0, 6.0);
    let tau = std::f32::consts::TAU;
    let mut prev: Option<Vec2> = None;
    let mut x = x0;
    loop {
        let xe = x.min(x1);
        let env = wave_envelope(xe, x1);
        let y = cy + amp * env * (phase as f32 + (xe - x0) / wavelength * tau).sin();
        let cur = vec2(xe, y);
        if let Some(pr) = prev {
            p.line(pr, cur, thickness, color);
        }
        prev = Some(cur);
        if xe >= x1 {
            break;
        }
        x += step;
    }
}

/// Traveling buffering shimmer over the inactive segment: three
/// nested soft fills (a hard-edged gradient cannot fade both sides).
fn paint_shimmer(
    p: &mut Painter,
    x0: f32,
    x1: f32,
    cy: f32,
    thickness: f32,
    time: f64,
    color: Color,
) {
    let len = x1 - x0;
    if len < 96.0 {
        return;
    }
    let travel = len + 96.0;
    let cx = x0 - 48.0 + ((time * 46.0).rem_euclid(travel as f64)) as f32;
    for (w, a) in [(88.0, 0.08), (52.0, 0.16), (26.0, 0.24)] {
        let sx = (cx - w / 2.0).max(x0);
        let ex = (cx + w / 2.0).min(x1);
        if ex > sx {
            p.fill(
                rect(sx, cy - thickness / 2.0, ex - sx, thickness),
                Corner::Radius(thickness / 2.0),
                color.alpha(a),
            );
        }
    }
}

/// Material seek bar: drag strip `height` tall, track drawn per
/// `draw.settings`, hover time preview beside the strip (above it
/// normally, below when `tooltip_below` — the floating player's strip
/// hugs the panel's top edge). Updates `value` live while held.
#[allow(clippy::too_many_arguments)]
pub(crate) fn seek_line(
    ui: &mut Ui,
    pal: &Palette,
    value: &mut f32,
    max: f32,
    width: f32,
    height: f32,
    tooltip_below: bool,
    draw: &SeekDrawCtx,
) -> SeekOutcome {
    let s = &draw.settings;
    let resp = ui.allocate_response(vec2(width, height), Sense::Drag);
    let r = resp.rect;
    let mut frac = if max > 0.0 {
        (*value / max).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut out = SeekOutcome {
        dragging: resp.held,
        ..Default::default()
    };
    if let Some(p) = resp.pointer {
        let f = ((p.x - r.min.x) / r.width().max(1.0)).clamp(0.0, 1.0);
        if resp.held || resp.pressed {
            frac = f;
            *value = f * max;
            if resp.held {
                out.live = Some(*value);
            }
        }
        if resp.released {
            *value = f * max;
            frac = f;
            out.released = Some(*value);
        }
    }
    let hovered = resp.hovered();
    let grow = ui.ctx.animate(
        resp.id.with("grow"),
        if hovered || resp.held { 1.0 } else { 0.0 },
        rust_glass::animation::Tuning::SNAP,
    );

    // Wave amplitude target: flat styles never wave; wavy styles wave
    // while playing/buffering and flatten on pause/drag per settings.
    let active_thickness = s.thickness
        + if s.style == SeekBarStyle::M3Expressive {
            1.0
        } else {
            0.0
        };
    let amp_target = if !s.is_wavy()
        || (resp.held && s.flatten_while_dragging)
        || (!draw.playing && !draw.buffering && s.flatten_when_paused)
    {
        0.0
    } else {
        effective_amplitude(s, draw.calm, height, active_thickness, width)
    };
    let amp_eff = if draw.reduce_motion {
        amp_target
    } else {
        ui.ctx
            .animate(resp.id.with("amp-eff"), amp_target, crate::anim::FAST)
    };
    // Wave phase accumulates only while advancing; paused/reduced
    // frames freeze it (the amplitude spring hides it when flat).
    let wavelength = effective_wavelength(s, width);
    let mut waved: WaveState = ui.ctx.get(resp.id.with("wave-state"));
    let now = ui.ctx.time;
    if s.is_wavy() {
        let dt = (now - waved.last_t).clamp(0.0, 0.1);
        let advancing = !draw.reduce_motion
            && s.speed > 0.0
            && (draw.playing || draw.buffering)
            && !(resp.held && s.flatten_while_dragging);
        if advancing {
            let tau = std::f64::consts::TAU;
            waved.phase = (waved.phase + dt * s.speed as f64 * tau) % tau;
        }
        waved.last_t = now;
        ui.ctx.set(resp.id.with("wave-state"), waved);
    }

    // Hover preview: the time under the pointer (layout before painting).
    let hover_frac = resp
        .pointer
        .map(|p| ((p.x - r.min.x) / r.width().max(1.0)).clamp(0.0, 1.0));
    let hover_label = match (hovered, hover_frac) {
        (true, Some(f)) => Some((
            f,
            ui.layout_text(
                &format_time((f * max) as u32),
                &TextStyle::new(theme::TYPE_11),
            ),
        )),
        _ => None,
    };

    let mut p = ui.painter();
    let cy = r.center().y;
    let accent = crate::theme::accent();
    // Remaining-track tone: `separator` is a hairline (8% white) and read
    // as "no track at all" on dark; Material's inactive track is clearly
    // visible without competing with the accent.
    let inactive_col = pal.text_tertiary.alpha(0.4);
    let gap = effective_gap(s);
    let (thumb_half_w, thumb_half_h) = thumb_half_extents(s, grow, height);
    let (active, inactive) = track_segments(width, frac, gap, thumb_half_w);
    let to_abs = |lx: f32| r.min.x + lx;

    // Inactive track (under everything else).
    if let Some((ix0, ix1)) = inactive {
        if s.style == SeekBarStyle::M3Dotted {
            let spacing = (wavelength * 0.45).clamp(8.0, 16.0);
            let dot_r = (s.thickness / 2.0).max(1.5);
            let mut x = ix0 + dot_r;
            while x <= ix1 - dot_r + 0.01 {
                p.fill(
                    rect(to_abs(x - dot_r), cy - dot_r, dot_r * 2.0, dot_r * 2.0),
                    Corner::Circular(dot_r),
                    inactive_col,
                );
                x += spacing;
            }
        } else {
            p.fill(
                rect(to_abs(ix0), cy - s.thickness / 2.0, ix1 - ix0, s.thickness),
                Corner::Radius(s.thickness / 2.0),
                inactive_col,
            );
        }
    }
    // Active track.
    if let Some((ax0, ax1)) = active {
        if s.is_wavy() {
            paint_wave(
                &mut p,
                to_abs(ax0),
                to_abs(ax1),
                cy,
                amp_eff,
                wavelength,
                waved.phase,
                active_thickness,
                accent,
            );
        } else {
            p.fill(
                rect(
                    to_abs(ax0),
                    cy - active_thickness / 2.0,
                    ax1 - ax0,
                    active_thickness,
                ),
                Corner::Radius(active_thickness / 2.0),
                accent,
            );
        }
    }
    // Trailing stop dot (M3 family flat styles with the setting on).
    if s.stop_dot && matches!(s.style, SeekBarStyle::M3 | SeekBarStyle::M3Expressive) {
        if let Some((ix0, ix1)) = inactive {
            let dot_r = (s.thickness * 0.7).max(1.5);
            if let Some(dx) = stop_dot_x((ix0, ix1), dot_r) {
                p.fill(
                    rect(to_abs(dx - dot_r), cy - dot_r, dot_r * 2.0, dot_r * 2.0),
                    Corner::Circular(dot_r),
                    pal.text_tertiary,
                );
            }
        }
    }
    // Buffering shimmer over the remaining track.
    if draw.buffering && s.buffering_animation && !draw.reduce_motion {
        if let Some((ix0, ix1)) = inactive {
            paint_shimmer(
                &mut p,
                to_abs(ix0),
                to_abs(ix1),
                cy,
                s.thickness,
                now,
                accent,
            );
        }
    }
    // Thumb.
    let cx = to_abs(width * frac);
    match s.thumb {
        SeekThumbStyle::Pill => {
            p.fill(
                rect(
                    cx - thumb_half_w,
                    cy - thumb_half_h,
                    thumb_half_w * 2.0,
                    thumb_half_h * 2.0,
                ),
                Corner::Radius(thumb_half_w),
                accent,
            );
        }
        SeekThumbStyle::Circle => {
            p.fill(
                rect(
                    cx - thumb_half_w,
                    cy - thumb_half_h,
                    thumb_half_w * 2.0,
                    thumb_half_h * 2.0,
                ),
                Corner::Circular(thumb_half_w),
                accent,
            );
        }
        SeekThumbStyle::Hidden => {
            if grow > 0.02 {
                p.fill(
                    rect(
                        cx - thumb_half_w,
                        cy - thumb_half_h,
                        thumb_half_w * 2.0,
                        thumb_half_h * 2.0,
                    ),
                    Corner::Circular(thumb_half_w),
                    accent.alpha(grow),
                );
            }
        }
    }

    if let Some((f, layout)) = hover_label {
        let x =
            (r.min.x + r.width() * f - layout.size.x / 2.0).clamp(r.min.x, r.max.x - layout.size.x);
        // Floats beside the drag strip (2pt gap) instead of covering
        // the track and thumb it describes.
        let label_y = if tooltip_below {
            r.max.y + 2.0
        } else {
            r.min.y - 18.0
        };
        let label_rect = rect(x - 4.0, label_y, layout.size.x + 8.0, 16.0);
        // Inverted tooltip: primary text color as the bubble, surface as
        // the label — readable on both themes without literal black/white.
        p.fill(label_rect, Corner::Radius(4.0), pal.text_primary);
        p.text(
            vec2(x, label_rect.center().y - layout.size.y / 2.0),
            &layout,
            pal.surface,
        );
        p.fill(
            rect(r.min.x + r.width() * f, r.min.y, 1.0, r.height()),
            Corner::Radius(0.0),
            pal.text_primary.alpha(0.25),
        );
    }

    // Repaint discipline: only an actually-animating wave or the
    // buffering shimmer requests the next frame; flat/paused styles
    // never spin the loop (springs schedule their own frames).
    let animating = !draw.reduce_motion
        && ((s.is_wavy() && (draw.playing || draw.buffering) && s.speed > 0.0)
            || (draw.buffering && s.buffering_animation));
    if animating {
        ui.ctx.request_repaint_after(Duration::from_millis(16));
    }
    out
}

#[cfg(test)]
mod geometry_tests {
    use super::*;

    #[test]
    fn segments_never_invert_or_overlap_gap() {
        for frac in [0.0f32, 0.01, 0.5, 0.99, 1.0] {
            let (active, inactive) = track_segments(200.0, frac, 4.0, 2.0);
            let cx = 200.0 * frac;
            if let Some((a0, a1)) = active {
                assert!(
                    a0 >= 0.0 && a1 <= cx - 6.0 + 0.01 && a1 > a0,
                    "frac {frac}: active {a0}..{a1}"
                );
            }
            if let Some((i0, i1)) = inactive {
                assert!(
                    i0 >= cx + 6.0 - 0.01 && i1 <= 200.0 && i1 > i0,
                    "frac {frac}: inactive {i0}..{i1}"
                );
            }
        }
        // Ends: the empty side vanishes instead of going negative.
        assert_eq!(track_segments(200.0, 0.0, 4.0, 2.0).0, None);
        assert_eq!(track_segments(200.0, 1.0, 4.0, 2.0).1, None);
    }

    #[test]
    fn amplitude_never_overflows_strip() {
        let s = SeekBarSettings {
            amplitude: 6.0,
            ..Default::default()
        };
        for height in [14.0f32, 16.0, 22.0] {
            for thickness in [2.0f32, 5.0] {
                for calm in [false, true] {
                    let amp = effective_amplitude(&s, calm, height, thickness, 400.0);
                    assert!(
                        amp * 2.0 + thickness <= height - 2.0 + 0.01,
                        "h={height} th={thickness} calm={calm}: amp {amp} overflows"
                    );
                }
            }
        }
        // Calm softens by the documented factor when unclamped.
        let roomy = effective_amplitude(&s, false, 40.0, 2.0, 400.0);
        let calm = effective_amplitude(&s, true, 40.0, 2.0, 400.0);
        assert!((calm - roomy * 0.65).abs() < 0.01, "{calm} vs {roomy}");
    }

    #[test]
    fn narrow_rail_clamps_wave() {
        let s = SeekBarSettings::default();
        let wide = effective_amplitude(&s, false, 22.0, 3.0, 400.0);
        let rail = effective_amplitude(&s, false, 22.0, 3.0, 44.0);
        assert!(
            rail < wide,
            "rail amp {rail} should be gentler than wide {wide}"
        );
        let spiky = SeekBarSettings {
            wavelength: 16.0,
            ..Default::default()
        };
        assert!(
            effective_wavelength(&spiky, 44.0) >= 22.0,
            "rail wavelength floors at width/2"
        );
        assert_eq!(effective_wavelength(&spiky, 400.0), 16.0);
    }

    #[test]
    fn stop_dot_needs_room() {
        assert!(stop_dot_x((100.0, 200.0), 2.1).is_some());
        assert_eq!(stop_dot_x((196.0, 200.0), 2.1), None);
        assert_eq!(stop_dot_x((0.0, 6.0), 2.1), None);
    }

    #[test]
    fn envelope_tapers_at_thumb() {
        assert_eq!(wave_envelope(100.0, 100.0), 0.0);
        assert_eq!(wave_envelope(92.0, 100.0), 1.0);
        assert_eq!(wave_envelope(0.0, 100.0), 1.0);
        let mid = wave_envelope(96.0, 100.0);
        assert!(mid > 0.4 && mid < 0.6, "smoothstep midpoint {mid}");
    }
}
