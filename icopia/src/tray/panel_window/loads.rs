//! What the window shows, read from the configuration, the registry, and the logs. Whatever may take long is
//! read on another thread (`request_*`) and collected in a later repaint (`poll_*`).
use crate::{logger, platform};
use crate::config::{self, Config};
use crate::tray::autostart;
use crate::tray::panel::release_view;
use crate::tray::panel_gdi::{self, AccountsView, FreeSpaceView, LogSource, SecondView, SettingsView};
use crate::tray::state::{Phase, UiState};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use super::Panel;

const MAX_LOG_LINES: usize = 300;

pub(super) fn load_accounts_view() -> AccountsView {
    let cfg = Config::current();
    AccountsView {
        active: cfg.apple_id.clone(),
        accounts: cfg.all_accounts(),
        base_dest: cfg
            .account_dest()
            .or(cfg.dest)
            .map(|d| d.display().to_string()),
        sync_all: cfg.sync_all_accounts,
        save_error: None,
    }
}

pub(super) fn active_logs_dir(source: LogSource) -> PathBuf {
    match source {
        LogSource::App | LogSource::Metrics | LogSource::Summary => Config::load()
            .ok()
            .and_then(|c| c.account_dest())
            .map(|d| d.join(".icopia").join("logs"))
            .filter(|p| p.exists() || std::fs::create_dir_all(p).is_ok())
            .unwrap_or_else(config::app_dir),
        LogSource::Bridge => config::app_dir(),
    }
}

/// Result of a background job: `None` while it runs, `Some(None)` if it broke.
fn finished<T>(rx: &std::sync::mpsc::Receiver<T>) -> Option<Option<T>> {
    match rx.try_recv() {
        Ok(v) => Some(Some(v)),
        Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(None),
        Err(std::sync::mpsc::TryRecvError::Empty) => None,
    }
}

fn library_metrics() -> anyhow::Result<Vec<String>> {
    use crate::i18n::{t, tf, T};
    let cfg = Config::load()?;
    let empty = || vec![t(T::MetricsEmpty).to_owned()];
    let Some(dest) = cfg.account_dest() else { return Ok(empty()) };
    let db = dest.join(".icopia").join("registro.db");
    if !db.is_file() { return Ok(empty()); }
    let reg = crate::registry::Registry::open_readonly(&db)?;
    let Some(mark) = reg.list_mark()? else { return Ok(empty()) };
    let scope = cfg.parsed_backup_periods().map_err(|e| anyhow::anyhow!("{e}"))?;
    let (saved, deleted) = reg.saved_and_deleted()?;
    let months = reg.available_periods()?;
    let selected = months.iter().filter(|m| scope.as_ref().is_none_or(|s| s.contains(&(m.year, m.month))));
    let (total, pending) = selected.fold((0, 0), |(a,b), m| (a + m.total,b + m.pending));
    let date = chrono::DateTime::from_timestamp(mark, 0).map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default();
    let library: u64 = months.iter().map(|m| m.total).sum();
    let mut lines = vec![
        tf(T::MetricsInventory, &[("date", &date), ("n", &library)]),
        tf(T::MetricsLocal, &[("saved", &saved), ("deleted", &deleted)]),
        String::new(), t(T::MetricsScope).into(),
        tf(T::MetricsCounts, &[("total", &total), ("saved", &(total - pending)), ("pending", &pending)]),
        String::new(), t(T::MetricsMonths).into(),
    ];
    for m in months {
        let marker = if scope.as_ref().is_none_or(|s| s.contains(&(m.year, m.month))) { "*" } else { " " };
        lines.push(format!("{marker} {:04}-{:02}   {}", m.year, m.month, tf(T::MetricsCounts, &[("total", &m.total), ("saved", &(m.total-m.pending)), ("pending", &m.pending)])));
    }
    Ok(lines)
}

/// Size and time of the files a source is read from: equal means there is nothing new to read.
pub(super) type LogStamp = Vec<(PathBuf, u64, Option<std::time::SystemTime>)>;

