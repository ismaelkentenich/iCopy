//! Daily logs in <dest>\.icopia\logs\icopia-YYYY-MM-DD.log. Never fails.
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Maximum bytes read from the end of a log file when tailing for the UI.
const MAX_TAIL_BYTES: u64 = 64 * 1024;

pub fn write(data_dir: &Path, line: &str) {
    let dir = data_dir.join("logs");
    let _ = std::fs::create_dir_all(&dir);
    let now = chrono::Local::now();
    let name = format!("icopia-{}.log", now.format("%Y-%m-%d"));
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(name)) {
        let _ = writeln!(f, "{} {}", now.format("%H:%M:%S"), line);
    }
}

/// Largest crash log kept; past it, it starts over.
const MAX_CRASH_LOG: u64 = 256 * 1024;

/// Records every unexpected error (panic) of any thread in `path`: without a console they would be lost.
pub fn log_panics(path: PathBuf) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let big = std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_CRASH_LOG);
        let _ = path.parent().map(std::fs::create_dir_all);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).write(true).append(!big).truncate(big).open(&path) {
            let thread = std::thread::current();
            let _ = writeln!(
                f,
                "{} v{} [{}] {info}",
                chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
                env!("CARGO_PKG_VERSION"),
                thread.name().unwrap_or("?"),
            );
        }
        previous(info);
    }));
}

/// Returns the most recent `icopia-*.log` file in `<data_dir>/logs`, if any.
pub fn latest_app_log(data_dir: &Path) -> Option<PathBuf> {
    let dir = data_dir.join("logs");
    let entries = std::fs::read_dir(dir).ok()?;
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("icopia-") && n.ends_with(".log"))
        })
        .collect();
    files.sort();
    files.pop()
}

/// Reads up to the last `max_lines` lines from `path` (bounded to the last 64 KiB).
pub fn read_tail(path: &Path, max_lines: usize) -> Vec<String> {
    if max_lines == 0 {
        return Vec::new();
    }
    let Ok(mut f) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let truncated = len > MAX_TAIL_BYTES;
    if truncated && f.seek(SeekFrom::Start(len - MAX_TAIL_BYTES)).is_err() {
        return Vec::new();
    }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<String> = text.lines().map(|l| l.trim_end_matches('\r').to_string()).collect();
    // Drop the potentially partial first line when we seeked into the middle of the file.
    if truncated && !lines.is_empty() {
        lines.remove(0);
    }
    if lines.len() > max_lines {
        let start = lines.len() - max_lines;
        lines.drain(..start);
    }
    lines
}

/// Truncates a log file in place (no-op if it doesn't exist).
pub fn clear_file(path: &Path) -> std::io::Result<()> {
    if !path.exists() {
        return Ok(());
    }
    std::fs::OpenOptions::new().write(true).truncate(true).open(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_line() {
        let d = tempfile::tempdir().unwrap();
        super::write(d.path(), "hello");
        let logs: Vec<_> = std::fs::read_dir(d.path().join("logs")).unwrap().collect();
        assert_eq!(logs.len(), 1);
        let txt = std::fs::read_to_string(logs[0].as_ref().unwrap().path()).unwrap();
        assert!(txt.contains("hello"));
    }

    #[test]
    fn latest_app_log_picks_newest_date() {
        let d = tempfile::tempdir().unwrap();
        let logs = d.path().join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::write(logs.join("icopia-2026-01-01.log"), "old\n").unwrap();
        std::fs::write(logs.join("icopia-2026-12-18.log"), "new\n").unwrap();
        std::fs::write(logs.join("other.txt"), "ignore\n").unwrap();
        let latest = latest_app_log(d.path()).unwrap();
        assert_eq!(latest.file_name().unwrap().to_str().unwrap(), "icopia-2026-12-18.log");
    }

    #[test]
    fn read_tail_and_clear_work() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("test.log");
        std::fs::write(&p, "l1\nl2\nl3\nl4\nl5\n").unwrap();
        assert_eq!(read_tail(&p, 3), vec!["l3", "l4", "l5"]);
        clear_file(&p).unwrap();
        assert!(read_tail(&p, 10).is_empty());
    }
}
