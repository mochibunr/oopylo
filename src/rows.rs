use rust_glass::paint::Painter;
use rust_glass::prelude::*;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::theme::{self, Palette};
use crate::track::TrackItem;

/// The most recently opened menu, so only one is ever open at a time.
static LAST_MENU: AtomicU64 = AtomicU64::new(u64::MAX);

/// Open `id` as the one active menu, closing whichever menu was open.
pub(crate) fn open_menu(ctx: &mut Context, id: Id) {
    let prev = LAST_MENU.swap(id.0, Ordering::Relaxed);
    if prev != u64::MAX && prev != id.0 {
        ctx.set_popup(Id(prev), false);
    }
    ctx.set_popup(id, true);
}

/// `context_menu`, but right-clicking somewhere else replaces the open menu
/// instead of stacking a second one.
pub(crate) fn context_menu_one(
    ctx: &mut Context,
    target: &Response,
    width: f32,
    f: impl FnOnce(&mut Ui),
) {
    let id = target.id.with("ctx");
    if target.secondary_clicked {
        let p = ctx.pointer_or(target.rect.center());
        ctx.set(id, p);
        open_menu(ctx, id);
    }
    let at: Vec2 = ctx.get(id);
    popup(
        ctx,
        id,
        Rect::from_center_size(at, Vec2::splat(18.0)),
        width,
        f,
    );
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RowKind {
    Home,
    Search,
    /// Instant local matches shown while a remote search is in flight.
    Local,
    Queue,
    NowPlaying,
    Favorites,
    History,
    Downloads,
    Playlist,
    Album,
    ArtistTop,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RowAction {
    Play,
    PlayNext,
    AddQueue,
    ToggleFavorite,
    ToggleDownload,
    Remove,
    AddToPlaylist(usize),
    OpenAlbum(String),
    OpenArtist(String),
    /// Open the "other versions" picker for this row's track.
    OtherVersions,
    /// Drag handle pressed (queue reorder, handled by the caller).
    DragPressed,
    /// Drag handle held; payload is this frame's pointer dy.
    DragMoved(f32),
    /// Drag handle released.
    DragReleased,
}

pub(crate) fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = s.chars().take(keep).collect();
    out.push('…');
    out
}

/// Truncate `text` with an ellipsis so its rendered width fits `max_w`
/// in `style`. Binary search over character counts (one layout when the
/// full text already fits). Unlike the char-count `truncate`, this is
/// script-fair: CJK glyphs are ~2x Latin width and no longer overflow.
pub(crate) fn fit_text(ui: &mut Ui, text: &str, style: &TextStyle, max_w: f32) -> String {
    if ui.layout_text(text, style).size.x <= max_w {
        return text.to_string();
    }
    let total = text.chars().count();
    let (mut lo, mut hi) = (1usize, total);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if ui.layout_text(&truncate(text, mid), style).size.x <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    truncate(text, lo.max(1))
}

/// Plain (non-glass) icon button for content-layer actions: no surface
/// until hovered, a faint fill while hovered/held. Carries a delayed
/// tooltip. The `paint` closure draws the glyph at the rect center.
pub(crate) fn plain_icon_button<P>(ui: &mut Ui, size: Vec2, tooltip: &str, paint: P) -> Response
where
    P: FnOnce(&mut Painter<'_>, Vec2, bool, bool),
{
    let pal = Palette::new(ui.ctx.theme.dark, ui.ctx.theme.accent);
    let resp = ui.allocate_response(size, Sense::Click);
    let r = resp.rect;
    if resp.held {
        ui.painter().fill(r, Corner::Radius(8.0), pal.pressed);
    } else if resp.hovered {
        ui.painter().fill(r, Corner::Radius(8.0), pal.hover);
    }
    {
        let mut p = ui.painter();
        paint(&mut p, r.center(), resp.hovered, resp.held);
    }
    resp.on_hover_text(ui, tooltip)
}

/// Outline heart (the built-in Heart glyph is fill-only): the classic
/// 24-grid heart path, cubic Béziers flattened into a clean stroke.
pub(crate) fn draw_heart_outline(p: &mut Painter<'_>, center: Vec2, size: f32, color: Color) {
    let u = size / 24.0;
    let pt = |x: f32, y: f32| vec2(center.x + (x - 12.0) * u, center.y + (y - 12.0) * u);
    let w = (size * 0.10).max(1.2);
    // (start, c1, c2, end) per path segment.
    type BezierSeg = ((f32, f32), (f32, f32), (f32, f32), (f32, f32));
    let segs: [BezierSeg; 6] = [
        ((12.0, 21.0), (12.0, 21.0), (3.0, 14.5), (3.0, 8.5)),
        ((3.0, 8.5), (3.0, 5.5), (5.5, 3.0), (8.5, 3.0)),
        ((8.5, 3.0), (10.4, 3.0), (12.0, 4.1), (12.0, 4.1)),
        ((12.0, 4.1), (12.0, 4.1), (13.6, 3.0), (15.5, 3.0)),
        ((15.5, 3.0), (18.5, 3.0), (21.0, 5.5), (21.0, 8.5)),
        ((21.0, 8.5), (21.0, 14.5), (12.0, 21.0), (12.0, 21.0)),
    ];
    let mut points: Vec<Vec2> = Vec::new();
    for (p0, c1, c2, p3) in segs {
        for i in 0..=12 {
            let t = i as f32 / 12.0;
            let mt = 1.0 - t;
            let x = mt * mt * mt * p0.0
                + 3.0 * mt * mt * t * c1.0
                + 3.0 * mt * t * t * c2.0
                + t * t * t * p3.0;
            let y = mt * mt * mt * p0.1
                + 3.0 * mt * mt * t * c1.1
                + 3.0 * mt * t * t * c2.1
                + t * t * t * p3.1;
            points.push(pt(x, y));
        }
    }
    for pair in points.windows(2) {
        p.line(pair[0], pair[1], w, color);
    }
}

/// Clock glyph (rust-glass has no clock icon): circle + two hands.
pub(crate) fn draw_clock_icon(p: &mut Painter<'_>, center: Vec2, size: f32, color: Color) {
    let r = size * 0.42;
    p.arc(center, r, 3.2, 0.0, std::f32::consts::TAU, color, color);
    p.line(center, vec2(center.x, center.y - r * 0.55), 3.2, color);
    p.line(
        center,
        vec2(center.x + r * 0.42, center.y + r * 0.28),
        3.2,
        color,
    );
}

/// Shuffle glyph (24pt grid): two crossing paths, arrowheads on the right.
pub(crate) fn draw_shuffle_glyph(p: &mut Painter<'_>, center: Vec2, size: f32, color: Color) {
    let u = size / 24.0;
    let w = (size * 0.13).max(1.4);
    let pt = |x: f32, y: f32| vec2(center.x + (x - 12.0) * u, center.y + (y - 12.0) * u);
    let seg = |p: &mut Painter<'_>, a: (f32, f32), b: (f32, f32)| {
        p.line(pt(a.0, a.1), pt(b.0, b.1), w, color);
    };
    // Upper path: left -> cross -> right, arrow at the right end.
    seg(p, (3.0, 7.0), (7.5, 7.0));
    seg(p, (7.5, 7.0), (16.5, 17.0));
    seg(p, (16.5, 17.0), (20.0, 17.0));
    seg(p, (20.0, 17.0), (17.2, 14.8));
    seg(p, (20.0, 17.0), (17.2, 19.4));
    // Lower path: left -> cross -> right, arrow at the right end.
    seg(p, (3.0, 17.0), (7.5, 17.0));
    seg(p, (7.5, 17.0), (16.5, 7.0));
    seg(p, (16.5, 7.0), (20.0, 7.0));
    seg(p, (20.0, 7.0), (17.2, 4.8));
    seg(p, (20.0, 7.0), (17.2, 9.4));
}

/// Repeat glyph: a rounded loop with a right-pointing arrowhead on the top
/// edge and a left-pointing one on the bottom, like the standard repeat
/// icon. Drawn with straight segments (same technique as the shuffle
/// glyph): arcs at 15-18px merge into a blob, lines stay crisp.
pub(crate) fn draw_repeat_glyph(p: &mut Painter<'_>, center: Vec2, size: f32, color: Color) {
    let u = size / 24.0;
    let w = (size * 0.10).max(1.3);
    let x0 = center.x - 8.0 * u;
    let x1 = center.x + 8.0 * u;
    let y0 = center.y - 5.0 * u;
    let y1 = center.y + 5.0 * u;
    let c = 2.0 * u; // corner size
    let seg = |p: &mut Painter<'_>, a: (f32, f32), b: (f32, f32)| {
        p.line(vec2(a.0, a.1), vec2(b.0, b.1), w, color);
    };
    seg(p, (x0 + c, y0), (x1 - c, y0)); // top
    seg(p, (x1 - c, y0), (x1, y0)); // top-right corner
    seg(p, (x1, y0), (x1, y1)); // right
    seg(p, (x1, y1), (x1 - c, y1)); // bottom-right corner
    seg(p, (x1 - c, y1), (x0 + c, y1)); // bottom
    seg(p, (x0 + c, y1), (x0, y1)); // bottom-left corner
    seg(p, (x0, y1), (x0, y0)); // left
    seg(p, (x0, y0), (x0 + c, y0)); // top-left corner
                                    // Arrowheads: right-pointing on top, left-pointing on the bottom.
    let ah = 2.1 * u;
    let al = 2.3 * u;
    seg(p, (x1 - c, y0), (x1 - c - al, y0 - ah));
    seg(p, (x1 - c, y0), (x1 - c - al, y0 + ah));
    seg(p, (x0 + c, y1), (x0 + c + al, y1 - ah));
    seg(p, (x0 + c, y1), (x0 + c + al, y1 + ah));
}

