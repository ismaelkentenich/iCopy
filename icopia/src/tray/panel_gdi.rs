//! Progress panel drawing onto an in-memory bitmap: hand-painted anti-aliased shapes
//! and GDI text (Inter, embedded). Used by the tray and `examples/panel_demo`.
use crate::i18n::{t, T};
use crate::tray::icon::{self, APP};
use crate::tray::panel::{Indicator, ReleaseTone, View};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi as gdi;

/// Minimum panel size in pixels at 96 dpi (without the free-up-space section).
pub const WIDTH: i32 = 360;
pub const HEIGHT: i32 = 372;
/// Fixed left navigation sidebar width in logical pixels at 96 dpi.
pub const SIDEBAR_W: i32 = 228;
/// Comfortable default window size in logical pixels at 96 dpi.
pub const DEFAULT_WIDTH: i32 = 1016;
pub const DEFAULT_HEIGHT: i32 = 720;
/// Top header bar height in pixels at 96 dpi (inside the desktop main pane).
pub const TAB_BAR_H: i32 = 76;
/// Maximum content column width when the window is wide or maximized (divisible cleanly for 2 & 3 buttons).
const MAX_CONTENT_WIDTH: i32 = 762;
/// Same, for the desktop window's main pane.
const MAX_PANE_WIDTH: i32 = 900;
const P: i32 = 16;
/// Corner radius of cards.
const CARD_R: i32 = 16;
/// Height of the footer with buttons.
const FOOTER_HEIGHT: i32 = 64;
/// Free-up-space card: where it starts, its height, and how much the panel grows with it.
const RELEASE_Y: i32 = 300;
const RELEASE_HEIGHT: i32 = 116;
const EXTRA_RELEASE: i32 = RELEASE_HEIGHT + 8;

/// Panel height (96 dpi) for this view: grows if the free-up-space section is present.
pub fn height(v: &View) -> i32 {
    if v.release.is_some() {
        HEIGHT + EXTRA_RELEASE
    } else {
        HEIGHT
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Pause,
    /// "Free up space…" (only when backup is up to date).
    Release,
    Folder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Backup,
    Accounts,
    FreeSpace,
    Settings,
    Logs,
    Help,
}

impl Tab {
    pub const ALL: [Tab; 6] = [
        Tab::Backup,
        Tab::Accounts,
        Tab::FreeSpace,
        Tab::Settings,
        Tab::Logs,
        Tab::Help,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tab::Backup => t(T::TabCopia),
            Tab::Accounts => t(T::TabCuentas),
            Tab::FreeSpace => t(T::TabLiberar),
            Tab::Settings => t(T::TabAjustes),
            Tab::Logs => t(T::TabLogs),
            Tab::Help => t(T::TabAyuda),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FreePreset {
    AllDownloaded,
    VideosOnly,
    DownloadedPeriods,
    Keep6Months,
    Keep1Year,
    CustomPeriods,
    TargetGb { gb: u64, largest_first: bool },
}

pub const FREE_QUICK_GBS: [u64; 3] = [5, 15, 50];
pub const MAX_FREE_HISTORY: usize = 5;

#[derive(Debug, Clone, Default)]
pub struct FreeSpaceView {
    pub active_account: Option<String>,
    pub all_items: u64,
    pub all_bytes: u64,
    pub photos_count: u64,
    pub photos_bytes: u64,
    pub videos_count: u64,
    pub videos_bytes: u64,
    pub protected_items: u64,
    pub protected_bytes: u64,
    pub periods_spec: Option<String>,
    pub periods_items: u64,
    pub periods_bytes: u64,
    pub keep_6m_items: u64,
    pub keep_6m_bytes: u64,
    pub keep_1y_items: u64,
    pub keep_1y_bytes: u64,
    pub quick_largest_first: bool,
    pub has_deleted_csv: bool,
    pub recent_deletions: Vec<crate::registry::DeleteSession>,
    /// Index of session waiting for second click to confirm restore.
    pub confirm_restore: Option<usize>,
    /// Inline local verification progress `(done, total)` when active.
    pub verifying: Option<(usize, usize)>,
    /// Live or recent release status shown directly on the Free up tab.
    pub active_release: Option<crate::tray::panel::ReleaseView>,
    pub release_can_pause: bool,
    pub release_paused: bool,
    /// True when the quick-goal sort order dropdown (`Largest` / `Oldest`) is open.
    pub order_dropdown_open: bool,
    /// Vertical scroll offset in 96-dpi pixels for the Free up body.
    pub scroll: i32,
}

impl FreeSpaceView {
    pub fn presets(&self) -> Vec<FreePreset> {
        let mut v = vec![FreePreset::AllDownloaded, FreePreset::VideosOnly];
        if self.periods_spec.is_some() {
            v.push(FreePreset::DownloadedPeriods);
        }
        v.push(FreePreset::Keep6Months);
        v.push(FreePreset::Keep1Year);
        v.push(FreePreset::CustomPeriods);
        v
    }
}

#[derive(Debug, Clone, Default)]
pub struct SettingsView {
    /// Select controls the user explicitly changed in this editing session.
    pub edited_fields: std::collections::BTreeSet<SettingSelect>,
    pub auto_check: bool,
    pub interval_hours: u64,
    pub auto_save: bool,
    pub concurrency: usize,
    pub use_periods: bool,
    pub periods_input: String,
    pub periods_focused: bool,
    /// Periods (`YYYY-MM`) discovered in the active account's latest iCloud scan.
    pub available_periods: Vec<crate::registry::PeriodAvailability>,
    /// When `Some(year)`, shows only the discovered months of `year` for toggling.
    pub expanded_year: Option<i32>,
    pub media_filter: crate::config::MediaFilter,
    pub min_free_gb: u64,
    pub quiet_hours: Option<String>,
    pub verify_interval_days: u32,
    pub free_alert_gb: u64,
    pub notify_mode: crate::config::NotifyMode,
    pub domain: crate::config::Domain,
    pub language: Option<String>,
    pub autostart: bool,
    pub auto_update: bool,
    pub saved_flash: bool,
    /// True when the user modified settings that haven't been saved yet.
    pub dirty: bool,
    /// Error message when saving config or autostart failed.
    pub save_error: Option<String>,
    /// Currently open select dropdown in Settings, if any.
    pub open_dropdown: Option<SettingSelect>,
    /// Vertical scroll offset in 96-dpi pixels for the Settings body.
    pub scroll: i32,
}

/// Multi-option fields in the Settings tab rendered as select dropdowns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SettingSelect {
    AutoCheck,
    Interval,
    AutoSave,
    Concurrency,
    MediaFilter,
    MinFreeGb,
    QuietHours,
    VerifyDays,
    FreeAlertGb,
    NotifyMode,
    Domain,
    Language,
}

impl SettingSelect {
    pub const ALL: [SettingSelect; 12] = [
        SettingSelect::AutoCheck,
        SettingSelect::Interval,
        SettingSelect::AutoSave,
        SettingSelect::Concurrency,
        SettingSelect::MediaFilter,
        SettingSelect::MinFreeGb,
        SettingSelect::QuietHours,
        SettingSelect::VerifyDays,
        SettingSelect::FreeAlertGb,
        SettingSelect::NotifyMode,
        SettingSelect::Domain,
        SettingSelect::Language,
    ];

    pub fn to_hit(self) -> Hit {
        match self {
            SettingSelect::AutoCheck => Hit::SetAutoCheck,
            SettingSelect::Interval => Hit::SetInterval,
            SettingSelect::AutoSave => Hit::SetAutoSave,
            SettingSelect::Concurrency => Hit::SetConcurrency,
            SettingSelect::MediaFilter => Hit::SetMediaFilter,
            SettingSelect::MinFreeGb => Hit::SetMinFreeGb,
            SettingSelect::QuietHours => Hit::SetQuietHours,
            SettingSelect::VerifyDays => Hit::SetVerifyDays,
            SettingSelect::FreeAlertGb => Hit::SetFreeAlertGb,
            SettingSelect::NotifyMode => Hit::SetNotifyMode,
            SettingSelect::Domain => Hit::SetDomain,
            SettingSelect::Language => Hit::SetLanguage,
        }
    }

    pub fn from_hit(h: Hit) -> Option<SettingSelect> {
        Some(match h {
            Hit::SetAutoCheck => SettingSelect::AutoCheck,
            Hit::SetInterval => SettingSelect::Interval,
            Hit::SetAutoSave => SettingSelect::AutoSave,
            Hit::SetConcurrency => SettingSelect::Concurrency,
            Hit::SetMediaFilter => SettingSelect::MediaFilter,
            Hit::SetMinFreeGb => SettingSelect::MinFreeGb,
            Hit::SetQuietHours => SettingSelect::QuietHours,
            Hit::SetVerifyDays => SettingSelect::VerifyDays,
            Hit::SetFreeAlertGb => SettingSelect::FreeAlertGb,
            Hit::SetNotifyMode => SettingSelect::NotifyMode,
            Hit::SetDomain => SettingSelect::Domain,
            Hit::SetLanguage => SettingSelect::Language,
            _ => return None,
        })
    }

    pub fn options(self) -> Vec<String> {
        match self {
            SettingSelect::AutoCheck => vec![t(T::AjustesAuto).into(), t(T::AjustesManual).into()],
            SettingSelect::Interval => [1, 2, 4, 6, 12, 24]
                .into_iter()
                .map(|h| format!("{h} h"))
                .collect(),
            SettingSelect::AutoSave => vec![
                t(T::AjustesAutoSaveOn).into(),
                t(T::AjustesAutoSaveOff).into(),
            ],
            SettingSelect::Concurrency => {
                [1, 2, 3, 5, 8].into_iter().map(|n| n.to_string()).collect()
            }
            SettingSelect::MediaFilter => vec![
                t(T::AjustesMediaTodos).into(),
                t(T::AjustesMediaFotos).into(),
                t(T::AjustesMediaVideos).into(),
                t(T::AjustesMediaSinLive).into(),
            ],
            SettingSelect::MinFreeGb => [0, 5, 10, 20, 50]
                .into_iter()
                .map(|v| {
                    if v == 0 {
                        t(T::AjustesNo).into()
                    } else {
                        format!("{v} GB")
                    }
                })
                .collect(),
            SettingSelect::QuietHours => vec![
                t(T::AjustesNo).into(),
                "09:00-18:00".into(),
                "22:00-07:00".into(),
                "08:00-20:00".into(),
            ],
            SettingSelect::VerifyDays => [0, 7, 30, 90]
                .into_iter()
                .map(|v| {
                    if v == 0 {
                        t(T::AjustesNo).into()
                    } else {
                        format!("{v} d")
                    }
                })
                .collect(),
            SettingSelect::FreeAlertGb => [0, 5, 10, 25, 50]
                .into_iter()
                .map(|v| {
                    if v == 0 {
                        t(T::AjustesNo).into()
                    } else {
                        format!("> {v} GB")
                    }
                })
                .collect(),
            SettingSelect::NotifyMode => vec![
                t(T::AjustesNotifTodas).into(),
                t(T::AjustesNotifErrores).into(),
                t(T::AjustesNotifNo).into(),
            ],
            SettingSelect::Domain => vec!["icloud.com".into(), "icloud.com.cn".into()],
            SettingSelect::Language => vec![
                t(T::AjustesIdiomaAuto).into(),
                "English".into(),
                "Português".into(),
                "Español".into(),
            ],
        }
    }

    pub fn selected_index(self, s: &SettingsView) -> usize {
        match self {
            SettingSelect::AutoCheck => usize::from(!s.auto_check),
            SettingSelect::Interval => [1, 2, 4, 6, 12, 24]
                .iter()
                .position(|&h| h == s.interval_hours)
                .unwrap_or(2),
            SettingSelect::AutoSave => usize::from(!s.auto_save),
            SettingSelect::Concurrency => [1, 2, 3, 5, 8]
                .iter()
                .position(|&n| n == s.concurrency)
                .unwrap_or(2),
            SettingSelect::MediaFilter => match s.media_filter {
                crate::config::MediaFilter::All => 0,
                crate::config::MediaFilter::PhotosOnly => 1,
                crate::config::MediaFilter::VideosOnly => 2,
                crate::config::MediaFilter::SkipLiveMov => 3,
            },
            SettingSelect::MinFreeGb => [0, 5, 10, 20, 50]
                .iter()
                .position(|&v| v == s.min_free_gb)
                .unwrap_or(0),
            SettingSelect::QuietHours => [
                None,
                Some("09:00-18:00"),
                Some("22:00-07:00"),
                Some("08:00-20:00"),
            ]
            .iter()
            .position(|&p| p == s.quiet_hours.as_deref())
            .unwrap_or(0),
            SettingSelect::VerifyDays => [0, 7, 30, 90]
                .iter()
                .position(|&v| v == s.verify_interval_days)
                .unwrap_or(0),
            SettingSelect::FreeAlertGb => [0, 5, 10, 25, 50]
                .iter()
                .position(|&v| v == s.free_alert_gb)
                .unwrap_or(0),
            SettingSelect::NotifyMode => match s.notify_mode {
                crate::config::NotifyMode::All => 0,
                crate::config::NotifyMode::ErrorsOnly => 1,
                crate::config::NotifyMode::Off => 2,
            },
            SettingSelect::Domain => match s.domain {
                crate::config::Domain::Com => 0,
                crate::config::Domain::Cn => 1,
            },
            SettingSelect::Language => match s.language.as_deref() {
                Some("en") => 1,
                Some("pt") => 2,
                Some("es") => 3,
                _ => 0,
            },
        }
    }

    pub fn apply(self, idx: usize, s: &mut SettingsView) {
        s.edited_fields.insert(self);
        match self {
            SettingSelect::AutoCheck => s.auto_check = idx == 0,
            SettingSelect::Interval => {
                if let Some(&h) = [1, 2, 4, 6, 12, 24].get(idx) {
                    s.interval_hours = h;
                }
            }
            SettingSelect::AutoSave => s.auto_save = idx == 0,
            SettingSelect::Concurrency => {
                if let Some(&n) = [1, 2, 3, 5, 8].get(idx) {
                    s.concurrency = n;
                }
            }
            SettingSelect::MediaFilter => {
                use crate::config::MediaFilter as M;
                if let Some(&m) = [M::All, M::PhotosOnly, M::VideosOnly, M::SkipLiveMov].get(idx) {
                    s.media_filter = m;
                }
            }
            SettingSelect::MinFreeGb => {
                if let Some(&v) = [0, 5, 10, 20, 50].get(idx) {
                    s.min_free_gb = v;
                }
            }
            SettingSelect::QuietHours => {
                if let Some(&q) = [
                    None,
                    Some("09:00-18:00"),
                    Some("22:00-07:00"),
                    Some("08:00-20:00"),
                ]
                .get(idx)
                {
                    s.quiet_hours = q.map(str::to_string);
                }
            }
            SettingSelect::VerifyDays => {
                if let Some(&v) = [0, 7, 30, 90].get(idx) {
                    s.verify_interval_days = v;
                }
            }
            SettingSelect::FreeAlertGb => {
                if let Some(&v) = [0, 5, 10, 25, 50].get(idx) {
                    s.free_alert_gb = v;
                }
            }
            SettingSelect::NotifyMode => {
                use crate::config::NotifyMode as N;
                if let Some(&n) = [N::All, N::ErrorsOnly, N::Off].get(idx) {
                    s.notify_mode = n;
                }
            }
            SettingSelect::Domain => {
                use crate::config::Domain as D;
                if let Some(&d) = [D::Com, D::Cn].get(idx) {
                    s.domain = d;
                }
            }
            SettingSelect::Language => {
                if let Some(&l) = [None, Some("en"), Some("pt"), Some("es")].get(idx) {
                    s.language = l.map(str::to_string);
                }
            }
        }
    }

    pub fn row_rect(self, use_periods: bool, canvas_w: i32) -> (i32, i32, i32, i32) {
        match self {
            SettingSelect::AutoCheck => settings_sync_row_rect(0, canvas_w),
            SettingSelect::Interval => settings_sync_row_rect(1, canvas_w),
            SettingSelect::AutoSave => settings_sync_row_rect(2, canvas_w),
            SettingSelect::Concurrency => settings_sync_row_rect(3, canvas_w),
            SettingSelect::MediaFilter => settings_storage_row_rect(0, use_periods, canvas_w),
            SettingSelect::MinFreeGb => settings_storage_row_rect(1, use_periods, canvas_w),
            SettingSelect::QuietHours => settings_storage_row_rect(2, use_periods, canvas_w),
            SettingSelect::VerifyDays => settings_storage_row_rect(3, use_periods, canvas_w),
            SettingSelect::FreeAlertGb => settings_storage_row_rect(4, use_periods, canvas_w),
            SettingSelect::NotifyMode => settings_app_row_rect(0, use_periods, canvas_w),
            SettingSelect::Domain => settings_app_row_rect(1, use_periods, canvas_w),
            SettingSelect::Language => settings_app_row_rect(2, use_periods, canvas_w),
        }
    }

    pub fn box_rect(self, use_periods: bool, canvas_w: i32) -> (i32, i32, i32, i32) {
        let (rx, ry, rw, rh) = self.row_rect(use_periods, canvas_w);
        (rx + rw - 172, ry + (rh - 30) / 2, 158, 30)
    }
}

impl SettingsView {
    /// Years from the latest listing plus saved years with no discovered items. Selected years
    /// remain visible so users can see and remove selections that currently match nothing.
    pub fn available_years(&self) -> Vec<(i32, u64, u64)> {
        let mut map: std::collections::BTreeMap<i32, (u64, u64)> = Default::default();
        for p in &self.available_periods {
            let e = map.entry(p.year).or_insert((0, 0));
            e.0 += p.total;
            e.1 += p.pending;
        }
        let selected: std::collections::BTreeSet<i32> =
            crate::criteria::parse_periods(&self.periods_input)
                .unwrap_or_default()
                .into_iter()
                .map(|(year, _)| year)
                .collect();
        let mut years: Vec<_> = selected
            .iter()
            .map(|year| {
                let (total, pending) = map.get(year).copied().unwrap_or_default();
                (*year, total, pending)
            })
            .collect();
        years.sort_by_key(|(year, _, _)| std::cmp::Reverse(*year));
        years.truncate(8);
        for (year, (total, pending)) in map.into_iter().rev() {
            if years.len() == 8 {
                break;
            }
            if !selected.contains(&year) {
                years.push((year, total, pending));
            }
        }
        years.sort_by_key(|(year, _, _)| std::cmp::Reverse(*year));
        years
    }

    /// Discovered months present in `year`: `(month, total_items, pending_items)`, newest to oldest.
    pub fn available_months_in(&self, year: i32) -> Vec<(u8, u64, u64)> {
        self.available_periods
            .iter()
            .filter(|p| p.year == year)
            .map(|p| (p.month, p.total, p.pending))
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LogSource {
    #[default]
    Metrics,
    Summary,
    App,
    Bridge,
}

#[derive(Debug, Clone, Default)]
pub struct LogsView {
    pub source: LogSource,
    pub path: Option<String>,
    pub lines: Vec<String>,
    /// Scroll offset in lines from the bottom (0 = pinned to latest).
    pub scroll: usize,
    /// Brief "Copied!" feedback flag after clicking Copy or pressing Ctrl+C.
    pub copied: bool,
    /// Brief "Exported!" feedback flag after exporting diagnostic `.zip`.
    pub exported: bool,
}

#[derive(Debug, Clone, Default)]
pub struct AccountsView {
    pub active: Option<String>,
    pub accounts: Vec<String>,
    pub base_dest: Option<String>,
    pub sync_all: bool,
    pub save_error: Option<String>,
}

/// Interactive element under the cursor in the tabbed main window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Tab(Tab),
    BackupButton(Button),
    BackupReleaseCard,
    BackupFreeKpi,
    BackupAccountChip,
    BackupModeChip,
    BackupDestChip,
    AccountRow(usize),
    AccountsSyncAll,
    AccountsOpenDest,
    AddAccount,
    SignInActive,
    LogoutActive,
    ChangeDest,
    FreeActivePause,
    FreeActiveOpen,
    FreeQuickGoal(u64),
    FreeQuickOrder,
    FreeOrderOption(usize),
    FreePresetRow(FreePreset),
    FreeRestore(usize),
    FreeOpenIcloud,
    FreeOpenWizard,
    FreeVerifyAll,
    FreeVerifyFolder,
    FreeResetAndVerify,
    FreeViewDeleted,
    SetAutoCheck,
    SetInterval,
    SetAutoSave,
    SetConcurrency,
    SetScopeAll,
    SetScopePeriods,
    SetPeriodsInput,
    SetPeriodQuick(usize),
    SetCheckNow,
    SetToggleYear(i32),
    SetExpandYear(i32),
    SetBackToYears,
    SetToggleMonth(i32, u8),
    SetMediaFilter,
    SetMinFreeGb,
    SetQuietHours,
    SetVerifyDays,
    SetFreeAlertGb,
    SetNotifyMode,
    SetDomain,
    SetLanguage,
    SetDropdownOption(SettingSelect, usize),
    DismissDropdown,
    SetAutostart,
    SetAutoUpdate,
    SettingsSave,
    SettingsReset,
    LogsSource(LogSource),
    LogsRefresh,
    LogsCopy,
    LogsExportZip,
    LogsOpenFolder,
    LogsClear,
    Scrollbar,
    HelpJumpTab(Tab),
    HelpOpenFolder,
}

/// Footer layout: panel height (96 dpi) and whether it includes the free-up-space button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Footer {
    pub height: i32,
    pub release: bool,
}

impl Default for Footer {
    fn default() -> Self {
        Footer {
            height: HEIGHT,
            release: false,
        }
    }
}

pub fn footer(v: &View) -> Footer {
    Footer {
        height: height(v),
        release: v.release_button,
    }
}

impl Footer {
    pub fn buttons(self) -> Vec<Button> {
        if self.release {
            vec![Button::Pause, Button::Release, Button::Folder]
        } else {
            vec![Button::Pause, Button::Folder]
        }
    }
}

/// Horizontal content bounds `(offset_x, content_width)` at 96 dpi (classic single-view panel).
/// Centers the content cleanly when the window is wider than `MAX_CONTENT_WIDTH`.
pub fn content_bounds(canvas_w: i32) -> (i32, i32) {
    let cw = canvas_w.clamp(WIDTH, MAX_CONTENT_WIDTH);
    let ox = ((canvas_w - cw) / 2).max(0);
    (ox, cw)
}

/// Horizontal content bounds `(offset_x, content_width)` for the desktop window's main pane
/// (positioned cleanly to the right of the fixed left sidebar).
pub fn desktop_bounds(canvas_w: i32) -> (i32, i32) {
    let avail = (canvas_w - SIDEBAR_W).max(WIDTH);
    let cw = avail.clamp(WIDTH, MAX_PANE_WIDTH);
    let ox = SIDEBAR_W + ((avail - cw) / 2).max(0);
    (ox, cw)
}

/// Footer button rectangle inside the desktop main pane (to the right of the sidebar).
pub fn desktop_button_rect_in(
    b: Button,
    footer: Footer,
    canvas_w: i32,
    canvas_h: i32,
) -> (i32, i32, i32, i32) {
    let buttons = footer.buttons();
    let i = buttons.iter().position(|&x| x == b).unwrap_or(0) as i32;
    footer_button_rect(i, buttons.len() as i32, canvas_w, canvas_h.max(footer.height))
}

/// Desktop Backup footer button under `(x, y)` at 96 dpi.
pub fn desktop_button_at_in(
    x: f64,
    y: f64,
    footer: Footer,
    canvas_w: i32,
    canvas_h: i32,
) -> Option<Button> {
    footer.buttons().into_iter().find(|&b| {
        let (bx, by, bw, bh) = desktop_button_rect_in(b, footer, canvas_w, canvas_h);
        x >= bx as f64 && x < (bx + bw) as f64 && y >= by as f64 && y < (by + bh) as f64
    })
}

/// Rectangle `(x, y, width, height)` of a button, in pixels at 96 dpi for the default `WIDTH`.
pub fn button_rect(b: Button, footer: Footer) -> (i32, i32, i32, i32) {
    button_rect_in(b, footer, WIDTH, footer.height)
}

/// Rectangle `(x, y, width, height)` of a button inside a window of `(canvas_w, canvas_h)` at 96 dpi.
pub fn button_rect_in(
    b: Button,
    footer: Footer,
    canvas_w: i32,
    canvas_h: i32,
) -> (i32, i32, i32, i32) {
    let buttons = footer.buttons();
    let n = buttons.len() as i32;
    let (ox, cw) = content_bounds(canvas_w);
    let w = (cw - 2 * P - 8 * (n - 1)) / n;
    let h = canvas_h.max(footer.height);
    let y = h - FOOTER_HEIGHT + (FOOTER_HEIGHT - 32) / 2;
    let i = buttons.iter().position(|&x| x == b).unwrap_or(0) as i32;
    (ox + P + i * (w + 8), y, w, 32)
}

/// Button under a point in pixels at 96 dpi (default `WIDTH`).
pub fn button_at(x: f64, y: f64, footer: Footer) -> Option<Button> {
    button_at_in(x, y, footer, WIDTH, footer.height)
}

/// Button under a point in pixels at 96 dpi inside a window of `(canvas_w, canvas_h)`.
pub fn button_at_in(
    x: f64,
    y: f64,
    footer: Footer,
    canvas_w: i32,
    canvas_h: i32,
) -> Option<Button> {
    footer.buttons().into_iter().find(|&b| {
        let (bx, by, bw, bh) = button_rect_in(b, footer, canvas_w, canvas_h);
        x >= bx as f64 && x < (bx + bw) as f64 && y >= by as f64 && y < (by + bh) as f64
    })
}

/// Does Windows use dark theme for apps?
pub fn dark_theme() -> bool {
    winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize")
        .and_then(|k| k.get_value::<u32, _>("AppsUseLightTheme"))
        .map(|v| v == 0)
        .unwrap_or(false)
}

pub(crate) type Rgb = [u8; 3];

pub(crate) struct Palette {
    pub(crate) bg: Rgb,
    pub(crate) footer: Rgb,
    pub(crate) line: Rgb,
    pub(crate) card: Rgb,
    pub(crate) card_border: Rgb,
    pub(crate) text: Rgb,
    pub(crate) secondary: Rgb,
    pub(crate) track: Rgb,
    pub(crate) accent: Rgb,
    pub(crate) accent_text: Rgb,
    /// Primary button fill: deep blue so white text has sufficient contrast (>= 4.5:1).
    pub(crate) accent_btn: Rgb,
    pub(crate) accent_btn_hover: Rgb,
    pub(crate) btn: Rgb,
    pub(crate) btn_hover: Rgb,
    pub(crate) btn_border: Rgb,
    pub(crate) green: Rgb,
    pub(crate) gray: Rgb,
    pub(crate) orange: Rgb,
    pub(crate) red: Rgb,
    /// "Free up space" accent (deleting in iCloud): amber.
    pub(crate) amber: Rgb,
}

pub(crate) const LIGHT: Palette = Palette {
    bg: [243, 245, 244],
    footer: [255, 255, 255],
    line: [236, 239, 238],
    card: [255, 255, 255],
    card_border: [231, 235, 233],
    text: [16, 22, 19],
    secondary: [92, 102, 97],
    track: [230, 235, 233],
    accent: [18, 112, 68],
    accent_text: [255, 255, 255],
    accent_btn: [20, 108, 67],
    accent_btn_hover: [14, 88, 54],
    btn: [255, 255, 255],
    btn_hover: [243, 246, 245],
    btn_border: [213, 220, 217],
    green: [18, 112, 68],
    gray: [142, 152, 147],
    orange: [172, 78, 0],
    red: [194, 40, 28],
    amber: [156, 84, 0],
};

pub(crate) const DARK: Palette = Palette {
    bg: [13, 16, 15],
    footer: [21, 25, 23],
    line: [35, 41, 38],
    card: [21, 25, 23],
    card_border: [33, 39, 36],
    text: [240, 244, 242],
    secondary: [152, 164, 158],
    track: [42, 50, 46],
    accent: [74, 214, 146],
    accent_text: [255, 255, 255],
    accent_btn: [20, 116, 72],
    accent_btn_hover: [22, 132, 82],
    btn: [28, 34, 31],
    btn_hover: [37, 44, 40],
    btn_border: [50, 59, 54],
    green: [74, 214, 146],
    gray: [116, 128, 122],
    orange: [251, 146, 60],
    red: [248, 113, 113],
    amber: [251, 191, 36],
};

fn colorref(c: Rgb) -> u32 {
    c[0] as u32 | (c[1] as u32) << 8 | (c[2] as u32) << 16
}

/// In-memory bitmap (BGRA, top-down) with its DC.
pub struct Canvas {
    dc: gdi::HDC,
    bmp: gdi::HBITMAP,
    old: gdi::HGDIOBJ,
    bits: *mut u8,
    pub width: i32,
    pub height: i32,
}

impl Canvas {
    pub fn new(width: i32, height: i32) -> Canvas {
        unsafe {
            let dc = gdi::CreateCompatibleDC(std::ptr::null_mut());
            let mut info: gdi::BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = std::mem::size_of::<gdi::BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = width;
            info.bmiHeader.biHeight = -height;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            let mut bits = std::ptr::null_mut();
            let bmp = gdi::CreateDIBSection(
                dc,
                &info,
                gdi::DIB_RGB_COLORS,
                &mut bits,
                std::ptr::null_mut(),
                0,
            );
            let old = gdi::SelectObject(dc, bmp);
            Canvas {
                dc,
                bmp,
                old,
                bits: bits as *mut u8,
                width,
                height,
            }
        }
    }

    pub fn dc(&self) -> gdi::HDC {
        self.dc
    }

    /// BGRA pixels.
    pub fn pixels(&self) -> &[u8] {
        unsafe {
            gdi::GdiFlush();
            std::slice::from_raw_parts(self.bits, (self.width * self.height * 4) as usize)
        }
    }

    fn pixels_mut(&mut self) -> &mut [u8] {
        unsafe {
            gdi::GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.width * self.height * 4) as usize)
        }
    }

    /// Anti-aliased rounded rectangle (coordinates in physical pixels).
    /// Uses fast zero-sqrt interior fills for straight edges and rounded-rect bodies,
    /// reserving SDF corner math strictly for the 4 small corner arcs.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn box_fill(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgb, alpha: f32) {
        self.box_shape((x, y, w, h), r, c, alpha, false);
    }

    /// Filled rounded rectangle with a 1-pixel border.
    pub(crate) fn box_frame(&mut self, (x, y, w, h): (f32, f32, f32, f32), r: f32, border: Rgb, bg: Rgb) {
        self.box_shape((x, y, w, h), r, border, 1.0, true);
        self.box_shape((x + 1.0, y + 1.0, w - 2.0, h - 2.0), r - 1.0, bg, 1.0, false);
    }

    /// `hollow` leaves out the inside of the rows without corners (all but 2 pixels per side), for a
    /// border whose surface is about to be painted over.
    fn box_shape(&mut self, (x, y, w, h): (f32, f32, f32, f32), r: f32, c: Rgb, alpha: f32, hollow: bool) {
        if w <= 0.0 || h <= 0.0 || alpha <= 0.0 {
            return;
        }
        let (width, height) = (self.width, self.height);
        let px = self.pixels_mut();
        let r = r.max(0.0).min(w / 2.0).min(h / 2.0);
        let x0 = (x.floor() as i32).max(0);
        let x1 = ((x + w).ceil() as i32).min(width);
        let y0 = (y.floor() as i32).max(0);
        let y1 = ((y + h).ceil() as i32).min(height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }

        let fill_span = |px: &mut [u8], py: i32, sx0: i32, sx1: i32| {
            if sx0 >= sx1 {
                return;
            }
            let row_start = (py * width + sx0) as usize * 4;
            let row_end = (py * width + sx1) as usize * 4;
            if alpha >= 1.0 {
                // As 32-bit words: about 20x faster than writing 4-byte groups.
                let (a, words, b) = unsafe { px[row_start..row_end].align_to_mut::<u32>() };
                debug_assert!(a.is_empty() && b.is_empty(), "bitmap rows are 4-byte aligned");
                words.fill(u32::from_le_bytes([c[2], c[1], c[0], 255]));
            } else {
                let a_u = (alpha * 256.0).round() as u32;
                let inv_u = 256 - a_u;
                let (cb, cg, cr) = (c[2] as u32 * a_u, c[1] as u32 * a_u, c[0] as u32 * a_u);
                for chunk in px[row_start..row_end].as_chunks_mut::<4>().0 {
                    chunk[0] = ((chunk[0] as u32 * inv_u + cb) >> 8) as u8;
                    chunk[1] = ((chunk[1] as u32 * inv_u + cg) >> 8) as u8;
                    chunk[2] = ((chunk[2] as u32 * inv_u + cr) >> 8) as u8;
                    chunk[3] = 255;
                }
            }
        };

        let ix0 = (x.ceil() as i32).clamp(x0, x1);
        let ix1 = ((x + w).floor() as i32).clamp(ix0, x1);
        let iy0 = (y.ceil() as i32).clamp(y0, y1);
        let iy1 = ((y + h).floor() as i32).clamp(iy0, y1);

        // Fast path 1: straight rectangle (r == 0). Zero sqrt, SIMD-friendly interior fill.
        if r <= 0.001 {
            for py in y0..y1 {
                if py >= iy0 && py < iy1 {
                    if x0 < ix0 {
                        let cov =
                            ((x0 as f32 + 1.0).min(x + w) - (x0 as f32).max(x)).clamp(0.0, 1.0);
                        let a = cov * alpha;
                        if a > 0.0 {
                            let i = ((py * width + x0) * 4) as usize;
                            for (k, ch) in [2usize, 1, 0].into_iter().enumerate() {
                                px[i + k] =
                                    (px[i + k] as f32 * (1.0 - a) + c[ch] as f32 * a + 0.5) as u8;
                            }
                            px[i + 3] = 255;
                        }
                    }
                    fill_span(px, py, ix0, ix1);
                    if ix1 < x1 {
                        let pxl = ix1;
                        let cov =
                            ((pxl as f32 + 1.0).min(x + w) - (pxl as f32).max(x)).clamp(0.0, 1.0);
                        let a = cov * alpha;
                        if a > 0.0 {
                            let i = ((py * width + pxl) * 4) as usize;
                            for (k, ch) in [2usize, 1, 0].into_iter().enumerate() {
                                px[i + k] =
                                    (px[i + k] as f32 * (1.0 - a) + c[ch] as f32 * a + 0.5) as u8;
                            }
                            px[i + 3] = 255;
                        }
                    }
                } else {
                    let ycov = ((py as f32 + 1.0).min(y + h) - (py as f32).max(y)).clamp(0.0, 1.0);
                    for pxl in x0..x1 {
                        let xcov =
                            ((pxl as f32 + 1.0).min(x + w) - (pxl as f32).max(x)).clamp(0.0, 1.0);
                        let a = xcov * ycov * alpha;
                        if a > 0.0 {
                            let i = ((py * width + pxl) * 4) as usize;
                            for (k, ch) in [2usize, 1, 0].into_iter().enumerate() {
                                px[i + k] =
                                    (px[i + k] as f32 * (1.0 - a) + c[ch] as f32 * a + 0.5) as u8;
                            }
                            px[i + 3] = 255;
                        }
                    }
                }
            }
            return;
        }

        // Fast path 2: rounded rectangle — fast-fill flat interior spans, SDF only on the 4 corner boxes.
        let (cx, cy, hx, hy) = (x + w / 2.0, y + h / 2.0, w / 2.0 - r, h / 2.0 - r);
        let rx0 = ((x + r).ceil() as i32).clamp(ix0, ix1);
        let rx1 = ((x + w - r).floor() as i32).clamp(rx0, ix1);
        let ry0 = ((y + r).ceil() as i32).clamp(iy0, iy1);
        let ry1 = ((y + h - r).floor() as i32).clamp(ry0, iy1);

        let sdf_pixel = |px: &mut [u8], py: i32, pxl: i32| {
            let qx = (pxl as f32 + 0.5 - cx).abs() - hx;
            let qy = (py as f32 + 0.5 - cy).abs() - hy;
            let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
            let d = outside + qx.max(qy).min(0.0) - r;
            let cov = (0.5 - d).clamp(0.0, 1.0)
                * ((pxl as f32 + 1.0).min(x + w) - (pxl as f32).max(x)).clamp(0.0, 1.0)
                * ((py as f32 + 1.0).min(y + h) - (py as f32).max(y)).clamp(0.0, 1.0);
            let a = cov * alpha;
            if a > 0.0 {
                let i = ((py * width + pxl) * 4) as usize;
                for (k, ch) in [2usize, 1, 0].into_iter().enumerate() {
                    px[i + k] = (px[i + k] as f32 * (1.0 - a) + c[ch] as f32 * a + 0.5) as u8;
                }
                px[i + 3] = 255;
            }
        };

        for py in y0..y1 {
            if py >= ry0 && py < ry1 {
                for pxl in x0..ix0 {
                    sdf_pixel(px, py, pxl);
                }
                if hollow && ix1 - ix0 > 4 {
                    fill_span(px, py, ix0, ix0 + 2);
                    fill_span(px, py, ix1 - 2, ix1);
                } else {
                    fill_span(px, py, ix0, ix1);
                }
                for pxl in ix1..x1 {
                    sdf_pixel(px, py, pxl);
                }
            } else if py >= iy0 && py < iy1 {
                for pxl in x0..rx0 {
                    sdf_pixel(px, py, pxl);
                }
                fill_span(px, py, rx0, rx1);
                for pxl in rx1..x1 {
                    sdf_pixel(px, py, pxl);
                }
            } else {
                for pxl in x0..x1 {
                    sdf_pixel(px, py, pxl);
                }
            }
        }
    }

    /// Mixes `c` into every pixel of a rounded rectangle; `f(x, y)` (pixels from its corner) gives color and opacity.
    fn shade(&mut self, (x, y, w, h): (f32, f32, f32, f32), r: f32, f: impl Fn(f32, f32) -> (Rgb, f32)) {
        let (width, height) = (self.width, self.height);
        let r = r.min(w / 2.0).min(h / 2.0);
        let (cx, cy, hx, hy) = (x + w / 2.0, y + h / 2.0, w / 2.0 - r, h / 2.0 - r);
        let (x0, x1) = ((x.floor() as i32).max(0), ((x + w).ceil() as i32).min(width));
        let (y0, y1) = ((y.floor() as i32).max(0), ((y + h).ceil() as i32).min(height));
        let px = self.pixels_mut();
        for py in y0..y1 {
            let fy = py as f32 + 0.5;
            let qy = (fy - cy).abs() - hy;
            for pxl in x0..x1 {
                let fx = pxl as f32 + 0.5;
                let qx = (fx - cx).abs() - hx;
                let d = if qx > 0.0 && qy > 0.0 { (qx * qx + qy * qy).sqrt() - r } else { qx.max(qy) - r };
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                let (c, alpha) = f(fx - x, fy - y);
                let a = cov * alpha;
                if a <= 0.0 {
                    continue;
                }
                let i = ((py * width + pxl) * 4) as usize;
                for (k, ch) in [2usize, 1, 0].into_iter().enumerate() {
                    px[i + k] = (px[i + k] as f32 * (1.0 - a) + c[ch] as f32 * a + 0.5) as u8;
                }
                px[i + 3] = 255;
            }
        }
    }

    /// Diagonal gradient with faint concentric rings coming from the bottom-right corner. Computing it is
    /// the most expensive part of a frame, so the finished surface is kept and copied.
    fn gradient(&mut self, (x, y, w, h): (f32, f32, f32, f32), r: f32, from: Rgb, to: Rgb, scale: f32) {
        let (x, y, w, h) = (x.round() as i32, y.round() as i32, w.round() as i32, h.round() as i32);
        if w <= 0 || h <= 0 {
            return;
        }
        let key = (w, h, r.to_bits(), scale.to_bits(), from, to);
        GRADIENTS.with_borrow_mut(|cache| {
            if !cache.iter().any(|(k, _)| *k == key) {
                if cache.len() >= 4 {
                    cache.remove(0);
                }
                cache.push((key, gradient_colors(w, h, from, to, scale)));
            }
            let Some((_, colors)) = cache.iter().find(|(k, _)| *k == key) else { return };
            let (width, height) = (self.width, self.height);
            let px = self.pixels_mut();
            let corner = r.ceil() as i32;
            for row in 0.max(-y)..h.min(height - y) {
                // Straight part of the row: plain copy. Corners: anti-aliased.
                let inset = if row < corner || row >= h - corner { corner.min(w / 2) } else { 0 };
                let (a, b) = ((x + inset).max(0), (x + w - inset).min(width));
                if a < b {
                    let src = ((row * w + a - x) * 4) as usize;
                    let dst = ((((y + row) * width) + a) * 4) as usize;
                    let len = ((b - a) * 4) as usize;
                    px[dst..dst + len].copy_from_slice(&colors[src..src + len]);
                }
                let dy = (corner as f32 - row as f32 - 0.5).max(row as f32 + 0.5 - (h - corner) as f32);
                for col in (0..inset).chain(w - inset..w) {
                    let pxl = x + col;
                    if pxl < 0 || pxl >= width {
                        continue;
                    }
                    let dx = (corner as f32 - col as f32 - 0.5).max(col as f32 + 0.5 - (w - corner) as f32);
                    let cov = (corner as f32 + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
                    let (s, d) = (((row * w + col) * 4) as usize, ((((y + row) * width) + pxl) * 4) as usize);
                    for k in 0..3 {
                        px[d + k] = (px[d + k] as f32 * (1.0 - cov) + colors[s + k] as f32 * cov + 0.5) as u8;
                    }
                    px[d + 3] = 255;
                }
            }
        });
    }

    /// Rounded bar filled with diagonal stripes.
    fn hatch(&mut self, area: (f32, f32, f32, f32), r: f32, c: Rgb, scale: f32) {
        let period = 6.0 * scale;
        // The stripes depend only on `x + y`: one entry per diagonal.
        let start = (0.5 - area.0.rem_euclid(1.0)).rem_euclid(1.0) + (0.5 - area.1.rem_euclid(1.0)).rem_euclid(1.0);
        let stripes: Vec<f32> = (0..(area.2 + area.3).max(0.0) as usize + 3)
            .map(|k| {
                let d = (((k as f32 + start) / period).fract() - 0.5).abs() * period * std::f32::consts::FRAC_1_SQRT_2;
                (d - 0.9 * scale + 0.5).clamp(0.0, 1.0) * 0.75
            })
            .collect();
        self.shade(area, r, |x, y| {
            let k = ((x + y - start).max(0.0) + 0.5) as usize;
            (c, stripes.get(k).copied().unwrap_or(0.0))
        });
    }

    /// Half-circle gauge: `(cx, cy)` is the center of its flat side.
    fn gauge(&mut self, (cx, cy): (f32, f32), radius: f32, thick: f32, fraction: f32, track: Rgb, c: Rgb) {
        use std::f32::consts::PI;
        let mid = radius - thick / 2.0;
        let end = fraction.clamp(0.0, 1.0) * PI;
        let half = thick / 2.0;
        let (inner, outer) = ((mid - half - 0.5).max(0.0), mid + half + 0.5);
        let area = (cx - radius - 1.0, cy - radius - 1.0, radius * 2.0 + 2.0, radius + 1.0);
        for (color, limit) in [(track, PI), (c, end)] {
            // Nothing to fill, or a track that the full gauge would cover.
            if limit <= 0.0 || (color == track && end >= PI) {
                continue;
            }
            self.shade(area, 0.0, |x, y| {
                let (dx, dy) = (x - radius - 1.0, radius + 1.0 - y);
                let d2 = dx * dx + dy * dy;
                if d2 < inner * inner || d2 > outer * outer {
                    return (color, 0.0);
                }
                let ring = half - (d2.sqrt() - mid).abs() + 0.5;
                if ring <= 0.0 {
                    return (color, 0.0);
                }
                let angle = PI - dy.atan2(dx);
                (color, ring.min(1.0) * ((limit - angle) * mid + 0.5).clamp(0.0, 1.0))
            });
            for a in [0.0, limit] {
                let (px, py) = (cx - mid * a.cos(), cy - mid * a.sin());
                self.box_fill(px - half, py - half, thick, thick, half, color, 1.0);
            }
        }
    }

    /// Saves the pixels of an area `(x0, y0, x1, y1)` into `saved`, or puts them back.
    fn copy_area(&mut self, (x0, y0, x1, y1): (i32, i32, i32, i32), saved: &mut Vec<u8>, save: bool) {
        let (x0, x1, width) = (x0.clamp(0, self.width), x1.clamp(0, self.width), self.width);
        let (y0, y1) = (y0.clamp(0, self.height), y1.clamp(0, self.height));
        let len = ((x1 - x0).max(0) * 4) as usize;
        if len == 0 {
            return;
        }
        let px = self.pixels_mut();
        if save {
            saved.clear();
            for row in y0..y1 {
                let at = ((row * width + x0) * 4) as usize;
                saved.extend_from_slice(&px[at..at + len]);
            }
        } else {
            for (row, line) in (y0..y1).zip(saved.chunks_exact(len)) {
                let at = ((row * width + x0) * 4) as usize;
                px[at..at + len].copy_from_slice(line);
            }
        }
    }

    /// Unpremultiplied RGBA image.
    pub(crate) fn image(&mut self, rgba: &[u8], n: i32, x: i32, y: i32) {
        let width = self.width;
        let px = self.pixels_mut();
        for j in 0..n {
            for i in 0..n {
                let s = ((j * n + i) * 4) as usize;
                let a = rgba[s + 3] as f32 / 255.0;
                let d = (((y + j) * width + x + i) * 4) as usize;
                for (k, channel) in [2usize, 1, 0].into_iter().enumerate() {
                    px[d + k] =
                        (px[d + k] as f32 * (1.0 - a) + rgba[s + channel] as f32 * a).round() as u8;
                }
            }
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            gdi::SelectObject(self.dc, self.old);
            gdi::DeleteObject(self.bmp);
            gdi::DeleteDC(self.dc);
        }
    }
}

