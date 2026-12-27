//! Lyric visuals shared by the lyrics page and the settings preview, plus
//! offline romanization.

use std::rc::Rc;

use rust_glass::paint::Painter;
use rust_glass::prelude::*;
use rust_glass::text::TextLayout;

use crate::settings::{LyricsSettings, LyricsWeight};

pub fn weight(w: LyricsWeight) -> Weight {
    match w {
        LyricsWeight::Regular => Weight::Regular,
        LyricsWeight::Medium => Weight::Medium,
        LyricsWeight::Bold => Weight::Bold,
    }
}

/// Gaussian radius for a line `depth` lines from the active one. It grows
/// smoothly and levels off, so one line ahead stays readable.
pub fn blur_radius(strength: f32, depth: f32) -> f32 {
    if depth < 0.05 {
        return 0.0;
    }
    strength * (depth / 3.5).min(1.0).powf(0.85)
}

/// Text blurred by itself: a Gaussian-weighted spiral of faint copies. Unlike
/// a backdrop filter it has no rectangle, so no seams and nothing cut off.
pub fn soft_text(p: &mut Painter, pos: Vec2, layout: &Rc<TextLayout>, color: Color, radius: f32) {
    const MAX_TAPS: usize = 48;
    if radius < 0.5 {
        p.text(pos, layout, color);
        return;
    }
    let taps = ((radius * radius * 1.2) as usize).clamp(14, MAX_TAPS);
    let spread = |i: usize| ((i as f32 + 0.5) / taps as f32).sqrt();
    let weight = |i: usize| (-2.2 * spread(i) * spread(i)).exp();
    let sum: f32 = (0..taps).map(weight).sum();
    // Stacked copies combine as 1 - product(1 - a), so weight the logarithm.
    let total = -(1.0 - color.a.min(0.98)).ln();
    for i in 0..taps {
        let angle = i as f32 * 2.399_963;
        let offset = vec2(angle.cos(), angle.sin()) * (spread(i) * radius);
        let alpha = 1.0 - (-total * weight(i) / sum).exp();
        p.text(pos + offset, layout, color.alpha(alpha));
    }
}

/// Muted palette used until the cover has loaded.
pub const DEFAULT_ART: [(f32, f32, f32); 4] = [
    (0.42, 0.36, 0.33),
    (0.27, 0.30, 0.36),
    (0.33, 0.25, 0.28),
    (0.16, 0.16, 0.18),
];

/// One colour per cover quadrant, with saturation lifted so averaging does
/// not turn everything grey.
pub fn art_colors(width: u32, height: u32, rgba: &[u8]) -> [(f32, f32, f32); 4] {
    let (w, h) = (width as usize, height as usize);
    let mut out = DEFAULT_ART;
    if w < 2 || h < 2 || rgba.len() < w * h * 4 {
        return out;
    }
    for (q, slot) in out.iter_mut().enumerate() {
        let (x0, y0) = ((q % 2) * w / 2, (q / 2) * h / 2);
        let (mut r, mut g, mut b, mut n) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for y in (y0..y0 + h / 2).step_by((h / 32).max(1)) {
            for x in (x0..x0 + w / 2).step_by((w / 32).max(1)) {
                let p = &rgba[(y * w + x) * 4..];
                r += p[0] as f32 / 255.0;
                g += p[1] as f32 / 255.0;
                b += p[2] as f32 / 255.0;
                n += 1.0;
            }
        }
        if n > 0.0 {
            let (r, g, b) = (r / n, g / n, b / n);
            let mean = (r + g + b) / 3.0;
            let lift = |c: f32| (mean + (c - mean) * 1.5).clamp(0.05, 0.8);
            *slot = (lift(r), lift(g), lift(b));
        }
    }
    out
}

/// Slowly drifting colour washes over a dark base, then a scrim for
/// contrast. `time` is in seconds.
pub fn draw_ambient(
    p: &mut Painter,
    area: Rect,
    colors: &[(f32, f32, f32); 4],
    time: f64,
    dim: f32,
) {
    let (r, g, b) = colors[3];
    let old_clip = p.clip;
    p.clip = Rect {
        min: area.min.max(old_clip.min),
        max: area.max.min(old_clip.max),
    };
    p.fill(
        area,
        Corner::Radius(0.0),
        Color::rgb(r * 0.55, g * 0.55, b * 0.55),
    );
    let span = area.width().max(area.height());
    let t = time as f32;
    let anchors = [
        (0.18, 0.22),
        (0.82, 0.18),
        (0.72, 0.82),
        (0.22, 0.78),
        (0.5, 0.5),
    ];
    for (i, (ax, ay)) in anchors.iter().enumerate() {
        let (r, g, b) = colors[i % 4];
        let k = i as f32;
        // Lighter and darker washes, so movement shows on one-tone covers.
        let shade = [1.55, 0.55, 1.2, 0.4, 1.35][i];
        let drift = vec2(
            (t * (0.42 + 0.06 * k) + k * 1.7).sin() * area.width() * 0.28,
            (t * (0.33 + 0.05 * k) + k * 2.9).cos() * area.height() * 0.28,
        );
        let center = area.min + vec2(area.width() * ax, area.height() * ay) + drift;
        let size = span * (0.34 + 0.09 * (t * 0.5 + k).sin());
        p.shadow(
            Rect::from_center_size(center, Vec2::splat(size)),
            Corner::Radius(size * 0.5),
            size * 0.36,
            Color::rgb(
                (r * shade).min(1.0),
                (g * shade).min(1.0),
                (b * shade).min(1.0),
            )
            .alpha(0.8),
        );
    }
    p.fill(area, Corner::Radius(0.0), Color::BLACK.alpha(dim * 0.75));
    p.clip = old_clip;
}

