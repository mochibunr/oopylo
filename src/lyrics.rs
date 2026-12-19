use std::rc::Rc;
use std::time::Duration;

use rust_glass::prelude::*;
use rust_glass::text::TextLayout;
use rust_glass::widgets::scroll::{scroll_offset, set_scroll_offset};

use crate::rows::{
    draw_repeat_glyph, draw_shuffle_glyph, plain_icon_button, seek_line, RowAction, RowKind,
};
use crate::track::{format_time, LyricLine, LyricsData};
use crate::transport::Transport;
use crate::views::empty_state;
use crate::OopyloApp;

struct Token {
    text: String,
    start: f64,
    end: f64,
}

struct LineLayout {
    height: f32,
    /// Shared wrapped rows (cached across frames; Rc makes the share cheap).
    rows: Rc<Vec<Vec<Token>>>,
    /// Animated drawn font size, row height and opacity (they ease between
    /// active and inactive instead of snapping).
    size: f32,
    row_h: f32,
    alpha: f32,
    /// This line has per-word timings and the word-by-word setting is on.
    word_timed: bool,
}

/// Wrapped lyric rows cached per (track, column width, line count, word
/// setting). Re-wrapping every frame while the sidebar springs was the
/// source of the choppiness on F.
pub(crate) struct LyricsWrapCache {
    video_id: String,
    text_w: u32,
    /// Font-size scale the rows were wrapped at (bits of the f32 scale).
    /// Omitting it served stale breaks after a size change: the active
    /// line, painted at the new size, overflowed the column.
    scale: u32,
    lines_len: usize,
    word: bool,
    rows: Vec<(Rc<Vec<Vec<Token>>>, bool)>,
}

fn wrap_tokens(
    ui: &mut Ui,
    tokens: Vec<(String, f64, f64)>,
    style: &TextStyle,
    max_w: f32,
    space_w: f32,
) -> Vec<Vec<Token>> {
    let mut rows: Vec<Vec<Token>> = Vec::new();
    let mut row: Vec<Token> = Vec::new();
    let mut row_w = 0.0f32;
    for (text, start, end) in tokens {
        let w = ui.layout_text(&text, style).size.x;
        if !row.is_empty() && row_w + space_w + w > max_w {
            rows.push(std::mem::take(&mut row));
            row_w = 0.0;
        }
        if !row.is_empty() {
            row_w += space_w;
        }
        row_w += w;
        row.push(Token { text, start, end });
    }
    if !row.is_empty() {
        rows.push(row);
    }
    if rows.is_empty() {
        rows.push(Vec::new());
    }
    rows
}

/// (font size, row height, gap after line, alpha) by distance from the
/// current line: lines scale and fade with distance, Apple Music style.
/// `scale` comes from the Lyrics font-size setting.
fn line_metrics(dist: usize, scale: f32) -> (f32, f32, f32, f32) {
    let (size, row, gap, alpha) = match dist {
        0 => (32.0, 46.0, 18.0, 1.0),
        1 => (24.0, 34.0, 10.0, 0.5),
        2 => (21.0, 30.0, 8.0, 0.42),
        _ => (19.0, 27.0, 8.0, 0.4),
    };
    (size * scale, row * scale, gap * scale, alpha)
}

impl OopyloApp {
    /// Lyrics are painted white only when the dark blurred-artwork backdrop
    /// is actually behind them; otherwise they follow the theme.
    fn lyrics_on_dark(&self) -> bool {
        self.settings.appearance.show_art_backdrop
            && self
                .current_track
                .as_ref()
                .map(|t| self.artwork.contains_key(&t.video_id))
                .unwrap_or(false)
    }

    /// Lyrics page. Wide windows use the full-screen-player pair:
    /// large art on the left, lyrics on the right. Narrow windows show
    /// the lyrics panel alone. The blurred backdrop is drawn by the
    /// caller; text scrolls under the floating bars via insets.
    pub(crate) fn draw_lyrics(&mut self, ui: &mut Ui, top: f32, bottom: f32) {
        self.request_lyrics_if_needed();
        let Some(_cur) = self.current_track.clone() else {
            ui.space(top);
            empty_state(
                ui,
                "Nothing playing",
                "Play a song, then its lyrics will appear here.",
                None,
            );
            return;
        };
        let page = ui.max_rect;
        // Controls flow up under the artwork while immersive (the floating
        // player is hidden, so its buttons migrate here on a spring).
        let ct = ui.ctx.animate(
            Id::new("lyrics-controls"),
            if self.lyrics_immersive { 1.0 } else { 0.0 },
            rust_glass::animation::Tuning::new(0.45, 0.7),
        );
        let body_bottom = bottom + 76.0 * ct;
        if page.width() > 820.0 {
            let art_col = (page.width() * 0.30).clamp(220.0, 340.0);
            let art_area = rect(page.min.x, page.min.y, art_col, page.height());
            let panel = rect(
                page.min.x + art_col + 8.0,
                page.min.y,
                page.width() - art_col - 8.0,
                page.height(),
            );
            self.draw_lyrics_art(ui, art_area, top, ct);
            ui.in_rect("lyrics-panel", panel, |ui| {
                self.draw_lyrics_body(ui, top, body_bottom)
            });
        } else {
            self.draw_lyrics_body(ui, top, body_bottom);
            let t_rect = rect(
                page.min.x + 12.0,
                page.max.y - bottom - 72.0,
                page.width() - 24.0,
                64.0,
            );
            ui.in_rect("lyrics-transport-narrow", t_rect, |ui| {
                self.draw_lyrics_transport(ui, t_rect.width(), ct, false);
            });
        }
    }

