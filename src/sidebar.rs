use rust_glass::prelude::*;

use crate::rows::{draw_clock_icon, plain_icon_button};
use crate::theme::{self, Palette};
use crate::{
    OopyloApp, F_DOWNLOADS, F_FAVORITES, F_HISTORY, F_HOME, F_LYRICS, F_NOWPLAYING,
    F_PLAYLIST_BASE, F_QUEUE, F_SEARCH, F_SETTINGS,
};

/// Height reserved at the rail's bottom for the vertical player. Must
/// cover the drawn block (spacing zeroed inside it) or its last row clips
/// outside the panel; a few points of slack read as bottom padding.
pub(crate) const RAIL_PLAYER_H: f32 = 250.0;

fn nav_icon(label: &str) -> Icon {
    match label {
        "Home" => Icon::Home,
        "Search" => Icon::Search,
        "Now Playing" => Icon::Photo,
        "Queue" => Icon::Layers,
        "Lyrics" => Icon::Music,
        "Favorites" => Icon::Heart,
        "Downloads" => Icon::Download,
        "Settings" => Icon::Sliders,
        _ => Icon::Music,
    }
}

/// One slim row (28px). `openness` is 0 in the icon rail and 1 at full width:
/// the icon slides from its left-aligned slot to the row center as the
/// sidebar collapses, and the label fades out with it. The row itself never
/// pops between two layouts.
fn nav_row(ui: &mut Ui, label: &str, selected: bool, openness: f32, highlight: bool) -> Response {
    let pal = Palette::new(ui.ctx.theme.dark, ui.ctx.theme.accent);
    // The row grows taller as it collapses: in the rail the icon is the
    // only content, so it gets more room and a bigger glyph.
    let compact = 1.0 - openness;
    let row_h = 28.0 + 12.0 * compact;
    let w = ui.available_width();
    let resp = ui.allocate_response(vec2(w, row_h), Sense::Click);
    let r = resp.rect;
    let style = TextStyle::new(theme::TYPE_13).weight(if selected {
        Weight::Semibold
    } else {
        Weight::Regular
    });
    // Labels truncate to the available width and fade with the collapse.
    // Measured width, so CJK labels stop at the edge instead of clipping.
    let label_text = crate::rows::fit_text(ui, label, &style, (r.width() - 48.0).max(16.0));
    let l = ui.layout_text(&label_text, &style);
    // Material 3 shape rule: navigation indicators are full pills (a circle
    // in the rail), not rounded rectangles. Other styles keep the 8pt rect.
    let indicator_corner = |h: f32| {
        if pal.material {
            Corner::Circular(h / 2.0)
        } else {
            Corner::Radius(8.0)
        }
    };
    let mut p = ui.painter();
    if highlight {
        // Pinned-row (Settings) selection: the same morphing highlight the
        // sliding one uses — full row wide when open, a square around the
        // icon in the rail. Painted before icon/text so it sits behind.
        let w = r.height() + (r.width() - r.height()) * openness;
        let x = r.center().x - w / 2.0;
        p.fill(
            rect(x, r.min.y, w, r.height()),
            indicator_corner(r.height()),
            pal.accent_soft,
        );
    }
    if resp.hovered() && !selected {
        p.fill(r, indicator_corner(r.height()), pal.hover);
    }
    // Icon position morphs between the left slot and the rail center;
    // its size grows as the panel collapses.
    let left_x = r.min.x + 18.0;
    let icon_x = r.center().x + (left_x - r.center().x) * openness;
    let icon_size = 15.0 + 5.0 * compact;
    let icon_color = if selected {
        pal.accent
    } else if resp.hovered() {
        pal.text_primary
    } else {
        pal.text_tertiary
    };
    if label == "History" {
        draw_clock_icon(&mut p, vec2(icon_x, r.center().y), icon_size, icon_color);
    } else {
        p.icon(
            vec2(icon_x, r.center().y),
            icon_size,
            nav_icon(label),
            icon_color,
        );
    }
    if openness > 0.05 {
        p.text(
            vec2(r.min.x + 34.0, r.center().y - l.size.y * 0.5),
            &l,
            (if selected {
                pal.accent
            } else {
                pal.text_primary
            })
            .fade(openness),
        );
    }
    resp
}

