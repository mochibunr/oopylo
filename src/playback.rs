use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::logging;
use crate::queue;
use crate::rows::{RowAction, RowKind};
use crate::track::{format_time, TrackItem};
use crate::transport::{self, EndAction, Transport, TransportEvent};
use crate::OopyloApp;

fn rng_seed() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| (d.as_nanos() as u64) ^ 0xa076_1d64_78bd_642f)
        .unwrap_or(0x9e37_79b9_7f4a_7c15)
}

impl OopyloApp {
    pub(crate) fn toggle_shuffle(&mut self) {
        self.library.shuffle = !self.library.shuffle;
        self.save_library();
    }

    /// off -> all -> one -> off.
    pub(crate) fn cycle_repeat(&mut self) {
        if self.library.repeat {
            self.library.repeat = false;
            self.library.repeat_all = false;
        } else if self.library.repeat_all {
            self.library.repeat_all = false;
            self.library.repeat = true;
        } else {
            self.library.repeat_all = true;
        }
        self.save_library();
    }

    /// Move a queue entry from one index to another, keeping `queue_pos`
    /// pointing at the same track. Used by drag-reorder and the row menu.
    pub(crate) fn queue_move(&mut self, from: usize, to: usize) {
        let len = self.library.queue.len();
        if from >= len || to >= len || from == to {
            return;
        }
        let item = self.library.queue.remove(from);
        self.library.queue.insert(to, item);
        self.queue_pos = match self.queue_pos {
            Some(p) if p == from => Some(to),
            Some(p) if from < p && to >= p => Some(p - 1),
            Some(p) if from > p && to <= p => Some(p + 1),
            other => other,
        };
        self.invalidate_bag();
        self.save_library();
    }

    pub(crate) fn invalidate_bag(&mut self) {
        self.shuffle_bag.clear();
        self.bag_for_len = 0;
    }

    pub(crate) fn start_track(&mut self, track: TrackItem, record: bool) {
        // Switching tracks releases the previous stream (and its fetcher);
        // a repeat/reload of the same track keeps the buffer.
        if self
            .current_track
            .as_ref()
            .map(|c| c.video_id != track.video_id)
            .unwrap_or(true)
        {
            self.audio.release();
        }
        self.current_track = Some(track.clone());
        self.pending_record = record;
        self.failed_track = None;
        self.end_handled_id = None;
        self.repeat_guard_id = None;
        self.recovery.reset();
        self.recovery_due = None;
        self.healthy_from = None;
        self.resume.clear();
        self.transport.apply(TransportEvent::Reset);
        self.transport.apply(TransportEvent::LoadRequested);
        self.loading = true;
        self.seek_secs = 0.0;
        self.audio.stop();
        self.status = format!("Loading {}...", track.title);
        // Downloaded tracks play from disk (works offline); lyrics come
        // from the saved .lrc sidecar. Everything else goes to the network.
        // The sidecar loads FIRST: the successful file load below returns
        // early, and skipping it here left the previous track's lyrics (or
        // a network fetch) in place of the offline sidecar.
        if let Some(rec) = self.library.download_of(&track.video_id).cloned() {
            if let Some(lname) = &rec.lyrics_file_name {
                if let Ok(text) = std::fs::read_to_string(self.downloads_dir().join(lname)) {
                    self.lyrics_for_id = Some(track.video_id.clone());
                    self.lyrics_data = Some(std::rc::Rc::new(
                        crate::provider::parse_downloaded_lyrics(&text),
                    ));
                    self.lyrics_loading = false;
                    self.lyrics_following = true;
                }
            }
            let path = self.downloads_dir().join(&rec.file_name);
            if path.exists() {
                match self.audio.load_file(&path, self.library.volume) {
                    Ok(()) => {
                        self.on_source_ready();
                        return;
                    }
                    Err(e) => self.status = format!("Download unreadable ({e}); streaming..."),
                }
            }
        }
        if self
            .provider
            .cmd
            .send(crate::provider::Command::OpenStream(track))
            .is_err()
        {
            self.loading = false;
            self.transport.state = Transport::Idle;
            self.status = "Provider unavailable".to_string();
            return;
        }
        // Warm the next queue track's stream URL while this one plays:
        // clicking Next then skips the resolve round trip (cached URLs
        // are reused until they near expiry).
        if let Some(pos) = self.queue_pos {
            if let Some(next) = self.library.queue.get(pos + 1).cloned() {
                let _ = self
                    .provider
                    .cmd
                    .send(crate::provider::Command::Prefetch(next));
            }
        }
    }

