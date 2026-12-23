use std::collections::{HashMap, HashSet};

use rust_glass::prelude::*;

use crate::library::HistoryEntry;
use crate::rows::{plain_icon_button, track_row, RowAction, RowKind};
use crate::theme::Palette;
use crate::track::TrackItem;

pub enum ViewOutcome {
    Row(usize, RowAction),
}

pub(crate) fn row_key(kind: RowKind, idx: usize, video_id: &str) -> u64 {
    // Allocation-free FNV-1a over exactly the bytes the old
    // `format!("{kind:?}:{idx}:{video_id}")` produced: this runs for
    // every visible row every frame, and the format! allocated a String
    // per row per frame.
    struct Fnv(u64);
    impl std::fmt::Write for Fnv {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            for b in s.bytes() {
                self.0 ^= b as u64;
                self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
            }
            Ok(())
        }
    }
    use std::fmt::Write as _;
    let mut w = Fnv(0xcbf2_9ce4_8422_2325);
    // Writing to a fmt::Write never allocates; the result is discarded.
    let _ = write!(w, "{kind:?}:{idx}:{video_id}");
    w.0
}

/// Keep a focused list row inside the viewport of `scroll_id`, using row
/// centers recorded during the previous frame (content-space y, the same
/// coordinate space `track_list` uses). No-op without a recorded center.
pub(crate) fn scroll_focused_into_view(
    ui: &mut Ui,
    scroll_id: &'static str,
    centers: &[(usize, f32)],
    focus: Option<usize>,
    bottom_inset: f32,
) {
    let Some(fi) = focus else { return };
    let Some((_, cy)) = centers.iter().find(|(qi, _)| *qi == fi) else {
        return;
    };
    let row_h = crate::theme::metrics().row_h;
    let view_h = (ui.available_height() - bottom_inset).max(row_h);
    let off = rust_glass::widgets::scroll::scroll_offset(ui, scroll_id);
    let top = cy - row_h / 2.0;
    let y = if top < off.y {
        top
    } else if top + row_h > off.y + view_h {
        top + row_h - view_h
    } else {
        off.y
    };
    if y != off.y {
        rust_glass::widgets::scroll::set_scroll_offset(ui, scroll_id, vec2(off.x, y));
    }
}

/// Aligned track list scrolling under the floating toolbar/player bars:
/// `top`/`bottom` insets reserve space for those bars at the scroll
/// extremes while rows slide beneath them in between. Edges fade.
#[allow(clippy::too_many_arguments)]
pub fn track_list(
    ui: &mut Ui,
    kind: RowKind,
    tracks: &[TrackItem],
    artwork: &HashMap<String, ImageId>,
    favorites: &HashSet<String>,
    current_id: Option<&str>,
    playlist_names: &[String],
    scroll_id: &'static str,
    top: f32,
    bottom: f32,
    hover_key: &mut Option<u64>,
    downloaded_ids: &HashSet<String>,
    focused: Option<usize>,
) -> Option<ViewOutcome> {
    let mut outcome: Option<ViewOutcome> = None;
    // Keyboard focus follows the list: keep the focused row inside the
    // viewport using last frame's scroll offset.
    if let Some(fi) = focused {
        let row_h = crate::theme::metrics().row_h;
        let view_h = (ui.available_height() - top - bottom).max(row_h);
        let off = rust_glass::widgets::scroll::scroll_offset(ui, scroll_id);
        let row_top = top + fi as f32 * row_h;
        let row_bottom = row_top + row_h;
        let y = if row_top < off.y {
            row_top
        } else if row_bottom > off.y + view_h {
            row_bottom - view_h
        } else {
            off.y
        };
        if y != off.y {
            rust_glass::widgets::scroll::set_scroll_offset(ui, scroll_id, vec2(off.x, y));
        }
    }
    ScrollArea::new()
        .id(scroll_id)
        .insets(top, bottom)
        .fade(24.0, 24.0)
        .show_rows(
            ui,
            crate::theme::metrics().row_h,
            tracks.len(),
            |ui, range| {
                for i in range {
                    let t = &tracks[i];
                    let art = artwork.get(&t.video_id).copied();
                    let current = current_id == Some(t.video_id.as_str());
                    let favored = favorites.contains(&t.video_id);
                    let number = match kind {
                        RowKind::Playlist => Some(i + 1),
                        _ => None,
                    };
                    let key = row_key(kind, i, &t.video_id);
                    if let Some(action) = track_row(
                        ui,
                        t,
                        art,
                        number,
                        current,
                        favored,
                        downloaded_ids.contains(&t.video_id),
                        kind,
                        playlist_names,
                        hover_key,
                        key,
                        focused == Some(i),
                    ) {
                        outcome = Some(ViewOutcome::Row(i, action));
                    }
                }
            },
        );
    outcome
}

