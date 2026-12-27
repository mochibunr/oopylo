//! Provider and OS-media event handling: applied once per frame.

use rust_glass::prelude::*;

use crate::provider::{Command, Event};
use crate::theme;
use crate::track::TrackItem;
use crate::transport::Transport;
use crate::{search_response_is_current, AlbumPage, ArtistPage, OopyloApp};

impl OopyloApp {
    pub(crate) fn drain_events(&mut self, ctx: &mut Context) {
        while let Ok(ev) = self.provider.events.try_recv() {
            match ev {
                Event::SearchDone { seq, tracks } => {
                    self.search_in_flight = self.search_in_flight.saturating_sub(1);
                    if !search_response_is_current(seq, self.search_seq) {
                        // Superseded by newer keystrokes: drop it.
                        self.search_loading = self.search_in_flight > 0;
                        continue;
                    }
                    self.search_loading = false;
                    self.search_failed_query = None;
                    // Collapse near-duplicates (same title+artist+duration
                    // under different video IDs) into one row.
                    let mut deduped: Vec<TrackItem> = Vec::with_capacity(tracks.len());
                    for t in tracks {
                        if !deduped.iter().any(|s| crate::track::same_song(s, &t)) {
                            deduped.push(t);
                        }
                    }
                    self.status = if deduped.is_empty() {
                        "No songs found. Try different words.".to_string()
                    } else {
                        format!("{} songs", deduped.len())
                    };
                    if let Some(q) = self.pending_query.take() {
                        // Small newest-first result cache (8): retyping a
                        // recent query paints instantly while the fresh
                        // request runs.
                        self.search_cache.retain(|(cq, _)| cq != &q);
                        self.search_cache.insert(0, (q, deduped.clone()));
                        self.search_cache.truncate(8);
                    }
                    self.results = deduped;
                }
                Event::AlbumsDone { seq, albums } => {
                    self.search_in_flight = self.search_in_flight.saturating_sub(1);
                    if !search_response_is_current(seq, self.search_seq) {
                        self.search_loading = self.search_in_flight > 0;
                        continue;
                    }
                    self.search_loading = false;
                    self.pending_query = None;
                    self.search_failed_query = None;
                    self.album_results = albums;
                    self.status = format!("{} albums", self.album_results.len());
                }
                Event::ArtistsDone { seq, artists } => {
                    self.search_in_flight = self.search_in_flight.saturating_sub(1);
                    if !search_response_is_current(seq, self.search_seq) {
                        self.search_loading = self.search_in_flight > 0;
                        continue;
                    }
                    self.search_loading = false;
                    self.pending_query = None;
                    self.search_failed_query = None;
                    self.artist_results = artists;
                    self.status = format!("{} artists", self.artist_results.len());
                }
                Event::AlbumLoaded {
                    browse_id,
                    title,
                    artist,
                    year,
                    thumbnail,
                    tracks,
                } => {
                    // A slow response for an album the user already left
                    // must not overwrite the page they are looking at.
                    if self
                        .album_page
                        .as_ref()
                        .map(|p| p.browse_id != browse_id)
                        .unwrap_or(true)
                    {
                        continue;
                    }
                    let id_for_art = browse_id.clone();
                    self.album_page = Some(AlbumPage {
                        browse_id: browse_id.clone(),
                        title,
                        artist,
                        year,
                        tracks,
                        loading: false,
                    });
                    if let Some(url) = thumbnail {
                        if self.album_art_requested.insert(id_for_art.clone()) {
                            let _ = self.provider.cmd.send(Command::AlbumCover {
                                browse_id: id_for_art,
                                url,
                            });
                        }
                    }
                }
                Event::ArtistLoaded {
                    browse_id,
                    name,
                    subscribers,
                    thumbnail,
                    top,
                    albums,
                } => {
                    // Same stale-response guard as AlbumLoaded.
                    if self
                        .artist_page
                        .as_ref()
                        .map(|p| p.browse_id != browse_id)
                        .unwrap_or(true)
                    {
                        continue;
                    }
                    let art_key = format!("artist:{browse_id}");
                    self.artist_page = Some(ArtistPage {
                        browse_id: browse_id.clone(),
                        name,
                        subscribers,
                        top,
                        albums,
                        loading: false,
                    });
                    if let Some(url) = thumbnail {
                        if self.album_art_requested.insert(art_key.clone()) {
                            let _ = self.provider.cmd.send(Command::AlbumCover {
                                browse_id: art_key,
                                url,
                            });
                        }
                    }
                }
                Event::AlbumArt {
                    browse_id,
                    width,
                    height,
                    rgba,
                } => {
                    if width > 0 && height > 0 && rgba.len() >= (width * height * 4) as usize {
                        let id = ctx.add_image(width, height, rgba);
                        self.album_art.insert(browse_id, id);
                    }
                }
                Event::SearchFailed { seq, message } => {
                    self.search_in_flight = self.search_in_flight.saturating_sub(1);
                    if !search_response_is_current(seq, self.search_seq) {
                        self.search_loading = self.search_in_flight > 0;
                        continue;
                    }
                    self.search_loading = false;
                    self.pending_query = None;
                    self.status = message;
                }
                Event::BrowseFailed(msg) => {
                    if let Some(p) = &mut self.album_page {
                        p.loading = false;
                    }
                    if let Some(p) = &mut self.artist_page {
                        p.loading = false;
                    }
                    self.status = msg;
                }
                Event::Failed(msg) => {
                    self.loading = false;
                    // A failed browse load must not spin forever.
                    if let Some(p) = &mut self.album_page {
                        p.loading = false;
                    }
                    if let Some(p) = &mut self.artist_page {
                        p.loading = false;
                    }
                    if self.transport.state == Transport::Loading {
                        self.transport.state = Transport::Idle;
                    }
                    self.status = msg;
                }
                Event::StreamOpened { video_id, buffer } => {
                    let is_current = self
                        .current_track()
                        .map(|t| t.video_id == video_id)
                        .unwrap_or(false);
                    if !is_current {
                        buffer.abort();
                        continue;
                    }
                    match self.audio.load_buffer(buffer, self.library.volume) {
                        Ok(()) => self.on_source_ready(),
                        Err(e) => {
                            self.begin_stream_fallback(&format!("Streaming failed ({e})"));
                        }
                    }
                }
                Event::TrackReady { video_id, path } => {
                    let is_current = self
                        .current_track()
                        .map(|t| t.video_id == video_id)
                        .unwrap_or(false);
                    if !is_current {
                        continue;
                    }
                    match self.audio.load_file(&path, self.library.volume) {
                        Ok(()) => self.on_source_ready(),
                        Err(e) => {
                            // A cached file can be corrupt/partial: try one
                            // fresh download before giving up on the track.
                            if self.track_tried_download {
                                self.skip_failed_track(&format!("Audio decode failed ({e})"));
                            } else {
                                self.begin_stream_fallback(&format!("Audio decode failed ({e})"));
                            }
                        }
                    }
                }
                Event::TrackFailed { video_id, message } => {
                    let is_current = self
                        .current_track()
                        .map(|t| t.video_id == video_id)
                        .unwrap_or(false);
                    if is_current {
                        if !self.track_tried_download {
                            self.begin_stream_fallback(&message);
                        } else {
                            self.skip_failed_track(&message);
                        }
                    }
                }
                Event::LoadProgress {
                    video_id,
                    downloaded,
                    total,
                } => {
                    let is_current = self
                        .current_track()
                        .map(|t| t.video_id == video_id)
                        .unwrap_or(false);
                    if is_current {
                        if let Some(title) = self.current_track().map(|t| t.title.clone()) {
                            self.status = match total {
                                Some(t) if t > 0 => {
                                    format!("Downloading {title}… {}%", downloaded * 100 / t)
                                }
                                _ => format!("Downloading {title}… {} KB", downloaded / 1024),
                            };
                        }
                    }
                }
                Event::Artwork {
                    video_id,
                    width,
                    height,
                    rgba,
                } => {
                    self.art_pending = self.art_pending.saturating_sub(1);
                    if width > 0 && height > 0 && rgba.len() >= (width * height * 4) as usize {
                        let rgba_copy = rgba.clone();
                        let id = ctx.add_image(width, height, rgba);
                        self.art_colors.insert(
                            video_id.clone(),
                            crate::lyrics_fx::art_colors(width, height, &rgba_copy),
                        );
                        self.artwork.insert(video_id, id);
                    } else if self.artwork_retried.insert(video_id.clone()) {
                        // One retry for a transient failure; more would
                        // re-request every frame on a permanent one.
                        self.artwork_requested.remove(&video_id);
                        // The scan is fingerprint-gated; reset it so the
                        // retry is actually issued.
                        self.art_scan_fp = 0;
                    }
                }
                Event::HeroArtwork {
                    video_id,
                    width,
                    height,
                    rgba,
                } => {
                    if width > 0 && height > 0 && rgba.len() >= (width * height * 4) as usize {
                        if self.current_id().as_deref() == Some(video_id.as_str()) {
                            self.adaptive_accent = theme::extract_accent_from_rgba(&rgba);
                        }
                        let id = ctx.add_image(width, height, rgba);
                        // Keep exactly one hero image alive.
                        if let Some((_, old)) = self.hero_art.take() {
                            ctx.remove_image(old);
                        }
                        self.hero_art = Some((video_id, id));
                    }
                }
                Event::HomeFeedDone {
                    shelves,
                    continuation,
                    append,
                } => {
                    self.home_feed_loading = false;
                    self.home_feed_error = None;
                    if append {
                        self.home_feed.extend(shelves);
                    } else {
                        self.home_feed = shelves;
                    }
                    self.home_feed_token = continuation;
                    // New cards: let the artwork scan run again.
                    self.art_scan_fp = 0;
                }
                Event::HomeFeedFailed(message) => {
                    self.home_feed_loading = false;
                    self.home_feed_error = Some(message);
                }
                Event::ExploreResults(tracks) => {
                    // Country charts for Home; empty on failure (the shelf
                    // simply does not appear).
                    self.home_country = tracks;
                }
                Event::RelatedResults {
                    for_video_id,
                    tracks,
                } => {
                    // Keep them as sibling candidates even when Smart Queue
                    // is off: the "other versions" picker uses them too.
                    self.related_cache = Some((for_video_id.clone(), tracks.clone()));
                    // Home seeds also feed the preference graph. Only the
                    // top relevance results are kept: the tail of a radio
                    // search is where obscure same-artist uploads pile up.
                    if self.home_related_requested.contains(&for_video_id) {
                        if let Some(entry) = self
                            .home_related
                            .iter_mut()
                            .find(|(s, _)| s.video_id == for_video_id)
                        {
                            if entry.1.is_empty() {
                                entry.1 = tracks.iter().take(8).cloned().collect();
                            }
                        }
                        // A new related batch changes the Home fingerprint.
                        self.home_key = None;
                    }
                    if self.settings.playback.smart_queue
                        && self.current_id().as_deref() == Some(for_video_id.as_str())
                    {
                        let before: std::collections::HashSet<String> = self
                            .library
                            .queue
                            .iter()
                            .map(|t| t.video_id.clone())
                            .collect();
                        let mut q = crate::queue::Queue {
                            items: std::mem::take(&mut self.library.queue),
                            index: self.queue_pos,
                            rec_start: self.library.autoplay_from,
                            ..crate::queue::Queue::new()
                        };
                        if let Some(rs) = self.library.autoplay_from {
                            for t in q.items.iter().skip(rs) {
                                q.generated.insert(t.video_id.clone());
                            }
                        }
                        // EchoMusic appendGenerated: id + same-song dedupe.
                        q.append_generated(&tracks);
                        let mut added = 0usize;
                        for t in q.items.iter().filter(|t| !before.contains(&t.video_id)) {
                            self.smart_added.insert(t.video_id.clone());
                            added += 1;
                        }
                        self.queue_pos = q.index;
                        self.library.autoplay_from = q.rec_start;
                        self.library.queue = q.items;
                        if added == 0 && self.radio_retries < 2 {
                            // Empty batch: let the refill check ask again.
                            self.radio_retries += 1;
                            self.smart_queue_for_id = None;
                        }
                        if added > 0 {
                            self.radio_retries = 0;
                            self.invalidate_bag();
                            self.save_library();
                            self.pending_toast = Some(format!("Autoplay: +{added} similar songs"));
                            if let Some(pos) = self.queue_pos {
                                for offset in 1..=3 {
                                    if let Some(t) = self.library.queue.get(pos + offset).cloned() {
                                        let _ = self
                                            .provider
                                            .cmd
                                            .send(crate::provider::Command::Prefetch(t));
                                    }
                                }
                            }
                            // The batch arrived after the queue ran out.
                            if self.transport.state == Transport::Ended {
                                self.next_track(false);
                            }
                        }
                    }
                }
                Event::LyricsReady { video_id, data } => {
                    if self.lyrics_for_id.as_deref() == Some(video_id.as_str()) {
                        self.lyrics_data = data.map(std::rc::Rc::new);
                        self.lyrics_loading = false;
                    }
                }
                Event::DownloadDone {
                    video_id,
                    file_name,
                    lyrics_file_name,
                    size_bytes,
                } => {
                    self.downloading.remove(&video_id);
                    if let Some(track) = self.track_by_id(&video_id) {
                        let has_lyrics = lyrics_file_name.is_some();
                        self.library
                            .upsert_download(crate::library::DownloadRecord {
                                track: track.clone(),
                                file_name,
                                lyrics_file_name,
                                size_bytes,
                            });
                        self.save_library();
                        self.pending_toast = Some(if has_lyrics {
                            format!("Downloaded {} (with lyrics)", track.title)
                        } else {
                            format!("Downloaded {}", track.title)
                        });
                    }
                }
                Event::DownloadFailed { video_id, message } => {
                    self.downloading.remove(&video_id);
                    self.pending_toast = Some(format!("Download failed: {message}"));
                }
            }
        }
    }
}
