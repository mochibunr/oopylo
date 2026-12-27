//! Pure transport decisions: the playback state machine, end-of-track
//! classification, the recovery budget and the buffering hysteresis.
//!
//! Nothing here touches rodio, the network or the UI, so every rule the
//! player depends on is unit-testable without a sound card.

use std::time::Duration;

/// Visible playback state. `Buffering` and `Reconnecting` are not failures:
/// audio is momentarily waiting on data, or on a fresh stream URL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    Idle,
    Loading,
    Buffering,
    Playing,
    Paused,
    Reconnecting,
    Ended,
    Failed,
}

impl Transport {
    /// The status line this state shows, when it needs one.
    pub fn label(self) -> Option<&'static str> {
        match self {
            Transport::Loading => Some("Loading…"),
            Transport::Buffering => Some("Buffering…"),
            Transport::Reconnecting => Some("Reconnecting…"),
            Transport::Failed => Some("Playback failed"),
            _ => None,
        }
    }

    pub fn is_stalled(self) -> bool {
        matches!(
            self,
            Transport::Loading | Transport::Buffering | Transport::Reconnecting
        )
    }

    pub fn is_playing(self) -> bool {
        self == Transport::Playing
    }
}

/// Events that move the transport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportEvent {
    /// The user asked for a track.
    LoadRequested,
    /// A stream/file is open in the audio engine.
    SourceReady,
    /// Buffered-ahead fell below the low watermark.
    BufferLow,
    /// Buffered-ahead passed the resume watermark.
    BufferOk,
    /// A fetch/recovery attempt failed and another will be made.
    ReconnectStarted,
    /// Playback stopped for good.
    Failed,
    /// The user pressed play.
    Play,
    /// The user pressed pause.
    Pause,
    /// New track or explicit stop.
    Reset,
}

/// Small state holder that remembers whether buffering interrupted an
/// intent to play, so resuming after a buffer stall does not override a
/// user pause that happened meanwhile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransportState {
    pub state: Transport,
    /// The state to return to when buffering clears.
    resume_to: Option<Transport>,
}

impl Default for TransportState {
    fn default() -> Self {
        Self {
            state: Transport::Idle,
            resume_to: None,
        }
    }
}

impl TransportState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Apply one event. Returns the new state.
    pub fn apply(&mut self, event: TransportEvent) -> Transport {
        use Transport as T;
        let next = match (self.state, event) {
            (_, TransportEvent::Reset) => {
                self.resume_to = None;
                T::Idle
            }
            (_, TransportEvent::LoadRequested) => {
                self.resume_to = None;
                T::Loading
            }
            (T::Loading | T::Reconnecting, TransportEvent::SourceReady) => T::Buffering,
            (T::Buffering, TransportEvent::BufferOk) => {
                let to = self.resume_to.take().unwrap_or(T::Playing);
                match to {
                    T::Paused => T::Paused,
                    _ => T::Playing,
                }
            }
            (T::Playing, TransportEvent::BufferLow) => {
                self.resume_to = Some(T::Playing);
                T::Buffering
            }
            (T::Paused, TransportEvent::BufferLow) => {
                // Keep the paused intent; the buffer can fill silently.
                T::Paused
            }
            (T::Playing | T::Paused | T::Buffering, TransportEvent::ReconnectStarted) => {
                // Remember the pre-failure intent: a stream that dies while
                // paused must not auto-play when the reconnect succeeds.
                if self.state == T::Playing {
                    self.resume_to = Some(T::Playing);
                } else if self.state == T::Paused {
                    self.resume_to = Some(T::Paused);
                }
                T::Reconnecting
            }
            (T::Playing, TransportEvent::Play) => T::Playing,
            (T::Paused, TransportEvent::Play) => {
                self.resume_to = None;
                T::Playing
            }
            (T::Buffering, TransportEvent::Play) => {
                self.resume_to = Some(T::Playing);
                T::Buffering
            }
            (T::Playing, TransportEvent::Pause) => {
                self.resume_to = None;
                T::Paused
            }
            (T::Buffering, TransportEvent::Pause) => {
                self.resume_to = Some(T::Paused);
                T::Paused
            }
            (_, TransportEvent::Failed) => {
                self.resume_to = None;
                T::Failed
            }
            (state, _) => state,
        };
        self.state = next;
        next
    }
}

