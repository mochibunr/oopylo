//! Spotlight-style Command Palette (`Ctrl+K`): jump to any page, playlist,
//! playback/settings action, or library track from anywhere.

use rust_glass::input::Key;
use rust_glass::prelude::*;

use crate::dsp::EqPreset;
use crate::settings::ThemeMode;
use crate::theme::{self, Palette};
use crate::track::TrackItem;
use crate::{
    OopyloApp, F_DOWNLOADS, F_FAVORITES, F_HISTORY, F_HOME, F_LYRICS, F_NOWPLAYING,
    F_PLAYLIST_BASE, F_QUEUE, F_SEARCH, F_SETTINGS,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaletteAction {
    GoPage(usize),
    TogglePlay,
    NextTrack,
    PrevTrack,
    ToggleShuffle,
    CycleRepeat,
    ToggleMute,
    ToggleImmersive,
    ToggleEq,
    OpenStudio,
    ApplyPreset(EqPreset),
    NextEqPreset,
    ToggleNormalize,
    SetTheme(ThemeMode),
    ShowShortcuts,
    PlayTrack(String),
}

#[derive(Clone, Debug)]
pub struct PaletteItem {
    pub title: String,
    pub subtitle: String,
    pub action: PaletteAction,
}

/// Case-insensitive substring/subsequence scoring (higher is better).
/// Returns `None` when `query` does not match `item`.
pub fn match_score(query: &str, title: &str, subtitle: &str) -> Option<i32> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Some(0);
    }
    let t = title.to_lowercase();
    let s = subtitle.to_lowercase();
    if t == q {
        return Some(100);
    }
    if t.starts_with(&q) {
        return Some(85);
    }
    if t.contains(&q) {
        return Some(65);
    }
    if s.contains(&q) {
        return Some(40);
    }
    // Simple subsequence match on title.
    let mut qi = q.chars().peekable();
    for ch in t.chars() {
        if qi.peek() == Some(&ch) {
            qi.next();
            if qi.peek().is_none() {
                return Some(25);
            }
        }
    }
    None
}

/// Filter and rank palette items, capped to `limit` results.
pub fn filter_items<'a>(
    items: &'a [PaletteItem],
    query: &str,
    limit: usize,
) -> Vec<&'a PaletteItem> {
    let mut scored: Vec<(i32, usize, &PaletteItem)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| {
            match_score(query, &item.title, &item.subtitle).map(|score| (score, i, item))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored
        .into_iter()
        .take(limit)
        .map(|(_, _, item)| item)
        .collect()
}