    /// A stream/file is loaded in the audio engine. If a recovery captured a
    /// position, seek back to it instead of starting over; otherwise this is
    /// a normal start.
    pub(crate) fn on_source_ready(&mut self) {
        self.loading = false;
        self.transport.apply(TransportEvent::SourceReady);
        // Session restore: stay paused at the saved position.
        if let Some(pos) = self.restore_paused.take() {
            let d = Duration::from_secs_f32(pos.max(0.0));
            let _ = self.audio.seek(d);
            self.audio.pause();
            self.transport.state = Transport::Paused;
            self.seek_secs = d.as_secs_f32();
            self.status = format!("Restored at {}", format_time(d.as_secs() as u32));
            return;
        }
        if let Some(pos) = self.resume.peek() {
            match self.audio.seek(pos) {
                Ok(()) => {
                    self.resume.apply();
                    self.seek_secs = pos.as_secs_f32();
                    // The next end must be re-classified: clear the
                    // handled marker but KEEP the recovery budget (it is
                    // reset only after healthy playback).
                    self.end_handled_id = None;
                    self.healthy_from = Some(pos);
                    // Respect a pause pressed while reconnecting.
                    let next = self.transport.apply(TransportEvent::BufferOk);
                    if next == Transport::Paused {
                        self.audio.pause();
                    }
                    self.status = format!(
                        "Resumed at {} after reconnecting",
                        format_time(pos.as_secs() as u32)
                    );
                    logging::audio_always(format!("recovery resumed at {:.1}s", pos.as_secs_f64()));
                }
                Err(e) => {
                    // Keep the resume point for a later attempt, but do not
                    // pretend the position survived.
                    self.status = format!("Resume failed ({e}); playing from start");
                    logging::audio_always(format!("resume seek failed: {e}"));
                    self.on_playback_started();
                }
            }
        } else {
            self.on_playback_started();
        }
    }

    /// Streaming failed (decode error or provider error): capture where we
    /// are and fall back to the whole-file download, resuming afterwards.
    pub(crate) fn begin_stream_fallback(&mut self, reason: &str) {
        let pos = self.audio.position();
        self.resume.capture(pos);
        self.transport.apply(TransportEvent::ReconnectStarted);
        self.loading = true;
        self.status = format!("{reason}; downloading...");
        logging::audio_always(format!(
            "stream fallback at {:.1}s: {reason}",
            pos.as_secs_f64()
        ));
        if let Some(cur) = self.current_track.clone() {
            if self
                .provider
                .cmd
                .send(crate::provider::Command::LoadDownload(cur))
                .is_err()
            {
                self.loading = false;
                self.transport.state = Transport::Failed;
                self.status = "Provider unavailable".to_string();
            }
        }
    }

    /// Reopen the output device after it disappeared. Keeps the position.
    pub(crate) fn handle_device_errors(&mut self) {
        let Some(err) = self.audio.take_device_error() else {
            return;
        };
        let pos = self.audio.position();
        self.resume.capture(pos);
        self.audio.pause();
        self.transport.state = Transport::Paused;
        self.status = format!("Audio device lost ({err}). Reconnect it, then press Play.");
        logging::audio_always(format!("device lost at {:.1}s: {err}", pos.as_secs_f64()));
    }

    /// Keep the buffering state honest: pause into a visible Buffering state
    /// when the stream runs low, resume once enough is buffered again.
    pub(crate) fn monitor_stream(&mut self) {
        let Some((status, ahead, _playhead)) = self.audio.buffer_health() else {
            return;
        };
        use crate::stream::BufferStatus as B;
        match status {
            B::Reconnecting => {
                if !matches!(
                    self.transport.state,
                    Transport::Reconnecting | Transport::Buffering
                ) {
                    self.transport.apply(TransportEvent::ReconnectStarted);
                }
                self.status = "Reconnecting…".to_string();
            }
            B::Filling | B::Complete => {
                if self.transport.state == Transport::Reconnecting {
                    // The fetcher recovered in place (same buffer, fresh URL):
                    // no new source is coming, so finish the reconnect here.
                    self.transport.apply(TransportEvent::SourceReady);
                    let next = self.transport.apply(TransportEvent::BufferOk);
                    if next == Transport::Playing {
                        self.audio.play();
                    }
                    self.status = "Reconnected".to_string();
                } else if self.transport.state == Transport::Playing
                    && transport::should_buffer(ahead)
                {
                    self.audio.pause();
                    self.transport.apply(TransportEvent::BufferLow);
                } else if self.transport.state == Transport::Buffering
                    && (transport::can_resume(ahead) || status == B::Complete)
                {
                    let next = self.transport.apply(TransportEvent::BufferOk);
                    if next == Transport::Playing {
                        self.audio.play();
                    } else {
                        self.audio.pause();
                    }
                }
            }
            B::Failed(msg) => {
                self.status = format!("Stream failed: {msg}");
            }
            B::Aborted => {}
        }
    }