/// What an exhausted decoder means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndKind {
    /// Reached (within 2 s of) the known duration.
    RealEnd,
    /// Ended well before the known duration: the stream died.
    EarlyEnd,
    /// No duration known; position alone cannot tell.
    Unknown,
}

/// The tolerance for calling an end real (2 s, per the recovery rules).
pub const END_TOLERANCE: u64 = 2;

pub fn classify_end(position: Duration, duration: Option<Duration>) -> EndKind {
    match duration {
        Some(d) if d.as_secs() > END_TOLERANCE => {
            if position.as_secs() + END_TOLERANCE >= d.as_secs() {
                EndKind::RealEnd
            } else {
                EndKind::EarlyEnd
            }
        }
        // A tiny or zero known duration: nothing more to play.
        Some(_) => EndKind::RealEnd,
        None => EndKind::Unknown,
    }
}

/// What the controller should do when the source runs dry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndAction {
    /// Normal track end: advance (repeat-all/one handled by the caller).
    Advance,
    /// Early end: try to recover and resume at the captured position.
    Recover,
    /// Recovery budget exhausted: stop and show Retry.
    Stop,
}

pub fn decide_end(kind: EndKind, already_handled: bool, recovery_can_retry: bool) -> EndAction {
    if already_handled {
        // The previous recovery produced no audio; do not loop.
        return EndAction::Stop;
    }
    match kind {
        EndKind::EarlyEnd => {
            if recovery_can_retry {
                EndAction::Recover
            } else {
                EndAction::Stop
            }
        }
        EndKind::RealEnd | EndKind::Unknown => EndAction::Advance,
    }
}

/// Retry budget for one track. Reset whenever the user starts a track or
/// playback has been healthy for a while.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recovery {
    attempts: u32,
    max: u32,
}

impl Recovery {
    pub fn new(max: u32) -> Self {
        Self { attempts: 0, max }
    }

    pub fn reset(&mut self) {
        self.attempts = 0;
    }

    pub fn attempts(&self) -> u32 {
        self.attempts
    }

    pub fn can_retry(&self) -> bool {
        self.attempts < self.max
    }

    /// Consume one attempt and return the backoff to wait before it:
    /// 250 ms, 500 ms, 1 s (exponential), capped at 4 s.
    pub fn take(&mut self) -> Option<Duration> {
        if !self.can_retry() {
            return None;
        }
        self.attempts += 1;
        let ms = 250u64.saturating_mul(1 << (self.attempts - 1).min(4));
        Some(Duration::from_millis(ms.min(4_000)))
    }
}

/// Buffering hysteresis, in bytes of buffered-ahead data. The fetcher's
/// minimum target equals RESUME_AHEAD, so a resume is always reachable.
/// RESUME_AHEAD is deliberately generous (~22 s at 48 kbps MP4 audio,
/// ~9 s at 128 kbps): the user accepts a slower first load but not
/// repeated mid-song stalls, so each resume starts with a real cushion.
/// LOW_AHEAD stays tight so we only pause when the buffer is genuinely
/// about to underrun (avoids flicker on brief network jitter).
pub const LOW_AHEAD: u64 = 96 * 1024;
pub const RESUME_AHEAD: u64 = 1024 * 1024;

/// Pause into Buffering when the buffer runs this low.
pub fn should_buffer(ahead: u64) -> bool {
    ahead < LOW_AHEAD
}

/// Leave Buffering only once this much is buffered again.
pub fn can_resume(ahead: u64) -> bool {
    ahead >= RESUME_AHEAD
}

/// After the second mid-song stall in one track, stop oscillating
/// buffer/pause and switch to the whole-file download (once per track).
/// The very first load is exempt: it may take as long as it needs.
pub fn should_switch_to_download(stalls: u32, already_tried_download: bool) -> bool {
    stalls >= 2 && !already_tried_download
}