impl OopyloApp {
    fn build_palette_items(&self) -> Vec<PaletteItem> {
        let mut items = vec![
            PaletteItem {
                title: "Play / Pause".into(),
                subtitle: "Playback · Space".into(),
                action: PaletteAction::TogglePlay,
            },
            PaletteItem {
                title: "Next track".into(),
                subtitle: "Playback · Ctrl+Right".into(),
                action: PaletteAction::NextTrack,
            },
            PaletteItem {
                title: "Previous track".into(),
                subtitle: "Playback · Ctrl+Left".into(),
                action: PaletteAction::PrevTrack,
            },
            PaletteItem {
                title: "Toggle shuffle".into(),
                subtitle: "Playback".into(),
                action: PaletteAction::ToggleShuffle,
            },
            PaletteItem {
                title: "Cycle repeat".into(),
                subtitle: "Playback (Off / All / One)".into(),
                action: PaletteAction::CycleRepeat,
            },
            PaletteItem {
                title: "Toggle mute".into(),
                subtitle: "Audio".into(),
                action: PaletteAction::ToggleMute,
            },
            PaletteItem {
                title: "Open Audio Studio".into(),
                subtitle: "Audio · EQ, Nightcore, Sped Up, Reverb, Speed & Bass".into(),
                action: PaletteAction::OpenStudio,
            },
            PaletteItem {
                title: "Preset: Nightcore".into(),
                subtitle: "Audio Studio · 1.25× speed + bass + sparkle".into(),
                action: PaletteAction::ApplyPreset(EqPreset::Nightcore),
            },
            PaletteItem {
                title: "Preset: Sped Up".into(),
                subtitle: "Audio Studio · 1.15× speed".into(),
                action: PaletteAction::ApplyPreset(EqPreset::SpedUp),
            },
            PaletteItem {
                title: "Preset: Slowed + Reverb".into(),
                subtitle: "Audio Studio · 0.85× speed + echo/reverb".into(),
                action: PaletteAction::ApplyPreset(EqPreset::SlowedReverb),
            },
            PaletteItem {
                title: "Preset: Reverb".into(),
                subtitle: "Audio Studio · lush echo/reverb".into(),
                action: PaletteAction::ApplyPreset(EqPreset::Reverb),
            },
            PaletteItem {
                title: if self.settings.audio.eq_enabled {
                    "Disable Audio Studio / EQ".into()
                } else {
                    "Enable Audio Studio / EQ".into()
                },
                subtitle: format!("Audio · {}", self.settings.audio.eq_preset.label()),
                action: PaletteAction::ToggleEq,
            },
            PaletteItem {
                title: "Cycle EQ preset".into(),
                subtitle: format!("Audio · Current: {}", self.settings.audio.eq_preset.label()),
                action: PaletteAction::NextEqPreset,
            },
            PaletteItem {
                title: if self.settings.audio.normalize_volume {
                    "Disable volume normalization".into()
                } else {
                    "Enable volume normalization".into()
                },
                subtitle: "Audio".into(),
                action: PaletteAction::ToggleNormalize,
            },
            PaletteItem {
                title: "Toggle immersive lyrics".into(),
                subtitle: "Lyrics · F".into(),
                action: PaletteAction::ToggleImmersive,
            },
            PaletteItem {
                title: "Theme: Auto".into(),
                subtitle: "Appearance".into(),
                action: PaletteAction::SetTheme(ThemeMode::Auto),
            },
            PaletteItem {
                title: "Theme: Dark".into(),
                subtitle: "Appearance".into(),
                action: PaletteAction::SetTheme(ThemeMode::Dark),
            },
            PaletteItem {
                title: "Theme: Light".into(),
                subtitle: "Appearance".into(),
                action: PaletteAction::SetTheme(ThemeMode::Light),
            },
            PaletteItem {
                title: "Keyboard shortcuts".into(),
                subtitle: "Help · ?".into(),
                action: PaletteAction::ShowShortcuts,
            },
            // Pages
            PaletteItem {
                title: "Home".into(),
                subtitle: "Page · Ctrl+H".into(),
                action: PaletteAction::GoPage(F_HOME),
            },
            PaletteItem {
                title: "Search".into(),
                subtitle: "Page · Ctrl+F".into(),
                action: PaletteAction::GoPage(F_SEARCH),
            },
            PaletteItem {
                title: "Now Playing".into(),
                subtitle: "Page · Ctrl+N".into(),
                action: PaletteAction::GoPage(F_NOWPLAYING),
            },
            PaletteItem {
                title: "Queue".into(),
                subtitle: "Page · Ctrl+Q".into(),
                action: PaletteAction::GoPage(F_QUEUE),
            },
            PaletteItem {
                title: "Lyrics".into(),
                subtitle: "Page · Ctrl+L".into(),
                action: PaletteAction::GoPage(F_LYRICS),
            },
            PaletteItem {
                title: "Favorites".into(),
                subtitle: "Page".into(),
                action: PaletteAction::GoPage(F_FAVORITES),
            },
            PaletteItem {
                title: "History".into(),
                subtitle: "Page".into(),
                action: PaletteAction::GoPage(F_HISTORY),
            },
            PaletteItem {
                title: "Downloads".into(),
                subtitle: "Page".into(),
                action: PaletteAction::GoPage(F_DOWNLOADS),
            },
            PaletteItem {
                title: "Settings".into(),
                subtitle: "Page · Ctrl+,".into(),
                action: PaletteAction::GoPage(F_SETTINGS),
            },
        ];

        for (i, pl) in self.library.playlists.iter().enumerate() {
            items.push(PaletteItem {
                title: pl.name.clone(),
                subtitle: format!("Playlist · {} songs", pl.tracks.len()),
                action: PaletteAction::GoPage(F_PLAYLIST_BASE + i),
            });
        }

        // Deduplicated tracks from queue, favorites, and recent history.
        let mut seen = std::collections::HashSet::new();
        let mut push_track = |t: &TrackItem, where_label: &str| {
            if seen.insert(t.video_id.clone()) {
                items.push(PaletteItem {
                    title: t.title.clone(),
                    subtitle: format!("{} · {}", t.artist, where_label),
                    action: PaletteAction::PlayTrack(t.video_id.clone()),
                });
            }
        };
        for t in &self.library.queue {
            push_track(t, "Queue");
        }
        for t in &self.library.favorites {
            push_track(t, "Favorite");
        }
        for h in self.library.history.iter().take(40) {
            push_track(&h.track, "History");
        }
        items
    }