/// What the Activity tab shows, read in the background: the registry of a big library takes seconds, and
/// the disk may be asleep or at the other end of a network.
pub(super) struct LogsLoad {
    source: LogSource,
    only_problems: bool,
    stamp: LogStamp,
    /// `None`: nothing changed.
    content: Option<(Option<String>, Vec<String>)>,
}

fn load_logs(source: LogSource, only_problems: bool, known: Option<LogStamp>, clear: bool) -> LogsLoad {
    let data_dir = || Config::load().ok().and_then(|c| c.account_dest()).map(|d| d.join(".icopia"));
    if clear {
        match source {
            LogSource::App => data_dir().iter().for_each(|d| logger::clear_app_logs(d)),
            LogSource::Bridge => drop(logger::clear_file(&config::bridge_log())),
            LogSource::Metrics | LogSource::Summary => {}
        }
    }
    let files = match source {
        LogSource::App => data_dir().map(|d| logger::app_logs(&d)).unwrap_or_default(),
        LogSource::Bridge => vec![config::bridge_log()],
        LogSource::Metrics | LogSource::Summary => {
            let db = data_dir().unwrap_or_default().join("registro.db");
            vec![config::config_path(), db.with_extension("db-wal"), db]
        }
    };
    let stamp: LogStamp = files
        .into_iter()
        .filter_map(|p| std::fs::metadata(&p).ok().map(|m| (p, m.len(), m.modified().ok())))
        .collect();
    if known.as_ref() == Some(&stamp) {
        return LogsLoad { source, only_problems, stamp, content: None };
    }
    let path = match source {
        LogSource::App | LogSource::Bridge => stamp.last().map(|(p, ..)| p.display().to_string()),
        _ => None,
    };
    let lines = match source {
        LogSource::App => data_dir().map(|d| logger::read_recent(&d, MAX_LOG_LINES, only_problems)).unwrap_or_default(),
        LogSource::Bridge => {
            let lines = logger::read_tail(&config::bridge_log(), if only_problems { usize::MAX } else { MAX_LOG_LINES });
            if only_problems { logger::problems(lines) } else { lines }
        }
        LogSource::Metrics => library_metrics().unwrap_or_else(|e| vec![e.to_string()]),
        LogSource::Summary => data_dir()
            .and_then(|d| crate::registry::Registry::open_readonly(&d.join("registro.db")).ok())
            .and_then(|r| r.read_meta("last_stage_summary").ok().flatten())
            .map(|s| s.lines().map(str::to_owned).collect())
            .unwrap_or_else(|| vec![crate::i18n::t(crate::i18n::T::SummaryEmpty).to_string()]),
    };
    LogsLoad { source, only_problems, stamp, content: Some((path, lines)) }
}

