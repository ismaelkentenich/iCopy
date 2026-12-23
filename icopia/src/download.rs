//! Downloads to <file>.part, resuming whatever was already on disk (Range).
use reqwest::blocking::Client;
use reqwest::StatusCode;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq)]
pub enum DownloadError {
    /// 401/403/404/410: must request fresh download URLs from iCloud.
    UrlExpired(u16),
    Transient(String),
    Disk(String),
    Cancelled,
}

impl std::fmt::Display for DownloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DownloadError::UrlExpired(c) => write!(f, "download link expired (HTTP {c})"),
            DownloadError::Transient(m) => write!(f, "network error: {m}"),
            DownloadError::Disk(m) => write!(f, "disk error: {m}"),
            DownloadError::Cancelled => write!(f, "cancelled"),
        }
    }
}

/// Bytes received by this process since startup (used by the tray to compute speed).
pub static BYTES_RECEIVED: AtomicU64 = AtomicU64::new(0);

static ACTIVE_READERS: AtomicUsize = AtomicUsize::new(0);

/// Download reader threads currently alive (including ones abandoned after a pause or timeout that
/// are still unblocking). Exposed for diagnostics and tests.
pub fn active_readers() -> usize {
    ACTIVE_READERS.load(Ordering::Relaxed)
}

struct ReaderGuard;

impl ReaderGuard {
    fn new() -> Self {
        ACTIVE_READERS.fetch_add(1, Ordering::Relaxed);
        ReaderGuard
    }
}

impl Drop for ReaderGuard {
    fn drop(&mut self) {
        ACTIVE_READERS.fetch_sub(1, Ordering::Relaxed);
    }
}

fn disk(e: std::io::Error) -> DownloadError {
    DownloadError::Disk(e.to_string())
}

/// Maximum time a socket may stay open without delivering any bytes before timing out.
pub const READ_TIMEOUT: Duration = Duration::from_secs(30);

pub fn client() -> Client {
    Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .user_agent("icopia/0.1")
        .build()
        .expect("failed to build HTTP client")
}

pub fn part_path(final_path: &Path) -> PathBuf {
    let mut s = final_path.as_os_str().to_owned();
    s.push(".part");
    PathBuf::from(s)
}

/// How often downloaded bytes are flushed to disk and recorded in `.meta`.
pub const SYNC_EVERY: u64 = 16 * 1024 * 1024;

/// `<file>.part.meta`: 1st line, content identity ("size:checksum");
/// 2nd line, how many bytes of `.part` are known to be on disk (`sync_all`).
pub fn meta_path(part: &Path) -> PathBuf {
    let mut s = part.as_os_str().to_owned();
    s.push(".meta");
    PathBuf::from(s)
}

/// Removes `.part` and its `.meta` (missing files are ignored).
pub fn delete_part(part: &Path) {
    let _ = std::fs::remove_file(part);
    let _ = std::fs::remove_file(meta_path(part));
}

/// (identity, synced bytes). Without a valid second line, assumes nothing is synced.
fn read_meta(part: &Path) -> Option<(String, u64)> {
    let text = std::fs::read_to_string(meta_path(part)).ok()?;
    let mut lines = text.lines();
    let identity = lines.next()?.to_string();
    let synced = lines
        .next()
        .and_then(|l| l.trim().parse().ok())
        .unwrap_or(0);
    Some((identity, synced))
}

fn write_meta(part: &Path, identity: &str, synced: u64) -> Result<(), DownloadError> {
    let mut f = std::fs::File::create(meta_path(part)).map_err(disk)?;
    writeln!(f, "{identity}\n{synced}").map_err(disk)?;
    f.sync_all().map_err(disk)
}

/// Flushes `.part` to disk and records how much is written; on failure, `.meta` keeps a smaller (safe) value.
fn sync_file(
    file: &std::fs::File,
    part: &Path,
    identity: &str,
    written: u64,
) -> Result<(), DownloadError> {
    file.sync_all().map_err(disk)?;
    write_meta(part, identity, written)
}

