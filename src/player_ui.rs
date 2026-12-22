//! Shared transport controls and floating-bar layout math.
//!
//! One implementation of shuffle / previous / play-pause morph / next /
//! repeat (with the repeat-one badge) consumed by the floating player
//! bar, the compact rail player, Now Playing, and immersive lyrics, so
//! a transport fix lands everywhere at once. The pure layout helpers at
//! the bottom are unit-tested geometry invariants.

use std::time::Duration;

use rust_glass::prelude::*;

use crate::anim::{Motion, FAST};
use crate::rows::{draw_repeat_glyph, draw_shuffle_glyph, plain_icon_button};
use crate::theme::Palette;
use crate::transport::Transport;
use crate::OopyloApp;

/// Hover/active tint for transport glyphs: accent when active, primary
/// text on hover/press, tertiary otherwise.
pub(crate) fn tint(active: bool, hov: bool, held: bool, pal: &Palette) -> Color {
    if active {
        pal.accent
    } else if hov || held {
        pal.text_primary
    } else {
        pal.text_tertiary
    }
}

/// Snapshot of everything transport buttons need, collected from the app
/// before any `Ui` closure borrows it.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TransportView {
    pub shuffle: bool,
    pub repeat_active: bool,
    pub repeat_one: bool,
    pub can_prev: bool,
    pub can_next: bool,
    pub has_current: bool,
    pub playing: bool,
}

impl TransportView {
    pub(crate) fn collect(app: &mut OopyloApp) -> Self {
        Self {
            shuffle: app.library.shuffle,
            repeat_active: app.library.repeat || app.library.repeat_all,
            repeat_one: app.library.repeat,
            can_prev: app.can_go_previous(),
            can_next: app.can_go_next(),
            has_current: app.current_track.is_some(),
            playing: matches!(
                app.transport.state,
                Transport::Playing | Transport::Buffering
            ),
        }
    }

    pub(crate) fn repeat_tip(&self) -> &'static str {
        if self.repeat_one {
            "Repeat: one"
        } else if self.repeat_active {
            "Repeat: all"
        } else {
            "Repeat: off"
        }
    }
}

/// Clicks gathered from one transport row (applied by the caller after
/// its `Ui` closures end).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TransportActions {
    pub prev: bool,
    pub toggle: bool,
    pub next: bool,
    pub shuffle: bool,
    pub repeat: bool,
    /// Play button rect, for geometry tests and hover logic.
    pub play_rect: Option<Rect>,
}

pub(crate) fn shuffle_button(
    ui: &mut Ui,
    pal: &Palette,
    active: bool,
    size: f32,
    glyph: f32,
) -> Response {
    plain_icon_button(ui, vec2(size, size), "Shuffle", |p, c, hov, held| {
        draw_shuffle_glyph(p, c, glyph, tint(active, hov, held, pal));
    })
}

pub(crate) fn repeat_button(
    ui: &mut Ui,
    pal: &Palette,
    v: &TransportView,
    size: f32,
    glyph: f32,
) -> Response {
    let one_layout = ui.layout_text("1", &TextStyle::new(8.0).weight(Weight::Semibold));
    plain_icon_button(ui, vec2(size, size), v.repeat_tip(), |p, c, hov, held| {
        draw_repeat_glyph(p, c, glyph, tint(v.repeat_active, hov, held, pal));
        if v.repeat_one {
            // "1" badge: repeat-one reads differently from repeat-all.
            let br = rect(c.x + 3.0, c.y + 2.0, 9.0, 9.0);
            p.fill(br, Corner::Radius(3.0), pal.accent);
            p.text(
                vec2(
                    br.center().x - one_layout.size.x / 2.0,
                    br.center().y - one_layout.size.y / 2.0,
                ),
                &one_layout,
                pal.on_accent,
            );
        }
    })
}

/// Previous/next step button: disabled (and dimmed) when there is
/// nowhere to go, via the same `add_enabled` guard everywhere.
pub(crate) fn step_button(
    ui: &mut Ui,
    pal: &Palette,
    can: bool,
    icon: Icon,
    tip: &str,
    size: f32,
    glyph: f32,
) -> Response {
    ui.add_enabled(can, |ui| {
        plain_icon_button(ui, vec2(size, size), tip, |p, c, hov, held| {
            let col = if !can {
                pal.text_tertiary.alpha(0.4)
            } else {
                tint(false, hov, held, pal)
            };
            p.icon(c, glyph, icon, col);
        })
    })
}

