//! Daily logs in <dest>\.icopia\logs\icopia-YYYY-MM-DD.log. Never fails.
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Maximum bytes read from the end of a log file when tailing for the UI.
const MAX_TAIL_BYTES: u64 = 64 * 1024;

/// Daily logs older than this are deleted when a new day starts.
const KEEP_DAYS: i64 = 60;

pub fn write(data_dir: &Path, line: &str) {
    let dir = data_dir.join("logs");
    let now = chrono::Local::now();
    let path = dir.join(format!("icopia-{}.log", now.format("%Y-%m-%d")));
    let line = format!("{} {line}\n", now.format("%H:%M:%S"));
    let append = |create| std::fs::OpenOptions::new().create(create).append(true).open(&path);
    // Usually today's file is already there: one operation per line, which matters on a network folder.
    let file = append(false).or_else(|_| {
        std::fs::create_dir_all(&dir)?;
        delete_old(data_dir, now.date_naive());
        append(true)
    });
    if let Ok(mut f) = file {
        let _ = f.write_all(line.as_bytes());
    }
}

/// Date of `icopia-YYYY-MM-DD.log`; `None` for anything else.
fn log_date(path: &Path) -> Option<chrono::NaiveDate> {
    let name = path.file_name()?.to_str()?.strip_prefix("icopia-")?.strip_suffix(".log")?;
    chrono::NaiveDate::parse_from_str(name, "%Y-%m-%d").ok()
}

