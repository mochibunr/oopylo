//! Custom window chrome: a drawn caption bar with minimize / maximize /
//! close, replacing the native title bar on Windows.
//!
//! The window is made undecorated in `window_created`. Dragging, aero snap
//! and double-click maximize stay Windows-owned: the drag region forwards
//! `WM_NCLBUTTONDOWN`/`HTCAPTION` through the HWND, so the OS runs its own
//! move loop instead of us re-implementing it. The native resize border is
//! kept (winit leaves `WS_SIZEBOX` on an undecorated resizable window).
//!
//! Linux keeps the native decorations, so no bar is drawn there
//! (`title_bar_height` is 0 without an HWND). Headless tests therefore see
//! exactly the old layout.

use rust_glass::prelude::*;

use crate::theme::Palette;

/// Height of the custom caption bar in points.
pub const TITLE_H: f32 = 34.0;

/// Width of one caption button (Windows uses ~46 at 100%).
const BTN_W: f32 = 46.0;

enum CaptionGlyph {
    Minimize,
    Maximize,
    Restore,
    Close,
}

impl crate::OopyloApp {
    /// Height reserved for the custom caption this frame: the bar exists
    /// only when we own the window chrome (a real Windows window).
    pub(crate) fn title_bar_height(&self) -> f32 {
        if self.hwnd.is_some() {
            TITLE_H
        } else {
            0.0
        }
    }

    /// Draw the caption bar and apply its button actions.
    pub(crate) fn draw_title_bar(&mut self, ctx: &mut Context, screen: Rect) {
        let h = self.title_bar_height();
        if h <= 0.0 {
            return;
        }
        let pal = self.palette();
        let on_dark = self.folder == crate::F_LYRICS && self.settings.appearance.show_art_backdrop;
        let text_col = if on_dark {
            Color::WHITE.alpha(0.72)
        } else {
            pal.text_secondary
        };
        let glyph_col = if on_dark {
            Color::WHITE.alpha(0.85)
        } else {
            pal.text_primary
        };
        let hover_fill = if on_dark {
            Color::WHITE.alpha(0.10)
        } else {
            pal.hover
        };
        let held_fill = if on_dark {
            Color::WHITE.alpha(0.16)
        } else {
            pal.pressed
        };
        let maximized = self.window_is_maximized();
        let bar = rect(screen.min.x, screen.min.y, screen.width(), h);
        let mut act_min = false;
        let mut act_toggle = false;
        let mut act_close = false;
        region(ctx, "titlebar", bar, |ui| {
            ui.spacing = 0.0;
            ui.horizontal(|ui| {
                let drag_w = (ui.available_width() - BTN_W * 3.0).max(0.0);
                let drag = ui.allocate_response(vec2(drag_w, h), Sense::Click);
                if drag.double_clicked {
                    act_toggle = true;
                } else if drag.pressed {
                    self.begin_window_drag();
                }
                // Wordmark, painted inside the drag region.
                let layout = ui.layout_text(
                    "oopylo",
                    &TextStyle::new(crate::theme::TYPE_11).weight(Weight::Semibold),
                );
                {
                    let mut p = ui.painter();
                    p.text(
                        vec2(
                            drag.rect.min.x + 14.0,
                            drag.rect.center().y - layout.size.y * 0.5,
                        ),
                        &layout,
                        text_col,
                    );
                }
                ui.horizontal_right(|ui| {
                    act_min = caption_button(
                        ui,
                        CaptionGlyph::Minimize,
                        false,
                        hover_fill,
                        held_fill,
                        glyph_col,
                        &pal,
                    );
                    act_toggle = act_toggle
                        || caption_button(
                            ui,
                            if maximized {
                                CaptionGlyph::Restore
                            } else {
                                CaptionGlyph::Maximize
                            },
                            false,
                            hover_fill,
                            held_fill,
                            glyph_col,
                            &pal,
                        );
                    act_close = caption_button(
                        ui,
                        CaptionGlyph::Close,
                        true,
                        hover_fill,
                        held_fill,
                        glyph_col,
                        &pal,
                    );
                });
            });
        });
        if act_min {
            self.window_minimize();
        }
        if act_toggle {
            self.window_toggle_maximize();
        }
        if act_close {
            self.window_close();
        }
    }