/// Heart action used in rows and the player bar: red filled = favorite,
/// white outline = not favorite. Plain, hoverable, with tooltip.
pub(crate) fn plain_heart_button(ui: &mut Ui, favored: bool) -> Response {
    let pal = Palette::new(ui.ctx.theme.dark, ui.ctx.theme.accent);
    let tip = if favored {
        "Remove from favorites"
    } else {
        "Add to favorites"
    };
    plain_icon_button(ui, vec2(28.0, 28.0), tip, |p, c, hov, held| {
        if favored {
            p.icon(c, 18.0, Icon::Heart, pal.accent);
        } else if hov || held {
            draw_heart_outline(p, c, 18.0, pal.text_primary);
        } else {
            draw_heart_outline(p, c, 18.0, pal.text_tertiary);
        }
    })
}

// Seek bars live in `seek_bar.rs` (Material styles); the interaction
// outcome type moved with the renderer.

/// Soft gray pill button with a red icon (playlist header Play/Shuffle,
/// red-text Delete variant when `danger`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn soft_pill_button(
    ui: &mut Ui,
    label: &str,
    icon: Option<Icon>,
    shuffle_glyph: bool,
    active: bool,
    danger: bool,
    tooltip: &str,
) -> Response {
    let pal = Palette::new(ui.ctx.theme.dark, ui.ctx.theme.accent);
    let style = TextStyle::new(theme::TYPE_12).weight(Weight::Semibold);
    let tl = ui.layout_text(label, &style);
    let icon_w = if icon.is_some() || shuffle_glyph {
        18.0 + 7.0
    } else {
        0.0
    };
    let w = tl.size.x + icon_w + 28.0;
    let resp = ui.allocate_response(vec2(w, 30.0), Sense::Click);
    let hovered = resp.hovered();
    let held = resp.held;
    let r = resp.rect;
    let fill = if danger {
        pal.danger.alpha(if held {
            0.22
        } else if hovered {
            0.16
        } else {
            0.10
        })
    } else if active {
        pal.accent.alpha(if held {
            0.32
        } else if hovered {
            0.26
        } else {
            0.20
        })
    } else if held {
        pal.pressed
    } else if hovered {
        pal.hover
    } else {
        pal.hover.fade(0.6)
    };
    let mut p = ui.painter();
    p.fill(r, Corner::Capsule, fill);
    let cy = r.center().y;
    let mut x = r.min.x + 14.0;
    let icon_color = if danger { pal.danger } else { pal.accent };
    if shuffle_glyph {
        draw_shuffle_glyph(&mut p, vec2(x + 9.0, cy), 16.0, icon_color);
        x += icon_w;
    } else if let Some(icon) = icon {
        p.icon(vec2(x + 9.0, cy), 15.0, icon, icon_color);
        x += icon_w;
    }
    let text_color = if danger { pal.danger } else { pal.text_primary };
    p.text(vec2(x, cy - tl.size.y * 0.5), &tl, text_color);
    resp.on_hover_text(ui, tooltip)
}

