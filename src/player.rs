//! Floating player bar: one row inside a centered, at-most-860pt card.
//!
//! [44pt art + title/artist·times] · dead-center transport overlay ·
//! right actions, with the seek scrub hugging the card's top edge.
//! Width modes (Full ≥720pt, Compact ≥500, Mini below) come from
//! `player_ui::bar_mode`; the transport group is overlaid at the card's
//! exact center so Play can never drift with the wing widths. A failed
//! track expands the card by 28pt for its Retry row instead of
//! clipping. Secondary actions drop out as the bar narrows; transport
//! never does. Volume opens a popover (slider + mute); the ellipsis
//! holds the sleep timer.

use std::time::Duration;

use rust_glass::prelude::*;

use crate::player_ui::{
    bar_controls, bar_mode, bar_transport_w, left_wing, overflow_items, right_reserve, tint,
    transport_is_full, BarMode, OverflowItem, TransportActions, TransportRowOpts, TransportView,
};
use crate::rows::{fit_text, plain_heart_button, plain_icon_button};
use crate::seek_bar::seek_line;
use crate::theme;
use crate::track::format_time;
use crate::{OopyloApp, F_LYRICS, F_NOWPLAYING, F_QUEUE};

impl OopyloApp {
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
        let has_current = self.current_track.is_some();
        let view = TransportView::collect(self);
        let show_retry = self.show_retry();
        let stalled = self.transport.state.is_stalled();
        let state_label: Option<String> = if stalled {
            self.transport.state.label().map(str::to_string)
        } else {
            None
        };
        // Subtitle: stalled state wins over the artist. Elapsed/total are
        // a separate trailing label, so truncating a long artist never
        // hides the times (the top-edge scrub only shows them on hover).
        let sub_plain = state_label.clone().unwrap_or_else(|| cur_artist.clone());
        let sub_is_state = state_label.is_some();
        let times_text = if has_current {
            format!(
                "{} / {}",
                format_time(self.seek_secs as u32),
                format_time(cur_dur_f32 as u32)
            )
        } else {
            String::new()
        };

        let mode = bar_mode(player_rect.width());
        let inner_w = (player_rect.width() - 16.0).max(160.0);
        let sleep_on = self.sleep_at.is_some() || self.sleep_at_track_end;
        let right_w = right_reserve(mode, has_current, sleep_on);
        let left_w = left_wing(inner_w, mode);
        let full_transport = transport_is_full(inner_w, left_w, right_w, mode);
        // One source of truth for what the bar shows; the ellipsis menu
        // offers exactly what this hides (player_ui::overflow_items).
        let controls = bar_controls(mode, full_transport, has_current);
        let show_title = mode != BarMode::Mini;
        let stack_w = (left_w - 52.0).max(40.0);

        let mut act_retry = false;
        let mut act_fav = false;
        let mut act_nowplaying = false;
        let mut act_lyrics = false;
        let mut act_queue = false;
        let mut act_studio = false;
        let mut act_palette = false;
        let mut act_mute = false;
        let mut seek_live: Option<f32> = None;
        let mut seek_request: Option<f32> = None;
        let mut volume_changed = false;
        let mut volume_drag_ended = false;
        let mut sleep_choice: Option<u8> = None;
        let mut transport_actions = TransportActions::default();
        let mut sleep_rect_cap: Option<Rect> = None;
        let mut title_rect_cap: Option<Rect> = None;
        let mut retry_rect_cap: Option<Rect> = None;
        // Idle fade: secondary right actions dim after 4s without
        // pointer movement; hovering the block snaps them back.
        let idle_secs = ctx.time - self.pointer_idle_since;
        let hover_right = matches!(
            (self.player_right_rect, ctx.input.pointer),
            (Some(r), Some(p)) if r.contains(p)
        );
        let right_opacity =
            if self.settings.appearance.idle_fade_player && idle_secs > 4.0 && !hover_right {
                0.35
            } else {
                1.0
            };
        let idle_wake =
            self.settings.appearance.idle_fade_player && (3.5..4.0).contains(&idle_secs);