/// Whether low buffered-ahead data should pause playback. Near the end of a
/// known-size stream there is nothing left to fetch: pausing can never
/// satisfy the resume threshold again and would oscillate pause/resume until
/// EOF (audible stutter), so the hysteresis stands down there.
pub fn should_pause_for_buffer(complete: bool, ahead: u64, remaining: Option<u64>) -> bool {
    if complete {
        return false;
    }
    if let Some(rem) = remaining {
        if rem <= LOW_AHEAD {
            return false;
        }
    }
    should_buffer(ahead)
}

/// A position captured before a source switch, applied once after it.
/// `peek` never consumes, so a failed recovery keeps the point for the
/// next attempt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResumePoint(Option<Duration>);

impl ResumePoint {
    /// Capture a position. Sub-second positions are not worth resuming
    /// (a restart from the top there is indistinguishable).
    pub fn capture(&mut self, position: Duration) {
        if position >= Duration::from_secs(1) {
            self.0 = Some(position);
        } else {
            self.0 = None;
        }
    }

    pub fn peek(&self) -> Option<Duration> {
        self.0
    }

    pub fn clear(&mut self) {
        self.0 = None;
    }

    /// Take the captured position, if any.
    pub fn apply(&mut self) -> Option<Duration> {
        self.0.take()
    }
}