/// The one "more actions" menu used by every row kind, from both the
/// ellipsis button and a right-click on the row.
#[allow(clippy::too_many_arguments)]
fn row_menu(
    ui: &mut Ui,
    kind: RowKind,
    favored: bool,
    downloaded: bool,
    playlist_names: &[String],
    album_id: Option<&str>,
    artist_id: Option<&str>,
    chosen: &mut Option<RowAction>,
) {
    let fav_label = if favored {
        "Remove from favorites"
    } else {
        "Add to favorites"
    };
    if ui.add(MenuItem::new(fav_label).icon(Icon::Heart)).clicked() {
        *chosen = Some(RowAction::ToggleFavorite);
    }
    let dl_label = if downloaded {
        "Remove download"
    } else {
        "Download"
    };
    if ui
        .add(MenuItem::new(dl_label).icon(Icon::Download))
        .clicked()
    {
        *chosen = Some(RowAction::ToggleDownload);
    }
    let in_queue = matches!(kind, RowKind::Queue | RowKind::NowPlaying);
    if !in_queue {
        if ui
            .add(MenuItem::new("Play next").icon(Icon::Forward))
            .clicked()
        {
            *chosen = Some(RowAction::PlayNext);
        }
        if ui
            .add(MenuItem::new("Add to queue").icon(Icon::Layers))
            .clicked()
        {
            *chosen = Some(RowAction::AddQueue);
        }
    }
    let remove_label = match kind {
        RowKind::Queue => Some("Remove from queue"),
        RowKind::Playlist => Some("Remove from playlist"),
        RowKind::Favorites => Some("Remove from favorites"),
        _ => None,
    };
    if !playlist_names.is_empty() || remove_label.is_some() {
        ui.separator();
    }
    if playlist_names.is_empty() {
        ui.secondary("No playlists yet");
    } else {
        ui.secondary("Add to playlist");
        for (i, name) in playlist_names.iter().enumerate() {
            if ui
                .add(MenuItem::new(name.as_str()).icon(Icon::Folder))
                .clicked()
            {
                *chosen = Some(RowAction::AddToPlaylist(i));
            }
        }
    }
    if let Some(label) = remove_label {
        ui.separator();
        if ui
            .add(MenuItem::new(label).icon(Icon::Trash).destructive())
            .clicked()
        {
            *chosen = Some(RowAction::Remove);
        }
    }
    if ui
        .add(MenuItem::new("Other versions").icon(Icon::Music))
        .clicked()
    {
        *chosen = Some(RowAction::OtherVersions);
    }
    if let Some(id) = album_id {
        if ui
            .add(MenuItem::new("Open album").icon(Icon::Folder))
            .clicked()
        {
            *chosen = Some(RowAction::OpenAlbum(id.to_string()));
        }
    }
    if let Some(id) = artist_id {
        if ui
            .add(MenuItem::new("Open artist").icon(Icon::User))
            .clicked()
        {
            *chosen = Some(RowAction::OpenArtist(id.to_string()));
        }
    }
}