/// Playlist row: tiny cover + name; the name fades with the collapse.
fn playlist_row(
    ui: &mut Ui,
    name: &str,
    art: Option<ImageId>,
    selected: bool,
    openness: f32,
) -> Response {
    let pal = Palette::new(ui.ctx.theme.dark, ui.ctx.theme.accent);
    let w = ui.available_width();
    // Same morph as the nav rows: taller in the rail, art sliding to center.
    let compact = 1.0 - openness;
    let row_h = 28.0 + 12.0 * compact;
    let resp = ui.allocate_response(vec2(w, row_h), Sense::Click);
    let r = resp.rect;
    let style = TextStyle::new(theme::TYPE_13).weight(if selected {
        Weight::Semibold
    } else {
        Weight::Regular
    });
    let name_text = crate::rows::fit_text(ui, name, &style, (w - 48.0).max(16.0));
    let l = ui.layout_text(&name_text, &style);
    let mut p = ui.painter();
    if resp.hovered() && !selected {
        let corner = if pal.material {
            Corner::Circular(r.height() / 2.0)
        } else {
            Corner::Radius(8.0)
        };
        p.fill(r, corner, pal.hover);
    }
    let art_size = 20.0 + 4.0 * compact;
    let left_cx = r.min.x + 14.0;
    let art_cx = r.center().x + (left_cx - r.center().x) * openness;
    let art_rect = rect(
        art_cx - art_size / 2.0,
        r.center().y - art_size / 2.0,
        art_size,
        art_size,
    );
    match art {
        Some(id) => {
            p.image(
                art_rect,
                Corner::Radius(5.0),
                id,
                rect(0.0, 0.0, 1.0, 1.0),
                Color::WHITE,
            );
        }
        None => {
            p.fill(art_rect, Corner::Radius(5.0), pal.surface_raised);
            p.icon(art_rect.center(), 11.0, Icon::Music, pal.text_tertiary);
        }
    }
    if openness > 0.05 {
        p.text(
            vec2(r.min.x + 32.0, r.center().y - l.size.y * 0.5),
            &l,
            (if selected {
                pal.accent
            } else {
                pal.text_primary
            })
            .fade(openness),
        );
    }
    resp
}