    fn execute_palette_action(&mut self, action: PaletteAction) {
        match action {
            PaletteAction::GoPage(p) => {
                self.folder = p;
            }
            PaletteAction::TogglePlay => self.toggle_playback(),
            PaletteAction::NextTrack => self.next_track(true),
            PaletteAction::PrevTrack => self.prev_track(),
            PaletteAction::ToggleShuffle => self.toggle_shuffle(),
            PaletteAction::CycleRepeat => self.cycle_repeat(),
            PaletteAction::ToggleMute => {
                let target = if self.library.volume > 0.0 {
                    0.0
                } else {
                    self.prev_volume.max(0.2)
                };
                self.set_volume(target);
            }
            PaletteAction::ToggleImmersive => {
                self.folder = F_LYRICS;
                self.lyrics_immersive = !self.lyrics_immersive;
            }
            PaletteAction::OpenStudio => {
                self.show_studio = true;
            }
            PaletteAction::ApplyPreset(preset) => {
                self.apply_studio_preset(preset);
                self.pending_toast = Some(format!("Audio Studio: {}", preset.label()));
            }
            PaletteAction::ToggleEq => {
                self.settings.audio.eq_enabled = !self.settings.audio.eq_enabled;
                self.audio.set_dsp(&self.settings.audio);
                self.save_settings();
            }
            PaletteAction::NextEqPreset => {
                let idx = EqPreset::CLICKABLE
                    .iter()
                    .position(|p| *p == self.settings.audio.eq_preset)
                    .unwrap_or(0);
                let next = EqPreset::CLICKABLE[(idx + 1) % EqPreset::CLICKABLE.len()];
                self.apply_studio_preset(next);
                self.pending_toast = Some(format!("Audio Studio: {}", next.label()));
            }
            PaletteAction::ToggleNormalize => {
                self.settings.audio.normalize_volume = !self.settings.audio.normalize_volume;
                self.audio.set_dsp(&self.settings.audio);
                self.save_settings();
            }
            PaletteAction::SetTheme(mode) => {
                self.settings.appearance.theme = mode;
                self.save_settings();
            }
            PaletteAction::ShowShortcuts => {
                self.show_shortcuts = true;
            }
            PaletteAction::PlayTrack(vid) => {
                if let Some(track) = self.track_by_id(&vid) {
                    self.play_found_track(track);
                }
            }
        }
    }