fn delete_old(data_dir: &Path, today: chrono::NaiveDate) {
    for p in app_logs(data_dir) {
        if log_date(&p).is_some_and(|d| (today - d).num_days() > KEEP_DAYS) {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Daily logs, oldest first.
pub fn app_logs(data_dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(data_dir.join("logs")) else { return Vec::new() };
    let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| log_date(p).is_some()).collect();
    files.sort();
    files
}

/// Empties the log: earlier days are deleted, and today's file starts over.
pub fn clear_app_logs(data_dir: &Path) {
    let mut files = app_logs(data_dir);
    if let Some(last) = files.pop() {
        let _ = clear_file(&last);
    }
    for f in files {
        let _ = std::fs::remove_file(f);
    }
}

/// Start of the line that says which day the following ones are from.
pub const DAY_MARK: &str = "── ";

/// Last `max_lines` lines across days, each day under its date. `only_problems`: just warnings and errors.
pub fn read_recent(data_dir: &Path, max_lines: usize, only_problems: bool) -> Vec<String> {
    let mut days: Vec<Vec<String>> = Vec::new();
    let mut left = max_lines;
    for p in app_logs(data_dir).into_iter().rev() {
        if left == 0 {
            break;
        }
        let mut lines = read_tail(&p, if only_problems { usize::MAX } else { left });
        if only_problems {
            lines = problems(lines);
            lines.drain(..lines.len().saturating_sub(left));
        }
        if lines.is_empty() {
            continue;
        }
        left -= lines.len();
        let date = log_date(&p).map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default();
        lines.insert(0, format!("{DAY_MARK}{date} ──"));
        days.push(lines);
    }
    days.into_iter().rev().flatten().collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Error,
    Warning,
    Ok,
    Info,
}

/// Seriousness of a line, from the word after its date and time: a file name or a number further on says nothing.
/// `None`: it has no date of its own (continues the previous one).
pub fn level(line: &str) -> Option<Level> {
    if !line.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let mut words = line.split_whitespace().skip_while(|w| w.starts_with(|c: char| c.is_ascii_digit()));
    Some(match words.next().unwrap_or_default() {
        "ERROR" | "FAIL" | "CORRUPT" | "CRITICAL" => Level::Error,
        "WARN" | "WARNING" | "ATYPICAL" => Level::Warning,
        "RELEASE" | "RESTORE" => match words.next() {
            Some("error:") => Level::Error,
            Some("excluded") => Level::Warning,
            _ => Level::Info,
        },
        "OK" => Level::Ok,
        _ => Level::Info,
    })
}

/// Warnings and errors, with the lines that continue them.
pub fn problems(lines: Vec<String>) -> Vec<String> {
    let mut keep = false;
    lines
        .into_iter()
        .filter(|l| {
            keep = level(l).map_or(keep, |v| matches!(v, Level::Error | Level::Warning));
            keep
        })
        .collect()
}

/// Largest log of the iCloud bridge; past it, it is kept aside as `<name>.old` and starts over.
const MAX_BRIDGE_LOG: u64 = 2 * 1024 * 1024;

pub fn rotate(path: &Path) {
    if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_BRIDGE_LOG) {
        // Fails while another bridge is using it: next time.
        let _ = std::fs::rename(path, path.with_extension("log.old"));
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
    app_logs(data_dir).pop()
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
    fn levels_come_from_the_word_not_from_the_rest_of_the_line() {
        use Level::*;
        for (line, want) in [
            ("10:00:01 INFO round finished (Complete): listed=5, verified=0, failed=0", Some(Info)),
            ("10:00:01 OK verified IMG_0503 (original, sha256=a429503b)", Some(Ok)),
            ("10:00:01 FAIL IMG_1 original: network", Some(Error)),
            ("10:00:01 RELEASE error: x", Some(Error)),
            ("10:00:01 RELEASE excluded IMG_1 (A): x", Some(Warning)),
            ("2026-12-22 10:00:01,123 WARNING Apple asks to wait", Some(Warning)),
            ("Traceback (most recent call last):", None),
            ("", None),
        ] {
            assert_eq!(level(line), want, "{line}");
        }
        let lines = ["10:00:00 INFO a", "2026-12-22 10:00:01,1 ERROR b", "Traceback", "  File x", "10:00:02 OK c"].map(String::from).to_vec();
        assert_eq!(problems(lines), ["2026-12-22 10:00:01,1 ERROR b", "Traceback", "  File x"]);
    }

    #[test]
    fn recent_lines_span_days_and_old_ones_are_deleted() {
        let d = tempfile::tempdir().unwrap();
        let logs = d.path().join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::write(logs.join("icopia-2026-01-01.log"), "10:00:00 ERROR one\n10:00:01 OK two\n").unwrap();
        std::fs::write(logs.join("icopia-2026-01-02.log"), "09:00:00 OK three\n").unwrap();
        std::fs::write(logs.join("notes.log"), "mine").unwrap();
        assert_eq!(read_recent(d.path(), 2, false), ["── 2026-01-01 ──", "10:00:01 OK two", "── 2026-01-02 ──", "09:00:00 OK three"]);
        assert_eq!(read_recent(d.path(), 9, true), ["── 2026-01-01 ──", "10:00:00 ERROR one"]);
        delete_old(d.path(), chrono::NaiveDate::from_ymd_opt(2026, 3, 3).unwrap());
        assert_eq!(app_logs(d.path()), [logs.join("icopia-2026-01-02.log")], "61 days old goes, 60 stays");
        super::write(d.path(), "OK today");
        assert_eq!(app_logs(d.path()).len(), 1, "a new day tidies up");
        std::fs::write(logs.join("icopia-2026-01-02.log"), "x\n").unwrap();
        clear_app_logs(d.path());
        assert!(read_recent(d.path(), 9, false).is_empty());
        assert!(logs.join("notes.log").exists(), "only its own files");
    }

    #[test]
    fn bridge_log_starts_over_when_it_grows_too_much() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("puente.log");
        std::fs::write(&p, "small").unwrap();
        rotate(&p);
        assert!(p.exists());
        std::fs::write(&p, vec![b'x'; MAX_BRIDGE_LOG as usize + 1]).unwrap();
        rotate(&p);
        assert!(!p.exists() && d.path().join("puente.log.old").exists());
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
