//! Pure window layout math: window rects from screen size and spring
//! values. No drawing, audio or network - `main.rs` animates the springs
//! and hands the values in; the same function feeds the layout tests.

use rust_glass::geometry::{rect, vec2, Rect};

use crate::player_ui::{player_bar_width, player_bar_x};

pub(crate) struct LayoutInput {
    pub screen: Rect,
    /// Custom caption bar height (0 on Linux/headless).
    pub title_h: f32,
    /// Sidebar width this frame (spring-animated).
    pub sidebar_w: f32,
    /// Sidebar width the spring is heading to (0 = hidden/immersive,
    /// RAIL_W = rail, else full).
    pub sidebar_target: f32,
    pub rail_w: f32,
    /// Height reserved for the vertical rail player.
    pub rail_player_h: f32,
    /// Floating player height this frame (spring-animated: grows for
    /// the Retry row).
    pub player_h: f32,
    /// Player visibility (0 = immersed/hidden, 1 = shown).
    pub player_t: f32,
}

pub(crate) struct LayoutRects {
    pub side: Rect,
    pub main_x: f32,
    pub main_w: f32,
    pub content: Rect,
    pub top: f32,
    /// Bottom scroll inset: reserves the floating player's clearance.
    pub bottom: f32,
    pub player_rect: Rect,
    /// Read by the layout tests (player clearance math).
    #[allow(dead_code)]
    pub player_y: f32,
    /// Player visibility folded with the rail hand-over (the capsule
    /// fades out as the rail player fades in).
    pub capsule_t: f32,
    pub rail_settled: bool,
    /// Read by the layout tests (the rail hand-over curve).
    #[allow(dead_code)]
    pub rail_openness: f32,
    pub morph_e: f32,
    pub bar_fade: f32,
}