    /// Start a download (deduped while one is in flight or already on disk).
    pub(crate) fn download_track(&mut self, track: &TrackItem) {
        if self.library.is_downloaded(&track.video_id) {
            self.pending_toast = Some("Already downloaded".to_string());
            return;
        }
        if !self.downloading.insert(track.video_id.clone()) {
            self.pending_toast = Some("Download already in progress".to_string());
            return;
        }
        self.pending_toast = Some(format!("Downloading {}...", track.title));
        let _ = self
            .provider
            .cmd
            .send(crate::provider::Command::DownloadTrack(track.clone()));
    }

    pub(crate) fn download_all(&mut self, tracks: &[TrackItem]) {
        let mut started = 0;
        for t in tracks {
            if self.library.is_downloaded(&t.video_id) || self.downloading.contains(&t.video_id) {
                continue;
            }
            self.downloading.insert(t.video_id.clone());
            if self
                .provider
                .cmd
                .send(crate::provider::Command::DownloadTrack(t.clone()))
                .is_ok()
            {
                started += 1;
            } else {
                self.downloading.remove(&t.video_id);
            }
        }
        self.pending_toast = Some(if started == 0 {
            "Everything here is already downloaded".to_string()
        } else {
            format!("Downloading {started} songs...")
        });
    }

    /// Remove every download, undoable for 8s. Files are moved to a
    /// trash folder first so Undo can put them back exactly.
    pub(crate) fn remove_all_downloads(&mut self) {
        if self.library.downloads.is_empty() {
            return;
        }
        let records = self.library.downloads.clone();
        let trash = self.downloads_dir().join(".trash");
        let _ = std::fs::create_dir_all(&trash);
        for rec in &records {
            for name in std::iter::once(&rec.file_name).chain(rec.lyrics_file_name.as_ref()) {
                let src = self.downloads_dir().join(name);
                if src.exists() {
                    let _ = std::fs::rename(&src, trash.join(name));
                }
            }
        }
        self.library.downloads.clear();
        self.save_library();
        self.pending_undo = Some(crate::UndoState {
            label: format!("Removed {} downloads", records.len()),
            downloads: Some(records),
            ..Default::default()
        });
    }

    pub(crate) fn restore_download_files(&self, rec: &crate::library::DownloadRecord) {
        let trash = self.downloads_dir().join(".trash");
        for name in std::iter::once(&rec.file_name).chain(rec.lyrics_file_name.as_ref()) {
            let src = trash.join(name);
            if src.exists() {
                let _ = std::fs::rename(&src, self.downloads_dir().join(name));
            }
        }
    }

    /// Called when an undo for downloads is dropped (expired/replaced):
    /// the files parked in trash are no longer recoverable, so delete.
    pub(crate) fn cleanup_download_trash(&self, records: &[crate::library::DownloadRecord]) {
        let trash = self.downloads_dir().join(".trash");
        for rec in records {
            for name in std::iter::once(&rec.file_name).chain(rec.lyrics_file_name.as_ref()) {
                let _ = std::fs::remove_file(trash.join(name));
            }
        }
    }

    /// Play a found track; append just that track to the queue if absent
    /// (queue_pos = its existing slot, or the new tail slot).
    pub(crate) fn play_found_track(&mut self, track: TrackItem) {
        match self.library.queue_index_of(&track.video_id) {
            Some(idx) => self.queue_pos = Some(idx),
            None => {
                self.library.add_to_queue(&track);
                // The queue dedupes the same song under another video ID, so
                // the new track may not be at the tail: find its real slot.
                self.queue_pos = self
                    .library
                    .queue
                    .iter()
                    .position(|t| crate::track::same_song(t, &track));
            }
        }
        self.start_track(track, true);
        self.save_library();
    }

    pub(crate) fn toggle_playback(&mut self) {
        if self.current_track.is_none() {
            return;
        }
        // No device (unplugged, failed): try to reopen and resume instead of
        // doing nothing.
        if !self.audio.has_device() {
            match self.audio.open_device() {
                Ok(()) => {
                    self.transport.state = Transport::Playing;
                    self.status = "Audio device reconnected".to_string();
                    if let Some(pos) = self.resume.apply() {
                        let _ = self.audio.seek(pos);
                        self.seek_secs = pos.as_secs_f32();
                    }
                }
                Err(e) => {
                    self.status = format!("No audio device: {e}");
                }
            }
            return;
        }
        // While buffering, a press only records intent; the buffer
        // controller decides when audio actually resumes.
        if self.transport.state == Transport::Buffering {
            self.transport.apply(TransportEvent::Pause);
            return;
        }
        // Play on a finished/failed source reloads it instead of doing
        // nothing (the old behavior left the button dead).
        if matches!(self.transport.state, Transport::Ended | Transport::Failed) {
            self.end_handled_id = None;
            if self.reload_current() {
                return;
            }
        }
        self.audio.toggle();
        self.transport.apply(if self.audio.is_paused() {
            TransportEvent::Pause
        } else {
            TransportEvent::Play
        });
    }

