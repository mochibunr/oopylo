//! Spotify-style Home page: local-time greeting, responsive quick-access tile
//! grid (2×3 / 3×2), and square-artwork card shelves (*Jump Back In*,
//! *Made For You*, *Your Playlists*).

use rust_glass::prelude::*;

use crate::rows::truncate;
use crate::theme::{self, Palette};
use crate::track::TrackItem;
use crate::ui_kit::{art_outline_color, section_header};
use crate::views;
use crate::{OopyloApp, F_PLAYLIST_BASE, F_SEARCH};

/// Local-time greeting based on the cached OS UTC offset.
fn greeting(now_secs: i64) -> &'static str {
    let local = now_secs + views::local_utc_offset_secs();
    let hour = local.rem_euclid(86_400) / 3600;
    if (5..12).contains(&hour) {
        "Good morning"
    } else if (12..18).contains(&hour) {
        "Good afternoon"
    } else {
        "Good evening"
    }
}

/// Static scroll ids for the Home-feed carousels (rust-glass ids are
/// `&'static str`); shelves beyond the last entry share one id.
const FEED_SCROLL_IDS: [&str; 16] = [
    "home-feed-0",
    "home-feed-1",
    "home-feed-2",
    "home-feed-3",
    "home-feed-4",
    "home-feed-5",
    "home-feed-6",
    "home-feed-7",
    "home-feed-8",
    "home-feed-9",
    "home-feed-10",
    "home-feed-11",
    "home-feed-12",
    "home-feed-13",
    "home-feed-14",
    "home-feed-15",
];

/// Compact quick-access tile (56pt height): leading square art, 1-line title,
/// circular accent Play button revealed on hover.
fn quick_tile(
    ui: &mut Ui,
    pal: &Palette,
    art: Option<ImageId>,
    title: &str,
    width: f32,
    focused: bool,
) -> Response {
    const H: f32 = 56.0;
    let resp = ui.allocate_response(vec2(width, H), Sense::Click);
    let r = resp.rect;
    let bg = if resp.held {
        pal.pressed
    } else if resp.hovered {
        pal.surface_raised
    } else {
        pal.hover
    };
    let title_layout = ui.layout_text(
        &truncate(title, ((width - 118.0) / 6.5).clamp(4.0, 40.0) as usize),
        &TextStyle::new(theme::TYPE_13).weight(Weight::Semibold),
    );
    let mut p = ui.painter();
    p.fill(r, Corner::Radius(theme::RADIUS_8), bg);
    let art_r = rect(r.min.x, r.min.y, H, H);
    match art {
        Some(id) => p.image(
            art_r,
            Corner::Radius(theme::RADIUS_8),
            id,
            rect(0.0, 0.0, 1.0, 1.0),
            Color::WHITE,
        ),
        None => {
            p.fill(art_r, Corner::Radius(theme::RADIUS_8), pal.surface_raised);
            p.icon(art_r.center(), 20.0, Icon::Music, pal.text_tertiary);
        }
    }
    p.stroke(
        art_r,
        Corner::Radius(theme::RADIUS_8),
        1.0,
        art_outline_color(pal),
    );
    if focused {
        p.stroke(r, Corner::Radius(theme::RADIUS_8), 2.0, pal.accent);
    }
    let text_x = art_r.max.x + 12.0;
    let text_y = r.center().y - title_layout.size.y * 0.5;
    p.text(vec2(text_x, text_y), &title_layout, pal.text_primary);
    if resp.hovered || resp.held || focused {
        let btn_c = vec2(r.max.x - 22.0, r.center().y);
        p.fill(
            Rect::from_center_size(btn_c, Vec2::splat(30.0)),
            Corner::Circular(15.0),
            pal.accent,
        );
        p.icon(btn_c + vec2(1.0, 0.0), 13.0, Icon::Play, pal.on_accent);
    }
    resp
}