pub(crate) fn compute_layout(i: LayoutInput) -> LayoutRects {
    let screen = i.screen;
    let rail_settled = i.sidebar_target > 0.0 && i.sidebar_target <= i.rail_w + 2.0;
    let rail_openness = ((i.sidebar_w - i.rail_w) / 88.0).clamp(0.0, 1.0);
    let capsule_t = i.player_t * if rail_settled { rail_openness } else { 1.0 };
    // The sidebar runs to the bottom of the window (8pt margins all
    // around, never touching the edge). The player lives to its right.
    let side = rect(
        8.0,
        8.0 + i.title_h,
        i.sidebar_w,
        (screen.max.y - 16.0 - i.title_h).max(8.0),
    );
    let main_x = if i.sidebar_w > 2.0 {
        side.max.x + 8.0
    } else {
        8.0
    };
    let main_w = screen.max.x - main_x - 8.0;
    // Content spans the full window height and scrolls underneath the
    // floating player; the bottom inset reserves room at the extremes so
    // first/last rows clear it. In immersive mode the inset follows the
    // player out.
    let content = rect(main_x, i.title_h, main_w, screen.max.y - i.title_h);
    let top = 8.0;
    let player_y = screen.max.y - 12.0 - i.player_h;
    let full_bottom = screen.max.y - player_y + 10.0;
    let bottom = 10.0 + (full_bottom - 10.0) * capsule_t;
    // The player floats centered in the content column (at most 860pt
    // wide; fills the column when narrow) and slides down/out as
    // immersive mode engages. When the sidebar settles into the rail,
    // the bar instead morphs into the vertical player's zone at the
    // rail's bottom (same spring as the sidebar width).
    let player_w = player_bar_width(main_w);
    let home_rect = rect(
        player_bar_x(main_x, main_w, player_w),
        player_y + (1.0 - i.player_t) * (i.player_h + 24.0),
        player_w,
        i.player_h,
    );
    let morph_t = if rail_settled {
        (1.0 - rail_openness).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let morph_e = morph_t * morph_t * (3.0 - 2.0 * morph_t);
    let bar_fade = if rail_settled {
        let f = ((morph_e - 0.10) / 0.45).clamp(0.0, 1.0);
        1.0 - f * f * (3.0 - 2.0 * f)
    } else {
        1.0
    };
    let player_rect = if morph_e > 0.0 {
        // Rail player zone: panel content box (14pt panel padding inside
        // the 8pt window margin) at the settled rail width.
        let zone_w = i.rail_w - 28.0;
        let zone_bottom = screen.max.y - 8.0 - 14.0;
        let rail_rect = Rect {
            min: vec2(8.0 + 14.0, zone_bottom - i.rail_player_h),
            max: vec2(8.0 + 14.0 + zone_w, zone_bottom),
        };
        let lerp = |a: f32, b: f32| a + (b - a) * morph_e;
        Rect {
            min: vec2(
                lerp(home_rect.min.x, rail_rect.min.x),
                lerp(home_rect.min.y, rail_rect.min.y),
            ),
            max: vec2(
                lerp(home_rect.max.x, rail_rect.max.x),
                lerp(home_rect.max.y, rail_rect.max.y),
            ),
        }
    } else {
        home_rect
    };
    LayoutRects {
        side,
        main_x,
        main_w,
        content,
        top,
        bottom,
        player_rect,
        player_y,
        capsule_t,
        rail_settled,
        rail_openness,
        morph_e,
        bar_fade,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAIL_W: f32 = 72.0;
    const RAIL_PLAYER_H: f32 = 250.0;

    fn inside(inner: Rect, outer: Rect) -> bool {
        inner.min.x >= outer.min.x - 0.01
            && inner.min.y >= outer.min.y - 0.01
            && inner.max.x <= outer.max.x + 0.01
            && inner.max.y <= outer.max.y + 0.01
    }

    fn layout_at(w: f32, h: f32, sidebar: &str) -> LayoutRects {
        let screen = Rect {
            min: vec2(0.0, 0.0),
            max: vec2(w, h),
        };
        let auto = (w * 0.20).clamp(168.0, 300.0);
        let target = match sidebar {
            "full" => auto,
            "rail" => RAIL_W,
            _ => 0.0,
        };
        compute_layout(LayoutInput {
            screen,
            title_h: 0.0,
            sidebar_w: target,
            sidebar_target: target,
            rail_w: RAIL_W,
            rail_player_h: RAIL_PLAYER_H,
            player_h: 62.0,
            player_t: 1.0,
        })
    }

    /// Invariants across sizes and sidebar states, no GPU needed.
    #[test]
    fn layout_invariants_across_sizes() {
        for w in [760.0, 820.0, 821.0, 900.0, 969.0, 970.0, 1440.0] {
            for h in [520.0, 720.0, 1000.0] {
                let window = Rect {
                    min: vec2(0.0, 0.0),
                    max: vec2(w, h),
                };
                for state in ["full", "rail", "hidden"] {
                    let l = layout_at(w, h, state);
                    let tag = format!("{w}x{h} {state}");
                    // Every rect stays inside the window.
                    assert!(inside(l.side, window), "{tag}: side outside");
                    assert!(inside(l.content, window), "{tag}: content outside");
                    assert!(inside(l.player_rect, window), "{tag}: player outside");
                    // Content spans to the bottom edge (it scrolls under
                    // the floating bars by design).
                    assert!(
                        (l.content.max.y - h).abs() < 0.01,
                        "{tag}: content should reach the bottom"
                    );
                    // The main column starts right of the sidebar.
                    if l.side.width() > 2.0 {
                        assert!(
                            l.main_x >= l.side.max.x,
                            "{tag}: main column overlaps sidebar"
                        );
                    }
                    // The player floats in the content column, clear of
                    // the sidebar, unless it is morphing into the rail.
                    if l.morph_e < 0.01 {
                        assert!(
                            l.player_rect.min.x >= l.main_x - 0.01,
                            "{tag}: player left of content column"
                        );
                        assert!(
                            l.player_rect.max.x <= window.max.x + 0.01,
                            "{tag}: player past the right edge"
                        );
                    }
                    // The player always clears the bottom edge.
                    assert!(
                        l.player_rect.max.y <= h - 11.0,
                        "{tag}: player too close to the bottom"
                    );
                    // While the horizontal bar is visible, the bottom
                    // inset reserves it plus margin so the last list row
                    // can scroll clear. In the settled rail the bar hands
                    // over to the rail player (capsule_t = 0) and the
                    // inset intentionally drops to its 10pt floor.
                    if l.capsule_t > 0.5 {
                        assert!(
                            l.bottom >= h - l.player_rect.min.y + 8.0,
                            "{tag}: bottom inset {} does not clear player top {}",
                            l.bottom,
                            l.player_rect.min.y
                        );
                    }
                    // Fixed surfaces do not overlap (content may run
                    // under the floating bars by design).
                    if l.morph_e < 0.01 && l.side.width() > 2.0 {
                        assert!(
                            !l.side.intersects(&l.player_rect),
                            "{tag}: player overlaps sidebar"
                        );
                    }
                    // Rail hand-over only when settled in the rail.
                    assert_eq!(l.rail_settled, state == "rail", "{tag}: rail flag");
                }
            }
        }
    }

    /// The bar floats centered at its 860pt cap on wide windows and fills
    /// narrow columns inside the content area.
    #[test]
    fn player_width_follows_column() {
        let wide = layout_at(1440.0, 800.0, "hidden");
        assert!(wide.player_rect.width() <= 860.01);
        assert!(
            (wide.player_rect.center().x - wide.content.center().x).abs() < 0.01,
            "player centered in the content column"
        );
        let narrow = layout_at(900.0, 720.0, "full");
        assert!(narrow.player_rect.width() < 700.0);
        assert!(narrow.player_rect.width() >= 120.0);
    }
}
