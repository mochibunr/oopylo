//! Tiny std-only rolling logger. Writes timestamped lines to
//! `<data dir>/oopylo.log` (rotated to `oopylo.log.old` past 1 MiB) and keeps
//! the last lines in memory so the About page can show them without a disk
//! read. Audio-scoped lines are gated by the "verbose audio logging"
//! setting; everything else is always on.

use std::fmt::Display;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

const MAX_BYTES: u64 = 1024 * 1024;
const KEEP_LINES: usize = 200;

struct Logger {
    path: PathBuf,
    /// Open log file plus bytes written to it this session (rotation check).
    file: Mutex<Option<(File, u64)>>,
    recent: Mutex<Vec<String>>,
}

static LOGGER: OnceLock<Logger> = OnceLock::new();
static VERBOSE_AUDIO: AtomicBool = AtomicBool::new(false);

/// Days since 1970-01-01 -> civil date (Howard Hinnant's algorithm).
fn civil_from_days(z_in: i64) -> (i64, u32, u32) {
    let z = z_in + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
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

fn timestamp() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs() as i64;
    let millis = now.subsec_millis();
    let (y, mo, d) = civil_from_days(secs.div_euclid(86_400));
    let rem = secs.rem_euclid(86_400);
    format!(
        "{y:04}-{mo:02}-{d:02} {:02}:{:02}:{:02}.{millis:03}",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Start logging into `dir`. Safe to call more than once; later calls are
/// no-ops. Returns the log file path.
pub fn init(dir: &Path) -> PathBuf {
    let path = dir.join("oopylo.log");
    let logger = LOGGER.get_or_init(|| {
        let _ = std::fs::create_dir_all(dir);
        Logger {
            path: path.clone(),
            file: Mutex::new(open_rotated(&path)),
            recent: Mutex::new(Vec::new()),
        }
    });
    logger.path.clone()
}

fn open_rotated(path: &Path) -> Option<(File, u64)> {
    let mut bytes = 0;
    if let Ok(meta) = std::fs::metadata(path) {
        if meta.len() > MAX_BYTES {
            let _ = std::fs::rename(path, path.with_extension("log.old"));
        } else {
            bytes = meta.len();
        }
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()
        .map(|f| (f, bytes))
}

/// The log file path, if logging was initialized.
pub fn path() -> Option<PathBuf> {
    LOGGER.get().map(|l| l.path.clone())
}

pub fn set_verbose_audio(on: bool) {
    VERBOSE_AUDIO.store(on, Ordering::Relaxed);
}

/// Always-on line.
pub fn log(scope: &str, msg: impl Display) {
    write_line(scope, &msg.to_string());
}

/// Audio line, written only with verbose audio logging on.
pub fn audio(msg: impl Display) {
    write_audio_if_enabled(VERBOSE_AUDIO.load(Ordering::Relaxed), msg);
}

fn write_audio_if_enabled(enabled: bool, msg: impl Display) {
    if enabled {
        write_line("audio", &msg.to_string());
    }
}

/// Audio line that is always written (failures, recoveries).
pub fn audio_always(msg: impl Display) {
    write_line("audio", &msg.to_string());
}

fn write_line(scope: &str, msg: &str) {
    let line = format!("{} [{scope}] {msg}", timestamp());
    if let Some(logger) = LOGGER.get() {
        if let Ok(mut recent) = logger.recent.lock() {
            recent.push(line.clone());
            let excess = recent.len().saturating_sub(KEEP_LINES);
            if excess > 0 {
                recent.drain(..excess);
            }
        }
        if let Ok(mut slot) = logger.file.lock() {
            if let Some((f, bytes)) = slot.as_mut() {
                let _ = writeln!(f, "{line}");
                *bytes += (line.len() + 1) as u64;
            }
            // Rotate mid-session too, not only at startup.
            if matches!(&*slot, Some((_, b)) if *b > MAX_BYTES) {
                *slot = None;
                let _ = std::fs::rename(&logger.path, logger.path.with_extension("log.old"));
                *slot = open_rotated(&logger.path);
            }
        }
    }
}

/// Last `n` log lines (from memory, newest last).
pub fn tail(n: usize) -> Vec<String> {
    let Some(logger) = LOGGER.get() else {
        return Vec::new();
    };
    let recent = logger.recent.lock().map(|r| r.clone()).unwrap_or_default();
    let start = recent.len().saturating_sub(n);
    recent[start..].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamp_is_well_formed() {
        let t = timestamp();
        assert_eq!(t.len(), 23, "{t}");
        assert_eq!(&t[4..5], "-");
        assert_eq!(&t[10..11], " ");
        assert_eq!(&t[19..20], ".");
    }

    #[test]
    fn civil_epoch() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_454), (2026, 1, 1));
    }

    #[test]
    fn writes_and_tails() {
        let dir = std::env::temp_dir().join(format!("oopylo-log-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = init(&dir);
        log("test", "hello log");
        write_audio_if_enabled(true, "range fetch 123");
        write_audio_if_enabled(false, "must not appear");
        let tail = tail(10);
        assert!(tail.iter().any(|l| l.contains("hello log")));
        assert!(tail.iter().any(|l| l.contains("range fetch 123")));
        assert!(!tail.iter().any(|l| l.contains("must not appear")));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("hello log"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