    pub(crate) fn seek_by(&mut self, secs: f64) {
        if self.current_track.is_none() {
            return;
        }
        if self.transport.state == Transport::Ended {
            // Seeking a finished source is a no-op in rodio; reload first.
            // `secs` is a relative delta, so the absolute target is the
            // current (end) position plus the delta.
            let pos = self.audio.position();
            let target = if secs >= 0.0 {
                pos + Duration::from_secs_f64(secs)
            } else {
                pos.checked_sub(Duration::from_secs_f64(-secs))
                    .unwrap_or(Duration::ZERO)
            };
            self.seek_ended(target);
            return;
        }
        let pos = self.audio.position();
        let target = if secs >= 0.0 {
            pos + Duration::from_secs_f64(secs)
        } else {
            pos.checked_sub(Duration::from_secs_f64(-secs))
                .unwrap_or(Duration::ZERO)
        };
        if let Err(e) = self.audio.seek(target) {
            self.status = e;
        }
    }

    pub(crate) fn set_volume(&mut self, v: f32) {
        self.library.volume = v.clamp(0.0, 1.0);
        self.audio.set_volume(self.library.volume);
        self.save_library();
    }

    /// Restart the current track by reopening its source (file or stream).
    /// On failure, fall back to the cache-download path. Returns true if
    /// playback restarted synchronously.
    pub(crate) fn reload_current(&mut self) -> bool {
        let Some(cur) = self.current_track.clone() else {
            return false;
        };
        match self.audio.reload(self.library.volume) {
            Ok(()) => {
                self.transport.state = Transport::Playing;
                self.seek_secs = 0.0;
                self.status = format!("Now playing: {}", cur.title);
                true
            }
            Err(e) => {
                self.transport.apply(TransportEvent::ReconnectStarted);
                self.loading = true;
                self.status = format!("Reload failed ({e}); downloading...");
                if self
                    .provider
                    .cmd
                    .send(crate::provider::Command::LoadDownload(cur))
                    .is_err()
                {
                    self.loading = false;
                    self.transport.state = Transport::Idle;
                    self.status = "Provider unavailable".to_string();
                }
                false
            }
        }
    }

    /// Seek to an absolute position when the current source has Ended.
    /// Seeking a finished rodio source is a no-op, so the source is
    /// reloaded and the target applied: immediately for a synchronous
    /// reload, or via the resume point when the reload falls back to the
    /// async whole-file download (on_source_ready applies it).
    pub(crate) fn seek_ended(&mut self, target: Duration) {
        if self.current_track.is_none() {
            return;
        }
        self.resume.capture(target);
        self.end_handled_id = None;
        if self.reload_current() {
            if let Err(e) = self.audio.seek(target) {
                self.status = e;
            }
            self.resume.apply();
            self.seek_secs = target.as_secs_f32();
        }
    }

