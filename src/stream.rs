//! Shared growing audio buffer for streamed playback.
//!
//! One producer (the provider's fetch task) downloads byte ranges of the
//! remote stream into a spool file and records which ranges are available.
//! The consumer (`BufferReader`, handed to the decoder) only ever reads
//! local data: it never performs network I/O itself, so the audio callback
//! thread can never be stalled by the network. When the reader runs past
//! the downloaded frontier it waits on a condvar in short slices; the UI
//! controller sees the low buffered-ahead figure and moves playback into a
//! visible Buffering state, pausing the player (a paused rodio source stops
//! pulling the decoder entirely, see `Pausable`).

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::logging;

/// How a stream buffer is doing, shared between fetcher, reader and UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BufferStatus {
    /// Data is being fetched normally.
    Filling,
    /// The fetcher is re-resolving the stream URL after a 403/expiry.
    Reconnecting,
    /// Every byte has been fetched.
    Complete,
    /// Fetching stopped for good; the message says why.
    Failed(String),
    /// The owner moved on; stop everything.
    Aborted,
}

struct State {
    /// Downloaded byte ranges as [start, end), merged and disjoint.
    ranges: BTreeMap<u64, u64>,
    total: Option<u64>,
    /// Next offset the fetcher should fetch from (retargeted on seek).
    fetch_pos: u64,
    /// Last position the reader asked for; the fetcher stays near it.
    playhead: u64,
    /// Bumped on every reader seek, so a stale download can be dropped.
    seek_gen: u64,
    status: BufferStatus,
    aborted: bool,
}

/// The shared buffer. Pass it around as an `Arc`; `Send + Sync`.
pub struct StreamBuffer {
    state: Mutex<State>,
    cv: Condvar,
    spool_path: PathBuf,
}

/// One byte range [start, end] (inclusive) the fetcher should download.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FetchTask {
    pub start: u64,
    pub end: u64,
}

impl FetchTask {
    pub fn len(&self) -> u64 {
        self.end - self.start + 1
    }
}

/// Bytes requested per fetch. 384 KiB fills the ahead buffer faster on
/// typical broadband while still keeping the first response small enough
/// that the decoder header arrives in one round-trip.
const CHUNK: u64 = 384 * 1024;

impl StreamBuffer {
    /// Create the buffer and its spool file. Any previous spool at the same
    /// path is truncated.
    pub fn create(spool_path: PathBuf) -> std::io::Result<Arc<Self>> {
        if let Some(dir) = spool_path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&spool_path)?;
        Ok(Arc::new(Self {
            state: Mutex::new(State {
                ranges: BTreeMap::new(),
                total: None,
                fetch_pos: 0,
                playhead: 0,
                seek_gen: 0,
                status: BufferStatus::Filling,
                aborted: false,
            }),
            cv: Condvar::new(),
            spool_path,
        }))
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Open a read+seek view for the decoder.
    pub fn reader(self: &Arc<Self>) -> std::io::Result<BufferReader> {
        let file = OpenOptions::new().read(true).open(&self.spool_path)?;
        Ok(BufferReader {
            shared: Arc::clone(self),
            file,
            pos: 0,
            logged_wait: false,
        })
    }

    pub fn status(&self) -> BufferStatus {
        self.lock().status.clone()
    }

    /// Bytes available contiguously from the reader's current position.
    pub fn ahead(&self) -> u64 {
        let st = self.lock();
        contiguous_end(&st.ranges, st.playhead).saturating_sub(st.playhead)
    }

    pub fn playhead(&self) -> u64 {
        self.lock().playhead
    }

    /// Bytes left from the reader's position to the end of the stream,
    /// when the total size is known.
    pub fn remaining(&self) -> Option<u64> {
        let st = self.lock();
        st.total.map(|t| t.saturating_sub(st.playhead))
    }

    /// Keep a fully downloaded stream as the cached `.mp4`, so a replay
    /// starts from disk. `Ok(None)` when the stream has holes or died.
    pub fn persist(&self) -> std::io::Result<Option<PathBuf>> {
        let total = {
            let st = self.lock();
            match st.total {
                Some(t)
                    if st.status == BufferStatus::Complete
                        && contiguous_end(&st.ranges, 0) >= t =>
                {
                    t
                }
                _ => return Ok(None),
            }
        };
        let part = self.spool_path.with_extension("mp4.promote");
        let dest = self.spool_path.with_extension("mp4");
        if std::fs::copy(&self.spool_path, &part)? != total {
            std::fs::remove_file(&part)?;
            return Ok(None);
        }
        std::fs::rename(&part, &dest)?;
        Ok(Some(dest))
    }

