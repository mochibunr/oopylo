use std::collections::HashSet;

use rust_glass::prelude::*;

use crate::provider::Command;
use crate::rows::RowKind;
use crate::track::TrackItem;
use crate::views::{self, empty_state, track_list, ViewOutcome};
use crate::{OopyloApp, SearchCat};

/// One album or artist search result.
struct Card {
    id: String,
    title: String,
    sub: String,
    thumbnail: Option<String>,
}

impl OopyloApp {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_search_page(
        &mut self,
        ui: &mut Ui,
        bottom: f32,
        screen_w: f32,
        fav_ids: &HashSet<String>,
        playlist_names: &[String],
        download_ids: &HashSet<String>,
        current_id_str: Option<&str>,
        sidebar_toggle: &mut bool,
        album_open_flag: &mut Option<String>,
        artist_open_flag: &mut Option<String>,
        outcome: &mut Option<ViewOutcome>,
        local_outcome: &mut Option<ViewOutcome>,
    ) {
        let subtitle = if self.search_loading {
            Some("Searching…".to_string())
        } else if !self.results.is_empty() {
            Some(format!("{} songs", self.results.len()))
        } else {
            None
        };
        views::page_header(
            ui,
            "Search",
            subtitle,
            self.sidebar_open,
            sidebar_toggle,
            |_| {},
        );
        // Narrow window, collapsed sidebar, or compact rail: the
        // sidebar field is not reachable, so the page carries
        // its own (compact_player covers the dragged-to-rail
        // case on a wide window, which the width check misses).
        let page_search = screen_w <= 820.0 || !self.sidebar_open || self.compact_player;
        if page_search {
            ui.horizontal(|ui| {
                let w = (ui.available_width().min(420.0) - 84.0).max(120.0);
                let r = ui.add(TextEdit::new(&mut self.query).hint("Search").width(w));
                // Same captures as the sidebar field so recent-
                // search suggestions and Ctrl+F/'/' focus work.
                self.search_rect = Some(r.rect);
                self.search_id = Some(r.id);
                self.search_focused = r.focused;
                if r.focused {
                    self.text_focus = true;
                }
                if ui.button("Search").clicked() {
                    self.submit_search();
                }
            });
            ui.space(6.0);
        }
        ui.horizontal(|ui| {
            for (cat, label) in [
                (SearchCat::Songs, "Songs"),
                (SearchCat::Albums, "Albums"),
                (SearchCat::Artists, "Artists"),
            ] {
                let active = self.search_cat == cat;
                let resp = crate::rows::soft_pill_button(
                    ui,
                    label,
                    None,
                    false,
                    active,
                    false,
                    "Search category",
                );
                if resp.clicked() {
                    self.search_cat = cat;
                    self.album_results.clear();
                    self.artist_results.clear();
                    self.results.clear();
                    // A search already in flight must not swallow
                    // this category's resubmit.
                    self.search_loading = false;
                    if !self.query.trim().is_empty() {
                        self.submit_search();
                    }
                }
            }
        });
        ui.space(6.0);
        // Instant local matches: shown on keystroke (debounce
        // pending) and while the remote search is in flight.
        let show_local = self.search_cat == SearchCat::Songs
            && !self.local_matches.is_empty()
            && (self.search_loading || self.live_search_due.is_some());
        if self.search_loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(&self.status);
            });
        }
        if show_local {
            ui.caption("IN YOUR LIBRARY");
            ui.space(4.0);
            *local_outcome = track_list(
                ui,
                RowKind::Local,
                &self.local_matches,
                &self.artwork,
                fav_ids,
                current_id_str,
                playlist_names,
                "local-matches",
                6.0,
                bottom,
                &mut self.hover_key,
                download_ids,
                None,
            );
        } else if self.search_loading {
            // Spinner only (no local matches to show).
        } else if self.results.is_empty()
            && self.album_results.is_empty()
            && self.artist_results.is_empty()
        {
            if !self.status.is_empty() {
                ui.horizontal(|ui| {
                    ui.label(&self.status);
                    if self.search_failed_query.is_some() && ui.button("Retry").clicked() {
                        self.submit_search();
                    }
                });
            }
            empty_state(
                ui,
                "Find something to listen to",
                "Search in the sidebar, then click a song to play it.",
                Some("Unofficial YouTube source."),
            );
        } else {
            match self.search_cat {
                SearchCat::Albums => {
                    let cards: Vec<Card> = self
                        .album_results
                        .iter()
                        .map(|a| Card {
                            id: a.browse_id.clone(),
                            title: a.title.clone(),
                            sub: match (&a.artist, a.year.as_deref()) {
                                (Some(ar), Some(y)) => format!("{ar} · {y}"),
                                (Some(ar), None) => ar.clone(),
                                (None, Some(y)) => y.to_string(),
                                (None, None) => String::new(),
                            },
                            thumbnail: a.thumbnail.clone(),
                        })
                        .collect();
                    if let Some(id) = self.result_cards(ui, "albums", &cards, 8.0, bottom) {
                        *album_open_flag = Some(id);
                    }
                }
                SearchCat::Artists => {
                    let cards: Vec<Card> = self
                        .artist_results
                        .iter()
                        .map(|a| Card {
                            id: a.browse_id.clone(),
                            title: a.name.clone(),
                            sub: a
                                .subscribers
                                .clone()
                                .unwrap_or_else(|| "Artist".to_string()),
                            thumbnail: a.thumbnail.clone(),
                        })
                        .collect();
                    // Artists are round, albums square.
                    if let Some(id) = self.result_cards(ui, "artists", &cards, 26.0, bottom) {
                        *artist_open_flag = Some(id);
                    }
                }
                SearchCat::Songs => {
                    *outcome = track_list(
                        ui,
                        RowKind::Search,
                        &self.results,
                        &self.artwork,
                        fav_ids,
                        current_id_str,
                        playlist_names,
                        "results",
                        6.0,
                        bottom,
                        &mut self.hover_key,
                        download_ids,
                        self.list_focus,
                    );
                }
            }
        }
    }

    /// Picture rows for album and artist results. Returns the clicked id.
    fn result_cards(
        &mut self,
        ui: &mut Ui,
        list: &'static str,
        cards: &[Card],
        corner: f32,
        bottom: f32,
    ) -> Option<String> {
        let pal = self.palette();
        let mut clicked = None;
        ScrollArea::new()
            .id(list)
            .insets(0.0, bottom)
            .fade(24.0, 24.0)
            .show(ui, |ui| {
                for card in cards {
                    let key = format!("browse:{}", card.id);
                    let art = self.artwork.get(&key).copied();
                    if art.is_none() {
                        self.request_card_art(key, card.thumbnail.as_deref());
                    }
                    let title =
                        ui.layout_text(&card.title, &TextStyle::new(15.0).weight(Weight::Medium));
                    let sub = ui.layout_text(&card.sub, &TextStyle::new(13.0));
                    let resp = ui.allocate_response(vec2(ui.available_width(), 64.0), Sense::Click);
                    let r = resp.rect;
                    let pic = rect(r.min.x + 8.0, r.center().y - 26.0, 52.0, 52.0);
                    let mut p = ui.painter();
                    if resp.hovered() {
                        p.fill(r, Corner::Radius(10.0), pal.hover);
                    }
                    match art {
                        Some(id) => {
                            let uv = rect(0.0, 0.0, 1.0, 1.0);
                            p.image(pic, Corner::Radius(corner), id, uv, Color::WHITE);
                        }
                        None => {
                            p.fill(pic, Corner::Radius(corner), pal.surface_raised);
                        }
                    }
                    let x = pic.max.x + 14.0;
                    p.text(
                        vec2(x, r.center().y - title.size.y),
                        &title,
                        pal.text_primary,
                    );
                    p.text(vec2(x, r.center().y + 3.0), &sub, pal.text_secondary);
                    if resp.clicked() {
                        clicked = Some(card.id.clone());
                    }
                }
            });
        clicked
    }

    fn request_card_art(&mut self, key: String, thumbnail: Option<&str>) {
        let Some(url) = thumbnail else {
            return;
        };
        if !self.artwork_requested.insert(key.clone()) {
            return;
        }
        self.art_pending += 1;
        let _ = self.provider.cmd.send(Command::Artwork(TrackItem {
            video_id: key,
            title: String::new(),
            artist: String::new(),
            album: None,
            album_id: None,
            artist_id: None,
            duration: None,
            duration_secs: None,
            artwork: Some(url.to_string()),
        }));
    }
}