/// Square-artwork media card for shelves (*Jump Back In*, *Made For You*,
/// *Your Playlists*).
fn media_card(
    ui: &mut Ui,
    pal: &Palette,
    art: Option<ImageId>,
    title: &str,
    subtitle: &str,
    width: f32,
    focused: bool,
) -> Response {
    const PAD: f32 = 10.0;
    let art_size = (width - PAD * 2.0).max(80.0);
    let card_h = PAD + art_size + 8.0 + 38.0 + PAD;
    let resp = ui.allocate_response(vec2(width, card_h), Sense::Click);
    let r = resp.rect;
    let bg = if resp.held {
        pal.pressed
    } else if resp.hovered {
        pal.surface_raised
    } else {
        pal.hover
    };
    let max_chars = ((art_size / 6.8).max(10.0)) as usize;
    let title_l = ui.layout_text(
        &truncate(title, max_chars),
        &TextStyle::new(theme::TYPE_13).weight(Weight::Semibold),
    );
    let sub_l = ui.layout_text(
        &truncate(subtitle, max_chars + 4),
        &TextStyle::new(theme::TYPE_11),
    );
    let mut p = ui.painter();
    p.fill(r, Corner::Radius(theme::RADIUS_12), bg);

    let inner_rad = theme::concentric(theme::RADIUS_12, PAD);
    let art_r = rect(r.min.x + PAD, r.min.y + PAD, art_size, art_size);
    match art {
        Some(id) => p.image(
            art_r,
            Corner::Radius(inner_rad),
            id,
            rect(0.0, 0.0, 1.0, 1.0),
            Color::WHITE,
        ),
        None => {
            p.fill(art_r, Corner::Radius(inner_rad), pal.surface);
            p.icon(art_r.center(), 30.0, Icon::Music, pal.text_tertiary);
        }
    }
    p.stroke(
        art_r,
        Corner::Radius(inner_rad),
        1.0,
        art_outline_color(pal),
    );

    if focused {
        p.stroke(r, Corner::Radius(theme::RADIUS_12), 2.0, pal.accent);
    }

    // Floating circular accent Play button at bottom-right of cover on hover.
    if resp.hovered || resp.held || focused {
        let btn_c = vec2(art_r.max.x - 22.0, art_r.max.y - 22.0);
        p.fill(
            Rect::from_center_size(btn_c, Vec2::splat(34.0)),
            Corner::Circular(17.0),
            pal.accent,
        );
        p.icon(btn_c + vec2(1.0, 0.0), 14.0, Icon::Play, pal.on_accent);
    }

    let tx = r.min.x + PAD;
    let ty = art_r.max.y + 8.0;
    p.text(vec2(tx, ty), &title_l, pal.text_primary);
    p.text(vec2(tx, ty + 18.0), &sub_l, pal.text_secondary);
    resp
}

