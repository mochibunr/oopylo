//! Test-only HTTP range server and client for the stream harness.
//!
//! Serves an in-memory body with Range support and can inject the faults
//! the real CDN shows: added latency, a 403 after N bytes, a connection
//! drop, a 416, and a truncated body. Standard library only.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Debug, Default)]
pub struct Faults {
    /// Sleep this long before answering every request.
    pub latency: Duration,
    /// Answer `code` for requests starting at or after this byte.
    pub status_after: Option<(u64, u16)>,
    /// Close the connection without a body for requests at/after this byte.
    pub drop_after: Option<u64>,
    /// Send at most this many body bytes, then close.
    pub truncate_after: Option<u64>,
    /// Answer 416 to everything.
    pub force_416: bool,
    /// One-shot faults: cleared after the first request they hit.
    pub once: bool,
}

pub struct TestServer {
    pub addr: String,
    _body: Arc<Vec<u8>>,
    faults: Arc<Mutex<Faults>>,
    _requests: Arc<Mutex<Vec<(u64, u64)>>>,
    shutdown: Arc<AtomicBool>,
    _hits: Arc<AtomicU64>,
}

impl TestServer {
    pub fn start(body: Vec<u8>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
        let addr = listener.local_addr().unwrap().to_string();
        listener
            .set_nonblocking(true)
            .expect("nonblocking listener");
        let body = Arc::new(body);
        let faults = Arc::new(Mutex::new(Faults::default()));
        let requests: Arc<Mutex<Vec<(u64, u64)>>> = Arc::new(Mutex::new(Vec::new()));
        let shutdown = Arc::new(AtomicBool::new(false));
        let hits = Arc::new(AtomicU64::new(0));
        {
            let body = Arc::clone(&body);
            let faults = Arc::clone(&faults);
            let requests = Arc::clone(&requests);
            let shutdown = Arc::clone(&shutdown);
            let hits = Arc::clone(&hits);
            std::thread::spawn(move || {
                while !shutdown.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((sock, _)) => {
                            let body = Arc::clone(&body);
                            let faults = Arc::clone(&faults);
                            let requests = Arc::clone(&requests);
                            let hits = Arc::clone(&hits);
                            std::thread::spawn(move || {
                                let _ = serve(sock, &body, &faults, &requests, &hits);
                            });
                        }
                        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
            });
        }
        Self {
            addr,
            _body: body,
            faults,
            _requests: requests,
            shutdown,
            _hits: hits,
        }
    }

    pub fn set_faults(&self, faults: Faults) {
        *self.faults.lock().unwrap() = faults;
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
    }
}

fn serve(
    mut sock: TcpStream,
    body: &[u8],
    faults: &Mutex<Faults>,
    requests: &Mutex<Vec<(u64, u64)>>,
    hits: &AtomicU64,
) -> std::io::Result<()> {
    sock.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        match sock.read(&mut byte) {
            Ok(0) => return Ok(()),
            Ok(_) => head.push(byte[0]),
            Err(_) => return Ok(()),
        }
        if head.len() > 16 * 1024 {
            return Ok(());
        }
    }
    let text = String::from_utf8_lossy(&head).to_string();
    let mut range = (0u64, body.len().saturating_sub(1) as u64);
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("Range: bytes=") {
            let v = v.trim();
            if let Some((a, b)) = v.split_once('-') {
                let a: u64 = a.parse().unwrap_or(0);
                let b: u64 = b.parse().unwrap_or(body.len().saturating_sub(1) as u64);
                range = (a, b.min(body.len().saturating_sub(1) as u64));
            }
        } else if let Some(v) = line.strip_prefix("range: bytes=") {
            if let Some((a, b)) = v.trim().split_once('-') {
                range = (
                    a.parse().unwrap_or(0),
                    b.parse::<u64>()
                        .unwrap_or(body.len().saturating_sub(1) as u64),
                );
            }
        }
    }
    requests.lock().unwrap().push(range);
    hits.fetch_add(1, Ordering::Relaxed);
    let (latency, status, drop, truncate, force_416) = {
        let mut f = faults.lock().unwrap();
        let snapshot = (
            f.latency,
            f.status_after,
            f.drop_after,
            f.truncate_after,
            f.force_416,
        );
        if f.once {
            let hit = match f.status_after {
                Some((at, _)) => range.0 >= at,
                _ => {
                    f.drop_after.map(|at| range.0 >= at).unwrap_or(false)
                        || f.truncate_after.map(|at| range.0 >= at).unwrap_or(false)
                }
            };
            if hit {
                *f = Faults::default();
            }
        }
        snapshot
    };
    if !latency.is_zero() {
        std::thread::sleep(latency);
    }
    if force_416 || range.0 >= body.len() as u64 {
        sock.write_all(
            b"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )?;
        return Ok(());
    }
    if let Some((at, code)) = status {
        if range.0 >= at {
            let resp = format!(
                "HTTP/1.1 {code} Injected\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            sock.write_all(resp.as_bytes())?;
            return Ok(());
        }
    }
    let start = range.0 as usize;
    let mut end = (range.1 as usize + 1).min(body.len());
    if let Some(at) = truncate {
        if range.0 >= at {
            end = start + (end - start).min(1024);
        }
    }
    let chunk = &body[start..end.max(start)];
    let header = format!(
        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {}-{}/{}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
        start,
        start + chunk.len().saturating_sub(1),
        body.len(),
        chunk.len()
    );
    if let Some(at) = drop {
        if range.0 >= at {
            return Ok(());
        }
    }
    sock.write_all(header.as_bytes())?;
    sock.write_all(chunk)?;
    Ok(())
}

/// Minimal HTTP GET with a Range header; returns (status, content-range
/// total, body). Used by the fetcher thread in tests.
pub fn get_range(addr: &str, start: u64, end: u64) -> std::io::Result<(u16, Option<u64>, Vec<u8>)> {
    let mut sock = TcpStream::connect(addr)?;
    sock.set_read_timeout(Some(Duration::from_secs(5)))?;
    let req = format!(
        "GET /stream HTTP/1.1\r\nHost: {addr}\r\nRange: bytes={start}-{end}\r\nConnection: close\r\n\r\n"
    );
    sock.write_all(req.as_bytes())?;
    let mut all = Vec::new();
    sock.read_to_end(&mut all)?;
    let split = all
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| std::io::Error::other("no headers"))?;
    let head = String::from_utf8_lossy(&all[..split]).to_string();
    let body = all[split + 4..].to_vec();
    let status: u16 = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let total = head.lines().find_map(|l| {
        if l.to_ascii_lowercase().starts_with("content-range:") {
            l.rsplit('/').next().and_then(|v| v.trim().parse().ok())
        } else {
            None
        }
    });
    Ok((status, total, body))
}