    /// Stop the fetcher and let waiting readers return EOF.
    pub fn abort(&self) {
        let mut st = self.lock();
        st.aborted = true;
        st.status = BufferStatus::Aborted;
        drop(st);
        self.cv.notify_all();
    }

    /// Block until at least `min` bytes are buffered from byte 0 (or the
    /// stream ended, failed, or the timeout elapsed). Called before handing
    /// the buffer to the UI so decoder construction reads local data
    /// instead of stalling the event loop on the network.
    pub fn wait_prefetched(&self, min: u64, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut st = self.lock();
        loop {
            let end = contiguous_end(&st.ranges, 0);
            if end >= min {
                return true;
            }
            if matches!(
                st.status,
                BufferStatus::Failed(_) | BufferStatus::Aborted | BufferStatus::Complete
            ) {
                return end >= min;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            let (guard, _) = self
                .cv
                .wait_timeout(st, left)
                .unwrap_or_else(|p| p.into_inner());
            st = guard;
        }
    }

    /// Mark the buffer failed so waiting readers and the UI see the error
    /// instead of waiting on a fetcher that will never run.
    pub fn fail(&self, msg: impl Into<String>) {
        let mut st = self.lock();
        st.status = BufferStatus::Failed(msg.into());
        drop(st);
        self.cv.notify_all();
    }
}

/// End of the available data at `pos`: if `pos` falls inside a merged
/// range, that range's end; otherwise `pos` itself.
fn contiguous_end(ranges: &BTreeMap<u64, u64>, pos: u64) -> u64 {
    match ranges.range(..=pos).next_back() {
        Some((&_start, &end)) if end > pos => end,
        _ => pos,
    }
}

/// Read+Seek view of a `StreamBuffer` for the decoder. Reads local spool
/// data only; waits (bounded slices) when the fetcher has not caught up.
pub struct BufferReader {
    shared: Arc<StreamBuffer>,
    file: File,
    pos: u64,
    logged_wait: bool,
}

impl BufferReader {
    fn log_slow(&mut self, begin: Instant, what: &str) {
        if begin.elapsed() > Duration::from_millis(50) && !self.logged_wait {
            self.logged_wait = true;
            logging::audio(format!(
                "reader {what} took {} ms at byte {}",
                begin.elapsed().as_millis(),
                self.pos
            ));
        }
    }

    /// Block until the total stream size is known (or the stream dies).
    fn wait_total(&mut self) -> Option<u64> {
        loop {
            let mut st = self.shared.lock();
            if let Some(total) = st.total {
                return Some(total);
            }
            match st.status {
                BufferStatus::Failed(_) | BufferStatus::Aborted => return None,
                _ => {}
            }
            // Make sure the fetcher is working on the start of the stream.
            if st.fetch_pos > st.playhead {
                st.fetch_pos = st.playhead;
            }
            self.shared.cv.notify_all();
            let (_guard, _) = self
                .shared
                .cv
                .wait_timeout(st, Duration::from_millis(200))
                .unwrap_or_else(|p| p.into_inner());
        }
    }
}

impl Read for BufferReader {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        enum Step {
            Read(usize),
            Eof,
            Failed(String),
            Wait,
        }
        let begin = Instant::now();
        loop {
            let step = {
                let mut st = self.shared.lock();
                st.playhead = self.pos;
                match st.ranges.range(..=self.pos).next_back() {
                    Some((&_start, &end)) if end > self.pos => {
                        Step::Read((end - self.pos).min(out.len() as u64) as usize)
                    }
                    _ => match &st.status {
                        BufferStatus::Failed(msg) => Step::Failed(msg.clone()),
                        BufferStatus::Aborted => Step::Eof,
                        // Complete means the fetcher is gone: a position
                        // inside total but outside any downloaded range is
                        // a hole only a fresh stream can serve.
                        BufferStatus::Complete => match st.total {
                            Some(total) if self.pos < total => Step::Failed(format!(
                                "stream region at byte {} unavailable",
                                self.pos
                            )),
                            _ => Step::Eof,
                        },
                        _ => {
                            // Nudge the fetcher toward us, then wait a
                            // slice. The UI shows Buffering meanwhile.
                            if st.fetch_pos > self.pos {
                                st.fetch_pos = self.pos;
                            }
                            self.shared.cv.notify_all();
                            let _ = self
                                .shared
                                .cv
                                .wait_timeout(st, Duration::from_millis(100))
                                .unwrap_or_else(|p| p.into_inner());
                            Step::Wait
                        }
                    },
                }
            };
            match step {
                Step::Read(n) => {
                    self.file.seek(SeekFrom::Start(self.pos))?;
                    let read = self.file.read(&mut out[..n])?;
                    self.pos += read as u64;
                    self.log_slow(begin, "range read");
                    return Ok(read);
                }
                Step::Eof => return Ok(0),
                Step::Failed(msg) => {
                    return Err(std::io::Error::other(format!("stream failed: {msg}")));
                }
                Step::Wait => self.log_slow(begin, "waiting for data"),
            }
        }
    }
}

