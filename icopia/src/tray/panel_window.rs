//! Main iCopy window on Windows: native title bar (minimize, maximize, resize, taskbar icon)
//! with Backup, Accounts, Logs, and Help tabs, and close-to-tray behavior so background backups continue.
use crate::config::{self, Config};
use crate::download::BYTES_RECEIVED;
use crate::logger;
use crate::platform;
use crate::release_progress::ReleaseProgress;
use crate::tray::autostart;
use crate::tray::hover::Rect;
use crate::tray::icon::{self, APP};
use crate::tray::panel::{
    indicator, is_new_round, primary_action, release_view, view, Measurements, PrimaryAction,
    ReleaseTone, RoundAverage, Speedometer, View,
};
use crate::tray::panel_gdi::{
    self, AccountsView, Button, Canvas, FreePreset, FreeSpaceView, Hit, LogSource, LogsView,
    PhotoFilter, PhotosView, SecondView, SettingSelect, SettingsView, Tab,
};
use crate::tray::state::{Phase, UiState};
use crate::tray::taskbar_progress::{self, TaskbarState};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use tao::event_loop::EventLoopWindowTarget;
use tao::keyboard::{Key, ModifiersState};
use tao::platform::windows::WindowExtWindows;
use tao::window::{Icon as WindowIcon, Window, WindowBuilder, WindowId};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi as gdi;

/// Brings `hwnd` to the foreground even if Windows restricts it to another process: briefly
/// attaches to the input queue of the foreground thread.
// `hwnd` is a window handle validated by Windows: an invalid one only makes the call fail.
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub fn bring_to_front(hwnd: HWND) {
    use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow,
    };
    unsafe {
        let mine = GetCurrentThreadId();
        let other = GetWindowThreadProcessId(GetForegroundWindow(), std::ptr::null_mut());
        let attached = other != 0 && other != mine && AttachThreadInput(mine, other, 1) != 0;
        SetForegroundWindow(hwnd);
        if attached {
            AttachThreadInput(mine, other, 0);
        }
    }
}

/// Applies the Windows 10/11 dark title bar attribute when dark mode is enabled.
#[allow(clippy::not_unsafe_ptr_arg_deref)]
fn apply_dark_titlebar(hwnd: HWND, dark: bool) {
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    let val: i32 = i32::from(dark);
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &val as *const _ as _,
            4,
        );
    }
}

/// What the user requested from the main window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// The primary button (Pause, Resume, Check now, or Sign in).
    Primary(PrimaryAction),
    OpenFolder,
    /// Open the "Free up iCloud space" wizard.
    Release,
    /// Toggle pause/resume on an active background iCloud deletion directly from the Free up tab.
    ReleaseTogglePause,
    /// Open the "Free up iCloud space" wizard pre-configured with a preset from the Free up tab.
    ReleasePreset(FreePreset),
    /// Restore a past deletion session from iCloud's "Recently Deleted".
    RestoreSession(String),
    /// Run a full local verification of all copied files.
    VerifyAll,
    /// Clear verification history/cache and re-verify all downloaded copies.
    ResetAndVerify,
    /// Pick a custom folder (e.g. external HD) and verify copies there (read-only).
    VerifyFolder,
    /// Add a new iCloud account (opens login window with empty Apple ID).
    AddAccount,
    /// Switch active iCloud account to one already saved.
    SwitchAccount(String),
    /// Sign out of the active iCloud account (clears local session tokens; keeps photos).
    Logout,
    /// Pick a new base destination folder.
    ChangeDest,
    /// Settings were saved in the Settings tab (sync tray menu & engine).
    SettingsChanged,
    /// Open a photo of the gallery with its default app.
    OpenFile(PathBuf),
    /// Choose where the second copy goes, or stop using it.
    ChooseMirror,
    StopMirror,
    /// Rebuild the registry and repair the backup.
    Recover,
    /// Scan iCloud account without downloading to discover available years/months.
    ScanAccount,
}

const MAX_LOG_LINES: usize = 300;