impl OopyloApp {
    /// Render the Spotify-style Home view.
    pub(crate) fn draw_home(
        &mut self,
        ui: &mut Ui,
        bottom: f32,
        now_secs: i64,
        sidebar_toggle: &mut bool,
    ) {
        let pal = self.palette();
        let stats = self.library.listening_stats();
        let subtitle = if stats.total_plays > 0 {
            let mins = stats.total_secs / 60;
            let dur_label = if mins >= 60 {
                format!("{}h {}m", mins / 60, mins % 60)
            } else {
                format!("{mins}m")
            };
            let top = stats
                .top_artist
                .as_ref()
                .map(|(a, _)| format!(" · Top: {a}"))
                .unwrap_or_default();
            Some(format!(
                "{} plays · {} · {} songs{}",
                stats.total_plays, dur_label, stats.unique_songs, top
            ))
        } else {
            None
        };

        let mut reshuffle = false;
        views::page_header(
            ui,
            greeting(now_secs),
            subtitle,
            self.sidebar_open,
            sidebar_toggle,
            |ui| {
                if ui.add(Button::new("Reshuffle").small()).clicked() {
                    reshuffle = true;
                }
            },
        );

        // Country charts and the YouTube Music feed count: a fresh install
        // with an empty library still gets a personalized Home instead of
        // the "start listening" wall.
        let has_anything = !self.home_tracks.is_empty()
            || !self.home_country.is_empty()
            || !self.home_feed.is_empty()
            || self.home_feed_loading
            || !self.library.history.is_empty()
            || !self.library.playlists.is_empty();
        if !has_anything {
            ui.space(theme::SPACE_32);
            let prev_align = ui.align;
            ui.align = Align::Center;
            ui.heading("Start your listening");
            ui.space(theme::SPACE_4);
            ui.label("Play a song or create a playlist, and Home fills with your picks.");
            ui.space(theme::SPACE_12);
            if ui.add(Button::new("Search music").prominent()).clicked() {
                self.folder = F_SEARCH;
            }
            ui.align = prev_align;
            return;
        }

        // Snapshot data we need to avoid borrow conflicts during interaction.
        // Home never recommends from listening history: these picks come
        // from saved preferences (see discovery.rs).
        let shelf_n = self.settings.home.cards_per_shelf as usize;
        let made_for_you: Vec<TrackItem> = self.home_tracks.iter().take(shelf_n).cloned().collect();
        let playlists: Vec<(usize, String, usize, Option<String>)> = self
            .library
            .playlists
            .iter()
            .enumerate()
            .take(shelf_n)
            .map(|(i, p)| {
                let first_id = p.tracks.first().map(|t| t.video_id.clone());
                (i, p.name.clone(), p.tracks.len(), first_id)
            })
            .collect();

        let mut play_track: Option<TrackItem> = None;
        let mut open_playlist: Option<usize> = None;
        let mut jump_queue: Option<usize> = None;
        // Home-feed interactions (applied after the draw).
        let mut more_feed = false;
        let mut retry_feed = false;
        let mut open_album: Option<String> = None;
        let mut open_artist: Option<String> = None;
        let mut playlist_toast = false;
        // Enter pressed on the focused card this frame (one-shot).
        let activate = std::mem::take(&mut self.home_activate);

        let total_cards = ScrollArea::new()
            .id("home-scroll")
            .insets(0.0, bottom)
            .fade(24.0, 24.0)
            .show(ui, |ui| {
                // Keyboard focus may be off-screen: use last frame's card
                // centers to keep it in view (same pattern as the queue).
                crate::views::scroll_focused_into_view(
                    ui,
                    "home-scroll",
                    &self.focus_centers,
                    self.home_focus,
                    bottom,
                );
                self.focus_centers.clear();
                let avail_w = ui.available_width().max(240.0);
                // Flat index across every focusable card, in draw order.
                let mut card_idx = 0usize;
                let focused = |i: usize| self.home_focus == Some(i);

                // ---- YouTube Music Home feed (Echo's Home) ----
                // Mixed shelves (songs, albums, artists, playlists) as
                // horizontal carousels, exactly like EchoMusic's browse
                // sections, then a "Show more" continuation. Region- and
                // account-localized by the provider session.
                if self.settings.home.show_ytm_feed {
                    if self.home_feed_loading && self.home_feed.is_empty() {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Loading your Home feed…");
                        });
                        ui.space(theme::SPACE_8);
                    }
                    if self.home_feed_error.is_some() {
                        ui.horizontal(|ui| {
                            ui.label("The Home feed could not load.");
                            if ui.add(Button::new("Retry").small()).clicked() {
                                retry_feed = true;
                            }
                        });
                        ui.space(theme::SPACE_8);
                    }
                    let feed_card_w = 150.0f32;
                    let feed_card_h = 10.0 + (feed_card_w - 20.0) + 8.0 + 38.0 + 10.0;
                    for (si, shelf) in self.home_feed.iter().enumerate() {
                        section_header(ui, &pal, &shelf.title, |_| {});
                        let sid = FEED_SCROLL_IDS[si.min(FEED_SCROLL_IDS.len() - 1)];
                        ScrollArea::horizontal()
                            .id(sid)
                            .height(feed_card_h)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    for item in &shelf.items {
                                        let art = self.artwork.get(item.art_key()).copied();
                                        let sub = item.subtitle();
                                        let resp = media_card(
                                            ui,
                                            &pal,
                                            art,
                                            item.title(),
                                            &sub,
                                            feed_card_w,
                                            false,
                                        );
                                        if resp.clicked() {
                                            match item {
                                                crate::provider::HomeItem::Track(t) => {
                                                    play_track = Some(t.clone())
                                                }
                                                crate::provider::HomeItem::Album(a) => {
                                                    open_album = Some(a.browse_id.clone())
                                                }
                                                crate::provider::HomeItem::Artist(a) => {
                                                    open_artist = Some(a.browse_id.clone())
                                                }
                                                crate::provider::HomeItem::Playlist(_) => {
                                                    playlist_toast = true
                                                }
                                            }
                                        }
                                        ui.space(theme::SPACE_8);
                                    }
                                });
                            });
                        ui.space(theme::SPACE_8);
                    }
                    if self.home_feed_token.is_some() {
                        if self.home_feed_loading {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.caption("Loading more…");
                            });
                        } else if ui.add(Button::new("Show more").small()).clicked() {
                            more_feed = true;
                        }
                        ui.space(theme::SPACE_8);
                    }
                }

                // ---- Quick-access tile grid (2×3 or 3×2) ----
                // Shortcuts to what you are doing: the queue first, then your
                // playlists. Deliberately not recommendation picks (those are
                // the shelves below - the tiles used to repeat them).
                enum QuickEntry {
                    Queue(usize),
                    Playlist(usize, String, Option<String>),
                }
                let mut quick: Vec<QuickEntry> = Vec::with_capacity(6);
                if self.settings.home.show_quick_access {
                    let qstart = self.queue_pos.unwrap_or(0);
                    for qi in qstart..self.library.queue.len().min(qstart + 4) {
                        quick.push(QuickEntry::Queue(qi));
                    }
                    for (pi, name, _, first_id) in &playlists {
                        if quick.len() >= 6 {
                            break;
                        }
                        quick.push(QuickEntry::Playlist(*pi, name.clone(), first_id.clone()));
                    }
                }
                if !quick.is_empty() {
                    let cols = if avail_w >= 680.0 { 3 } else { 2 };
                    let gap = theme::SPACE_8;
                    let tile_w = ((avail_w - gap * (cols - 1) as f32) / cols as f32).max(120.0);
                    for chunk in quick.chunks(cols) {
                        ui.horizontal(|ui| {
                            for (idx, item) in chunk.iter().enumerate() {
                                if idx > 0 {
                                    ui.space(gap);
                                }
                                let is_focused = focused(card_idx);
                                let top_y = ui.next_pos().y;
                                match item {
                                    QuickEntry::Queue(qi) => {
                                        let t = &self.library.queue[*qi];
                                        let art = self.artwork.get(&t.video_id).copied();
                                        let resp =
                                            quick_tile(ui, &pal, art, &t.title, tile_w, is_focused);
                                        if resp.clicked() || (activate && is_focused) {
                                            jump_queue = Some(*qi);
                                        }
                                        self.focus_centers
                                            .push((card_idx, top_y + resp.rect.height() / 2.0));
                                    }
                                    QuickEntry::Playlist(pi, name, first_id) => {
                                        let art = first_id
                                            .as_ref()
                                            .and_then(|id| self.artwork.get(id).copied());
                                        let resp =
                                            quick_tile(ui, &pal, art, name, tile_w, is_focused);
                                        if resp.clicked() || (activate && is_focused) {
                                            open_playlist = Some(F_PLAYLIST_BASE + *pi);
                                        }
                                        self.focus_centers
                                            .push((card_idx, top_y + resp.rect.height() / 2.0));
                                    }
                                }
                                card_idx += 1;
                            }
                        });
                        ui.space(gap);
                    }
                }

                // ---- Shelf helper: responsive card grid ----
                let card_gap = theme::SPACE_12;
                let cols = ((avail_w + card_gap) / 168.0).floor().clamp(2.0, 6.0) as usize;
                let card_w = ((avail_w - card_gap * (cols - 1) as f32) / cols as f32).max(118.0);

                // ---- Made For You shelf (preference picks) ----
                if self.settings.home.show_made_for_you && !made_for_you.is_empty() {
                    section_header(ui, &pal, "Made For You", |_| {});
                    for chunk in made_for_you.chunks(cols) {
                        ui.horizontal(|ui| {
                            for (idx, t) in chunk.iter().enumerate() {
                                if idx > 0 {
                                    ui.space(card_gap);
                                }
                                let is_focused = focused(card_idx);
                                let art = self.artwork.get(&t.video_id).copied();
                                let top_y = ui.next_pos().y;
                                let resp = media_card(
                                    ui, &pal, art, &t.title, &t.artist, card_w, is_focused,
                                );
                                if resp.clicked() || (activate && is_focused) {
                                    play_track = Some(t.clone());
                                }
                                self.focus_centers
                                    .push((card_idx, top_y + resp.rect.height() / 2.0));
                                card_idx += 1;
                            }
                        });
                    }
                }

                // ---- Popular in <region> shelf (country charts) ----
                // The source serves its charts for the session's country
                // (settings.system.region -> YouTube GL), so this is what
                // the user's country listens to, not a global list.
                if self.settings.home.show_country && !self.home_country.is_empty() {
                    let region = self.settings.system.region.clone();
                    section_header(ui, &pal, &format!("Popular in {region}"), |_| {});
                    let picks: Vec<TrackItem> =
                        self.home_country.iter().take(shelf_n).cloned().collect();
                    for chunk in picks.chunks(cols) {
                        ui.horizontal(|ui| {
                            for (idx, t) in chunk.iter().enumerate() {
                                if idx > 0 {
                                    ui.space(card_gap);
                                }
                                let is_focused = focused(card_idx);
                                let art = self.artwork.get(&t.video_id).copied();
                                let resp = media_card(
                                    ui, &pal, art, &t.title, &t.artist, card_w, is_focused,
                                );
                                if resp.clicked() || (activate && is_focused) {
                                    play_track = Some(t.clone());
                                }
                                card_idx += 1;
                            }
                        });
                    }
                }

                // ---- Because you like <artist> shelves ----
                if self.settings.home.show_made_for_you {
                    for (artist, tracks) in &self.home_because {
                        if tracks.is_empty() {
                            continue;
                        }
                        section_header(ui, &pal, &format!("Because you like {artist}"), |_| {});
                        for chunk in tracks.chunks(cols) {
                            ui.horizontal(|ui| {
                                for (idx, t) in chunk.iter().enumerate() {
                                    if idx > 0 {
                                        ui.space(card_gap);
                                    }
                                    let is_focused = focused(card_idx);
                                    let art = self.artwork.get(&t.video_id).copied();
                                    let resp = media_card(
                                        ui, &pal, art, &t.title, &t.artist, card_w, is_focused,
                                    );
                                    if resp.clicked() || (activate && is_focused) {
                                        play_track = Some(t.clone());
                                    }
                                    card_idx += 1;
                                }
                            });
                        }
                    }
                }

                // ---- Your Playlists shelf ----
                if self.settings.home.show_playlists && !playlists.is_empty() {
                    section_header(ui, &pal, "Your Playlists", |_| {});
                    for chunk in playlists.chunks(cols) {
                        ui.horizontal(|ui| {
                            for (idx, (pi, name, count, first_id)) in chunk.iter().enumerate() {
                                if idx > 0 {
                                    ui.space(card_gap);
                                }
                                let art = first_id
                                    .as_ref()
                                    .and_then(|id| self.artwork.get(id).copied());
                                let sub = if *count == 1 {
                                    "1 song".to_string()
                                } else {
                                    format!("{count} songs")
                                };
                                let is_focused = focused(card_idx);
                                let top_y = ui.next_pos().y;
                                let resp =
                                    media_card(ui, &pal, art, name, &sub, card_w, is_focused);
                                if resp.clicked() || (activate && is_focused) {
                                    open_playlist = Some(F_PLAYLIST_BASE + *pi);
                                }
                                self.focus_centers
                                    .push((card_idx, top_y + resp.rect.height() / 2.0));
                                card_idx += 1;
                            }
                        });
                    }
                }
                ui.space(theme::SPACE_16);
                card_idx
            });

        self.home_focus_len = total_cards;
        if self.home_focus.is_some_and(|f| f >= total_cards) {
            self.home_focus = None;
        }

        if reshuffle {
            // New seed for the weighted sample: same preferences, new order.
            self.home_seed_nonce = self.home_seed_nonce.wrapping_add(1);
            self.home_key = None;
        }
        if more_feed {
            if let Some(token) = self.home_feed_token.clone() {
                self.home_feed_loading = true;
                let _ = self
                    .provider
                    .cmd
                    .send(crate::provider::Command::HomeFeedMore(token));
            }
        }
        if retry_feed {
            self.home_feed_loading = true;
            self.home_feed_error = None;
            let _ = self.provider.cmd.send(crate::provider::Command::HomeFeed);
        }
        if let Some(id) = open_album {
            self.open_album_page(&id);
        }
        if let Some(id) = open_artist {
            self.open_artist_page(&id);
        }
        if playlist_toast {
            self.pending_toast = Some("Remote playlist pages aren't supported yet".to_string());
        }
        if let Some(qi) = jump_queue {
            // Same semantics as picking a queue row: anchor, then play.
            if let Some(track) = self.library.queue.get(qi).cloned() {
                self.queue_pos = Some(qi);
                self.reset_skip_guard();
                self.anchor_to_selection();
                self.start_track(track, true);
            }
        } else if let Some(t) = play_track {
            self.play_found_track(t);
        } else if let Some(folder) = open_playlist {
            self.folder = folder;
        }
    }
}