fn load_free_space_view() -> FreeSpaceView {
    let cfg = Config::current();
    let active_account = cfg.apple_id.clone();
    let Some(dest) = cfg.account_dest() else {
        return FreeSpaceView {
            active_account,
            quick_largest_first: true,
            second: Some(SecondView::default()),
            ..FreeSpaceView::default()
        };
    };
    let data_dir = dest.join(".icopia");
    let has_deleted_csv = data_dir.join("borrados.csv").exists();
    let db = data_dir.join("registro.db");
    let mut second = SecondView {
        folder: cfg.mirror.as_ref().map(|m| m.display().to_string()),
        connected: cfg.mirror.as_ref().is_some_and(|m| m.is_dir()),
        same_drive: cfg.mirror.as_ref().is_some_and(|m| crate::mirror::same_drive(m, &dest)),
        ..Default::default()
    };
    let (inv, recent_deletions) = if db.exists() {
        crate::registry::Registry::open_readonly(&db)
            .ok()
            .map(|r| {
                if second.folder.is_some() {
                    let s = r.second_copy_stats().unwrap_or_default();
                    (second.files, second.total) = (s.files, s.total);
                    second.no_space = crate::mirror::status(&r).is_some_and(|s| s.end == crate::mirror::MirrorEnd::NoSpace);
                }
                (
                    r.release_inventory_for(&cfg).unwrap_or_default(),
                    r.delete_sessions(panel_gdi::MAX_FREE_HISTORY)
                        .unwrap_or_default(),
                )
            })
            .unwrap_or_default()
    } else {
        (Vec::new(), Vec::new())
    };
    let now = chrono::Utc::now().timestamp();
    let total_items = inv.len() as u64;
    let total_bytes: u64 = inv.iter().map(|r| r.bytes).sum();
    let all = crate::criteria::select(&inv, &crate::criteria::Criteria::KeepDays(30), now);
    let protected_items = total_items.saturating_sub(all.items);
    let protected_bytes = total_bytes.saturating_sub(all.bytes);
    let k6m = crate::criteria::select(&inv, &crate::criteria::Criteria::KeepDays(180), now);
    let k1y = crate::criteria::select(&inv, &crate::criteria::Criteria::KeepDays(365), now);
    let (periods_spec, periods_items, periods_bytes) = match cfg.parsed_backup_periods() {
        Ok(Some(set)) => {
            let s = crate::criteria::select(&inv, &crate::criteria::Criteria::Months(set), now);
            (
                cfg.effective_backup_periods().map(str::to_string),
                s.items,
                s.bytes,
            )
        }
        _ => (None, 0, 0),
    };
    FreeSpaceView {
        second: Some(second),
        active_account,
        all_items: all.items,
        all_bytes: all.bytes,
        photos_count: all.photos,
        photos_bytes: all.photo_bytes,
        videos_count: all.videos,
        videos_bytes: all.video_bytes,
        protected_items,
        protected_bytes,
        periods_spec,
        periods_items,
        periods_bytes,
        keep_6m_items: k6m.items,
        keep_6m_bytes: k6m.bytes,
        keep_1y_items: k1y.items,
        keep_1y_bytes: k1y.bytes,
        quick_largest_first: true,
        has_deleted_csv,
        recent_deletions,
        confirm_restore: None,
        verifying: None,
        active_release: None,
        release_can_pause: false,
        release_paused: false,
        order_dropdown_open: false,
        scroll: 0,
    }
}

/// What the gallery reads in the background.
#[derive(Default)]
pub(super) struct PhotosLoad {
    root: PathBuf,
    items: Vec<crate::registry::GalleryItem>,
    has_hidden: bool,
}

/// Photos matching `query`, and the folder they are in.
fn load_photos(query: &crate::registry::GalleryQuery) -> PhotosLoad {
    let Some(dest) = Config::load().ok().and_then(|c| c.account_dest()) else { return Default::default() };
    let db = crate::recover::db_path(&dest);
    let (items, has_hidden) = db
        .is_file()
        .then(|| crate::registry::Registry::open_readonly(&db).and_then(|r| Ok((r.gallery(query)?, r.has_hidden()?))).ok())
        .flatten()
        .unwrap_or_default();
    PhotosLoad { root: dest, items, has_hidden }
}

fn load_available_periods() -> Vec<crate::registry::PeriodAvailability> {
    let Some(path) = Config::load()
        .ok()
        .and_then(|c| c.account_dest())
        .map(|d| d.join(".icopia").join("registro.db"))
    else {
        return Vec::new();
    };
    if !path.exists() {
        return Vec::new();
    }
    crate::registry::Registry::open_readonly(&path)
        .ok()
        .and_then(|r| r.available_periods().ok())
        .unwrap_or_default()
}