/// History grouped by local day, newest first as recorded.
#[allow(clippy::too_many_arguments)]
pub fn history_list(
    ui: &mut Ui,
    entries: &[HistoryEntry],
    artwork: &HashMap<String, ImageId>,
    favorites: &HashSet<String>,
    current_id: Option<&str>,
    playlist_names: &[String],
    bottom: f32,
    now_secs: i64,
    hover_key: &mut Option<u64>,
    downloaded_ids: &HashSet<String>,
    focused: Option<usize>,
    centers: &mut Vec<(usize, f32)>,
) -> Option<ViewOutcome> {
    let mut outcome: Option<ViewOutcome> = None;
    let offset = local_utc_offset_secs();
    let local_now = now_secs + offset;
    ScrollArea::new()
        .id("history")
        .insets(0.0, bottom)
        .fade(24.0, 24.0)
        .show(ui, |ui| {
            // Keyboard focus may be off-screen: last frame's row centers.
            scroll_focused_into_view(ui, "history", centers, focused, bottom);
            centers.clear();
            let row_h = crate::theme::metrics().row_h;
            let mut last_day: Option<i64> = None;
            for (i, entry) in entries.iter().enumerate() {
                let local_played = entry.played_at + offset;
                let day = local_played.div_euclid(86_400);
                if Some(day) != last_day {
                    if last_day.is_some() {
                        ui.space(14.0);
                    }
                    ui.secondary(&day_label(local_played, local_now));
                    ui.space(4.0);
                    last_day = Some(day);
                }
                // Show played-at time (local) after the artist.
                let mut t = entry.track.clone();
                if entry.played_at > 0 {
                    let secs = local_played.rem_euclid(86_400);
                    t.artist = format!(
                        "{} · {:02}:{:02}",
                        t.artist,
                        secs / 3600,
                        (secs % 3600) / 60
                    );
                }
                let art = artwork.get(&t.video_id).copied();
                let current = current_id == Some(t.video_id.as_str());
                let favored = favorites.contains(&t.video_id);
                let key = row_key(RowKind::History, i, &t.video_id);
                let top_y = ui.next_pos().y;
                centers.push((i, top_y + row_h / 2.0));
                if let Some(action) = track_row(
                    ui,
                    &t,
                    art,
                    None,
                    current,
                    favored,
                    downloaded_ids.contains(&t.video_id),
                    RowKind::History,
                    playlist_names,
                    hover_key,
                    key,
                    focused == Some(i),
                ) {
                    outcome = Some(ViewOutcome::Row(i, action));
                }
            }
        });
    outcome
}

/// Local UTC offset in seconds (cached once per process). Falls back to 0
/// (UTC) if the OS query fails.
pub(crate) fn local_utc_offset_secs() -> i64 {
    use std::sync::OnceLock;
    static OFFSET: OnceLock<i64> = OnceLock::new();
    *OFFSET.get_or_init(|| {
        #[cfg(windows)]
        unsafe {
            #[repr(C)]
            struct SystemTime {
                year: u16,
                month: u16,
                day_of_week: u16,
                day: u16,
                hour: u16,
                minute: u16,
                second: u16,
                ms: u16,
            }
            #[repr(C)]
            struct TimeZoneInformation {
                bias: i32,
                standard_name: [u16; 32],
                standard_date: SystemTime,
                standard_bias: i32,
                daylight_name: [u16; 32],
                daylight_date: SystemTime,
                daylight_bias: i32,
            }
            extern "system" {
                fn GetTimeZoneInformation(tz: *mut TimeZoneInformation) -> u32;
            }
            let mut tzi: TimeZoneInformation = std::mem::zeroed();
            let id = GetTimeZoneInformation(&mut tzi);
            // Windows bias is minutes *behind* UTC: UTC = local + bias.
            let extra = match id {
                1 => tzi.standard_bias,
                2 => tzi.daylight_bias,
                _ => 0,
            };
            -((tzi.bias + extra) as i64) * 60
        }
        #[cfg(not(windows))]
        {
            0
        }
    })
}