    pub(crate) fn next_track(&mut self, manual: bool) {
        if self.current_track.is_none() {
            return;
        }
        // Forward through actually-heard history first (unless shuffling).
        if !self.library.shuffle {
            if let Some(c) = self.stack_cursor {
                if c + 1 < self.play_stack.len() {
                    self.stack_cursor = Some(c + 1);
                    let track = self.play_stack[c + 1].clone();
                    self.start_track(track, false);
                    return;
                }
            }
        }
        if self.library.repeat && !manual {
            // Reload for repeat-one, but remember it: if the source ends
            // again with no audible progress, check_ended stops instead of
            // reloading forever.
            self.repeat_guard_id = self.current_id();
            self.reload_current();
            return;
        }
        if self.library.queue.is_empty() {
            if self.audio.is_empty() {
                self.transport.state = Transport::Ended;
                self.status = "Queue finished".to_string();
            }
            return;
        }
        let idx: usize = if self.library.shuffle && self.library.queue.len() > 1 {
            if self.shuffle_bag.is_empty() || self.bag_for_len != self.library.queue.len() {
                self.shuffle_bag =
                    queue::shuffle_bag(self.library.queue.len(), self.queue_pos, rng_seed());
                self.bag_for_len = self.library.queue.len();
            }
            // The bag was generated excluding the then-current index; a
            // manual pick since then may have made it current. Never
            // replay the track that is already playing.
            while matches!(self.shuffle_bag.front(), Some(i) if Some(*i) == self.queue_pos) {
                self.shuffle_bag.pop_front();
            }
            if let Some(i) = self.shuffle_bag.pop_front() {
                i
            } else {
                self.shuffle_bag =
                    queue::shuffle_bag(self.library.queue.len(), self.queue_pos, rng_seed());
                self.bag_for_len = self.library.queue.len();
                while matches!(self.shuffle_bag.front(), Some(i) if Some(*i) == self.queue_pos) {
                    self.shuffle_bag.pop_front();
                }
                match self.shuffle_bag.pop_front() {
                    Some(i) => i,
                    None => {
                        if self.audio.is_empty() {
                            self.transport.state = Transport::Ended;
                            self.status = "Queue finished".to_string();
                        }
                        return;
                    }
                }
            }
        } else {
            match queue::next_index(&self.library.queue, self.queue_pos) {
                Some(i) => i,
                None => {
                    if self.library.repeat_all {
                        let track = self.library.queue[0].clone();
                        self.queue_pos = Some(0);
                        self.start_track(track, true);
                        return;
                    }
                    if self.audio.is_empty() {
                        self.transport.state = Transport::Ended;
                        self.status = "Queue finished".to_string();
                    }
                    return;
                }
            }
        };
        self.queue_pos = Some(idx);
        let track = self.library.queue[idx].clone();
        self.start_track(track, true);
    }

    pub(crate) fn prev_track(&mut self) {
        if self.current_track.is_none() {
            return;
        }
        if self.transport.state == Transport::Ended {
            // At the end of a finished source: restart this track via the
            // reload path (a seek on the finished source would be a no-op).
            self.seek_ended(Duration::ZERO);
            return;
        }
        if self.audio.position() > Duration::from_secs(3) {
            let _ = self.audio.seek(Duration::ZERO);
            self.seek_secs = 0.0;
            return;
        }
        // Previous follows what was actually heard, not queue position.
        if let Some(c) = self.stack_cursor {
            if c > 0 {
                self.stack_cursor = Some(c - 1);
                let track = self.play_stack[c - 1].clone();
                self.start_track(track, false);
                return;
            }
        }
        if let Some(p) = self.queue_pos {
            if p > 0 {
                let track = self.library.queue[p - 1].clone();
                self.queue_pos = Some(p - 1);
                self.start_track(track, true);
                return;
            }
        }
        let _ = self.audio.seek(Duration::ZERO);
        self.seek_secs = 0.0;
    }

    pub(crate) fn on_playback_started(&mut self) {
        self.loading = false;
        self.transport.state = Transport::Playing;
        self.seek_secs = 0.0;
        self.end_handled_id = None;
        self.failed_track = None;
        if let Some(t) = self.current_track.clone() {
            self.status = format!("Now playing: {}", t.title);
            if self.settings.system.toast_on_track_change {
                self.pending_toast = Some(format!("Playing {}", t.title));
            }
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            // A recovery/retry of the same track must not spam
            // History; only record a real new play.
            let already_top = self
                .library
                .history
                .first()
                .map(|h| h.track.video_id == t.video_id)
                .unwrap_or(false);
            if self.pending_record || !already_top {
                self.library.record_history(&t, now);
            }
            if self.pending_record {
                let same_as_top = self
                    .play_stack
                    .last()
                    .map(|last| last.video_id == t.video_id)
                    .unwrap_or(false);
                if !same_as_top {
                    self.play_stack.push(t);
                }
                self.stack_cursor = Some(self.play_stack.len() - 1);
            }
            self.pending_record = false;
            self.save_library();
            self.request_lyrics_if_needed();
        }
    }

    pub(crate) fn request_lyrics_if_needed(&mut self) {
        let Some(cur) = self.current_track.clone() else {
            return;
        };
        // `lyrics_for_id` is the only "already have lyrics" signal: it is
        // set both for downloaded sidecars (in start_track) and when the
        // fetch below is issued, and cleared lyrics_data can't masquerade
        // as this track's.
        if self.lyrics_for_id.as_deref() == Some(cur.video_id.as_str()) {
            return;
        }
        self.lyrics_following = true;
        self.lyrics_jump_center = false;
        self.lyrics_for_id = Some(cur.video_id.clone());
        self.lyrics_data = None;
        self.lyrics_loading = true;
        let _ = self
            .provider
            .cmd
            .send(crate::provider::Command::Lyrics(cur));
    }