/// The prominent play/pause button: accent circle, morphing glyph
/// (play <-> pause crossfade/scale), dimmed when nothing is selected.
#[allow(clippy::too_many_arguments)]
pub(crate) fn play_button(
    ui: &mut Ui,
    pal: &Palette,
    motion: &Motion,
    seed: &str,
    playing: bool,
    has_current: bool,
    size: f32,
    circle: f32,
) -> Response {
    let t = motion.value(ui.ctx, Id::new(seed), if playing { 1.0 } else { 0.0 }, FAST);
    ui.add_enabled(has_current, |ui| {
        plain_icon_button(
            ui,
            vec2(size, size),
            if playing { "Pause" } else { "Play" },
            |p, c, hov, held| {
                let bg = if !has_current {
                    pal.text_tertiary.alpha(0.4)
                } else if hov || held {
                    pal.accent.fade(0.88)
                } else {
                    pal.accent
                };
                let r = circle / 2.0;
                p.fill(
                    rect(c.x - r, c.y - r, circle, circle),
                    Corner::Circular(r),
                    bg,
                );
                let pause_a = t.clamp(0.0, 1.0);
                let play_a = 1.0 - pause_a;
                let s = 0.3 + 0.7 * t.max(1.0 - t);
                let icon = circle * 0.46 * s;
                if play_a > 0.02 {
                    p.icon(c, icon, Icon::Play, pal.on_accent.fade(play_a));
                }
                if pause_a > 0.02 {
                    p.icon(c, icon, Icon::Pause, pal.on_accent.fade(pause_a));
                }
            },
        )
    })
}

#[derive(Clone, Copy)]
pub(crate) struct TransportRowOpts {
    /// Square button size for shuffle/prev/next/repeat.
    pub btn: f32,
    /// Play button allocation size and accent circle diameter.
    pub play: f32,
    pub play_circle: f32,
    /// Glyph size inside step/shuffle/repeat buttons.
    pub glyph: f32,
    pub spacing: f32,
    /// Include shuffle + repeat at the row ends.
    pub shuffle_repeat: bool,
    /// Animation id seed for the play morph (unique per surface).
    pub seed: &'static str,
}

/// One centered transport row: [shuffle] prev play next [repeat].
/// Prev/next carry their own disabled guards; play is guarded by
/// `has_current`.
pub(crate) fn transport_row(
    ui: &mut Ui,
    pal: &Palette,
    motion: &Motion,
    v: &TransportView,
    o: &TransportRowOpts,
) -> TransportActions {
    let mut a = TransportActions::default();
    ui.horizontal_centered(|ui| {
        ui.spacing = o.spacing;
        if o.shuffle_repeat && shuffle_button(ui, pal, v.shuffle, o.btn, o.glyph).clicked() {
            a.shuffle = true;
        }
        if step_button(
            ui,
            pal,
            v.can_prev,
            Icon::Backward,
            "Previous",
            o.btn,
            o.glyph + 1.0,
        )
        .clicked()
        {
            a.prev = true;
        }
        let p = play_button(
            ui,
            pal,
            motion,
            o.seed,
            v.playing,
            v.has_current,
            o.play,
            o.play_circle,
        );
        a.play_rect = Some(p.rect);
        if p.clicked() {
            a.toggle = true;
        }
        if step_button(
            ui,
            pal,
            v.can_next,
            Icon::Forward,
            "Next",
            o.btn,
            o.glyph + 1.0,
        )
        .clicked()
        {
            a.next = true;
        }
        if o.shuffle_repeat && repeat_button(ui, pal, v, o.btn, o.glyph).clicked() {
            a.repeat = true;
        }
    });
    a
}

/// Throttle live scrub seeks to 2s steps so the decoder is not thrashed
/// while dragging (shared by every seek surface).
pub(crate) fn throttle_seek(last: f32, live: Option<f32>) -> Option<f32> {
    match live {
        Some(s) if (s - last).abs() >= 2.0 => Some(s),
        _ => None,
    }
}

/// Apply a seek surface's live/released pair after its `Ui` closures
/// end: live seeks throttle through `last_scrub_seek`, a release resets
/// it, and an Ended-state seek reloads via `seek_ended`.
pub(crate) fn apply_seek(app: &mut OopyloApp, live: Option<f32>, released: Option<f32>) {
    if let Some(s) = live {
        app.last_scrub_seek = s;
        if app.transport.state != Transport::Ended {
            let _ = app.audio.seek(Duration::from_secs_f32(s.max(0.0)));
        }
    }
    if released.is_some() {
        app.last_scrub_seek = 0.0;
    }
    if let Some(s) = released {
        let d = Duration::from_secs_f32(s.max(0.0));
        if app.transport.state == Transport::Ended {
            app.seek_ended(d);
        } else if let Err(e) = app.audio.seek(d) {
            app.status = e;
        }
    }
}

// ---------------------------------------------------------------------
// Floating-bar layout (pure, unit-tested)

/// Adaptive floating-bar breakpoints, computed from the bar's own width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BarMode {
    Mini,
    Compact,
    Full,
}

