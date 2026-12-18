use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

#[cfg(windows)]
use raw_window_handle::HasWindowHandle;

use playwire::{Event as PwEvent, MediaControls, PlaybackState, PlayerConfig, Repeat};

/// OS media commands translated from playwire events.
#[derive(Clone, Debug)]
pub enum MediaCmd {
    Play,
    Pause,
    PlayPause,
    Stop,
    Next,
    Previous,
    SeekTo(Duration),
    SeekBy(f64),
    SetVolume(f32),
    SetShuffle(bool),
    SetRepeat(Repeat),
    Quit,
}

fn map_event(event: PwEvent) -> Option<MediaCmd> {
    Some(match event {
        PwEvent::Play => MediaCmd::Play,
        PwEvent::Pause => MediaCmd::Pause,
        PwEvent::PlayPause => MediaCmd::PlayPause,
        PwEvent::Stop => MediaCmd::Stop,
        PwEvent::Next => MediaCmd::Next,
        PwEvent::Previous => MediaCmd::Previous,
        PwEvent::SeekTo(d) => MediaCmd::SeekTo(d),
        PwEvent::SeekBy(s) => MediaCmd::SeekBy(s),
        PwEvent::SetVolume(v) => MediaCmd::SetVolume(v.clamp(0.0, 1.0) as f32),
        PwEvent::SetShuffle(b) => MediaCmd::SetShuffle(b),
        PwEvent::SetRepeat(r) => MediaCmd::SetRepeat(r),
        PwEvent::Quit => MediaCmd::Quit,
        // GoTo / OpenUri / Raise: not handled in v1.
        _ => return None,
    })
}

pub struct MediaIntegration {
    controls: Option<MediaControls>,
    rx: Option<Receiver<MediaCmd>>,
    last_sig: String,
}

impl MediaIntegration {
    pub fn new() -> Self {
        Self {
            controls: None,
            rx: None,
            last_sig: String::new(),
        }
    }

    pub fn init(&mut self, window: &rust_glass::winit::window::Window) {
        #[cfg(windows)]
        set_app_user_model_id();

        let mut config = PlayerConfig::new("oopylo")
            .desktop_entry("dev.oopylo.oopylo")
            .track_id_prefix("/dev/oopylo/track")
            .app_media_id("dev.oopylo.oopylo");
        #[cfg(windows)]
        if let Ok(handle) = window.window_handle() {
            if let raw_window_handle::RawWindowHandle::Win32(h) = handle.as_raw() {
                config = config.hwnd(h.hwnd.get() as u64);
            }
        }

        let (tx, rx) = channel::<MediaCmd>();
        match MediaControls::new(config, move |event| {
            if let Some(cmd) = map_event(event) {
                let _ = tx.send(cmd);
            }
        }) {
            Ok(controls) => {
                self.controls = Some(controls);
                self.rx = Some(rx);
            }
            Err(e) => {
                if std::env::var_os("OOPLYLO_DEBUG_LAYOUT").is_some() {
                    eprintln!("DEBUG media controls unavailable: {e}");
                }
            }
        }
    }

    pub fn drain(&mut self) -> Vec<MediaCmd> {
        let mut out = Vec::new();
        if let Some(rx) = &self.rx {
            while let Ok(cmd) = rx.try_recv() {
                out.push(cmd);
            }
        }
        out
    }

    /// Publish state to the OS only when something meaningful changed
    /// (position is bucketed to whole seconds to avoid spam).
    pub fn publish(&mut self, state: &PlaybackState) {
        let sig = format!(
            "{:?}|{}|{}|{:?}|{:?}|{:.2}|{}|{}|{}",
            state.track.as_ref().map(|t| t.id.clone()),
            state.playing,
            state.position.as_secs(),
            state.duration.map(|d| d.as_secs()),
            state.repeat,
            state.volume,
            state.shuffle,
            state.capabilities.can_go_next,
            state.capabilities.can_go_previous,
        );
        if sig == self.last_sig {
            return;
        }
        self.last_sig = sig;
        if let Some(controls) = &mut self.controls {
            let _ = controls.set_state(state);
        }
    }
}

#[cfg(windows)]
fn set_app_user_model_id() {
    // Best effort: lets the Windows media flyout show "oopylo" instead of
    // "Unknown app" (a Start Menu shortcut with the same ID is the proper
    // registration, which packaging will provide later).
    unsafe {
        extern "system" {
            fn SetCurrentProcessExplicitAppUserModelID(app_id: *const u16) -> i32;
        }
        let wide: Vec<u16> = "dev.oopylo.oopylo"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let _ = SetCurrentProcessExplicitAppUserModelID(wide.as_ptr());
    }
}