    /// Send a recovery retry once its backoff delay has elapsed.
    /// Called every frame from update; cheap when nothing is pending.
    pub(crate) fn flush_recovery_retry(&mut self, now: f64) {
        let Some(due) = self.recovery_due else {
            return;
        };
        if now < due {
            return;
        }
        self.recovery_due = None;
        let Some(cur) = self.current_track.clone() else {
            return;
        };
        let cmd = if self.recovery_use_download {
            crate::provider::Command::LoadDownload(cur)
        } else {
            crate::provider::Command::OpenStream(cur)
        };
        if self.provider.cmd.send(cmd).is_err() {
            self.loading = false;
            self.transport.state = Transport::Failed;
            self.status = "Provider unavailable".to_string();
        }
    }

    pub(crate) fn check_ended(&mut self, now: f64) {
        // A failed stream buffer is a dead source even when the (paused)
        // decoder has not drained yet: release it and recover.
        let pos = self.audio.position();
        let stream_dead = self
            .audio
            .buffer_health()
            .map(|(s, _, _)| matches!(s, crate::stream::BufferStatus::Failed(_)))
            .unwrap_or(false);
        if !stream_dead {
            if !matches!(
                self.transport.state,
                Transport::Playing | Transport::Buffering
            ) {
                return;
            }
            if !self.audio.is_empty() {
                return;
            }
        } else {
            // Capture the position BEFORE release resets the engine.
            self.audio.release();
        }
        let id = self.current_id();
        // A repeat reload that ends again with no audible progress stops
        // here instead of reloading forever.
        if let Some(guard) = &self.repeat_guard_id {
            if Some(guard) == id.as_ref() && pos < Duration::from_secs(2) {
                self.repeat_guard_id = None;
                self.transport.state = Transport::Failed;
                self.status = "Repeat could not restart this track".to_string();
                return;
            }
            self.repeat_guard_id = None;
        }
        if self.current_track.is_none() {
            self.transport.state = Transport::Ended;
            return;
        }
        // Known duration: track metadata first, then whatever the decoder
        // reported (covers tracks whose search metadata had no duration).
        let duration = self
            .current_track
            .as_ref()
            .and_then(|t| t.duration_secs)
            .map(|s| Duration::from_secs(s as u64))
            .or_else(|| self.audio.total_duration());
        let kind = transport::classify_end(pos, duration);
        let already = id.is_some() && self.end_handled_id == id;
        match transport::decide_end(kind, already, self.recovery.can_retry()) {
            EndAction::Advance => {
                if self.sleep_at_track_end {
                    self.sleep_at_track_end = false;
                    self.audio.pause();
                    self.transport.state = Transport::Paused;
                    self.status = "Sleep timer: stopped at end of track".to_string();
                    return;
                }
                self.end_handled_id = id;
                self.next_track(false);
            }
            EndAction::Recover => {
                // Capture where we were BEFORE switching sources; the new
                // source is seeked back there (resume, never restart).
                self.resume.capture(pos);
                self.end_handled_id = id;
                // Honor the controller backoff (250ms/500ms/1s): the retry
                // is sent by flush_recovery_retry once the delay elapses,
                // not back-to-back in this frame.
                let delay = self.recovery.take().unwrap_or_default();
                self.transport.apply(TransportEvent::ReconnectStarted);
                self.status = "Reconnecting…".to_string();
                logging::audio_always(format!(
                    "early end at {:.1}s (duration {:?}); recovery attempt {}",
                    pos.as_secs_f64(),
                    duration.map(|d| d.as_secs()),
                    self.recovery.attempts()
                ));
                self.audio.release();
                // Ranged streaming just failed. When nothing has played yet,
                // or the stream already failed to recover once, switch to
                // the whole-file download; it is the reliable path.
                self.recovery_use_download =
                    pos < Duration::from_secs(1) || self.recovery.attempts() >= 2;
                self.recovery_due = Some(now + delay.as_secs_f64());
            }
            EndAction::Stop => {
                self.resume.capture(pos);
                self.transport.apply(TransportEvent::Failed);
                self.failed_track = self.current_track.clone();
                self.status = if already {
                    "Playback interrupted. Press Retry.".to_string()
                } else {
                    "Stream unavailable after 3 attempts. Press Retry.".to_string()
                };
                logging::audio_always(format!(
                    "playback stopped at {:.1}s: {already} attempts exhausted",
                    pos.as_secs_f64()
                ));
            }
        }
    }

