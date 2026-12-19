use std::collections::HashSet;
use std::time::Duration;

use rust_glass::prelude::*;

use crate::rows::{
    draw_repeat_glyph, draw_shuffle_glyph, plain_heart_button, plain_icon_button, seek_line,
    track_row, RowAction, RowKind,
};
use crate::track::format_time;
use crate::transport::Transport;
use crate::views::{empty_state, row_key};
use crate::{OopyloApp, F_LYRICS, F_QUEUE};

impl OopyloApp {
    /// Full-screen Now Playing: large artwork, title/artist, transport,
    /// seek + volume, favorite/lyrics, and the Up next list, all in one
    /// scroll area that slides under the floating toolbar/player bars.
    /// Returns a queue row outcome (real queue index) from Up next.
    pub(crate) fn draw_now_playing(
        &mut self,
        ui: &mut Ui,
        top: f32,
        bottom: f32,
        fav_ids: &HashSet<String>,
        playlist_names: &[String],
    ) -> Option<(usize, RowAction)> {
        let Some(cur) = self.current_track.clone() else {
            ui.space(top);
            empty_state(
                ui,
                "Nothing playing",
                "Play a song and it will show up here, big.",
                None,
            );
            return None;
        };
        let favored = fav_ids.contains(&cur.video_id);
        let pal = self.palette();
        let art_id = self.hero_or_art(&cur.video_id);
        let avail_w = ui.available_width();
        // Cap by viewport height too, so transport/seek stay visible
        // above the player without scrolling at common window sizes.
        let art_size = (avail_w * 0.38)
            .min(ui.available_height() * 0.34)
            .clamp(140.0, 320.0);
        let can_prev = self.can_go_previous();
        let can_next = self.can_go_next();
        let start = self.queue_pos.map(|p| p + 1).unwrap_or(0);

        let mut act_prev = false;
        let mut act_next = false;
        let mut act_toggle = false;
        let mut act_shuffle = false;
        let mut act_repeat = false;
        let mut act_fav = false;
        let mut act_lyrics = false;
        let mut act_queue = false;
        let mut act_sidebar_toggle = false;
        let mut seek_request: Option<f32> = None;
        let mut seek_live: Option<f32> = None;
        let mut volume_changed = false;
        let mut volume_drag_ended = false;
        let mut row_outcome: Option<(usize, RowAction)> = None;

        ScrollArea::new()
            .id("nowplaying")
            .insets(top, bottom)
            .fade(24.0, 24.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    crate::views::draw_sidebar_toggle(
                        ui,
                        self.sidebar_open,
                        &mut act_sidebar_toggle,
                        false,
                    );
                });
                ui.space(4.0);
                ui.horizontal_centered(|ui| match art_id {
                    Some(id) => {
                        ui.image(id, vec2(art_size, art_size), 18.0);
                    }
                    None => {
                        let resp = ui.allocate_response(vec2(art_size, art_size), Sense::Hover);
                        let r = resp.rect;
                        let mut p = ui.painter();
                        p.fill(r, Corner::Radius(18.0), pal.surface_raised);
                        p.icon(r.center(), art_size * 0.3, Icon::Music, pal.text_tertiary);
                    }
                });
                ui.space(14.0);
                let title_chars = (avail_w / 12.0).clamp(10.0, 80.0) as usize;
                ui.horizontal_centered(|ui| {
                    ui.heading(&crate::rows::truncate(&cur.title, title_chars));
                });
                ui.horizontal_centered(|ui| {
                    let artist_chars = (avail_w / 6.5).clamp(10.0, 110.0) as usize;
                    ui.styled_text(
                        &crate::rows::truncate(&cur.artist, artist_chars),
                        TextStyle::new(13.0),
                        crate::theme::accent(),
                    );
                });
                if let Some(album) = &cur.album {
                    if !album.is_empty() {
                        ui.horizontal_centered(|ui| {
                            ui.caption(album);
                        });
                    }
                }
                if !self.status.is_empty() {
                    ui.space(4.0);
                    ui.horizontal_centered(|ui| {
                        ui.secondary(&self.status);
                    });
                }
                ui.space(12.0);

                // Transport.

