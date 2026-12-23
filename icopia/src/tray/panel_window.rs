//! Main iCopy window on Windows: native title bar (minimize, maximize, resize, taskbar icon)
//! with Backup, Accounts, Logs, and Help tabs, and close-to-tray behavior so background backups continue.
use crate::download::BYTES_RECEIVED;
use crate::release_progress::ReleaseProgress;
use crate::tray::access::{id_of, Access};
use crate::tray::hover::Rect;
use crate::tray::icon::{self, APP};
use crate::tray::panel::{
    indicator, is_new_round, release_view, view, Measurements, PrimaryAction,
    ReleaseTone, RoundAverage, Speedometer, View,
};
use crate::tray::panel_gdi::{
    self, nav, AccountsView, Canvas, FreePreset, FreeSpaceView, Hit, LogSource, LogsView,
    PhotoFilter, PhotosView, SettingsView, Tab,
};
use crate::tray::state::{Phase, UiState};
use crate::tray::taskbar_progress::{self, TaskbarState};
use crate::tray::window_fit;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tao::dpi::{LogicalSize, PhysicalSize};
use tao::event::{ElementState, WindowEvent};
use tao::event_loop::EventLoopWindowTarget;
use tao::keyboard::ModifiersState;
use tao::platform::windows::WindowExtWindows;
use tao::window::{Icon as WindowIcon, Window, WindowBuilder, WindowId};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi as gdi;

mod actions;
mod focus;
mod keyboard;
mod loads;
mod mouse;
mod scroll;

use loads::{load_accounts_view, load_settings_view, LogStamp, LogsLoad, PhotosLoad};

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

pub struct Panel {
    /// Before the window, so that it is closed first.
    access: Access,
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
    /// Element with the keyboard focus (also the last one clicked: Tab goes on from there).
    focus: Option<Hit>,
    /// The focus is outlined: the keyboard is being used.
    focus_shown: bool,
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
        let window = WindowBuilder::new()
            .with_title("iCopy")
            .with_decorations(true)
            .with_resizable(true)
            .with_maximizable(true)
            .with_minimizable(true)
            .with_visible(false)
            .with_always_on_top(false)
            .with_window_icon(win_icon)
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
            access: Access::new(window.hwnd()),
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
            focus: None,
            focus_shown: false,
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

    /// Shows the photos of a release plan, before confirming it.
    pub fn show_review(&mut self, ids: Vec<String>, state: &UiState) {
        self.photos.review = Some(std::sync::Arc::new(ids));
        self.photos.search.clear();
        self.photos.filter = PhotoFilter::All;
        self.switch_to_tab(Tab::Photos, state);
        self.show_window(state);
        self.photos_changed(state);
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
        if !std::mem::replace(&mut self.positioned, true) {
            window_fit::place(self.window.hwnd() as HWND, (panel_gdi::DEFAULT_WIDTH, panel_gdi::DEFAULT_HEIGHT));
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

    /// Size the content was designed for; in a smaller window it is drawn smaller.
    fn design(&self) -> (i32, i32) {
        (760, (self.footer.height + panel_gdi::TAB_BAR_H).max(604))
    }

    fn update_min_size(&self) {
        let (w, h) = window_fit::min_size(window_fit::screen_scale(self.window.hwnd() as HWND), self.design());
        self.window.set_min_inner_size(Some(PhysicalSize::new(w, h)));
    }

    /// Takes the size of the window, in pixels.
    fn measure(&mut self, w: i32, h: i32) {
        self.scale = window_fit::content_scale(window_fit::screen_scale(self.window.hwnd() as HWND), (w, h), self.design());
        self.logical_w = (w as f32 / self.scale).round() as i32;
        self.logical_h = (h as f32 / self.scale).round() as i32;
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
            (r.right, r.bottom)
        };
        if w <= 0 || h <= 0 {
            return;
        }
        self.measure(w, h);
        if self
            .canvas
            .as_ref()
            .is_none_or(|l| l.width != w || l.height != h)
        {
            self.canvas = Some(Canvas::new(w, h));
        }
        let pulse = (self.t0.elapsed().as_secs_f32() / 1.6).fract();
        let v = self.current_view(state);
        let menu = self.settings.open_dropdown.is_some() || self.free.order_dropdown_open;
        let ring = self.focus.filter(|_| self.focus_shown && !menu);
        let contents = if ring.is_some() || self.access.active() { self.contents(state) } else { Default::default() };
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
        if let Some(target) = ring.and_then(|f| contents.find(f)) {
            nav::paint_focus(l, target.rect, self.dark, self.scale);
        }
        if self.access.active() {
            let title = format!("iCopy — {}", self.tab.label());
            self.access.update(&title, &contents.items, self.focus.map(|f| id_of(format!("{f:?}"))), self.scale);
        }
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

    /// Handles a window event. Returns the requested action, if any.
    pub fn event(&mut self, e: &WindowEvent, state: &UiState) -> Option<Action> {
        match e {
            // Closing the window hides it to the tray so background backups continue.
            WindowEvent::CloseRequested => self.hide(),
            WindowEvent::Resized(size) => {
                if size.width > 0 && size.height > 0 {
                    self.measure(size.width as i32, size.height as i32);
                    self.clamp_scrolls();
                    self.paint(state);
                    self.blit();
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => self.update_min_size(),
            WindowEvent::ModifiersChanged(m) => self.modifiers = *m,
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                return self.key(&event.logical_key, event.repeat, state);
            }
            _ => return self.mouse(e, state),
        }
        None
    }

}