    pub(crate) fn apply_row_action(&mut self, kind: RowKind, idx: usize, action: RowAction) {
        let track: Option<TrackItem> = match kind {
            RowKind::Home => self.home_tracks.get(idx).cloned(),
            RowKind::Search => self.results.get(idx).cloned(),
            RowKind::Queue => self.library.queue.get(idx).cloned(),
            RowKind::Favorites => self.library.favorites.get(idx).cloned(),
            RowKind::History => self.library.history.get(idx).map(|h| h.track.clone()),
            RowKind::Downloads => self.library.downloads.get(idx).map(|d| d.track.clone()),
            RowKind::NowPlaying => self.current_track.clone(),
            RowKind::Playlist => {
                let pi = self.folder.wrapping_sub(crate::F_PLAYLIST_BASE);
                self.library
                    .playlists
                    .get(pi)
                    .and_then(|p| p.tracks.get(idx).cloned())
            }
        };
        let Some(track) = track else { return };
        match action {
            RowAction::Play => match kind {
                RowKind::Queue => {
                    self.queue_pos = Some(idx);
                    self.start_track(track, true);
                }
                RowKind::NowPlaying => {
                    // Clicking the Now playing row opens the full view.
                    self.folder = crate::F_NOWPLAYING;
                }
                _ => self.play_found_track(track),
            },
            RowAction::PlayNext => {
                if self.library.play_next(&track, self.queue_pos) {
                    self.invalidate_bag();
                    self.save_library();
                    self.pending_toast = Some(format!("Play next: {}", track.title));
                } else {
                    self.pending_toast = Some("Already in queue".to_string());
                }
            }
            RowAction::AddQueue => {
                if self.library.add_to_queue(&track) {
                    self.invalidate_bag();
                    self.save_library();
                    self.pending_toast = Some(format!("Added to queue: {}", track.title));
                } else {
                    self.pending_toast = Some("Already in queue".to_string());
                }
            }
            RowAction::ToggleFavorite => {
                self.library.toggle_favorite(&track);
                self.save_library();
            }
            RowAction::ToggleDownload => {
                if self.library.is_downloaded(&track.video_id) {
                    if let Some(rec) = self.library.remove_download(&track.video_id) {
                        for name in
                            std::iter::once(&rec.file_name).chain(rec.lyrics_file_name.as_ref())
                        {
                            let _ = std::fs::remove_file(self.downloads_dir().join(name));
                        }
                        self.save_library();
                        self.pending_toast = Some(format!("Removed download: {}", track.title));
                    }
                } else {
                    self.download_track(&track);
                }
            }
            RowAction::Remove => {
                // Snapshot first so the undo banner can restore exactly.
                let mut undo = crate::UndoState::default();
                match kind {
                    RowKind::Queue => {
                        if idx >= self.library.queue.len() {
                            return;
                        }
                        undo.label = format!("Removed from queue: {}", track.title);
                        undo.queue = Some((self.library.queue.clone(), self.queue_pos));
                        queue::remove(&mut self.library.queue, idx);
                        self.queue_pos = match self.queue_pos {
                            Some(p) if idx < p => Some(p - 1),
                            Some(p) if idx == p => None,
                            other => other,
                        };
                    }
                    RowKind::Playlist => {
                        let pi = self.folder.wrapping_sub(crate::F_PLAYLIST_BASE);
                        let Some(p) = self.library.playlists.get_mut(pi) else {
                            return;
                        };
                        if idx >= p.tracks.len() {
                            return;
                        }
                        undo.label = format!("Removed from playlist: {}", track.title);
                        undo.playlist = Some((pi, p.tracks.clone()));
                        p.tracks.remove(idx);
                    }
                    RowKind::Favorites => {
                        undo.label = format!("Removed from favorites: {}", track.title);
                        undo.favorites = Some(self.library.favorites.clone());
                        self.library.toggle_favorite(&track);
                    }
                    _ => return,
                }
                self.pending_undo = Some(undo);
                self.invalidate_bag();
                self.save_library();
            }
            RowAction::DragPressed => {
                if kind == RowKind::Queue
                    && (self.folder == crate::F_QUEUE
                        || self.folder == crate::F_NOWPLAYING
                        || self.lyrics_queue_open)
                {
                    self.drag_idx = Some(idx);
                }
            }
            RowAction::DragMoved(_) => {
                // Handled globally in update() from live pointer position.
            }
            RowAction::DragReleased => {
                let pending = self.queue_drag_target();
                self.drag_idx = None;
                self.drag_pointer_y = None;
                if let Some((drag_abs, target)) = pending {
                    if target != drag_abs {
                        self.queue_move(drag_abs, target);
                    }
                }
            }
            RowAction::AddToPlaylist(pi) => {
                if let Some(p) = self.library.playlists.get_mut(pi) {
                    if p.tracks.iter().any(|t| t.video_id == track.video_id) {
                        self.pending_toast = Some(format!("Already in {}", p.name));
                    } else {
                        let name = p.name.clone();
                        p.tracks.push(track.clone());
                        self.pending_toast = Some(format!("Added {} to {}", track.title, name));
                    }
                }
                self.save_library();
            }
        }
    }