pub(super) fn load_settings_view(cached_periods: Vec<crate::registry::PeriodAvailability>) -> SettingsView {
    let cfg = Config::current();
    let periods = cfg
        .effective_backup_periods()
        .unwrap_or_default()
        .to_string();
    let use_periods = !periods.trim().is_empty();
    SettingsView {
        edited_fields: Default::default(),
        auto_check: cfg.auto_check,
        interval_hours: cfg.interval_hours,
        auto_save: cfg.auto_save,
        concurrency: cfg.concurrency,
        use_periods,
        periods_input: periods,
        periods_focused: false,
        available_periods: cached_periods,
        expanded_year: None,
        media_filter: cfg.media_filter,
        min_free_gb: cfg.min_free_gb,
        quiet_hours: cfg.quiet_hours,
        verify_interval_days: cfg.verify_interval_days,
        free_alert_gb: cfg.free_alert_gb,
        notify_mode: cfg.notify_mode,
        domain: cfg.domain,
        language: cfg.language,
        autostart: autostart::is_enabled(),
        auto_update: cfg.auto_update,
        mirror: cfg.mirror.as_ref().map(|m| m.display().to_string()),
        require_second_copy: cfg.require_second_copy,
        backup_hidden: cfg.backup_hidden,
        free_hidden: cfg.free_hidden,
        saved_flash: false,
        dirty: false,
        save_error: None,
        open_dropdown: None,
        scroll: 0,
    }
}