impl Seek for BufferReader {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let target = match pos {
            SeekFrom::Start(n) => n,
            SeekFrom::Current(off) => {
                let cur = self.pos as i64 + off;
                if cur < 0 {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "seek before start",
                    ));
                }
                cur as u64
            }
            SeekFrom::End(off) => {
                let total = self
                    .wait_total()
                    .ok_or_else(|| std::io::Error::other("seek from end: stream size unknown"))?;
                let cur = total as i64 + off;
                if cur < 0 {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "seek before start",
                    ));
                }
                cur as u64
            }
        };
        self.pos = target;
        {
            let mut st = self.shared.lock();
            st.playhead = target;
            st.fetch_pos = target;
            st.seek_gen += 1;
        }
        self.shared.cv.notify_all();
        Ok(target)
    }
}

/// Producer side of a `StreamBuffer`: owned by the fetch task, which asks
/// for the next task, downloads it, and writes it back.
pub struct Fetcher {
    shared: Arc<StreamBuffer>,
    file: File,
}

impl Fetcher {
    pub fn open(shared: &Arc<StreamBuffer>) -> std::io::Result<Self> {
        let file = OpenOptions::new().write(true).open(&shared.spool_path)?;
        Ok(Self {
            shared: Arc::clone(shared),
            file,
        })
    }

    pub fn seek_generation(&self) -> u64 {
        self.shared.lock().seek_gen
    }

    /// True when the download of `task` is no longer worth finishing: the
    /// buffer was dropped, or a seek moved somewhere it cannot serve.
    pub fn should_abandon(&self, task: FetchTask, generation: u64) -> bool {
        let st = self.shared.lock();
        if st.aborted {
            return true;
        }
        if st.seek_gen == generation {
            return false;
        }
        let at = st.playhead;
        let buffered = st
            .ranges
            .range(..=at)
            .next_back()
            .is_some_and(|(_, &e)| e > at);
        !buffered && (at < task.start || at > task.end)
    }

    /// Next range to fetch, or None when there is nothing to do now:
    /// already `max_ahead` bytes ahead of the playhead, complete, aborted
    /// or failed. Call `wait_for_work` before asking again.
    pub fn next_task(&mut self, max_ahead: u64) -> Option<FetchTask> {
        let mut st = self.shared.lock();
        if st.aborted
            || matches!(st.status, BufferStatus::Failed(_))
            || st.status == BufferStatus::Reconnecting
        {
            return None;
        }
        // Skip ranges already present (e.g. after seeking back).
        let end = contiguous_end(&st.ranges, st.fetch_pos);
        if end > st.fetch_pos {
            st.fetch_pos = end;
        }
        if let Some(total) = st.total {
            if st.fetch_pos >= total {
                // The tail is in, but a forward seek may have left a hole.
                let gap = contiguous_end(&st.ranges, 0);
                if gap >= total {
                    st.status = BufferStatus::Complete;
                    drop(st);
                    self.shared.cv.notify_all();
                    return None;
                }
                st.fetch_pos = gap;
            }
        }
        if st.fetch_pos > st.playhead.saturating_add(max_ahead) {
            return None;
        }
        let start = st.fetch_pos;
        let end = match st.total {
            Some(total) => (start + CHUNK - 1).min(total - 1),
            None => start + CHUNK - 1,
        };
        Some(FetchTask { start, end })
    }