type GradientKey = (i32, i32, u32, u32, Rgb, Rgb);

thread_local! {
    /// Last few gradient surfaces (BGRA), by size, radius, scale, and colors.
    static GRADIENTS: std::cell::RefCell<Vec<(GradientKey, Vec<u8>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn gradient_colors(w: i32, h: i32, from: Rgb, to: Rgb, scale: f32) -> Vec<u8> {
    let (wf, hf) = (w as f32, h as f32);
    let (ox, oy, step) = (wf * 0.98, hf * 1.15, 30.0 * scale);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for row in 0..h {
        for col in 0..w {
            let (x, y) = (col as f32 + 0.5, row as f32 + 0.5);
            let k = (x / wf * 0.65 + y / hf * 0.35).clamp(0.0, 1.0);
            let dist = ((x - ox).powi(2) + (y - oy).powi(2)).sqrt();
            let ring = (1.0 - ((dist / step).fract() - 0.5).abs() * step / scale).clamp(0.0, 1.0);
            let glow = if dist < step * 6.5 { ring * 0.10 } else { 0.0 };
            for i in [2, 1, 0] {
                let v = from[i] as f32 + (to[i] as f32 - from[i] as f32) * k;
                out.push((v + (255.0 - v) * glow) as u8);
            }
            out.push(255);
        }
    }
    out
}

/// Handle to a font owned by the per-thread cache (creating fonts on every frame is slow).
#[derive(Clone, Copy)]
pub(crate) struct Font {
    h: gdi::HFONT,
    size: i32,
    semibold: bool,
    family: &'static str,
}

thread_local! {
    /// Fonts by (pixel size, semibold, family). Never freed: there are about 15 per display scale.
    static FONTS: std::cell::RefCell<std::collections::HashMap<(i32, bool, &'static str), gdi::HFONT>> =
        std::cell::RefCell::default();
}

impl Font {
    pub(crate) fn new(em: f32, semibold: bool) -> Font {
        Self::family(em, semibold, crate::ui_font::family())
    }

    /// Another font family (e.g. "Segoe MDL2 Assets" for icons).
    pub(crate) fn family(em: f32, semibold: bool, family: &'static str) -> Font {
        let size = em.round() as i32;
        let h = FONTS.with_borrow_mut(|fonts| {
            *fonts.entry((size, semibold, family)).or_insert_with(|| {
                let name: Vec<u16> = family.encode_utf16().chain([0]).collect();
                let weight = if semibold { 600 } else { 400 };
                unsafe {
                    gdi::CreateFontW(
                        -size,
                        0,
                        0,
                        0,
                        weight,
                        0,
                        0,
                        0,
                        1,
                        0,
                        0,
                        // ClearType does not smooth vertically and tints thin strokes: large text and icons use grayscale.
                        if size >= 26 || family.starts_with("Segoe MDL2") { gdi::ANTIALIASED_QUALITY } else { gdi::CLEARTYPE_QUALITY } as u32,
                        0,
                        name.as_ptr(),
                    )
                }
            })
        });
        Font { h, size, semibold, family }
    }

    /// Font handle able to draw `s`: names in other scripts need the system font.
    fn handle_for(&self, s: &str) -> gdi::HFONT {
        if self.family == crate::ui_font::family() && !crate::ui_font::covers(s) {
            Self::family(self.size as f32, self.semibold, crate::ui_font::FALLBACK).h
        } else {
            self.h
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Align {
    Left,
    Right,
    Center,
}

pub(crate) fn text(dc: gdi::HDC, f: &Font, s: &str, c: Rgb, r: (f32, f32, f32, f32), al: Align) {
    if s.is_empty() {
        return; // DrawTextW with a dangling empty string pointer fails
    }
    let w: Vec<u16> = s.encode_utf16().collect();
    let mut rc = RECT {
        left: r.0.round() as i32,
        top: r.1.round() as i32,
        right: (r.0 + r.2).round() as i32,
        bottom: (r.1 + r.3).round() as i32,
    };
    unsafe {
        let old = gdi::SelectObject(dc, f.handle_for(s));
        gdi::SetTextColor(dc, colorref(c));
        gdi::SetBkMode(dc, gdi::TRANSPARENT as i32);
        // Text that fits is drawn directly (half the cost of DrawTextW, which is only needed to
        // shorten with an ellipsis).
        let mut size = std::mem::zeroed();
        if gdi::GetTextExtentPoint32W(dc, w.as_ptr(), w.len() as i32, &mut size) != 0
            && size.cx <= rc.right - rc.left
        {
            let room = rc.right - rc.left - size.cx;
            let x = rc.left
                + match al {
                    Align::Left => 0,
                    Align::Center => room / 2,
                    Align::Right => room,
                };
            let y = rc.top + (rc.bottom - rc.top - size.cy) / 2;
            // Icon strokes are hairlines: a second pass gives them the weight of the text next to them.
            for _ in 0..if f.family.starts_with("Segoe MDL2") { 2 } else { 1 } {
                gdi::ExtTextOutW(dc, x, y, 0, std::ptr::null(), w.as_ptr(), w.len() as u32, std::ptr::null());
            }
            gdi::SelectObject(dc, old);
            return;
        }
        let al = match al {
            Align::Left => gdi::DT_LEFT,
            Align::Right => gdi::DT_RIGHT,
            Align::Center => gdi::DT_CENTER,
        };
        gdi::DrawTextW(
            dc,
            w.as_ptr(),
            w.len() as i32,
            &mut rc,
            al | gdi::DT_SINGLELINE | gdi::DT_VCENTER | gdi::DT_END_ELLIPSIS | gdi::DT_NOPREFIX,
        );
        gdi::SelectObject(dc, old);
    }
}

pub(crate) fn text_width(dc: gdi::HDC, f: &Font, s: &str) -> f32 {
    let w: Vec<u16> = s.encode_utf16().collect();
    unsafe {
        let old = gdi::SelectObject(dc, f.handle_for(s));
        let mut size = std::mem::zeroed();
        gdi::GetTextExtentPoint32W(dc, w.as_ptr(), w.len() as i32, &mut size);
        gdi::SelectObject(dc, old);
        size.cx as f32
    }
}

/// Multi-line text (word-wrapped), aligned top-left.
pub(crate) fn wrapped_text(dc: gdi::HDC, f: &Font, s: &str, c: Rgb, r: (f32, f32, f32, f32)) {
    if s.is_empty() {
        return;
    }
    let w: Vec<u16> = s.encode_utf16().collect();
    let mut rc = RECT {
        left: r.0.round() as i32,
        top: r.1.round() as i32,
        right: (r.0 + r.2).round() as i32,
        bottom: (r.1 + r.3).round() as i32,
    };
    unsafe {
        let old = gdi::SelectObject(dc, f.handle_for(s));
        gdi::SetTextColor(dc, colorref(c));
        gdi::SetBkMode(dc, gdi::TRANSPARENT as i32);
        if let Some((lines, line_h)) = wrap_lines(dc, &w, rc.right - rc.left, rc.bottom - rc.top) {
            for (n, line) in lines.into_iter().enumerate() {
                let y = rc.top + n as i32 * line_h;
                let line = &w[line];
                gdi::ExtTextOutW(dc, rc.left, y, 0, std::ptr::null(), line.as_ptr(), line.len() as u32, std::ptr::null());
            }
            gdi::SelectObject(dc, old);
            return;
        }
        gdi::DrawTextW(
            dc,
            w.as_ptr(),
            w.len() as i32,
            &mut rc,
            gdi::DT_LEFT | gdi::DT_WORDBREAK | gdi::DT_END_ELLIPSIS | gdi::DT_NOPREFIX,
        );
        gdi::SelectObject(dc, old);
    }
}

/// Splits text at spaces so that each line fits in `width`; also returns the line height. It measures once,
/// several times cheaper than `DrawTextW`. `None` if a word or the whole text does not fit, or has no Latin
/// word breaks: `DrawTextW` handles those.
fn wrap_lines(dc: gdi::HDC, w: &[u16], width: i32, height: i32) -> Option<(Vec<std::ops::Range<usize>>, i32)> {
    const SPACE: u16 = b' ' as u16;
    const NEWLINE: u16 = b'\n' as u16;
    if w.iter().any(|&c| (c < SPACE && c != NEWLINE) || c >= 0x2e80) {
        return None;
    }
    // `ends[i]`: width of the text up to and including character `i`.
    let mut ends = vec![0i32; w.len()];
    let mut size = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        gdi::GetTextExtentExPointW(dc, w.as_ptr(), w.len() as i32, 0, std::ptr::null_mut(), ends.as_mut_ptr(), &mut size)
    };
    if ok == 0 || size.cy <= 0 {
        return None;
    }
    let (mut lines, mut start, mut space) = (Vec::new(), 0, None);
    for (i, &c) in w.iter().enumerate() {
        if c == NEWLINE {
            lines.push(start..i);
            (start, space) = (i + 1, None);
            continue;
        }
        if c == SPACE {
            space = Some(i);
            continue;
        }
        let before = if start == 0 { 0 } else { ends[start - 1] };
        if ends[i] - before > width {
            let at = space?;
            lines.push(start..at);
            (start, space) = (at + 1, None);
            if ends[i] - ends[at] > width {
                return None;
            }
        }
    }
    lines.push(start..w.len());
    (lines.len() as i32 * size.cy <= height).then_some((lines, size.cy))
}

/// Logical rectangle `(x, y, w, h)` at 96 dpi.
type Area = (i32, i32, i32, i32);

/// Drawing helper in logical (96 dpi) coordinates: shared look for cards, buttons, bars, and text.
/// `dy` is the vertical scroll offset subtracted from every `y`.
struct Pen<'a> {
    l: &'a mut Canvas,
    p: &'static Palette,
    dark: bool,
    s: f32,
    dy: i32,
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Primary,
    Plain,
    /// Plain with a red label (destructive or sign-out).
    Danger,
    /// Plain with a dimmed label.
    Muted,
    /// Plain with an accent label.
    Accent,
    /// Second click pending: filled amber.
    Warn,
}

impl<'a> Pen<'a> {
    fn new(l: &'a mut Canvas, dark: bool, s: f32) -> Pen<'a> {
        Pen { l, p: if dark { &DARK } else { &LIGHT }, dark, s, dy: 0 }
    }

    /// Canvas size in logical pixels.
    fn size(&self) -> (i32, i32) {
        ((self.l.width as f32 / self.s).round() as i32, (self.l.height as f32 / self.s).round() as i32)
    }

    fn px(&self, (x, y, w, h): Area) -> (f32, f32, f32, f32) {
        (x as f32 * self.s, (y - self.dy) as f32 * self.s, w as f32 * self.s, h as f32 * self.s)
    }

    fn fill(&mut self, r: Area, radius: i32, c: Rgb, alpha: f32) {
        let (x, y, w, h) = self.px(r);
        self.l.box_fill(x, y, w, h, radius as f32 * self.s, c, alpha);
    }

    /// Filled rounded rectangle with a 1-pixel border.
    fn frame(&mut self, r: Area, radius: i32, border: Rgb, bg: Rgb) {
        let (x, y, w, h) = self.px(r);
        self.l.box_frame((x, y, w, h), radius as f32 * self.s, border, bg);
    }

    /// Standard surface; `hot` = clickable and under the cursor.
    fn card(&mut self, r: Area, hot: bool) {
        let (border, bg) = if hot { (self.p.accent, self.p.btn_hover) } else { (self.p.card_border, self.p.card) };
        self.frame(r, CARD_R, border, bg);
    }

    /// Hairline separator.
    fn line(&mut self, x: i32, y: i32, w: i32) {
        let (x, y, w, _) = self.px((x, y, w, 0));
        self.l.box_fill(x, y, w, self.s.round().max(1.0), 0.0, self.p.line, 1.0);
    }

    /// Soft tinted square with an icon.
    fn badge(&mut self, (x, y): (i32, i32), side: i32, glyph: &str, c: Rgb) {
        self.fill((x, y, side, side), side * 3 / 10, c, if self.dark { 0.14 } else { 0.10 });
        self.icon(side * 2 / 5 + 1, glyph, c, (x, y, side, side));
    }

    /// Progress bar; without a fraction, an animated segment.
    fn bar(&mut self, (x, y, w, h): Area, fraction: Option<f64>, pulse: f32, c: Rgb) {
        let (bx, by, bw, bh) = self.px((x, y, w, h));
        self.l.box_fill(bx, by, bw, bh, bh / 2.0, self.p.track, 1.0);
        let (x0, x1) = match fraction {
            Some(f) if f > 0.0 => (bx, bx + (bw * f.min(1.0) as f32).max(bh)),
            Some(_) => return,
            None => {
                let seg = bw * 0.3;
                let x = bx - seg + (bw + seg) * pulse;
                (x.max(bx), (x + seg).min(bx + bw))
            }
        };
        self.l.box_fill(x0, by, x1 - x0, bh, bh / 2.0, c, 1.0);
    }

    fn button(&mut self, r: Area, label: &str, look: Look, hover: bool) {
        let p = self.p;
        let (border, bg, color) = match look {
            Look::Primary if hover => (p.accent_btn_hover, p.accent_btn_hover, p.accent_text),
            Look::Primary => (p.accent_btn, p.accent_btn, p.accent_text),
            Look::Warn => (p.amber, p.amber, if self.dark { [20, 24, 29] } else { [255, 255, 255] }),
            _ => (
                p.btn_border,
                if hover { p.btn_hover } else { p.btn },
                match look {
                    Look::Danger => p.red,
                    Look::Muted => p.secondary,
                    Look::Accent => p.accent,
                    _ => p.text,
                },
            ),
        };
        self.frame(r, r.3 / 2, border, bg);
        let bold = matches!(look, Look::Primary | Look::Warn);
        let size = if r.3 < 30 || self.width(13, bold, label) > r.2 - 12 { 12 } else { 13 };
        self.text(size, bold, label, color, (r.0 + 6, r.1, r.2 - 12, r.3), Align::Center);
    }

    fn text(&self, size: i32, bold: bool, s: &str, c: Rgb, r: Area, al: Align) {
        text(self.l.dc, &Font::new(size as f32 * self.s, bold), s, c, self.px(r), al);
    }

    fn wrapped(&self, size: i32, s: &str, c: Rgb, r: Area) {
        wrapped_text(self.l.dc, &Font::new(size as f32 * self.s, false), s, c, self.px(r));
    }

    fn icon(&self, size: i32, glyph: &str, c: Rgb, r: Area) {
        text(self.l.dc, &Font::family(size as f32 * self.s, false, "Segoe MDL2 Assets"), glyph, c, self.px(r), Align::Center);
    }

    fn width(&self, size: i32, bold: bool, s: &str) -> i32 {
        (text_width(self.l.dc, &Font::new(size as f32 * self.s, bold), s) / self.s).ceil() as i32
    }

    /// Small heading above a card.
    fn section(&self, label: &str, x: i32, card_y: i32, w: i32) {
        self.text(14, true, label, self.p.text, (x + 2, card_y - 28, w, 20), Align::Left);
    }

    /// Window background; the footer is painted later, over the scrolled content.
    fn background(&mut self) {
        self.l.box_fill(0.0, 0.0, self.l.width as f32, self.l.height as f32, 0.0, self.p.bg, 1.0);
    }

    /// Footer area: same color as the page; in tabs that scroll, the content fades out above it.
    fn footer_bar(&mut self, fade: bool) {
        let (w, h) = self.size();
        self.dy = 0;
        let y = h - FOOTER_HEIGHT;
        self.fill((SIDEBAR_W, y, w - SIDEBAR_W + 1, FOOTER_HEIGHT + 1), 0, self.p.bg, 1.0);
        if fade {
            self.fade(y - 12, false);
        }
    }

    /// 12-pixel strip of the page color, solid at the top (`down`) or at the bottom.
    fn fade(&mut self, y: i32, down: bool) {
        let (w, _) = self.size();
        for i in 0..6 {
            let k = if down { 6 - i } else { i + 1 };
            self.fill((SIDEBAR_W, y + i * 2, w - SIDEBAR_W + 1, 2), 0, self.p.bg, k as f32 / 7.0);
        }
    }

    /// Highlight surface of each tab, for white text.
    fn hero(&mut self, r: Area, tone: Hero) {
        let (from, to) = match tone {
            Hero::Good => ([8, 66, 42], [24, 128, 80]),
            Hero::Paused => ([38, 48, 44], [78, 94, 87]),
            Hero::Attention => ([110, 46, 6], [168, 82, 14]),
            Hero::Error => ([106, 22, 20], [176, 46, 38]),
        };
        let area = self.px(r);
        self.l.gradient(area, CARD_R as f32 * self.s, from, to, self.s);
    }

    /// White bar over a [`Pen::hero`].
    fn hero_bar(&mut self, r @ (x, y, w, h): Area, fraction: Option<f64>, pulse: f32) {
        self.fill(r, h / 2, WHITE, 0.22);
        match fraction {
            Some(f) if f > 0.0 => self.fill((x, y, ((w as f64 * f.min(1.0)) as i32).max(h), h), h / 2, WHITE, 1.0),
            Some(_) => {}
            None => {
                let seg = w * 3 / 10;
                let from = x - seg + ((w + seg) as f32 * pulse) as i32;
                let (a, b) = (from.max(x), (from + seg).min(x + w));
                if b > a {
                    self.fill((a, y, b - a, h), h / 2, WHITE, 1.0);
                }
            }
        }
    }

    /// Text that drops to a smaller size before it would be cut.
    fn text_fit(&self, sizes: [i32; 2], s: &str, c: Rgb, r: Area, al: Align) {
        let size = if self.width(sizes[0], true, s) <= r.2 { sizes[0] } else { sizes[1] };
        self.text(size, true, s, c, r, al);
    }
}

const WHITE: Rgb = [255, 255, 255];
/// Secondary text over a hero surface.
const HERO_SOFT: Rgb = [222, 236, 229];

#[derive(Clone, Copy)]
enum Hero {
    Good,
    Paused,
    Attention,
    Error,
}

fn tone_color(p: &Palette, tone: ReleaseTone) -> Rgb {
    match tone {
        ReleaseTone::Active => p.amber,
        ReleaseTone::Done => p.green,
        ReleaseTone::Problem => p.orange,
    }
}

/// "Freeing up space" card, shared by the Backup and Free up tabs. `reserve` keeps room for buttons.
fn paint_release_card(pen: &mut Pen, r: Area, v: &crate::tray::panel::ReleaseView, pulse: f32, hot: bool, reserve: i32) {
    let (x, y, w, _) = r;
    let col = tone_color(pen.p, v.tone);
    pen.card(r, hot);
    let (ix, iw) = (x + 18, w - 36);
    pen.text(14, true, &v.title, pen.p.text, (ix, y + 12, iw - reserve, 20), Align::Left);
    let pct = v.fraction.map(|f| format!("{}%", (f.clamp(0.0, 1.0) * 100.0).round() as u32));
    pen.text(12, true, &v.subtitle, col, (ix, y + 35, iw - 56, 18), Align::Left);
    if let Some(pct) = &pct {
        pen.text(13, true, pct, col, (ix + iw - 52, y + 35, 52, 18), Align::Right);
    }
    pen.bar((ix, y + 59, iw, 6), v.fraction, pulse, col);
    pen.text(12, false, &v.line, pen.p.text, (ix, y + 71, iw, 17), Align::Left);
    pen.text(12, false, &v.line2, pen.p.secondary, (ix, y + 88, iw, 17), Align::Left);
}

/// Paints the full panel (classic single-view layout, used by examples and tests).
pub fn paint(l: &mut Canvas, v: &View, dark: bool, scale: f32, hover: Option<Button>, pulse: f32) {
    paint_compact_panel(l, v, dark, scale, hover.map(Hit::BackupButton), pulse);
}

/// Rectangle `(x, y, w, h)` of a navigation item in the left sidebar at 96 dpi.
pub fn tab_rect(tab: Tab, _canvas_w: i32) -> (i32, i32, i32, i32) {
    let y = match tab {
        Tab::Backup => 106,
        Tab::FreeSpace => 148,
        Tab::Accounts => 190,
        Tab::Settings => 266,
        Tab::Logs => 308,
        Tab::Help => 350,
    };
    (22, y, SIDEBAR_W - 32, 38)
}

/// Bottom account & status mini-card in the left sidebar at 96 dpi.
pub fn sidebar_account_rect(canvas_h: i32) -> (i32, i32, i32, i32) {
    (22, (canvas_h - 82).max(400), SIDEBAR_W - 32, 60)
}

/// Footer button `idx` of `n`: equal widths, capped so they stay buttons on wide windows.
fn footer_button_rect(idx: i32, n: i32, canvas_w: i32, canvas_h: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let w = ((cw - 2 * P - 8 * (n - 1)) / n).min(196);
    (ox + P + idx * (w + 8), canvas_h - FOOTER_HEIGHT + (FOOTER_HEIGHT - 38) / 2, w, 38)
}

const FREE_BASE_Y: i32 = TAB_BAR_H + 38;
const FREE_ACTIVE_H: i32 = RELEASE_HEIGHT;
const FREE_SUM_H: i32 = 140;
const FREE_GOAL_H: i32 = 62;
const FREE_ROW_H: i32 = 58;

fn free_active_offset(has_active_release: bool) -> i32 {
    if has_active_release {
        FREE_ACTIVE_H + 12
    } else {
        0
    }
}

fn free_goal_y(has_active_release: bool) -> i32 {
    FREE_BASE_Y + free_active_offset(has_active_release) + FREE_SUM_H + 46
}

fn free_list_y(has_active_release: bool) -> i32 {
    free_goal_y(has_active_release) + FREE_GOAL_H + 10
}

fn free_hist_card_y(has_active_release: bool, presets_len: usize) -> i32 {
    free_list_y(has_active_release) + presets_len as i32 * FREE_ROW_H + 4 + 46
}

/// Occasional tools of the Free up tab: action, icon, title, and explanation.
const FREE_TOOLS: [(Hit, &str, T, T); 3] = [
    (Hit::FreeVerifyFolder, "\u{E8B7}", T::LibTabVerificarOtra, T::LibHerrCarpetaSub),
    (Hit::FreeResetAndVerify, "\u{E72C}", T::FreeBtnResetVerify, T::LibHerrResetSub),
    (Hit::FreeViewDeleted, "\u{E8A5}", T::LibTabBorrados, T::LibHerrBorradosSub),
];

fn free_tools_y(has_active_release: bool, presets_len: usize, hist_count: usize) -> i32 {
    let hist = hist_count.min(MAX_FREE_HISTORY) as i32;
    let y = free_hist_card_y(has_active_release, presets_len);
    if hist > 0 {
        y + 44 + hist * 38 + 46
    } else {
        y
    }
}

fn free_tool_rect(has_active: bool, presets_len: usize, hist_count: usize, idx: usize, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let y = free_tools_y(has_active, presets_len, hist_count) + 2 + idx as i32 * FREE_ROW_H;
    (ox + P, y, cw - 2 * P, FREE_ROW_H)
}

pub fn free_content_bottom_with(
    has_active_release: bool,
    presets_len: usize,
    hist_count: usize,
) -> i32 {
    free_tools_y(has_active_release, presets_len, hist_count) + FREE_TOOLS.len() as i32 * FREE_ROW_H + 18 + 34 + 16
}

pub fn free_content_bottom(presets_len: usize, hist_count: usize) -> i32 {
    free_content_bottom_with(false, presets_len, hist_count)
}

pub fn free_max_scroll_for(fr: &FreeSpaceView, canvas_h: i32) -> i32 {
    let view_bottom = canvas_h - FOOTER_HEIGHT;
    let bottom = free_content_bottom_with(
        fr.active_release.is_some(),
        fr.presets().len(),
        fr.recent_deletions.len(),
    );
    (bottom - view_bottom).max(0)
}

pub fn free_max_scroll(presets_len: usize, hist_count: usize, canvas_h: i32) -> i32 {
    let view_bottom = canvas_h - FOOTER_HEIGHT;
    (free_content_bottom(presets_len, hist_count) - view_bottom).max(0)
}

/// Interactive scrollbar track rectangle `(x, y, w, h)` in 96-dpi pixels, when the active tab overflows.
pub fn scrollbar_track_rect(
    tab: Tab,
    free: &FreeSpaceView,
    settings: &SettingsView,
    logs: &LogsView,
    canvas_w: i32,
    canvas_h: i32,
) -> Option<(i32, i32, i32, i32)> {
    let (ox, cw) = desktop_bounds(canvas_w);
    let footer_y = canvas_h - FOOTER_HEIGHT;
    match tab {
        Tab::Settings if settings_max_scroll(settings.use_periods, canvas_h) > 0 => Some((
            ox + cw - P + 2,
            TAB_BAR_H + 8,
            12,
            (footer_y - TAB_BAR_H - 16).max(24),
        )),
        Tab::FreeSpace if free_max_scroll_for(free, canvas_h) > 0 => Some((
            ox + cw - P + 2,
            TAB_BAR_H + 8,
            12,
            (footer_y - TAB_BAR_H - 16).max(24),
        )),
        Tab::Logs if logs.lines.len() > logs_visible_lines(canvas_h) => {
            let card_h = (footer_y - 12 - LOGS_CARD_TOP).max(40);
            Some((
                ox + cw - P - 14,
                LOGS_CARD_TOP + 8,
                12,
                (card_h - 16).max(24),
            ))
        }
        _ => None,
    }
}

pub fn top_mode_chip_rect(canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let w = if cw < 640 { 150 } else { 236 };
    (ox + cw - P - w, 22, w, 32)
}

/// Main status card of the Backup tab.
pub fn backup_status_rect(canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (ox + P, TAB_BAR_H + 4, (cw - 2 * P - 12) * 63 / 100, 160)
}

/// Library gauge, to the right of the status card.
fn backup_gauge_rect(canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let (x, y, w, h) = backup_status_rect(canvas_w);
    let gx = x + w + 12;
    (gx, y, ox + cw - P - gx, h)
}

/// Photos-by-year chart: only when the window is tall enough and no release card is shown.
fn backup_chart_rect(footer: Footer, canvas_w: i32, canvas_h: i32) -> Option<(i32, i32, i32, i32)> {
    let (ox, cw) = desktop_bounds(canvas_w);
    let y = TAB_BAR_H + 344;
    let h = (canvas_h - FOOTER_HEIGHT - 2 - y).min(260);
    (footer.height <= HEIGHT && h >= 150).then_some((ox + P, y, cw - 2 * P, h))
}

/// Index of the clickable "ready to free up" figure.
pub const KPI_FREE: i32 = 3;

/// One of the four figures under the status card.
pub fn backup_kpi_rect(idx: i32, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let (usable, gap) = (cw - 2 * P, 12);
    let w = (usable - 3 * gap) / 4;
    let x = ox + P + idx * (w + gap);
    let final_w = if idx == KPI_FREE { usable - 3 * (w + gap) } else { w };
    (x, TAB_BAR_H + 176, final_w, 88)
}

pub fn backup_release_card_rect(
    footer: Footer,
    canvas_w: i32,
    _canvas_h: i32,
) -> Option<(i32, i32, i32, i32)> {
    if footer.height <= HEIGHT {
        return None;
    }
    let (ox, cw) = desktop_bounds(canvas_w);
    Some((ox + P, TAB_BAR_H + 344, cw - 2 * P, RELEASE_HEIGHT))
}

pub fn backup_dest_card_rect(
    _footer: Footer,
    canvas_w: i32,
    _canvas_h: i32,
) -> Option<(i32, i32, i32, i32)> {
    let (ox, cw) = desktop_bounds(canvas_w);
    Some((ox + P, TAB_BAR_H + 276, cw - 2 * P, 56))
}

pub fn free_active_open_rect(canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (ox + cw - P - 142, FREE_BASE_Y + 7, 128, 28)
}

pub fn free_active_pause_rect(canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (ox + cw - P - 236, FREE_BASE_Y + 7, 86, 28)
}

pub fn free_quick_goal_rect(has_active: bool, idx: usize, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let gy = free_goal_y(has_active);
    let x0 = ox + cw - P - 316;
    (x0 + idx as i32 * 66, gy + 16, 60, 30)
}

pub fn free_quick_order_rect(has_active: bool, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let gy = free_goal_y(has_active);
    (ox + cw - P - 114, gy + 16, 100, 30)
}

const DROPDOWN_ITEM_H: i32 = 28;

/// Screen-space `(x, y, w, h)` of an open dropdown popup in the Free up tab (`Largest` / `Oldest`).
pub fn free_order_menu_rect(
    fr: &FreeSpaceView,
    canvas_w: i32,
    canvas_h: i32,
) -> (i32, i32, i32, i32) {
    let (bx, by, bw, bh) = free_quick_order_rect(fr.active_release.is_some(), canvas_w);
    let sc = fr.scroll.clamp(0, free_max_scroll_for(fr, canvas_h));
    let by_s = by - sc;
    let menu_w = bw.max(124);
    let menu_h = 2 * DROPDOWN_ITEM_H + 8;
    let menu_x = bx + bw - menu_w;
    let footer_y = canvas_h - FOOTER_HEIGHT;
    let menu_y = if by_s + bh + 4 + menu_h <= footer_y - 4 {
        (by_s + bh + 4).max(TAB_BAR_H + 4)
    } else {
        (by_s - menu_h - 4).max(TAB_BAR_H + 4)
    };
    (menu_x, menu_y, menu_w, menu_h)
}

pub fn free_order_option_rect(
    idx: usize,
    fr: &FreeSpaceView,
    canvas_w: i32,
    canvas_h: i32,
) -> (i32, i32, i32, i32) {
    let (mx, my, mw, _) = free_order_menu_rect(fr, canvas_w, canvas_h);
    (
        mx + 4,
        my + 4 + idx as i32 * DROPDOWN_ITEM_H,
        mw - 8,
        DROPDOWN_ITEM_H,
    )
}

/// Screen-space `(x, y, w, h)` of an open select dropdown menu in the Settings tab.
pub fn settings_dropdown_menu_rect(
    sel: SettingSelect,
    s: &SettingsView,
    canvas_w: i32,
    canvas_h: i32,
) -> (i32, i32, i32, i32) {
    let (bx, by, bw, bh) = sel.box_rect(s.use_periods, canvas_w);
    let sc = s
        .scroll
        .clamp(0, settings_max_scroll(s.use_periods, canvas_h));
    let by_s = by - sc;
    let count = sel.options().len() as i32;
    let menu_w = bw.max(172);
    let menu_h = count * DROPDOWN_ITEM_H + 8;
    let menu_x = bx + bw - menu_w;
    let footer_y = canvas_h - FOOTER_HEIGHT;
    let menu_y = if by_s + bh + 4 + menu_h <= footer_y - 4 {
        (by_s + bh + 4).max(TAB_BAR_H + 4)
    } else {
        (by_s - menu_h - 4).max(TAB_BAR_H + 4)
    };
    (menu_x, menu_y, menu_w, menu_h)
}

pub fn settings_dropdown_option_rect(
    sel: SettingSelect,
    idx: usize,
    s: &SettingsView,
    canvas_w: i32,
    canvas_h: i32,
) -> (i32, i32, i32, i32) {
    let (mx, my, mw, _) = settings_dropdown_menu_rect(sel, s, canvas_w, canvas_h);
    (
        mx + 4,
        my + 4 + idx as i32 * DROPDOWN_ITEM_H,
        mw - 8,
        DROPDOWN_ITEM_H,
    )
}

pub fn free_row_rect_with(has_active: bool, idx: usize, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (
        ox + P,
        free_list_y(has_active) + 2 + idx as i32 * FREE_ROW_H,
        cw - 2 * P,
        FREE_ROW_H,
    )
}

pub fn free_row_rect(idx: usize, canvas_w: i32) -> (i32, i32, i32, i32) {
    free_row_rect_with(false, idx, canvas_w)
}

pub fn free_icloud_btn_rect(
    has_active: bool,
    presets_len: usize,
    canvas_w: i32,
) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let card_y = free_hist_card_y(has_active, presets_len);
    (ox + cw - P - 142, card_y + 8, 128, 28)
}

pub fn free_restore_btn_rect_with(
    has_active: bool,
    presets_len: usize,
    idx: usize,
    canvas_w: i32,
) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let card_y = free_hist_card_y(has_active, presets_len);
    let row_y = card_y + 44 + idx as i32 * 38;
    (ox + cw - P - 110, row_y + 5, 96, 28)
}

pub fn free_restore_btn_rect(
    presets_len: usize,
    idx: usize,
    canvas_w: i32,
) -> (i32, i32, i32, i32) {
    free_restore_btn_rect_with(false, presets_len, idx, canvas_w)
}

pub fn free_footer_rect(idx: i32, canvas_w: i32, canvas_h: i32) -> (i32, i32, i32, i32) {
    footer_button_rect(idx, 2, canvas_w, canvas_h)
}

pub fn accounts_open_dest_rect(canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (ox + cw - P - 106, TAB_BAR_H + 19, 92, 30)
}

pub fn accounts_sync_all_rect(canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (ox + P, TAB_BAR_H + 76, cw - 2 * P, 60)
}

const SET_SYNC_Y: i32 = TAB_BAR_H + 34;
const SET_ROW_H: i32 = 52;
const SET_SCOPE_Y: i32 = SET_SYNC_Y + SET_ROW_H * 4 + 50;

fn settings_scope_card_h(use_periods: bool) -> i32 {
    if use_periods {
        200
    } else {
        70
    }
}

fn settings_storage_card_y(use_periods: bool) -> i32 {
    SET_SCOPE_Y + settings_scope_card_h(use_periods) + 48
}

fn settings_app_card_y(use_periods: bool) -> i32 {
    settings_storage_card_y(use_periods) + SET_ROW_H * 5 + 50
}

/// Total scrollable content height of Settings tab at 96 dpi.
pub fn settings_content_bottom(use_periods: bool) -> i32 {
    settings_app_card_y(use_periods) + SET_ROW_H * 5 + 24
}

pub fn settings_max_scroll(use_periods: bool, canvas_h: i32) -> i32 {
    let view_bottom = canvas_h - FOOTER_HEIGHT;
    (settings_content_bottom(use_periods) - view_bottom).max(0)
}

pub fn settings_sync_row_rect(row: i32, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (
        ox + P,
        SET_SYNC_Y + 2 + row * SET_ROW_H,
        cw - 2 * P,
        SET_ROW_H,
    )
}

pub fn settings_storage_row_rect(
    row: i32,
    use_periods: bool,
    canvas_w: i32,
) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (
        ox + P,
        settings_storage_card_y(use_periods) + 2 + row * SET_ROW_H,
        cw - 2 * P,
        SET_ROW_H,
    )
}

pub fn settings_scope_pill_rect(periods: bool, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let inner_w = cw - 2 * P - 24;
    let gap = 10;
    let card_w = (inner_w - gap) / 2;
    let x0 = ox + P + 12 + i32::from(periods) * (card_w + gap);
    (x0, SET_SCOPE_Y + 10, card_w, 50)
}

pub fn settings_periods_input_rect(canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (ox + P + 12, SET_SCOPE_Y + 68, cw - 2 * P - 24, 28)
}

pub fn settings_period_quick_rect(idx: usize, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let inner_w = cw - 2 * P - 24;
    let w = (inner_w - 18) / 4;
    (ox + P + 12 + idx as i32 * (w + 6), SET_SCOPE_Y + 164, w, 24)
}

pub fn settings_check_now_rect(has_periods: bool, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    if has_periods {
        let w = 112;
        (ox + cw - P - 12 - w, SET_SCOPE_Y + 116, w, 20)
    } else {
        let w = 136;
        (ox + cw - P - 12 - w, SET_SCOPE_Y + 120, w, 28)
    }
}

pub fn settings_back_years_rect(canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, _) = desktop_bounds(canvas_w);
    (ox + P + 12, SET_SCOPE_Y + 116, 86, 20)
}

pub fn settings_year_chip_rect(idx: usize, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let inner_w = cw - 2 * P - 24;
    let cols = 4;
    let w = (inner_w - 6 * (cols - 1)) / cols;
    let (r, c) = (idx as i32 / cols, idx as i32 % cols);
    (ox + P + 12 + c * (w + 6), SET_SCOPE_Y + 140 + r * 28, w, 25)
}

pub fn settings_month_chip_rect(idx: usize, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let inner_w = cw - 2 * P - 24;
    let cols = 6;
    let w = (inner_w - 5 * (cols - 1)) / cols;
    let (r, c) = (idx as i32 / cols, idx as i32 % cols);
    (ox + P + 12 + c * (w + 5), SET_SCOPE_Y + 140 + r * 28, w, 25)
}

pub fn settings_app_row_rect(row: i32, use_periods: bool, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (
        ox + P,
        settings_app_card_y(use_periods) + 2 + row * SET_ROW_H,
        cw - 2 * P,
        SET_ROW_H,
    )
}

pub fn settings_footer_rect(idx: i32, canvas_w: i32, canvas_h: i32) -> (i32, i32, i32, i32) {
    footer_button_rect(idx, 2, canvas_w, canvas_h)
}

const LOGS_CARD_TOP: i32 = TAB_BAR_H + 76;
const LOGS_LINE_H: i32 = 17;

/// Number of log lines that fit vertically in the Logs card at 96 dpi.
pub fn logs_visible_lines(canvas_h: i32) -> usize {
    let card_h = (canvas_h - FOOTER_HEIGHT - 12 - LOGS_CARD_TOP).max(40);
    ((card_h - 20) / LOGS_LINE_H).max(1) as usize
}

/// Rectangle `(x, y, w, h)` of a log source pill (`App` / `iCloud`) at 96 dpi.
pub fn logs_source_rect(source: LogSource, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let (pill_w, gap) = (((cw - 2 * P - 110) / 4).min(92), 2);
    let start_x = ox + P + 3;
    let i = match source {
        LogSource::Metrics => 0,
        LogSource::Summary => 3,
        LogSource::App => 1,
        LogSource::Bridge => 2,
    };
    (start_x + i * (pill_w + gap), TAB_BAR_H + 7, pill_w, 28)
}

/// Rectangle `(x, y, w, h)` of a footer button in the Logs tab (5 buttons) at 96 dpi.
pub fn logs_footer_rect(idx: i32, canvas_w: i32, canvas_h: i32) -> (i32, i32, i32, i32) {
    footer_button_rect(idx, 5, canvas_w, canvas_h)
}

const MAX_ACCOUNT_ROWS: usize = 6;
const ACCOUNT_ROW_H: i32 = 54;
const ACCOUNTS_LIST_Y: i32 = TAB_BAR_H + 182;
const HELP_ROW_H: i32 = 68;

/// Rectangle `(x, y, w, h)` of an account row in the Accounts tab at 96 dpi.
pub fn account_row_rect(index: usize, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (
        ox + P,
        ACCOUNTS_LIST_Y + 2 + index as i32 * ACCOUNT_ROW_H,
        cw - 2 * P,
        ACCOUNT_ROW_H,
    )
}

/// Rectangle `(x, y, w, h)` of a footer button in the Accounts tab at 96 dpi.
pub fn accounts_footer_rect(idx: i32, canvas_w: i32, canvas_h: i32) -> (i32, i32, i32, i32) {
    footer_button_rect(idx, 3, canvas_w, canvas_h)
}

pub const HELP_TABS: [(Tab, T); 4] = [
    (Tab::Accounts, T::AyudaPaso1),
    (Tab::Backup, T::AyudaPaso2),
    (Tab::Settings, T::AyudaPaso3),
    (Tab::FreeSpace, T::AyudaPaso4),
];

pub fn help_step_row_rect(index: usize, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (
        ox + P,
        TAB_BAR_H + 36 + index as i32 * HELP_ROW_H,
        cw - 2 * P,
        HELP_ROW_H,
    )
}

/// Rectangle `(x, y, w, h)` of the footer button in the Help tab at 96 dpi.
pub fn help_footer_rect(canvas_w: i32, canvas_h: i32) -> (i32, i32, i32, i32) {
    footer_button_rect(0, 1, canvas_w, canvas_h)
}

fn in_rect(x: f64, y: f64, (rx, ry, rw, rh): (i32, i32, i32, i32)) -> bool {
    x >= rx as f64 && x < (rx + rw) as f64 && y >= ry as f64 && y < (ry + rh) as f64
}

/// Hit-tests interactive elements in the tabbed main window at 96 dpi.
#[allow(clippy::too_many_arguments)]
pub fn hit_at(
    x: f64,
    y: f64,
    tab: Tab,
    footer: Footer,
    accounts_count: usize,
    has_active: bool,
    free: &FreeSpaceView,
    settings: &SettingsView,
    logs: &LogsView,
    canvas_w: i32,
    canvas_h: i32,
) -> Option<Hit> {
    for t_item in Tab::ALL {
        if in_rect(x, y, tab_rect(t_item, canvas_w)) {
            return Some(Hit::Tab(t_item));
        }
    }
    if in_rect(x, y, sidebar_account_rect(canvas_h)) {
        return Some(Hit::BackupAccountChip);
    }
    if in_rect(x, y, top_mode_chip_rect(canvas_w)) {
        return Some(Hit::BackupModeChip);
    }
    if tab == Tab::Settings {
        if let Some(sel) = settings.open_dropdown {
            let count = sel.options().len();
            for idx in 0..count {
                if in_rect(
                    x,
                    y,
                    settings_dropdown_option_rect(sel, idx, settings, canvas_w, canvas_h),
                ) {
                    return Some(Hit::SetDropdownOption(sel, idx));
                }
            }
            if in_rect(
                x,
                y,
                settings_dropdown_menu_rect(sel, settings, canvas_w, canvas_h),
            ) {
                return None;
            }
            let sy = y + settings
                .scroll
                .clamp(0, settings_max_scroll(settings.use_periods, canvas_h))
                as f64;
            if y >= TAB_BAR_H as f64
                && y < (canvas_h - FOOTER_HEIGHT) as f64
                && in_rect(x, sy, sel.row_rect(settings.use_periods, canvas_w))
            {
                return Some(sel.to_hit());
            }
            return Some(Hit::DismissDropdown);
        }
    }
    if tab == Tab::FreeSpace && free.order_dropdown_open {
        for idx in 0..2 {
            if in_rect(x, y, free_order_option_rect(idx, free, canvas_w, canvas_h)) {
                return Some(Hit::FreeOrderOption(idx));
            }
        }
        if in_rect(x, y, free_order_menu_rect(free, canvas_w, canvas_h)) {
            return None;
        }
        let max_sc = free_max_scroll_for(free, canvas_h);
        let fy = y + free.scroll.clamp(0, max_sc) as f64;
        if y >= TAB_BAR_H as f64
            && y < (canvas_h - FOOTER_HEIGHT) as f64
            && in_rect(
                x,
                fy,
                free_quick_order_rect(free.active_release.is_some(), canvas_w),
            )
        {
            return Some(Hit::FreeQuickOrder);
        }
        return Some(Hit::DismissDropdown);
    }
    if let Some(track) = scrollbar_track_rect(tab, free, settings, logs, canvas_w, canvas_h) {
        if in_rect(x, y, track) {
            return Some(Hit::Scrollbar);
        }
    }
    match tab {
        Tab::Backup => {
            if let Some(b) = desktop_button_at_in(x, y, footer, canvas_w, canvas_h) {
                return Some(Hit::BackupButton(b));
            }
            if in_rect(x, y, backup_kpi_rect(KPI_FREE, canvas_w)) {
                return Some(Hit::BackupFreeKpi);
            }
            if let Some(rc) = backup_release_card_rect(footer, canvas_w, canvas_h) {
                if in_rect(x, y, rc) {
                    return Some(Hit::BackupReleaseCard);
                }
            }
            if let Some(dc) = backup_dest_card_rect(footer, canvas_w, canvas_h) {
                if in_rect(x, y, dc) {
                    return Some(Hit::BackupDestChip);
                }
            }
            None
        }
        Tab::Accounts => {
            if in_rect(x, y, accounts_open_dest_rect(canvas_w)) {
                return Some(Hit::AccountsOpenDest);
            }
            if in_rect(x, y, accounts_sync_all_rect(canvas_w)) {
                return Some(Hit::AccountsSyncAll);
            }
            if in_rect(x, y, accounts_footer_rect(0, canvas_w, canvas_h)) {
                return Some(Hit::AddAccount);
            }
            if in_rect(x, y, accounts_footer_rect(1, canvas_w, canvas_h)) {
                return Some(if has_active {
                    Hit::LogoutActive
                } else {
                    Hit::SignInActive
                });
            }
            if in_rect(x, y, accounts_footer_rect(2, canvas_w, canvas_h)) {
                return Some(Hit::ChangeDest);
            }
            for i in 0..accounts_count.min(MAX_ACCOUNT_ROWS) {
                if in_rect(x, y, account_row_rect(i, canvas_w)) {
                    return Some(Hit::AccountRow(i));
                }
            }
            None
        }
        Tab::FreeSpace => {
            if in_rect(x, y, free_footer_rect(0, canvas_w, canvas_h)) {
                return Some(Hit::FreeOpenWizard);
            }
            if in_rect(x, y, free_footer_rect(1, canvas_w, canvas_h)) {
                return Some(Hit::FreeVerifyAll);
            }
            if y < TAB_BAR_H as f64 || y >= (canvas_h - FOOTER_HEIGHT) as f64 {
                return None;
            }
            let has_act = free.active_release.is_some();
            let presets = free.presets();
            let max_sc = free_max_scroll_for(free, canvas_h);
            let fy = y + free.scroll.clamp(0, max_sc) as f64;
            if has_act {
                if in_rect(x, fy, free_active_open_rect(canvas_w)) {
                    return Some(Hit::FreeActiveOpen);
                }
                if free.release_can_pause && in_rect(x, fy, free_active_pause_rect(canvas_w)) {
                    return Some(Hit::FreeActivePause);
                }
            }
            if free.all_bytes > 0 {
                for (i, &gb) in FREE_QUICK_GBS.iter().enumerate() {
                    if in_rect(x, fy, free_quick_goal_rect(has_act, i, canvas_w)) {
                        return Some(Hit::FreeQuickGoal(gb));
                    }
                }
            }
            if in_rect(x, fy, free_quick_order_rect(has_act, canvas_w)) {
                return Some(Hit::FreeQuickOrder);
            }
            for (idx, preset) in presets.iter().enumerate() {
                if in_rect(x, fy, free_row_rect_with(has_act, idx, canvas_w)) {
                    return Some(Hit::FreePresetRow(*preset));
                }
            }
            let hist_count = free.recent_deletions.len().min(MAX_FREE_HISTORY);
            if hist_count > 0
                && in_rect(
                    x,
                    fy,
                    free_icloud_btn_rect(has_act, presets.len(), canvas_w),
                )
            {
                return Some(Hit::FreeOpenIcloud);
            }
            for idx in 0..hist_count {
                if in_rect(
                    x,
                    fy,
                    free_restore_btn_rect_with(has_act, presets.len(), idx, canvas_w),
                ) {
                    return Some(Hit::FreeRestore(idx));
                }
            }
            for (i, (hit, ..)) in FREE_TOOLS.into_iter().enumerate() {
                if in_rect(x, fy, free_tool_rect(has_act, presets.len(), hist_count, i, canvas_w)) {
                    return Some(hit);
                }
            }
            None
        }
        Tab::Settings => {
            if in_rect(x, y, settings_footer_rect(0, canvas_w, canvas_h)) {
                return Some(Hit::SettingsSave);
            }
            if in_rect(x, y, settings_footer_rect(1, canvas_w, canvas_h)) {
                return Some(Hit::SettingsReset);
            }
            if y < TAB_BAR_H as f64 || y >= (canvas_h - FOOTER_HEIGHT) as f64 {
                return None;
            }
            let sy = y + settings
                .scroll
                .clamp(0, settings_max_scroll(settings.use_periods, canvas_h))
                as f64;
            if in_rect(x, sy, settings_scope_pill_rect(false, canvas_w)) {
                return Some(Hit::SetScopeAll);
            }
            if in_rect(x, sy, settings_scope_pill_rect(true, canvas_w)) {
                return Some(Hit::SetScopePeriods);
            }
            if settings.use_periods {
                if in_rect(x, sy, settings_periods_input_rect(canvas_w)) {
                    return Some(Hit::SetPeriodsInput);
                }
                let has_avail = !settings.available_periods.is_empty();
                if !has_avail {
                    if in_rect(x, sy, settings_check_now_rect(false, canvas_w)) {
                        return Some(Hit::SetCheckNow);
                    }
                    for i in 0..4 {
                        if in_rect(x, sy, settings_period_quick_rect(i, canvas_w)) {
                            return Some(Hit::SetPeriodQuick(i));
                        }
                    }
                } else if let Some(ey) = settings.expanded_year {
                    if in_rect(x, sy, settings_back_years_rect(canvas_w)) {
                        return Some(Hit::SetBackToYears);
                    }
                    if in_rect(x, sy, settings_check_now_rect(true, canvas_w)) {
                        return Some(Hit::SetCheckNow);
                    }
                    for (idx, (m, _, _)) in settings
                        .available_months_in(ey)
                        .into_iter()
                        .take(12)
                        .enumerate()
                    {
                        if in_rect(x, sy, settings_month_chip_rect(idx, canvas_w)) {
                            return Some(Hit::SetToggleMonth(ey, m));
                        }
                    }
                } else {
                    if in_rect(x, sy, settings_check_now_rect(true, canvas_w)) {
                        return Some(Hit::SetCheckNow);
                    }
                    for (idx, (yr, _, _)) in settings.available_years().into_iter().enumerate() {
                        let (cx, cy, cw, ch) = settings_year_chip_rect(idx, canvas_w);
                        let expand_r = (cx + cw - 20, cy, 20, ch);
                        let toggle_r = (cx, cy, cw - 20, ch);
                        if in_rect(x, sy, expand_r) {
                            return Some(if settings.available_months_in(yr).is_empty() {
                                Hit::SetToggleYear(yr)
                            } else {
                                Hit::SetExpandYear(yr)
                            });
                        }
                        if in_rect(x, sy, toggle_r) {
                            return Some(Hit::SetToggleYear(yr));
                        }
                    }
                }
            }
            for (row, hit) in [
                (0, Hit::SetAutoCheck),
                (1, Hit::SetInterval),
                (2, Hit::SetAutoSave),
                (3, Hit::SetConcurrency),
            ] {
                if in_rect(x, sy, settings_sync_row_rect(row, canvas_w)) {
                    return Some(hit);
                }
            }
            for (row, hit) in [
                (0, Hit::SetMediaFilter),
                (1, Hit::SetMinFreeGb),
                (2, Hit::SetQuietHours),
                (3, Hit::SetVerifyDays),
                (4, Hit::SetFreeAlertGb),
            ] {
                if in_rect(
                    x,
                    sy,
                    settings_storage_row_rect(row, settings.use_periods, canvas_w),
                ) {
                    return Some(hit);
                }
            }
            for (row, hit) in [
                (0, Hit::SetNotifyMode),
                (1, Hit::SetDomain),
                (2, Hit::SetLanguage),
                (3, Hit::SetAutostart),
                (4, Hit::SetAutoUpdate),
            ] {
                if in_rect(
                    x,
                    sy,
                    settings_app_row_rect(row, settings.use_periods, canvas_w),
                ) {
                    return Some(hit);
                }
            }
            None
        }
        Tab::Logs => {
            if in_rect(x, y, logs_source_rect(LogSource::Metrics, canvas_w)) { return Some(Hit::LogsSource(LogSource::Metrics)); }
            if in_rect(x, y, logs_source_rect(LogSource::Summary, canvas_w)) {
                return Some(Hit::LogsSource(LogSource::Summary));
            }
            if in_rect(x, y, logs_source_rect(LogSource::App, canvas_w)) {
                return Some(Hit::LogsSource(LogSource::App));
            }
            if in_rect(x, y, logs_source_rect(LogSource::Bridge, canvas_w)) {
                return Some(Hit::LogsSource(LogSource::Bridge));
            }
            if in_rect(x, y, logs_footer_rect(0, canvas_w, canvas_h)) {
                return Some(Hit::LogsRefresh);
            }
            if in_rect(x, y, logs_footer_rect(1, canvas_w, canvas_h)) {
                return Some(Hit::LogsCopy);
            }
            if in_rect(x, y, logs_footer_rect(2, canvas_w, canvas_h)) {
                return Some(Hit::LogsExportZip);
            }
            if in_rect(x, y, logs_footer_rect(3, canvas_w, canvas_h)) {
                return Some(Hit::LogsOpenFolder);
            }
            if in_rect(x, y, logs_footer_rect(4, canvas_w, canvas_h)) {
                return Some(Hit::LogsClear);
            }
            None
        }
        Tab::Help => {
            if in_rect(x, y, help_footer_rect(canvas_w, canvas_h)) {
                return Some(Hit::HelpOpenFolder);
            }
            for (idx, (target_tab, _)) in HELP_TABS.iter().enumerate() {
                if in_rect(x, y, help_step_row_rect(idx, canvas_w)) {
                    return Some(Hit::HelpJumpTab(*target_tab));
                }
            }
            None
        }
    }
}

/// Paints the full desktop window with Left Sidebar navigation and Top Context Header Bar.
#[allow(clippy::too_many_arguments)]
pub fn paint_window(
    l: &mut Canvas,
    tab: Tab,
    v: &View,
    accounts: &AccountsView,
    free: &FreeSpaceView,
    settings: &SettingsView,
    logs: &LogsView,
    dark: bool,
    scale: f32,
    hover: Option<Hit>,
    pulse: f32,
) {
    match tab {
        Tab::Backup => paint_dashboard(l, v, dark, scale, hover, pulse, accounts, free, settings),
        Tab::Accounts => paint_accounts_body(l, accounts, dark, scale, hover),
        Tab::FreeSpace => paint_free_body(l, free, dark, scale, hover, pulse),
        Tab::Settings => paint_settings_body(l, settings, dark, scale, hover),
        Tab::Logs => paint_logs_body(l, logs, dark, scale, hover),
        Tab::Help => paint_help_body(l, dark, scale, hover),
    }
    paint_shell(
        l, tab, v, accounts, free, settings, logs, dark, scale, hover, pulse,
    );
}

fn cached_app_icon(side: u32) -> Vec<u8> {
    use std::sync::{Mutex, OnceLock};
    type CachedIcon = Option<(u32, Vec<u8>)>;
    static CACHE: OnceLock<Mutex<CachedIcon>> = OnceLock::new();
    let mutex = CACHE.get_or_init(|| Mutex::new(None));
    let mut guard = mutex.lock().unwrap();
    if let Some((cached_side, ref rgba)) = *guard {
        if cached_side == side {
            return rgba.clone();
        }
    }
    let rgba = icon::paint(side, APP);
    *guard = Some((side, rgba.clone()));
    rgba
}

/// What the selected source of the Activity tab shows.
fn logs_purpose(source: LogSource) -> T {
    match source {
        LogSource::Metrics => T::MetricsDescription,
        LogSource::Summary => T::SummaryDescription,
        LogSource::App => T::LogsSubApp,
        LogSource::Bridge => T::LogsSubPuente,
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_shell(
    l: &mut Canvas,
    active_tab: Tab,
    v: &View,
    accounts: &AccountsView,
    free: &FreeSpaceView,
    settings: &SettingsView,
    logs: &LogsView,
    dark: bool,
    scale: f32,
    hover: Option<Hit>,
    pulse: f32,
) {
    let mut pen = Pen::new(l, dark, scale);
    let p = pen.p;
    let (cw, ch) = pen.size();
    let (ox, _) = desktop_bounds(cw);
    let ind = match v.indicator {
        Indicator::Live | Indicator::UpToDate | Indicator::Waiting => p.green,
        Indicator::Paused | Indicator::SignIn | Indicator::Attention => p.orange,
        Indicator::Error => p.red,
    };

    // Header: title and purpose of the tab (stay visible while scrolling), live status, and backup mode.
    pen.fill((SIDEBAR_W, 0, cw - SIDEBAR_W + 1, TAB_BAR_H), 0, p.bg, 1.0);
    let scrolled = match active_tab {
        Tab::FreeSpace => free.scroll.min(free_max_scroll_for(free, ch)) > 0,
        Tab::Settings => settings.scroll.min(settings_max_scroll(settings.use_periods, ch)) > 0,
        _ => false,
    };
    if scrolled {
        pen.fade(TAB_BAR_H, true);
    }
    let mode = top_mode_chip_rect(cw);
    let (title, sub) = match active_tab {
        Tab::Backup => (T::DashTitulo, T::DashSub),
        Tab::FreeSpace => (T::LibTabTitulo, T::LibTabSub),
        Tab::Accounts => (T::CuentasTitulo, T::CuentasSub),
        Tab::Settings => (T::AjustesTitulo, T::AjustesSub),
        Tab::Logs => (T::TabLogs, logs_purpose(logs.source)),
        Tab::Help => (T::AyudaTitulo, T::AyudaDesc),
    };
    // A failed save replaces the purpose of the tab.
    let error = match active_tab {
        Tab::Accounts => accounts.save_error.as_deref(),
        Tab::Settings => settings.save_error.as_deref(),
        _ => None,
    };
    let (sub, sub_color) = error.map_or((t(sub), p.secondary), |e| (e, p.red));
    let status = v.indicator.text();
    let status_w = pen.width(12, true, status) + 34;
    let status_x = mode.0 - 8 - status_w;
    let head_w = status_x - ox - P - 12;
    pen.text_fit([22, 18], t(title), p.text, (ox + P, 13, head_w, 30), Align::Left);
    pen.text(12, false, sub, sub_color, (ox + P, 43, head_w, 18), Align::Left);
    pen.fill((status_x, mode.1, status_w, mode.3), mode.3 / 2, ind, if dark { 0.13 } else { 0.10 });
    let (dx, dy) = (status_x + 12, mode.1 + mode.3 / 2);
    if v.indicator.pulses() {
        let (x, y, ..) = pen.px((dx + 4, dy, 0, 0));
        let r = (4.0 + 5.0 * pulse) * scale;
        pen.l.box_fill(x - r, y - r, r * 2.0, r * 2.0, r, ind, 0.35 * (1.0 - pulse));
    }
    pen.fill((dx, dy - 4, 8, 8), 4, ind, 1.0);
    pen.text(12, true, status, ind, (status_x + 25, mode.1, status_w - 27, mode.3), Align::Left);

    let when = if !settings.auto_save {
        t(T::CopiaModoSoloListar).to_string()
    } else if settings.auto_check {
        crate::i18n::tf(T::CopiaModoAuto, &[("h", &settings.interval_hours)])
    } else {
        t(T::CopiaModoManual).to_string()
    };
    let periods = settings.periods_input.trim();
    let scope = if settings.use_periods && !periods.is_empty() {
        crate::i18n::tf(T::CopiaAlcancePeriodos, &[("p", &periods)])
    } else {
        t(T::CopiaAlcanceTodo).to_string()
    };
    let hot = hover == Some(Hit::BackupModeChip);
    pen.frame(mode, mode.3 / 2, if hot { p.accent } else { p.card_border }, if hot { p.btn_hover } else { p.card });
    // The whole mode when it fits; otherwise only the schedule, never a cut-off scope.
    let full = format!("{when} · {scope}");
    let mode_text = if pen.width(12, false, &full) <= mode.2 - 24 { full } else { when };
    pen.text(12, false, &mode_text, p.secondary, (mode.0 + 12, mode.1, mode.2 - 24, mode.3), Align::Center);

    // Sidebar: a card floating over the page.
    pen.fill((0, 0, SIDEBAR_W, ch + 1), 0, p.bg, 1.0);
    pen.card((12, 12, SIDEBAR_W - 12, ch - 24), false);
    let side = (30.0 * scale).round() as i32;
    let glyph = cached_app_icon(side as u32);
    pen.l.image(&glyph, side, (28.0 * scale).round() as i32, (30.0 * scale).round() as i32);
    pen.text(16, true, "iCopy", p.text, (67, 27, 90, 21), Align::Left);
    pen.text(11, false, concat!("v", env!("CARGO_PKG_VERSION")), p.secondary, (67, 47, 90, 15), Align::Left);
    for (key, y) in [(T::NavSecPrincipal, 82), (T::NavSecSistema, 242)] {
        pen.text(10, true, t(key), p.gray, (34, y, SIDEBAR_W - 50, 16), Align::Left);
    }
    for tab in Tab::ALL {
        let r @ (x, y, w, h) = tab_rect(tab, cw);
        let active = tab == active_tab;
        if active {
            pen.fill(r, 10, p.accent_btn, if dark { 0.30 } else { 0.10 });
            pen.fill((12, y + 9, 4, h - 18), 2, p.accent, 1.0);
        } else if hover == Some(Hit::Tab(tab)) {
            pen.fill(r, 10, p.btn_hover, 1.0);
        }
        let glyph = match tab {
            Tab::Backup => "\u{E753}",
            Tab::FreeSpace => "\u{E74D}",
            Tab::Accounts => "\u{E77B}",
            Tab::Settings => "\u{E713}",
            Tab::Logs => "\u{E9D5}",
            Tab::Help => "\u{E897}",
        };
        pen.icon(15, glyph, if active { p.accent } else { p.secondary }, (x + 10, y, 22, h));
        let badge = (tab == Tab::FreeSpace && free.all_bytes > 0).then(|| crate::tray::panel::bytes_dec(free.all_bytes));
        let reserve = badge.as_ref().map_or(20, |size| pen.width(11, true, size) + 16);
        pen.text(13, active, tab.label(), if active { p.text } else { p.secondary }, (x + 40, y, w - 40 - reserve, h), Align::Left);
        if let Some(size) = &badge {
            pen.text(11, true, size, if active { p.accent } else { p.secondary }, (x + w - 70, y, 60, h), Align::Right);
        }
        if tab == Tab::Settings && settings.dirty && !settings.saved_flash {
            pen.fill((x + w - 18, y + h / 2 - 4, 8, 8), 4, p.orange, 1.0);
        }
    }

    // Account card (opens Accounts).
    let r @ (x, y, w, h) = sidebar_account_rect(ch);
    let hot = hover == Some(Hit::BackupAccountChip);
    pen.frame(r, 14, if hot { p.accent } else { p.bg }, if hot { p.btn_hover } else { p.bg });
    let account = accounts.active.as_deref().unwrap_or_else(|| t(T::BotIniciarSesion));
    let initial: String = account.chars().next().unwrap_or('i').to_uppercase().collect();
    pen.fill((x + 10, y + 14, 32, 32), 16, p.accent_btn, 1.0);
    pen.text(13, true, &initial, [255, 255, 255], (x + 10, y + 14, 32, 32), Align::Center);
    pen.text(12, true, account, p.text, (x + 50, y + 12, w - 72, 18), Align::Left);
    pen.fill((x + 50, y + 37, 6, 6), 3, ind, 1.0);
    pen.text(11, false, status, p.secondary, (x + 61, y + 32, w - 83, 16), Align::Left);
    pen.icon(9, CHEVRON, p.secondary, (x + w - 22, y, 14, h));
}

/// "Segoe MDL2 Assets" right chevron.
const CHEVRON: &str = "\u{E76C}";

fn paint_accounts_body(l: &mut Canvas, accounts: &AccountsView, dark: bool, scale: f32, hover: Option<Hit>) {
    let mut pen = Pen::new(l, dark, scale);
    let p = pen.p;
    let (cw, ch) = pen.size();
    let (ox, pane_w) = desktop_bounds(cw);
    let (x, w) = (ox + P, pane_w - 2 * P);
    pen.background();
    let shown = accounts.accounts.len().min(MAX_ACCOUNT_ROWS);
    pen.section(t(T::CuentasSecLista), x, ACCOUNTS_LIST_Y, w);
    pen.card((x, ACCOUNTS_LIST_Y, w, shown.max(1) as i32 * ACCOUNT_ROW_H + 4), false);
    if shown == 0 {
        pen.text(13, false, t(T::CuentasVacio), p.secondary, (x + 18, ACCOUNTS_LIST_Y + 2, w - 36, ACCOUNT_ROW_H), Align::Left);
    }
    for (i, account) in accounts.accounts.iter().take(shown).enumerate() {
        let (rx, ry, rw, rh) = account_row_rect(i, cw);
        let active = accounts.active.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(account));
        let hot = !active && hover == Some(Hit::AccountRow(i));
        if hot {
            pen.fill((rx + 4, ry + 2, rw - 8, rh - 4), 12, p.btn_hover, 1.0);
        } else if i > 0 {
            pen.line(rx + 58, ry, rw - 74);
        }
        let initial: String = account.chars().next().unwrap_or('i').to_uppercase().collect();
        let av = (rx + 14, ry + (rh - 34) / 2, 34, 34);
        pen.fill(av, 17, if active { p.accent_btn } else { p.track }, 1.0);
        pen.text(13, true, &initial, if active { [255, 255, 255] } else { p.text }, av, Align::Center);
        pen.text(13, active, account, p.text, (rx + 58, ry, rw - 176, rh), Align::Left);
        let pill = (rx + rw - 104, ry + (rh - 26) / 2, 90, 26);
        if active {
            pen.fill(pill, 13, p.green, if dark { 0.14 } else { 0.10 });
            pen.text(12, true, t(T::CuentasActiva), p.green, pill, Align::Center);
        } else {
            pen.button(pill, t(T::CuentasUsar), Look::Accent, hot);
        }
    }

    let y = accounts_open_dest_rect(cw).1 - 15;
    pen.card((x, y, w, 60), false);
    pen.badge((x + 14, y + 13), 34, "\u{E8B7}", p.accent);
    pen.text(12, false, t(T::CuentasDestino), p.secondary, (x + 60, y + 11, w - 180, 18), Align::Left);
    let dest = accounts.base_dest.as_deref().unwrap_or_else(|| t(T::CuentasSinDestino));
    pen.text(13, true, dest, p.text, (x + 60, y + 29, w - 180, 20), Align::Left);
    pen.button(accounts_open_dest_rect(cw), t(T::CopiaAbrir), Look::Accent, hover == Some(Hit::AccountsOpenDest));

    let r @ (x, y, w, _) = accounts_sync_all_rect(cw);
    let hot = hover == Some(Hit::AccountsSyncAll);
    pen.card(r, hot);
    pen.badge((x + 14, y + 13), 34, "\u{E895}", p.accent);
    pen.text(13, true, t(T::CuentasSyncTodas), p.text, (x + 60, y + 11, w - 130, 19), Align::Left);
    pen.text(12, false, t(T::CuentasSyncTodasDesc), p.secondary, (x + 60, y + 31, w - 130, 17), Align::Left);
    let (tx, ty, ..) = pen.px((x + w - 56, y + 20, 0, 0));
    paint_toggle_switch(pen.l, p, scale, tx, ty, accounts.sync_all, hot);

    pen.footer_bar(false);
    let (mid, label, look) = if accounts.active.is_some() {
        (Hit::LogoutActive, T::BotCerrarSesion, Look::Danger)
    } else {
        (Hit::SignInActive, T::BotIniciarSesion, Look::Plain)
    };
    for (i, (hit, label, look)) in [
        (Hit::AddAccount, T::BotAnadirCuenta, Look::Primary),
        (mid, label, look),
        (Hit::ChangeDest, T::BotCambiarDestino, Look::Plain),
    ]
    .into_iter()
    .enumerate()
    {
        pen.button(accounts_footer_rect(i as i32, cw, ch), t(label), look, hover == Some(hit));
    }
}

fn paint_scrollbar(
    l: &mut Canvas,
    p: &Palette,
    scale: f32,
    (tx, ty, tw, th): (i32, i32, i32, i32),
    view_ratio: f32,
    pos_ratio: f32,
    active: bool,
) {
    let e = |x: i32| x as f32 * scale;
    let bar_w = if active { e(8) } else { e(6) };
    let bar_x = e(tx) + (e(tw) - bar_w) / 2.0;
    let track_y = e(ty);
    let track_h = e(th).max(e(24));
    let thumb_h = (track_h * view_ratio.clamp(0.08, 1.0))
        .max(e(28))
        .min(track_h);
    let thumb_y = track_y + (track_h - thumb_h) * pos_ratio.clamp(0.0, 1.0);
    l.box_fill(
        bar_x,
        track_y,
        bar_w,
        track_h,
        bar_w / 2.0,
        p.track,
        if active { 0.7 } else { 0.4 },
    );
    let thumb_col = if active { p.accent } else { p.gray };
    l.box_fill(
        bar_x,
        thumb_y,
        bar_w,
        thumb_h,
        bar_w / 2.0,
        thumb_col,
        if active { 0.95 } else { 0.8 },
    );
}

/// A clickable row inside a card: icon, title, explanation, and a chevron.
#[allow(clippy::too_many_arguments)]
fn paint_action_row(pen: &mut Pen, r: Area, glyph: &str, title: &str, sub: &str, first: bool, enabled: bool, hot: bool, reserve: i32) {
    let p = pen.p;
    let (x, y, w, h) = r;
    if hot {
        pen.fill((x + 4, y + 2, w - 8, h - 4), 12, p.btn_hover, 1.0);
    } else if !first {
        pen.line(x + 62, y, w - 78);
    }
    pen.badge((x + 14, y + (h - 34) / 2), 34, glyph, if enabled { p.accent } else { p.gray });
    let tw = w - 62 - 40 - reserve;
    let ty = y + (h - 38) / 2;
    pen.text(13, true, title, if enabled { p.text } else { p.secondary }, (x + 62, ty, tw, 19), Align::Left);
    pen.text(12, false, sub, p.secondary, (x + 62, ty + 20, tw, 17), Align::Left);
    pen.icon(10, CHEVRON, if hot { p.accent } else { p.secondary }, (x + w - 30, y, 14, h));
}

fn paint_free_body(l: &mut Canvas, fr: &FreeSpaceView, dark: bool, scale: f32, hover: Option<Hit>, pulse: f32) {
    use crate::i18n::{miles, tf};
    use crate::tray::panel::bytes_dec;
    let mut pen = Pen::new(l, dark, scale);
    let p = pen.p;
    let (cw, ch) = pen.size();
    let (ox, pane_w) = desktop_bounds(cw);
    let (x, w) = (ox + P, pane_w - 2 * P);
    let active = fr.active_release.is_some();
    let presets = fr.presets();
    let hist = fr.recent_deletions.len().min(MAX_FREE_HISTORY);
    let max_scroll = free_max_scroll_for(fr, ch);
    let scroll = fr.scroll.clamp(0, max_scroll);
    pen.background();
    pen.dy = scroll;

    // The three steps: nothing is deleted on the first click.
    let mut sx = x;
    for (i, key) in [T::LibPaso1, T::LibPaso2, T::LibPaso3].into_iter().enumerate() {
        let y = TAB_BAR_H + 4;
        if i > 0 {
            pen.icon(8, CHEVRON, p.gray, (sx, y, 12, 20));
            sx += 22;
        }
        pen.fill((sx, y, 20, 20), 10, p.accent, if dark { 0.16 } else { 0.12 });
        pen.text(11, true, &(i + 1).to_string(), p.accent, (sx, y, 20, 20), Align::Center);
        let tw = pen.width(12, false, t(key)) + 4;
        pen.text(12, false, t(key), p.text, (sx + 27, y, tw, 20), Align::Left);
        sx += 27 + tw + 10;
    }

    if let Some(lv) = &fr.active_release {
        let reserve = if fr.release_can_pause { 232 } else { 142 };
        paint_release_card(&mut pen, (x, FREE_BASE_Y, w, FREE_ACTIVE_H), lv, pulse, false, reserve);
        pen.button(free_active_open_rect(cw), t(T::LibTabVerProgreso), Look::Primary, hover == Some(Hit::FreeActiveOpen));
        if fr.release_can_pause {
            let label = t(if fr.release_paused { T::AsReanudar } else { T::AsPausar });
            pen.button(free_active_pause_rect(cw), label, Look::Plain, hover == Some(Hit::FreeActivePause));
        }
    }

    // How much can be freed now.
    let y = FREE_BASE_Y + free_active_offset(active);
    pen.hero((x, y, w, FREE_SUM_H), if fr.all_items > 0 || fr.verifying.is_some() { Hero::Good } else { Hero::Paused });
    let (ix, iw) = (x + 22, w - 44);
    pen.text(13, false, t(T::LibTabListo), HERO_SOFT, (ix, y + 16, iw, 18), Align::Left);
    if let Some((done, total)) = fr.verifying {
        let f = if total > 0 { done as f64 / total as f64 } else { 0.0 };
        let line = tf(T::LibTabVerifInline, &[("p", &(f * 100.0).round()), ("d", &miles(done as u64)), ("t", &miles(total as u64))]);
        pen.text_fit([18, 14], &line, WHITE, (ix, y + 42, iw, 28), Align::Left);
        pen.hero_bar((ix, y + 88, iw, 8), Some(f), pulse);
    } else {
        if fr.all_items > 0 {
            let size = bytes_dec(fr.all_bytes);
            let sw = pen.width(34, true, &size) + 14;
            pen.text(34, true, &size, WHITE, (ix, y + 34, sw, 44), Align::Left);
            let verified = tf(T::LibVerificadosPill, &[("n", &miles(fr.all_items))]);
            pen.icon(12, "\u{E73E}", WHITE, (ix + sw, y + 50, 16, 18));
            pen.text(13, false, &verified, HERO_SOFT, (ix + sw + 22, y + 49, iw - sw - 22, 20), Align::Left);
        } else {
            pen.wrapped(14, t(T::LibTabNada), WHITE, (ix, y + 40, iw, 40));
        }
        if fr.all_items > 0 || fr.protected_items > 0 {
            // Stacked bar: photos, videos, and what stays protected.
            const PHOTOS: Rgb = [255, 255, 255];
            const VIDEOS: Rgb = [128, 226, 172];
            const REST: Rgb = [86, 146, 116];
            let total = (fr.photos_bytes + fr.videos_bytes + fr.protected_bytes).max(1) as f64;
            let bar_y = y + 88;
            pen.fill((ix, bar_y, iw, 8), 4, REST, 1.0);
            let part = |b: u64| if b == 0 { 0 } else { ((iw as f64 * b as f64 / total).round() as i32).max(8) };
            let (pw, vw) = (part(fr.photos_bytes), part(fr.videos_bytes));
            if vw > 0 {
                pen.fill((ix, bar_y, (pw + vw).min(iw), 8), 4, VIDEOS, 1.0);
            }
            if pw > 0 {
                pen.fill((ix, bar_y, pw.min(iw), 8), 4, PHOTOS, 1.0);
            }
            let col = iw / 3;
            let group = |label: &str, n: u64, b: u64| format!("{label}: {} ({})", miles(n), bytes_dec(b));
            let mut legend = vec![
                (PHOTOS, group(t(T::AsFiltroFotos), fr.photos_count, fr.photos_bytes)),
                (VIDEOS, group(t(T::AsFiltroVideos), fr.videos_count, fr.videos_bytes)),
            ];
            if fr.protected_items > 0 {
                legend.push((REST, tf(T::LibTabProtegidos, &[("n", &miles(fr.protected_items)), ("b", &bytes_dec(fr.protected_bytes))])));
            }
            for (i, (c, label)) in legend.iter().enumerate() {
                let lx = ix + i as i32 * col;
                pen.fill((lx, y + 113, 8, 8), 4, *c, 1.0);
                pen.text(12, false, label, HERO_SOFT, (lx + 14, y + 108, col - 16, 18), Align::Left);
            }
        }
    }

    // Quick goal.
    let y = free_goal_y(active);
    pen.section(t(T::LibSecModos), x, y, w);
    pen.card((x, y, w, FREE_GOAL_H), false);
    let tw = w - 18 - 328;
    pen.text(13, true, t(T::LibMetaTit), p.text, (x + 18, y + 13, tw, 19), Align::Left);
    pen.text(12, false, t(T::LibMetaSub), p.secondary, (x + 18, y + 33, tw, 17), Align::Left);
    for (i, &gb) in FREE_QUICK_GBS.iter().enumerate() {
        let on = fr.all_bytes > 0;
        let look = if on { Look::Plain } else { Look::Muted };
        pen.button(free_quick_goal_rect(active, i, cw), &format!("+{gb} GB"), look, on && hover == Some(Hit::FreeQuickGoal(gb)));
    }
    let r @ (bx, by, bw, bh) = free_quick_order_rect(active, cw);
    let area = pen.px(r);
    paint_select_box(pen.l, p, scale, area, fr.order_dropdown_open, hover == Some(Hit::FreeQuickOrder));
    let order = t(if fr.quick_largest_first { T::LibTabMetaMayor } else { T::LibTabMetaAntiguo });
    pen.text(12, false, order, p.text, (bx + 10, by, bw - 32, bh), Align::Left);

    // Presets.
    pen.card((x, free_list_y(active), w, presets.len() as i32 * FREE_ROW_H + 4), false);
    for (i, &preset) in presets.iter().enumerate() {
        let (glyph, title, sub, figures) = match preset {
            FreePreset::AllDownloaded => ("\u{E73E}", T::LibTabOptDescargado, t(T::LibTabOptDescargadoSub).to_string(), Some((fr.all_items, fr.all_bytes))),
            FreePreset::VideosOnly => ("\u{E714}", T::LibTabOptVideos, t(T::LibTabOptVideosSub).to_string(), Some((fr.videos_count, fr.videos_bytes))),
            FreePreset::DownloadedPeriods => (
                "\u{E787}",
                T::LibTabOptPeriodos,
                tf(T::LibTabOptPeriodosSub, &[("p", &fr.periods_spec.as_deref().unwrap_or(""))]),
                Some((fr.periods_items, fr.periods_bytes)),
            ),
            FreePreset::Keep6Months => ("\u{E823}", T::LibTabOpt6Meses, t(T::LibTabOpt6MesesSub).to_string(), Some((fr.keep_6m_items, fr.keep_6m_bytes))),
            FreePreset::Keep1Year => ("\u{E81C}", T::LibTabOpt1Anio, t(T::LibTabOpt1AnioSub).to_string(), Some((fr.keep_1y_items, fr.keep_1y_bytes))),
            FreePreset::CustomPeriods | FreePreset::TargetGb { .. } => ("\u{E71C}", T::LibTabOptPersonal, t(T::LibTabOptPersonalSub).to_string(), None),
        };
        let enabled = figures.is_none_or(|(n, _)| n > 0);
        let r @ (rx, ry, rw, rh) = free_row_rect_with(active, i, cw);
        paint_action_row(&mut pen, r, glyph, t(title), &sub, i == 0, enabled, hover == Some(Hit::FreePresetRow(preset)), 100);
        let fx = rx + rw - 40 - 96;
        match figures {
            Some((n, b)) if n > 0 => {
                pen.text(14, true, &bytes_dec(b), p.text, (fx, ry + 10, 96, 19), Align::Right);
                pen.text(11, false, &tf(T::LibItems, &[("n", &miles(n))]), p.secondary, (fx, ry + 30, 96, 17), Align::Right);
            }
            Some(_) => pen.text(12, false, t(T::LibTabSinElegibles), p.secondary, (fx, ry, 96, rh), Align::Right),
            None => {}
        }
    }

    // Recent deletions, restorable for 30 days.
    if hist > 0 {
        let y = free_hist_card_y(active, presets.len());
        pen.section(t(T::LibSecHistorial), x, y, w);
        pen.card((x, y, w, 44 + hist as i32 * 38), false);
        pen.text(13, true, t(T::LibTabHistorial), p.text, (x + 18, y + 11, w - 170, 22), Align::Left);
        pen.button(free_icloud_btn_rect(active, presets.len(), cw), t(T::LibTabAbrirIcloud), Look::Accent, hover == Some(Hit::FreeOpenIcloud));
        let today = chrono::Utc::now().date_naive();
        for (i, sess) in fr.recent_deletions.iter().take(hist).enumerate() {
            let r @ (_, by, _, bh) = free_restore_btn_rect_with(active, presets.len(), i, cw);
            pen.line(x + 18, by - 5, w - 36);
            let date = sess.deleted_at.get(..10).unwrap_or(&sess.deleted_at);
            let left = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok().map(|d| (30 - (today - d).num_days()).clamp(0, 30));
            let mut line = format!("{date}  ·  {}  ·  {}", bytes_dec(sess.bytes), tf(T::LibItems, &[("n", &miles(sess.items))]));
            if let Some(d) = left {
                line.push_str("  ·  ");
                line.push_str(&tf(T::LibTabDiasRestantes, &[("d", &d)]));
            }
            let urgent = left.is_some_and(|d| d <= 7);
            pen.text(12, false, &line, if urgent { p.orange } else { p.secondary }, (x + 18, by, w - 140, bh), Align::Left);
            let confirm = fr.confirm_restore == Some(i);
            let label = t(if confirm { T::LibTabRestaurarConf } else { T::LibTabRestaurar });
            pen.button(r, label, if confirm { Look::Warn } else { Look::Plain }, hover == Some(Hit::FreeRestore(i)));
        }
    }

    // Occasional tools, each with its explanation.
    let y = free_tools_y(active, presets.len(), hist);
    pen.section(t(T::LibSecHerramientas), x, y, w);
    pen.card((x, y, w, FREE_TOOLS.len() as i32 * FREE_ROW_H + 4), false);
    for (i, (hit, glyph, title, sub)) in FREE_TOOLS.into_iter().enumerate() {
        let enabled = hit != Hit::FreeViewDeleted || fr.has_deleted_csv;
        let r = free_tool_rect(active, presets.len(), hist, i, cw);
        paint_action_row(&mut pen, r, glyph, t(title), t(sub), i == 0, enabled, hover == Some(hit), 0);
    }

    let y = y + FREE_TOOLS.len() as i32 * FREE_ROW_H + 18;
    pen.icon(13, "\u{E72E}", p.green, (x + 2, y, 16, 18));
    pen.wrapped(12, t(T::LibTabSeguridad), p.secondary, (x + 26, y, w - 30, 34));

    if max_scroll > 0 {
        let view_h = ch - FOOTER_HEIGHT - TAB_BAR_H;
        let total = free_content_bottom_with(active, presets.len(), hist) - TAB_BAR_H;
        let track = (ox + pane_w - P + 2, TAB_BAR_H + 8, 12, (view_h - 16).max(24));
        paint_scrollbar(pen.l, p, scale, track, view_h as f32 / total as f32, scroll as f32 / max_scroll as f32, hover == Some(Hit::Scrollbar));
    }

    pen.footer_bar(true);
    pen.button(free_footer_rect(0, cw, ch), t(T::LibTabAbrirAsistente), Look::Primary, hover == Some(Hit::FreeOpenWizard));
    pen.button(free_footer_rect(1, cw, ch), t(T::LibTabVerificar), Look::Plain, hover == Some(Hit::FreeVerifyAll));

    if fr.order_dropdown_open {
        let opts = [t(T::LibTabMetaMayor).to_string(), t(T::LibTabMetaAntiguo).to_string()];
        let hovered = match hover {
            Some(Hit::FreeOrderOption(i)) => Some(i),
            _ => None,
        };
        paint_dropdown_popup(pen.l, p, dark, scale, free_order_menu_rect(fr, cw, ch), &opts, usize::from(!fr.quick_largest_first), hovered);
    }
}

/// Paints a rounded select dropdown trigger box (`[ Value   ▾ ]`) with an anti-aliased chevron.
fn paint_select_box(
    l: &mut Canvas,
    p: &Palette,
    scale: f32,
    (x, y, w, h): (f32, f32, f32, f32),
    is_open: bool,
    is_hover: bool,
) {
    let e = |v: i32| v as f32 * scale;
    let border = if is_open || is_hover {
        p.accent
    } else {
        p.btn_border
    };
    let bg = if is_open || is_hover {
        p.btn_hover
    } else {
        p.btn
    };
    let inset = if is_open { 1.5 * scale.max(1.0) } else { 1.0 };
    l.box_fill(x, y, w, h, e(9), border, 1.0);
    l.box_fill(
        x + inset,
        y + inset,
        w - 2.0 * inset,
        h - 2.0 * inset,
        e(8),
        bg,
        1.0,
    );
    // Subtle separator before chevron + crisp anti-aliased chevron.
    let sep_x = x + w - e(22);
    l.box_fill(
        sep_x,
        y + e(5),
        scale.round().max(1.0),
        h - e(10),
        0.0,
        p.line,
        0.7,
    );
    let chev_color = if is_open || is_hover {
        p.accent
    } else {
        p.secondary
    };
    paint_chevron(
        l,
        x + w - e(11),
        y + h / 2.0,
        3.6 * scale,
        is_open,
        chev_color,
        scale,
    );
}

fn paint_chevron(l: &mut Canvas, cx: f32, cy: f32, half_w: f32, up: bool, color: Rgb, scale: f32) {
    let g = (1.6 * scale).max(1.4);
    let steps = 8;
    for i in 0..=steps {
        let k = i as f32 / steps as f32;
        let dy = if up {
            half_w * 0.5 - k * half_w
        } else {
            -half_w * 0.5 + k * half_w
        };
        let lx = cx - half_w + k * half_w;
        let rx = cx + half_w - k * half_w;
        let py = cy + dy;
        l.box_fill(lx - g / 2.0, py - g / 2.0, g, g, g / 2.0, color, 1.0);
        l.box_fill(rx - g / 2.0, py - g / 2.0, g, g, g / 2.0, color, 1.0);
    }
}

fn paint_checkmark_small(l: &mut Canvas, x: f32, y: f32, side: f32, color: Rgb) {
    let g = (side / 7.5).max(1.5);
    let steps = 10;
    for i in 0..=steps {
        let k = i as f32 / steps as f32;
        let (ax, ay) = (x + side * (0.15 + 0.22 * k), y + side * (0.52 + 0.22 * k));
        l.box_fill(ax - g / 2.0, ay - g / 2.0, g, g, g / 2.0, color, 1.0);
        let (bx, by) = (x + side * (0.37 + 0.45 * k), y + side * (0.74 - 0.50 * k));
        l.box_fill(bx - g / 2.0, by - g / 2.0, g, g, g / 2.0, color, 1.0);
    }
}

fn paint_toggle_switch(
    l: &mut Canvas,
    p: &Palette,
    scale: f32,
    x: f32,
    y: f32,
    on: bool,
    is_hover: bool,
) {
    let e = |v: i32| v as f32 * scale;
    let (w, h) = (e(38), e(20));
    let (track_bg, border) = if on {
        (
            if is_hover {
                p.accent_btn_hover
            } else {
                p.accent_btn
            },
            p.accent_btn,
        )
    } else {
        (if is_hover { p.btn_hover } else { p.track }, p.btn_border)
    };
    l.box_fill(x, y, w, h, h / 2.0, border, 1.0);
    l.box_fill(
        x + 1.0,
        y + 1.0,
        w - 2.0,
        h - 2.0,
        h / 2.0 - 1.0,
        track_bg,
        1.0,
    );
    let knob = e(14);
    let kx = if on { x + w - knob - e(3) } else { x + e(3) };
    let ky = y + (h - knob) / 2.0;
    let knob_col = if on { [255, 255, 255] } else { p.card };
    l.box_fill(kx, ky, knob, knob, knob / 2.0, knob_col, 1.0);
}

#[allow(clippy::too_many_arguments)]
fn paint_dropdown_popup(
    l: &mut Canvas,
    p: &Palette,
    dark: bool,
    scale: f32,
    (mx, my, mw, mh): (i32, i32, i32, i32),
    options: &[String],
    selected_idx: usize,
    hovered_idx: Option<usize>,
) {
    let e = |v: i32| v as f32 * scale;
    // Layered drop shadow for clear visual elevation over underlying cards.
    l.box_fill(
        e(mx + 1),
        e(my + 4),
        e(mw),
        e(mh),
        e(12),
        [0, 0, 0],
        if dark { 0.45 } else { 0.18 },
    );
    l.box_fill(
        e(mx),
        e(my + 2),
        e(mw),
        e(mh),
        e(12),
        [0, 0, 0],
        if dark { 0.28 } else { 0.10 },
    );
    let surface = if dark { [48, 56, 66] } else { [255, 255, 255] };
    l.box_fill(e(mx), e(my), e(mw), e(mh), e(12), p.accent, 0.9);
    l.box_fill(
        e(mx) + 1.0,
        e(my) + 1.0,
        e(mw) - 2.0,
        e(mh) - 2.0,
        e(11),
        surface,
        1.0,
    );

    for idx in 0..options.len() {
        let oy = my + 4 + idx as i32 * DROPDOWN_ITEM_H;
        let is_sel = idx == selected_idx;
        let is_hov = hovered_idx == Some(idx);
        if is_hov {
            l.box_fill(
                e(mx + 4),
                e(oy),
                e(mw - 8),
                e(DROPDOWN_ITEM_H),
                e(9),
                p.btn_hover,
                1.0,
            );
        } else if is_sel {
            l.box_fill(
                e(mx + 4),
                e(oy),
                e(mw - 8),
                e(DROPDOWN_ITEM_H),
                e(9),
                p.accent_btn,
                if dark { 0.24 } else { 0.12 },
            );
        }
        if is_sel {
            paint_checkmark_small(l, e(mx + 10), e(oy + 7), e(14), p.accent);
        }
    }

    let f_norm = Font::new(e(13), false);
    let f_bold = Font::new(e(13), true);
    let dc = l.dc;
    unsafe { gdi::GdiFlush() };
    for (idx, opt) in options.iter().enumerate() {
        let oy = my + 4 + idx as i32 * DROPDOWN_ITEM_H;
        let is_sel = idx == selected_idx;
        let col = if is_sel { p.accent } else { p.text };
        text(
            dc,
            if is_sel { &f_bold } else { &f_norm },
            opt,
            col,
            (e(mx + 28), e(oy), e(mw - 36), e(DROPDOWN_ITEM_H)),
            Align::Left,
        );
    }
}

fn paint_settings_body(
    l: &mut Canvas,
    s: &SettingsView,
    dark: bool,
    scale: f32,
    hover: Option<Hit>,
) {
    let p = if dark { &DARK } else { &LIGHT };
    let e = |x: i32| x as f32 * scale;
    let (w, h) = (l.width as f32, l.height as f32);
    let canvas_w = (w / scale).round() as i32;
    let canvas_h = (h / scale).round() as i32;
    let (ox, cw) = desktop_bounds(canvas_w);
    let left_x = e(ox + P);
    let usable_w = e(cw - 2 * P);
    let footer_y = canvas_h - FOOTER_HEIGHT;
    let max_sc = settings_max_scroll(s.use_periods, canvas_h);
    let sc = s.scroll.clamp(0, max_sc);
    let sy = |y: i32| e(y - sc);

    l.box_fill(0.0, 0.0, w, h, 0.0, p.bg, 1.0);

    // Card 1: Sync & Automation (4 select dropdown rows).
    let c1_y = sy(SET_SYNC_Y);
    let c1_h = e(SET_ROW_H * 4 + 4);
    l.box_fill(left_x, c1_y, usable_w, c1_h, e(CARD_R), p.card_border, 1.0);
    l.box_fill(
        left_x + 1.0,
        c1_y + 1.0,
        usable_w - 2.0,
        c1_h - 2.0,
        e(CARD_R - 1),
        p.card,
        1.0,
    );
    for (row, sel) in [
        (0, SettingSelect::AutoCheck),
        (1, SettingSelect::Interval),
        (2, SettingSelect::AutoSave),
        (3, SettingSelect::Concurrency),
    ] {
        let (rx, ry, rw, rh) = settings_sync_row_rect(row, canvas_w);
        let is_hover = hover == Some(sel.to_hit());
        let is_open = s.open_dropdown == Some(sel);
        if is_hover || is_open {
            l.box_fill(
                e(rx) + 2.0,
                sy(ry),
                e(rw) - 4.0,
                e(rh),
                e(11),
                p.btn_hover,
                0.55,
            );
        }
        if row > 0 {
            l.box_fill(
                left_x + e(12),
                sy(ry),
                usable_w - e(24),
                scale.round().max(1.0),
                0.0,
                p.line,
                0.8,
            );
        }
        let (bx, by, bw, bh) = sel.box_rect(s.use_periods, canvas_w);
        paint_select_box(
            l,
            p,
            scale,
            (e(bx), sy(by), e(bw), e(bh)),
            is_open,
            is_hover,
        );
    }

    // Card 2: Local backup scope (2 side-by-side selectable Mode Cards: Save all vs Specific periods).
    let c2_y = sy(SET_SCOPE_Y);
    let c2_h = e(settings_scope_card_h(s.use_periods));
    l.box_fill(left_x, c2_y, usable_w, c2_h, e(CARD_R), p.card_border, 1.0);
    l.box_fill(
        left_x + 1.0,
        c2_y + 1.0,
        usable_w - 2.0,
        c2_h - 2.0,
        e(CARD_R - 1),
        p.card,
        1.0,
    );
    for (is_periods, hit) in [(false, Hit::SetScopeAll), (true, Hit::SetScopePeriods)] {
        let (px, py, pw, ph) = settings_scope_pill_rect(is_periods, canvas_w);
        let active = s.use_periods == is_periods;
        let is_hover = hover == Some(hit);
        let border = if active || is_hover {
            p.accent
        } else {
            p.btn_border
        };
        let inset = if active { 1.5 * scale.max(1.0) } else { 1.0 };
        l.box_fill(e(px), sy(py), e(pw), e(ph), e(12), border, 1.0);
        if active {
            l.box_fill(
                e(px) + inset,
                sy(py) + inset,
                e(pw) - 2.0 * inset,
                e(ph) - 2.0 * inset,
                e(11),
                p.card,
                1.0,
            );
            l.box_fill(
                e(px) + inset,
                sy(py) + inset,
                e(pw) - 2.0 * inset,
                e(ph) - 2.0 * inset,
                e(11),
                p.accent_btn,
                if dark { 0.20 } else { 0.08 },
            );
        } else {
            let bg = if is_hover { p.btn_hover } else { p.btn };
            l.box_fill(
                e(px) + inset,
                sy(py) + inset,
                e(pw) - 2.0 * inset,
                e(ph) - 2.0 * inset,
                e(11),
                bg,
                1.0,
            );
        }
        // Radio indicator dot on the left of each mode card.
        let (rcx, rcy, rd) = (e(px + 10), sy(py + 10), e(16));
        l.box_fill(
            rcx,
            rcy,
            rd,
            rd,
            rd / 2.0,
            if active { p.accent_btn } else { p.secondary },
            1.0,
        );
        l.box_fill(
            rcx + e(2),
            rcy + e(2),
            rd - e(4),
            rd - e(4),
            rd / 2.0 - e(2),
            p.card,
            1.0,
        );
        if active {
            l.box_fill(
                rcx + e(4),
                rcy + e(4),
                rd - e(8),
                rd - e(8),
                rd / 2.0 - e(4),
                p.accent_btn,
                1.0,
            );
        }
    }
    let parsed_sel = crate::criteria::parse_periods(&s.periods_input).unwrap_or_default();
    let has_avail = !s.available_periods.is_empty();
    let avail_years = s.available_years();
    if s.use_periods {
        let (ix, iy, iw, ih) = settings_periods_input_rect(canvas_w);
        let border = if s.periods_focused {
            p.accent
        } else {
            p.btn_border
        };
        l.box_fill(e(ix), sy(iy), e(iw), e(ih), e(9), border, 1.0);
        let inset = if s.periods_focused { 2.0 } else { 1.0 };
        l.box_fill(
            e(ix) + inset,
            sy(iy) + inset,
            e(iw) - 2.0 * inset,
            e(ih) - 2.0 * inset,
            e(8),
            p.bg,
            1.0,
        );
        if !has_avail {
            let (cx, cy, cw, ch) = settings_check_now_rect(false, canvas_w);
            let is_hover = hover == Some(Hit::SetCheckNow);
            let bg = if is_hover {
                p.accent_btn_hover
            } else {
                p.accent_btn
            };
            l.box_fill(e(cx), sy(cy), e(cw), e(ch), e(12), p.accent_btn, 1.0);
            l.box_fill(
                e(cx) + 1.0,
                sy(cy) + 1.0,
                e(cw) - 2.0,
                e(ch) - 2.0,
                e(11),
                bg,
                1.0,
            );
            for i in 0..4 {
                let (qx, qy, qw, qh) = settings_period_quick_rect(i, canvas_w);
                let is_hover = hover == Some(Hit::SetPeriodQuick(i));
                let bg = if is_hover { p.btn_hover } else { p.btn };
                l.box_fill(e(qx), sy(qy), e(qw), e(qh), e(12), p.btn_border, 1.0);
                l.box_fill(
                    e(qx) + 1.0,
                    sy(qy) + 1.0,
                    e(qw) - 2.0,
                    e(qh) - 2.0,
                    e(11),
                    bg,
                    1.0,
                );
            }
        } else {
            let (cx, cy, cw, ch) = settings_check_now_rect(true, canvas_w);
            let is_hover = hover == Some(Hit::SetCheckNow);
            let bg = if is_hover { p.btn_hover } else { p.btn };
            l.box_fill(e(cx), sy(cy), e(cw), e(ch), e(12), p.btn_border, 1.0);
            l.box_fill(
                e(cx) + 1.0,
                sy(cy) + 1.0,
                e(cw) - 2.0,
                e(ch) - 2.0,
                e(11),
                bg,
                1.0,
            );
            if let Some(ey) = s.expanded_year {
                let (bx, by, bw, bh) = settings_back_years_rect(canvas_w);
                let is_hover = hover == Some(Hit::SetBackToYears);
                let bg = if is_hover { p.btn_hover } else { p.btn };
                l.box_fill(e(bx), sy(by), e(bw), e(bh), e(12), p.btn_border, 1.0);
                l.box_fill(
                    e(bx) + 1.0,
                    sy(by) + 1.0,
                    e(bw) - 2.0,
                    e(bh) - 2.0,
                    e(11),
                    bg,
                    1.0,
                );
                for (idx, (m, _, _)) in s.available_months_in(ey).into_iter().take(12).enumerate() {
                    let (mx, my, mw, mh) = settings_month_chip_rect(idx, canvas_w);
                    let chosen = parsed_sel.contains(&(ey, m));
                    let is_hover = hover == Some(Hit::SetToggleMonth(ey, m));
                    let (bg, border) = if chosen {
                        (p.accent_btn, p.accent_btn)
                    } else {
                        (if is_hover { p.btn_hover } else { p.btn }, p.btn_border)
                    };
                    l.box_fill(e(mx), sy(my), e(mw), e(mh), e(12), border, 1.0);
                    l.box_fill(
                        e(mx) + 1.0,
                        sy(my) + 1.0,
                        e(mw) - 2.0,
                        e(mh) - 2.0,
                        e(11),
                        bg,
                        1.0,
                    );
                }
            } else {
                for (idx, &(yr, _, _)) in avail_years.iter().enumerate() {
                    let (yx, yy, yw, yh) = settings_year_chip_rect(idx, canvas_w);
                    let avail_m = s.available_months_in(yr);
                    let sel_m = if avail_m.is_empty() {
                        (1..=12)
                            .filter(|m| parsed_sel.contains(&(yr, *m)))
                            .count()
                    } else {
                        avail_m
                            .iter()
                            .filter(|(m, _, _)| parsed_sel.contains(&(yr, *m)))
                            .count()
                    };
                    let all_sel = if avail_m.is_empty() {
                        sel_m == 12
                    } else {
                        sel_m == avail_m.len()
                    };
                    let partial = sel_m > 0 && !all_sel;
                    let is_hover = hover == Some(Hit::SetToggleYear(yr))
                        || hover == Some(Hit::SetExpandYear(yr));
                    let (bg, border) = if all_sel {
                        (p.accent_btn, p.accent_btn)
                    } else if partial {
                        (if is_hover { p.btn_hover } else { p.btn }, p.accent)
                    } else {
                        (if is_hover { p.btn_hover } else { p.btn }, p.btn_border)
                    };
                    l.box_fill(e(yx), sy(yy), e(yw), e(yh), e(12), border, 1.0);
                    l.box_fill(
                        e(yx) + 1.0,
                        sy(yy) + 1.0,
                        e(yw) - 2.0,
                        e(yh) - 2.0,
                        e(11),
                        bg,
                        1.0,
                    );
                    l.box_fill(
                        e(yx + yw - 20),
                        sy(yy + 4),
                        scale.round().max(1.0),
                        e(yh - 8),
                        0.0,
                        if all_sel { p.accent_text } else { p.line },
                        0.6,
                    );
                }
            }
        }
    }

    // Card 3: Filters, Storage & Integrity (5 select dropdown rows).
    let c3_y = sy(settings_storage_card_y(s.use_periods));
    let c3_h = e(SET_ROW_H * 5 + 4);
    l.box_fill(left_x, c3_y, usable_w, c3_h, e(CARD_R), p.card_border, 1.0);
    l.box_fill(
        left_x + 1.0,
        c3_y + 1.0,
        usable_w - 2.0,
        c3_h - 2.0,
        e(CARD_R - 1),
        p.card,
        1.0,
    );
    for (row, sel) in [
        (0, SettingSelect::MediaFilter),
        (1, SettingSelect::MinFreeGb),
        (2, SettingSelect::QuietHours),
        (3, SettingSelect::VerifyDays),
        (4, SettingSelect::FreeAlertGb),
    ] {
        let (rx, ry, rw, rh) = settings_storage_row_rect(row, s.use_periods, canvas_w);
        let is_hover = hover == Some(sel.to_hit());
        let is_open = s.open_dropdown == Some(sel);
        if is_hover || is_open {
            l.box_fill(
                e(rx) + 2.0,
                sy(ry),
                e(rw) - 4.0,
                e(rh),
                e(11),
                p.btn_hover,
                0.55,
            );
        }
        if row > 0 {
            l.box_fill(
                left_x + e(12),
                sy(ry),
                usable_w - e(24),
                scale.round().max(1.0),
                0.0,
                p.line,
                0.8,
            );
        }
        let (bx, by, bw, bh) = sel.box_rect(s.use_periods, canvas_w);
        paint_select_box(
            l,
            p,
            scale,
            (e(bx), sy(by), e(bw), e(bh)),
            is_open,
            is_hover,
        );
    }

    // Card 4: App, Notifications & Language (3 select dropdown rows + 2 toggle switches).
    let c4_y = sy(settings_app_card_y(s.use_periods));
    let c4_h = e(SET_ROW_H * 5 + 4);
    l.box_fill(left_x, c4_y, usable_w, c4_h, e(CARD_R), p.card_border, 1.0);
    l.box_fill(
        left_x + 1.0,
        c4_y + 1.0,
        usable_w - 2.0,
        c4_h - 2.0,
        e(CARD_R - 1),
        p.card,
        1.0,
    );
    for (row, sel) in [
        (0, SettingSelect::NotifyMode),
        (1, SettingSelect::Domain),
        (2, SettingSelect::Language),
    ] {
        let (rx, ry, rw, rh) = settings_app_row_rect(row, s.use_periods, canvas_w);
        let is_hover = hover == Some(sel.to_hit());
        let is_open = s.open_dropdown == Some(sel);
        if is_hover || is_open {
            l.box_fill(
                e(rx) + 2.0,
                sy(ry),
                e(rw) - 4.0,
                e(rh),
                e(11),
                p.btn_hover,
                0.55,
            );
        }
        if row > 0 {
            l.box_fill(
                left_x + e(12),
                sy(ry),
                usable_w - e(24),
                scale.round().max(1.0),
                0.0,
                p.line,
                0.8,
            );
        }
        let (bx, by, bw, bh) = sel.box_rect(s.use_periods, canvas_w);
        paint_select_box(
            l,
            p,
            scale,
            (e(bx), sy(by), e(bw), e(bh)),
            is_open,
            is_hover,
        );
    }
    for (row, hit, on) in [
        (3, Hit::SetAutostart, s.autostart),
        (4, Hit::SetAutoUpdate, s.auto_update),
    ] {
        let (rx, ry, rw, rh) = settings_app_row_rect(row, s.use_periods, canvas_w);
        let is_hover = hover == Some(hit);
        if is_hover {
            l.box_fill(
                e(rx) + 2.0,
                sy(ry),
                e(rw) - 4.0,
                e(rh),
                e(11),
                p.btn_hover,
                0.55,
            );
        }
        l.box_fill(
            left_x + e(12),
            sy(ry),
            usable_w - e(24),
            scale.round().max(1.0),
            0.0,
            p.line,
            0.8,
        );
        paint_toggle_switch(
            l,
            p,
            scale,
            e(rx + rw - 50),
            sy(ry + (rh - 20) / 2),
            on,
            is_hover,
        );
    }

    let f_xs = Font::new(e(11), false);
    let f_sm = Font::new(e(12), false);
    let f_norm = Font::new(e(13), false);
    let f_bold = Font::new(e(13), true);
    let f_sec = Font::new(e(14), true);
    let f_mono = Font::family(e(12), false, "Consolas");
    let dc = l.dc;
    unsafe { gdi::GdiFlush() };

    // Section headers above each of the 4 cards.
    text(
        dc,
        &f_sec,
        t(T::AjustesSecSync),
        p.text,
        (left_x + e(2), sy(SET_SYNC_Y - 28), usable_w, e(20)),
        Align::Left,
    );
    text(
        dc,
        &f_sec,
        t(T::AjustesSecAlcance),
        p.text,
        (left_x + e(2), sy(SET_SCOPE_Y - 28), usable_w, e(20)),
        Align::Left,
    );
    text(
        dc,
        &f_sec,
        t(T::AjustesSecAlmacen),
        p.text,
        (
            left_x + e(2),
            sy(settings_storage_card_y(s.use_periods) - 28),
            usable_w,
            e(20),
        ),
        Align::Left,
    );
    text(
        dc,
        &f_sec,
        t(T::AjustesSecApp),
        p.text,
        (
            left_x + e(2),
            sy(settings_app_card_y(s.use_periods) - 28),
            usable_w,
            e(20),
        ),
        Align::Left,
    );

    let interval_str = format!("{} h", s.interval_hours);
    let conc_str = format!("{}", s.concurrency);
    let interval_desc = if s.auto_check {
        t(T::AjustesDescIntervalo)
    } else {
        t(T::AjustesDescIntervaloOff)
    };
    let sync_rows = [
        (
            0,
            SettingSelect::AutoCheck,
            t(T::AjustesAutoCheck),
            t(T::AjustesDescAutoCheck),
            if s.auto_check {
                t(T::AjustesAuto)
            } else {
                t(T::AjustesManual)
            },
            p.text,
            false,
        ),
        (
            1,
            SettingSelect::Interval,
            t(T::AjustesIntervalo),
            interval_desc,
            interval_str.as_str(),
            if s.auto_check { p.text } else { p.secondary },
            !s.auto_check,
        ),
        (
            2,
            SettingSelect::AutoSave,
            t(T::AjustesAutoSave),
            t(T::AjustesDescAutoSave),
            if s.auto_save {
                t(T::AjustesAutoSaveOn)
            } else {
                t(T::AjustesAutoSaveOff)
            },
            p.text,
            false,
        ),
        (
            3,
            SettingSelect::Concurrency,
            t(T::AjustesConcurrencia),
            t(T::AjustesDescConcurrencia),
            conc_str.as_str(),
            p.text,
            false,
        ),
    ];
    for (row, sel, label, desc, val, val_color, dimmed) in sync_rows {
        let (rx, ry, rw, _) = settings_sync_row_rect(row, canvas_w);
        let (bx, by, bw, bh) = sel.box_rect(s.use_periods, canvas_w);
        let lbl_col = if dimmed { p.secondary } else { p.text };
        text(
            dc,
            &f_bold,
            label,
            lbl_col,
            (e(rx + 16), sy(ry + 9), e(rw - 200), e(18)),
            Align::Left,
        );
        text(
            dc,
            &f_xs,
            desc,
            p.secondary,
            (e(rx + 16), sy(ry + 28), e(rw - 200), e(15)),
            Align::Left,
        );
        text(
            dc,
            &f_norm,
            val,
            val_color,
            (e(bx + 10), sy(by), e(bw - 34), e(bh)),
            Align::Left,
        );
    }

    for (is_periods, label, sub) in [
        (false, t(T::AjustesTodo), t(T::AjustesTodoSub)),
        (true, t(T::AjustesPeriodos), t(T::AjustesPeriodosSub)),
    ] {
        let (px, py, pw, _) = settings_scope_pill_rect(is_periods, canvas_w);
        let active = s.use_periods == is_periods;
        let title_col = if active { p.accent } else { p.text };
        text(
            dc,
            &f_bold,
            label,
            title_col,
            (e(px + 32), sy(py + 7), e(pw - 40), e(18)),
            Align::Left,
        );
        text(
            dc,
            &f_xs,
            sub,
            p.secondary,
            (e(px + 32), sy(py + 26), e(pw - 40), e(16)),
            Align::Left,
        );
    }
    if s.use_periods {
        let (ix, iy, iw, ih) = settings_periods_input_rect(canvas_w);
        if s.periods_input.is_empty() && !s.periods_focused {
            text(
                dc,
                &f_sm,
                t(T::AjustesPeriodosPlaceholder),
                p.secondary,
                (e(ix + 8), sy(iy), e(iw - 16), e(ih)),
                Align::Left,
            );
        } else {
            let shown = if s.periods_focused {
                format!("{}|", s.periods_input)
            } else {
                s.periods_input.clone()
            };
            text(
                dc,
                &f_mono,
                &shown,
                p.text,
                (e(ix + 8), sy(iy), e(iw - 16), e(ih)),
                Align::Left,
            );
        }
        let (val_msg, val_col) = if s.periods_input.trim().is_empty() {
            (t(T::AjustesPeriodosPlaceholder).to_string(), p.secondary)
        } else {
            match crate::criteria::parse_periods(&s.periods_input) {
                Ok(set) => (
                    crate::i18n::tf(T::AjustesPeriodosOk, &[("n", &set.len())]),
                    p.green,
                ),
                Err(err) => (err, p.red),
            }
        };
        text(
            dc,
            &f_sm,
            &val_msg,
            val_col,
            (e(ix), sy(iy + 30), e(iw), e(16)),
            Align::Left,
        );
        if !has_avail {
            let (cx, cy, cw, ch) = settings_check_now_rect(false, canvas_w);
            wrapped_text(
                dc,
                &f_sm,
                t(T::AjustesPeriodosSinCheck),
                p.secondary,
                (e(ix), sy(SET_SCOPE_Y + 118), e(iw - cw - 12), e(34)),
            );
            text(
                dc,
                &f_bold,
                t(T::AjustesBotComprobar),
                p.accent_text,
                (e(cx), sy(cy), e(cw), e(ch)),
                Align::Center,
            );
            let quick = [
                T::AjustesRapidoEsteAnio,
                T::AjustesRapidoAnioAnt,
                T::AjustesRapido3Meses,
                T::AjustesRapidoLimpiar,
            ];
            for (i, key) in quick.iter().enumerate() {
                let (qx, qy, qw, qh) = settings_period_quick_rect(i, canvas_w);
                text(
                    dc,
                    &f_sm,
                    t(*key),
                    p.text,
                    (e(qx), sy(qy), e(qw), e(qh)),
                    Align::Center,
                );
            }
        } else {
            let (cx, cy, cw, ch) = settings_check_now_rect(true, canvas_w);
            text(
                dc,
                &f_sm,
                t(T::AjustesBotComprobar),
                p.text,
                (e(cx), sy(cy), e(cw), e(ch)),
                Align::Center,
            );
            if let Some(ey) = s.expanded_year {
                let (bx, by, bw, bh) = settings_back_years_rect(canvas_w);
                text(
                    dc,
                    &f_sm,
                    t(T::AsTodosAnios),
                    p.text,
                    (e(bx), sy(by), e(bw), e(bh)),
                    Align::Center,
                );
                let title = crate::i18n::tf(T::AjustesPeriodosMesesDe, &[("y", &ey)]);
                text(
                    dc,
                    &f_sm,
                    &title,
                    p.secondary,
                    (e(bx + bw + 8), sy(by), e(iw - bw - cw - 16), e(bh)),
                    Align::Left,
                );
                const EN_M: [&str; 12] = [
                    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov",
                    "Dec",
                ];
                const ES_M: [&str; 12] = [
                    "Ene", "Feb", "Mar", "Abr", "May", "Jun", "Jul", "Ago", "Sep", "Oct", "Nov",
                    "Dic",
                ];
                const PT_M: [&str; 12] = [
                    "Jan", "Fev", "Mar", "Abr", "Mai", "Jun", "Jul", "Ago", "Set", "Out", "Nov",
                    "Dez",
                ];
                let names = match crate::i18n::idioma() {
                    crate::i18n::Idioma::Es => &ES_M,
                    crate::i18n::Idioma::Pt => &PT_M,
                    crate::i18n::Idioma::En => &EN_M,
                };
                for (idx, (m, total, _)) in
                    s.available_months_in(ey).into_iter().take(12).enumerate()
                {
                    let (mx, my, mw, mh) = settings_month_chip_rect(idx, canvas_w);
                    let chosen = parsed_sel.contains(&(ey, m));
                    let color = if chosen { p.accent_text } else { p.text };
                    let label = format!("{} ({})", names[(m - 1) as usize], crate::i18n::miles(total));
                    text(
                        dc,
                        &f_sm,
                        &label,
                        color,
                        (e(mx + 2), sy(my), e(mw - 4), e(mh)),
                        Align::Center,
                    );
                }
            } else {
                text(
                    dc,
                    &f_sm,
                    t(T::AjustesPeriodosDisponibles),
                    p.secondary,
                    (e(ix), sy(SET_SCOPE_Y + 116), e(iw - cw - 8), e(20)),
                    Align::Left,
                );
                for (idx, &(yr, total, _)) in avail_years.iter().enumerate() {
                    let (yx, yy, yw, yh) = settings_year_chip_rect(idx, canvas_w);
                    let avail_m = s.available_months_in(yr);
                    let sel_m = if avail_m.is_empty() {
                        (1..=12)
                            .filter(|m| parsed_sel.contains(&(yr, *m)))
                            .count()
                    } else {
                        avail_m
                            .iter()
                            .filter(|(m, _, _)| parsed_sel.contains(&(yr, *m)))
                            .count()
                    };
                    let all_sel = if avail_m.is_empty() {
                        sel_m == 12
                    } else {
                        sel_m == avail_m.len()
                    };
                    let color = if all_sel { p.accent_text } else { p.text };
                    let label = if sel_m > 0 && !all_sel {
                        let count = if avail_m.is_empty() { 12 } else { avail_m.len() };
                        format!("{yr} ({sel_m}/{count})")
                    } else {
                        format!("{yr} ({})", crate::i18n::miles(total))
                    };
                    text(
                        dc,
                        &f_sm,
                        &label,
                        color,
                        (e(yx + 4), sy(yy), e(yw - 24), e(yh)),
                        Align::Center,
                    );
                    text(
                        dc,
                        &f_bold,
                        "›",
                        color,
                        (e(yx + yw - 20), sy(yy), e(20), e(yh)),
                        Align::Center,
                    );
                }
            }
        }
    }

    let media_label = match s.media_filter {
        crate::config::MediaFilter::All => t(T::AjustesMediaTodos),
        crate::config::MediaFilter::PhotosOnly => t(T::AjustesMediaFotos),
        crate::config::MediaFilter::VideosOnly => t(T::AjustesMediaVideos),
        crate::config::MediaFilter::SkipLiveMov => t(T::AjustesMediaSinLive),
    };
    let reserve_str = if s.min_free_gb == 0 {
        t(T::AjustesNo).to_string()
    } else {
        format!("{} GB", s.min_free_gb)
    };
    let quiet_str = s
        .quiet_hours
        .as_deref()
        .filter(|q| !q.is_empty())
        .unwrap_or_else(|| t(T::AjustesNo));
    let verify_str = if s.verify_interval_days == 0 {
        t(T::AjustesNo).to_string()
    } else {
        format!("{} d", s.verify_interval_days)
    };
    let alert_str = if s.free_alert_gb == 0 {
        t(T::AjustesNo).to_string()
    } else {
        format!("> {} GB", s.free_alert_gb)
    };
    let storage_rows = [
        (
            0,
            SettingSelect::MediaFilter,
            t(T::AjustesFiltroMedia),
            t(T::AjustesDescFiltroMedia),
            media_label,
            p.text,
        ),
        (
            1,
            SettingSelect::MinFreeGb,
            t(T::AjustesReservaDisco),
            t(T::AjustesDescReservaDisco),
            reserve_str.as_str(),
            if s.min_free_gb > 0 {
                p.text
            } else {
                p.secondary
            },
        ),
        (
            2,
            SettingSelect::QuietHours,
            t(T::AjustesHorasSilencio),
            t(T::AjustesDescHorasSilencio),
            quiet_str,
            if s.quiet_hours.is_some() {
                p.text
            } else {
                p.secondary
            },
        ),
        (
            3,
            SettingSelect::VerifyDays,
            t(T::AjustesVerifPeriodica),
            t(T::AjustesDescVerifPeriodica),
            verify_str.as_str(),
            if s.verify_interval_days > 0 {
                p.text
            } else {
                p.secondary
            },
        ),
        (
            4,
            SettingSelect::FreeAlertGb,
            t(T::AjustesAlertaLiberar),
            t(T::AjustesDescAlertaLiberar),
            alert_str.as_str(),
            if s.free_alert_gb > 0 {
                p.text
            } else {
                p.secondary
            },
        ),
    ];
    for (row, sel, label, desc, val, val_color) in storage_rows {
        let (rx, ry, rw, _) = settings_storage_row_rect(row, s.use_periods, canvas_w);
        let (bx, by, bw, bh) = sel.box_rect(s.use_periods, canvas_w);
        text(
            dc,
            &f_bold,
            label,
            p.text,
            (e(rx + 16), sy(ry + 9), e(rw - 200), e(18)),
            Align::Left,
        );
        text(
            dc,
            &f_xs,
            desc,
            p.secondary,
            (e(rx + 16), sy(ry + 28), e(rw - 200), e(15)),
            Align::Left,
        );
        text(
            dc,
            &f_norm,
            val,
            val_color,
            (e(bx + 10), sy(by), e(bw - 34), e(bh)),
            Align::Left,
        );
    }

    let notif_label = match s.notify_mode {
        crate::config::NotifyMode::All => t(T::AjustesNotifTodas),
        crate::config::NotifyMode::ErrorsOnly => t(T::AjustesNotifErrores),
        crate::config::NotifyMode::Off => t(T::AjustesNotifNo),
    };
    let domain_label = match s.domain {
        crate::config::Domain::Com => "icloud.com",
        crate::config::Domain::Cn => "icloud.com.cn",
    };
    let lang_label = match s.language.as_deref() {
        Some("en") => "English",
        Some("es") => "Español",
        Some("pt") => "Português",
        _ => t(T::AjustesIdiomaAuto),
    };
    for (row, sel, label, desc, val) in [
        (
            0,
            SettingSelect::NotifyMode,
            t(T::AjustesNotificaciones),
            t(T::AjustesDescNotif),
            notif_label,
        ),
        (
            1,
            SettingSelect::Domain,
            t(T::AjustesServidor),
            t(T::AjustesDescServidor),
            domain_label,
        ),
        (
            2,
            SettingSelect::Language,
            t(T::AjustesIdioma),
            t(T::AjustesDescIdioma),
            lang_label,
        ),
    ] {
        let (rx, ry, rw, _) = settings_app_row_rect(row, s.use_periods, canvas_w);
        let (bx, by, bw, bh) = sel.box_rect(s.use_periods, canvas_w);
        text(
            dc,
            &f_bold,
            label,
            p.text,
            (e(rx + 16), sy(ry + 9), e(rw - 200), e(18)),
            Align::Left,
        );
        text(
            dc,
            &f_xs,
            desc,
            p.secondary,
            (e(rx + 16), sy(ry + 28), e(rw - 200), e(15)),
            Align::Left,
        );
        text(
            dc,
            &f_norm,
            val,
            p.text,
            (e(bx + 10), sy(by), e(bw - 34), e(bh)),
            Align::Left,
        );
    }
    for (row, label, desc, on) in [
        (
            3,
            t(T::AjustesInicioWin),
            t(T::AjustesDescInicioWin),
            s.autostart,
        ),
        (
            4,
            t(T::AjustesActAuto),
            t(T::AjustesDescActAuto),
            s.auto_update,
        ),
    ] {
        let (rx, ry, rw, rh) = settings_app_row_rect(row, s.use_periods, canvas_w);
        text(
            dc,
            &f_bold,
            label,
            p.text,
            (e(rx + 16), sy(ry + 9), e(rw - 164), e(18)),
            Align::Left,
        );
        text(
            dc,
            &f_xs,
            desc,
            p.secondary,
            (e(rx + 16), sy(ry + 28), e(rw - 164), e(15)),
            Align::Left,
        );
        let st_lbl = if on { t(T::AjustesSi) } else { t(T::AjustesNo) };
        let st_col = p.secondary;
        text(
            dc,
            &f_sm,
            st_lbl,
            st_col,
            (e(rx + rw - 146), sy(ry), e(88), e(rh)),
            Align::Right,
        );
    }

    // Scrollbar indicator when Settings overflows vertically.
    if max_sc > 0 {
        let track = (
            ox + cw - P + 2,
            TAB_BAR_H + 8,
            12,
            (footer_y - TAB_BAR_H - 16).max(24),
        );
        let view_h = (footer_y - TAB_BAR_H) as f32;
        let total_h = (settings_content_bottom(s.use_periods) - TAB_BAR_H) as f32;
        paint_scrollbar(
            l,
            p,
            scale,
            track,
            view_h / total_h,
            sc as f32 / max_sc as f32,
            hover == Some(Hit::Scrollbar),
        );
    }

    // Footer last, over the scrolled content (the header is painted after us).
    let mut pen = Pen::new(l, dark, scale);
    pen.footer_bar(true);
    let save = t(if s.saved_flash { T::BotAjustesGuardados } else { T::BotGuardarAjustes });
    pen.button(settings_footer_rect(0, canvas_w, canvas_h), save, Look::Primary, hover == Some(Hit::SettingsSave));
    let r @ (bx, by, bw, bh) = settings_footer_rect(1, canvas_w, canvas_h);
    pen.button(r, t(T::BotRestablecer), Look::Plain, hover == Some(Hit::SettingsReset));
    if s.dirty && !s.saved_flash {
        let x = bx + bw + 16;
        pen.fill((x, by + bh / 2 - 4, 8, 8), 4, p.orange, 1.0);
        pen.text(12, true, t(T::AjustesSinGuardar), p.orange, (x + 15, by, ox + cw - P - x - 15, bh), Align::Left);
    }

    if let Some(sel) = s.open_dropdown {
        let opts = sel.options();
        let sel_idx = sel.selected_index(s);
        let hov_idx = match hover {
            Some(Hit::SetDropdownOption(h_sel, i)) if h_sel == sel => Some(i),
            _ => None,
        };
        paint_dropdown_popup(
            l,
            p,
            dark,
            scale,
            settings_dropdown_menu_rect(sel, s, canvas_w, canvas_h),
            &opts,
            sel_idx,
            hov_idx,
        );
    }
}

fn paint_help_body(l: &mut Canvas, dark: bool, scale: f32, hover: Option<Hit>) {
    let mut pen = Pen::new(l, dark, scale);
    let p = pen.p;
    let (cw, ch) = pen.size();
    let (ox, pane_w) = desktop_bounds(cw);
    let (x, w) = (ox + P, pane_w - 2 * P);
    pen.background();
    let (_, first_y, ..) = help_step_row_rect(0, cw);
    pen.section(t(T::AyudaComoTitulo), x, first_y - 2, w);
    pen.card((x, first_y - 2, w, HELP_TABS.len() as i32 * HELP_ROW_H + 4), false);
    for (i, &(tab, action)) in HELP_TABS.iter().enumerate() {
        let (rx, ry, rw, rh) = help_step_row_rect(i, cw);
        let hot = hover == Some(Hit::HelpJumpTab(tab));
        if hot {
            pen.fill((rx + 4, ry + 2, rw - 8, rh - 4), 12, p.btn_hover, 1.0);
        } else if i > 0 {
            pen.line(rx + 62, ry, rw - 78);
        }
        let glyph = match tab {
            Tab::Accounts => "\u{E77B}",
            Tab::Backup => "\u{E753}",
            Tab::Settings => "\u{E713}",
            _ => "\u{E74D}",
        };
        pen.badge((rx + 14, ry + (rh - 34) / 2), 34, glyph, p.accent);
        // Centered in the row, whether the explanation takes one line or two.
        let ty = ry + if pen.width(12, false, t(action)) <= rw - 110 { 14 } else { 7 };
        pen.text(13, true, tab.label(), p.text, (rx + 62, ty, rw - 110, 19), Align::Left);
        pen.wrapped(12, t(action), p.secondary, (rx + 62, ty + 20, rw - 110, 34));
        pen.icon(10, CHEVRON, if hot { p.accent } else { p.secondary }, (rx + rw - 30, ry, 14, rh));
    }
    let y = first_y + HELP_TABS.len() as i32 * HELP_ROW_H + 16;
    pen.icon(13, "\u{E946}", p.accent, (x + 2, y, 16, 18));
    pen.wrapped(12, t(T::AyudaAdp), p.secondary, (x + 26, y, w - 30, 34));

    pen.footer_bar(false);
    pen.button(help_footer_rect(cw, ch), t(T::BotCarpeta), Look::Primary, hover == Some(Hit::HelpOpenFolder));
}

fn log_line_color(line: &str, p: &Palette) -> Rgb {
    let upper = line.to_ascii_uppercase();
    if upper.contains("ERROR")
        || upper.contains("CORRUPT")
        || upper.contains("EXCEPTION")
        || upper.contains("TRACEBACK")
        || upper.contains("FAIL ")
        || upper.contains("FAILED")
    {
        p.red
    } else if upper.contains("WARN")
        || upper.contains("RETRY")
        || upper.contains("503")
        || upper.contains("429")
    {
        p.orange
    } else if upper.contains(" OK ") {
        p.secondary
    } else {
        p.text
    }
}

fn paint_logs_body(l: &mut Canvas, logs: &LogsView, dark: bool, scale: f32, hover: Option<Hit>) {
    let mut pen = Pen::new(l, dark, scale);
    let p = pen.p;
    let (cw, ch) = pen.size();
    let (ox, pane_w) = desktop_bounds(cw);
    let (x, w) = (ox + P, pane_w - 2 * P);
    pen.background();

    // Segmented source selector.
    let (rx, ry, ..) = logs_source_rect(LogSource::Metrics, cw);
    let (lx, _, lw, lh) = logs_source_rect(LogSource::Summary, cw);
    pen.frame((rx - 3, ry - 3, lx + lw - rx + 6, lh + 6), (lh + 6) / 2, p.card_border, p.card);
    for (src, label) in [
        (LogSource::Metrics, T::MetricsLabel),
        (LogSource::App, T::LogsFuenteApp),
        (LogSource::Bridge, T::LogsFuentePuente),
        (LogSource::Summary, T::SummaryLabel),
    ] {
        let r = logs_source_rect(src, cw);
        let active = logs.source == src;
        if active {
            pen.fill(r, r.3 / 2, p.accent_btn, 1.0);
        } else if hover == Some(Hit::LogsSource(src)) {
            pen.fill(r, r.3 / 2, p.btn_hover, 1.0);
        }
        pen.text(12, active, t(label), if active { p.accent_text } else { p.text }, r, Align::Center);
    }
    let total = logs.lines.len();
    let count = crate::i18n::tf(T::LogsLineas, &[("n", &total)]);
    pen.text(12, false, &count, p.secondary, (x + w - 100, ry, 100, lh), Align::Right);
    let path = match logs.source {
        LogSource::Metrics | LogSource::Summary => "",
        _ => logs.path.as_deref().unwrap_or_else(|| t(T::LogsSinArchivo)),
    };
    pen.text(12, false, path, p.secondary, (x + 2, LOGS_CARD_TOP - 27, w - 4, 18), Align::Left);

    // Lines.
    let card_h = (ch - FOOTER_HEIGHT - 12 - LOGS_CARD_TOP).max(40);
    pen.card((x, LOGS_CARD_TOP, w, card_h), false);
    let visible = logs_visible_lines(ch);
    let max_scroll = total.saturating_sub(visible);
    let scroll = logs.scroll.min(max_scroll);
    if total > visible {
        let track = (ox + pane_w - P - 14, LOGS_CARD_TOP + 8, 12, (card_h - 16).max(24));
        let pos = 1.0 - scroll as f32 / max_scroll as f32;
        paint_scrollbar(pen.l, p, scale, track, visible as f32 / total as f32, pos, hover == Some(Hit::Scrollbar));
    }
    if total == 0 {
        pen.text(13, false, t(T::LogsVacio), p.secondary, (x + 16, LOGS_CARD_TOP + 12, w - 32, 24), Align::Left);
    }
    let end = total - scroll;
    let mono = Font::family(12.0 * scale, false, "Consolas");
    for (row, line) in logs.lines[end.saturating_sub(visible)..end].iter().enumerate() {
        let r = pen.px((x + 14, LOGS_CARD_TOP + 10 + row as i32 * LOGS_LINE_H, w - 34, LOGS_LINE_H));
        text(pen.l.dc, &mono, line, log_line_color(line, p), r, Align::Left);
    }

    pen.footer_bar(false);
    let empty = logs.lines.is_empty();
    let done = |flag: bool| if flag { Look::Accent } else { Look::Plain };
    for (i, (hit, label, look)) in [
        (Hit::LogsRefresh, T::BotActualizar, Look::Primary),
        (Hit::LogsCopy, if logs.copied { T::BotLogsCopiados } else { T::BotCopiarLogs }, if empty { Look::Muted } else { done(logs.copied) }),
        (Hit::LogsExportZip, if logs.exported { T::BotDiagExportado } else { T::BotExportarDiag }, done(logs.exported)),
        (Hit::LogsOpenFolder, T::AsAbrirCarpetas, Look::Plain),
        (Hit::LogsClear, T::BotLimpiarLogs, if empty { Look::Muted } else { Look::Danger }),
    ]
    .into_iter()
    .enumerate()
    {
        pen.button(logs_footer_rect(i as i32, cw, ch), t(label), look, hover == Some(hit));
    }
}

/// Backup tab: status and library gauge, four figures, destination, and the release in progress
/// (or, if there is none and it fits, the photos-by-year chart).
#[allow(clippy::too_many_arguments)]
fn paint_dashboard(
    l: &mut Canvas,
    v: &View,
    dark: bool,
    scale: f32,
    hover: Option<Hit>,
    pulse: f32,
    accounts: &AccountsView,
    free: &FreeSpaceView,
    settings: &SettingsView,
) {
    use crate::i18n::{miles, tf};
    let mut pen = Pen::new(l, dark, scale);
    let p = pen.p;
    let (cw, ch) = pen.size();
    let disp = footer(v);
    pen.background();

    // Status. While working: percentage and bar of the round. At rest: how many files are safe.
    let r @ (x, y, w, h) = backup_status_rect(cw);
    pen.hero(r, match v.indicator {
        Indicator::Live | Indicator::UpToDate => Hero::Good,
        Indicator::Waiting | Indicator::Paused => Hero::Paused,
        Indicator::SignIn | Indicator::Attention => Hero::Attention,
        Indicator::Error => Hero::Error,
    });
    let (ix, iw) = (x + 22, w - 44);
    pen.text_fit([20, 16], &v.title, WHITE, (ix, y + 16, iw, 28), Align::Left);
    let size = if pen.width(13, false, &v.line) <= iw { 13 } else { 12 };
    pen.text(size, false, &v.line, HERO_SOFT, (ix, y + 45, iw, 20), Align::Left);
    let working = v.fraction != Some(v.library);
    let figure = match v.fraction {
        Some(f) if working => format!("{}%", (f * 100.0).floor() as u32),
        Some(_) if v.verified > 0 => miles(v.verified),
        _ => String::new(),
    };
    let fw = pen.width(34, true, &figure) + 12;
    pen.text(34, true, &figure, WHITE, (ix, y + 72, fw, 42), Align::Left);
    if working {
        pen.hero_bar((ix, y + 120, iw, 8), v.fraction, pulse);
        pen.text(12, false, &v.now, HERO_SOFT, (ix, y + h - 27, iw, 18), Align::Left);
    } else {
        if v.verified > 0 {
            pen.text(13, false, t(T::DashProtegidos), HERO_SOFT, (ix + fw, y + 87, iw - fw, 20), Align::Left);
        }
        pen.text(13, false, &v.now, HERO_SOFT, (ix, y + h - 34, iw, 20), Align::Left);
    }

    // Library: how much of it is already on this PC.
    let r @ (x, y, w, h) = backup_gauge_rect(cw);
    pen.card(r, false);
    pen.text(13, true, t(T::DashBiblioteca), p.text, (x + 16, y + 11, w - 32, 20), Align::Left);
    let radius = 58;
    let (gx, gy, gr, _) = pen.px((x + w / 2, y + 98, radius, 0));
    pen.l.gauge((gx, gy), gr, 15.0 * scale, v.library as f32, p.track, p.accent);
    let pct = format!("{}%", (v.library * 100.0).floor() as u32);
    pen.text(22, true, &pct, p.text, (x + w / 2 - 44, y + 71, 88, 28), Align::Center);
    let detail = v.total_line.split_once(": ").map_or(v.total_line.as_str(), |(_, d)| d);
    let (files, size) = detail.split_once(" · ").unwrap_or((detail, ""));
    pen.text(12, false, files, p.text, (x + 8, y + h - 45, w - 16, 17), Align::Center);
    pen.text(12, false, size, p.secondary, (x + 8, y + h - 28, w - 16, 17), Align::Center);

    // Figures. The speed may carry a note in parentheses ("41.8 MB/s (last round)"): shown smaller.
    let (speed, note) = match v.speed.split_once(" (") {
        Some((a, b)) => (a, b.trim_end_matches(')')),
        None => (v.speed.as_str(), ""),
    };
    let free_value = crate::tray::panel::bytes_dec(free.all_bytes);
    let free_note = tf(T::LibItems, &[("n", &miles(free.all_items))]);
    let errors_color = if v.errors == "0" { p.text } else { p.red };
    for (i, (label, value, note, c)) in [
        (v.speed_label, speed, note, p.text),
        (t(T::DashKpiListado), v.listing.as_str(), "", p.text),
        (t(T::FilaErrores), v.errors.as_str(), "", errors_color),
        (t(T::DashKpiLiberar), free_value.as_str(), free_note.as_str(), if free.all_bytes > 0 { p.accent } else { p.secondary }),
    ]
    .into_iter()
    .enumerate()
    {
        let r @ (x, y, w, _) = backup_kpi_rect(i as i32, cw);
        let clickable = i as i32 == KPI_FREE;
        let hot = clickable && hover == Some(Hit::BackupFreeKpi);
        pen.card(r, hot);
        pen.text(12, false, label, p.secondary, (x + 16, y + 12, w - if clickable { 48 } else { 24 }, 18), Align::Left);
        pen.text_fit([20, 14], value, c, (x + 16, y + 33, w - 24, 27), Align::Left);
        pen.text(11, false, note, p.secondary, (x + 16, y + 62, w - 24, 16), Align::Left);
        if clickable {
            let b = (x + w - 34, y + 9, 24, 24);
            pen.fill(b, 12, p.accent_btn, if hot { 1.0 } else if dark { 0.35 } else { 0.10 });
            pen.icon(9, CHEVRON, if hot { WHITE } else { p.accent }, b);
        }
    }

    if let Some(r @ (x, y, w, h)) = backup_dest_card_rect(disp, cw, ch) {
        pen.card(r, hover == Some(Hit::BackupDestChip));
        pen.badge((x + 14, y + 11), 34, "\u{E8B7}", p.accent);
        let dest = accounts.base_dest.as_deref().unwrap_or_else(|| t(T::CuentasSinDestino));
        pen.text(12, false, t(T::CopiaCarpeta), p.secondary, (x + 60, y + 9, w - 170, 18), Align::Left);
        pen.text(13, true, dest, p.text, (x + 60, y + 27, w - 170, 20), Align::Left);
        pen.text(12, true, t(T::CopiaAbrir), p.accent, (x + w - 106, y, 90, h), Align::Right);
    }
    if let (Some(lv), Some(r)) = (&v.release, backup_release_card_rect(disp, cw, ch)) {
        paint_release_card(&mut pen, r, lv, pulse, hover == Some(Hit::BackupReleaseCard), 0);
    }
    if let Some(r) = backup_chart_rect(disp, cw, ch) {
        paint_year_chart(&mut pen, r, settings);
    }

    pen.footer_bar(false);
    for b in disp.buttons() {
        let (label, look) = match b {
            Button::Pause => (v.primary.text(), Look::Primary),
            Button::Release => (t(T::BotLiberar), Look::Plain),
            Button::Folder => (t(T::BotCarpeta), Look::Plain),
        };
        pen.button(desktop_button_rect_in(b, disp, cw, ch), label, look, hover == Some(Hit::BackupButton(b)));
    }
}

/// Everything the year chart depends on: area, theme, scale, language (its title), and data.
type ChartKey = (Area, bool, u32, &'static str, Vec<(i32, u64, u64)>);

thread_local! {
    /// Last year chart painted: it stays the same while the rest of the tab is animated.
    static CHART: std::cell::RefCell<Option<(ChartKey, Vec<u8>)>> = const { std::cell::RefCell::new(None) };
}

/// Items per capture year: solid = saved on this PC, striped = only in iCloud.
fn paint_year_chart(pen: &mut Pen, r: Area, settings: &SettingsView) {
    let mut years = settings.available_years();
    years.retain(|&(_, total, _)| total > 0);
    years.sort_unstable();
    let (x, y, w, h) = pen.px(r);
    let area = (x.floor() as i32, y.floor() as i32, (x + w).ceil() as i32, (y + h).ceil() as i32);
    let key = (r, pen.dark, pen.s.to_bits(), t(T::DashChartTit), years);
    CHART.with_borrow_mut(|chart| match chart {
        Some((k, saved)) if *k == key => pen.l.copy_area(area, saved, false),
        _ => {
            draw_year_chart(pen, r, &key.4);
            let mut saved = Vec::new();
            pen.l.copy_area(area, &mut saved, true);
            *chart = Some((key, saved));
        }
    });
}

fn draw_year_chart(pen: &mut Pen, r: Area, years: &[(i32, u64, u64)]) {
    let Some(max) = years.iter().map(|y| y.1).max() else { return };
    let p = pen.p;
    let (x, y, w, h) = r;
    pen.card(r, false);
    pen.text(13, true, t(T::DashChartTit), p.text, (x + 18, y + 12, w / 2, 20), Align::Left);
    let mut lx = x + w - 18;
    for (key, solid) in [(T::DashChartFaltan, false), (T::DashChartSalvos, true)] {
        let tw = pen.width(11, false, t(key)) + 2;
        lx -= tw;
        pen.text(11, false, t(key), p.secondary, (lx, y + 13, tw, 18), Align::Left);
        lx -= 17;
        let mark = (lx, y + 17, 11, 11);
        if solid {
            pen.fill(mark, 6, p.accent_btn, 1.0);
        } else {
            let area = pen.px(mark);
            pen.l.hatch(area, 6.0 * pen.s, p.gray, pen.s * 0.8);
        }
        lx -= 16;
    }
    let (top, base) = (y + 58, y + h - 32);
    let slot = (w - 36) / years.len() as i32;
    let bw = (slot - 12).clamp(14, 56);
    for (i, &(year, total, pending)) in years.iter().enumerate() {
        let sx = x + 18 + i as i32 * slot;
        let height = |n: u64| ((base - top) as f64 * n as f64 / max as f64).round() as i32;
        let full = height(total).max(8);
        let bx = sx + (slot - bw) / 2;
        let radius = (bw / 2).min(14);
        let saved = total.saturating_sub(pending);
        let sh = match saved {
            0 => 0,
            _ if pending == 0 => full,
            _ => height(saved).clamp(6, full),
        };
        if pending > 0 {
            // Only what the solid part leaves visible, plus its rounded corners.
            let part = (bx, base - full, bw, if sh > 0 { (full - sh + radius * 2).min(full) } else { full });
            pen.fill(part, radius, p.track, 0.6);
            let area = pen.px(part);
            pen.l.hatch(area, radius as f32 * pen.s, p.gray, pen.s);
        }
        if sh > 0 {
            pen.fill((bx, base - sh, bw, sh), radius, p.accent_btn, 1.0);
        }
        pen.text(11, true, &crate::i18n::miles(total), p.text, (sx, base - full - 18, slot, 16), Align::Center);
        pen.text(11, false, &year.to_string(), p.secondary, (sx, base + 7, slot, 16), Align::Center);
    }
}

fn paint_compact_panel(
    l: &mut Canvas,
    v: &View,
    dark: bool,
    scale: f32,
    hover: Option<Hit>,
    pulse: f32,
) {
    let p = if dark { &DARK } else { &LIGHT };
    let e = |x: i32| x as f32 * scale;
    let (w, h) = (l.width as f32, l.height as f32);
    let canvas_w = (w / scale).round() as i32;
    let canvas_h = (h / scale).round() as i32;
    let disp = footer(v);
    let min_h = disp.height;
    let eff_h = canvas_h.max(min_h);
    let footer_y = eff_h - FOOTER_HEIGHT;
    let (ox, cw) = content_bounds(canvas_w);
    let btn_hover = match hover {
        Some(Hit::BackupButton(b)) => Some(b),
        _ => None,
    };
    let release_card_hover = hover == Some(Hit::BackupReleaseCard);

    // Background, footer, and its separator line.
    l.box_fill(0.0, 0.0, w, h, 0.0, p.bg, 1.0);
    l.box_fill(0.0, e(footer_y), w, h - e(footer_y), 0.0, p.footer, 1.0);
    l.box_fill(
        0.0,
        e(footer_y),
        w,
        scale.round().max(1.0),
        0.0,
        p.line,
        1.0,
    );

    let left_x = e(ox + P);
    let right_x = e(ox + cw - P);
    let usable_w = e(cw - 2 * P);
    let ind_color = match v.indicator {
        Indicator::Live => p.green,
        Indicator::UpToDate | Indicator::Waiting => p.gray,
        Indicator::Paused | Indicator::SignIn | Indicator::Attention => p.orange,
        Indicator::Error => p.red,
    };
    let f_title = Font::new(e(19), true);
    let f_name = Font::new(e(14), true);
    let f_btn = Font::new(e(13), true);
    let f_norm = Font::new(e(13), false);
    let f_sm = Font::new(e(12), false);
    let f_sm_b = Font::new(e(12), true);

    let release_color = v.release.as_ref().map(|lv| match lv.tone {
        ReleaseTone::Active => p.amber,
        ReleaseTone::Done => p.green,
        ReleaseTone::Problem => p.orange,
    });
    let pad = e(14);
    let pct_str = v
        .fraction
        .map(|fr| format!("{}%", (fr.clamp(0.0, 1.0) * 100.0).round() as u32));


    let extra_v = (eff_h - min_h).max(0);
    let oy = (extra_v / 3).min(72);
    let side = e(20).round() as i32;
    let glyph = cached_app_icon(side as u32);
    l.image(
        &glyph,
        side,
        left_x.round() as i32,
        e(oy + 18).round() as i32,
    );

    let label = v.indicator.text();
    let label_w = text_width(l.dc, &f_sm_b, label);
    let dot_x = right_x - label_w - e(14);
    let dot_y = e(oy + 26);
    if v.indicator.pulses() {
        let radius = e(4) + e(6) * pulse;
        l.box_fill(
            dot_x + e(4) - radius,
            dot_y - radius,
            radius * 2.0,
            radius * 2.0,
            radius,
            ind_color,
            0.35 * (1.0 - pulse),
        );
    }
    l.box_fill(dot_x, dot_y - e(4), e(8), e(8), e(4), ind_color, 1.0);

    let (bar_x, bar_y, bar_w, bar_h) = (left_x, e(oy + 92), usable_w, e(4));
    l.box_fill(bar_x, bar_y, bar_w, bar_h, bar_h / 2.0, p.track, 1.0);
    match v.fraction {
        Some(f) if f > 0.0 => l.box_fill(
            bar_x,
            bar_y,
            (bar_w * f as f32).max(bar_h),
            bar_h,
            bar_h / 2.0,
            p.accent,
            1.0,
        ),
        Some(_) => {}
        None => {
            let seg = bar_w * 0.3;
            let x = bar_x - seg + (bar_w + seg) * pulse;
            let (x0, x1) = (x.max(bar_x), (x + seg).min(bar_x + bar_w));
            if x1 > x0 {
                l.box_fill(x0, bar_y, x1 - x0, bar_h, bar_h / 2.0, p.accent, 1.0);
            }
        }
    }

    let card_y = e(oy + 154);
    let row_h = e(34);
    l.box_fill(
        left_x,
        card_y,
        usable_w,
        row_h * 4.0 + e(4),
        e(8),
        p.card_border,
        1.0,
    );
    l.box_fill(
        left_x + 1.0,
        card_y + 1.0,
        usable_w - 2.0,
        row_h * 4.0 + e(4) - 2.0,
        e(7),
        p.card,
        1.0,
    );
    for i in 1..4 {
        l.box_fill(
            left_x + e(12),
            card_y + e(2) + row_h * i as f32,
            usable_w - e(24),
            scale.round().max(1.0),
            0.0,
            p.line,
            0.8,
        );
    }

    let release_y = e(oy + RELEASE_Y);
    if let (Some(lv), Some(color)) = (&v.release, release_color) {
        let border = if release_card_hover {
            p.accent
        } else {
            p.card_border
        };
        let bg = if release_card_hover {
            p.btn_hover
        } else {
            p.card
        };
        l.box_fill(
            left_x,
            release_y,
            usable_w,
            e(RELEASE_HEIGHT),
            e(8),
            border,
            1.0,
        );
        l.box_fill(
            left_x + 1.0,
            release_y + 1.0,
            usable_w - 2.0,
            e(RELEASE_HEIGHT) - 2.0,
            e(7),
            bg,
            1.0,
        );
        let (bx, by, bw) = (left_x + pad, release_y + e(56), usable_w - 2.0 * pad);
        l.box_fill(bx, by, bw, e(4), e(2), p.track, 1.0);
        match lv.fraction {
            Some(f) if f > 0.0 => {
                l.box_fill(bx, by, (bw * f as f32).max(e(4)), e(4), e(2), color, 1.0)
            }
            Some(_) => {}
            None => {
                let seg = bw * 0.3;
                let x = bx - seg + (bw + seg) * pulse;
                let (x0, x1) = (x.max(bx), (x + seg).min(bx + bw));
                if x1 > x0 {
                    l.box_fill(x0, by, x1 - x0, e(4), e(2), color, 1.0);
                }
            }
        }
    }

    for b in disp.buttons() {
        let (bx, by, bw, bh) = button_rect_in(b, disp, canvas_w, eff_h);
        let (bg, border) = match b {
            Button::Pause => (
                if btn_hover == Some(b) {
                    p.accent_btn_hover
                } else {
                    p.accent_btn
                },
                p.accent_btn,
            ),
            Button::Release | Button::Folder => (
                if btn_hover == Some(b) {
                    p.btn_hover
                } else {
                    p.btn
                },
                p.btn_border,
            ),
        };
        l.box_fill(e(bx), e(by), e(bw), e(bh), e(5), border, 1.0);
        l.box_fill(
            e(bx) + 1.0,
            e(by) + 1.0,
            e(bw) - 2.0,
            e(bh) - 2.0,
            e(4),
            bg,
            1.0,
        );
    }

    let dc = l.dc;
    unsafe { gdi::GdiFlush() };
    text(
        dc,
        &f_name,
        "iCopy",
        p.text,
        (
            left_x + e(28),
            e(oy + 16),
            (usable_w - label_w - e(48)).max(e(80)),
            e(24),
        ),
        Align::Left,
    );
    text(
        dc,
        &f_sm_b,
        label,
        p.secondary,
        (right_x - label_w - e(2), e(oy + 14), label_w + e(2), e(24)),
        Align::Right,
    );

    let title_w = if pct_str.is_some() {
        usable_w - e(64)
    } else {
        usable_w
    };
    text(
        dc,
        &f_title,
        &v.title,
        p.text,
        (left_x, e(oy + 54), title_w, e(30)),
        Align::Left,
    );
    if let Some(pct) = &pct_str {
        let pct_color = if v.indicator.pulses() {
            p.accent
        } else {
            p.secondary
        };
        text(
            dc,
            &f_name,
            pct,
            pct_color,
            (left_x + usable_w - e(60), e(oy + 56), e(60), e(26)),
            Align::Right,
        );
    }
    text(
        dc,
        &f_sm,
        &v.line,
        p.text,
        (left_x, e(oy + 102), usable_w, e(18)),
        Align::Left,
    );
    text(
        dc,
        &f_sm,
        &v.total_line,
        p.secondary,
        (left_x, e(oy + 121), usable_w, e(18)),
        Align::Left,
    );

    let rows = [
        (t(T::FilaAhora), &v.now),
        (v.speed_label, &v.speed),
        (t(T::FilaListado), &v.listing),
        (t(T::FilaErrores), &v.errors),
    ];
    for (i, (name, val)) in rows.iter().enumerate() {
        let y = card_y + e(2) + row_h * i as f32;
        let x = left_x + e(12);
        let width = usable_w - e(24);
        text(
            dc,
            &f_norm,
            name,
            p.secondary,
            (x, y, width, row_h),
            Align::Left,
        );
        let name_w = text_width(dc, &f_norm, name) + e(16);
        text(
            dc,
            &f_norm,
            val,
            p.text,
            (x + name_w, y, width - name_w, row_h),
            Align::Right,
        );
    }
    if let (Some(lv), Some(color)) = (&v.release, release_color) {
        let (x, width) = (left_x + pad, usable_w - 2.0 * pad);
        text(
            dc,
            &f_name,
            &lv.title,
            p.text,
            (x, release_y + e(10), width, e(20)),
            Align::Left,
        );
        let r_pct = lv
            .fraction
            .map(|fr| format!("{}%", (fr.clamp(0.0, 1.0) * 100.0).round() as u32));
        let sub_w = if r_pct.is_some() {
            width - e(52)
        } else {
            width
        };
        text(
            dc,
            &f_sm,
            &lv.subtitle,
            color,
            (x, release_y + e(30), sub_w, e(18)),
            Align::Left,
        );
        if let Some(pct) = &r_pct {
            text(
                dc,
                &f_btn,
                pct,
                color,
                (x + width - e(48), release_y + e(29), e(48), e(18)),
                Align::Right,
            );
        }
        text(
            dc,
            &f_sm,
            &lv.line,
            p.text,
            (x, release_y + e(66), width, e(18)),
            Align::Left,
        );
        text(
            dc,
            &f_sm,
            &lv.line2,
            p.secondary,
            (x, release_y + e(84), width, e(18)),
            Align::Left,
        );
    }
    for b in disp.buttons() {
        let (bx, by, bw, bh) = button_rect_in(b, disp, canvas_w, eff_h);
        let (label, color) = match b {
            Button::Pause => (v.primary.text(), p.accent_text),
            Button::Release => (t(T::BotLiberar), p.text),
            Button::Folder => (t(T::BotCarpeta), p.text),
        };
        let font = if b == Button::Pause { &f_btn } else { &f_norm };
        text(
            dc,
            font,
            label,
            color,
            (e(bx), e(by), e(bw), e(bh)),
            Align::Center,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: Rgb) -> f64 {
        let lin = |v: u8| {
            let v = v as f64 / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
    }

    fn contrast(a: Rgb, b: Rgb) -> f64 {
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn primary_button_text_is_readable_in_both_themes() {
        for p in [&LIGHT, &DARK] {
            assert!(contrast(p.accent_text, p.accent_btn) >= 4.5);
            assert!(contrast(p.accent_text, p.accent_btn_hover) >= 4.5);
            assert!(contrast(p.text, p.btn) >= 4.5);
        }
    }

    #[test]
    fn release_phase_is_readable_on_card() {
        for p in [&LIGHT, &DARK] {
            assert!(
                contrast(p.amber, p.card) >= 4.5,
                "{:.2}",
                contrast(p.amber, p.card)
            );
        }
    }

    #[test]
    fn body_and_status_text_is_readable_in_both_themes() {
        for (name, p) in [("light", &LIGHT), ("dark", &DARK)] {
            for (role, c) in [
                ("text", p.text),
                ("secondary", p.secondary),
                ("accent", p.accent),
                ("green", p.green),
                ("orange", p.orange),
                ("red", p.red),
            ] {
                for (surface, bg) in [("card", p.card), ("bg", p.bg)] {
                    let ratio = contrast(c, bg);
                    assert!(ratio >= 4.5, "{name}: {role} on {surface} = {ratio:.2}");
                }
            }
        }
    }

    /// Every action of the window can be clicked, also at the minimum size.
    #[test]
    fn every_action_is_reachable_by_mouse() {
        use crate::registry::{DeleteSession, PeriodAvailability};
        use crate::tray::panel::{view, Measurements, ReleaseTone, ReleaseView};
        use crate::tray::state::{Phase, UiState};
        let release = ReleaseView {
            title: "Deleting".into(),
            subtitle: String::new(),
            line: "50 %".into(),
            line2: String::new(),
            fraction: Some(0.5),
            tone: ReleaseTone::Active,
        };
        let mut backup = view(&UiState::no_data(Phase::Idle), Measurements::default(), 0);
        backup.release = Some(release.clone());
        let free = FreeSpaceView {
            all_items: 10,
            all_bytes: 20_000_000_000,
            periods_spec: Some("2021".into()),
            has_deleted_csv: true,
            release_can_pause: true,
            active_release: Some(release),
            recent_deletions: vec![DeleteSession {
                session: "s1".into(),
                items: 1,
                bytes: 1,
                deleted_at: "2026-01-01T00:00:00Z".into(),
            }],
            ..Default::default()
        };
        let settings = SettingsView {
            use_periods: true,
            available_periods: vec![PeriodAvailability { year: 2021, month: 1, total: 1, pending: 0 }],
            ..Default::default()
        };
        let logs = LogsView::default();
        for (cw, ch) in [(760, 604), (DEFAULT_WIDTH, DEFAULT_HEIGHT), (1920, 1040)] {
            let mut seen: Vec<Hit> = Vec::new();
            for tab in Tab::ALL {
                let sessions: &[bool] = if tab == Tab::Accounts { &[true, false] } else { &[true] };
                for &signed_in in sessions {
                    for scroll in (0..=1500).step_by(300) {
                        let fr = FreeSpaceView { scroll, ..free.clone() };
                        let st = SettingsView { scroll, ..settings.clone() };
                        for y in (0..ch).step_by(9) {
                            for x in (0..cw).step_by(12) {
                                let hit = hit_at(
                                    x as f64, y as f64, tab, footer(&backup), 2, signed_in, &fr, &st, &logs, cw, ch,
                                );
                                if let Some(h) = hit.filter(|h| !seen.contains(h)) {
                                    seen.push(h);
                                }
                            }
                        }
                        if !matches!(tab, Tab::FreeSpace | Tab::Settings) {
                            break;
                        }
                    }
                }
            }
            let mut expected = vec![
                Hit::BackupReleaseCard, Hit::BackupFreeKpi, Hit::BackupAccountChip, Hit::BackupModeChip,
                Hit::BackupDestChip, Hit::AccountRow(0), Hit::AccountRow(1), Hit::AccountsSyncAll,
                Hit::AccountsOpenDest, Hit::AddAccount, Hit::SignInActive, Hit::LogoutActive, Hit::ChangeDest,
                Hit::FreeActivePause, Hit::FreeActiveOpen, Hit::FreeQuickOrder, Hit::FreeRestore(0),
                Hit::FreeOpenIcloud, Hit::FreeOpenWizard, Hit::FreeVerifyAll, Hit::FreeVerifyFolder,
                Hit::FreeResetAndVerify, Hit::FreeViewDeleted, Hit::SetAutoCheck, Hit::SetInterval,
                Hit::SetAutoSave, Hit::SetConcurrency, Hit::SetScopeAll, Hit::SetScopePeriods,
                Hit::SetPeriodsInput, Hit::SetCheckNow, Hit::SetToggleYear(2021), Hit::SetExpandYear(2021),
                Hit::SetMediaFilter, Hit::SetMinFreeGb, Hit::SetQuietHours, Hit::SetVerifyDays,
                Hit::SetFreeAlertGb, Hit::SetNotifyMode, Hit::SetDomain, Hit::SetLanguage, Hit::SetAutostart,
                Hit::SetAutoUpdate, Hit::SettingsSave, Hit::SettingsReset, Hit::LogsRefresh, Hit::LogsCopy,
                Hit::LogsExportZip, Hit::LogsOpenFolder, Hit::LogsClear, Hit::HelpOpenFolder,
            ];
            expected.extend(Tab::ALL.map(Hit::Tab));
            expected.extend(FREE_QUICK_GBS.iter().map(|&gb| Hit::FreeQuickGoal(gb)));
            expected.extend(free.presets().iter().map(|&p| Hit::FreePresetRow(p)));
            expected.extend(footer(&backup).buttons().into_iter().map(Hit::BackupButton));
            let missing: Vec<_> = expected.iter().filter(|h| !seen.contains(h)).collect();
            assert!(missing.is_empty(), "{cw}x{ch}: unreachable {missing:?}");
        }
    }

    #[test]
    fn panel_grows_with_release_section_and_buttons_move_down() {
        use crate::tray::panel::{view, Measurements, ReleaseTone, ReleaseView};
        use crate::tray::state::{Phase, UiState};
        let mut v = view(&UiState::no_data(Phase::Idle), Measurements::default(), 0);
        assert_eq!(height(&v), HEIGHT);
        let (_, y, _, _) = button_rect(Button::Pause, footer(&v));
        assert_eq!(
            button_at(20.0, y as f64 + 1.0, footer(&v)),
            Some(Button::Pause)
        );
        v.release = Some(ReleaseView {
            title: String::new(),
            subtitle: String::new(),
            fraction: None,
            line: String::new(),
            line2: String::new(),
            tone: ReleaseTone::Active,
        });
        let h = height(&v);
        assert_eq!(h, HEIGHT + EXTRA_RELEASE);
        let (_, y2, _, h2) = button_rect(Button::Folder, footer(&v));
        assert_eq!(y2, y + EXTRA_RELEASE);
        assert!(
            y2 + h2 <= h && y2 >= RELEASE_Y + RELEASE_HEIGHT,
            "buttons stay in the footer, below the card"
        );
        assert_eq!(button_at(20.0, y as f64 + 1.0, footer(&v)), None);
    }

    #[test]
    fn release_button_appears_when_backup_is_up_to_date() {
        use crate::registry::Progress;
        use crate::tray::panel::{view, Measurements};
        use crate::tray::state::{Phase, UiState};
        let up_to_date = Progress {
            parts: 2,
            verified: 2,
            total_bytes: 2,
            verified_bytes: 2,
            ..Progress::default()
        };
        let v = view(
            &UiState::with_progress(Phase::Idle, &up_to_date),
            Measurements::default(),
            0,
        );
        let d = footer(&v);
        assert_eq!(
            d.buttons(),
            vec![Button::Pause, Button::Release, Button::Folder]
        );
        let (x0, _, w0, _) = button_rect(Button::Pause, d);
        let (x2, y2, w2, _) = button_rect(Button::Folder, d);
        assert_eq!((x0, x2 + w2), (P, WIDTH - P), "span full width");
        assert_eq!(w0, w2);
        let (x1, _, _, _) = button_rect(Button::Release, d);
        assert_eq!(
            button_at(x1 as f64 + 2.0, y2 as f64 + 2.0, d),
            Some(Button::Release)
        );
        let pending = Progress {
            parts: 2,
            verified: 1,
            ..up_to_date
        };
        let v = view(
            &UiState::with_progress(Phase::Idle, &pending),
            Measurements::default(),
            0,
        );
        assert!(!footer(&v).release, "only when everything is copied");
    }

    #[test]
    fn maximized_window_centers_buttons_and_pins_footer_to_bottom() {
        let f = Footer {
            height: HEIGHT,
            release: true,
        };
        let (x0, y0, _w0, h0) = button_rect_in(Button::Pause, f, 1920, 1080);
        let (x2, y2, w2, _) = button_rect_in(Button::Folder, f, 1920, 1080);
        let (ox, cw) = content_bounds(1920);
        assert_eq!(cw, MAX_CONTENT_WIDTH);
        assert_eq!(ox, (1920 - MAX_CONTENT_WIDTH) / 2);
        assert_eq!(x0, ox + P);
        assert_eq!(x2 + w2, ox + cw - P);
        assert_eq!(y0, y2);
        assert!(y0 + h0 <= 1080 && y0 >= 1080 - FOOTER_HEIGHT);
        assert_eq!(
            button_at_in(x0 as f64 + 4.0, y0 as f64 + 4.0, f, 1920, 1080),
            Some(Button::Pause)
        );
        assert_eq!(
            button_at_in(10.0, y0 as f64 + 4.0, f, 1920, 1080),
            None,
            "outside centered column"
        );
    }

    #[test]
    fn tab_bar_and_accounts_help_hit_testing() {
        let f = Footer::default();
        let fr = FreeSpaceView::default();
        let lg = LogsView::default();
        let s_all = SettingsView::default();
        let s_per = SettingsView {
            use_periods: true,
            ..SettingsView::default()
        };
        let (tx, ty, _, _) = tab_rect(Tab::Accounts, DEFAULT_WIDTH);
        assert_eq!(
            hit_at(
                tx as f64 + 5.0,
                ty as f64 + 5.0,
                Tab::Backup,
                f,
                2,
                true,
                &fr,
                &s_all,
                &lg,
                DEFAULT_WIDTH,
                DEFAULT_HEIGHT
            ),
            Some(Hit::Tab(Tab::Accounts))
        );
        let (ft_x, ft_y, _, _) = tab_rect(Tab::FreeSpace, DEFAULT_WIDTH);
        assert_eq!(
            hit_at(
                ft_x as f64 + 5.0,
                ft_y as f64 + 5.0,
                Tab::Backup,
                f,
                2,
                true,
                &fr,
                &s_all,
                &lg,
                DEFAULT_WIDTH,
                DEFAULT_HEIGHT
            ),
            Some(Hit::Tab(Tab::FreeSpace))
        );
        let (frx, fry, _, _) = free_row_rect(0, DEFAULT_WIDTH);
        assert_eq!(
            hit_at(
                frx as f64 + 10.0,
                fry as f64 + 10.0,
                Tab::FreeSpace,
                f,
                2,
                true,
                &fr,
                &s_all,
                &lg,
                DEFAULT_WIDTH,
                DEFAULT_HEIGHT
            ),
            Some(Hit::FreePresetRow(FreePreset::AllDownloaded))
        );
        let (fwx, fwy, _, _) = free_footer_rect(0, DEFAULT_WIDTH, DEFAULT_HEIGHT);
        assert_eq!(
            hit_at(
                fwx as f64 + 10.0,
                fwy as f64 + 10.0,
                Tab::FreeSpace,
                f,
                2,
                true,
                &fr,
                &s_all,
                &lg,
                DEFAULT_WIDTH,
                DEFAULT_HEIGHT
            ),
            Some(Hit::FreeOpenWizard)
        );
        let (st_x, st_y, _, _) = tab_rect(Tab::Settings, DEFAULT_WIDTH);
        assert_eq!(
            hit_at(
                st_x as f64 + 5.0,
                st_y as f64 + 5.0,
                Tab::Backup,
                f,
                2,
                true,
                &fr,
                &s_all,
                &lg,
                DEFAULT_WIDTH,
                DEFAULT_HEIGHT
            ),
            Some(Hit::Tab(Tab::Settings))
        );
        let (hx, hy, _, _) = tab_rect(Tab::Help, DEFAULT_WIDTH);
        assert_eq!(
            hit_at(
                hx as f64 + 5.0,
                hy as f64 + 5.0,
                Tab::Backup,
                f,
                2,
                true,
                &fr,
                &s_all,
                &lg,
                DEFAULT_WIDTH,
                DEFAULT_HEIGHT
            ),
            Some(Hit::Tab(Tab::Help))
        );
        let (rx, ry, _, _) = account_row_rect(1, DEFAULT_WIDTH);
        assert_eq!(
            hit_at(
                rx as f64 + 10.0,
                ry as f64 + 10.0,
                Tab::Accounts,
                f,
                2,
                true,
                &fr,
                &s_all,
                &lg,
                DEFAULT_WIDTH,
                DEFAULT_HEIGHT
            ),
            Some(Hit::AccountRow(1))
        );
        let (ax, ay, _, _) = accounts_footer_rect(0, DEFAULT_WIDTH, DEFAULT_HEIGHT);
        assert_eq!(
            hit_at(
                ax as f64 + 10.0,
                ay as f64 + 10.0,
                Tab::Accounts,
                f,
                2,
                true,
                &fr,
                &s_all,
                &lg,
                DEFAULT_WIDTH,
                DEFAULT_HEIGHT
            ),
            Some(Hit::AddAccount)
        );
        let (lx, ly, _, _) = accounts_footer_rect(1, DEFAULT_WIDTH, DEFAULT_HEIGHT);
        assert_eq!(
            hit_at(
                lx as f64 + 10.0,
                ly as f64 + 10.0,
                Tab::Accounts,
                f,
                2,
                true,
                &fr,
                &s_all,
                &lg,
                DEFAULT_WIDTH,
                DEFAULT_HEIGHT
            ),
            Some(Hit::LogoutActive)
        );
        assert_eq!(
            hit_at(
                lx as f64 + 10.0,
                ly as f64 + 10.0,
                Tab::Accounts,
                f,
                0,
                false,
                &fr,
                &s_all,
                &lg,
                DEFAULT_WIDTH,
                DEFAULT_HEIGHT
            ),
            Some(Hit::SignInActive)
        );
        let (srx, sry, _, _) = settings_sync_row_rect(0, DEFAULT_WIDTH);
        assert_eq!(
            hit_at(
                srx as f64 + 10.0,
                sry as f64 + 10.0,
                Tab::Settings,
                f,
                2,
                true,
                &fr,
                &s_per,
                &lg,
                DEFAULT_WIDTH,
                DEFAULT_HEIGHT
            ),
            Some(Hit::SetAutoCheck)
        );
        let (spx, spy, _, _) = settings_periods_input_rect(DEFAULT_WIDTH);
        assert_eq!(
            hit_at(
                spx as f64 + 10.0,
                spy as f64 + 10.0,
                Tab::Settings,
                f,
                2,
                true,
                &fr,
                &s_per,
                &lg,
                DEFAULT_WIDTH,
                DEFAULT_HEIGHT
            ),
            Some(Hit::SetPeriodsInput)
        );
        let (ckx, cky, _, _) = settings_check_now_rect(false, DEFAULT_WIDTH);
        assert_eq!(
            hit_at(
                ckx as f64 + 10.0,
                cky as f64 + 10.0,
                Tab::Settings,
                f,
                2,
                true,
                &fr,
                &s_per,
                &lg,
                DEFAULT_WIDTH,
                DEFAULT_HEIGHT
            ),
            Some(Hit::SetCheckNow)
        );
        let (ssx, ssy, _, _) = settings_footer_rect(0, DEFAULT_WIDTH, DEFAULT_HEIGHT);
        assert_eq!(
            hit_at(
                ssx as f64 + 10.0,
                ssy as f64 + 10.0,
                Tab::Settings,
                f,
                2,
                true,
                &fr,
                &s_per,
                &lg,
                DEFAULT_WIDTH,
                DEFAULT_HEIGHT
            ),
            Some(Hit::SettingsSave)
        );
        let (lt_x, lt_y, _, _) = tab_rect(Tab::Logs, DEFAULT_WIDTH);
        assert_eq!(
            hit_at(
                lt_x as f64 + 5.0,
                lt_y as f64 + 5.0,
                Tab::Backup,
                f,
                2,
                true,
                &fr,
                &s_all,
                &lg,
                DEFAULT_WIDTH,
                DEFAULT_HEIGHT
            ),
            Some(Hit::Tab(Tab::Logs))
        );
        let (bsx, bsy, _, _) = logs_source_rect(LogSource::Bridge, DEFAULT_WIDTH);
        assert_eq!(
            hit_at(
                bsx as f64 + 5.0,
                bsy as f64 + 5.0,
                Tab::Logs,
                f,
                2,
                true,
                &fr,
                &s_all,
                &lg,
                DEFAULT_WIDTH,
                DEFAULT_HEIGHT
            ),
            Some(Hit::LogsSource(LogSource::Bridge))
        );
        let (lrx, lry, _, _) = logs_footer_rect(0, DEFAULT_WIDTH, DEFAULT_HEIGHT);
        assert_eq!(
            hit_at(
                lrx as f64 + 5.0,
                lry as f64 + 5.0,
                Tab::Logs,
                f,
                2,
                true,
                &fr,
                &s_all,
                &lg,
                DEFAULT_WIDTH,
                DEFAULT_HEIGHT
            ),
            Some(Hit::LogsRefresh)
        );
        let (lcp_x, lcp_y, _, _) = logs_footer_rect(1, DEFAULT_WIDTH, DEFAULT_HEIGHT);
        assert_eq!(
            hit_at(
                lcp_x as f64 + 5.0,
                lcp_y as f64 + 5.0,
                Tab::Logs,
                f,
                2,
                true,
                &fr,
                &s_all,
                &lg,
                DEFAULT_WIDTH,
                DEFAULT_HEIGHT
            ),
            Some(Hit::LogsCopy)
        );
        let (lex_x, lex_y, _, _) = logs_footer_rect(2, DEFAULT_WIDTH, DEFAULT_HEIGHT);
        assert_eq!(
            hit_at(
                lex_x as f64 + 5.0,
                lex_y as f64 + 5.0,
                Tab::Logs,
                f,
                2,
                true,
                &fr,
                &s_all,
                &lg,
                DEFAULT_WIDTH,
                DEFAULT_HEIGHT
            ),
            Some(Hit::LogsExportZip)
        );
        let (lcx, lcy, _, _) = logs_footer_rect(4, DEFAULT_WIDTH, DEFAULT_HEIGHT);
        assert_eq!(
            hit_at(
                lcx as f64 + 5.0,
                lcy as f64 + 5.0,
                Tab::Logs,
                f,
                2,
                true,
                &fr,
                &s_all,
                &lg,
                DEFAULT_WIDTH,
                DEFAULT_HEIGHT
            ),
            Some(Hit::LogsClear)
        );
        let (fx, fy, _, _) = help_footer_rect(DEFAULT_WIDTH, DEFAULT_HEIGHT);
        assert_eq!(
            hit_at(
                fx as f64 + 10.0,
                fy as f64 + 10.0,
                Tab::Help,
                f,
                2,
                true,
                &fr,
                &s_all,
                &lg,
                DEFAULT_WIDTH,
                DEFAULT_HEIGHT
            ),
            Some(Hit::HelpOpenFolder)
        );
    }

    #[test]
    fn settings_select_dropdown_hit_testing_and_apply() {
        let f = Footer::default();
        let fr = FreeSpaceView::default();
        let lg = LogsView::default();
        let mut s = SettingsView {
            open_dropdown: Some(SettingSelect::Interval),
            interval_hours: 6,
            ..SettingsView::default()
        };
        assert_eq!(SettingSelect::Interval.selected_index(&s), 3);
        let (ox, oy, _, _) = settings_dropdown_option_rect(
            SettingSelect::Interval,
            4,
            &s,
            DEFAULT_WIDTH,
            DEFAULT_HEIGHT,
        );
        assert_eq!(
            hit_at(
                ox as f64 + 8.0,
                oy as f64 + 8.0,
                Tab::Settings,
                f,
                1,
                true,
                &fr,
                &s,
                &lg,
                DEFAULT_WIDTH,
                DEFAULT_HEIGHT
            ),
            Some(Hit::SetDropdownOption(SettingSelect::Interval, 4))
        );
        // Clicking outside an open dropdown dismisses it instead of activating underlying rows.
        assert_eq!(
            hit_at(
                24.0,
                400.0,
                Tab::Settings,
                f,
                1,
                true,
                &fr,
                &s,
                &lg,
                DEFAULT_WIDTH,
                DEFAULT_HEIGHT
            ),
            Some(Hit::DismissDropdown)
        );
        SettingSelect::Interval.apply(4, &mut s);
        assert_eq!(s.interval_hours, 12);
    }

    #[test]
    fn saved_years_without_detected_items_stay_visible() {
        let s = SettingsView {
            periods_input: "2023, 2019".into(),
            available_periods: vec![
                crate::registry::PeriodAvailability { year: 2026, month: 1, total: 43, pending: 0 },
                crate::registry::PeriodAvailability { year: 2024, month: 1, total: 1, pending: 0 },
                crate::registry::PeriodAvailability { year: 2022, month: 1, total: 10, pending: 0 },
                crate::registry::PeriodAvailability { year: 2021, month: 1, total: 10, pending: 0 },
                crate::registry::PeriodAvailability { year: 2020, month: 1, total: 10, pending: 0 },
                crate::registry::PeriodAvailability { year: 2018, month: 1, total: 10, pending: 0 },
                crate::registry::PeriodAvailability { year: 2017, month: 1, total: 10, pending: 0 },
                crate::registry::PeriodAvailability { year: 2009, month: 1, total: 1, pending: 0 },
            ],
            ..SettingsView::default()
        };
        let years = s.available_years();
        assert_eq!(years.len(), 8);
        assert!(years.iter().any(|(year, total, _)| *year == 2023 && *total == 0));
        assert!(years.iter().any(|(year, total, _)| *year == 2019 && *total == 0));
        assert!(!years.iter().any(|(year, _, _)| *year == 2009));
    }
}