pub(crate) fn bar_mode(bar_width: f32) -> BarMode {
    if bar_width >= 720.0 {
        BarMode::Full
    } else if bar_width >= 500.0 {
        BarMode::Compact
    } else {
        BarMode::Mini
    }
}

/// Bar width inside the content column: fills when narrow, floats at
/// most 860pt when wide.
pub(crate) fn player_bar_width(main_w: f32) -> f32 {
    (main_w - 32.0).clamp(120.0, 860.0).min(main_w.max(120.0))
}

pub(crate) fn player_bar_x(main_x: f32, main_w: f32, bar_w: f32) -> f32 {
    main_x + ((main_w - bar_w) / 2.0).max(0.0)
}

/// Width reserved for the right-hand actions in `mode`, counting the
/// sleep badge slot (84pt) when a timer is on. Mirrors exactly what the
/// bar draws: Full = fav (only with a track) + lyrics + queue +
/// now-playing + studio + volume + ellipsis; Compact = studio + volume
/// + ellipsis; Mini = ellipsis only.
pub(crate) fn right_reserve(mode: BarMode, has_current: bool, sleep_on: bool) -> f32 {
    let buttons: f32 = match mode {
        BarMode::Full => 6.0 + if has_current { 1.0 } else { 0.0 },
        BarMode::Compact => 3.0,
        BarMode::Mini => 1.0,
    };
    let items: f32 = buttons + if sleep_on { 1.0 } else { 0.0 };
    buttons * 28.0 + if sleep_on { 84.0 } else { 0.0 } + (items - 1.0).max(0.0) * 2.0
}

/// Left wing width (artwork + title stack; artwork only in Mini).
pub(crate) fn left_wing(inner_w: f32, mode: BarMode) -> f32 {
    match mode {
        BarMode::Mini => 44.0,
        _ => (inner_w * 0.32).clamp(150.0, 300.0),
    }
}

/// Transport group width at the bar's 28pt buttons / 34pt play / 2pt
/// spacing: shuffle+prev+play+next+repeat, or prev+play+next.
pub(crate) fn bar_transport_w(full: bool) -> f32 {
    if full {
        154.0
    } else {
        94.0
    }
}

/// Full transport (with shuffle/repeat) only in Full mode with enough
/// clearance on both sides of the dead-center overlay: each wing must
/// end at least 8pt before the group's edge.
pub(crate) fn transport_is_full(inner_w: f32, left_w: f32, right_w: f32, mode: BarMode) -> bool {
    if mode != BarMode::Full {
        return false;
    }
    let half_group = bar_transport_w(true) / 2.0 + 8.0;
    left_w <= inner_w / 2.0 - half_group && right_w <= inner_w / 2.0 - half_group
}

/// Player controls that can be drawn inline. The bar decides every
/// `if` from this one struct, and the overflow menu is its complement
/// (minus Studio/Sleep, which the ellipsis menu always offers).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BarControls {
    pub favorite: bool,
    pub lyrics: bool,
    pub queue: bool,
    pub now_playing: bool,
    pub studio: bool,
    pub volume: bool,
    pub shuffle: bool,
    pub repeat: bool,
}

pub(crate) fn bar_controls(mode: BarMode, full_transport: bool, has_current: bool) -> BarControls {
    let full = mode == BarMode::Full;
    BarControls {
        favorite: full && has_current,
        lyrics: full,
        queue: full,
        now_playing: full,
        studio: mode != BarMode::Mini,
        volume: mode != BarMode::Mini,
        shuffle: full_transport,
        repeat: full_transport,
    }
}

/// A control the trimmed bar cannot show inline; the ellipsis menu must
/// offer it instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OverflowItem {
    Favorite,
    Lyrics,
    Queue,
    NowPlaying,
    Shuffle,
    Repeat,
    Volume,
}