impl OopyloApp {
    pub(crate) fn draw_sidebar(&mut self, ctx: &mut Context, side: Rect) {
        let pal = self.palette();
        // 0 = icon rail, 1 = full width. Everything inside the panel morphs
        // on this one number, so the content collapses with the panel
        // instead of vanishing at the end.
        let openness = ((side.width() - crate::RAIL_W) / 88.0).clamp(0.0, 1.0);
        // Rail-player transport guards, matching the floating bar: prev/
        // next stay disabled (dimmed) when there is nowhere to go, and a
        // failed track offers Retry in place of shuffle/repeat.
        let can_prev = self.can_go_previous();
        let can_next = self.can_go_next();
        let show_retry = self.show_retry();
        let mut playlist_clicked: Option<usize> = None;
        let mut new_playlist = false;
        let mut nav_clicked: Option<usize> = None;
        // Vertical rail player actions (applied after the panel draws).
        let mut vp_play = false;
        let mut vp_next = false;
        let mut vp_prev = false;
        let mut vp_shuffle = false;
        let mut vp_repeat = false;
        let mut vp_retry = false;
        let mut vp_seek_live: Option<f32> = None;
        let mut vp_seek_req: Option<f32> = None;

        Panel::new("side", side)
            .material(theme::panel_material(self.settings.appearance.style, &pal))
            .corner(Corner::Radius(14.0))
            .show(ctx, |ui| {
                // Zero implicit gaps: body_h below is computed
                // arithmetically, and the framework's default inter-widget
                // spacing (not accounted there) is what pushed the pinned
                // Settings row past the panel's bottom edge. Every gap
                // from here down is an explicit `ui.space`.
                ui.spacing = 0.0;
                // Search field: only when there is room for it; fades with
                // the panel instead of clipping abruptly.
                if openness > 0.3 {
                    ui.opacity = ((openness - 0.3) / 0.7).clamp(0.0, 1.0);
                    ui.horizontal(|ui| {
                        ui.spacing = 2.0;
                        let clear_w = if self.query.is_empty() { 0.0 } else { 24.0 };
                        let w = (ui.available_width() - clear_w - 2.0).max(40.0);
                        let sresp = ui.add(TextEdit::new(&mut self.query).hint("Search").width(w));
                        self.search_rect = Some(sresp.rect);
                        self.search_id = Some(sresp.id);
                        self.search_focused = sresp.focused;
                        if sresp.focused {
                            self.text_focus = true;
                        }
                        if !self.query.is_empty() {
                            let x = plain_icon_button(
                                ui,
                                vec2(22.0, 22.0),
                                "Clear search",
                                |p, c, hov, held| {
                                    let a = if hov || held { 1.0 } else { 0.55 };
                                    p.icon(c, 11.0, Icon::Close, pal.text_secondary.fade(a));
                                },
                            );
                            if x.clicked() {
                                self.query.clear();
                            }
                        }
                    });
                    ui.space(8.0);
                    ui.opacity = 1.0;
                } else {
                    // Reserve the field's height (36pt control + 8pt space
                    // above the threshold) tapering to a small top inset as
                    // the rail settles: continuous at the threshold, so the
                    // rows below never snap mid-collapse.
                    ui.space(8.0 + 36.0 * (openness / 0.3).clamp(0.0, 1.0));
                }
                // The pinned Settings row is 28pt open / 40pt in the rail.
                let settings_h = 28.0 + 12.0 * (1.0 - openness);
                // Vertical player zone: grows in over the last third of the
                // collapse (and shrinks back out on expand), after the
                // capsule has morphed most of the way into the rail, so the
                // hand-over reads as one continuous liquid move.
                let rail_zone_t = if self.compact_player {
                    ((0.35 - openness) / 0.35).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let body_h =
                    (ui.available_height() - 4.0 - settings_h - 8.0 - RAIL_PLAYER_H * rail_zone_t)
                        .max(0.0);
                // Entries are painted first, then one sliding highlight is
                // drawn over the selected row's animated position.
                let mut entries: Vec<(Rect, usize)> = Vec::new();
                ScrollArea::new()
                    .id("side-scroll")
                    .height(body_h)
                    .show(ui, |ui| {
                        for (folder, label) in self.nav_items() {
                            let resp = nav_row(ui, label, self.folder == folder, openness, false);
                            if resp.clicked() {
                                nav_clicked = Some(folder);
                            }
                            entries.push((resp.rect, folder));
                            ui.spacing = 2.0;
                        }
                        ui.space(12.0 * openness);
                        if openness > 0.05 {
                            ui.opacity = openness;
                            ui.caption("Library");
                        }
                        ui.space(2.0);
                        for (folder, label) in [
                            (F_FAVORITES, "Favorites"),
                            (F_HISTORY, "History"),
                            (F_DOWNLOADS, "Downloads"),
                        ] {
                            let resp = nav_row(ui, label, self.folder == folder, openness, false);
                            if resp.clicked() {
                                nav_clicked = Some(folder);
                            }
                            entries.push((resp.rect, folder));
                            ui.spacing = 2.0;
                        }
                        if openness > 0.15 {
                            ui.opacity = openness;
                            ui.space(12.0);
                            ui.horizontal(|ui| {
                                ui.caption("Playlists");
                                ui.horizontal_right(|ui| {
                                    let plus = plain_icon_button(
                                        ui,
                                        vec2(22.0, 22.0),
                                        "New playlist",
                                        |p, c, hov, held| {
                                            let a = if hov || held { 1.0 } else { 0.6 };
                                            p.icon(c, 13.0, Icon::Plus, pal.text_primary.fade(a));
                                        },
                                    );
                                    if plus.clicked() {
                                        new_playlist = true;
                                    }
                                });
                            });
                            ui.space(2.0);
                            if self.library.playlists.is_empty() {
                                ui.caption("No playlists yet");
                            } else {
                                for (i, p) in self.library.playlists.iter().enumerate() {
                                    let art = p
                                        .tracks
                                        .first()
                                        .and_then(|t| self.artwork.get(&t.video_id).copied());
                                    let folder = F_PLAYLIST_BASE + i;
                                    let resp = playlist_row(
                                        ui,
                                        &p.name,
                                        art,
                                        self.folder == folder,
                                        openness,
                                    );
                                    if resp.clicked() {
                                        playlist_clicked = Some(i);
                                    }
                                    entries.push((resp.rect, folder));
                                    ui.spacing = 2.0;
                                }
                            }
                            ui.opacity = 1.0;
                        }
                        // Sliding selection highlight: its width morphs too
                        // (a small square around the icon in the rail), sized
                        // from the SELECTED row (nav rows are taller than
                        // playlist rows in the rail). Settings is pinned
                        // outside this scroll area and paints its own.
                        let selected_rect = entries
                            .iter()
                            .find(|(_, f)| *f == self.folder)
                            .map(|(r, _)| *r);
                        let target = selected_rect.map(|r| r.min.y).unwrap_or(-10_000.0);
                        let y = ui.ctx.animate(
                            Id::new("nav-slide"),
                            target,
                            rust_glass::animation::Tuning::SMOOTH,
                        );
                        if y > -500.0 {
                            if let Some(r) = selected_rect {
                                let w = r.height() + (r.width() - r.height()) * openness;
                                let x = r.center().x - w / 2.0;
                                ui.painter().fill(
                                    rect(x, y, w, r.height()),
                                    if pal.material {
                                        Corner::Circular(r.height() / 2.0)
                                    } else {
                                        Corner::Radius(8.0)
                                    },
                                    pal.accent_soft,
                                );
                            }
                        }
                    });
                // Settings stays pinned at the bottom, out of the scroll.
                ui.space(4.0);
                let resp = nav_row(
                    ui,
                    "Settings",
                    self.folder == F_SETTINGS,
                    openness,
                    self.folder == F_SETTINGS,
                );
                if resp.clicked() {
                    nav_clicked = Some(F_SETTINGS);
                }
                // Breathing room below the pinned row so its highlight
                // clears the panel's rounded bottom corner.
                ui.space(6.0);

                // Vertical player: in the settled rail the horizontal
                // capsule is replaced by a stacked player filling the
                // space at the sidebar's bottom — artwork, track, seek,
                // times, big play, prev/next, shuffle/repeat. Every control
                // keeps a tooltip (accessible) and applies after the panel.
                if rail_zone_t > 0.02 {
                    ui.opacity = rail_zone_t;
                    // Stack edge-to-edge: the default inter-widget spacing
                    // would push the last row outside the panel.
                    ui.spacing = 0.0;
                    ui.space(8.0);
                    let cur = self.current_track.clone();
                    let dur = cur
                        .as_ref()
                        .and_then(|t| t.duration_secs)
                        .map(|s| s as f32)
                        .or_else(|| self.audio.total_duration().map(|d| d.as_secs_f32()))
                        .unwrap_or(0.0)
                        .max(1.0);
                    let playing = matches!(
                        self.transport.state,
                        crate::transport::Transport::Playing
                            | crate::transport::Transport::Buffering
                    );
                    let content_w = ui.available_width();
                    // Artwork (click → Now Playing).
                    ui.horizontal_centered(|ui| {
                        let r = ui.allocate_response(vec2(36.0, 36.0), Sense::Click);
                        let mut p = ui.painter();
                        match cur
                            .as_ref()
                            .and_then(|t| self.artwork.get(&t.video_id).copied())
                        {
                            Some(id) => {
                                p.image(
                                    r.rect,
                                    Corner::Radius(8.0),
                                    id,
                                    rect(0.0, 0.0, 1.0, 1.0),
                                    Color::WHITE,
                                );
                            }
                            None => {
                                p.fill(r.rect, Corner::Radius(8.0), pal.surface_raised);
                                p.icon(r.rect.center(), 18.0, Icon::Music, pal.text_tertiary);
                            }
                        }
                        if r.clicked() && cur.is_some() {
                            nav_clicked = Some(F_NOWPLAYING);
                        }
                    });
                    ui.space(6.0);
                    // Title + artist, centered and fitted to the rail by
                    // measured width (CJK-safe).
                    let title_style = TextStyle::new(theme::TYPE_11).weight(Weight::Semibold);
                    let artist_style = TextStyle::new(theme::TYPE_11);
                    let text_w = (content_w - 2.0).max(16.0);
                    let title_text = cur
                        .as_ref()
                        .map(|t| crate::rows::fit_text(ui, &t.title, &title_style, text_w))
                        .unwrap_or_else(|| "No track".to_string());
                    let artist_text = cur
                        .as_ref()
                        .map(|t| crate::rows::fit_text(ui, &t.artist, &artist_style, text_w))
                        .unwrap_or_default();
                    let tl = ui.layout_text(&title_text, &title_style);
                    let al = ui.layout_text(&artist_text, &artist_style);
                    let text_resp = ui.allocate_response(vec2(content_w, 29.0), Sense::Click);
                    {
                        let mut p = ui.painter();
                        p.text(
                            vec2(
                                text_resp.rect.center().x - tl.size.x / 2.0,
                                text_resp.rect.min.y,
                            ),
                            &tl,
                            pal.text_primary,
                        );
                        if !artist_text.is_empty() {
                            p.text(
                                vec2(
                                    text_resp.rect.center().x - al.size.x / 2.0,
                                    text_resp.rect.min.y + 15.0,
                                ),
                                &al,
                                pal.text_tertiary,
                            );
                        }
                    }
                    if text_resp.clicked() && cur.is_some() {
                        nav_clicked = Some(F_NOWPLAYING);
                    }
                    ui.space(6.0);
                    // Seek strip + elapsed/total row.
                    ui.horizontal_centered(|ui| {
                        let sctx = self.seek_ctx(pal.calm);
                        let seek = crate::seek_bar::seek_line(
                            ui,
                            &pal,
                            &mut self.seek_secs,
                            dur,
                            content_w,
                            22.0,
                            false,
                            &sctx,
                        );
                        self.seek_dragging = seek.dragging;
                        vp_seek_live =
                            crate::player_ui::throttle_seek(self.last_scrub_seek, seek.live);
                        if let Some(s) = seek.released {
                            vp_seek_req = Some(s);
                        }
                    });
                    ui.space(3.0);
                    // Both labels only when the rail column can hold them:
                    // "2:34"+"5:16" overlapped into "2:345:16" at 44pt.
                    let elapsed = crate::track::format_time(self.seek_secs as u32);
                    let total = crate::track::format_time(dur as u32);
                    if content_w >= 56.0 {
                        ui.horizontal(|ui| {
                            ui.caption(&elapsed);
                            ui.horizontal_right(|ui| {
                                ui.caption(&total);
                            });
                        });
                    } else {
                        ui.horizontal_centered(|ui| {
                            ui.caption(&elapsed);
                        });
                    }
                    ui.space(8.0);
                    // Play / pause: the one big, easy target (shared
                    // morph button; dimmed + disabled with no track).
                    ui.horizontal_centered(|ui| {
                        let motion = self.motion();
                        let b = crate::player_ui::play_button(
                            ui,
                            &pal,
                            &motion,
                            "rail-play-morph",
                            playing,
                            cur.is_some(),
                            36.0,
                            36.0,
                        );
                        if b.clicked() {
                            vp_play = true;
                        }
                    });
                    ui.space(4.0);
                    // Previous / next (shared guarded step buttons).
                    let pair_btn = (content_w / 2.0).floor().clamp(18.0, 28.0);
                    ui.horizontal_centered(|ui| {
                        if crate::player_ui::step_button(
                            ui,
                            &pal,
                            can_prev,
                            Icon::Backward,
                            "Previous",
                            pair_btn,
                            16.0,
                        )
                        .clicked()
                        {
                            vp_prev = true;
                        }
                        if crate::player_ui::step_button(
                            ui,
                            &pal,
                            can_next,
                            Icon::Forward,
                            "Next",
                            pair_btn,
                            16.0,
                        )
                        .clicked()
                        {
                            vp_next = true;
                        }
                    });
                    ui.space(4.0);
                    if show_retry {
                        // Failed playback: Retry takes this row (same
                        // height, so the reserved rail zone never grows
                        // and nothing clips) while shuffle/repeat pause.
                        ui.horizontal_centered(|ui| {
                            if ui.add(Button::new("Retry").small().prominent()).clicked() {
                                vp_retry = true;
                            }
                        });
                    } else {
                        // Shuffle / repeat (shared buttons, repeat-one
                        // badge included).
                        ui.horizontal_centered(|ui| {
                            let view = crate::player_ui::TransportView {
                                shuffle: self.library.shuffle,
                                repeat_active: self.library.repeat || self.library.repeat_all,
                                repeat_one: self.library.repeat,
                                can_prev,
                                can_next,
                                has_current: cur.is_some(),
                                playing,
                            };
                            if crate::player_ui::shuffle_button(
                                ui,
                                &pal,
                                view.shuffle,
                                pair_btn,
                                15.0,
                            )
                            .clicked()
                            {
                                vp_shuffle = true;
                            }
                            if crate::player_ui::repeat_button(ui, &pal, &view, pair_btn, 15.0)
                                .clicked()
                            {
                                vp_repeat = true;
                            }
                        });
                    }
                    ui.space(6.0);
                    ui.opacity = 1.0;
                }
            });

        if let Some(folder) = nav_clicked {
            self.folder = folder;
        }
        if let Some(i) = playlist_clicked {
            self.folder = F_PLAYLIST_BASE + i;
        }
        if new_playlist {
            // First free number: deleting "Playlist 2" must not make the
            // next new one collide with an existing name.
            let mut n = self.library.playlists.len() + 1;
            while self
                .library
                .playlists
                .iter()
                .any(|p| p.name == format!("Playlist {n}"))
            {
                n += 1;
            }
            let name = format!("Playlist {n}");
            self.library.playlists.push(crate::library::Playlist {
                name,
                tracks: Vec::new(),
            });
            self.folder = F_PLAYLIST_BASE + self.library.playlists.len() - 1;
            self.save_library();
        }
        // Vertical rail player actions.
        if vp_play {
            self.toggle_playback();
        }
        if vp_retry {
            self.retry_failed_track();
        }
        if vp_next {
            self.next_track(true);
        }
        if vp_prev {
            self.prev_track();
        }
        if vp_shuffle {
            self.toggle_shuffle();
        }
        if vp_repeat {
            self.cycle_repeat();
        }
        crate::player_ui::apply_seek(self, vp_seek_live, vp_seek_req);
    }

    fn nav_items(&self) -> [(usize, &'static str); 5] {
        [
            (F_HOME, "Home"),
            (F_SEARCH, "Search"),
            (F_NOWPLAYING, "Now Playing"),
            (F_QUEUE, "Queue"),
            (F_LYRICS, "Lyrics"),
        ]
    }
}