fn day_label(played_at: i64, now_secs: i64) -> String {
    let day = played_at.div_euclid(86_400);
    let today = now_secs.div_euclid(86_400);
    if day == today {
        return "Today".to_string();
    }
    if day == today - 1 {
        return "Yesterday".to_string();
    }
    let (y, m, d) = civil_from_days(day);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Days since 1970-01-01 -> (year, month, day). Howard Hinnant's algorithm.
fn civil_from_days(z_in: i64) -> (i64, u32, u32) {
    let z = z_in + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    if m <= 2 {
        y += 1;
    }
    (y, m, d)
}

/// Small plain sidebar show/hide button used in page headers/corners.
/// `on_dark` for use over the blurred lyrics backdrop.
pub(crate) fn draw_sidebar_toggle(
    ui: &mut Ui,
    sidebar_open: bool,
    toggled: &mut bool,
    on_dark: bool,
) {
    let tip = if sidebar_open {
        "Hide sidebar"
    } else {
        "Show sidebar"
    };
    let pal = Palette::new(ui.ctx.theme.dark, ui.ctx.theme.accent);
    let resp = plain_icon_button(ui, vec2(28.0, 28.0), tip, |p, c, hov, held| {
        let a = if hov || held { 0.95 } else { 0.7 };
        let base = if on_dark {
            Color::WHITE
        } else {
            pal.text_primary
        };
        // A sidebar glyph: a rounded frame with the leading column line.
        let r = rect(c.x - 7.0, c.y - 6.0, 14.0, 12.0);
        p.stroke(r, Corner::Radius(3.0), 1.3, base.alpha(a));
        p.line(
            vec2(c.x - 2.5, c.y - 6.0),
            vec2(c.x - 2.5, c.y + 6.0),
            1.3,
            base.alpha(a),
        );
    });
    if resp.clicked() {
        *toggled = true;
    }
}

/// Page header as content (no title bar): sidebar toggle, 26pt title,
/// optional 11px gray subtitle, and trailing small actions.
pub(crate) fn page_header(
    ui: &mut Ui,
    title: &str,
    subtitle: Option<String>,
    sidebar_open: bool,
    sidebar_toggle: &mut bool,
    actions: impl FnOnce(&mut Ui),
) {
    ui.space(10.0);
    let text_w = (ui.available_width() * 0.62).max(150.0);
    ui.horizontal(|ui| {
        draw_sidebar_toggle(ui, sidebar_open, sidebar_toggle, false);
        ui.vertical(text_w, |ui| {
            ui.heading(title);
            if let Some(s) = &subtitle {
                ui.caption(s);
            }
        });
        ui.horizontal_right(actions);
    });
    ui.space(8.0);
}

pub fn empty_state(ui: &mut Ui, heading: &str, instruction: &str, notice: Option<&str>) {
    ui.space(28.0);
    let prev_align = ui.align;
    ui.align = Align::Center;
    ui.heading(heading);
    ui.label(instruction);
    if let Some(notice) = notice {
        ui.caption(notice);
    }
    ui.align = prev_align;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates_and_day_labels() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_454), (2026, 1, 1));
        let now = 1_767_225_600 + 3_600; // 2026-01-01 01:00 UTC
        assert_eq!(day_label(now, now), "Today");
        assert_eq!(day_label(now - 86_400, now), "Yesterday");
        assert_eq!(day_label(0, now), "1970-01-01");
    }
}