/// A looping sample that shows the chosen look. Keeps a phone-like shape
/// instead of stretching to the panel.
pub fn draw_preview(
    ui: &mut Ui,
    set: &LyricsSettings,
    colors: &[(f32, f32, f32); 4],
    max: Vec2,
    accent: Color,
) {
    const LINES: [&str; 6] = [
        "City lights are fading",
        "I keep the radio on",
        "And every word comes back",
        "Slowly, like the morning",
        "You were never far away",
        "Sing it one more time",
    ];
    let height = (max.x * 1.6).min(max.y).max(260.0);
    let width = (height / 1.6).min(max.x);
    let time = ui.ctx.time;
    ui.ctx.request_repaint();
    let area = ui.allocate_response(vec2(width, height), Sense::Click).rect;
    let size = (width * 0.085 * set.size.scale()).clamp(13.0, 34.0);
    let row = size * 1.3;
    let gap = size * 0.55 * set.line_gap;
    let style = TextStyle::new(size).weight(Weight::Bold);
    let space = ui.layout_text(" ", &style).size.x;
    let pad = 16.0;
    // Lay out before borrowing the painter.
    let lines: Vec<Vec<_>> = LINES
        .iter()
        .map(|line| {
            let mut rows = vec![Vec::new()];
            let mut used = 0.0;
            for word in line.split(' ') {
                let l = ui.layout_text(word, &style);
                if used > 0.0 && used + space + l.size.x > width - pad * 2.0 {
                    rows.push(Vec::new());
                    used = 0.0;
                }
                used += l.size.x + space;
                if let Some(last) = rows.last_mut() {
                    last.push(l);
                }
            }
            rows
        })
        .collect();
    let step = 2.4;
    let phase = time / step;
    let current = (phase as usize) % LINES.len();
    let progress = (phase.fract() as f32 * 1.15).min(1.0);
    // Glide into the new line during the first third of each step.
    let e = ((phase.fract() as f32) * 3.0).min(1.0);
    let glide = 1.0 - (1.0 - e).powi(3);
    let heights: Vec<f32> = lines.iter().map(|r| r.len() as f32 * row + gap).collect();
    let top_of = |i: usize| heights[..i].iter().sum::<f32>();
    let previous = if current == 0 { 0 } else { current - 1 };
    let scroll = top_of(previous) + (top_of(current) - top_of(previous)) * glide;
    let rest = match set.position {
        crate::settings::LyricsPosition::Center => height * 0.42,
        crate::settings::LyricsPosition::Upper => height * 0.22,
    };
    {
        let mut p = ui.painter();
        let old_clip = p.clip;
        p.clip = Rect {
            min: area.min.max(old_clip.min),
            max: area.max.min(old_clip.max),
        };
        draw_ambient(&mut p, area, colors, time, set.bg_dim);
        for (i, rows) in lines.iter().enumerate() {
            let mut y = area.min.y + rest + top_of(i) - scroll;
            if y > area.max.y || y + heights[i] < area.min.y {
                continue;
            }
            let dist = i.abs_diff(current) as f32;
            let active = i == current;
            let mut alpha = if active { 1.0 } else { set.inactive_alpha };
            if set.dim_past && i < current {
                alpha *= 0.55;
            }
            let mut word_index = 0usize;
            let total: usize = rows.iter().map(Vec::len).sum();
            for words in rows {
                let row_w: f32 = words.iter().map(|l| l.size.x).sum::<f32>()
                    + space * words.len().saturating_sub(1) as f32;
                let mut x = match set.align {
                    crate::settings::LyricsAlign::Left => area.min.x + pad,
                    crate::settings::LyricsAlign::Center => area.min.x + (width - row_w) / 2.0,
                    crate::settings::LyricsAlign::Right => area.max.x - pad - row_w,
                };
                for l in words {
                    if active {
                        let frac = (progress * total as f32 - word_index as f32).clamp(0.0, 1.0);
                        let lift = if set.word_lift {
                            frac * size * 0.05
                        } else {
                            0.0
                        };
                        let sung = if set.accent_words {
                            accent
                        } else {
                            Color::WHITE
                        };
                        let at = vec2(x, y - lift);
                        p.text(at, l, Color::WHITE.alpha(set.unsung_alpha));
                        let keep = p.clip;
                        p.clip = Rect {
                            min: keep.min,
                            max: vec2((x + l.size.x * frac).min(keep.max.x), keep.max.y),
                        };
                        p.text(at, l, sung);
                        p.clip = keep;
                    } else {
                        let strength = if i < current {
                            set.blur_past
                        } else {
                            set.blur_next
                        };
                        let color = Color::WHITE.alpha(alpha);
                        soft_text(&mut p, vec2(x, y), l, color, blur_radius(strength, dist));
                    }
                    word_index += 1;
                    x += l.size.x + space;
                }
                y += row;
            }
        }
        // `p` is dropped here, so restoring `old_clip` would be dead.
        let _ = old_clip;
    }
}

