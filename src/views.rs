use std::collections::{HashMap, HashSet};

use rust_glass::prelude::*;

use crate::library::HistoryEntry;
use crate::rows::{plain_icon_button, track_row, RowAction, RowKind};
use crate::track::TrackItem;

pub enum ViewOutcome {
    Row(usize, RowAction),
}

pub(crate) fn row_key(kind: RowKind, idx: usize, video_id: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in format!("{kind:?}:{idx}:{video_id}").bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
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
) -> Option<ViewOutcome> {
    let mut outcome: Option<ViewOutcome> = None;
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
                    ) {
                        outcome = Some(ViewOutcome::Row(i, action));
                    }
                }
            },
        );
    outcome
}

/// History grouped by day (UTC), newest first as recorded.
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
) -> Option<ViewOutcome> {
    let mut outcome: Option<ViewOutcome> = None;
    ScrollArea::new()
        .id("history")
        .insets(0.0, bottom)
        .fade(24.0, 24.0)
        .show(ui, |ui| {
            let mut last_day: Option<i64> = None;
            for (i, entry) in entries.iter().enumerate() {
                let day = entry.played_at.div_euclid(86_400);
                if Some(day) != last_day {
                    if last_day.is_some() {
                        ui.space(14.0);
                    }
                    ui.secondary(&day_label(entry.played_at, now_secs));
                    ui.space(4.0);
                    last_day = Some(day);
                }
                // Show played-at time (UTC) after the artist.
                let mut t = entry.track.clone();
                if entry.played_at > 0 {
                    let secs = entry.played_at.rem_euclid(86_400);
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
                ) {
                    outcome = Some(ViewOutcome::Row(i, action));
                }
            }
        });
    outcome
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
    let resp = plain_icon_button(ui, vec2(28.0, 28.0), tip, |p, c, hov, held| {
        let a = if hov || held { 0.95 } else { 0.7 };
        let base = if on_dark {
            Color::WHITE
        } else {
            Color::gray(0.3)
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
