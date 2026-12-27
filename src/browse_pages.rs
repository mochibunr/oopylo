use std::collections::HashSet;

use rust_glass::prelude::*;

use crate::rows::RowKind;
use crate::track::TrackItem;
use crate::views::{self, track_list, ViewOutcome};
use crate::OopyloApp;

impl OopyloApp {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_album_page(
        &mut self,
        ui: &mut Ui,
        bottom: f32,
        fav_ids: &HashSet<String>,
        playlist_names: &[String],
        download_ids: &HashSet<String>,
        current_id_str: Option<&str>,
        sidebar_toggle: &mut bool,
        album_open_flag: &mut Option<String>,
        album_play_first: &mut bool,
    ) -> Option<ViewOutcome> {
        let mut outcome = None;
        let page_title = self
            .album_page
            .as_ref()
            .map(|p| p.title.clone())
            .unwrap_or_default();
        let page_artist = self.album_page.as_ref().and_then(|p| p.artist.clone());
        let page_year = self.album_page.as_ref().and_then(|p| p.year.clone());
        let page_loading = self.album_page.as_ref().map(|p| p.loading).unwrap_or(true);
        let cover_id = self
            .album_page
            .as_ref()
            .and_then(|p| self.album_art.get(&p.browse_id).copied());
        ui.space(10.0);
        ui.horizontal(|ui| {
            views::draw_sidebar_toggle(ui, self.sidebar_open, sidebar_toggle, false);
            ui.heading(if page_title.is_empty() {
                crate::ytm::hero_label(crate::ytm::TargetKind::Album)
            } else {
                &page_title
            });
        });
        ui.space(2.0);
        if let Some(a) = &page_artist {
            ui.caption(a);
        }
        if let Some(y) = &page_year {
            ui.caption(y);
        }
        ui.space(10.0);
        if page_loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Loading album…");
            });
        } else if let Some(page) = self.album_page.as_ref() {
            if page.tracks.is_empty() {
                // Failed or empty load: say so and offer Retry
                // instead of a silently blank page.
                ui.horizontal(|ui| {
                    ui.label("Nothing loaded for this album.");
                    if ui.button("Retry").clicked() {
                        *album_open_flag = Some(page.browse_id.clone());
                    }
                });
            }
            if !page.tracks.is_empty() {
                let play = crate::rows::soft_pill_button(
                    ui,
                    "Play",
                    Some(Icon::Play),
                    false,
                    false,
                    false,
                    "Play album",
                );
                if play.clicked() {
                    *album_play_first = true;
                }
            }
            ui.space(8.0);
            let tracks_for_list: Vec<TrackItem> = page.tracks.clone();
            if let Some(id) = cover_id {
                ui.image(id, vec2(120.0, 120.0), 12.0);
            }
            outcome = track_list(
                ui,
                RowKind::Album,
                &tracks_for_list,
                &self.artwork,
                fav_ids,
                current_id_str,
                playlist_names,
                "album",
                6.0,
                bottom,
                &mut self.hover_key,
                download_ids,
                self.list_focus,
            );
        }
        outcome
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_artist_page(
        &mut self,
        ui: &mut Ui,
        bottom: f32,
        fav_ids: &HashSet<String>,
        playlist_names: &[String],
        download_ids: &HashSet<String>,
        current_id_str: Option<&str>,
        sidebar_toggle: &mut bool,
        artist_open_flag: &mut Option<String>,
        album_open_flag: &mut Option<String>,
    ) -> Option<ViewOutcome> {
        let mut outcome = None;
        let page_name = self
            .artist_page
            .as_ref()
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let subs = self
            .artist_page
            .as_ref()
            .and_then(|p| p.subscribers.clone());
        let page_loading = self.artist_page.as_ref().map(|p| p.loading).unwrap_or(true);
        let art_key = self
            .artist_page
            .as_ref()
            .map(|p| format!("artist:{}", p.browse_id));
        let cover_id = art_key
            .as_ref()
            .and_then(|k| self.album_art.get(k).copied());
        ui.space(10.0);
        ui.horizontal(|ui| {
            views::draw_sidebar_toggle(ui, self.sidebar_open, sidebar_toggle, false);
            ui.heading(if page_name.is_empty() {
                crate::ytm::hero_label(crate::ytm::TargetKind::Artist)
            } else {
                &page_name
            });
        });
        ui.space(2.0);
        if let Some(s) = &subs {
            ui.caption(s);
        }
        ui.space(10.0);
        if page_loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Loading artist…");
            });
        } else if let Some(page) = self.artist_page.as_ref() {
            if page.top.is_empty() && page.albums.is_empty() {
                ui.horizontal(|ui| {
                    ui.label("Nothing loaded for this artist.");
                    if ui.button("Retry").clicked() {
                        *artist_open_flag = Some(page.browse_id.clone());
                    }
                });
            }
            if let Some(id) = cover_id {
                ui.image(id, vec2(120.0, 120.0), 12.0);
            }
            if !page.top.is_empty() {
                ui.caption("TOP SONGS");
                ui.space(2.0);
                let top_for_list: Vec<TrackItem> = page.top.clone();
                outcome = track_list(
                    ui,
                    RowKind::ArtistTop,
                    &top_for_list,
                    &self.artwork,
                    fav_ids,
                    current_id_str,
                    playlist_names,
                    "artist-top",
                    6.0,
                    bottom,
                    &mut self.hover_key,
                    download_ids,
                    self.list_focus,
                );
            }
            if !page.albums.is_empty() {
                ui.space(8.0);
                ui.caption("ALBUMS");
                ui.space(2.0);
                for a in &page.albums {
                    if ui.button(a.title.as_str()).clicked() {
                        *album_open_flag = Some(a.browse_id.clone());
                    }
                }
            }
        }
        outcome
    }
}
