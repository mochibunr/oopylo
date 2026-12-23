//! Centralized keyboard shortcut dispatch and the `?` shortcuts overlay.

use rust_glass::input::Key;
use rust_glass::prelude::*;

use crate::settings_page;
use crate::theme;
use crate::{OopyloApp, F_HOME, F_LYRICS, F_NOWPLAYING, F_QUEUE, F_SEARCH, F_SETTINGS};

impl OopyloApp {
    /// Process keyboard shortcuts after widgets (so focused text fields,
    /// buttons, and sliders always get first claim on their keys).
    pub(crate) fn handle_shortcuts(&mut self, ctx: &mut Context) {
        if self.show_shortcuts && ctx.input.take_key(Key::Char('?')) {
            self.show_shortcuts = false;
        }
        let ctrl = ctx.input.modifiers.command;
        let ctrl_digit: Option<usize> = if ctrl {
            ctx.input.keys.iter().find_map(|(k, _)| match k {
                Key::Char(c) if ('1'..='9').contains(c) => Some(*c as usize - '1' as usize),
                _ => None,
            })
        } else {
            None
        };
        if !self.show_shortcuts {
            if ctrl && ctx.input.take_key(Key::Char('k')) {
                self.show_palette = !self.show_palette;
                if self.show_palette {
                    self.palette_query.clear();
                    self.palette_sel = 0;
                    self.palette_focus_next = true;
                }
            } else if !self.show_palette && !self.show_studio {
                // Keyboard list navigation (Tier B1): on a page with a track
                // list, arrows focus/move a row, Enter plays it, Esc leaves.
                // Ctrl+arrows keep their volume meaning (rust-glass reserves
                // Tab for widget focus, so no Tab here).
                if !self.text_focus && !ctx.input.modifiers.command {
                    // Home's card grid: arrows move the focus ring, Enter
                    // activates the focused card, Esc leaves. Home is not a
                    // track list, so it has its own focus state.
                    if self.folder == F_HOME && self.home_focus_len > 0 {
                        let len = self.home_focus_len;
                        if self.home_focus.is_none() {
                            if ctx.input.take_key(Key::Down) || ctx.input.take_key(Key::Right) {
                                self.home_focus = Some(0);
                            } else if ctx.input.take_key(Key::Up) || ctx.input.take_key(Key::Left) {
                                self.home_focus = Some(len - 1);
                            }
                        }
                        if let Some(fi) = self.home_focus {
                            let mut i = fi.min(len - 1);
                            if ctx.input.take_key(Key::Down) || ctx.input.take_key(Key::Right) {
                                i = (i + 1) % len;
                            }
                            if ctx.input.take_key(Key::Up) || ctx.input.take_key(Key::Left) {
                                i = (i + len - 1) % len;
                            }
                            if ctx.input.take_key(Key::Home) {
                                i = 0;
                            }
                            if ctx.input.take_key(Key::End) {
                                i = len - 1;
                            }
                            self.home_focus = Some(i);
                            if ctx.input.take_key(Key::Enter) {
                                self.home_activate = true;
                            }
                            if ctx.input.take_key(Key::Escape) {
                                self.home_focus = None;
                            }
                        }
                    }
                    // Settings category tabs: Left/Right move between them
                    // (consumed before the global seek shortcut).
                    if self.folder == F_SETTINGS {
                        let last = crate::settings_page::SETTINGS_TABS.len() - 1;
                        if ctx.input.take_key(Key::Right) {
                            self.settings_tab = (self.settings_tab + 1).min(last);
                        }
                        if ctx.input.take_key(Key::Left) {
                            self.settings_tab = self.settings_tab.saturating_sub(1);
                        }
                    }
                    if self.list_focus.is_none() {
                        let len = self.current_list_len();
                        if len > 0 && self.row_kind_for_folder().is_some() {
                            if ctx.input.take_key(Key::Down) {
                                self.list_focus = Some(0);
                            } else if ctx.input.take_key(Key::Up) {
                                self.list_focus = Some(len - 1);
                            }
                        }
                    }
                    if let Some(fi) = self.list_focus {
                        let len = self.current_list_len();
                        if len == 0 {
                            self.list_focus = None;
                        } else {
                            let mut i = fi.min(len - 1);
                            if ctx.input.take_key(Key::Down) {
                                i = (i + 1).min(len - 1);
                            }
                            if ctx.input.take_key(Key::Up) {
                                i = i.saturating_sub(1);
                            }
                            if ctx.input.take_key(Key::Home) {
                                i = 0;
                            }
                            if ctx.input.take_key(Key::End) {
                                i = len - 1;
                            }
                            // Now Playing's Up next starts after the current
                            // row: clamp focus into the drawn range so the
                            // ring can never sit on an invisible entry.
                            let mut shown = true;
                            if self.folder == F_NOWPLAYING {
                                let start = self.queue_pos.map(|p| p + 1).unwrap_or(0);
                                if start >= len {
                                    shown = false;
                                } else {
                                    i = i.max(start);
                                }
                            }
                            self.list_focus = if shown { Some(i) } else { None };
                            if shown && ctx.input.take_key(Key::Enter) {
                                if let Some(kind) = self.row_kind_for_folder() {
                                    let li = self.list_focus_map.get(i).copied().unwrap_or(i);
                                    self.apply_row_action(kind, li, crate::rows::RowAction::Play);
                                }
                            }
                            if ctx.input.take_key(Key::Escape) {
                                self.list_focus = None;
                            }
                            // M opens the focused row's action menu (the same
                            // one the ellipsis and right-click show), so the
                            // row actions are reachable without a pointer.
                            if shown && ctx.input.take_key(Key::Char('m')) {
                                if let Some((id, r)) = ctx
                                    .try_get::<Option<(Id, Rect)>>(Id::new("focused-row-menu"))
                                    .flatten()
                                {
                                    ctx.set(id, r.center());
                                    crate::rows::open_menu(ctx, id);
                                    ctx.set(Id::new("focused-row-menu"), None::<(Id, Rect)>);
                                }
                            }
                        }
                    }
                }
                if ctrl && ctx.input.take_key(Key::Right) {
                    self.next_track(true);
                } else if ctrl && ctx.input.take_key(Key::Left) {
                    self.prev_track();
                } else if ctrl && ctx.input.take_key(Key::Char('b')) {
                    self.sidebar_open = !self.sidebar_open;
                } else if ctrl
                    && (ctx.input.take_key(Key::Char('s')) || ctx.input.take_key(Key::Char(',')))
                {
                    self.folder = F_SETTINGS;
                } else if ctrl && ctx.input.take_key(Key::Char('h')) {
                    self.folder = F_HOME;
                } else if ctrl && ctx.input.take_key(Key::Char('f')) {
                    if self.folder != F_SEARCH {
                        self.folder = F_SEARCH;
                    } else if let Some(sid) = self.search_id {
                        ctx.set_focus(Some(sid));
                    }
                } else if ctrl && ctx.input.take_key(Key::Char('l')) {
                    self.folder = F_LYRICS;
                } else if ctrl && ctx.input.take_key(Key::Char('q')) {
                    self.folder = F_QUEUE;
                } else if ctrl && ctx.input.take_key(Key::Char('n')) {
                    self.folder = F_NOWPLAYING;
                } else if let Some(n) = ctrl_digit {
                    // Page order matches folder indices 0..8 (Home first).
                    ctx.input.take_key(Key::Char((b'1' + n as u8) as char));
                    self.folder = n;
                } else if ctx.input.take_key(Key::Escape) {
                    // Exit immersive, then leave a browse page, then step
                    // back through navigation history. Nothing else: Esc
                    // must not teleport to Search from Settings or Queue.
                    if self.lyrics_immersive {
                        self.lyrics_immersive = false;
                    } else if self.folder == crate::F_ALBUM || self.folder == crate::F_ARTIST {
                        let back = self.browse_from;
                        self.album_page = None;
                        self.artist_page = None;
                        self.folder = back;
                    } else if let Some(back) = self.back_stack.pop() {
                        self.folder = back;
                        // Already accounted for: don't push the current
                        // page back onto the stack next frame.
                        self.prev_folder = back;
                    }
                } else if !self.text_focus
                    && self.folder == F_LYRICS
                    && ctx.input.take_key(Key::Char('f'))
                {
                    // Immersive lyrics: hide sidebar + player, keep only words.
                    self.lyrics_immersive = !self.lyrics_immersive;
                } else if !self.text_focus && ctx.input.take_key(Key::Char('/')) {
                    self.folder = F_SEARCH;
                    if let Some(sid) = self.search_id {
                        ctx.set_focus(Some(sid));
                    }
                } else if !self.text_focus && ctx.input.take_key(Key::Char('?')) {
                    self.show_shortcuts = true;
                } else if !ctrl && !self.text_focus && ctx.input.take_key(Key::Char('a')) {
                    self.cycle_ab_loop();
                } else if !self.text_focus && ctx.input.take_key(Key::Space) {
                    self.toggle_playback();
                } else if !self.text_focus && ctx.input.take_key(Key::Right) {
                    self.seek_by(10.0);
                } else if !self.text_focus && ctx.input.take_key(Key::Left) {
                    self.seek_by(-10.0);
                } else if !self.text_focus && ctx.input.take_key(Key::Up) {
                    self.set_volume(self.library.volume + 0.1);
                } else if !self.text_focus && ctx.input.take_key(Key::Down) {
                    self.set_volume(self.library.volume - 0.1);
                }
            }
        }
        // Enter submits only while the search field has focus; pressing
        // Enter on Home or Queue with an old query must not jump to Search.
        if self.search_focused
            && !self.show_palette
            && !self.show_studio
            && ctx.input.take_key(Key::Enter)
        {
            self.submit_search();
        }
        self.draw_command_palette(ctx);
        self.draw_audio_studio(ctx);

        if self.show_shortcuts {
            let mut open = true;
            let mut close_modal = false;
            let pal = self.palette();
            rust_glass::widgets::dialog::modal(
                ctx,
                Id::new("shortcuts-modal"),
                &mut open,
                420.0,
                |ui| {
                    ui.heading("Keyboard shortcuts");
                    ui.space(theme::SPACE_8);
                    for (keys, what) in settings_page::SHORTCUTS {
                        ui.horizontal(|ui| {
                            ui.vertical(120.0, |ui| {
                                ui.styled_text(
                                    keys,
                                    TextStyle::new(theme::TYPE_13).weight(Weight::Semibold),
                                    pal.text_primary,
                                );
                            });
                            ui.caption(what);
                        });
                        ui.space(theme::SPACE_4);
                    }
                    ui.space(theme::SPACE_8);
                    ui.horizontal(|ui| {
                        if ui.button("Close").clicked() {
                            close_modal = true;
                        }
                        ui.caption("Esc or ? closes");
                    });
                },
            );
            if !open || close_modal {
                self.show_shortcuts = false;
            }
        }
    }
}