    /// Transport for immersive lyrics: the floating player's controls
    /// (shuffle, prev, play, next, repeat, queue, seek) slide in under the
    /// artwork. `t` is the 0..1 appearance spring from `draw_lyrics`.
    fn draw_lyrics_transport(&mut self, ui: &mut Ui, width: f32, t: f32, wide: bool) {
        if t < 0.02 {
            return;
        }
        let pal = self.palette();
        let on_dark = self.lyrics_on_dark();
        let dur = self
            .current_track
            .as_ref()
            .and_then(|tr| tr.duration_secs)
            .map(|s| s as f32)
            .or_else(|| self.audio.total_duration().map(|d| d.as_secs_f32()))
            .unwrap_or(0.0)
            .max(1.0);
        let base = if on_dark {
            Color::WHITE
        } else {
            pal.text_primary
        };
        let dim = if on_dark {
            Color::WHITE.alpha(0.55)
        } else {
            pal.text_tertiary
        };
        let tint = |active: bool, hov: bool, held: bool| {
            if active {
                pal.accent
            } else if hov || held {
                base
            } else {
                dim
            }
        };
        let playing = matches!(self.transport.state, Transport::Playing | Transport::Buffering);
        let repeat_active = self.library.repeat || self.library.repeat_all;
        let repeat_one = self.library.repeat;
        let repeat_tip = if self.library.repeat {
            "Repeat: one"
        } else if self.library.repeat_all {
            "Repeat: all"
        } else {
            "Repeat: off"
        };
        let mut act_prev = false;
        let mut act_toggle = false;
        let mut act_next = false;
        let mut act_shuffle = false;
        let mut act_repeat = false;
        let mut act_queue = false;
        let mut seek_req: Option<f32> = None;
        let mut seek_live: Option<f32> = None;
        let mut volume_changed = false;
        let mut toggle_mute = false;
        let can_prev = self.can_go_previous();
        let can_next = self.can_go_next();
        let has_current = self.current_track.is_some();
        let offset = (1.0 - t) * 48.0;
        ui.opacity = t.clamp(0.0, 1.0);
        ui.space(offset.max(0.0) * 0.4);
        ui.horizontal_centered(|ui| {
            ui.spacing = 6.0;
            // Volume button on the outer left edge (mirroring Queue on the far
            // right) so Play/Pause stays perfectly centered (3 left, 3 right).
            let muted = self.library.volume <= 0.001;
            let vol_tip = if muted { "Volume (muted)" } else { "Volume" };
            let vb = plain_icon_button(ui, vec2(30.0, 30.0), vol_tip, |p, c, hov, held| {
                p.icon(c, 17.0, Icon::Volume, tint(false, hov, held));
                if muted {
                    p.line(
                        vec2(c.x - 6.0, c.y + 6.0),
                        vec2(c.x + 6.0, c.y - 6.0),
                        1.8,
                        pal.accent,
                    );
                }
            });
            let vol_pid = vb.id.with("vol-pop");
            if vb.clicked() {
                ui.ctx.set(vol_pid, vb.rect.center());
                crate::rows::open_menu(ui.ctx, vol_pid);
            }
            let vol_anchor = Rect {
                min: vec2(vb.rect.min.x, vb.rect.min.y - 8.0),
                max: vec2(vb.rect.max.x, vb.rect.min.y - 8.0),
            };
            popup(ui.ctx, vol_pid, vol_anchor, 196.0, |ui| {
                ui.horizontal(|ui| {
                    let pct = format!("{}%", (self.library.volume * 100.0).round() as u32);
                    ui.caption(&pct);
                    ui.horizontal_right(|ui| {
                        let mlabel = if muted { "Unmute" } else { "Mute" };
                        if ui.add(Button::new(mlabel).small()).clicked() {
                            toggle_mute = true;
                        }
                    });
                });
                let sr = ui.add(Slider::new(&mut self.library.volume, 0.0..=1.0).width(168.0));
                if sr.changed() {
                    volume_changed = true;
                }
            });
            let sh = plain_icon_button(ui, vec2(30.0, 30.0), "Shuffle", |p, c, hov, held| {
                draw_shuffle_glyph(p, c, 17.0, tint(self.library.shuffle, hov, held));
            });
            if sh.clicked() {
                act_shuffle = true;
            }
            ui.add_enabled(can_prev, |ui| {
                let r = plain_icon_button(ui, vec2(30.0, 30.0), "Previous", |p, c, hov, held| {
                    p.icon(c, 17.0, Icon::Backward, tint(false, hov, held));
                });
                if r.clicked() {
                    act_prev = true;
                }
            });
            ui.add_enabled(has_current, |ui| {
                let r = plain_icon_button(
                    ui,
                    vec2(36.0, 36.0),
                    if playing { "Pause" } else { "Play" },
                    |p, c, hov, held| {
                        let bg = if hov || held {
                            pal.accent.fade(0.88)
                        } else {
                            pal.accent
                        };
                        p.fill(
                            rect(c.x - 16.0, c.y - 16.0, 32.0, 32.0),
                            Corner::Circular(16.0),
                            bg,
                        );
                        p.icon(
                            c,
                            15.0,
                            if playing { Icon::Pause } else { Icon::Play },
                            pal.on_accent,
                        );
                    },
                );
                if r.clicked() {
                    act_toggle = true;
                }
            });
            ui.add_enabled(can_next, |ui| {
                let r = plain_icon_button(ui, vec2(30.0, 30.0), "Next", |p, c, hov, held| {
                    p.icon(c, 17.0, Icon::Forward, tint(false, hov, held));
                });
                if r.clicked() {
                    act_next = true;
                }
            });
            let one_layout = ui.layout_text("1", &TextStyle::new(8.0).weight(Weight::Semibold));
            let rp = plain_icon_button(ui, vec2(30.0, 30.0), repeat_tip, |p, c, hov, held| {
                draw_repeat_glyph(p, c, 17.0, tint(repeat_active, hov, held));
                if repeat_one {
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
            });
            if rp.clicked() {
                act_repeat = true;
            }
            let q = plain_icon_button(ui, vec2(30.0, 30.0), "Queue", |p, c, hov, held| {
                p.icon(c, 17.0, Icon::Layers, tint(false, hov, held));
            });
            if q.clicked() {
                act_queue = true;
            }
        });
        ui.space(2.0);
        ui.horizontal_centered(|ui| {
            ui.caption(&format_time(self.seek_secs as u32));
            ui.space(6.0);
            let w = (width - 100.0).clamp(120.0, 420.0);
            let seek = seek_line(ui, &mut self.seek_secs, dur, w);
            self.seek_dragging = seek.dragging;
            if let Some(s) = seek.live {
                if (s - self.last_scrub_seek).abs() >= 2.0 {
                    seek_live = Some(s);
                }
            }
            if let Some(s) = seek.released {
                seek_req = Some(s);
            }
            ui.space(6.0);
            ui.caption(&format_time(dur as u32));
        });
        ui.opacity = 1.0;
        if toggle_mute {
            if self.library.volume > 0.001 {
                self.prev_volume = self.library.volume;
                self.set_volume(0.0);
            } else {
                self.set_volume(self.prev_volume.max(0.25));
            }
        }
        if volume_changed {
            let v = self.library.volume;
            self.audio.set_volume(v);
        }
        if act_shuffle {
            self.toggle_shuffle();
        }
        if act_repeat {
            self.cycle_repeat();
        }
        if act_prev {
            self.prev_track();
        }
        if act_toggle {
            self.toggle_playback();
        }
        if act_next {
            self.next_track(true);
        }
        if act_queue {
            if self.lyrics_immersive && wide {
                self.lyrics_queue_open = !self.lyrics_queue_open;
            } else {
                // Narrow immersive has no drawer space; the button goes to
                // the Queue page instead of toggling an invisible flag.
                self.folder = crate::F_QUEUE;
            }
        }
        if let Some(s) = seek_live {
            self.last_scrub_seek = s;
            if self.transport.state != Transport::Ended {
                let _ = self.audio.seek(Duration::from_secs_f32(s.max(0.0)));
            }
        }
        if seek_req.is_some() {
            self.last_scrub_seek = 0.0;
        }
        if let Some(s) = seek_req {
            let d = Duration::from_secs_f32(s.max(0.0));
            if self.transport.state == Transport::Ended {
                self.seek_ended(d);
            } else if let Err(e) = self.audio.seek(d) {
                self.status = e;
            }
        }
    }

    /// Big artwork + title/artist/album beside the lyrics column.
    fn draw_lyrics_art(&mut self, ui: &mut Ui, area: Rect, top: f32, controls_t: f32) {
        let Some(cur) = self.current_track.clone() else {
            return;
        };
        let on_dark = self.lyrics_on_dark();
        let pal = self.palette();
        let main_text = if on_dark {
            Color::WHITE
        } else {
            pal.text_primary
        };
        let pad = 26.0;
        let art = (area.width() - pad * 2.0)
            .min(area.height() * 0.40)
            .clamp(140.0, 360.0);
        let art_rect = rect(
            area.center().x - art / 2.0,
            // Center the art+metadata block in the column instead of pinning
            // it to the top.
            area.min.y + (((area.height() - (art + 78.0)) / 2.0).max(top + 8.0)),
            art,
            art,
        );
        {
            let mut p = ui.painter();
            match self.hero_or_art(&cur.video_id) {
                Some(id) => {
                    p.shadow(
                        art_rect,
                        Corner::Radius(18.0),
                        30.0,
                        Color::BLACK.alpha(0.5),
                    );
                    p.image(
                        art_rect,
                        Corner::Radius(18.0),
                        id,
                        rect(0.0, 0.0, 1.0, 1.0),
                        Color::WHITE,
                    );
                }
                None => {
                    p.fill(
                        art_rect,
                        Corner::Radius(18.0),
                        if on_dark {
                            Color::WHITE.alpha(0.08)
                        } else {
                            pal.surface_raised
                        },
                    );
                    p.icon(
                        art_rect.center(),
                        art * 0.25,
                        Icon::Music,
                        if on_dark {
                            Color::WHITE.alpha(0.6)
                        } else {
                            pal.text_tertiary
                        },
                    );
                }
            }
        }
        let max_chars = (area.width() / 7.5) as usize;
        let tl = ui.layout_text(
            &crate::rows::truncate(&cur.title, max_chars),
            &TextStyle::new(20.0).weight(Weight::Semibold),
        );
        let al = ui.layout_text(
            &crate::rows::truncate(&cur.artist, max_chars),
            &TextStyle::new(13.0),
        );
        let album_layout =
            cur.album.as_ref().filter(|a| !a.is_empty()).map(|a| {
                ui.layout_text(&crate::rows::truncate(a, max_chars), &TextStyle::new(11.0))
            });
        let ty = art_rect.max.y + 22.0;
        {
            let mut p = ui.painter();
            // Centered under the artwork.
            p.text(vec2(area.center().x - tl.size.x / 2.0, ty), &tl, main_text);
            p.text(
                vec2(area.center().x - al.size.x / 2.0, ty + 26.0),
                &al,
                pal.accent,
            );
            if let Some(gl) = album_layout {
                p.text(
                    vec2(area.center().x - gl.size.x / 2.0, ty + 46.0),
                    &gl,
                    main_text.alpha(0.55),
                );
            }
        }
        // In immersive mode the player is hidden; its controls flow up here,
        // anchored under the artwork metadata (the art is painted at absolute
        // coordinates, so the controls need an explicit rect too).
        let ctrl = rect(
            art_rect.min.x - 8.0,
            ty + 64.0,
            art_rect.width() + 16.0,
            76.0,
        );
        ui.in_rect("lyrics-transport", ctrl, |ui| {
            self.draw_lyrics_transport(ui, ctrl.width(), controls_t, true);
        });
        // Inline queue drawer under the controls, on its own liquid spring.
        // Immersive-only: in the normal view its toggle button is hidden,
        // so a stuck-open flag would strand a drawer with no way to close.
        if self.lyrics_immersive {
            self.draw_lyrics_queue(ui, ctrl.min.x, ctrl.max.y + 4.0, ctrl.width());
        }
    }

    /// Compact queue list under the immersive lyrics controls (opened by
    /// the queue button). Height and opacity spring open/closed. Rows can be
    /// dragged (reorder) and removed on hover, like the Queue page.
    fn draw_lyrics_queue(&mut self, ui: &mut Ui, x: f32, y: f32, width: f32) {
        let pal = self.palette();
        let base = if self.lyrics_on_dark() {
            Color::WHITE
        } else {
            pal.text_primary
        };
        let open_t = ui.ctx.animate(
            Id::new("lyrics-queue-open"),
            if self.lyrics_queue_open { 1.0 } else { 0.0 },
            rust_glass::animation::Tuning::new(0.5, 0.72),
        );
        if open_t < 0.02 {
            return;
        }
        let start = self.queue_pos.map(|p| p + 1).unwrap_or(0);
        let items = self.library.queue.len().saturating_sub(start);
        let target_h = (items.min(3) as f32 * 30.0 + 10.0).clamp(40.0, 110.0);
        let h = (target_h * open_t).max(4.0);
        let area = rect(x - 8.0, y, width + 16.0, h);
        let mut play: Option<usize> = None;
        let mut remove: Option<usize> = None;
        let mut row_action: Option<(usize, RowAction)> = None;
        let mut move_to: Option<(usize, usize)> = None;
        let mut drag_action: Option<(usize, RowAction)> = None;
        self.queue_centers.clear();
        ui.in_rect("lyrics-queue", area, |ui| {
            ui.opacity = open_t.clamp(0.0, 1.0);
            ScrollArea::new()
                .id("lyrics-queue-inline")
                .height(h)
                .fade(10.0, 10.0)
                .show(ui, |ui| {
                    if items == 0 {
                        ui.caption("Nothing queued after this song.");
                    }
                    let drag_preview = self.queue_drag_target();
                    for qi in start..self.library.queue.len() {
                        let top_y = ui.next_pos().y;
                        self.queue_centers.push((qi, top_y + 15.0));
                        let drop_above = matches!(drag_preview, Some((from, to)) if to == qi && to < from);
                        let drop_below = matches!(drag_preview, Some((from, to)) if to == qi && to > from);
                        if drop_above {
                            let x0 = ui.next_pos().x;
                            let w = ui.available_width();
                            let mut p = ui.painter();
                            p.fill(rect(x0 + 6.0, top_y - 1.0, (w - 12.0).max(20.0), 2.0), Corner::Circular(1.0), pal.accent);
                            p.fill(rect(x0 + 2.0, top_y - 3.5, 6.0, 6.0), Corner::Circular(3.0), pal.accent);
                        }
                        let is_dragged = self.drag_idx == Some(qi);
                        if is_dragged {
                            ui.opacity = 0.45;
                        }
                        let key = crate::views::row_key(
                            RowKind::Queue,
                            qi,
                            &self.library.queue[qi].video_id,
                        );
                        let mut row_hovered = false;
                        ui.horizontal(|ui| {
                            // Drag handle strip.
                            let hresp = ui.allocate_response(vec2(14.0, 30.0), Sense::Drag);
                            if hresp.hovered() || hresp.held {
                                ui.ctx.cursor = rust_glass::context::Cursor::Grab;
                                row_hovered = true;
                                self.hover_key = Some(key);
                            }
                            if hresp.released {
                                drag_action = Some((qi, RowAction::DragReleased));
                            } else if hresp.pressed {
                                drag_action = Some((qi, RowAction::DragPressed));
                            } else if hresp.held {
                                drag_action = Some((qi, RowAction::DragMoved(hresp.delta.y)));
                            }
                            {
                                let mut p = ui.painter();
                                let c = hresp.rect.center();
                                let col =
                                    pal.text_tertiary
                                        .fade(if hresp.hovered() { 1.0 } else { 0.6 });
                                for dx in [-2.0f32, 2.0] {
                                    for dy in [-4.0f32, 0.0, 4.0] {
                                        p.fill(
                                            rect(c.x + dx - 1.1, c.y + dy - 1.1, 2.2, 2.2),
                                            Corner::Circular(1.1),
                                            col,
                                        );
                                    }
                                }
                            }
                            let t = &self.library.queue[qi];
                            let row_w = (ui.available_width() - 26.0).max(60.0);
                            let resp = ui.allocate_response(vec2(row_w, 30.0), Sense::Click);
                            let r = resp.rect;
                            if resp.hovered() {
                                ui.painter().fill(r, Corner::Radius(6.0), pal.hover);
                            }
                            let art = self.artwork.get(&t.video_id).copied();
                            let title = crate::rows::truncate(
                                &t.title,
                                ((r.width() - 44.0) / 6.2).clamp(6.0, 60.0) as usize,
                            );
                            let tl = ui.layout_text(&title, &TextStyle::new(12.0));
                            let mut p = ui.painter();
                            let ar = rect(r.min.x + 2.0, r.center().y - 9.0, 18.0, 18.0);
                            match art {
                                Some(id) => p.image(
                                    ar,
                                    Corner::Radius(4.0),
                                    id,
                                    rect(0.0, 0.0, 1.0, 1.0),
                                    Color::WHITE,
                                ),
                                None => {
                                    p.fill(ar, Corner::Radius(4.0), pal.surface_raised);
                                    p.icon(ar.center(), 9.0, Icon::Music, pal.text_tertiary);
                                }
                            }
                            p.text(
                                vec2(r.min.x + 26.0, r.center().y - tl.size.y / 2.0),
                                &tl,
                                base,
                            );
                            if resp.hovered() {
                                self.hover_key = Some(key);
                                row_hovered = true;
                            }
                            if resp.clicked() {
                                play = Some(qi);
                            }
                            // Right-click: everything the drag can do, reliably.
                            let favored = self
                                .library
                                .favorites
                                .iter()
                                .any(|f| f.video_id == t.video_id);
                            let downloaded = self.library.is_downloaded(&t.video_id);
                            let track_id = t.video_id.clone();
                            crate::rows::context_menu_one(ui.ctx, &resp, 230.0, |ui| {
                                if ui.add(MenuItem::new("Play").icon(Icon::Play)).clicked() {
                                    play = Some(qi);
                                }
                                if qi > start && ui.add(MenuItem::new("Move up")).clicked() {
                                    move_to = Some((qi, qi - 1));
                                }
                                if qi + 1 < self.library.queue.len()
                                    && ui.add(MenuItem::new("Move down")).clicked()
                                {
                                    move_to = Some((qi, qi + 1));
                                }
                                ui.separator();
                                let fav_label = if favored {
                                    "Remove from favorites"
                                } else {
                                    "Add to favorites"
                                };
                                if ui.add(MenuItem::new(fav_label).icon(Icon::Heart)).clicked() {
                                    row_action = Some((qi, RowAction::ToggleFavorite));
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
                                    row_action = Some((qi, RowAction::ToggleDownload));
                                }
                                if ui.add(MenuItem::new("Copy link")).clicked() {
                                    ui.ctx.copy_text(format!(
                                        "https://music.youtube.com/watch?v={track_id}"
                                    ));
                                }
                                ui.separator();
                                if ui
                                    .add(
                                        MenuItem::new("Remove from queue")
                                            .icon(Icon::Trash)
                                            .destructive(),
                                    )
                                    .clicked()
                                {
                                    row_action = Some((qi, RowAction::Remove));
                                }
                            });
                            // A menu closes once it has done its job.
                            if play == Some(qi) || move_to.is_some() || row_action.is_some() {
                                ui.ctx.set_popup(resp.id.with("ctx"), false);
                            }
                            // Show the remove button while the pointer is on the
                            // row OR on the button itself (persisted hover, or the
                            // button vanishes just as you reach it).
                            if row_hovered || self.hover_key == Some(key) {
                                let x = plain_icon_button(
                                    ui,
                                    vec2(24.0, 24.0),
                                    "Remove from queue",
                                    |p, c, hov, held| {
                                        let a = if hov || held { 1.0 } else { 0.6 };
                                        p.icon(c, 12.0, Icon::Close, pal.text_secondary.fade(a));
                                    },
                                );
                                if x.hovered() {
                                    self.hover_key = Some(key);
                                    row_hovered = true;
                                }
                                if x.clicked() {
                                    remove = Some(qi);
                                }
                            }
                        });
                        if is_dragged {
                            ui.opacity = 1.0;
                        }
                        if drop_below {
                            let bot_y = ui.next_pos().y;
                            let x0 = ui.next_pos().x;
                            let w = ui.available_width();
                            let mut p = ui.painter();
                            p.fill(rect(x0 + 6.0, bot_y - 1.0, (w - 12.0).max(20.0), 2.0), Corner::Circular(1.0), pal.accent);
                            p.fill(rect(x0 + 2.0, bot_y - 3.5, 6.0, 6.0), Corner::Circular(3.0), pal.accent);
                        }
                        if !row_hovered && self.hover_key == Some(key) {
                            self.hover_key = None;
                        }
                    }
                });
        });
        if let Some((qi, action)) = drag_action {
            self.apply_row_action(RowKind::Queue, qi, action);
        }
        if let Some((from, to)) = move_to {
            self.queue_move(from, to);
        }
        if let Some((qi, action)) = row_action {
            self.apply_row_action(RowKind::Queue, qi, action);
        }
        if let Some(qi) = remove {
            self.apply_row_action(RowKind::Queue, qi, RowAction::Remove);
        }
        if let Some(qi) = play {
            if let Some(track) = self.library.queue.get(qi).cloned() {
                self.queue_pos = Some(qi);
                self.start_track(track, true);
            }
        }
    }

    fn draw_lyrics_body(&mut self, ui: &mut Ui, top: f32, bottom: f32) {
        if self.lyrics_loading && self.lyrics_data.is_none() {
            ui.space(top);
            ui.horizontal_centered(|ui| {
                ui.spinner();
                ui.label("Finding lyrics...");
            });
            return;
        }

        let Some(data) = self.lyrics_data.clone() else {
            ui.space(top);
            empty_state(
                ui,
                "No lyrics found",
                "Try another recording of this song.",
                None,
            );
            return;
        };
        match &*data {
            LyricsData::Instrumental => {
                ui.space(top);
                empty_state(ui, "Instrumental", "This track has no lyrics.", None);
            }
            LyricsData::Plain(text) => {
                ScrollArea::new()
                    .id("lyrics-plain")
                    .insets(top, bottom)
                    .fade(24.0, 24.0)
                    .show(ui, |ui| {
                        for line in text.lines() {
                            if line.is_empty() {
                                ui.space(14.0);
                            } else {
                                ui.label(line);
                            }
                        }
                    });
            }
            LyricsData::Timed(lines) => {
                self.draw_timed_lyrics(ui, lines, top, bottom);
            }
        }
    }

    fn draw_timed_lyrics(&mut self, ui: &mut Ui, lines: &[LyricLine], top: f32, bottom: f32) {
        let viewport_h = ui.available_height();
        let eff = self.audio.position().as_secs_f64() + self.library.lyrics_offset as f64;
        let cur_idx = lines.iter().rposition(|l| l.start <= eff);
        let first_start = lines.first().map(|l| l.start).unwrap_or(0.0);
        let intro_dots = cur_idx.is_none() && eff < first_start;
        let gap_dots = match cur_idx {
            Some(i) => {
                let cur = &lines[i];
                match lines.get(i + 1) {
                    Some(next) => eff - cur.start > 3.0 && next.start - eff > 3.0,
                    None => false,
                }
            }
            None => false,
        };
        // Side margin so long lines never touch the window edge, and a
        // comfortable measure cap outside immersive mode. Immersive lyrics
        // use the whole width (they are the only thing on screen).
        let margin = 28.0f32;
        let col_w = (ui.available_width() - margin * 2.0).max(200.0);
        let text_w = if self.lyrics_immersive {
            col_w
        } else {
            col_w.min(560.0)
        };
        let text_scale = self.settings.lyrics.size.scale();
        let word_setting = self.settings.lyrics.word_by_word;
        let on_dark = self.lyrics_on_dark();
        let pal = self.palette();
        let main_text = if on_dark {
            Color::WHITE
        } else {
            pal.text_primary
        };
        let pending_text = if on_dark {
            Color::gray(0.4)
        } else {
            pal.text_secondary
        };

        // Precompute wrapped layouts. Wrapping is measured at ONE fixed
        // reference style (the active line's), so a line breaks in the same
        // place whether it is active or inactive: the inactive text shows
        // the truth. Only the drawn font size changes with distance.
        let dist_of = |i: usize| match cur_idx {
            Some(c) => i.abs_diff(c),
            None => i + 2,
        };
        let (ref_size, _, _, _) = line_metrics(0, text_scale);
        let ref_style = TextStyle::new(ref_size).weight(Weight::Bold);
        let ref_space_w = ui.layout_text(" ", &ref_style).size.x;
        // Wrapped rows are cached per (track, width, line count, word
        // setting): while the sidebar springs, the width changes every
        // frame and re-shaping all the text was the choppiness on F.
        // The width is quantized to 16pt steps so the cache still hits
        // mid-animation; a <16pt difference never changes a row break
        // visibly, and painting re-lays tokens at the drawn size anyway.
        let wrap_w = ((text_w / 16.0).round() * 16.0).max(160.0);
        let cache_id = self
            .current_track
            .as_ref()
            .map(|t| t.video_id.clone())
            .unwrap_or_default();
        let cache_hit = self
            .lyrics_wrap_cache
            .as_ref()
            .map(|c| {
                c.video_id == cache_id
                    && c.text_w == wrap_w.to_bits()
                    && c.scale == text_scale.to_bits()
                    && c.lines_len == lines.len()
                    && c.word == word_setting
            })
            .unwrap_or(false);
        let wrapped: Vec<(Rc<Vec<Vec<Token>>>, bool)> = if cache_hit {
            self.lyrics_wrap_cache.as_ref().unwrap().rows.clone()
        } else {
            let mut all = Vec::with_capacity(lines.len());
            for line in lines {
                let word_timed = word_setting && !line.words.is_empty();
                let tokens: Vec<(String, f64, f64)> = if word_timed {
                    line.words
                        .iter()
                        .enumerate()
                        .filter(|(_, w)| !w.text.trim().is_empty())
                        .map(|(wi, w)| {
                            let end = line
                                .words
                                .get(wi + 1)
                                .map(|n| n.start)
                                .unwrap_or(w.start + 1.0);
                            (w.text.trim().to_string(), w.start, end)
                        })
                        .collect()
                } else {
                    line.text
                        .split_whitespace()
                        .map(|w| (w.to_string(), line.start, line.start))
                        .collect()
                };
                let rows = Rc::new(wrap_tokens(ui, tokens, &ref_style, wrap_w, ref_space_w));
                all.push((rows, word_timed));
            }
            self.lyrics_wrap_cache = Some(LyricsWrapCache {
                video_id: cache_id,
                text_w: wrap_w.to_bits(),
                scale: text_scale.to_bits(),
                lines_len: lines.len(),
                word: word_setting,
                rows: all.clone(),
            });
            all
        };
        let dots_h = 44.0;
        let mut layouts: Vec<LineLayout> = Vec::with_capacity(lines.len());
        for (i, (rows, word_timed)) in wrapped.iter().enumerate() {
            let dist = dist_of(i);
            let act = ui.ctx.animate(
                Id::new(("lyric-act", i)),
                if dist == 0 { 1.0 } else { 0.0 },
                rust_glass::animation::Tuning::new(0.22, 1.0),
            );
            // Only the opacity eases: size and row height stay fixed, so the
            // page does not swim when the active line changes.
            let (size, row_h, gap, a0) = line_metrics(dist, text_scale);
            let alpha = a0 + (1.0 - a0) * act;
            // The gap-dots row is drawn inside this line's block, so its
            // height must be counted here or the scroll math drifts.
            let extra_dots = if gap_dots && Some(i) == cur_idx {
                dots_h
            } else {
                0.0
            };
            let height = rows.len() as f32 * row_h + gap + extra_dots;
            layouts.push(LineLayout {
                height,
                rows: Rc::clone(rows),
                size,
                row_h,
                alpha,
                word_timed: *word_timed,
            });
        }
        let cur_y: f32 = match cur_idx {
            Some(i) => {
                let mut y = if intro_dots { dots_h } else { 0.0 };
                for l in layouts.iter().take(i) {
                    y += l.height;
                }
                y
            }
            None => 0.0,
        };
        let total_h: f32 =
            layouts.iter().map(|l| l.height).sum::<f32>() + if intro_dots { dots_h } else { 0.0 };

        // Auto-scroll: keep the current line about a third from the top of
        // the VISIBLE area (between the top inset and the player); pause
        // following when the user scrolls manually.
        let visible_h = (viewport_h - top - bottom).max(120.0);
        // Space below the last line so even a late line can reach the middle
        // of the screen (the old clamp parked them at the bottom).
        let tail_space = visible_h * 0.5;
        let max_off = (top + total_h + tail_space + bottom - viewport_h).max(0.0);
        let cur_line_h = cur_idx.map(|i| layouts[i].height).unwrap_or(42.0);
        // The active line stays in the MIDDLE of the visible area for the
        // whole song (it used to ride a third from the top and drift down).
        let center_target =
            crate::transport::center_scroll(cur_y, cur_line_h, visible_h, top, max_off);
        let target = center_target;
        let mut jump = false;
        if self.lyrics_following {
            let cur_off = scroll_offset(ui, "lyrics-scroll").y;
            // Manual scroll means the USER scrolled (wheel over the view),
            // not that the scroll area clamped our target - treating the
            // clamp as manual scrolling froze following mid-song and let
            // the active line drift to the bottom.
            let wheel = ui.ctx.input.scroll.y.abs() > 0.1 || ui.ctx.input.scroll.x.abs() > 0.1;
            let over_view = ui
                .ctx
                .input
                .pointer
                .map(|p| ui.max_rect.contains(p))
                .unwrap_or(true);
            if wheel && over_view {
                self.lyrics_following = false;
            } else {
                // Glide for line changes; snap after seeks/manual jumps
                // and for an explicit jump-to-current (lands mid-screen).
                let delta = target - cur_off;
                let next = if self.lyrics_jump_center || delta.abs() > viewport_h * 0.6 {
                    target
                } else {
                    cur_off + delta.clamp(-8.0, 8.0)
                };
                if self.lyrics_jump_center && (next - target).abs() < 2.0 {
                    self.lyrics_jump_center = false;
                }
                set_scroll_offset(ui, "lyrics-scroll", vec2(0.0, next));
            }
        }

        let mut seek_target: Option<f64> = None;
        let viewport_rect = ui.max_rect;
        ScrollArea::new()
            .id("lyrics-scroll")
            .insets(top, bottom)
            .fade(24.0, 24.0)
            .show(ui, |ui| {
                // Rows are stacked edge to edge: cur_y math below assumes
                // exactly the allocated heights, and the inter-line gap is
                // already part of each line's height.
                ui.spacing = 0.0;
                if intro_dots {
                    self.draw_dots(ui, col_w, dots_h, margin, text_w);
                }
                for (i, (line, lay)) in lines.iter().zip(layouts.iter()).enumerate() {
                    let is_cur = Some(i) == cur_idx;
                    let (size, row_h, alpha) = (lay.size, lay.row_h, lay.alpha);
                    let actual_style = if is_cur {
                        TextStyle::new(size).weight(Weight::Bold)
                    } else {
                        TextStyle::new(size)
                    };
                    let line_h = if gap_dots && is_cur {
                        (lay.height - dots_h).max(0.0)
                    } else {
                        lay.height
                    };
                    let resp = ui.allocate_response(vec2(col_w, line_h), Sense::Click);
                    let r = resp.rect;
                    // Offscreen lines are allocated (scroll math needs their
                    // height) but never shaped, painted or blurred.
                    if r.max.y < viewport_rect.min.y - 80.0 || r.min.y > viewport_rect.max.y + 80.0
                    {
                        continue;
                    }
                    let space_w = ui.layout_text(" ", &actual_style).size.x;
                    // Re-layout the tokens at the drawn size. Row breaks came
                    // from the reference size, so they never move.
                    let painted: Vec<Vec<(Rc<TextLayout>, f32)>> = lay
                        .rows
                        .iter()
                        .map(|row| {
                            row.iter()
                                .map(|t| {
                                    let l = ui.layout_text(&t.text, &actual_style);
                                    let w = l.size.x;
                                    (l, w)
                                })
                                .collect()
                        })
                        .collect();
                    if resp.hovered() {
                        // Subtle hover tint over the text block only.
                        ui.painter().fill(
                            rect(
                                r.min.x + margin - 6.0,
                                r.min.y + 2.0,
                                text_w + 12.0,
                                (lay.height - 4.0).max(4.0),
                            ),
                            Corner::Radius(8.0),
                            if on_dark {
                                Color::WHITE.alpha(0.06)
                            } else {
                                pal.hover
                            },
                        );
                    }
                    let mut p = ui.painter();
                    let mut y = r.min.y + 2.0;
                    for (row, painted_row) in lay.rows.iter().zip(painted.iter()) {
                        let row_total: f32 = painted_row.iter().map(|(_, w)| *w).sum::<f32>()
                            + space_w * row.len().saturating_sub(1) as f32;
                        // Alignment is a setting: left (default), center, right.
                        let base_x = r.min.x + margin;
                        let mut x = match self.settings.lyrics.align {
                            crate::settings::LyricsAlign::Left => base_x,
                            crate::settings::LyricsAlign::Center => {
                                base_x + ((text_w - row_total) / 2.0).max(0.0)
                            }
                            crate::settings::LyricsAlign::Right => {
                                base_x + (text_w - row_total).max(0.0)
                            }
                        };
                        for (tok, (tok_layout, tok_w)) in row.iter().zip(painted_row.iter()) {
                            if is_cur && lay.word_timed {
                                if eff >= tok.end {
                                    p.text(vec2(x, y), tok_layout, main_text);
                                } else if eff >= tok.start {
                                    // Active word: pending base + sung wipe.
                                    p.text(vec2(x, y), tok_layout, pending_text);
                                    let span = (tok.end - tok.start).max(0.001);
                                    let frac = ((eff - tok.start) / span).clamp(0.0, 1.0) as f32;
                                    let saved_clip = p.clip;
                                    p.clip = rect(x, r.min.y, tok_w * frac, lay.height);
                                    p.text(vec2(x, y), tok_layout, main_text);
                                    p.clip = saved_clip;
                                } else {
                                    p.text(vec2(x, y), tok_layout, pending_text);
                                }
                            } else if is_cur {
                                p.text(vec2(x, y), tok_layout, main_text);
                            } else {
                                p.text(vec2(x, y), tok_layout, main_text.alpha(alpha));
                            }
                            x += tok_w + space_w;
                        }
                        y += row_h;
                    }
                    // Inactive lines blur with distance (cheap text smear:
                    // blur the line's own band after painting it).
                    if !is_cur {
                        let blur_r = (dist_of(i) as f32 * 1.4).min(4.0) * text_scale;
                        if blur_r > 0.4 {
                            p.blur(
                                rect(r.min.x + margin - 6.0, r.min.y, text_w + 12.0, lay.height),
                                Corner::Radius(6.0),
                                blur_r,
                            );
                        }
                    }
                    if resp.clicked() {
                        seek_target = Some(line.start);
                    }
                    if gap_dots && Some(i) == cur_idx {
                        self.draw_dots(ui, col_w, dots_h, margin, text_w);
                    }
                }
                // Room below the last line so the jump can center late lines.
                ui.space(tail_space);
            });
        if !self.lyrics_following {
            // Overlay pill just above the player scrim (in-flow rows here
            // used to poke out above the toolbar).
            let pw = 196.0;
            let ph = 36.0;
            let px = viewport_rect.min.x + ((viewport_rect.width() - pw) / 2.0).max(0.0);
            let py = viewport_rect.max.y - bottom - 52.0;
            ui.in_rect("lyrics-jump", rect(px, py, pw, ph), |ui| {
                if ui.button("Jump to current line").clicked() {
                    jump = true;
                }
            });
        }
        if jump {
            self.lyrics_following = true;
            self.lyrics_jump_center = true;
        }
        if let Some(t) = seek_target {
            let d = Duration::from_secs_f64((t - self.library.lyrics_offset as f64).max(0.0));
            if self.transport.state == Transport::Ended {
                self.seek_ended(d);
            } else if let Err(e) = self.audio.seek(d) {
                self.status = e;
            }
        }
    }

    fn draw_dots(&self, ui: &mut Ui, col_w: f32, h: f32, margin: f32, text_w: f32) {
        let resp = ui.allocate_response(vec2(col_w, h), Sense::Hover);
        let r = resp.rect;
        let t = ui.ctx.time;
        let base = if self.lyrics_on_dark() {
            Color::WHITE
        } else {
            self.palette().text_primary
        };
        let spacing = 22.0f32;
        let dot_d = 8.0f32;
        let span = 2.0 * spacing + dot_d;
        let base_x = r.min.x + margin;
        let start_x = match self.settings.lyrics.align {
            crate::settings::LyricsAlign::Left => base_x + dot_d / 2.0,
            crate::settings::LyricsAlign::Center => {
                base_x + ((text_w - span) / 2.0).max(0.0) + dot_d / 2.0
            }
            crate::settings::LyricsAlign::Right => {
                base_x + (text_w - span).max(0.0) + dot_d / 2.0
            }
        };
        let mut p = ui.painter();
        for i in 0..3 {
            let phase = (t * 2.2 - i as f64 * 0.7).sin();
            let alpha = (0.35 + 0.3 * phase).clamp(0.08, 0.85) as f32;
            let cx = start_x + i as f32 * spacing;
            let cy = r.center().y;
            p.fill(
                rect(cx - 4.0, cy - 4.0, dot_d, dot_d),
                Corner::Circular(dot_d / 2.0),
                base.alpha(alpha),
            );
        }
    }
}