    /// Record downloaded bytes and advance the fetch cursor.
    pub fn write(&mut self, task: FetchTask, data: &[u8]) -> std::io::Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        let len = (data.len() as u64).min(task.len());
        self.file.seek(SeekFrom::Start(task.start))?;
        self.file.write_all(&data[..len as usize])?;
        self.file.flush()?;
        let mut st = self.shared.lock();
        let mut start = task.start;
        let mut end = task.start + len;
        // Merge with the range before and any ranges after, so the map
        // stays a set of disjoint [start, end) ranges.
        if let Some((&s, &e)) = st.ranges.range(..=start).next_back() {
            if e >= start {
                start = s;
                end = end.max(e);
                st.ranges.remove(&s);
            }
        }
        loop {
            let next = st.ranges.range(start..).next().map(|(&s, &e)| (s, e));
            match next {
                Some((s, e)) if s <= end => {
                    st.ranges.remove(&s);
                    end = end.max(e);
                }
                _ => break,
            }
        }
        st.ranges.insert(start, end);
        st.fetch_pos = st.fetch_pos.max(task.start + len);
        if let Some(total) = st.total {
            if contiguous_end(&st.ranges, 0) >= total {
                st.status = BufferStatus::Complete;
            }
        }
        drop(st);
        self.shared.cv.notify_all();
        Ok(())
    }

    /// A 403/expiry was seen; the caller is re-resolving the URL.
    pub fn set_reconnecting(&self) {
        let mut st = self.shared.lock();
        st.status = BufferStatus::Reconnecting;
        drop(st);
        self.shared.cv.notify_all();
    }

    /// A fresh URL is in hand; fetching resumes.
    pub fn set_filling(&self) {
        let mut st = self.shared.lock();
        if st.status == BufferStatus::Reconnecting {
            st.status = BufferStatus::Filling;
        }
        drop(st);
        self.shared.cv.notify_all();
    }

    pub fn set_total(&self, total: u64) {
        let mut st = self.shared.lock();
        st.total = Some(total);
    }

    pub fn fail(&self, msg: impl Into<String>) {
        self.shared.fail(msg);
    }

    pub fn is_finished(&self) -> bool {
        let st = self.shared.lock();
        matches!(
            st.status,
            BufferStatus::Complete | BufferStatus::Failed(_) | BufferStatus::Aborted
        )
    }

    /// Sleep until something may have changed (bounded by `timeout`).
    pub fn wait_for_work(&self, timeout: Duration) {
        let st = self.shared.lock();
        let _ = self
            .shared
            .cv
            .wait_timeout(st, timeout)
            .unwrap_or_else(|p| p.into_inner());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_spool(tag: &str) -> PathBuf {
        std::env::temp_dir()
            .join(format!("oopylo-stream-test-{}-{tag}", std::process::id()))
            .join("spool.bin")
    }

    fn feed(fetcher: &mut Fetcher, bytes: &[u8]) {
        let task = fetcher.next_task(u64::MAX).expect("task available");
        let take = (bytes.len() as u64).min(task.len()) as usize;
        fetcher.write(task, &bytes[..take]).unwrap();
    }

    #[test]
    fn hole_left_by_forward_seek_is_refilled_before_complete() {
        let path = temp_spool("hole-refill");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        let buf = StreamBuffer::create(path.clone()).unwrap();
        let mut fetcher = Fetcher::open(&buf).unwrap();
        let chunk = vec![7u8; CHUNK as usize];
        fetcher.set_total(3 * CHUNK);
        feed(&mut fetcher, &chunk);
        let mut reader = buf.reader().unwrap();
        reader.seek(SeekFrom::Start(2 * CHUNK)).unwrap();
        feed(&mut fetcher, &chunk);
        assert_ne!(buf.status(), BufferStatus::Complete);
        assert!(buf.persist().unwrap().is_none());
        let task = fetcher.next_task(u64::MAX).expect("gap task");
        assert_eq!(task.start, CHUNK);
        fetcher.write(task, &chunk).unwrap();
        assert_eq!(buf.status(), BufferStatus::Complete);
        assert!(buf.persist().unwrap().is_some());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn reader_sees_written_ranges_and_eof() {
        let path = temp_spool("basic");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        let buf = StreamBuffer::create(path.clone()).unwrap();
        let mut fetcher = Fetcher::open(&buf).unwrap();
        fetcher.set_total(10);
        feed(&mut fetcher, b"0123456789");
        let mut reader = buf.reader().unwrap();
        let mut out = [0u8; 4];
        reader.read_exact(&mut out).unwrap();
        assert_eq!(&out, b"0123");
        let mut rest = Vec::new();
        reader.read_to_end(&mut rest).unwrap();
        assert_eq!(rest, b"456789");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn seek_retargets_fetcher() {
        let path = temp_spool("seek");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        let buf = StreamBuffer::create(path.clone()).unwrap();
        let mut fetcher = Fetcher::open(&buf).unwrap();
        fetcher.set_total(100);
        feed(&mut fetcher, &[7u8; 100]);
        let mut reader = buf.reader().unwrap();
        reader.seek(SeekFrom::Start(50)).unwrap();
        assert_eq!(buf.playhead(), 50);
        let mut one = [0u8; 1];
        reader.read_exact(&mut one).unwrap();
        assert_eq!(one[0], 7);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn failure_reaches_reader_as_error() {
        let path = temp_spool("fail");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        let buf = StreamBuffer::create(path.clone()).unwrap();
        let fetcher = Fetcher::open(&buf).unwrap();
        fetcher.fail("boom");
        let mut reader = buf.reader().unwrap();
        let mut out = [0u8; 4];
        let err = reader.read(&mut out).unwrap_err();
        assert!(err.to_string().contains("boom"), "{err}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn ahead_and_abort() {
        let path = temp_spool("ahead");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        let buf = StreamBuffer::create(path.clone()).unwrap();
        let mut fetcher = Fetcher::open(&buf).unwrap();
        fetcher.set_total(20);
        feed(&mut fetcher, &[1u8; 20]);
        assert_eq!(buf.ahead(), 20);
        buf.abort();
        assert_eq!(buf.status(), BufferStatus::Aborted);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn ranges_merge_across_gaps() {
        let path = temp_spool("merge");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        let buf = StreamBuffer::create(path.clone()).unwrap();
        let mut fetcher = Fetcher::open(&buf).unwrap();
        fetcher
            .write(FetchTask { start: 0, end: 9 }, &[1u8; 10])
            .unwrap();
        fetcher
            .write(FetchTask { start: 20, end: 29 }, &[2u8; 10])
            .unwrap();
        assert_eq!(
            {
                let st = buf.lock();
                st.ranges.clone()
            },
            BTreeMap::from([(0, 10), (20, 30)])
        );
        fetcher
            .write(FetchTask { start: 10, end: 19 }, &[3u8; 10])
            .unwrap();
        assert_eq!(
            {
                let st = buf.lock();
                st.ranges.clone()
            },
            BTreeMap::from([(0, 30)])
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}

/// End-to-end harness: the real `StreamBuffer`/`Fetcher`/`BufferReader`
/// against a local HTTP range server that injects the faults the CDN shows.
#[cfg(test)]
mod harness {
    use super::*;
    use crate::test_http::{get_range, Faults, TestServer};
    use std::sync::atomic::{AtomicU32, Ordering};

    fn body(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * 7 % 251) as u8).collect()
    }

    fn temp_spool(tag: &str) -> PathBuf {
        std::env::temp_dir()
            .join(format!(
                "oopylo-stream-harness-{}-{tag}",
                std::process::id()
            ))
            .join("spool.bin")
    }

    /// Drive the fetcher the way `provider::fetch_stream` does, but
    /// synchronously and with a fake URL re-resolution (the harness server
    /// clears one-shot faults, so "resolving" just means trying again).
    fn spawn_fetcher(
        addr: String,
        buf: Arc<StreamBuffer>,
        resolves: Arc<AtomicU32>,
    ) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || {
            let mut fetcher = Fetcher::open(&buf).unwrap();
            let mut iterations = 0u32;
            loop {
                iterations += 1;
                if iterations > 10_000 {
                    break;
                }
                if fetcher.is_finished() {
                    break;
                }
                let Some(task) = fetcher.next_task(u64::MAX) else {
                    fetcher.wait_for_work(Duration::from_millis(10));
                    continue;
                };
                match get_range(&addr, task.start, task.end) {
                    Ok((206, total, data)) if !data.is_empty() => {
                        if let Some(total) = total {
                            fetcher.set_total(total);
                        }
                        fetcher.write(task, &data).unwrap();
                    }
                    Ok((416, _, _)) => fetcher.set_total(task.start),
                    Ok((401 | 403 | 410, _, _)) => {
                        // URL expired: re-resolve, then retry.
                        fetcher.set_reconnecting();
                        resolves.fetch_add(1, Ordering::Relaxed);
                        fetcher.set_filling();
                    }
                    Ok(_) | Err(_) => fetcher.wait_for_work(Duration::from_millis(10)),
                }
            }
        })
    }

    fn wait_for<F: Fn() -> bool>(what: &str, f: F) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if f() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("timed out waiting for {what}");
    }

    fn read_all(reader: &mut BufferReader, expect: usize) -> Vec<u8> {
        let mut out = vec![0u8; expect];
        let mut got = 0;
        while got < expect {
            match reader.read(&mut out[got..]) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(e) => panic!("read failed at {got}: {e}"),
            }
        }
        out.truncate(got);
        out
    }

    #[test]
    fn harness_new_reader_reads_locally_while_old_reader_blocks() {
        let data = body(512 * 1024);
        let server = TestServer::start(data.clone());
        server.set_faults(Faults {
            latency: Duration::from_millis(300),
            ..Default::default()
        });
        let path = temp_spool("harness-local");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        let buf = StreamBuffer::create(path.clone()).unwrap();
        let resolves = Arc::new(AtomicU32::new(0));
        let fetcher = spawn_fetcher(server.addr.clone(), Arc::clone(&buf), resolves);
        // Wait until the background fetcher has data ahead of the reader.
        wait_for("prefetched data", || buf.ahead() >= 64 * 1024);
        let mut reader = buf.reader().unwrap();
        let started = Instant::now();
        let mut chunk = [0u8; 4096];
        reader.read_exact(&mut chunk).unwrap();
        let local = started.elapsed();
        assert!(
            local < Duration::from_millis(200),
            "reader must not do network I/O (took {local:?})"
        );
        // The old design fetched inline inside read(): same server, same
        // latency, but the call itself blocks for the full round trip.
        let started = Instant::now();
        let _ = get_range(&server.addr, 0, 4095).unwrap();
        let inline = started.elapsed();
        assert!(
            inline >= Duration::from_millis(250),
            "old inline read should block on the network (took {inline:?})"
        );
        buf.abort();
        let _ = fetcher.join();
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn harness_recovers_from_403_by_resolving_again() {
        // Inject a one-shot 403 on the very first range (start >= 0), then
        // clear the fault so the retry after "re-resolve" succeeds. This is
        // independent of CHUNK size: any body length exercises recovery.
        let data = body(300 * 1024);
        let server = TestServer::start(data.clone());
        server.set_faults(Faults {
            status_after: Some((0, 403)),
            once: true,
            ..Default::default()
        });
        let path = temp_spool("harness-403");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        let buf = StreamBuffer::create(path.clone()).unwrap();
        let resolves = Arc::new(AtomicU32::new(0));
        let fetcher = spawn_fetcher(server.addr.clone(), Arc::clone(&buf), Arc::clone(&resolves));
        wait_for("stream complete", || {
            matches!(buf.status(), BufferStatus::Complete)
        });
        let mut reader = buf.reader().unwrap();
        let got = read_all(&mut reader, data.len());
        assert_eq!(got, data, "every byte must survive the 403 recovery");
        assert!(
            resolves.load(Ordering::Relaxed) >= 1,
            "URL was re-resolved (got {})",
            resolves.load(Ordering::Relaxed)
        );
        let _ = fetcher.join();
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn harness_recovers_from_truncated_body_and_drop() {
        let data = body(200 * 1024);
        let server = TestServer::start(data.clone());
        server.set_faults(Faults {
            truncate_after: Some(0),
            once: true,
            ..Default::default()
        });
        let path = temp_spool("harness-truncate");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        let buf = StreamBuffer::create(path.clone()).unwrap();
        let resolves = Arc::new(AtomicU32::new(0));
        let fetcher = spawn_fetcher(server.addr.clone(), Arc::clone(&buf), resolves);
        wait_for("stream complete after truncation", || {
            matches!(buf.status(), BufferStatus::Complete)
        });
        let mut reader = buf.reader().unwrap();
        let got = read_all(&mut reader, data.len());
        assert_eq!(got, data);
        let _ = fetcher.join();
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn harness_seek_retargets_and_reads_local() {
        let data = body(400 * 1024);
        let server = TestServer::start(data.clone());
        let path = temp_spool("harness-seek");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        let buf = StreamBuffer::create(path.clone()).unwrap();
        let resolves = Arc::new(AtomicU32::new(0));
        let fetcher = spawn_fetcher(server.addr.clone(), Arc::clone(&buf), resolves);
        wait_for("some data", || buf.ahead() >= 128 * 1024);
        let mut reader = buf.reader().unwrap();
        reader.seek(SeekFrom::Start(200 * 1024)).unwrap();
        wait_for("data at seek target", || buf.ahead() >= 16 * 1024);
        let mut probe = [0u8; 16];
        reader.read_exact(&mut probe).unwrap();
        assert_eq!(&probe[..], &data[200 * 1024..200 * 1024 + 16]);
        buf.abort();
        let _ = fetcher.join();
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