        Panel::new("player", player_rect)
            // A rounded rect, not a capsule: capsules are for pills and
            // switches. 18 outer with 8 padding leaves 10 for controls
            // (theme::concentric), which the artwork follows.
            .corner(Corner::Radius(theme::RADIUS_18))
            .padding(8.0)
            .material(theme::panel_material(self.settings.appearance.style, &pal))
            .show(ctx, |ui| {
                // Content fade for the capsule→rail morph (the panel shell
                // itself travels; only its contents dissolve mid-flight).
                ui.opacity = fade.clamp(0.0, 1.0);
                ui.spacing = 0.0;
                ui.horizontal(|ui| {
                    // Left: 44pt artwork + title stack (artwork only in
                    // Mini mode).
                    ui.horizontal(|ui| {
                        let art_r = theme::concentric(theme::RADIUS_18, 8.0);
                        match cur_art {
                            Some(id) => {
                                ui.image(id, vec2(44.0, 44.0), art_r);
                            }
                            None => {
                                let resp = ui.allocate_response(vec2(44.0, 44.0), Sense::Hover);
                                let r = resp.rect;
                                let mut p = ui.painter();
                                p.fill(r, Corner::Radius(art_r), pal.surface_raised);
                                p.icon(r.center(), 22.0, Icon::Music, pal.text_tertiary);
                            }
                        }
                        if show_title {
                            ui.space(8.0);
                            ui.vertical(stack_w, |ui| {
                                let st = TextStyle::new(theme::TYPE_13).weight(Weight::Semibold);
                                let st2 = TextStyle::new(theme::TYPE_11);
                                // Measure the rendered text instead of
                                // guessing a chars-per-point ratio.
                                let title_text = fit_text(ui, &cur_title, &st, stack_w);
                                let layout = ui.layout_text(&title_text, &st);
                                let times_layout = if times_text.is_empty() {
                                    None
                                } else {
                                    Some(ui.layout_text(&times_text, &st2))
                                };
                                let times_w =
                                    times_layout.as_ref().map(|l| l.size.x + 8.0).unwrap_or(0.0);
                                let sub_text =
                                    fit_text(ui, &sub_plain, &st2, (stack_w - times_w).max(20.0));
                                let sub_layout = ui.layout_text(&sub_text, &st2);
                                // The whole title/artist stack is the way into
                                // Now Playing (the familiar "tap the mini
                                // player" gesture), not just the title line.
                                let stack = ui.allocate_response(vec2(stack_w, 32.0), Sense::Click);
                                title_rect_cap = Some(stack.rect);
                                let mut p = ui.painter();
                                p.text(stack.rect.min, &layout, pal.text_primary);
                                p.text(
                                    vec2(stack.rect.min.x, stack.rect.min.y + 17.0),
                                    &sub_layout,
                                    if sub_is_state {
                                        pal.accent
                                    } else {
                                        pal.text_secondary
                                    },
                                );
                                if let Some(tl) = &times_layout {
                                    p.text(
                                        vec2(stack.rect.max.x - tl.size.x, stack.rect.min.y + 17.0),
                                        tl,
                                        pal.text_tertiary,
                                    );
                                }
                                if stack.clicked() && has_current {
                                    act_nowplaying = true;
                                }
                            });
                        }
                    });
                    // Spacer pushes the right block to the edge; the
                    // transport itself is overlaid dead-center below, so
                    // unequal wings cannot drift Play off-center.
                    let spacer_w = (inner_w - left_w - right_w).max(0.0);
                    ui.allocate_response(vec2(spacer_w, 44.0), Sense::Hover);
                    // Right: contextual actions, trimmed by mode.
                    ui.horizontal_right(|ui| {
                        ui.spacing = 2.0;
                        self.player_right_rect = Some(ui.max_rect);
                        ui.opacity *= right_opacity;
                        if controls.favorite {
                            let fav_resp = plain_heart_button(ui, cur_fav);
                            if fav_resp.clicked() {
                                act_fav = true;
                            }
                        }
                        if controls.lyrics {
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
                        if controls.studio {
                            // 1-click Audio Studio button (EQ bars glyph).
                            let studio_on = self.settings.audio.eq_enabled;
                            let eq_tip = if studio_on {
                                format!(
                                    "Audio Studio: {} ({:.2}×)",
                                    self.settings.audio.eq_preset.label(),
                                    self.settings.audio.speed
                                )
                            } else {
                                "Audio Studio (EQ, Nightcore, Reverb)".to_string()
                            };
                            let eq_btn = plain_icon_button(
                                ui,
                                vec2(28.0, 28.0),
                                &eq_tip,
                                |p, c, hov, held| {
                                    let col = tint(studio_on, hov, held, &pal);
                                    p.fill(
                                        rect(c.x - 6.0, c.y - 2.0, 2.5, 9.0),
                                        Corner::Circular(1.2),
                                        col,
                                    );
                                    p.fill(
                                        rect(c.x - 1.25, c.y - 6.5, 2.5, 13.5),
                                        Corner::Circular(1.2),
                                        col,
                                    );
                                    p.fill(
                                        rect(c.x + 3.5, c.y - 4.0, 2.5, 11.0),
                                        Corner::Circular(1.2),
                                        col,
                                    );
                                },
                            );
                            if eq_btn.clicked() {
                                act_studio = true;
                            }
                            // Volume: click opens a popover with the slider
                            // and a mute toggle.
                            let vol = plain_icon_button(
                                ui,
                                vec2(28.0, 28.0),
                                if self.library.volume <= 0.0 {
                                    "Unmute"
                                } else {
                                    "Mute"
                                },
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
                        // Live sleep timer badge (click to cancel immediately).
                        let sleep_badge = if self.sleep_at_track_end {
                            Some("End".to_string())
                        } else {
                            self.sleep_at.map(|at| {
                                let rem = (at - ui.ctx.time).max(0.0) as u32;
                                format_time(rem)
                            })
                        };
                        if let Some(txt) = sleep_badge {
                            // No emoji glyph: the bundled font would draw a
                            // tofu box.
                            let label = format!("Sleep {txt}");
                            let badge = ui.add(Button::new(&label).small());
                            sleep_rect_cap = Some(badge.rect);
                            if badge.clicked() {
                                sleep_choice = Some(0);
                            }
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
                        popup(ui.ctx, sleep_popup_id, ell.rect, 210.0, |ui| {
                            // Whatever the trimmed bar hides lives here,
                            // from the same visibility rules it used.
                            for item in overflow_items(mode, full_transport, has_current) {
                                // The framework has no shuffle/repeat icons
                                // (the bar draws custom glyphs), so those
                                // entries are text-only.
                                let (label, icon): (&str, Option<Icon>) = match item {
                                    OverflowItem::Favorite => (
                                        if cur_fav {
                                            "Remove from favorites"
                                        } else {
                                            "Add to favorites"
                                        },
                                        Some(Icon::Heart),
                                    ),
                                    OverflowItem::Lyrics => ("Lyrics", Some(Icon::Music)),
                                    OverflowItem::Queue => ("Queue", Some(Icon::Layers)),
                                    OverflowItem::NowPlaying => ("Now Playing", Some(Icon::Photo)),
                                    OverflowItem::Shuffle => (
                                        if view.shuffle {
                                            "Shuffle: on"
                                        } else {
                                            "Shuffle: off"
                                        },
                                        None,
                                    ),
                                    OverflowItem::Repeat => (view.repeat_tip(), None),
                                    OverflowItem::Volume => (
                                        if self.library.volume <= 0.0 {
                                            "Unmute"
                                        } else {
                                            "Mute"
                                        },
                                        Some(Icon::Volume),
                                    ),
                                };
                                let entry = MenuItem::new(label);
                                let entry = if let Some(i) = icon {
                                    entry.icon(i)
                                } else {
                                    entry
                                };
                                if ui.add(entry).clicked() {
                                    match item {
                                        OverflowItem::Favorite => act_fav = true,
                                        OverflowItem::Lyrics => act_lyrics = true,
                                        OverflowItem::Queue => act_queue = true,
                                        OverflowItem::NowPlaying => act_nowplaying = true,
                                        OverflowItem::Shuffle => transport_actions.shuffle = true,
                                        OverflowItem::Repeat => transport_actions.repeat = true,
                                        OverflowItem::Volume => act_mute = true,
                                    }
                                    ui.ctx.set_popup(sleep_popup_id, false);
                                }
                            }
                            // The Mini bar has no volume button: keep the
                            // slider reachable from this menu.
                            if mode == BarMode::Mini {
                                ui.secondary("Volume");
                                let vr = ui.add(
                                    Slider::new(&mut self.library.volume, 0.0..=1.0).width(170.0),
                                );
                                if vr.changed() {
                                    volume_changed = true;
                                }
                                if vr.held {
                                    self.vol_dragging = true;
                                } else if self.vol_dragging {
                                    self.vol_dragging = false;
                                    volume_drag_ended = true;
                                }
                            }
                            if ui.add(MenuItem::new("Audio Studio…")).clicked() {
                                act_studio = true;
                                ui.ctx.set_popup(sleep_popup_id, false);
                            }
                            if ui.add(MenuItem::new("Command Palette (Ctrl+K)")).clicked() {
                                act_palette = true;
                                ui.ctx.set_popup(sleep_popup_id, false);
                            }
                            ui.space(4.0);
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
                // Transport overlay: dead-center in the card (the 44pt
                // content row centers at min.y + 8 + 22).
                let tw = bar_transport_w(full_transport);
                let t_rect = rect(
                    player_rect.center().x - tw / 2.0,
                    player_rect.min.y + 8.0 + (44.0 - 34.0) / 2.0,
                    tw,
                    34.0,
                );
                transport_actions = ui.in_rect("transport-center", t_rect, |ui| {
                    crate::player_ui::transport_row(
                        ui,
                        &pal,
                        &motion,
                        &view,
                        &TransportRowOpts {
                            btn: 28.0,
                            play: 34.0,
                            play_circle: 28.0,
                            glyph: 15.0,
                            spacing: 2.0,
                            shuffle_repeat: full_transport,
                            seed: "play-morph",
                        },
                    )
                });
                // Scrub overlay hugging the top edge: a 16pt strip
                // inset to start after the artwork (so a wavy track or
                // tall pill never paints over the art/title corner);
                // the hover time preview floats below it, in the card.
                let scrub_x = player_rect.min.x + 56.0;
                let scrub_w = (player_rect.max.x - 18.0 - scrub_x).max(80.0);
                let seek = ui.in_rect(
                    "player-scrub",
                    rect(scrub_x, player_rect.min.y + 1.0, scrub_w, 16.0),
                    |ui| {
                        let sctx = self.seek_ctx(pal.calm);
                        // Tooltip above the strip: below it would land on
                        // the title row.
                        seek_line(
                            ui,
                            &pal,
                            &mut self.seek_secs,
                            cur_dur_f32,
                            scrub_w,
                            16.0,
                            false,
                            &sctx,
                        )
                    },
                );
                self.seek_dragging = seek.dragging;
                seek_live = crate::player_ui::throttle_seek(self.last_scrub_seek, seek.live);
                seek_request = seek.released;
                if show_retry {
                    ui.space(2.0);
                    ui.horizontal(|ui| {
                        let r = ui.add(Button::new("Retry").small().prominent());
                        retry_rect_cap = Some(r.rect);
                        if r.clicked() {
                            act_retry = true;
                        }
                        ui.caption("Playback stopped");
                    });
                }
            });

        #[cfg(test)]
        {
            self.last_player_rect = Some(player_rect);
            self.last_play_rect = transport_actions.play_rect;
            self.last_sleep_rect = sleep_rect_cap;
            self.last_title_rect = title_rect_cap;
            self.last_retry_rect = retry_rect_cap;
        }

        crate::player_ui::apply_seek(self, seek_live, seek_request);
        if transport_actions.shuffle {
            self.toggle_shuffle();
        }
        if transport_actions.repeat {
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
        if act_studio {
            self.show_studio = true;
        }
        if act_palette {
            self.show_palette = true;
            self.palette_query.clear();
            self.palette_sel = 0;
            self.palette_focus_next = true;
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
            self.retry_failed_track();
        }
        if transport_actions.prev {
            self.prev_track();
        }
        if transport_actions.toggle {
            self.toggle_playback();
        }
        if transport_actions.next {
            self.next_track(true);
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
        if stalled {
            // Keep the indicator animating smoothly.
            ctx.request_repaint_after(Duration::from_millis(150));
        } else if self.sleep_at.is_some() {
            // The sleep badge counts down once a second even when paused
            // and idle; without this the label freezes.
            ctx.request_repaint_after(Duration::from_secs(1));
        } else if idle_wake {
            // Wake once at the idle-fade threshold so the dim lands on
            // time (no perpetual wakeups while faded).
            ctx.request_repaint_after(Duration::from_millis(300));
        }
    }
}
