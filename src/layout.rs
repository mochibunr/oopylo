//! Pure window layout math: window rects from screen size and spring
//! values. No drawing, audio or network - `main.rs` animates the springs
//! and hands the values in; the same function feeds the layout tests.

use rust_glass::geometry::{rect, Rect};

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
    /// Player visibility, animated for immersive and auto-hide states.
    pub capsule_t: f32,
    pub rail_settled: bool,
    pub morph_e: f32,
    pub bar_fade: f32,
}

pub(crate) fn compute_layout(i: LayoutInput) -> LayoutRects {
    let screen = i.screen;
    let rail_settled = i.sidebar_target > 0.0 && i.sidebar_target <= i.rail_w + 2.0;
    let capsule_t = i.player_t;
    // Keep the sidebar above the full-width player whenever the player is
    // visible, so its pinned Settings row remains clickable.
    let player_y = screen.max.y - 12.0 - i.player_h;
    let side_bottom = screen.max.y - 8.0 - (i.player_h + 12.0) * i.player_t;
    let side = rect(
        8.0,
        8.0 + i.title_h,
        i.sidebar_w,
        (side_bottom - 8.0 - i.title_h).max(8.0),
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
    let full_bottom = screen.max.y - player_y + 10.0;
    let bottom = 10.0 + (full_bottom - 10.0) * capsule_t;
    // The horizontal player spans the window at every sidebar width and
    // slides down/out as immersive mode engages.
    let home_rect = rect(
        8.0,
        player_y + (1.0 - i.player_t) * (i.player_h + 24.0),
        (screen.max.x - 16.0).max(120.0),
        i.player_h,
    );
    let morph_e = 0.0;
    let bar_fade = 1.0;
    let player_rect = home_rect;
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
        morph_e,
        bar_fade,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_glass::geometry::vec2;

    const RAIL_W: f32 = 72.0;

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
            player_h: 140.0,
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
                    // The horizontal player spans the window regardless
                    // of sidebar state.
                    assert!((l.player_rect.min.x - 8.0).abs() < 0.01, "{tag}: player x");
                    assert!(
                        (l.player_rect.max.x - (w - 8.0)).abs() < 0.01,
                        "{tag}: player right"
                    );
                    // The player always clears the bottom edge.
                    assert!(
                        l.player_rect.max.y <= h - 11.0,
                        "{tag}: player too close to the bottom"
                    );
                    // While the horizontal bar is visible, the bottom
                    // inset reserves it plus margin so the last list row
                    // can scroll clear.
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
                    if l.side.width() > 2.0 {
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

    /// The bar spans the window at wide and compact sidebar widths.
    #[test]
    fn player_spans_the_window_with_compact_sidebar() {
        let wide = layout_at(1440.0, 800.0, "hidden");
        assert!((wide.player_rect.width() - 1424.0).abs() < 0.01);
        let rail = layout_at(900.0, 720.0, "rail");
        assert!((rail.player_rect.width() - 884.0).abs() < 0.01);
        assert!(!rail.side.intersects(&rail.player_rect));
    }
}