/// Scroll offset that puts a line's center at the middle of the visible
/// area, clamped to the scrollable range.
pub fn center_scroll(cur_y: f32, cur_line_h: f32, visible_h: f32, top: f32, max_off: f32) -> f32 {
    // Content y of the line center is cur_y + h/2; it should land at the
    // middle of the visible area (top + visible_h/2 on screen). The top
    // inset cancels out of the difference.
    let _ = top;
    (cur_y + cur_line_h / 2.0 - visible_h / 2.0).clamp(0.0, max_off)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn center_scroll_keeps_the_active_line_in_the_middle() {
        // A line deep in the song, with plenty of scroll range.
        let visible = 470.0;
        let top = 8.0;
        let max_off = 3000.0;
        let cur_y = 2000.0;
        let line_h = 46.0;
        let off = center_scroll(cur_y, line_h, visible, top, max_off);
        let line_center_on_screen = top + cur_y - off + line_h / 2.0;
        assert!(
            (line_center_on_screen - (top + visible / 2.0)).abs() < 0.01,
            "line center {line_center_on_screen} should be {}",
            top + visible / 2.0
        );
        // Near the end the range is still enough (tail space) to center.
        let last = center_scroll(2900.0, line_h, visible, top, 3100.0);
        assert!((top + 2900.0 - last + 23.0 - (top + 235.0)).abs() < 0.01);
        // With no range it clamps instead of going negative.
        assert_eq!(center_scroll(100.0, 46.0, visible, top, 0.0), 0.0);
    }

    #[test]
    fn buffering_round_trip_returns_to_playing() {
        use Transport as T;
        use TransportEvent as E;
        let mut s = TransportState::new();
        assert_eq!(s.apply(E::LoadRequested), T::Loading);
        assert_eq!(s.apply(E::SourceReady), T::Buffering);
        assert_eq!(s.apply(E::BufferOk), T::Playing);
        assert_eq!(s.apply(E::BufferLow), T::Buffering);
        assert_eq!(s.apply(E::BufferOk), T::Playing);
    }

    #[test]
    fn user_pause_during_buffering_wins() {
        use Transport as T;
        use TransportEvent as E;
        let mut s = TransportState::new();
        s.apply(E::LoadRequested);
        s.apply(E::SourceReady);
        s.apply(E::BufferOk);
        assert_eq!(s.apply(E::BufferLow), T::Buffering);
        assert_eq!(s.apply(E::Pause), T::Paused);
        // Buffer filled later: stay paused, do not surprise the user.
        assert_eq!(s.apply(E::BufferOk), T::Paused);
    }

    #[test]
    fn reconnecting_returns_to_buffering_not_idle() {
        use Transport as T;
        use TransportEvent as E;
        let mut s = TransportState::new();
        s.apply(E::LoadRequested);
        s.apply(E::SourceReady);
        s.apply(E::BufferOk);
        assert_eq!(s.apply(E::ReconnectStarted), T::Reconnecting);
        assert_eq!(s.apply(E::SourceReady), T::Buffering);
        assert_eq!(s.apply(E::BufferOk), T::Playing);
    }

    #[test]
    fn classify_end_real_early_unknown() {
        assert_eq!(classify_end(secs(259), Some(secs(259))), EndKind::RealEnd);
        assert_eq!(
            classify_end(secs(258), Some(secs(259))),
            EndKind::RealEnd,
            "within the 2 s tolerance"
        );
        assert_eq!(classify_end(secs(48), Some(secs(259))), EndKind::EarlyEnd);
        assert_eq!(classify_end(secs(48), None), EndKind::Unknown);
        assert_eq!(classify_end(secs(0), Some(secs(0))), EndKind::RealEnd);
        assert_eq!(classify_end(secs(1), Some(secs(2))), EndKind::RealEnd);
    }

    #[test]
    fn end_decision_never_loops_recovery() {
        assert_eq!(
            decide_end(EndKind::EarlyEnd, false, true),
            EndAction::Recover
        );
        assert_eq!(decide_end(EndKind::EarlyEnd, false, false), EndAction::Stop);
        assert_eq!(
            decide_end(EndKind::EarlyEnd, true, true),
            EndAction::Stop,
            "already recovered once with no audio: stop, do not retry forever"
        );
        assert_eq!(
            decide_end(EndKind::RealEnd, false, true),
            EndAction::Advance
        );
        assert_eq!(
            decide_end(EndKind::Unknown, false, true),
            EndAction::Advance
        );
    }

    #[test]
    fn recovery_budget_is_three_with_backoff() {
        let mut r = Recovery::new(3);
        assert_eq!(r.take(), Some(Duration::from_millis(250)));
        assert_eq!(r.take(), Some(Duration::from_millis(500)));
        assert_eq!(r.take(), Some(Duration::from_millis(1000)));
        assert_eq!(r.take(), None, "fourth attempt is refused");
        assert!(!r.can_retry());
        r.reset();
        assert!(r.can_retry());
        assert_eq!(r.attempts(), 0);
    }

    #[test]
    fn resume_point_survives_failed_attempts_and_applies_once() {
        let mut rp = ResumePoint::default();
        rp.capture(Duration::from_millis(108_400));
        assert_eq!(rp.peek(), Some(Duration::from_millis(108_400)));
        assert_eq!(rp.peek(), Some(Duration::from_millis(108_400)));
        assert_eq!(rp.apply(), Some(Duration::from_millis(108_400)));
        assert_eq!(rp.apply(), None, "never applied twice");
    }

    #[test]
    fn resume_point_ignores_trivial_positions() {
        let mut rp = ResumePoint::default();
        rp.capture(Duration::from_millis(400));
        assert_eq!(rp.peek(), None);
    }

    #[test]
    fn slow_stream_switches_to_download_once() {
        assert!(!should_switch_to_download(0, false));
        assert!(
            !should_switch_to_download(1, false),
            "first stall keeps streaming"
        );
        assert!(should_switch_to_download(2, false));
        assert!(!should_switch_to_download(3, true), "only once per track");
    }

    #[test]
    fn buffering_hysteresis() {
        assert!(should_buffer(0));
        assert!(should_buffer(LOW_AHEAD - 1));
        assert!(!should_buffer(LOW_AHEAD));
        assert!(!can_resume(LOW_AHEAD));
        assert!(can_resume(RESUME_AHEAD));
    }

    #[test]
    fn buffer_hysteresis_stands_down_at_stream_end() {
        // Nothing left to fetch: pausing would oscillate until EOF.
        assert!(!should_pause_for_buffer(false, 0, Some(LOW_AHEAD)));
        assert!(!should_pause_for_buffer(false, 16 * 1024, Some(64 * 1024)));
        assert!(!should_pause_for_buffer(true, 0, None));
        assert!(!should_pause_for_buffer(true, 0, Some(10 * 1024 * 1024)));
        // Mid-track low buffer still pauses (real underrun protection).
        assert!(should_pause_for_buffer(
            false,
            LOW_AHEAD - 1,
            Some(10 * 1024 * 1024)
        ));
        assert!(should_pause_for_buffer(false, 0, None));
        // Plenty buffered: no pause.
        assert!(!should_pause_for_buffer(
            false,
            LOW_AHEAD,
            Some(10 * 1024 * 1024)
        ));
    }
}
