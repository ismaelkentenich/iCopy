//! Downloads to <file>.part, resuming whatever was already on disk (Range).
use reqwest::blocking::Client;
use reqwest::StatusCode;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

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

fn disk(e: std::io::Error) -> DownloadError {
    DownloadError::Disk(e.to_string())
}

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
    let synced = lines.next().and_then(|l| l.trim().parse().ok()).unwrap_or(0);
    Some((identity, synced))
}

fn write_meta(part: &Path, identity: &str, synced: u64) -> Result<(), DownloadError> {
    let mut f = std::fs::File::create(meta_path(part)).map_err(disk)?;
    writeln!(f, "{identity}\n{synced}").map_err(disk)?;
    f.sync_all().map_err(disk)
}

/// Flushes `.part` to disk and records how much is written; on failure, `.meta` keeps a smaller (safe) value.
fn sync_file(file: &std::fs::File, part: &Path, identity: &str, written: u64) -> Result<(), DownloadError> {
    file.sync_all().map_err(disk)?;
    write_meta(part, identity, written)
}

fn content_range_start(v: &str) -> Option<u64> {
    v.strip_prefix("bytes ")?.split('-').next()?.parse().ok()
}

/// Leaves `size` bytes downloaded from `url` in `part`, resuming if matching content
/// (`identity`, recorded in `<part>.meta`) already exists; otherwise starts from scratch.
pub fn download(client: &Client, url: &str, part: &Path, size: u64, identity: &str, cancel: &AtomicBool) -> Result<(), DownloadError> {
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
    let mut resp = req.send().map_err(|e| DownloadError::Transient(format!("connection: {e}")))?;
    let append = match resp.status() {
        StatusCode::PARTIAL_CONTENT => {
            let start = resp
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(content_range_start);
            if start != Some(have) {
                delete_part(part);
                return Err(DownloadError::Transient("server returned unexpected range; restarting".into()));
            }
            true
        }
        StatusCode::OK => false,
        StatusCode::RANGE_NOT_SATISFIABLE => {
            delete_part(part);
            return Err(DownloadError::Transient("range not satisfiable; restarting".into()));
        }
        s if s == StatusCode::UNAUTHORIZED || s == StatusCode::FORBIDDEN || s == StatusCode::NOT_FOUND || s == StatusCode::GONE => {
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
        OpenOptions::new().create(true).write(true).truncate(true).open(part)
    }
    .map_err(disk)?;
    let mut written = if append { have } else { 0 };
    let mut unsynced = 0u64;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = sync_file(&file, part, identity, written);
            return Err(DownloadError::Cancelled);
        }
        let n = match resp.read(&mut buf) {
            Ok(n) => n,
            Err(e) => {
                let _ = sync_file(&file, part, identity, written);
                return Err(DownloadError::Transient(format!("read: {e}")));
            }
        };
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(disk)?;
        written += n as u64;
        BYTES_RECEIVED.fetch_add(n as u64, Ordering::Relaxed);
        unsynced += n as u64;
        if cancel.load(Ordering::Relaxed) {
            let _ = sync_file(&file, part, identity, written);
            return Err(DownloadError::Cancelled);
        }
        if unsynced >= SYNC_EVERY {
            sync_file(&file, part, identity, written)?;
            unsynced = 0;
        }
    }
    sync_file(&file, part, identity, written)?;
    let final_len = std::fs::metadata(part).map_err(disk)?.len();
    if final_len != size {
        return Err(DownloadError::Transient(format!("incomplete download: {final_len} of {size} bytes")));
    }
    Ok(())
}