/// Romanize kana, Hangul and Cyrillic offline. Lines containing Han
/// characters need a dictionary, so they return None.
pub fn romanize(text: &str) -> Option<String> {
    const KANA: [&str; 86] = [
        "a", "a", "i", "i", "u", "u", "e", "e", "o", "o", "ka", "ga", "ki", "gi", "ku", "gu", "ke",
        "ge", "ko", "go", "sa", "za", "shi", "ji", "su", "zu", "se", "ze", "so", "zo", "ta", "da",
        "chi", "ji", "", "tsu", "zu", "te", "de", "to", "do", "na", "ni", "nu", "ne", "no", "ha",
        "ba", "pa", "hi", "bi", "pi", "fu", "bu", "pu", "he", "be", "pe", "ho", "bo", "po", "ma",
        "mi", "mu", "me", "mo", "ya", "ya", "yu", "yu", "yo", "yo", "ra", "ri", "ru", "re", "ro",
        "wa", "wa", "i", "e", "o", "n", "vu", "ka", "ke",
    ];
    const LEAD: [&str; 19] = [
        "g", "kk", "n", "d", "tt", "r", "m", "b", "pp", "s", "ss", "", "j", "jj", "ch", "k", "t",
        "p", "h",
    ];
    const VOWEL: [&str; 21] = [
        "a", "ae", "ya", "yae", "eo", "e", "yeo", "ye", "o", "wa", "wae", "oe", "yo", "u", "wo",
        "we", "wi", "yu", "eu", "ui", "i",
    ];
    const TAIL: [&str; 28] = [
        "", "k", "k", "k", "n", "n", "n", "t", "l", "k", "m", "l", "l", "l", "p", "l", "m", "p",
        "p", "t", "t", "ng", "t", "t", "k", "t", "p", "t",
    ];
    const CYRILLIC: [&str; 32] = [
        "a", "b", "v", "g", "d", "e", "zh", "z", "i", "y", "k", "l", "m", "n", "o", "p", "r", "s",
        "t", "u", "f", "kh", "ts", "ch", "sh", "shch", "", "y", "", "e", "yu", "ya",
    ];
    let mut out = String::new();
    let mut changed = false;
    let mut double = false;
    for c in text.chars() {
        let mut code = c as u32;
        // Katakana shares the hiragana layout 0x60 higher.
        if (0x30a1..=0x30f6).contains(&code) {
            code -= 0x60;
        }
        let piece: String = if (0x3041..=0x3096).contains(&code) {
            let i = (code - 0x3041) as usize;
            if code == 0x3063 {
                double = true;
                changed = true;
                continue;
            }
            let sound = KANA.get(i).copied().unwrap_or("");
            // Small ya/yu/yo merge with the syllable before.
            if matches!(code, 0x3083 | 0x3085 | 0x3087) && out.ends_with('i') {
                out.pop();
                let soft = out.ends_with("sh") || out.ends_with("ch") || out.ends_with('j');
                if soft {
                    sound[1..].to_string()
                } else {
                    sound.to_string()
                }
            } else {
                sound.to_string()
            }
        } else if (0xac00..=0xd7a3).contains(&code) {
            let s = (code - 0xac00) as usize;
            format!("{}{}{}", LEAD[s / 588], VOWEL[s % 588 / 28], TAIL[s % 28])
        } else if (0x430..=0x44f).contains(&code) || (0x410..=0x42f).contains(&code) {
            let lower = if code < 0x430 { code + 32 } else { code };
            CYRILLIC[(lower - 0x430) as usize].to_string()
        } else if c == 'ー' {
            out.chars().last().map(String::from).unwrap_or_default()
        } else if (0x3400..=0x9fff).contains(&code) {
            return None;
        } else {
            out.push(c);
            continue;
        };
        changed = true;
        if std::mem::take(&mut double) {
            if let Some(first) = piece.chars().next() {
                out.push(first);
            }
        }
        out.push_str(&piece);
    }
    changed.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn romanizes_without_a_dictionary() {
        assert_eq!(romanize("きっと").as_deref(), Some("kitto"));
        assert_eq!(romanize("しゃ").as_deref(), Some("sha"));
        assert_eq!(romanize("사랑").as_deref(), Some("sarang"));
        assert_eq!(romanize("君の名は"), None);
        assert_eq!(romanize("hello"), None);
    }

    #[test]
    fn blur_grows_with_distance() {
        assert_eq!(blur_radius(8.0, 0.0), 0.0);
        assert!(blur_radius(8.0, 1.0) < blur_radius(8.0, 2.0));
        assert_eq!(blur_radius(8.0, 9.0), 8.0);
    }
}