                let repeat_tip = if self.library.repeat {
                    "Repeat: one"
                } else if self.library.repeat_all {
                    "Repeat: all"
                } else {
                    "Repeat: off"
                };
                ui.horizontal_centered(|ui| {
                    let sh =
                        plain_icon_button(ui, vec2(32.0, 32.0), "Shuffle", |p, c, hov, held| {
                            let col = if self.library.shuffle {
                                crate::theme::accent()
                            } else if hov || held {
                                pal.text_primary
                            } else {
                                pal.text_tertiary
                            };
                            draw_shuffle_glyph(p, c, 18.0, col);
                        });
                    if sh.clicked() {
                        act_shuffle = true;
                    }
                    ui.add_enabled(can_prev, |ui| {
                        let r = ui.icon_button(Icon::Backward);
                        if r.on_hover_text(ui, "Previous").clicked() {
                            act_prev = true;
                        }
                    });
                    let is_playing = matches!(
                        self.transport.state,
                        Transport::Playing | Transport::Buffering
                    );
                    let play_icon = if is_playing {
                        Icon::Pause
                    } else {
                        Icon::Play
                    };
                    let tip = if is_playing { "Pause" } else { "Play" };
                    let r = ui.add(
                        Button::new("")
                            .icon(play_icon)
                            .large()
                            .tinted(crate::theme::accent()),
                    );
                    if r.on_hover_text(ui, tip).clicked() {
                        act_toggle = true;
                    }
                    ui.add_enabled(can_next, |ui| {
                        let r = ui.icon_button(Icon::Forward);
                        if r.on_hover_text(ui, "Next").clicked() {
                            act_next = true;
                        }
                    });
                    let repeat_active = self.library.repeat || self.library.repeat_all;
                    let one_layout =
                        ui.layout_text("1", &TextStyle::new(8.0).weight(Weight::Semibold));
                    let rp =
                        plain_icon_button(ui, vec2(32.0, 32.0), repeat_tip, |p, c, hov, held| {
                            let col = if repeat_active {
                                crate::theme::accent()
                            } else if hov || held {
                                pal.text_primary
                            } else {
                                pal.text_tertiary
                            };
                            draw_repeat_glyph(p, c, 18.0, col);
                            if self.library.repeat {
                                // Same "1" badge box as the player capsule.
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
                });

                // Seek.
                let dur_f32 = cur
                    .duration_secs
                    .map(|s| s as f32)
                    .or_else(|| self.audio.total_duration().map(|d| d.as_secs_f32()))
                    .unwrap_or(0.0)
                    .max(1.0);
                let seek_w = (avail_w - 130.0).clamp(160.0, 520.0);
                let cur_label = format_time(self.seek_secs as u32);
                let dur_label = if cur.duration_secs.is_some() {
                    cur.duration_text()
                } else {
                    format_time(dur_f32 as u32)
                };
                ui.horizontal_centered(|ui| {
                    ui.caption(&cur_label);
                    let seek = seek_line(ui, &mut self.seek_secs, dur_f32, seek_w);
                    self.seek_dragging = seek.dragging;
                    if let Some(s) = seek.live {
                        if (s - self.last_scrub_seek).abs() >= 2.0 {
                            seek_live = Some(s);
                        }
                    }
                    if let Some(s) = seek.released {
                        seek_request = Some(s);
                    }
                    ui.caption(&dur_label);
                });

                // Volume + favorite + lyrics.
                ui.horizontal_centered(|ui| {
                    let fav_resp = plain_heart_button(ui, favored);
                    if fav_resp.clicked() {
                        act_fav = true;
                    }
                    if ui.button("Lyrics").clicked() {
                        act_lyrics = true;
                    }
                    let q = plain_icon_button(ui, vec2(28.0, 28.0), "Queue", |p, c, hov, held| {
                        let col = if hov || held {
                            pal.text_primary
                        } else {
                            pal.text_secondary
                        };
                        p.icon(c, 16.0, Icon::Layers, col);
                    });
                    if q.clicked() {
                        act_queue = true;
                    }
                    ui.caption("Volume");
                    let vol_resp =
                        ui.add(Slider::new(&mut self.library.volume, 0.0..=1.0).width(150.0));
                    if vol_resp.changed() {
                        volume_changed = true;
                    }
                    if vol_resp.held {
                        self.vol_dragging = true;
                    } else if self.vol_dragging {
                        self.vol_dragging = false;
                        volume_drag_ended = true;
                    }
                });

                ui.space(18.0);
                ui.secondary("Up next");
                ui.space(4.0);
                if start >= self.library.queue.len() {
                    ui.label("Nothing queued after this song.");
                } else {
                    // Same drag-reorder bookkeeping as the Queue page:
                    // row centers for the release hit-test, and the dragged
                    // row makes room for itself (space offset).
                    let drag_preview = self.queue_drag_target();
                    self.queue_centers.clear();
                    for qi in start..self.library.queue.len() {
                        let top_y = ui.next_pos().y;
                        let center_y = top_y + crate::theme::metrics().row_h / 2.0;
                        self.queue_centers.push((qi, center_y));
                        let drop_above = matches!(drag_preview, Some((from, to)) if to == qi && to < from);
                        let drop_below = matches!(drag_preview, Some((from, to)) if to == qi && to > from);
                        if drop_above {
                            let x0 = ui.next_pos().x;
                            let w = ui.available_width();
                            let mut p = ui.painter();
                            p.fill(rect(x0 + 6.0, top_y - 1.0, (w - 12.0).max(20.0), 2.0), Corner::Circular(1.0), pal.accent);
                            p.fill(rect(x0 + 2.0, top_y - 3.5, 7.0, 7.0), Corner::Circular(3.5), pal.accent);
                        }
                        let is_dragged = self.drag_idx == Some(qi);
                        if is_dragged {
                            ui.opacity = 0.45;
                        }
                        let t = &self.library.queue[qi];
                        let art = self.artwork.get(&t.video_id).copied();
                        let fav = fav_ids.contains(&t.video_id);
                        let a = track_row(
                            ui,
                            t,
                            art,
                            None,
                            false,
                            fav,
                            self.library.is_downloaded(&t.video_id),
                            RowKind::Queue,
                            playlist_names,
                            &mut self.hover_key,
                            row_key(RowKind::Queue, qi, &t.video_id),
                        );
                        if is_dragged {
                            ui.opacity = 1.0;
                        }
                        if drop_below {
                            let bot_y = ui.next_pos().y;
                            let x0 = ui.next_pos().x;
                            let w = ui.available_width();
                            let mut p = ui.painter();
                            p.fill(rect(x0 + 6.0, bot_y - 1.0, (w - 12.0).max(20.0), 2.0), Corner::Circular(1.0), pal.accent);
                            p.fill(rect(x0 + 2.0, bot_y - 3.5, 7.0, 7.0), Corner::Circular(3.5), pal.accent);
                        }
                        if let Some(a) = a {
                            row_outcome = Some((qi, a));
                        }
                    }
                }
            });

        // Apply transport flags (no ui borrow active here).
        if let Some(s) = seek_live {
            self.last_scrub_seek = s;
            if self.transport.state != Transport::Ended {
                let _ = self.audio.seek(Duration::from_secs_f32(s.max(0.0)));
            }
        }
        if seek_request.is_some() {
            self.last_scrub_seek = 0.0;
        }
        if let Some(s) = seek_request {
            let d = Duration::from_secs_f32(s.max(0.0));
            if self.transport.state == Transport::Ended {
                self.seek_ended(d);
            } else if let Err(e) = self.audio.seek(d) {
                self.status = e;
            }
        }
        if volume_changed {
            let v = self.library.volume;
            self.audio.set_volume(v);
        }
        if volume_drag_ended {
            self.save_library();
        }
        if act_shuffle {
            self.toggle_shuffle();
        }
        if act_repeat {
            self.cycle_repeat();
        }
        if act_fav {
            if let Some(c) = self.current_track.clone() {
                self.library.toggle_favorite(&c);
                self.save_library();
            }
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
        if act_lyrics {
            self.folder = F_LYRICS;
        }
        if act_queue {
            self.folder = F_QUEUE;
        }
        if act_sidebar_toggle {
            self.sidebar_open = !self.sidebar_open;
        }
        row_outcome
    }
}
