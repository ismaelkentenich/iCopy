//! Saved files carry their capture date, so sorting a folder by date makes sense.
//! Only file times change, never content: a failure here is never a failure of the backup.
use crate::layout;
use crate::registry::Registry;
use anyhow::Result;
use std::fs::{File, FileTimes, Metadata, OpenOptions};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// Files saved before this existed (or found in the folder) already have their date.
pub const DONE_KEY: &str = "fechas_archivos";
/// Same for the second copy; its value is the folder it was done in.
pub const MIRROR_KEY: &str = "fechas_segunda_copia";
/// FAT only stores even seconds.
const TOLERANCE: Duration = Duration::from_secs(2);

fn time_of(date: &str) -> Option<SystemTime> {
    let d = layout::parse_date(date).ok()?;
    let (secs, nanos) = (d.timestamp(), Duration::from_nanos(d.timestamp_subsec_nanos().into()));
    let whole = Duration::from_secs(secs.unsigned_abs());
    let base = if secs < 0 { SystemTime::UNIX_EPOCH.checked_sub(whole) } else { SystemTime::UNIX_EPOCH.checked_add(whole) };
    base?.checked_add(nanos)
}

/// "Modified" and, where the system lets it be changed, "created".
fn times(modified: SystemTime, created: SystemTime) -> FileTimes {
    let t = FileTimes::new().set_modified(modified);
    #[cfg(windows)]
    let t = std::os::windows::fs::FileTimesExt::set_created(t, created);
    #[cfg(target_os = "macos")]
    let t = std::os::macos::fs::FileTimesExt::set_created(t, created);
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = created;
    t
}

fn open(path: &Path) -> std::io::Result<File> {
    let mut o = OpenOptions::new();
    o.write(true);
    // Just the attributes: works with read-only files, and nothing can be written to the photo.
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::access_mode(&mut o, windows_sys::Win32::Storage::FileSystem::FILE_WRITE_ATTRIBUTES);
    o.open(path)
}

/// Gives `path` the capture date `date` (RFC 3339).
pub fn set(path: &Path, date: &str) -> std::io::Result<()> {
    let t = time_of(date).ok_or(std::io::ErrorKind::InvalidInput)?;
    open(path)?.set_times(times(t, t))
}

/// Gives a copy the dates of its source.
pub fn copy(from: &Metadata, to: &File) -> std::io::Result<()> {
    let modified = from.modified()?;
    to.set_times(times(modified, from.created().unwrap_or(modified)))
}

/// Once per folder: capture date for every saved file that still has another one. Returns how many changed.
pub fn set_saved(root: &Path, registry: &Mutex<Registry>, key: &str, value: &str, cancel: &AtomicBool) -> Result<usize> {
    let files = {
        let reg = registry.lock().unwrap();
        if reg.read_meta(key)?.as_deref() == Some(value) {
            return Ok(0);
        }
        reg.dated_files()?
    };
    let mut changed = 0;
    for (path, size, date) in files {
        if cancel.load(Ordering::Relaxed) {
            return Ok(changed);
        }
        let path = layout::on_disk(root, &path);
        let Some(wanted) = time_of(&date) else { continue };
        // Another size: it is not the file that was saved.
        let Some(now) = std::fs::metadata(&path).ok().filter(|m| m.is_file() && m.len() == size).and_then(|m| m.modified().ok()) else { continue };
        let off = now.duration_since(wanted).unwrap_or_else(|e| e.duration());
        if off > TOLERANCE && set(&path, &date).is_ok() {
            changed += 1;
        }
    }
    // Unplugged halfway: again next time.
    if root.is_dir() {
        registry.lock().unwrap().save_meta(key, value)?;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_before_1970_and_impossible_ones_do_not_panic() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.jpg");
        std::fs::write(&p, b"x").unwrap();
        set(&p, "1965-03-02T10:00:00.5-03:00").unwrap();
        let m = std::fs::metadata(&p).unwrap().modified().unwrap();
        assert_eq!(chrono::DateTime::<chrono::Utc>::from(m).to_rfc3339(), "1965-03-02T13:00:00.500+00:00");
        let _ = set(&p, "0001-01-01T00:00:00Z");
        assert!(set(&p, "not a date").is_err());
        assert_eq!(std::fs::read(&p).unwrap(), b"x");
    }

    #[test]
    fn read_only_files_get_their_date_and_stay_read_only() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.jpg");
        std::fs::write(&p, b"x").unwrap();
        let mut perm = std::fs::metadata(&p).unwrap().permissions();
        perm.set_readonly(true);
        std::fs::set_permissions(&p, perm.clone()).unwrap();
        let r = set(&p, "2020-05-10T12:00:00-03:00");
        assert!(std::fs::metadata(&p).unwrap().permissions().readonly());
        if cfg!(windows) {
            r.unwrap();
        }
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        std::fs::set_permissions(&p, perm).unwrap();
    }
}