    /// Render the `Ctrl+K` Command Palette overlay when open.
    pub(crate) fn draw_command_palette(&mut self, ctx: &mut Context) {
        if !self.show_palette {
            return;
        }
        let items = self.build_palette_items();
        let filtered: Vec<PaletteItem> = filter_items(&items, &self.palette_query, 10)
            .into_iter()
            .cloned()
            .collect();
        if !filtered.is_empty() {
            self.palette_sel = self.palette_sel.min(filtered.len() - 1);
        } else {
            self.palette_sel = 0;
        }

        let mut close = false;
        let mut run: Option<PaletteAction> = None;

        if ctx.input.take_key(Key::Escape) {
            close = true;
        } else if ctx.input.take_key(Key::Down) && !filtered.is_empty() {
            self.palette_sel = (self.palette_sel + 1) % filtered.len();
        } else if ctx.input.take_key(Key::Up) && !filtered.is_empty() {
            self.palette_sel = if self.palette_sel == 0 {
                filtered.len() - 1
            } else {
                self.palette_sel - 1
            };
        } else if ctx.input.take_key(Key::Enter) {
            if let Some(item) = filtered.get(self.palette_sel) {
                run = Some(item.action.clone());
                close = true;
            }
        }

        let pal: Palette = self.palette();
        let mut open = true;
        let prev_query = self.palette_query.clone();
        rust_glass::widgets::dialog::modal(
            ctx,
            Id::new("command-palette"),
            &mut open,
            520.0,
            |ui| {
                let r = ui.add(
                    TextEdit::new(&mut self.palette_query)
                        .hint("Type a command, page, or song…")
                        .width(ui.available_width()),
                );
                if self.palette_focus_next {
                    ui.ctx.set_focus(Some(r.id));
                    self.palette_focus_next = false;
                }
                ui.space(theme::SPACE_8);
                if filtered.is_empty() {
                    ui.caption("No matching commands or tracks.");
                } else {
                    for (i, item) in filtered.iter().enumerate() {
                        let selected = i == self.palette_sel;
                        let row_w = ui.available_width();
                        let resp = ui.allocate_response(vec2(row_w, 40.0), Sense::Click);
                        let row_r = resp.rect;
                        if resp.hovered {
                            self.palette_sel = i;
                        }
                        let title_layout = ui.layout_text(
                            &item.title,
                            &TextStyle::new(theme::TYPE_13).weight(Weight::Medium),
                        );
                        let sub_layout =
                            ui.layout_text(&item.subtitle, &TextStyle::new(theme::TYPE_11));
                        let mut p = ui.painter();
                        if selected {
                            p.fill(row_r, Corner::Radius(theme::RADIUS_8), pal.accent_soft);
                            p.fill(
                                rect(
                                    row_r.min.x + 2.0,
                                    row_r.min.y + 8.0,
                                    3.0,
                                    row_r.height() - 16.0,
                                ),
                                Corner::Circular(1.5),
                                pal.accent,
                            );
                        }
                        p.text(
                            vec2(row_r.min.x + 12.0, row_r.min.y + 6.0),
                            &title_layout,
                            pal.text_primary,
                        );
                        p.text(
                            vec2(row_r.min.x + 12.0, row_r.min.y + 22.0),
                            &sub_layout,
                            pal.text_tertiary,
                        );
                        if resp.clicked() {
                            run = Some(item.action.clone());
                            close = true;
                        }
                    }
                    ui.space(theme::SPACE_8);
                    ui.caption("↑↓ Navigate  ·  Enter Run  ·  Esc Close");
                }
            },
        );
        if self.palette_query != prev_query {
            self.palette_sel = 0;
        }
        if !open || close {
            self.show_palette = false;
            self.palette_query.clear();
            self.palette_sel = 0;
        }
        if let Some(action) = run {
            self.execute_palette_action(action);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_ranking_and_filter() {
        let items = vec![
            PaletteItem {
                title: "Settings".into(),
                subtitle: "Page".into(),
                action: PaletteAction::GoPage(F_SETTINGS),
            },
            PaletteItem {
                title: "Search".into(),
                subtitle: "Page".into(),
                action: PaletteAction::GoPage(F_SEARCH),
            },
            PaletteItem {
                title: "Toggle shuffle".into(),
                subtitle: "Playback".into(),
                action: PaletteAction::ToggleShuffle,
            },
        ];
        let res = filter_items(&items, "set", 10);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].title, "Settings");

        let play = filter_items(&items, "playback", 10);
        assert_eq!(play.len(), 1);
        assert_eq!(play[0].title, "Toggle shuffle");

        let subseq = filter_items(&items, "tsh", 10);
        assert_eq!(subseq.len(), 1);
        assert_eq!(subseq[0].title, "Toggle shuffle");
    }
}