impl Panel {
    /// Spawns a background SQLite read for the Free up view (no-op if already in flight).
    pub(super) fn request_free_reload(&mut self) {
        if self.free_rx.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.free_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(load_free_space_view());
        });
    }

    /// Spawns a background SQLite read for available backup periods (no-op if already in flight).
    pub(super) fn request_periods_reload(&mut self) {
        if self.periods_rx.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.periods_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(load_available_periods());
        });
    }

    /// Reads the photos of the gallery in the background (again when it ends, if the search changed meanwhile).
    pub(super) fn request_photos(&mut self) {
        if self.photos_rx.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.photos_rx = Some(rx);
        self.photos.loading = true;
        let query = self.photos.query();
        std::thread::spawn(move || {
            let load = load_photos(&query);
            let _ = tx.send((query, load));
        });
    }

    pub(super) fn poll_photos(&mut self) {
        let Some(rx) = &self.photos_rx else { return };
        match rx.try_recv() {
            Ok((query, PhotosLoad { root, items, has_hidden })) => {
                self.photos_rx = None;
                self.last_photos_load = Some(Instant::now());
                if query != self.photos.query() {
                    self.request_photos();
                    return;
                }
                self.photos.loading = false;
                self.photos.has_hidden = has_hidden;
                if !has_hidden && self.photos.leave_hidden() {
                    self.request_photos();
                    return;
                }
                self.photos.root = root;
                if *self.photos.items != items {
                    self.photos.items = std::sync::Arc::new(items);
                }
                self.photos.scroll = self.photos.scroll.clamp(0, self.photos.max_scroll(self.logical_w, self.logical_h));
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.photos_rx = None,
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
    }

    /// The search, the filter, or the reviewed plan changed.
    pub(super) fn photos_changed(&mut self, state: &UiState) {
        self.photos.scroll = 0;
        self.request_photos();
        self.hover = self.hit();
        self.paint(state);
        self.blit();
    }

    /// Drains any completed background SQLite loads without blocking the UI thread.
    pub(super) fn poll_async_loads(&mut self, state: &UiState) {
        if let Some(rx) = &self.free_rx {
            match rx.try_recv() {
                Ok(mut fresh) => {
                    let prev_confirm = self.free.confirm_restore;
                    let prev_scroll = self.free.scroll;
                    let prev_largest = self.free.quick_largest_first;
                    let prev_order_open = self.free.order_dropdown_open;
                    fresh.quick_largest_first = prev_largest;
                    fresh.order_dropdown_open = prev_order_open;
                    fresh.confirm_restore =
                        prev_confirm.filter(|&i| i < fresh.recent_deletions.len());
                    let max_f = panel_gdi::free_max_scroll_for(&fresh, self.logical_h);
                    fresh.scroll = prev_scroll.clamp(0, max_f);
                    fresh.verifying = match state.phase {
                        Phase::Verifying { done, total } | Phase::Mirroring { done, total } => Some((done, total)),
                        _ => None,
                    };
                    self.free = fresh;
                    self.sync_free_release_fields();
                    self.last_free_load = Some(Instant::now());
                    self.free_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.free_rx = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(rx) = &self.periods_rx {
            match rx.try_recv() {
                Ok(periods) => {
                    self.settings.available_periods = periods;
                    self.last_periods_load = Some(Instant::now());
                    self.periods_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.periods_rx = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
    }

    /// Reloads accounts & destination info from `config.json`.
    pub fn reload_accounts(&mut self) {
        self.accounts = load_accounts_view();
    }

    /// The second-copy folder was changed from outside the form (keeps unsaved edits).
    pub fn mirror_changed(&mut self) {
        self.settings.mirror = Config::load().ok().and_then(|c| c.mirror).map(|m| m.display().to_string());
        self.free.second = None;
        self.request_free_reload();
    }

    /// Reloads settings from `config.json` and refreshes periods asynchronously.
    pub fn reload_settings(&mut self) {
        let cached = std::mem::take(&mut self.settings.available_periods);
        self.settings = load_settings_view(cached);
        self.request_periods_reload();
    }

    /// Reads the selected source of the Activity tab in the background, if it has changed.
    pub(super) fn request_logs(&mut self, clear: bool) {
        if self.logs_rx.is_some() {
            self.logs_next = Some(clear || self.logs_next == Some(true));
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.logs_rx = Some(rx);
        let (source, only_problems, known) = (self.logs.source, self.logs.only_problems, self.logs_stamp.clone());
        std::thread::spawn(move || {
            let _ = tx.send(load_logs(source, only_problems, known, clear));
        });
    }

    /// Another source or filter: what is on screen no longer applies.
    pub(super) fn restart_logs(&mut self) {
        self.logs.scroll = 0;
        self.logs.lines.clear();
        self.logs.path = None;
        self.logs.loading = true;
        self.logs_stamp = None;
        self.request_logs(false);
    }

    pub(super) fn poll_logs(&mut self) {
        let recent = |at: &mut Option<Instant>| {
            *at = at.filter(|t| t.elapsed() < Duration::from_secs(2));
            at.is_some()
        };
        self.logs.copied = recent(&mut self.logs_copied_at);
        self.logs.exported = recent(&mut self.logs_exported_at);
        if let Some(done) = self.export_rx.as_ref().and_then(finished) {
            self.export_rx = None;
            if done == Some(true) {
                self.logs_exported_at = Some(Instant::now());
                self.logs.exported = true;
                platform::open(&config::app_dir());
            }
        }
        let Some(done) = self.logs_rx.as_ref().and_then(finished) else { return };
        self.logs_rx = None;
        self.last_logs_load = Some(Instant::now());
        // Read for what was selected before: the next one is already asked for.
        if let Some(load) = done.filter(|l| (l.source, l.only_problems) == (self.logs.source, self.logs.only_problems)) {
            self.logs_stamp = Some(load.stamp);
            if let Some((path, lines)) = load.content {
                let visible = panel_gdi::logs_visible_lines(self.logical_h);
                let (before, max) = (self.logs.lines.len().saturating_sub(visible), lines.len().saturating_sub(visible));
                // Logs start at the end; metrics at the top, and stay where they are when they change.
                self.logs.scroll = if self.logs.source == LogSource::Metrics {
                    max.saturating_sub(before.saturating_sub(self.logs.scroll))
                } else {
                    self.logs.scroll.min(max)
                };
                (self.logs.path, self.logs.lines) = (path, lines);
            }
        }
        match self.logs_next.take() {
            Some(clear) => self.request_logs(clear),
            None => self.logs.loading = false,
        }
    }

    pub(super) fn sync_free_release_fields(&mut self) {
        let now = chrono::Utc::now().timestamp();
        self.free.active_release = self.release.as_ref().and_then(|p| release_view(p, now));
        self.free.release_can_pause = self.release.as_ref().is_some_and(|p| {
            p.phase == crate::release_progress::ReleasePhase::Deleting && !p.cancelled
        });
        self.free.release_paused = self.release.as_ref().is_some_and(|p| p.paused);
    }
}