/// Everything `bar_controls` hides, in menu order. `has_current` decides
/// whether a favorite entry makes sense at all.
pub(crate) fn overflow_items(
    mode: BarMode,
    full_transport: bool,
    has_current: bool,
) -> Vec<OverflowItem> {
    let c = bar_controls(mode, full_transport, has_current);
    let mut v = Vec::new();
    if !c.favorite && has_current {
        v.push(OverflowItem::Favorite);
    }
    if !c.lyrics {
        v.push(OverflowItem::Lyrics);
    }
    if !c.queue {
        v.push(OverflowItem::Queue);
    }
    if !c.now_playing {
        v.push(OverflowItem::NowPlaying);
    }
    if !c.shuffle {
        v.push(OverflowItem::Shuffle);
    }
    if !c.repeat {
        v.push(OverflowItem::Repeat);
    }
    if !c.volume {
        v.push(OverflowItem::Volume);
    }
    v
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn bar_mode_thresholds() {
        assert_eq!(bar_mode(499.0), BarMode::Mini);
        assert_eq!(bar_mode(500.0), BarMode::Compact);
        assert_eq!(bar_mode(719.0), BarMode::Compact);
        assert_eq!(bar_mode(720.0), BarMode::Full);
        assert_eq!(bar_mode(1400.0), BarMode::Full);
    }

    #[test]
    fn bar_width_caps_and_centers() {
        // Fills a narrow column, floats at 860 max, always centered.
        assert_eq!(player_bar_width(800.0), 768.0);
        assert_eq!(player_bar_width(2000.0), 860.0);
        assert_eq!(player_bar_width(600.0), 568.0);
        let x = player_bar_x(300.0, 2000.0, player_bar_width(2000.0));
        assert_eq!(x, 300.0 + (2000.0 - 860.0) / 2.0);
        let x = player_bar_x(200.0, 800.0, player_bar_width(800.0));
        assert_eq!(x, 200.0 + 16.0);
    }

    #[test]
    fn right_reserve_counts_actions_and_sleep() {
        // Full with a track: 7 buttons + 6 gaps of 2pt.
        assert_eq!(right_reserve(BarMode::Full, true, false), 7.0 * 28.0 + 12.0);
        // No track: the favorite drops out of the reserve too.
        assert_eq!(
            right_reserve(BarMode::Full, false, false),
            6.0 * 28.0 + 10.0
        );
        assert_eq!(
            right_reserve(BarMode::Compact, true, false),
            3.0 * 28.0 + 4.0
        );
        assert_eq!(right_reserve(BarMode::Mini, true, false), 28.0);
        // Sleep badge: 84pt slot plus one more 2pt gap.
        let plain = right_reserve(BarMode::Full, true, false);
        let sleeping = right_reserve(BarMode::Full, true, true);
        assert_eq!(sleeping - plain, 86.0);
    }

    #[test]
    fn transport_full_needs_clearance_both_sides() {
        // Wide bar, no sleep: full transport fits with room to spare.
        assert!(transport_is_full(844.0, 270.0, 208.0, BarMode::Full));
        // 720pt bar with the sleep badge reserved on the right: the
        // right wing ends inside the group's edge, so shuffle/repeat
        // drop (compact group stays clear).
        let right = right_reserve(BarMode::Full, true, true);
        assert!(!transport_is_full(704.0, 225.0, right, BarMode::Full));
        // Compact/Mini never get the full group.
        assert!(!transport_is_full(844.0, 270.0, 208.0, BarMode::Compact));
        assert!(!transport_is_full(844.0, 270.0, 208.0, BarMode::Mini));
    }

    #[test]
    fn every_hidden_control_is_in_the_overflow_menu() {
        // The full control set the bar can draw (Studio and the sleep
        // badge are always reachable: Studio via the menu item, sleep via
        // its badge/ellipsis).
        let all = [
            OverflowItem::Favorite,
            OverflowItem::Lyrics,
            OverflowItem::Queue,
            OverflowItem::NowPlaying,
            OverflowItem::Shuffle,
            OverflowItem::Repeat,
            OverflowItem::Volume,
        ];
        for mode in [BarMode::Full, BarMode::Compact, BarMode::Mini] {
            for full_transport in [false, true] {
                for has_current in [false, true] {
                    let c = bar_controls(mode, full_transport, has_current);
                    let shown = [
                        (OverflowItem::Favorite, c.favorite),
                        (OverflowItem::Lyrics, c.lyrics),
                        (OverflowItem::Queue, c.queue),
                        (OverflowItem::NowPlaying, c.now_playing),
                        (OverflowItem::Shuffle, c.shuffle),
                        (OverflowItem::Repeat, c.repeat),
                        (OverflowItem::Volume, c.volume),
                    ];
                    let overflow = overflow_items(mode, full_transport, has_current);
                    for item in all {
                        let visible = shown.iter().any(|(i, v)| *i == item && *v);
                        // Favorite only exists while something is playing.
                        let relevant = item != OverflowItem::Favorite || has_current;
                        assert!(
                            !relevant || visible || overflow.contains(&item),
                            "{mode:?} full_transport={full_transport} has_current={has_current}: \
                             {item:?} neither shown nor in the menu"
                        );
                    }
                    // No control is offered twice.
                    let mut seen = Vec::new();
                    for i in overflow {
                        assert!(!seen.contains(&i), "{i:?} duplicated");
                        seen.push(i);
                    }
                }
            }
        }
    }

    #[test]
    fn left_wing_by_mode() {
        assert_eq!(left_wing(844.0, BarMode::Mini), 44.0);
        assert!((left_wing(844.0, BarMode::Compact) - 270.08).abs() < 0.01); // 32% of 844
        assert_eq!(left_wing(400.0, BarMode::Compact), 150.0); // floor
        assert_eq!(left_wing(2000.0, BarMode::Full), 300.0); // cap
    }
}