/// One plain track row (44px): [drag handle] number-or-art |
/// title/artist (13px / 11px secondary) | duration | favorite + ellipsis
/// (hover unless favorited). Hairline divider matches the hover highlight.
/// The ellipsis (and right-click) opens the one menu. `hover_key`
/// (persisted by the caller) tracks the hovered row.
#[allow(clippy::too_many_arguments)]
pub fn track_row(
    ui: &mut Ui,
    track: &TrackItem,
    art: Option<ImageId>,
    number: Option<usize>,
    current: bool,
    favored: bool,
    downloaded: bool,
    kind: RowKind,
    playlist_names: &[String],
    hover_key: &mut Option<u64>,
    row_key: u64,
    focused: bool,
) -> Option<RowAction> {
    let pal = Palette::new(ui.ctx.theme.dark, ui.ctx.theme.accent);
    let metrics = crate::theme::metrics();
    let row_h = metrics.row_h;
    let total_w = ui.available_width();
    // Favorite + ellipsis; always reserved so hover never shifts the row.
    let actions_w = 56.0;
    let handle_w = if kind == RowKind::Queue { 16.0 } else { 0.0 };
    let click_w = (total_w - actions_w - handle_w - 16.0).max(180.0);
    let mut action: Option<RowAction> = None;
    let mut menu_chosen: Option<RowAction> = None;
    let mut any_hovered = false;

    ui.horizontal(|ui| {
        if handle_w > 0.0 {
            // Drag handle: six dots on a Drag-sense strip (its own rect,
            // so the framework's single-hover hit test lets it work
            // alongside the row click and buttons beside it).
            let hresp = ui.allocate_response(vec2(handle_w, row_h), Sense::Drag);
            let hov = hresp.hovered();
            if hov {
                *hover_key = Some(row_key);
                ui.ctx.cursor = rust_glass::context::Cursor::Grab;
            }
            if hresp.released {
                action = Some(RowAction::DragReleased);
            } else if hresp.pressed {
                action = Some(RowAction::DragPressed);
            } else if hresp.held {
                action = Some(RowAction::DragMoved(hresp.delta.y));
            }
            let mut p = ui.painter();
            let cx = hresp.rect.center().x;
            let cy = hresp.rect.center().y;
            let col = pal.text_tertiary.fade(if hov { 1.0 } else { 0.6 });
            for dy in [-5.0f32, 0.0, 5.0] {
                for dx in [-3.0f32, 3.0] {
                    p.fill(
                        rect(cx + dx - 1.4, cy + dy - 1.4, 2.8, 2.8),
                        Corner::Circular(1.4),
                        col,
                    );
                }
            }
            any_hovered |= hov;
        }
        let resp = ui.allocate_response(vec2(click_w, row_h), Sense::Click);
        let r = resp.rect;
        // Publish the focused row's menu anchor: a keyboard shortcut can
        // then open the same menu the ellipsis / right-click opens.
        if focused {
            ui.ctx
                .set(Id::new("focused-row-menu"), Some((resp.id.with("ctx"), r)));
        }
        if resp.hovered() {
            *hover_key = Some(row_key);
        }
        let show_actions = resp.hovered() || *hover_key == Some(row_key);
        any_hovered |= resp.hovered();
        let row_x0 = r.min.x - handle_w;
        let full_w = r.width() + handle_w + actions_w + 12.0;
        // Hover tint fades in instead of popping.
        let hover_t = ui.ctx.animate(
            resp.id.with("hover"),
            if resp.hovered() { 1.0 } else { 0.0 },
            rust_glass::animation::Tuning::SNAP,
        );
        if current {
            ui.painter().fill(
                rect(row_x0, r.min.y, full_w, row_h),
                Corner::Radius(8.0),
                pal.accent_soft,
            );
        } else if hover_t > 0.01 {
            ui.painter().fill(
                rect(row_x0, r.min.y, full_w, row_h),
                Corner::Radius(8.0),
                pal.hover.fade(hover_t),
            );
        }
        let (text_x, num_layout) = match number {
            Some(n) => {
                let nl = ui.layout_text(
                    &n.to_string(),
                    &TextStyle::new(theme::TYPE_13).weight(if current {
                        Weight::Semibold
                    } else {
                        Weight::Regular
                    }),
                );
                (r.min.x + 30.0, Some(nl))
            }
            // Artwork ends at +6+metrics.art; keep a real gap after it
            // (a fixed +46 overlapped the art at Comfortable density).
            None => (r.min.x + 6.0 + metrics.art + 10.0, None),
        };
        // Measured, not char-counted: the column width is known here and
        // CJK glyphs are about twice as wide as Latin ones.
        let text_w = (click_w - 190.0).max(24.0);
        let title_weight = if current {
            Weight::Semibold
        } else {
            Weight::Medium
        };
        let title_style = TextStyle::new(theme::TYPE_13).weight(title_weight);
        let title_text = fit_text(ui, &track.title, &title_style, text_w);
        let title_truncated = title_text != track.title;
        let tl = ui.layout_text(&title_text, &title_style);
        let artist_style = TextStyle::new(theme::TYPE_11);
        let artist_text = fit_text(ui, &track.artist, &artist_style, text_w);
        let artist_truncated = artist_text != track.artist;
        let al = ui.layout_text(&artist_text, &artist_style);
        let dl = ui.layout_text(&track.duration_text(), &TextStyle::new(theme::TYPE_11));
        let mut p = ui.painter();
        match number {
            Some(_) => {
                let nl = num_layout.unwrap();
                let col = if current {
                    pal.accent
                } else {
                    pal.text_tertiary
                };
                p.text(
                    vec2(r.min.x + 22.0 - nl.size.x, r.center().y - nl.size.y * 0.5),
                    &nl,
                    col,
                );
            }
            None => {
                let art_rect = rect(
                    r.min.x + 6.0,
                    r.center().y - metrics.art / 2.0,
                    metrics.art,
                    metrics.art,
                );
                match art {
                    Some(id) => {
                        p.image(
                            art_rect,
                            Corner::Radius(6.0),
                            id,
                            rect(0.0, 0.0, 1.0, 1.0),
                            Color::WHITE,
                        );
                    }
                    None => {
                        p.fill(art_rect, Corner::Radius(6.0), pal.surface_raised);
                        p.icon(art_rect.center(), 16.0, Icon::Music, pal.text_tertiary);
                    }
                }
            }
        }
        p.text(
            vec2(text_x, r.min.y + metrics.title_dy),
            &tl,
            pal.text_primary,
        );
        p.text(
            vec2(text_x, r.min.y + metrics.artist_dy),
            &al,
            pal.text_secondary,
        );
        p.text(
            vec2(r.max.x - dl.size.x - 8.0, r.center().y - dl.size.y * 0.5),
            &dl,
            pal.text_secondary,
        );
        if downloaded {
            // Small downloaded marker left of the duration.
            let dc = vec2(r.max.x - dl.size.x - 24.0, r.center().y);
            p.arc(
                dc,
                7.0,
                1.4,
                0.0,
                std::f32::consts::TAU,
                pal.text_tertiary,
                pal.text_tertiary,
            );
            p.icon(dc, 8.0, Icon::Check, pal.text_tertiary);
        }
        // Hairline divider aligned with the highlight, inset from its left.
        p.fill(
            rect(row_x0 + 14.0, r.max.y - 1.0, (full_w - 14.0).max(0.0), 1.0),
            Corner::Radius(0.0),
            pal.separator,
        );
        // Keyboard focus ring (Tab into the list, arrows move it).
        if focused {
            p.stroke(
                rect(
                    row_x0 + 1.0,
                    r.min.y + 1.0,
                    (full_w - 2.0).max(0.0),
                    row_h - 2.0,
                ),
                Corner::Radius(7.0),
                1.5,
                pal.accent,
            );
        }
        if resp.clicked() {
            action = Some(RowAction::Play);
        }
        // Full title on hover when it is truncated.
        if title_truncated {
            let _ = resp.on_hover_text(ui, &track.title);
        } else if artist_truncated {
            let _ = resp.on_hover_text(ui, &track.artist);
        }

        // Favorite: filled accent when saved, outline on hover otherwise.
        // Only allocated while visible: an always-allocated invisible button
        // would swallow clicks meant for the row.
        if favored || show_actions {
            let fav_tip = if favored {
                "Remove from favorites"
            } else {
                "Add to favorites"
            };
            let heart = plain_icon_button(ui, vec2(28.0, 28.0), fav_tip, |p, c, hov, held| {
                if favored {
                    p.icon(c, 16.0, Icon::Heart, pal.accent);
                } else if hov || held || show_actions {
                    draw_heart_outline(p, c, 16.0, pal.text_secondary);
                }
            });
            any_hovered |= heart.hovered();
            if heart.clicked() {
                action = Some(RowAction::ToggleFavorite);
            }
        } else {
            // Reserve the slot so hover never shifts the row.
            let _ = ui.allocate_response(vec2(28.0, 28.0), Sense::Hover);
        }
        if show_actions {
            let ell_resp =
                plain_icon_button(ui, vec2(28.0, 28.0), "More actions", |p, c, hov, held| {
                    let a = if hov || held { 1.0 } else { 0.6 };
                    p.icon(c, 16.0, Icon::Ellipsis, pal.text_secondary.fade(a));
                });
            any_hovered |= ell_resp.hovered();
            if ell_resp.clicked() {
                // Open the same popup the right-click context menu uses,
                // anchored at this button.
                let menu_id = resp.id.with("ctx");
                ui.ctx.set(menu_id, ell_resp.rect.center());
                open_menu(ui.ctx, menu_id);
            }
        }
        // Right-click anywhere on the row opens the identical menu.
        context_menu_one(ui.ctx, &resp, 236.0, |ui| {
            row_menu(
                ui,
                kind,
                favored,
                downloaded,
                playlist_names,
                track.album_id.as_deref(),
                track.artist_id.as_deref(),
                &mut menu_chosen,
            );
        });
        if let Some(chosen) = menu_chosen {
            action = Some(chosen);
            ui.ctx.set_popup(resp.id.with("ctx"), false);
        }
        if !any_hovered && *hover_key == Some(row_key) {
            *hover_key = None;
        }
    });
    action
}