fn load_accounts_view() -> AccountsView {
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

fn active_logs_dir(source: LogSource) -> PathBuf {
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
type LogStamp = Vec<(PathBuf, u64, Option<std::time::SystemTime>)>;

/// What the Activity tab shows, read in the background: the registry of a big library takes seconds, and
/// the disk may be asleep or at the other end of a network.
struct LogsLoad {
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
struct PhotosLoad {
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

fn load_settings_view(cached_periods: Vec<crate::registry::PeriodAvailability>) -> SettingsView {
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

fn append_period_token(current: &mut String, token: &str) {
    let trimmed = current.trim_end_matches([',', ' ']);
    if trimmed.is_empty() {
        *current = token.to_string();
    } else if !trimmed.split(',').any(|p| p.trim() == token) {
        *current = format!("{trimmed}, {token}");
    }
}

pub struct Panel {
    window: Window,
    canvas: Option<Canvas>,
    scale: f32,
    logical_w: i32,
    logical_h: i32,
    dark: bool,
    tab: Tab,
    accounts: AccountsView,
    free: FreeSpaceView,
    settings: SettingsView,
    settings_saved_at: Option<Instant>,
    photos: PhotosView,
    photos_rx: Option<std::sync::mpsc::Receiver<(crate::registry::GalleryQuery, PhotosLoad)>>,
    last_photos_load: Option<Instant>,
    logs: LogsView,
    logs_rx: Option<std::sync::mpsc::Receiver<LogsLoad>>,
    /// Asked for while another read was under way (`true`: clearing the log).
    logs_next: Option<bool>,
    logs_stamp: Option<LogStamp>,
    export_rx: Option<std::sync::mpsc::Receiver<bool>>,
    logs_copied_at: Option<Instant>,
    logs_exported_at: Option<Instant>,
    modifiers: ModifiersState,
    hover: Option<Hit>,
    /// Element pressed down (click counts on release over the same element).
    pressed: Option<Hit>,
    /// True while dragging a scrollbar thumb with the left mouse button.
    dragging_scroll: bool,
    /// Last mouse position (96 dpi pixels).
    cursor: (f64, f64),
    positioned: bool,
    speedometer: Speedometer,
    /// Listing rate (items seen per second).
    list_rate: Speedometer,
    round_avg: RoundAverage,
    last_sample: Option<Instant>,
    t0: Instant,
    /// Latest "free up space" progress read from the registry.
    release: Option<ReleaseProgress>,
    /// Current footer layout (minimum height at 96 dpi and whether release button is shown).
    footer: panel_gdi::Footer,
    /// Throttles expensive disk/SQLite/registry reads during periodic UI ticks.
    last_free_load: Option<Instant>,
    last_periods_load: Option<Instant>,
    last_accounts_load: Option<Instant>,
    last_logs_load: Option<Instant>,
    last_theme_check: Option<Instant>,
    last_taskbar: Option<(TaskbarState, u64)>,
    /// Non-blocking receivers for background SQLite inventory / period queries.
    free_rx: Option<std::sync::mpsc::Receiver<FreeSpaceView>>,
    periods_rx: Option<std::sync::mpsc::Receiver<Vec<crate::registry::PeriodAvailability>>>,
}

impl Panel {
    pub fn new<T>(target: &EventLoopWindowTarget<T>) -> Panel {
        let win_icon = WindowIcon::from_rgba(icon::paint(32, APP), 32, 32).ok();
        let min_h = (panel_gdi::HEIGHT + panel_gdi::TAB_BAR_H).max(604);
        let window = WindowBuilder::new()
            .with_title("iCopy")
            .with_decorations(true)
            .with_resizable(true)
            .with_maximizable(true)
            .with_minimizable(true)
            .with_visible(false)
            .with_always_on_top(false)
            .with_window_icon(win_icon)
            .with_min_inner_size(LogicalSize::new(760.0, min_h as f64))
            .with_inner_size(LogicalSize::new(
                panel_gdi::DEFAULT_WIDTH as f64,
                panel_gdi::DEFAULT_HEIGHT as f64,
            ))
            .build(target)
            .expect("main window");
        let dark = panel_gdi::dark_theme();
        apply_dark_titlebar(window.hwnd() as HWND, dark);
        let accounts = load_accounts_view();
        let initial_free = FreeSpaceView {
            active_account: accounts.active.clone(),
            quick_largest_first: true,
            ..FreeSpaceView::default()
        };
        let mut panel = Panel {
            window,
            canvas: None,
            scale: 1.0,
            logical_w: panel_gdi::DEFAULT_WIDTH,
            logical_h: panel_gdi::DEFAULT_HEIGHT,
            dark,
            tab: Tab::Backup,
            accounts,
            free: initial_free,
            settings: load_settings_view(Vec::new()),
            settings_saved_at: None,
            photos: PhotosView::default(),
            photos_rx: None,
            last_photos_load: None,
            logs: LogsView::default(),
            logs_rx: None,
            logs_next: None,
            logs_stamp: None,
            export_rx: None,
            logs_copied_at: None,
            logs_exported_at: None,
            modifiers: ModifiersState::empty(),
            hover: None,
            pressed: None,
            dragging_scroll: false,
            cursor: (-1.0, -1.0),
            positioned: false,
            speedometer: Speedometer::default(),
            list_rate: Speedometer::default(),
            round_avg: RoundAverage::default(),
            last_sample: None,
            t0: Instant::now(),
            release: None,
            footer: panel_gdi::Footer::default(),
            last_free_load: None,
            last_periods_load: None,
            last_accounts_load: Some(Instant::now()),
            last_logs_load: None,
            last_theme_check: Some(Instant::now()),
            last_taskbar: None,
            free_rx: None,
            periods_rx: None,
        };
        panel.request_free_reload();
        panel.request_periods_reload();
        panel
    }

    /// Spawns a background SQLite read for the Free up view (no-op if already in flight).
    fn request_free_reload(&mut self) {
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
    fn request_periods_reload(&mut self) {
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
    fn request_photos(&mut self) {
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

    fn poll_photos(&mut self) {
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
    fn photos_changed(&mut self, state: &UiState) {
        self.photos.scroll = 0;
        self.request_photos();
        self.hover = self.hit();
        self.paint(state);
        self.blit();
    }

    fn scroll_photos(&mut self, to: i32, state: &UiState) {
        let to = to.clamp(0, self.photos.max_scroll(self.logical_w, self.logical_h));
        if to != self.photos.scroll {
            self.photos.scroll = to;
            self.hover = if self.dragging_scroll { Some(Hit::Scrollbar) } else { self.hit() };
            self.paint(state);
            self.blit();
        }
    }

    /// Shows the photos of a release plan, before confirming it.
    pub fn show_review(&mut self, ids: Vec<String>, state: &UiState) {
        self.photos.review = Some(std::sync::Arc::new(ids));
        self.photos.search.clear();
        self.photos.filter = PhotoFilter::All;
        self.switch_to_tab(Tab::Photos, state);
        self.show_window(state);
        self.photos_changed(state);
    }

    /// Drains any completed background SQLite loads without blocking the UI thread.
    fn poll_async_loads(&mut self, state: &UiState) {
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

    fn save_settings(&mut self) -> bool {
        self.settings.save_error = None;
        self.settings.saved_flash = false;
        if self.settings.use_periods {
            let trimmed = self.settings.periods_input.trim();
            if trimmed.is_empty() || crate::criteria::parse_periods(trimmed).is_err() {
                return false;
            }
        }
        let mut cfg = match Config::load() {
            Ok(c) => c,
            Err(e) => {
                self.settings.save_error =
                    Some(crate::i18n::tf(crate::i18n::T::LogNoGuardada, &[("e", &e)]));
                return false;
            }
        };
        use panel_gdi::SettingSelect as S;
        let edited = &self.settings.edited_fields;
        if edited.contains(&S::AutoCheck) {
            cfg.auto_check = self.settings.auto_check;
        }
        if edited.contains(&S::Interval) {
            cfg.interval_hours = self.settings.interval_hours;
        }
        if edited.contains(&S::AutoSave) {
            cfg.auto_save = self.settings.auto_save;
        }
        if edited.contains(&S::Concurrency) {
            cfg.concurrency = self.settings.concurrency;
        }
        if edited.contains(&S::MediaFilter) {
            cfg.media_filter = self.settings.media_filter;
        }
        if edited.contains(&S::MinFreeGb) {
            cfg.min_free_gb = self.settings.min_free_gb;
        }
        if edited.contains(&S::QuietHours) {
            cfg.quiet_hours = self.settings.quiet_hours.clone();
        }
        if edited.contains(&S::VerifyDays) {
            cfg.verify_interval_days = self.settings.verify_interval_days;
        }
        if edited.contains(&S::FreeAlertGb) {
            cfg.free_alert_gb = self.settings.free_alert_gb;
        }
        if edited.contains(&S::NotifyMode) {
            cfg.notify_mode = self.settings.notify_mode;
        }
        if edited.contains(&S::Domain) {
            cfg.domain = self.settings.domain;
        }
        if edited.contains(&S::Language) {
            cfg.language = self.settings.language.clone();
        }
        cfg.auto_update = self.settings.auto_update;
        cfg.require_second_copy = self.settings.require_second_copy;
        cfg.backup_hidden = self.settings.backup_hidden;
        cfg.free_hidden = self.settings.free_hidden;
        let new_periods = if self.settings.use_periods {
            Some(self.settings.periods_input.trim().to_string())
        } else {
            None
        };
        if let Some(id) = cfg
            .apple_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let key = id.to_lowercase();
            let entry = cfg.account_overrides.entry(key).or_default();
            entry.backup_periods = new_periods.clone();
        }
        cfg.backup_periods = new_periods;
        if let Err(e) = cfg.save() {
            self.settings.save_error =
                Some(crate::i18n::tf(crate::i18n::T::LogNoGuardada, &[("e", &e)]));
            return false;
        }
        if let Err(e) = autostart::set_enabled(self.settings.autostart) {
            self.settings.autostart = autostart::is_enabled();
            self.settings.save_error =
                Some(crate::i18n::tf(crate::i18n::T::LogNoGuardada, &[("e", &e)]));
            return false;
        }
        cfg.apply_language();
        self.settings_saved_at = Some(Instant::now());
        self.settings.saved_flash = true;
        self.settings.dirty = false;
        self.settings.edited_fields.clear();
        self.settings.save_error = None;
        true
    }

    fn switch_to_tab(&mut self, tab: Tab, state: &UiState) {
        self.settings.open_dropdown = None;
        self.free.order_dropdown_open = false;
        if tab != self.tab {
            self.photos.leave_hidden();
            self.tab = tab;
            if tab == Tab::Accounts {
                self.reload_accounts();
                self.last_accounts_load = Some(Instant::now());
            } else if tab == Tab::FreeSpace {
                self.sync_free_release_fields();
                self.request_free_reload();
            } else if tab == Tab::Photos {
                self.request_photos();
            } else if tab == Tab::Settings && !self.settings.dirty {
                self.reload_settings();
            } else if tab == Tab::Logs {
                self.logs.scroll = 0;
                self.logs.loading = self.logs.lines.is_empty();
                // Metrics are read from the top.
                if self.logs.source == LogSource::Metrics {
                    self.logs.scroll = self.logs.lines.len().saturating_sub(panel_gdi::logs_visible_lines(self.logical_h));
                }
                self.request_logs(false);
            }
            self.hover = self.hit();
            self.refresh(state);
        } else {
            self.hover = self.hit();
            self.paint(state);
            self.blit();
        }
    }

    /// Reads the selected source of the Activity tab in the background, if it has changed.
    fn request_logs(&mut self, clear: bool) {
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
    fn restart_logs(&mut self) {
        self.logs.scroll = 0;
        self.logs.lines.clear();
        self.logs.path = None;
        self.logs.loading = true;
        self.logs_stamp = None;
        self.request_logs(false);
    }

    fn poll_logs(&mut self) {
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

    fn copy_logs(&mut self) {
        if self.logs.lines.is_empty() {
            return;
        }
        let text = self.logs.lines.join("\r\n");
        if platform::copy_to_clipboard(&text) {
            self.logs_copied_at = Some(Instant::now());
            self.logs.copied = true;
        }
    }

    /// New "free up space" progress (or `None`): returns `true` only when the value changed.
    pub fn set_release(&mut self, p: Option<ReleaseProgress>) -> bool {
        if self.release == p {
            return false;
        }
        self.release = p;
        true
    }

    pub fn id(&self) -> WindowId {
        self.window.id()
    }

    pub fn is_visible(&self) -> bool {
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible(self.window.hwnd() as HWND)
                != 0
        }
    }

    fn is_minimized(&self) -> bool {
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::IsIconic(self.window.hwnd() as HWND) != 0
        }
    }

    fn seconds(&self) -> f64 {
        self.t0.elapsed().as_secs_f64()
    }

    /// Kept for tray event compatibility (hover no longer auto-pops the main window).
    pub fn icon_notice(&mut self, _anchor: (i32, i32)) {}

    /// Kept for tray event compatibility.
    pub fn icon_left(&mut self) {}

    /// Kept for event loop compatibility (main window does not auto-close on outside clicks).
    pub fn poll_mouse(&mut self, _state: &UiState, _icon: Option<Rect>) {}

    pub fn mouse_pending(&self) -> bool {
        false
    }

    /// Samples the downloaded bytes counter (for speed), at most twice per second.
    pub fn sample(&mut self) {
        let now = Instant::now();
        if self
            .last_sample
            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(500))
        {
            return;
        }
        self.last_sample = Some(now);
        self.speedometer.record(
            now.duration_since(self.t0).as_secs_f64(),
            BYTES_RECEIVED.load(Ordering::Relaxed),
        );
    }

    /// A new engine state arrived: when starting a round, speed is measured from zero.
    pub fn state_changed(&mut self, before: &UiState, after: &UiState) {
        let t = self.seconds();
        let bytes = BYTES_RECEIVED.load(Ordering::Relaxed);
        if is_new_round(before, after) {
            self.speedometer.reset();
            self.list_rate.reset();
            self.round_avg.start(t, bytes);
            self.last_sample = None;
            self.sample();
        } else if before.working() && !after.working() {
            self.round_avg.finish(t, bytes);
        }
        if let Phase::Listing { seen } = after.phase {
            self.list_rate.record(t, seen as u64);
        }
    }

    /// Centers the window on the primary monitor the first time it is shown.
    fn center_once(&mut self) {
        if self.positioned {
            return;
        }
        self.positioned = true;
        if let Some(monitor) = self
            .window
            .current_monitor()
            .or_else(|| self.window.primary_monitor())
        {
            let mpos = monitor.position();
            let msize = monitor.size();
            let wsize = self.window.outer_size();
            let x = mpos.x + (msize.width as i32 - wsize.width as i32) / 2;
            let y = mpos.y + (msize.height as i32 - wsize.height as i32) / 2;
            self.window
                .set_outer_position(PhysicalPosition::new(x.max(mpos.x), y.max(mpos.y)));
        }
    }

    /// Click on the tray icon: opens/restores the main window and brings it to front.
    pub fn toggle(&mut self, _anchor: (i32, i32), state: &UiState) {
        if !self.is_visible() || self.is_minimized() {
            self.show_window(state);
        } else {
            bring_to_front(self.window.hwnd() as HWND);
        }
    }

    /// Shows or restores the main window and focuses it.
    pub fn show_window(&mut self, state: &UiState) {
        self.reload_accounts();
        if self.tab == Tab::Logs {
            self.request_logs(false);
        }
        self.footer = panel_gdi::footer(&self.current_view(state));
        self.update_min_size();
        self.center_once();
        self.dark = panel_gdi::dark_theme();
        let hwnd = self.window.hwnd() as HWND;
        apply_dark_titlebar(hwnd, self.dark);
        self.hover = None;
        use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_RESTORE, SW_SHOW};
        unsafe {
            ShowWindow(
                hwnd,
                if self.is_minimized() {
                    SW_RESTORE
                } else {
                    SW_SHOW
                },
            );
        }
        bring_to_front(hwnd);
        self.paint(state);
        self.blit();
    }

    /// Hides the window to the system tray (backups keep running in the background).
    pub fn hide(&mut self) {
        if self.photos.leave_hidden() {
            self.request_photos();
        }
        if self.is_visible() {
            use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
            unsafe { ShowWindow(self.window.hwnd() as HWND, SW_HIDE) };
            taskbar_progress::set_progress(self.window.hwnd() as HWND, TaskbarState::None, 0, 0);
        }
        self.hover = None;
        self.pressed = None;
        self.dragging_scroll = false;
        self.settings.open_dropdown = None;
        self.free.order_dropdown_open = false;
    }

    fn update_min_size(&self) {
        let min_h = (self.footer.height + panel_gdi::TAB_BAR_H).max(604);
        self.window
            .set_min_inner_size(Some(LogicalSize::new(760.0, min_h as f64)));
    }

    /// How often to repaint while open (the "Live" dot pulses; the indeterminate
    /// release bar moves; async SQLite loads are polled quickly while in flight).
    pub fn interval(&self, state: &UiState) -> Duration {
        if self.free_rx.is_some() || self.periods_rx.is_some() || self.photos_rx.is_some() || self.logs_rx.is_some() || self.export_rx.is_some() || self.tab == Tab::Photos && self.photos.thumbs.pending() {
            return Duration::from_millis(60);
        }
        let animate_release = self
            .release
            .as_ref()
            .and_then(|p| release_view(p, chrono::Utc::now().timestamp()))
            .is_some_and(|v| v.fraction.is_none());
        if self.tab == Tab::FreeSpace {
            return if animate_release {
                Duration::from_millis(100)
            } else {
                Duration::from_secs(2)
            };
        }
        if self.tab != Tab::Backup {
            return Duration::from_secs(2);
        }
        if indicator(state).pulses() || animate_release {
            Duration::from_millis(100)
        } else {
            Duration::from_secs(2)
        }
    }

    fn sync_free_release_fields(&mut self) {
        let now = chrono::Utc::now().timestamp();
        self.free.active_release = self.release.as_ref().and_then(|p| release_view(p, now));
        self.free.release_can_pause = self.release.as_ref().is_some_and(|p| {
            p.phase == crate::release_progress::ReleasePhase::Deleting && !p.cancelled
        });
        self.free.release_paused = self.release.as_ref().is_some_and(|p| p.paused);
    }

    /// Repaints the content and blits it to the screen.
    pub fn refresh(&mut self, state: &UiState) {
        self.poll_async_loads(state);
        self.poll_photos();
        self.poll_logs();
        if self.is_visible() && !self.is_minimized() {
            match self.tab {
                Tab::Backup | Tab::Accounts => {
                    if self
                        .last_accounts_load
                        .is_none_or(|t| t.elapsed() >= Duration::from_secs(10))
                    {
                        self.reload_accounts();
                        self.last_accounts_load = Some(Instant::now());
                    }
                    if self.tab == Tab::Backup
                        && self
                            .last_free_load
                            .is_none_or(|t| t.elapsed() >= Duration::from_secs(20))
                    {
                        self.request_free_reload();
                    }
                }
                Tab::FreeSpace => {
                    if self
                        .last_free_load
                        .is_none_or(|t| t.elapsed() >= Duration::from_secs(15))
                    {
                        self.request_free_reload();
                    }
                    self.sync_free_release_fields();
                    self.free.verifying = match state.phase {
                        Phase::Verifying { done, total } | Phase::Mirroring { done, total } => Some((done, total)),
                        _ => None,
                    };
                }
                Tab::Settings => {
                    let flash = self
                        .settings_saved_at
                        .is_some_and(|t| t.elapsed() < Duration::from_secs(2));
                    if !flash {
                        self.settings_saved_at = None;
                    }
                    self.settings.saved_flash = flash;
                    if self
                        .last_periods_load
                        .is_none_or(|t| t.elapsed() >= Duration::from_secs(15))
                    {
                        self.request_periods_reload();
                    }
                }
                Tab::Logs => {
                    if self
                        .last_logs_load
                        .is_none_or(|t| t.elapsed() >= Duration::from_secs(if self.logs.source == LogSource::Metrics { 15 } else { 2 }))
                        && self.logs_rx.is_none()
                    {
                        self.request_logs(false);
                    }
                }
                Tab::Photos => {
                    if self.last_photos_load.is_none_or(|t| t.elapsed() >= Duration::from_secs(20)) {
                        self.request_photos();
                    }
                }
                Tab::Help => {}
            }
            let f = panel_gdi::footer(&self.current_view(state));
            if f != self.footer {
                let height_changed = f.height != self.footer.height;
                self.footer = f;
                if height_changed {
                    self.update_min_size();
                }
                self.hover = None;
            }
            if self
                .last_theme_check
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(5))
            {
                self.last_theme_check = Some(Instant::now());
                let dark = panel_gdi::dark_theme();
                if dark != self.dark {
                    self.dark = dark;
                    apply_dark_titlebar(self.window.hwnd() as HWND, dark);
                }
            }
            self.paint(state);
            self.blit();
        }
    }

    fn paint(&mut self, state: &UiState) {
        let (w, h) = unsafe {
            let mut r = std::mem::zeroed();
            windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect(
                self.window.hwnd() as HWND,
                &mut r,
            );
            self.scale = windows_sys::Win32::UI::HiDpi::GetDpiForWindow(self.window.hwnd() as HWND)
                .max(96) as f32
                / 96.0;
            (r.right, r.bottom)
        };
        if w <= 0 || h <= 0 {
            return;
        }
        self.logical_w = (w as f32 / self.scale).round() as i32;
        self.logical_h = (h as f32 / self.scale).round() as i32;
        if self
            .canvas
            .as_ref()
            .is_none_or(|l| l.width != w || l.height != h)
        {
            self.canvas = Some(Canvas::new(w, h));
        }
        let pulse = (self.t0.elapsed().as_secs_f32() / 1.6).fract();
        let v = self.current_view(state);
        let l = self.canvas.as_mut().expect("canvas");
        panel_gdi::paint_window(
            l,
            self.tab,
            &v,
            &self.accounts,
            &self.free,
            &self.settings,
            &self.logs,
            &self.photos,
            self.dark,
            self.scale,
            self.hover,
            pulse,
        );
        // Update main window taskbar progress overlay only when state/value actually changes.
        let desired_tb = if state.working() {
            match v.fraction {
                Some(fr) => (
                    TaskbarState::Normal,
                    (fr.clamp(0.0, 1.0) * 1000.0).round() as u64,
                ),
                None => (TaskbarState::Indeterminate, 0),
            }
        } else if matches!(state.phase, Phase::Paused) {
            (TaskbarState::Paused, 1)
        } else {
            (TaskbarState::None, 0)
        };
        if self.last_taskbar != Some(desired_tb) {
            self.last_taskbar = Some(desired_tb);
            let hwnd = self.window.hwnd() as HWND;
            let total = if desired_tb.0 == TaskbarState::Normal {
                1000
            } else {
                desired_tb.1
            };
            taskbar_progress::set_progress(hwnd, desired_tb.0, desired_tb.1, total);
        }
    }

    fn current_view(&self, state: &UiState) -> View {
        let measurements = Measurements {
            bytes_per_sec: self.speedometer.bytes_per_sec(),
            items_per_sec: self.list_rate.bytes_per_sec(),
            last_round_avg: self.round_avg.average(),
        };
        let now = chrono::Utc::now().timestamp();
        let mut v = view(state, measurements, now);
        v.release = self.release.as_ref().and_then(|p| release_view(p, now));
        // While freeing space, the button is redundant (one is already running).
        v.release_button &= v
            .release
            .as_ref()
            .is_none_or(|l| l.tone != ReleaseTone::Active);
        v
    }

    fn blit(&self) {
        let Some(l) = &self.canvas else { return };
        unsafe {
            let hwnd = self.window.hwnd() as HWND;
            let dc = gdi::GetDC(hwnd);
            gdi::BitBlt(dc, 0, 0, l.width, l.height, l.dc(), 0, 0, gdi::SRCCOPY);
            gdi::ReleaseDC(hwnd, dc);
        }
    }

    fn hit(&self) -> Option<Hit> {
        panel_gdi::hit_at(
            self.cursor.0,
            self.cursor.1,
            self.tab,
            self.footer,
            self.accounts.accounts.len(),
            self.accounts.active.is_some(),
            &self.free,
            &self.settings,
            &self.logs,
            self.logical_w,
            self.logical_h,
        )
        .or_else(|| {
            let (x, y) = self.cursor;
            (self.tab == Tab::Photos).then(|| panel_gdi::photos::hit_at(x, y, &self.photos, self.logical_w, self.logical_h))?
        })
    }

    fn clamp_scrolls(&mut self) {
        let max_s = panel_gdi::settings_max_scroll(self.settings.use_periods, self.logical_h);
        self.settings.scroll = self.settings.scroll.clamp(0, max_s);
        let max_f = panel_gdi::free_max_scroll_for(&self.free, self.logical_h);
        self.free.scroll = self.free.scroll.clamp(0, max_f);
        let max_l = self
            .logs
            .lines
            .len()
            .saturating_sub(panel_gdi::logs_visible_lines(self.logical_h));
        self.logs.scroll = self.logs.scroll.min(max_l);
        self.photos.scroll = self.photos.scroll.clamp(0, self.photos.max_scroll(self.logical_w, self.logical_h));
    }

    fn scroll_to_y(&mut self, y: f64) -> bool {
        if self.tab == Tab::Photos {
            let Some((_, top, _, h)) = self.photos.track(self.logical_w, self.logical_h) else { return false };
            let ratio = ((y - top as f64) / h.max(1) as f64).clamp(0.0, 1.0);
            let next = (ratio * self.photos.max_scroll(self.logical_w, self.logical_h) as f64).round() as i32;
            return std::mem::replace(&mut self.photos.scroll, next) != next;
        }
        let Some((_, top, _, bottom)) = panel_gdi::scrollbar_track_rect(
            self.tab,
            &self.free,
            &self.settings,
            &self.logs,
            self.logical_w,
            self.logical_h,
        ) else {
            return false;
        };
        let span = (bottom - top).max(1) as f64;
        let ratio = ((y - top as f64) / span).clamp(0.0, 1.0);
        match self.tab {
            Tab::Settings => {
                self.settings.open_dropdown = None;
                let max_sc =
                    panel_gdi::settings_max_scroll(self.settings.use_periods, self.logical_h);
                let next = (ratio * max_sc as f64).round() as i32;
                let changed = next != self.settings.scroll;
                self.settings.scroll = next;
                changed
            }
            Tab::FreeSpace => {
                self.free.order_dropdown_open = false;
                let max_sc = panel_gdi::free_max_scroll_for(&self.free, self.logical_h);
                let next = (ratio * max_sc as f64).round() as i32;
                let changed = next != self.free.scroll;
                self.free.scroll = next;
                changed
            }
            Tab::Logs => {
                let visible = panel_gdi::logs_visible_lines(self.logical_h);
                let max_sc = self.logs.lines.len().saturating_sub(visible);
                let next = ((1.0 - ratio) * max_sc as f64).round() as usize;
                let changed = next != self.logs.scroll;
                self.logs.scroll = next;
                changed
            }
            _ => false,
        }
    }

    fn scroll_by_key(&mut self, key: &Key) -> bool {
        match self.tab {
            Tab::Settings if !self.settings.periods_focused => {
                let max_sc =
                    panel_gdi::settings_max_scroll(self.settings.use_periods, self.logical_h);
                if max_sc <= 0 {
                    return false;
                }
                let page = (self.logical_h - panel_gdi::TAB_BAR_H - 120).max(160);
                let next = match key {
                    Key::ArrowUp => (self.settings.scroll - 48).clamp(0, max_sc),
                    Key::ArrowDown => (self.settings.scroll + 48).clamp(0, max_sc),
                    Key::PageUp => (self.settings.scroll - page).clamp(0, max_sc),
                    Key::PageDown => (self.settings.scroll + page).clamp(0, max_sc),
                    Key::Home => 0,
                    Key::End => max_sc,
                    _ => return false,
                };
                let changed = next != self.settings.scroll;
                self.settings.scroll = next;
                changed
            }
            Tab::FreeSpace => {
                let max_sc = panel_gdi::free_max_scroll_for(&self.free, self.logical_h);
                if max_sc <= 0 {
                    return false;
                }
                let page = (self.logical_h - panel_gdi::TAB_BAR_H - 120).max(160);
                let next = match key {
                    Key::ArrowUp => (self.free.scroll - 48).clamp(0, max_sc),
                    Key::ArrowDown => (self.free.scroll + 48).clamp(0, max_sc),
                    Key::PageUp => (self.free.scroll - page).clamp(0, max_sc),
                    Key::PageDown => (self.free.scroll + page).clamp(0, max_sc),
                    Key::Home => 0,
                    Key::End => max_sc,
                    _ => return false,
                };
                let changed = next != self.free.scroll;
                self.free.scroll = next;
                changed
            }
            Tab::Logs => {
                let visible = panel_gdi::logs_visible_lines(self.logical_h);
                let max_sc = self.logs.lines.len().saturating_sub(visible);
                if max_sc == 0 {
                    return false;
                }
                let page = visible.saturating_sub(2).max(1);
                let next = match key {
                    Key::ArrowUp => self.logs.scroll.saturating_add(3).min(max_sc),
                    Key::ArrowDown => self.logs.scroll.saturating_sub(3),
                    Key::PageUp => self.logs.scroll.saturating_add(page).min(max_sc),
                    Key::PageDown => self.logs.scroll.saturating_sub(page),
                    Key::Home => max_sc,
                    Key::End => 0,
                    _ => return false,
                };
                let changed = next != self.logs.scroll;
                self.logs.scroll = next;
                changed
            }
            _ => false,
        }
    }

    /// Handles a window event. Returns the requested action, if any.
    pub fn event(&mut self, e: &WindowEvent, state: &UiState) -> Option<Action> {
        match e {
            // Closing the window hides it to the tray so background backups continue.
            WindowEvent::CloseRequested => self.hide(),
            WindowEvent::Resized(size) => {
                if size.width > 0 && size.height > 0 {
                    self.logical_w = (size.width as f32 / self.scale).round() as i32;
                    self.logical_h = (size.height as f32 / self.scale).round() as i32;
                    self.clamp_scrolls();
                    self.paint(state);
                    self.blit();
                }
            }
            WindowEvent::ModifiersChanged(m) => self.modifiers = *m,
            WindowEvent::KeyboardInput { event, .. }
                if self.tab == Tab::Photos && self.photos.focused && event.state == ElementState::Pressed =>
            {
                match &event.logical_key {
                    Key::Escape | Key::Enter => {
                        self.photos.focused = false;
                        self.paint(state);
                        self.blit();
                    }
                    Key::Backspace if self.photos.search.pop().is_some() => self.photos_changed(state),
                    key => {
                        let typed = match key {
                            Key::Space => Some(" ".to_string()),
                            Key::Character(c) if self.modifiers.control_key() && c.eq_ignore_ascii_case("v") => platform::read_clipboard(),
                            Key::Character(c) if !self.modifiers.control_key() => Some(c.to_string()),
                            _ => None,
                        };
                        if let Some(text) = typed {
                            let room = 60usize.saturating_sub(self.photos.search.chars().count());
                            self.photos.search.extend(text.chars().filter(|c| !c.is_control()).take(room));
                            self.photos_changed(state);
                        }
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. }
                if self.tab == Tab::Photos
                    && event.state == ElementState::Pressed
                    && matches!(event.logical_key, Key::ArrowUp | Key::ArrowDown | Key::PageUp | Key::PageDown | Key::Home | Key::End) =>
            {
                let page = (self.logical_h - 180).max(160);
                let now = self.photos.scroll;
                self.scroll_photos(
                    match event.logical_key {
                        Key::ArrowUp => now - 60,
                        Key::ArrowDown => now + 60,
                        Key::PageUp => now - page,
                        Key::PageDown => now + page,
                        Key::Home => 0,
                        _ => i32::MAX,
                    },
                    state,
                );
            }
            WindowEvent::MouseWheel { delta, .. } if self.tab == Tab::Photos => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y as f64 * 90.0,
                    MouseScrollDelta::PixelDelta(pos) => pos.y,
                    _ => 0.0,
                };
                self.scroll_photos(self.photos.scroll - dy.round() as i32, state);
            }
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed && event.logical_key == Key::Escape =>
            {
                if self.settings.open_dropdown.take().is_some()
                    || std::mem::replace(&mut self.free.order_dropdown_open, false)
                {
                    self.hover = self.hit();
                    self.paint(state);
                    self.blit();
                } else {
                    self.hide();
                }
            }
            WindowEvent::KeyboardInput { event, .. }
                if self.tab == Tab::Settings
                    && self.settings.open_dropdown.is_some()
                    && event.state == ElementState::Pressed =>
            {
                if let Some(sel) = self.settings.open_dropdown {
                    let count = sel.options().len();
                    let cur = sel.selected_index(&self.settings);
                    match &event.logical_key {
                        Key::ArrowUp if count > 0 => {
                            sel.apply((cur + count - 1) % count, &mut self.settings);
                            self.settings.dirty = true;
                            self.paint(state);
                            self.blit();
                        }
                        Key::ArrowDown if count > 0 => {
                            sel.apply((cur + 1) % count, &mut self.settings);
                            self.settings.dirty = true;
                            self.paint(state);
                            self.blit();
                        }
                        Key::Enter | Key::Space => {
                            self.settings.open_dropdown = None;
                            self.hover = self.hit();
                            self.paint(state);
                            self.blit();
                        }
                        _ => {}
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. }
                if self.tab == Tab::FreeSpace
                    && self.free.order_dropdown_open
                    && event.state == ElementState::Pressed =>
            {
                match &event.logical_key {
                    Key::ArrowUp | Key::ArrowDown => {
                        self.free.quick_largest_first = !self.free.quick_largest_first;
                        self.paint(state);
                        self.blit();
                    }
                    Key::Enter | Key::Space => {
                        self.free.order_dropdown_open = false;
                        self.hover = self.hit();
                        self.paint(state);
                        self.blit();
                    }
                    _ => {}
                }
            }
            WindowEvent::KeyboardInput { event, .. }
                if self.tab == Tab::Settings
                    && self.settings.periods_focused
                    && event.state == ElementState::Pressed =>
            {
                match &event.logical_key {
                    Key::Backspace => {
                        self.settings.periods_input.pop();
                        self.settings.dirty = true;
                        self.paint(state);
                        self.blit();
                    }
                    Key::Enter => {
                        self.settings.periods_focused = false;
                        if self.save_settings() {
                            self.paint(state);
                            self.blit();
                            return Some(Action::SettingsChanged);
                        }
                        self.paint(state);
                        self.blit();
                    }
                    Key::Character(c)
                        if self.modifiers.control_key() && c.eq_ignore_ascii_case("v") =>
                    {
                        if let Some(clip) = platform::read_clipboard() {
                            for ch in clip.chars() {
                                if self.settings.periods_input.len() < 120
                                    && (ch.is_ascii_digit() || matches!(ch, '-' | ',' | '.' | ' '))
                                {
                                    self.settings.periods_input.push(ch);
                                }
                            }
                            self.settings.dirty = true;
                            self.paint(state);
                            self.blit();
                        }
                    }
                    Key::Character(s)
                        if !self.modifiers.control_key() && !self.modifiers.alt_key() =>
                    {
                        for ch in s.chars() {
                            if self.settings.periods_input.len() < 120
                                && (ch.is_ascii_digit() || matches!(ch, '-' | ',' | '.' | ' '))
                            {
                                self.settings.periods_input.push(ch);
                            }
                        }
                        self.settings.dirty = true;
                        self.paint(state);
                        self.blit();
                    }
                    _ => {}
                }
            }
            WindowEvent::KeyboardInput { event, .. }
                if self.tab == Tab::Logs
                    && event.state == ElementState::Pressed
                    && self.modifiers.control_key()
                    && matches!(&event.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("c")) =>
            {
                self.copy_logs();
                self.paint(state);
                self.blit();
            }
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed
                    && !self.modifiers.control_key()
                    && !self.modifiers.alt_key()
                    && self.scroll_by_key(&event.logical_key) =>
            {
                self.paint(state);
                self.blit();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (
                    position.x / self.scale as f64,
                    position.y / self.scale as f64,
                );
                if self.dragging_scroll {
                    self.hover = Some(Hit::Scrollbar);
                    if self.scroll_to_y(self.cursor.1) {
                        self.paint(state);
                        self.blit();
                    }
                    return None;
                }
                let h = self.hit();
                if h != self.hover {
                    self.hover = h;
                    self.paint(state);
                    self.blit();
                }
            }
            WindowEvent::CursorLeft { .. } => {
                if !self.dragging_scroll && self.hover.take().is_some() {
                    self.paint(state);
                    self.blit();
                }
            }
            WindowEvent::MouseWheel { delta, .. } if self.tab == Tab::Settings => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y as f64 * 48.0,
                    MouseScrollDelta::PixelDelta(pos) => pos.y,
                    _ => 0.0,
                };
                if dy != 0.0 {
                    let closed = self.settings.open_dropdown.take().is_some();
                    let max_sc =
                        panel_gdi::settings_max_scroll(self.settings.use_periods, self.logical_h);
                    let next = (self.settings.scroll - dy.round() as i32).clamp(0, max_sc);
                    if next != self.settings.scroll || closed {
                        self.settings.scroll = next;
                        self.hover = self.hit();
                        self.paint(state);
                        self.blit();
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } if self.tab == Tab::FreeSpace => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y as f64 * 48.0,
                    MouseScrollDelta::PixelDelta(pos) => pos.y,
                    _ => 0.0,
                };
                if dy != 0.0 {
                    let closed = std::mem::replace(&mut self.free.order_dropdown_open, false);
                    let max_sc = panel_gdi::free_max_scroll_for(&self.free, self.logical_h);
                    let next = (self.free.scroll - dy.round() as i32).clamp(0, max_sc);
                    if next != self.free.scroll || closed {
                        self.free.scroll = next;
                        self.hover = self.hit();
                        self.paint(state);
                        self.blit();
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } if self.tab == Tab::Logs => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y as f64 * 3.0,
                    MouseScrollDelta::PixelDelta(pos) => pos.y / 17.0,
                    _ => 0.0,
                };
                if dy != 0.0 {
                    let visible = panel_gdi::logs_visible_lines(self.logical_h);
                    let max_scroll = self.logs.lines.len().saturating_sub(visible);
                    let step = dy.abs().round().max(1.0) as usize;
                    let next = if dy > 0.0 {
                        self.logs.scroll.saturating_add(step).min(max_scroll)
                    } else {
                        self.logs.scroll.saturating_sub(step)
                    };
                    if next != self.logs.scroll {
                        self.logs.scroll = next;
                        self.paint(state);
                        self.blit();
                    }
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                let h = self.hit();
                if h == Some(Hit::Scrollbar) {
                    self.dragging_scroll = true;
                    self.hover = Some(Hit::Scrollbar);
                    self.pressed = None;
                    if self.scroll_to_y(self.cursor.1) {
                        self.paint(state);
                        self.blit();
                    }
                } else {
                    self.pressed = h;
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => {
                if self.dragging_scroll {
                    self.dragging_scroll = false;
                    self.hover = self.hit();
                    self.paint(state);
                    self.blit();
                    return None;
                }
                let released = self.hit();
                if self.tab == Tab::Settings
                    && released != Some(Hit::SetPeriodsInput)
                    && self.settings.periods_focused
                {
                    self.settings.periods_focused = false;
                }
                if self.photos.focused && released != Some(Hit::PhotosSearch) {
                    self.photos.focused = false;
                    self.paint(state);
                    self.blit();
                }
                let clicked = self.pressed.take().filter(|&h| Some(h) == released)?;
                match clicked {
                    Hit::Scrollbar => return None,
                    Hit::DismissDropdown => {
                        self.settings.open_dropdown = None;
                        self.free.order_dropdown_open = false;
                        self.hover = self.hit();
                        self.paint(state);
                        self.blit();
                        return None;
                    }
                    Hit::SetDropdownOption(sel, idx) => {
                        sel.apply(idx, &mut self.settings);
                        self.settings.dirty = true;
                        self.settings.open_dropdown = None;
                        self.hover = self.hit();
                        self.paint(state);
                        self.blit();
                        return None;
                    }
                    Hit::Tab(tab) | Hit::HelpJumpTab(tab) => {
                        self.switch_to_tab(tab, state);
                        return None;
                    }
                    Hit::BackupSecondCard => {
                        self.switch_to_tab(Tab::Settings, state);
                        self.settings.scroll = panel_gdi::settings_second_scroll(self.settings.use_periods, self.logical_h);
                        self.paint(state);
                        self.blit();
                        return None;
                    }
                    Hit::SetMirrorFolder => return Some(Action::ChooseMirror),
                    Hit::SetMirrorOff => return Some(Action::StopMirror),
                    Hit::SetRequireSecond | Hit::SetBackupHidden | Hit::SetFreeHidden => {
                        let on = match clicked {
                            Hit::SetBackupHidden => &mut self.settings.backup_hidden,
                            Hit::SetFreeHidden => &mut self.settings.free_hidden,
                            _ => &mut self.settings.require_second_copy,
                        };
                        *on = !*on;
                        self.settings.dirty = true;
                        self.paint(state);
                        self.blit();
                        return None;
                    }
                    Hit::FreeRecover => return Some(Action::Recover),
                    Hit::Photo(i) => return self.photos.path(i).map(Action::OpenFile),
                    Hit::PhotosSearch => {
                        self.photos.focused = true;
                        self.paint(state);
                        self.blit();
                        return None;
                    }
                    Hit::PhotosClear => {
                        self.photos.search.clear();
                        self.photos_changed(state);
                        return None;
                    }
                    Hit::PhotosFilter(f) => {
                        self.photos.filter = f;
                        self.photos_changed(state);
                        return None;
                    }
                    Hit::PhotosShowAll => {
                        self.photos.review = None;
                        self.photos_changed(state);
                        return None;
                    }
                    Hit::PhotosJump(older) => {
                        let to = self.photos.jump(older, self.logical_w, self.logical_h);
                        self.scroll_photos(to, state);
                        return None;
                    }
                    Hit::BackupAccountChip => {
                        self.switch_to_tab(Tab::Accounts, state);
                        return None;
                    }
                    Hit::BackupFreeKpi => {
                        self.switch_to_tab(Tab::FreeSpace, state);
                        return None;
                    }
                    Hit::BackupModeChip => {
                        self.switch_to_tab(Tab::Settings, state);
                        return None;
                    }
                    Hit::SetAutoCheck
                    | Hit::SetInterval
                    | Hit::SetAutoSave
                    | Hit::SetConcurrency
                    | Hit::SetMediaFilter
                    | Hit::SetMinFreeGb
                    | Hit::SetQuietHours
                    | Hit::SetVerifyDays
                    | Hit::SetFreeAlertGb
                    | Hit::SetNotifyMode
                    | Hit::SetDomain
                    | Hit::SetLanguage => {
                        if let Some(sel) = SettingSelect::from_hit(clicked) {
                            self.settings.open_dropdown =
                                if self.settings.open_dropdown == Some(sel) {
                                    None
                                } else {
                                    Some(sel)
                                };
                            self.hover = self.hit();
                            self.paint(state);
                            self.blit();
                        }
                        return None;
                    }
                    Hit::SetScopeAll => {
                        self.settings.use_periods = false;
                        self.settings.periods_focused = false;
                        self.settings.dirty = true;
                        self.clamp_scrolls();
                        self.paint(state);
                        self.blit();
                        return None;
                    }
                    Hit::SetScopePeriods => {
                        self.settings.use_periods = true;
                        self.settings.periods_focused = true;
                        self.settings.dirty = true;
                        self.clamp_scrolls();
                        self.paint(state);
                        self.blit();
                        return None;
                    }
                    Hit::SetPeriodsInput => {
                        self.settings.periods_focused = true;
                        self.paint(state);
                        self.blit();
                        return None;
                    }
                    Hit::SetPeriodQuick(idx) => {
                        use chrono::Datelike;
                        let now = chrono::Local::now();
                        let y = now.year();
                        let m = now.month();
                        match idx {
                            0 => append_period_token(
                                &mut self.settings.periods_input,
                                &y.to_string(),
                            ),
                            1 => append_period_token(
                                &mut self.settings.periods_input,
                                &(y - 1).to_string(),
                            ),
                            2 => {
                                let (sy, sm) = if m > 2 { (y, m - 2) } else { (y - 1, m + 10) };
                                append_period_token(
                                    &mut self.settings.periods_input,
                                    &format!("{sy:04}-{sm:02}..{y:04}-{m:02}"),
                                );
                            }
                            _ => self.settings.periods_input.clear(),
                        }
                        self.settings.periods_focused = true;
                        self.settings.dirty = true;
                        self.paint(state);
                        self.blit();
                        return None;
                    }
                    Hit::SetCheckNow => {
                        return Some(Action::ScanAccount);
                    }
                    Hit::SetToggleYear(yr) => {
                        let mut set = crate::criteria::parse_periods(&self.settings.periods_input)
                            .unwrap_or_default();
                        let avail_m = self.settings.available_months_in(yr);
                        let all_selected = if avail_m.is_empty() {
                            (1..=12).all(|m| set.contains(&(yr, m)))
                        } else {
                            avail_m.iter().all(|(m, _, _)| set.contains(&(yr, *m)))
                        };
                        if all_selected {
                            for m in 1..=12 {
                                set.remove(&(yr, m));
                            }
                        } else {
                            for m in 1..=12 {
                                set.insert((yr, m));
                            }
                        }
                        self.settings.periods_input = crate::criteria::format_periods(&set);
                        self.settings.dirty = true;
                        self.paint(state);
                        self.blit();
                        return None;
                    }
                    Hit::SetExpandYear(yr) => {
                        self.settings.expanded_year = Some(yr);
                        self.paint(state);
                        self.blit();
                        return None;
                    }
                    Hit::SetBackToYears => {
                        self.settings.expanded_year = None;
                        self.paint(state);
                        self.blit();
                        return None;
                    }
                    Hit::SetToggleMonth(yr, m) => {
                        let mut set = crate::criteria::parse_periods(&self.settings.periods_input)
                            .unwrap_or_default();
                        if !set.remove(&(yr, m)) {
                            set.insert((yr, m));
                        }
                        self.settings.periods_input = crate::criteria::format_periods(&set);
                        self.settings.dirty = true;
                        self.paint(state);
                        self.blit();
                        return None;
                    }
                    Hit::SetAutostart => {
                        self.settings.autostart = !self.settings.autostart;
                        self.settings.dirty = true;
                        self.paint(state);
                        self.blit();
                        return None;
                    }
                    Hit::SetAutoUpdate => {
                        self.settings.auto_update = !self.settings.auto_update;
                        self.settings.dirty = true;
                        self.paint(state);
                        self.blit();
                        return None;
                    }
                    Hit::SettingsSave => {
                        self.settings.open_dropdown = None;
                        if self.save_settings() {
                            self.paint(state);
                            self.blit();
                            return Some(Action::SettingsChanged);
                        }
                        self.paint(state);
                        self.blit();
                        return None;
                    }
                    Hit::SettingsReset => {
                        let def = Config::default();
                        self.settings.auto_check = def.auto_check;
                        self.settings.interval_hours = def.interval_hours;
                        self.settings.auto_save = def.auto_save;
                        self.settings.concurrency = def.concurrency;
                        self.settings.use_periods = false;
                        self.settings.periods_input.clear();
                        self.settings.periods_focused = false;
                        self.settings.media_filter = def.media_filter;
                        self.settings.min_free_gb = def.min_free_gb;
                        self.settings.quiet_hours = def.quiet_hours;
                        self.settings.verify_interval_days = def.verify_interval_days;
                        self.settings.free_alert_gb = def.free_alert_gb;
                        self.settings.notify_mode = def.notify_mode;
                        self.settings.domain = def.domain;
                        self.settings.language = def.language;
                        self.settings.auto_update = def.auto_update;
                        self.settings.require_second_copy = def.require_second_copy;
                        self.settings.backup_hidden = def.backup_hidden;
                        self.settings.free_hidden = def.free_hidden;
                        self.settings.dirty = true;
                        self.settings.open_dropdown = None;
                        self.settings.scroll = 0;
                        self.paint(state);
                        self.blit();
                        return None;
                    }
                    Hit::AccountsSyncAll => {
                        match Config::load().and_then(|mut c| {
                            c.sync_all_accounts = !c.sync_all_accounts;
                            c.save()
                        }) {
                            Ok(()) => {
                                self.reload_accounts();
                            }
                            Err(e) => {
                                self.reload_accounts();
                                self.accounts.save_error = Some(crate::i18n::tf(
                                    crate::i18n::T::LogNoGuardada,
                                    &[("e", &e)],
                                ));
                            }
                        }
                        self.paint(state);
                        self.blit();
                        return None;
                    }
                    Hit::BackupButton(Button::Pause) => {
                        return Some(Action::Primary(primary_action(state)))
                    }
                    Hit::BackupButton(Button::Folder)
                    | Hit::BackupDestChip
                    | Hit::AccountsOpenDest
                    | Hit::HelpOpenFolder => {
                        return Some(Action::OpenFolder);
                    }
                    Hit::BackupButton(Button::Release)
                    | Hit::BackupReleaseCard
                    | Hit::FreeActiveOpen => return Some(Action::Release),
                    Hit::FreeActivePause => return Some(Action::ReleaseTogglePause),
                    Hit::FreeQuickGoal(gb) => {
                        return Some(Action::ReleasePreset(FreePreset::TargetGb {
                            gb,
                            largest_first: self.free.quick_largest_first,
                        }));
                    }
                    Hit::FreeQuickOrder => {
                        self.free.order_dropdown_open = !self.free.order_dropdown_open;
                        self.hover = self.hit();
                        self.paint(state);
                        self.blit();
                        return None;
                    }
                    Hit::FreeOrderOption(idx) => {
                        self.free.quick_largest_first = idx == 0;
                        self.free.order_dropdown_open = false;
                        self.hover = self.hit();
                        self.paint(state);
                        self.blit();
                        return None;
                    }
                    Hit::FreeOpenIcloud => {
                        let _ = std::process::Command::new("explorer")
                            .arg("https://www.icloud.com/photos/")
                            .spawn();
                        return None;
                    }
                    Hit::AddAccount => return Some(Action::AddAccount),
                    Hit::SignInActive => return Some(Action::Primary(PrimaryAction::SignIn)),
                    Hit::LogoutActive => return Some(Action::Logout),
                    Hit::ChangeDest => return Some(Action::ChangeDest),
                    Hit::FreePresetRow(preset) => return Some(Action::ReleasePreset(preset)),
                    Hit::FreeRestore(idx) => {
                        if self.free.confirm_restore == Some(idx) {
                            self.free.confirm_restore = None;
                            if let Some(sess) = self
                                .free
                                .recent_deletions
                                .get(idx)
                                .map(|s| s.session.clone())
                            {
                                self.paint(state);
                                self.blit();
                                return Some(Action::RestoreSession(sess));
                            }
                        } else {
                            self.free.confirm_restore = Some(idx);
                            self.paint(state);
                            self.blit();
                        }
                        return None;
                    }
                    Hit::FreeOpenWizard => return Some(Action::Release),
                    Hit::FreeVerifyAll => return Some(Action::VerifyAll),
                    Hit::FreeResetAndVerify => return Some(Action::ResetAndVerify),
                    Hit::FreeVerifyFolder => return Some(Action::VerifyFolder),
                    Hit::FreeViewDeleted => {
                        if let Some(dest) = Config::load().ok().and_then(|c| c.account_dest()) {
                            let csv = dest.join(".icopia").join("borrados.csv");
                            if csv.exists() {
                                platform::open(&csv);
                            } else if dest.exists() {
                                platform::open(&dest);
                            }
                        }
                        return None;
                    }
                    Hit::LogsSource(src) => {
                        if src != self.logs.source {
                            self.logs.source = src;
                            self.restart_logs();
                            self.refresh(state);
                        }
                        return None;
                    }
                    Hit::LogsOnlyProblems => {
                        self.logs.only_problems = !self.logs.only_problems;
                        self.restart_logs();
                        self.refresh(state);
                        return None;
                    }
                    Hit::LogsRefresh => {
                        self.restart_logs();
                        self.refresh(state);
                        return None;
                    }
                    Hit::LogsCopy => {
                        self.copy_logs();
                        self.paint(state);
                        self.blit();
                        return None;
                    }
                    Hit::LogsExportZip => {
                        if self.export_rx.is_none() {
                            let (tx, rx) = std::sync::mpsc::channel();
                            self.export_rx = Some(rx);
                            std::thread::spawn(move || {
                                let _ = tx.send(crate::diag::export_bundle(&config::app_dir()).is_ok());
                            });
                        }
                        self.paint(state);
                        self.blit();
                        return None;
                    }
                    Hit::LogsOpenFolder => {
                        platform::open(&active_logs_dir(self.logs.source));
                        return None;
                    }
                    Hit::LogsClear => {
                        self.logs.scroll = 0;
                        self.logs_stamp = None;
                        self.request_logs(true);
                        self.refresh(state);
                        return None;
                    }
                    Hit::AccountRow(i) => {
                        if let Some(acc) = self.accounts.accounts.get(i).cloned() {
                            if self
                                .accounts
                                .active
                                .as_deref()
                                .is_none_or(|a| !a.eq_ignore_ascii_case(&acc))
                            {
                                return Some(Action::SwitchAccount(acc));
                            }
                        }
                        return None;
                    }
                }
            }
            _ => {}
        }
        None
    }
}
