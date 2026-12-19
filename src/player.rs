use std::time::Duration;

use rust_glass::prelude::*;

use crate::anim::FAST;
use crate::rows::{
    draw_repeat_glyph, draw_shuffle_glyph, plain_heart_button, plain_icon_button, seek_line,
    truncate,
};
use crate::theme::{self, Palette};
use crate::track::format_time;
use crate::transport::Transport;
use crate::{OopyloApp, F_LYRICS, F_NOWPLAYING, F_QUEUE};

fn tint(active: bool, hov: bool, held: bool, pal: &Palette) -> Color {
    if active {
        pal.accent
    } else if hov || held {
        pal.text_primary
    } else {
        pal.text_tertiary
    }
}

impl OopyloApp {
    /// Floating capsule player, two rows:
    /// [art + title/artist] [shuffle prev play next repeat] [fav lyrics
    /// queue now-playing volume …], then [elapsed] [seek line] [total].
    /// Secondary buttons drop out as the capsule narrows; the transport
    /// never does. Volume opens a popover (slider + mute); the ellipsis
    /// holds the sleep timer.
    pub(crate) fn draw_player_bar(&mut self, ctx: &mut Context, player_rect: Rect, fade: f32) {
        let pal = self.palette();
        let motion = self.motion();
        let cur_title = self
            .current_track()
            .map(|t| t.title.clone())
            .unwrap_or_else(|| "Not playing".to_string());
        let cur_artist = self
            .current_track()
            .map(|t| t.artist.clone())
            .unwrap_or_else(|| "Nothing selected".to_string());
        // Duration: metadata first, then what the decoder reported.
        let cur_dur_f32 = self
            .current_track
            .as_ref()
            .and_then(|t| t.duration_secs)
            .map(|s| s as f32)
            .or_else(|| self.audio.total_duration().map(|d| d.as_secs_f32()))
            .unwrap_or(0.0)
            .max(1.0);
        let cur_art = self
            .current_track
            .as_ref()
            .and_then(|t| self.artwork.get(&t.video_id).copied());
        let cur_fav = self
            .current_track
            .as_ref()
            .map(|t| {
                self.library
                    .favorites
                    .iter()
                    .any(|f| f.video_id == t.video_id)
            })
            .unwrap_or(false);
        let can_prev = self.can_go_previous();
        let can_next = self.can_go_next();
        let has_current = self.current_track.is_some();
        let show_retry = matches!(self.transport.state, Transport::Idle | Transport::Failed)
            && self.failed_track.is_some();
        let repeat_active = self.library.repeat || self.library.repeat_all;
        let repeat_one = self.library.repeat;
        let repeat_tip = if self.library.repeat {
            "Repeat: one"
        } else if self.library.repeat_all {
            "Repeat: all"
        } else {
            "Repeat: off"
        };
        let mute_tip = if self.library.volume <= 0.0 {
            "Unmute"
        } else {
            "Mute"
        };
        let stalled = self.transport.state.is_stalled();
        let state_label: Option<String> = if stalled {
            self.transport.state.label().map(str::to_string)
        } else {
            None
        };

        let inner_w = (player_rect.width() - 16.0).max(200.0);
        let narrow = player_rect.width() < 620.0;
        let tiny = player_rect.width() < 470.0;
        let left_w = if tiny {
            34.0
        } else {
            (inner_w * 0.30).clamp(84.0, 230.0)
        };
        let right_actions = if tiny {
            1
        } else if narrow {
            2
        } else {
            6
        };
        let right_w = right_actions as f32 * 28.0 + 6.0;
        let center_w = (inner_w - left_w - right_w - 16.0).max(80.0);
        let full_transport = center_w >= 170.0;

        let mut act_prev = false;
        let mut act_toggle = false;
        let mut act_next = false;
        let mut act_retry = false;
        let mut act_shuffle = false;
        let mut act_repeat = false;
        let mut act_fav = false;
        let mut act_nowplaying = false;
        let mut act_lyrics = false;
        let mut act_queue = false;
        let mut act_mute = false;
        let mut seek_request: Option<f32> = None;
        let mut seek_live: Option<f32> = None;
        let mut volume_changed = false;
        let mut volume_drag_ended = false;
        let mut sleep_choice: Option<u8> = None;

        Panel::new("player", player_rect)
            // A rounded rect, not a capsule: capsules are for pills and
            // switches. 18 outer with 8 padding leaves ~10 for controls.
            .corner(Corner::Radius(theme::RADIUS_18))
            .padding(8.0)
            .show(ctx, |ui| {
                // Content fade for the capsule→rail morph (the panel shell
                // itself travels; only its contents dissolve mid-flight).
                ui.opacity = fade.clamp(0.0, 1.0);
                ui.spacing = 0.0;
                ui.horizontal(|ui| {
                    // Left: artwork + title stack (title hidden when tiny).
                    ui.horizontal(|ui| {
                        match cur_art {
                            Some(id) => {
                                ui.image(id, vec2(28.0, 28.0), 6.0);
                            }
                            None => {
                                let resp = ui.allocate_response(vec2(28.0, 28.0), Sense::Hover);
                                let r = resp.rect;
                                let mut p = ui.painter();
                                p.fill(r, Corner::Radius(6.0), pal.surface_raised);
                                p.icon(r.center(), 15.0, Icon::Music, pal.text_tertiary);
                            }
                        }
                        if !tiny {
                            ui.space(8.0);
                            let title_chars = ((left_w - 40.0) / 6.4).clamp(6.0, 30.0) as usize;
                            ui.vertical((left_w - 34.0).max(40.0), |ui| {
                                let st = TextStyle::new(13.0).weight(Weight::Semibold);
                                // The title is the way into Now Playing, the
                                // familiar "tap the mini player" gesture.
                                let title_resp = ui.allocate_response(
                                    vec2((left_w - 34.0).max(40.0), 16.0),
                                    Sense::Click,
                                );
                                let layout =
                                    ui.layout_text(&truncate(&cur_title, title_chars), &st);
                                ui.painter()
                                    .text(title_resp.rect.min, &layout, pal.text_primary);
                                if title_resp.clicked() && has_current {
                                    act_nowplaying = true;
                                }
                                let st2 = TextStyle::new(11.0);
                                if let Some(label) = &state_label {
                                    ui.styled_text(label, st2, pal.accent);
                                } else {
                                    ui.styled_text(
                                        &truncate(&cur_artist, title_chars + 8),
                                        st2,
                                        pal.text_secondary,
                                    );
                                }
                            });
                        }
                    });
                    // Center: transport. Play is the one prominent control.
                    ui.vertical(center_w, |ui| {
                        ui.horizontal_centered(|ui| {
                            ui.spacing = 2.0;
                            if full_transport {
                                let sh = plain_icon_button(
                                    ui,
                                    vec2(28.0, 28.0),
                                    "Shuffle",
                                    |p, c, hov, held| {
                                        draw_shuffle_glyph(
                                            p,
                                            c,
                                            15.0,
                                            tint(self.library.shuffle, hov, held, &pal),
                                        );
                                    },
                                );
                                if sh.clicked() {
                                    act_shuffle = true;
                                }
                            }
                            ui.add_enabled(can_prev, |ui| {
                                let r = plain_icon_button(
                                    ui,
                                    vec2(28.0, 28.0),
                                    "Previous",
                                    |p, c, hov, held| {
                                        p.icon(
                                            c,
                                            16.0,
                                            Icon::Backward,
                                            tint(false, hov, held, &pal),
                                        );
                                    },
                                );
                                if r.clicked() {
                                    act_prev = true;
                                }
                            });
                            ui.add_enabled(has_current, |ui| {
                                let playing = matches!(self.transport.state, Transport::Playing | Transport::Buffering);
                                let tip = if playing { "Pause" } else { "Play" };
                                let t = motion.value(
                                    ui.ctx,
                                    Id::new("play-morph"),
                                    if playing { 1.0 } else { 0.0 },
                                    FAST,
                                );
                                let r = plain_icon_button(
                                    ui,
                                    vec2(34.0, 34.0),
                                    tip,
                                    |p, c, hov, held| {
                                        let bg = if hov || held {
                                            pal.accent.fade(0.88)
                                        } else {
                                            pal.accent
                                        };
                                        p.fill(
                                            rect(c.x - 14.0, c.y - 14.0, 28.0, 28.0),
                                            Corner::Circular(14.0),
                                            bg,
                                        );
                                        let pause_a = t.clamp(0.0, 1.0);
                                        let play_a = 1.0 - pause_a;
                                        let s = 0.3 + 0.7 * t.max(1.0 - t);
                                        if play_a > 0.02 {
                                            p.icon(
                                                c,
                                                13.0 * s,
                                                Icon::Play,
                                                pal.on_accent.fade(play_a),
                                            );
                                        }
                                        if pause_a > 0.02 {
                                            p.icon(
                                                c,
                                                12.0 * s,
                                                Icon::Pause,
                                                pal.on_accent.fade(pause_a),
                                            );
                                        }
                                    },
                                );
                                if r.clicked() {
                                    act_toggle = true;
                                }
                            });
                            ui.add_enabled(can_next, |ui| {
                                let r = plain_icon_button(
                                    ui,
                                    vec2(28.0, 28.0),
                                    "Next",
                                    |p, c, hov, held| {
                                        p.icon(
                                            c,
                                            16.0,
                                            Icon::Forward,
                                            tint(false, hov, held, &pal),
                                        );
                                    },
                                );
                                if r.clicked() {
                                    act_next = true;
                                }
                            });
                            if full_transport {
                                let one_layout = ui.layout_text(
                                    "1",
                                    &TextStyle::new(8.0).weight(Weight::Semibold),
                                );
                                let rp = plain_icon_button(
                                    ui,
                                    vec2(28.0, 28.0),
                                    repeat_tip,
                                    |p, c, hov, held| {
                                        let color = tint(repeat_active, hov, held, &pal);
                                        draw_repeat_glyph(p, c, 15.0, color);
                                        if repeat_one {
                                            // "1" badge: repeat-one reads
                                            // differently from repeat-all.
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
                                    },
                                );
                                if rp.clicked() {
                                    act_repeat = true;
                                }
                            }
                        });
                    });
                    // Right: contextual actions, trimmed as the capsule narrows.
                    ui.horizontal_right(|ui| {
                        ui.spacing = 2.0;
                        if !tiny && !narrow && has_current {
                            let fav_resp = plain_heart_button(ui, cur_fav);
                            if fav_resp.clicked() {
                                act_fav = true;
                            }
                        }
                        if !tiny && !narrow {
                            let lyr = plain_icon_button(
                                ui,
                                vec2(28.0, 28.0),
                                "Lyrics",
                                |p, c, hov, held| {
                                    let a = self.folder == F_LYRICS;
                                    p.icon(c, 16.0, Icon::Music, tint(a, hov, held, &pal));
                                },
                            );
                            if lyr.clicked() {
                                act_lyrics = true;
                            }
                            let q = plain_icon_button(
                                ui,
                                vec2(28.0, 28.0),
                                "Queue",
                                |p, c, hov, held| {
                                    let a = self.folder == F_QUEUE;
                                    p.icon(c, 16.0, Icon::Layers, tint(a, hov, held, &pal));
                                },
                            );
                            if q.clicked() {
                                act_queue = true;
                            }
                            let np = plain_icon_button(
                                ui,
                                vec2(28.0, 28.0),
                                "Now Playing",
                                |p, c, hov, held| {
                                    let a = self.folder == F_NOWPLAYING;
                                    p.icon(c, 16.0, Icon::Photo, tint(a, hov, held, &pal));
                                },
                            );
                            if np.clicked() {
                                act_nowplaying = true;
                            }
                        }
                        if !tiny {
                            // Volume: click opens a popover with the slider
                            // and a mute toggle.
                            let vol = plain_icon_button(
                                ui,
                                vec2(28.0, 28.0),
                                mute_tip,
                                |p, c, hov, held| {
                                    p.icon(c, 16.0, Icon::Volume, tint(false, hov, held, &pal));
                                },
                            );
                            let vol_popup_id = vol.id.with("vol");
                            if vol.clicked() {
                                if ui.ctx.popup_open(vol_popup_id) {
                                    ui.ctx.set_popup(vol_popup_id, false);
                                } else {
                                    crate::rows::open_menu(ui.ctx, vol_popup_id);
                                }
                            }
                            popup(ui.ctx, vol_popup_id, vol.rect, 190.0, |ui| {
                                ui.label("Volume");
                                ui.space(theme::SPACE_4);
                                let vol_resp = ui.add(
                                    Slider::new(&mut self.library.volume, 0.0..=1.0).width(150.0),
                                );
                                if vol_resp.changed() {
                                    volume_changed = true;
                                }
                                if vol_resp.held {
                                    self.vol_dragging = true;
                                } else if self.vol_dragging {
                                    self.vol_dragging = false;
                                    volume_drag_ended = true;
                                }
                                ui.space(theme::SPACE_4);
                                let label = if self.library.volume > 0.0 {
                                    "Mute"
                                } else {
                                    "Unmute"
                                };
                                if ui.button(label).clicked() {
                                    act_mute = true;
                                }
                            });
                        }
                        // Ellipsis: sleep timer.
                        let ell =
                            plain_icon_button(ui, vec2(28.0, 28.0), "More", |p, c, hov, held| {
                                p.icon(c, 16.0, Icon::Ellipsis, tint(false, hov, held, &pal));
                            });
                        let sleep_popup_id = ell.id.with("sleep");
                        if ell.clicked() {
                            if ui.ctx.popup_open(sleep_popup_id) {
                                ui.ctx.set_popup(sleep_popup_id, false);
                            } else {
                                crate::rows::open_menu(ui.ctx, sleep_popup_id);
                            }
                        }
                        popup(ui.ctx, sleep_popup_id, ell.rect, 190.0, |ui| {
                            ui.secondary("Sleep timer");
                            if ui.add(MenuItem::new("Off")).clicked() {
                                sleep_choice = Some(0);
                            }
                            for (label, slot) in [
                                ("15 minutes", 1u8),
                                ("30 minutes", 2),
                                ("45 minutes", 3),
                                ("60 minutes", 4),
                            ] {
                                if ui.add(MenuItem::new(label)).clicked() {
                                    sleep_choice = Some(slot);
                                }
                            }
                            if ui.add(MenuItem::new("End of track")).clicked() {
                                sleep_choice = Some(5);
                            }
                        });
                        if sleep_choice.is_some() {
                            // Close the menu after a choice.
                            ui.ctx.set_popup(sleep_popup_id, false);
                        }
                    });
                });
                // Seek row: elapsed | draggable line (hover preview) | total.
                ui.space(2.0);
                ui.horizontal(|ui| {
                    ui.caption(&format_time(self.seek_secs as u32));
                    ui.space(6.0);
                    let line_w = (inner_w - 84.0).max(120.0);
                    let seek = seek_line(ui, &mut self.seek_secs, cur_dur_f32, line_w);
                    self.seek_dragging = seek.dragging;
                    if let Some(s) = seek.live {
                        if (s - self.last_scrub_seek).abs() >= 2.0 {
                            seek_live = Some(s);
                        }
                    }
                    if let Some(s) = seek.released {
                        seek_request = Some(s);
                    }
                    ui.space(6.0);
                    ui.caption(&format_time(cur_dur_f32 as u32));
                });
                if show_retry {
                    ui.space(2.0);
                    ui.horizontal(|ui| {
                        if ui.add(Button::new("Retry").small().prominent()).clicked() {
                            act_retry = true;
                        }
                        ui.caption("Playback stopped");
                    });
                }
            });

        if let Some(s) = seek_live {
            // Live scrub: seek while dragging, throttled to 2 s steps so
            // the decoder is not thrashed.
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
            // Immediate audio feedback during the drag; the library is
            // written once on drag end.
            let v = self.library.volume;
            self.audio.set_volume(v);
        }
        if volume_drag_ended {
            self.save_library();
        }
        if let Some(choice) = sleep_choice {
            match choice {
                0 => {
                    self.sleep_at = None;
                    self.sleep_at_track_end = false;
                    self.pending_toast = Some("Sleep timer off".to_string());
                }
                5 => {
                    self.sleep_at = None;
                    self.sleep_at_track_end = true;
                    self.pending_toast = Some("Will stop at the end of this track".to_string());
                }
                n => {
                    let mins = [0u32, 15, 30, 45, 60][n as usize];
                    self.sleep_at = Some(ctx.time + mins as f64 * 60.0);
                    self.sleep_at_track_end = false;
                    self.pending_toast = Some(format!("Sleeping in {mins} min"));
                }
            }
        }
        if act_shuffle {
            self.toggle_shuffle();
        }
        if act_repeat {
            self.cycle_repeat();
        }
        if act_fav {
            if let Some(cur) = self.current_track.clone() {
                self.library.toggle_favorite(&cur);
                self.save_library();
            }
        }
        if act_nowplaying && has_current {
            self.folder = F_NOWPLAYING;
        }
        if act_lyrics {
            self.folder = F_LYRICS;
        }
        if act_queue {
            self.folder = F_QUEUE;
        }
        if act_mute {
            if self.library.volume > 0.0 {
                self.prev_volume = self.library.volume;
                self.set_volume(0.0);
            } else {
                self.set_volume(self.prev_volume);
            }
        }
        if act_retry {
            if let Some(track) = self.failed_track.clone() {
                self.failed_track = None;
                let pos = self.resume.peek().unwrap_or_else(|| self.audio.position());
                self.start_track(track, true);
                // Resume where it failed (start_track clears resume first).
                if pos > Duration::ZERO {
                    self.resume.capture(pos);
                }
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
        if stalled {
            // Keep the indicator animating smoothly.
            ctx.request_repaint_after(Duration::from_millis(150));
        }
    }
}