fn content_range_start(v: &str) -> Option<u64> {
    v.strip_prefix("bytes ")?.split('-').next()?.parse().ok()
}

/// Leaves `size` bytes downloaded from `url` in `part`, resuming if matching content
/// (`identity`, recorded in `<part>.meta`) already exists; otherwise starts from scratch.
pub fn download(
    client: &Client,
    url: &str,
    part: &Path,
    size: u64,
    identity: &str,
    cancel: &AtomicBool,
) -> Result<(), DownloadError> {
    download_with_progress(
        client,
        url,
        part,
        size,
        identity,
        cancel,
        READ_TIMEOUT,
        None,
    )
}

/// Like [`download`], with an explicit per-read idle timeout (`read_timeout`) so stalled
/// connections cannot block workers indefinitely and cancellation responds within ~100 ms.
pub fn download_with_read_timeout(
    client: &Client,
    url: &str,
    part: &Path,
    size: u64,
    identity: &str,
    cancel: &AtomicBool,
    read_timeout: Duration,
) -> Result<(), DownloadError> {
    download_with_progress(
        client,
        url,
        part,
        size,
        identity,
        cancel,
        read_timeout,
        None,
    )
}

/// Like [`download_with_read_timeout`], invoking `on_bytes(written, total_size)` periodically
/// (at most every 250 ms) as bytes stream in, so the UI stays live during large downloads.
#[allow(clippy::too_many_arguments)]
pub fn download_with_progress(
    client: &Client,
    url: &str,
    part: &Path,
    size: u64,
    identity: &str,
    cancel: &AtomicBool,
    read_timeout: Duration,
    on_bytes: Option<&dyn Fn(u64, u64)>,
) -> Result<(), DownloadError> {
    let mut have = std::fs::metadata(part).map(|m| m.len()).unwrap_or(0);
    match read_meta(part) {
        Some((id, synced)) if id == identity && have <= size => {
            // After a power loss, unsynced bytes may be garbage (e.g. zeros): discard them.
            if have > synced {
                let f = OpenOptions::new().write(true).open(part).map_err(disk)?;
                f.set_len(synced).map_err(disk)?;
                f.sync_all().map_err(disk)?;
                have = synced;
            }
        }
        _ => {
            if part.exists() {
                std::fs::remove_file(part).map_err(disk)?;
            }
            have = 0;
        }
    }
    if have == 0 {
        write_meta(part, identity, 0)?;
    }
    if have == size && size > 0 {
        return Ok(());
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(DownloadError::Cancelled);
    }
    let seconds = 120 + size.saturating_sub(have) / (256 * 1024);
    let mut req = client.get(url).timeout(Duration::from_secs(seconds));
    if have > 0 {
        req = req.header(reqwest::header::RANGE, format!("bytes={have}-"));
    }
    let mut resp = req.send().map_err(|e| {
        if cancel.load(Ordering::Relaxed) {
            DownloadError::Cancelled
        } else {
            DownloadError::Transient(format!("connection: {e}"))
        }
    })?;
    let append = match resp.status() {
        StatusCode::PARTIAL_CONTENT => {
            let start = resp
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(content_range_start);
            if start != Some(have) {
                delete_part(part);
                return Err(DownloadError::Transient(
                    "server returned unexpected range; restarting".into(),
                ));
            }
            true
        }
        StatusCode::OK => false,
        StatusCode::RANGE_NOT_SATISFIABLE => {
            delete_part(part);
            return Err(DownloadError::Transient(
                "range not satisfiable; restarting".into(),
            ));
        }
        s if s == StatusCode::UNAUTHORIZED
            || s == StatusCode::FORBIDDEN
            || s == StatusCode::NOT_FOUND
            || s == StatusCode::GONE =>
        {
            return Err(DownloadError::UrlExpired(s.as_u16()));
        }
        s => return Err(DownloadError::Transient(format!("HTTP {}", s.as_u16()))),
    };
    if !append {
        write_meta(part, identity, 0)?;
    }
    let mut file = if append {
        OpenOptions::new().append(true).open(part)
    } else {
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(part)
    }
    .map_err(disk)?;
    let mut written = if append { have } else { 0 };
    let mut unsynced = 0u64;
    let (tx, rx) = mpsc::sync_channel::<Result<Vec<u8>, std::io::Error>>(4);
    // One short-lived reader thread per download. When the consumer returns early (pause, timeout,
    // error) it drops `rx`: the reader exits at its next `send`, or when its blocked `read` returns
    // (data, EOF, connection reset, or the per-request timeout set above, which bounds its lifetime).
    let guard = ReaderGuard::new();
    std::thread::spawn(move || {
        let _guard = guard;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match resp.read(&mut buf) {
                Ok(0) => {
                    let _ = tx.send(Ok(Vec::new()));
                    break;
                }
                Ok(n) => {
                    if tx.send(Ok(buf[..n].to_vec())).is_err() {
                        break;
                    }
                }
                Err(e) => {
                    let _ = tx.send(Err(e));
                    break;
                }
            }
        }
    });
    let poll_step = read_timeout
        .min(Duration::from_millis(100))
        .max(Duration::from_millis(10));
    let mut last_data = Instant::now();
    let mut last_report = Instant::now() - Duration::from_secs(1);
    if let Some(cb) = on_bytes {
        if written > 0 {
            cb(written, size);
            last_report = Instant::now();
        }
    }
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = sync_file(&file, part, identity, written);
            return Err(DownloadError::Cancelled);
        }
        match rx.recv_timeout(poll_step) {
            Ok(Ok(chunk)) if chunk.is_empty() => break,
            Ok(Ok(chunk)) => {
                last_data = Instant::now();
                file.write_all(&chunk).map_err(disk)?;
                let n = chunk.len() as u64;
                written += n;
                BYTES_RECEIVED.fetch_add(n, Ordering::Relaxed);
                unsynced += n;
                if let Some(cb) = on_bytes {
                    if last_report.elapsed() >= Duration::from_millis(250) {
                        last_report = Instant::now();
                        cb(written, size);
                    }
                }
                if unsynced >= SYNC_EVERY {
                    sync_file(&file, part, identity, written)?;
                    unsynced = 0;
                }
            }
            Ok(Err(e)) => {
                let _ = sync_file(&file, part, identity, written);
                if cancel.load(Ordering::Relaxed) {
                    return Err(DownloadError::Cancelled);
                }
                return Err(DownloadError::Transient(format!("read: {e}")));
            }
            Err(RecvTimeoutError::Timeout) => {
                if cancel.load(Ordering::Relaxed) {
                    let _ = sync_file(&file, part, identity, written);
                    return Err(DownloadError::Cancelled);
                }
                if last_data.elapsed() >= read_timeout {
                    let _ = sync_file(&file, part, identity, written);
                    return Err(DownloadError::Transient(format!(
                        "read timed out after {}s without data",
                        read_timeout.as_secs()
                    )));
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                let _ = sync_file(&file, part, identity, written);
                return Err(DownloadError::Transient(
                    "download reader disconnected".into(),
                ));
            }
        }
    }
    sync_file(&file, part, identity, written)?;
    let final_len = std::fs::metadata(part).map_err(disk)?.len();
    if final_len != size {
        return Err(DownloadError::Transient(format!(
            "incomplete download: {final_len} of {size} bytes"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    /// Tests that look at the global reader counter must not overlap.
    static SERIAL: Mutex<()> = Mutex::new(());

    /// Waits for the condition itself, not a fixed time: a busy machine only makes it slower.
    fn wait_for_readers(count: usize, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        while active_readers() != count && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        active_readers() == count
    }

    fn wait_until_no_readers() -> bool {
        wait_for_readers(0, Duration::from_secs(3))
    }

    /// Spawns a local server that sends HTTP 200 headers + `prefix` bytes, then keeps the
    /// TCP connection open without sending more data until `release` is set.
    fn stalled_server(total_len: usize, prefix: &'static [u8], release: Arc<AtomicBool>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut req_buf = [0u8; 1024];
                let _ = stream.read(&mut req_buf);
                let headers = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {total_len}\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(headers.as_bytes());
                let _ = stream.write_all(prefix);
                let _ = stream.flush();
                // Safety net only: tests set `release`.
                let deadline = Instant::now() + Duration::from_secs(30);
                while !release.load(Ordering::Relaxed) && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        });
        format!("http://{addr}/stalled")
    }

    #[test]
    fn stalled_connection_hits_read_timeout_and_preserves_partial_bytes() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let release = Arc::new(AtomicBool::new(false));
        let url = stalled_server(10_000, b"hello", release.clone());
        let dir = tempfile::tempdir().unwrap();
        let part = dir.path().join("video.mov.part");
        let http = client();
        let cancel = AtomicBool::new(false);

        let started = Instant::now();
        let err = download_with_read_timeout(
            &http,
            &url,
            &part,
            10_000,
            "10000:chk",
            &cancel,
            Duration::from_millis(200),
        )
        .unwrap_err();
        release.store(true, Ordering::Relaxed);

        assert!(
            started.elapsed() < Duration::from_secs(2),
            "stalled read must time out promptly: {:?}",
            started.elapsed()
        );
        assert!(
            matches!(err, DownloadError::Transient(_)),
            "expected transient timeout, got {err:?}"
        );
        assert_eq!(
            std::fs::read(&part).unwrap(),
            b"hello",
            "synced bytes before stall are preserved for resume"
        );
    }

    #[test]
    fn stalled_connection_returns_cancelled_promptly_when_paused() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let release = Arc::new(AtomicBool::new(false));
        let url = stalled_server(10_000, b"abc", release.clone());
        let dir = tempfile::tempdir().unwrap();
        let part = dir.path().join("video.mov.part");
        let http = client();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            cancel_bg.store(true, Ordering::SeqCst);
        });

        let started = Instant::now();
        let err = download_with_read_timeout(
            &http,
            &url,
            &part,
            10_000,
            "10000:chk",
            &cancel,
            Duration::from_secs(30),
        )
        .unwrap_err();
        release.store(true, Ordering::Relaxed);

        assert!(
            started.elapsed() < Duration::from_secs(1),
            "pause during stall must return promptly even with 30s read_timeout: {:?}",
            started.elapsed()
        );
        assert_eq!(err, DownloadError::Cancelled);
        // The abandoned reader thread must exit once the server closes the connection (no leak).
        assert!(
            wait_until_no_readers(),
            "reader threads still alive: {}",
            active_readers()
        );
    }

    #[test]
    fn many_concurrent_stalled_downloads_leave_no_reader_threads() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let release = Arc::new(AtomicBool::new(false));
        let dir = tempfile::tempdir().unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let mut handles = Vec::new();
        for i in 0..12 {
            let url = stalled_server(10_000, b"x", release.clone());
            let part = dir.path().join(format!("f{i}.part"));
            let cancel = cancel.clone();
            handles.push(std::thread::spawn(move || {
                let http = client();
                download_with_read_timeout(
                    &http,
                    &url,
                    &part,
                    10_000,
                    "10000:chk",
                    &cancel,
                    Duration::from_secs(30),
                )
            }));
        }
        assert!(
            wait_for_readers(12, Duration::from_secs(20)),
            "every download should be reading its open connection: {}",
            active_readers()
        );
        cancel.store(true, Ordering::SeqCst);
        for h in handles {
            assert_eq!(h.join().unwrap().unwrap_err(), DownloadError::Cancelled);
        }
        release.store(true, Ordering::Relaxed);
        assert!(
            wait_until_no_readers(),
            "reader threads leaked: {}",
            active_readers()
        );
    }
}