    fn window_is_maximized(&self) -> bool {
        #[cfg(windows)]
        {
            self.hwnd
                .map(|h| unsafe { win32::IsZoomed(h) != 0 })
                .unwrap_or(false)
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    fn window_minimize(&self) {
        #[cfg(windows)]
        if let Some(h) = self.hwnd {
            unsafe {
                win32::ShowWindow(h, win32::SW_MINIMIZE);
            }
        }
    }

    fn window_toggle_maximize(&self) {
        #[cfg(windows)]
        if let Some(h) = self.hwnd {
            let cmd = if unsafe { win32::IsZoomed(h) } != 0 {
                win32::SW_RESTORE
            } else {
                win32::SW_MAXIMIZE
            };
            unsafe {
                win32::ShowWindow(h, cmd);
            }
        }
    }

    fn window_close(&self) {
        #[cfg(windows)]
        if let Some(h) = self.hwnd {
            // WM_CLOSE goes through winit's CloseRequested, so
            // `close_requested` still saves the session.
            unsafe {
                win32::PostMessageW(h, win32::WM_CLOSE, 0, 0);
            }
        }
    }

    fn begin_window_drag(&self) {
        #[cfg(windows)]
        if let Some(h) = self.hwnd {
            unsafe {
                win32::ReleaseCapture();
                win32::SendMessageW(h, win32::WM_NCLBUTTONDOWN, win32::HTCAPTION, 0);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn caption_button(
    ui: &mut Ui,
    glyph: CaptionGlyph,
    is_close: bool,
    hover_fill: Color,
    held_fill: Color,
    glyph_col: Color,
    pal: &Palette,
) -> bool {
    let resp = ui.allocate_response(vec2(BTN_W, TITLE_H), Sense::Click);
    let r = resp.rect;
    let hot = resp.hovered() || resp.held;
    let mut p = ui.painter();
    if hot {
        let fill = if is_close {
            pal.danger
        } else if resp.held {
            held_fill
        } else {
            hover_fill
        };
        p.fill(r, Corner::Radius(0.0), fill);
    }
    let col = if is_close && hot {
        Color::WHITE
    } else {
        glyph_col
    };
    let c = r.center();
    let w = 1.1;
    let d = 5.0;
    match glyph {
        CaptionGlyph::Minimize => {
            p.line(vec2(c.x - d, c.y), vec2(c.x + d, c.y), w, col);
        }
        CaptionGlyph::Maximize => {
            p.stroke(
                rect(c.x - d, c.y - d, d * 2.0, d * 2.0),
                Corner::Radius(1.0),
                w,
                col,
            );
        }
        CaptionGlyph::Restore => {
            p.stroke(
                rect(c.x - d + 2.0, c.y - d, d * 2.0 - 2.0, d * 2.0 - 2.0),
                Corner::Radius(1.0),
                w,
                col,
            );
            p.stroke(
                rect(c.x - d, c.y - d + 2.0, d * 2.0 - 2.0, d * 2.0 - 2.0),
                Corner::Radius(1.0),
                w,
                col,
            );
        }
        CaptionGlyph::Close => {
            p.line(vec2(c.x - d, c.y - d), vec2(c.x + d, c.y + d), w, col);
            p.line(vec2(c.x + d, c.y - d), vec2(c.x - d, c.y + d), w, col);
        }
    }
    resp.clicked()
}

/// Round the undecorated window's corners on Windows 11 (best effort: the
/// call is a no-op on older Windows).
pub(crate) fn round_corners(hwnd: isize) {
    #[cfg(windows)]
    unsafe {
        let pref: i32 = 2; // DWMWCP_ROUND
        let _ = win32::DwmSetWindowAttribute(
            hwnd,
            33, // DWMWA_WINDOW_CORNER_PREFERENCE
            &pref as *const i32 as *const std::ffi::c_void,
            4,
        );
    }
    #[cfg(not(windows))]
    let _ = hwnd;
}

#[cfg(windows)]
mod win32 {
    pub const WM_NCLBUTTONDOWN: u32 = 0x00A1;
    pub const WM_CLOSE: u32 = 0x0010;
    pub const HTCAPTION: usize = 2;
    pub const SW_MAXIMIZE: i32 = 3;
    pub const SW_MINIMIZE: i32 = 6;
    pub const SW_RESTORE: i32 = 9;

    #[link(name = "user32")]
    extern "system" {
        pub fn ReleaseCapture() -> i32;
        pub fn SendMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
        pub fn ShowWindow(hwnd: isize, cmd: i32) -> i32;
        pub fn IsZoomed(hwnd: isize) -> i32;
        pub fn PostMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> i32;
    }

    #[link(name = "dwmapi")]
    extern "system" {
        pub fn DwmSetWindowAttribute(
            hwnd: isize,
            attr: u32,
            val: *const std::ffi::c_void,
            size: u32,
        ) -> i32;
    }
}