    /// Current `(from_idx, target_idx)` computed live from `drag_pointer_y`
    /// against the rows rendered on the current frame (`queue_centers`).
    /// Zero accumulated delta drift, works even after scrolling or leaving the handle.
    pub(crate) fn queue_drag_target(&self) -> Option<(usize, usize)> {
        let drag_abs = self.drag_idx?;
        let pointer_y = self.drag_pointer_y?;
        if drag_abs >= self.library.queue.len() || self.queue_centers.is_empty() {
            return None;
        }
        let others: Vec<usize> = self
            .queue_centers
            .iter()
            .filter(|(qi, _)| *qi != drag_abs)
            .map(|(qi, _)| *qi)
            .collect();
        if others.is_empty() {
            return None;
        }
        let slot = self
            .queue_centers
            .iter()
            .filter(|(qi, c)| *qi != drag_abs && *c < pointer_y)
            .count();
        let target = if slot >= others.len() {
            self.library.queue.len() - 1
        } else {
            let t = others[slot];
            if t > drag_abs {
                t - 1
            } else {
                t
            }
        };
        Some((drag_abs, target))
    }

    pub(crate) fn drain_media(&mut self) {
        for cmd in self.media.drain() {
            if !self.settings.system.media_keys {
                continue;
            }
            match cmd {
                crate::media::MediaCmd::Play => {
                    if self.current_track.is_some() && self.audio.is_paused() {
                        self.audio.play();
                        self.transport.state = Transport::Playing;
                    }
                }
                crate::media::MediaCmd::Pause => {
                    if !self.audio.is_paused() {
                        self.audio.pause();
                        self.transport.state = Transport::Paused;
                    }
                }
                crate::media::MediaCmd::PlayPause => self.toggle_playback(),
                crate::media::MediaCmd::Stop => {
                    self.audio.stop();
                    self.transport.state = Transport::Idle;
                    self.seek_secs = 0.0;
                }
                crate::media::MediaCmd::Next => self.next_track(true),
                crate::media::MediaCmd::Previous => self.prev_track(),
                crate::media::MediaCmd::SeekTo(d) => {
                    if let Err(e) = self.audio.seek(d) {
                        self.status = e;
                    }
                }
                crate::media::MediaCmd::SeekBy(s) => self.seek_by(s),
                crate::media::MediaCmd::SetVolume(v) => self.set_volume(v),
                crate::media::MediaCmd::SetShuffle(b) => {
                    self.library.shuffle = b;
                    self.save_library();
                }
                crate::media::MediaCmd::SetRepeat(r) => {
                    self.library.repeat = matches!(r, playwire::Repeat::One);
                    self.library.repeat_all = matches!(r, playwire::Repeat::All);
                    self.save_library();
                }
                crate::media::MediaCmd::Quit => {
                    self.settings.last_page = self.folder;
                    self.settings.last_track_id = self.current_id();
                    self.settings.last_position_secs = self.seek_secs.max(0.0);
                    self.save_settings();
                    self.save_library();
                    std::process::exit(0);
                }
            }
        }
    }

    pub(crate) fn publish_media(&mut self) {
        let track = self.current_track.as_ref().map(|t| playwire::Track {
            id: t.video_id.clone(),
            title: t.title.clone(),
            artists: vec![t.artist.clone()],
            album: t.album.clone().unwrap_or_default(),
            artwork_url: t.artwork.clone().unwrap_or_default(),
            url: format!("https://music.youtube.com/watch?v={}", t.video_id),
        });
        let state = playwire::PlaybackState {
            track,
            playing: self.transport.state == Transport::Playing,
            position: self.audio.position(),
            duration: self
                .current_track
                .as_ref()
                .and_then(|t| t.duration_secs)
                .map(|s| Duration::from_secs(s as u64)),
            volume: self.library.volume as f64,
            repeat: if self.library.repeat {
                playwire::Repeat::One
            } else if self.library.repeat_all {
                playwire::Repeat::All
            } else {
                playwire::Repeat::Off
            },
            shuffle: self.library.shuffle,
            capabilities: playwire::Capabilities {
                can_go_next: self.can_go_next(),
                can_go_previous: self.can_go_previous(),
                can_seek: self.current_track.is_some(),
            },
        };
        self.media.publish(&state);
    }
}
