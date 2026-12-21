//! Progress panel drawing onto an in-memory bitmap: hand-painted anti-aliased shapes
//! and GDI text (ClearType, Segoe UI). Used by the tray and `examples/panel_demo`.
use crate::i18n::{t, T};
use crate::tray::icon::{self, APP};
use crate::tray::panel::{Indicator, ReleaseTone, View};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi as gdi;

/// Minimum panel size in pixels at 96 dpi (without the free-up-space section).
pub const WIDTH: i32 = 360;
pub const HEIGHT: i32 = 372;
/// Fixed left navigation sidebar width in logical pixels at 96 dpi.
pub const SIDEBAR_W: i32 = 204;
/// Comfortable default window size in logical pixels at 96 dpi.
pub const DEFAULT_WIDTH: i32 = 940;
pub const DEFAULT_HEIGHT: i32 = 696;
/// Top header bar height in pixels at 96 dpi (inside the desktop main pane).
pub const TAB_BAR_H: i32 = 52;
/// Maximum content column width when the window is wide or maximized (divisible cleanly for 2 & 3 buttons).
const MAX_CONTENT_WIDTH: i32 = 762;
const P: i32 = 16;
/// Height of the footer with buttons.
const FOOTER_HEIGHT: i32 = 64;
/// Free-up-space card: where it starts, its height, and how much the panel grows with it.
const RELEASE_Y: i32 = 300;
const RELEASE_HEIGHT: i32 = 110;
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
        (rx + rw - 160, ry + (rh - 26) / 2, 148, 26)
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
    let cw = avail.clamp(WIDTH, MAX_CONTENT_WIDTH);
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
    let n = buttons.len() as i32;
    let (ox, cw) = desktop_bounds(canvas_w);
    let w = (cw - 2 * P - 10 * (n - 1)) / n;
    let h = canvas_h.max(footer.height);
    let y = h - FOOTER_HEIGHT + (FOOTER_HEIGHT - 34) / 2;
    let i = buttons.iter().position(|&x| x == b).unwrap_or(0) as i32;
    (ox + P + i * (w + 10), y, w, 34)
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
    bg: [244, 247, 246],
    footer: [249, 251, 250],
    line: [226, 232, 230],
    card: [255, 255, 255],
    card_border: [221, 229, 226],
    text: [20, 26, 23],
    secondary: [94, 106, 100],
    track: [222, 229, 226],
    accent: [16, 118, 72],
    accent_text: [255, 255, 255],
    accent_btn: [19, 118, 73],
    accent_btn_hover: [14, 96, 59],
    btn: [255, 255, 255],
    btn_hover: [232, 245, 238],
    btn_border: [196, 208, 203],
    green: [16, 128, 67],
    gray: [134, 144, 139],
    orange: [176, 82, 0],
    red: [196, 43, 28],
    amber: [160, 88, 0],
};

pub(crate) const DARK: Palette = Palette {
    bg: [20, 24, 29],
    footer: [16, 20, 25],
    line: [43, 52, 62],
    card: [29, 35, 42],
    card_border: [48, 58, 69],
    text: [246, 250, 248],
    secondary: [166, 178, 173],
    track: [54, 64, 75],
    accent: [52, 211, 153],
    accent_text: [255, 255, 255],
    accent_btn: [16, 114, 69],
    accent_btn_hover: [18, 130, 79],
    btn: [38, 46, 55],
    btn_hover: [38, 58, 52],
    btn_border: [68, 80, 93],
    green: [74, 222, 128],
    gray: [136, 148, 144],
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
                let bgra = [c[2], c[1], c[0], 255u8];
                for chunk in px[row_start..row_end].as_chunks_mut::<4>().0 {
                    *chunk = bgra;
                }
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
                                    (px[i + k] as f32 * (1.0 - a) + c[ch] as f32 * a).round() as u8;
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
                                    (px[i + k] as f32 * (1.0 - a) + c[ch] as f32 * a).round() as u8;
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
                                    (px[i + k] as f32 * (1.0 - a) + c[ch] as f32 * a).round() as u8;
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
                    px[i + k] = (px[i + k] as f32 * (1.0 - a) + c[ch] as f32 * a).round() as u8;
                }
                px[i + 3] = 255;
            }
        };

        for py in y0..y1 {
            if py >= ry0 && py < ry1 {
                for pxl in x0..ix0 {
                    sdf_pixel(px, py, pxl);
                }
                fill_span(px, py, ix0, ix1);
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

pub(crate) struct Font(gdi::HFONT);

impl Font {
    pub(crate) fn new(em: f32, semibold: bool) -> Font {
        Self::family(em, semibold, "Segoe UI")
    }

    /// Another font family (e.g. "Segoe MDL2 Assets" for icons).
    pub(crate) fn family(em: f32, semibold: bool, family: &str) -> Font {
        let name: Vec<u16> = family.encode_utf16().chain([0]).collect();
        let weight = if semibold { 600 } else { 400 };
        Font(unsafe {
            gdi::CreateFontW(
                -(em.round() as i32),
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
                gdi::CLEARTYPE_QUALITY as u32,
                0,
                name.as_ptr(),
            )
        })
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        unsafe { gdi::DeleteObject(self.0) };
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
    let al = match al {
        Align::Left => gdi::DT_LEFT,
        Align::Right => gdi::DT_RIGHT,
        Align::Center => gdi::DT_CENTER,
    };
    unsafe {
        let old = gdi::SelectObject(dc, f.0);
        gdi::SetTextColor(dc, colorref(c));
        gdi::SetBkMode(dc, gdi::TRANSPARENT as i32);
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
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    unsafe {
        let old = gdi::SelectObject(dc, f.0);
        gdi::DrawTextW(
            dc,
            w.as_ptr(),
            w.len() as i32,
            &mut rc,
            gdi::DT_CALCRECT | gdi::DT_SINGLELINE | gdi::DT_NOPREFIX,
        );
        gdi::SelectObject(dc, old);
    }
    rc.right as f32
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
        let old = gdi::SelectObject(dc, f.0);
        gdi::SetTextColor(dc, colorref(c));
        gdi::SetBkMode(dc, gdi::TRANSPARENT as i32);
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

/// Paints the full panel (classic single-view layout, used by examples and tests).
pub fn paint(l: &mut Canvas, v: &View, dark: bool, scale: f32, hover: Option<Button>, pulse: f32) {
    paint_backup_body(
        l,
        v,
        dark,
        scale,
        hover.map(Hit::BackupButton),
        pulse,
        0,
        None,
        None,
        None,
    );
}

/// Rectangle `(x, y, w, h)` of a navigation item in the left sidebar at 96 dpi.
pub fn tab_rect(tab: Tab, _canvas_w: i32) -> (i32, i32, i32, i32) {
    let y = match tab {
        Tab::Backup => 92,
        Tab::FreeSpace => 132,
        Tab::Accounts => 172,
        Tab::Settings => 244,
        Tab::Logs => 284,
        Tab::Help => 324,
    };
    (12, y, SIDEBAR_W - 24, 36)
}

/// Bottom account & status mini-card in the left sidebar at 96 dpi.
pub fn sidebar_account_rect(canvas_h: i32) -> (i32, i32, i32, i32) {
    (12, (canvas_h - 74).max(380), SIDEBAR_W - 24, 60)
}

const FREE_BASE_Y: i32 = TAB_BAR_H + 110;
const FREE_ACTIVE_H: i32 = 96;
const FREE_SUM_H: i32 = 104;
const FREE_GOAL_H: i32 = 54;
const FREE_ROW_H: i32 = 54;

fn free_active_offset(has_active_release: bool) -> i32 {
    if has_active_release {
        FREE_ACTIVE_H + 10
    } else {
        0
    }
}

fn free_goal_y(has_active_release: bool) -> i32 {
    FREE_BASE_Y + free_active_offset(has_active_release) + FREE_SUM_H + 28
}

fn free_list_y(has_active_release: bool) -> i32 {
    free_goal_y(has_active_release) + FREE_GOAL_H + 10
}

fn free_hist_card_y(has_active_release: bool, presets_len: usize) -> i32 {
    free_list_y(has_active_release) + presets_len as i32 * FREE_ROW_H + 36
}

pub fn free_content_bottom_with(
    has_active_release: bool,
    presets_len: usize,
    hist_count: usize,
) -> i32 {
    let list_bottom = free_list_y(has_active_release) + presets_len as i32 * FREE_ROW_H + 16;
    let hist = hist_count.min(MAX_FREE_HISTORY);
    if hist > 0 {
        free_hist_card_y(has_active_release, presets_len) + 34 + hist as i32 * 34 + 12 + 52
    } else {
        list_bottom + 54
    }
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

pub fn top_account_chip_rect(canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (ox + cw - P - 210, 11, 210, 30)
}

pub fn top_mode_chip_rect(canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (ox + cw - P - 428, 11, 208, 30)
}

pub fn backup_kpi_rect(idx: i32, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let usable = cw - 2 * P;
    let gap = 12;
    let w = (usable - 2 * gap) / 3;
    let x = ox + P + idx * (w + gap);
    let final_w = if idx == 2 { usable - 2 * (w + gap) } else { w };
    (x, TAB_BAR_H + 62, final_w, 106)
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
    Some((ox + P, TAB_BAR_H + 392, cw - 2 * P, RELEASE_HEIGHT))
}

pub fn backup_dest_card_rect(
    footer: Footer,
    canvas_w: i32,
    _canvas_h: i32,
) -> Option<(i32, i32, i32, i32)> {
    if footer.height > HEIGHT {
        return None;
    }
    let (ox, cw) = desktop_bounds(canvas_w);
    Some((ox + P, TAB_BAR_H + 392, cw - 2 * P, 58))
}

pub fn free_active_open_rect(canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (ox + cw - P - 124, FREE_BASE_Y + 8, 112, 24)
}

pub fn free_active_pause_rect(canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (ox + cw - P - 214, FREE_BASE_Y + 8, 84, 24)
}

pub fn free_quick_goal_rect(has_active: bool, idx: usize, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let gy = free_goal_y(has_active);
    let x0 = ox + cw - P - 306;
    (x0 + idx as i32 * 64, gy + 14, 58, 26)
}

pub fn free_quick_order_rect(has_active: bool, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let gy = free_goal_y(has_active);
    (ox + cw - P - 112, gy + 14, 100, 26)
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
    (ox + cw - P - 126, card_y + 6, 114, 24)
}

pub fn free_restore_btn_rect_with(
    has_active: bool,
    presets_len: usize,
    idx: usize,
    canvas_w: i32,
) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let card_y = free_hist_card_y(has_active, presets_len);
    let row_y = card_y + 34 + idx as i32 * 34;
    (ox + cw - P - 104, row_y + 4, 92, 26)
}

pub fn free_restore_btn_rect(
    presets_len: usize,
    idx: usize,
    canvas_w: i32,
) -> (i32, i32, i32, i32) {
    free_restore_btn_rect_with(false, presets_len, idx, canvas_w)
}

pub fn free_footer_rect(idx: i32, canvas_w: i32, canvas_h: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let w = (cw - 2 * P - 24) / 4;
    let y = canvas_h - FOOTER_HEIGHT + (FOOTER_HEIGHT - 34) / 2;
    (ox + P + idx * (w + 8), y, w, 34)
}

pub fn accounts_open_dest_rect(canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (ox + cw - P - 92, TAB_BAR_H + 78, 80, 26)
}

pub fn accounts_sync_all_rect(canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (ox + P, TAB_BAR_H + 126, cw - 2 * P, 48)
}

const SET_SYNC_Y: i32 = TAB_BAR_H + 80;
const SET_ROW_H: i32 = 46;
const SET_SCOPE_Y: i32 = SET_SYNC_Y + SET_ROW_H * 4 + 34;

fn settings_scope_card_h(use_periods: bool) -> i32 {
    if use_periods {
        200
    } else {
        70
    }
}

fn settings_storage_card_y(use_periods: bool) -> i32 {
    SET_SCOPE_Y + settings_scope_card_h(use_periods) + 34
}

fn settings_app_card_y(use_periods: bool) -> i32 {
    settings_storage_card_y(use_periods) + SET_ROW_H * 5 + 34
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
    let (ox, cw) = desktop_bounds(canvas_w);
    let w = (cw - 2 * P - 8) / 2;
    let y = canvas_h - FOOTER_HEIGHT + (FOOTER_HEIGHT - 34) / 2;
    (ox + P + idx * (w + 8), y, w, 34)
}

const LOGS_CARD_TOP: i32 = TAB_BAR_H + 80;
const LOGS_LINE_H: i32 = 17;

/// Number of log lines that fit vertically in the Logs card at 96 dpi.
pub fn logs_visible_lines(canvas_h: i32) -> usize {
    let card_h = (canvas_h - FOOTER_HEIGHT - 12 - LOGS_CARD_TOP).max(40);
    ((card_h - 20) / LOGS_LINE_H).max(1) as usize
}

/// Rectangle `(x, y, w, h)` of a log source pill (`App` / `iCloud`) at 96 dpi.
pub fn logs_source_rect(source: LogSource, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let pill_w = 72;
    let gap = 6;
    let total = pill_w * 3 + gap * 2;
    let start_x = ox + cw - P - total;
    let i = match source {
        LogSource::Summary => 2,
        LogSource::App => 0,
        LogSource::Bridge => 1,
    };
    (start_x + i * (pill_w + gap), TAB_BAR_H + 14, pill_w, 26)
}

/// Rectangle `(x, y, w, h)` of a footer button in the Logs tab (5 buttons) at 96 dpi.
pub fn logs_footer_rect(idx: i32, canvas_w: i32, canvas_h: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let w = (cw - 2 * P - 32) / 5;
    let y = canvas_h - FOOTER_HEIGHT + (FOOTER_HEIGHT - 34) / 2;
    (ox + P + idx * (w + 8), y, w, 34)
}

const MAX_ACCOUNT_ROWS: usize = 6;
const ACCOUNT_ROW_H: i32 = 46;
const ACCOUNTS_LIST_Y: i32 = TAB_BAR_H + 202;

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
    let (ox, cw) = desktop_bounds(canvas_w);
    let w = (cw - 2 * P - 16) / 3;
    let y = canvas_h - FOOTER_HEIGHT + (FOOTER_HEIGHT - 34) / 2;
    (ox + P + idx * (w + 8), y, w, 34)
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
        ox + P + 8,
        TAB_BAR_H + 158 + index as i32 * 48,
        cw - 2 * P - 16,
        44,
    )
}

/// Rectangle `(x, y, w, h)` of the footer button in the Help tab at 96 dpi.
pub fn help_footer_rect(canvas_w: i32, canvas_h: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let w = 180.min(cw - 2 * P);
    let y = canvas_h - FOOTER_HEIGHT + (FOOTER_HEIGHT - 34) / 2;
    (ox + cw - P - w, y, w, 34)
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
    if in_rect(x, y, sidebar_account_rect(canvas_h))
        || in_rect(x, y, top_account_chip_rect(canvas_w))
    {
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
            if in_rect(x, y, backup_kpi_rect(2, canvas_w)) {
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
            if in_rect(x, y, free_footer_rect(2, canvas_w, canvas_h)) {
                return Some(Hit::FreeVerifyFolder);
            }
            if in_rect(x, y, free_footer_rect(3, canvas_w, canvas_h)) {
                return Some(Hit::FreeViewDeleted);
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
        Tab::Backup => paint_backup_body(
            l,
            v,
            dark,
            scale,
            hover,
            pulse,
            TAB_BAR_H,
            Some(accounts),
            Some(settings),
            Some(free),
        ),
        Tab::Accounts => paint_accounts_body(l, accounts, dark, scale, hover),
        Tab::FreeSpace => paint_free_body(l, free, dark, scale, hover, pulse),
        Tab::Settings => paint_settings_body(l, settings, dark, scale, hover),
        Tab::Logs => paint_logs_body(l, logs, dark, scale, hover),
        Tab::Help => paint_help_body(l, dark, scale, hover),
    }
    paint_shell(
        l, tab, v, accounts, free, settings, dark, scale, hover, pulse,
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

#[allow(clippy::too_many_arguments)]
fn paint_shell(
    l: &mut Canvas,
    active_tab: Tab,
    v: &View,
    accounts: &AccountsView,
    free: &FreeSpaceView,
    settings: &SettingsView,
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
    let (ox, _) = desktop_bounds(canvas_w);
    let sw = e(SIDEBAR_W);
    let settings_dirty = settings.dirty && !settings.saved_flash;

    // 1. Top Header Bar (to the right of the sidebar, cleanly clipping scrolled content).
    l.box_fill(sw, 0.0, w - sw, e(TAB_BAR_H), 0.0, p.footer, 1.0);
    l.box_fill(
        sw,
        e(TAB_BAR_H) - scale.round().max(1.0),
        w - sw,
        scale.round().max(1.0),
        0.0,
        p.line,
        1.0,
    );

    // Live health status pill on left of Top Header Bar.
    let ind_color = match v.indicator {
        Indicator::Live => p.green,
        Indicator::UpToDate | Indicator::Waiting => p.green,
        Indicator::Paused | Indicator::SignIn | Indicator::Attention => p.orange,
        Indicator::Error => p.red,
    };
    let f_sm_b = Font::new(e(12), true);
    let status_lbl = v.indicator.text();
    let status_w = (text_width(l.dc, &f_sm_b, status_lbl) + e(34)).max(e(92));
    l.box_fill(
        e(ox + P),
        e(12),
        status_w,
        e(28),
        e(14),
        ind_color,
        if dark { 0.16 } else { 0.11 },
    );
    let dot_cx = e(ox + P + 14);
    let dot_cy = e(26);
    if v.indicator.pulses() {
        let radius = e(4) + e(5) * pulse;
        l.box_fill(
            dot_cx - radius,
            dot_cy - radius,
            radius * 2.0,
            radius * 2.0,
            radius,
            ind_color,
            0.35 * (1.0 - pulse),
        );
    }
    l.box_fill(
        dot_cx - e(4),
        dot_cy - e(4),
        e(8),
        e(8),
        e(4),
        ind_color,
        1.0,
    );

    // Active Sync Mode chip + Account profile chip on right of Top Header Bar.
    let (mx, my, mw, mh) = top_mode_chip_rect(canvas_w);
    let mode_hov = hover == Some(Hit::BackupModeChip);
    l.box_fill(
        e(mx),
        e(my),
        e(mw),
        e(mh),
        e(15),
        if mode_hov { p.accent } else { p.card_border },
        1.0,
    );
    l.box_fill(
        e(mx) + 1.0,
        e(my) + 1.0,
        e(mw) - 2.0,
        e(mh) - 2.0,
        e(14),
        if mode_hov { p.btn_hover } else { p.card },
        1.0,
    );

    let (ax, ay, aw, ah) = top_account_chip_rect(canvas_w);
    let acc_hov = hover == Some(Hit::BackupAccountChip);
    l.box_fill(
        e(ax),
        e(ay),
        e(aw),
        e(ah),
        e(15),
        if acc_hov { p.accent } else { p.card_border },
        1.0,
    );
    l.box_fill(
        e(ax) + 1.0,
        e(ay) + 1.0,
        e(aw) - 2.0,
        e(ah) - 2.0,
        e(14),
        if acc_hov { p.btn_hover } else { p.card },
        1.0,
    );
    l.box_fill(e(ax + 4), e(ay + 4), e(22), e(22), e(11), p.accent_btn, 1.0);
    paint_chevron(
        l,
        e(ax + aw - 13),
        e(ay + ah / 2),
        3.0 * scale,
        false,
        p.secondary,
        scale,
    );

    // 2. Fixed Left Sidebar Rail (Donezo / Coinview inspired).
    l.box_fill(0.0, 0.0, sw, h, 0.0, p.footer, 1.0);
    l.box_fill(
        sw - scale.round().max(1.0),
        0.0,
        scale.round().max(1.0),
        h,
        0.0,
        p.line,
        1.0,
    );

    // Brand header badge + cached app icon.
    l.box_fill(
        e(16),
        e(14),
        e(32),
        e(32),
        e(9),
        p.accent_btn,
        if dark { 0.24 } else { 0.14 },
    );
    let side = e(22).round() as i32;
    let glyph = cached_app_icon(side as u32);
    l.image(&glyph, side, e(21).round() as i32, e(19).round() as i32);

    // Navigation items with left emerald active indicator pill.
    for tab in Tab::ALL {
        let (tx, ty, tw, th) = tab_rect(tab, canvas_w);
        let is_active = tab == active_tab;
        let is_hover = hover == Some(Hit::Tab(tab));
        if is_active {
            // Signature Donezo vertical left indicator bar + soft emerald pill background.
            l.box_fill(0.0, e(ty + 6), e(4), e(th - 12), e(2), p.accent_btn, 1.0);
            l.box_fill(
                e(tx),
                e(ty),
                e(tw),
                e(th),
                e(9),
                p.accent_btn,
                if dark { 0.22 } else { 0.12 },
            );
        } else if is_hover {
            l.box_fill(e(tx), e(ty), e(tw), e(th), e(9), p.btn_hover, 0.9);
        }
        if tab == Tab::FreeSpace && free.all_bytes > 0 {
            l.box_fill(
                e(tx + tw - 54),
                e(ty + 8),
                e(46),
                e(20),
                e(10),
                p.accent_btn,
                if is_active { 1.0 } else { 0.16 },
            );
        }
        if tab == Tab::Settings && settings_dirty {
            l.box_fill(e(tx + tw - 16), e(ty + 14), e(8), e(8), e(4), p.orange, 1.0);
        }
    }

    // Bottom Sidebar Account & Status Mini-Card.
    let (sax, say, saw, sah) = sidebar_account_rect(canvas_h);
    l.box_fill(
        e(sax),
        e(say),
        e(saw),
        e(sah),
        e(11),
        if acc_hov { p.accent } else { p.card_border },
        1.0,
    );
    l.box_fill(
        e(sax) + 1.0,
        e(say) + 1.0,
        e(saw) - 2.0,
        e(sah) - 2.0,
        e(10),
        if acc_hov { p.btn_hover } else { p.card },
        1.0,
    );
    l.box_fill(
        e(sax + 10),
        e(say + 14),
        e(32),
        e(32),
        e(16),
        p.accent_btn,
        1.0,
    );
    l.box_fill(e(sax + 34), e(say + 38), e(10), e(10), e(5), ind_color, 1.0);

    // ---- Shell Text ----
    let f_brand = Font::new(e(16), true);
    let f_xs = Font::new(e(10), true);
    let f_sm = Font::new(e(11), false);
    let f_tab = Font::new(e(13), true);
    let f_tab_norm = Font::new(e(13), false);
    let f_icon = Font::family(e(15), false, "Segoe MDL2 Assets");
    let dc = l.dc;
    unsafe { gdi::GdiFlush() };

    // Top bar text.
    text(
        dc,
        &f_sm_b,
        status_lbl,
        ind_color,
        (e(ox + P + 24), e(12), status_w - e(28), e(28)),
        Align::Left,
    );
    let mode_lbl = {
        let sync_part = if !settings.auto_save {
            t(T::CopiaModoSoloListar).to_string()
        } else if settings.auto_check {
            crate::i18n::tf(T::CopiaModoAuto, &[("h", &settings.interval_hours)])
        } else {
            t(T::CopiaModoManual).to_string()
        };
        let scope_part = if settings.use_periods && !settings.periods_input.trim().is_empty() {
            crate::i18n::tf(
                T::CopiaAlcancePeriodos,
                &[("p", &settings.periods_input.trim())],
            )
        } else {
            t(T::CopiaAlcanceTodo).to_string()
        };
        format!("{sync_part} · {scope_part}")
    };
    text(
        dc,
        &f_sm,
        &mode_lbl,
        p.secondary,
        (e(mx + 12), e(my), e(mw - 24), e(mh)),
        Align::Center,
    );

    let acc_lbl = accounts
        .active
        .as_deref()
        .unwrap_or_else(|| t(T::BotIniciarSesion));
    let initial: String = acc_lbl
        .chars()
        .next()
        .unwrap_or('i')
        .to_uppercase()
        .collect();
    text(
        dc,
        &f_sm_b,
        &initial,
        [255, 255, 255],
        (e(ax + 4), e(ay + 4), e(22), e(22)),
        Align::Center,
    );
    text(
        dc,
        &f_sm_b,
        acc_lbl,
        p.text,
        (e(ax + 32), e(ay), e(aw - 52), e(ah)),
        Align::Left,
    );

    // Sidebar brand & section headers.
    text(
        dc,
        &f_brand,
        "iCopy",
        p.text,
        (e(56), e(13), e(80), e(20)),
        Align::Left,
    );
    let ver = format!("v{}", env!("CARGO_PKG_VERSION"));
    text(
        dc,
        &f_sm,
        &ver,
        p.secondary,
        (e(56), e(33), e(80), e(14)),
        Align::Left,
    );

    text(
        dc,
        &f_xs,
        t(T::NavSecPrincipal),
        p.secondary,
        (e(20), e(70), e(SIDEBAR_W - 32), e(16)),
        Align::Left,
    );
    text(
        dc,
        &f_xs,
        t(T::NavSecSistema),
        p.secondary,
        (e(20), e(222), e(SIDEBAR_W - 32), e(16)),
        Align::Left,
    );

    for tab in Tab::ALL {
        let (tx, ty, tw, th) = tab_rect(tab, canvas_w);
        let is_active = tab == active_tab;
        let glyph_ch = match tab {
            Tab::Backup => "\u{E753}",
            Tab::FreeSpace => "\u{E74D}",
            Tab::Accounts => "\u{E77B}",
            Tab::Settings => "\u{E713}",
            Tab::Logs => "\u{E9D5}",
            Tab::Help => "\u{E897}",
        };
        let (font, color) = if is_active {
            (&f_tab, p.accent)
        } else {
            (&f_tab_norm, p.text)
        };
        let icon_col = if is_active { p.accent } else { p.secondary };
        text(
            dc,
            &f_icon,
            glyph_ch,
            icon_col,
            (e(tx + 10), e(ty), e(22), e(th)),
            Align::Center,
        );
        let lbl_w = if tab == Tab::FreeSpace && free.all_bytes > 0 {
            tw - 94
        } else {
            tw - 44
        };
        text(
            dc,
            font,
            tab.label(),
            color,
            (e(tx + 38), e(ty), e(lbl_w), e(th)),
            Align::Left,
        );
        if tab == Tab::FreeSpace && free.all_bytes > 0 {
            let b_txt = crate::tray::panel::bytes_dec(free.all_bytes);
            let b_col = if is_active { [255, 255, 255] } else { p.accent };
            text(
                dc,
                &f_xs,
                &b_txt,
                b_col,
                (e(tx + tw - 54), e(ty + 8), e(46), e(20)),
                Align::Center,
            );
        }
    }

    // Sidebar bottom account mini-card text.
    text(
        dc,
        &f_tab,
        &initial,
        [255, 255, 255],
        (e(sax + 10), e(say + 14), e(32), e(32)),
        Align::Center,
    );
    text(
        dc,
        &f_sm_b,
        acc_lbl,
        p.text,
        (e(sax + 48), e(say + 12), e(saw - 56), e(18)),
        Align::Left,
    );
    text(
        dc,
        &f_sm,
        status_lbl,
        p.secondary,
        (e(sax + 48), e(say + 32), e(saw - 56), e(16)),
        Align::Left,
    );
}

fn paint_accounts_body(
    l: &mut Canvas,
    accounts: &AccountsView,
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

    // Base destination card + inline "Open ↗" button.
    let dest_y = e(TAB_BAR_H + 66);
    let dest_h = e(50);
    l.box_fill(left_x, dest_y, usable_w, dest_h, e(8), p.card_border, 1.0);
    l.box_fill(
        left_x + 1.0,
        dest_y + 1.0,
        usable_w - 2.0,
        dest_h - 2.0,
        e(7),
        p.card,
        1.0,
    );
    let (odx, ody, odw, odh) = accounts_open_dest_rect(canvas_w);
    let od_hover = hover == Some(Hit::AccountsOpenDest);
    l.box_fill(e(odx), e(ody), e(odw), e(odh), e(5), p.btn_border, 1.0);
    l.box_fill(
        e(odx) + 1.0,
        e(ody) + 1.0,
        e(odw) - 2.0,
        e(odh) - 2.0,
        e(4),
        if od_hover { p.btn_hover } else { p.btn },
        1.0,
    );

    // Sync all accounts mode card with toggle switch + plain-language explanation.
    let (sax, say, saw, sah) = accounts_sync_all_rect(canvas_w);
    let sa_hover = hover == Some(Hit::AccountsSyncAll);
    l.box_fill(e(sax), e(say), e(saw), e(sah), e(8), p.card_border, 1.0);
    l.box_fill(
        e(sax) + 1.0,
        e(say) + 1.0,
        e(saw) - 2.0,
        e(sah) - 2.0,
        e(7),
        if sa_hover { p.btn_hover } else { p.card },
        1.0,
    );
    paint_toggle_switch(
        l,
        p,
        scale,
        e(sax + saw - 52),
        e(say + 14),
        accounts.sync_all,
        sa_hover,
    );

    // Accounts list card.
    let shown = accounts.accounts.len().min(MAX_ACCOUNT_ROWS);
    let list_h = e((shown.max(1) as i32) * ACCOUNT_ROW_H + 4);
    let list_y = e(ACCOUNTS_LIST_Y);
    l.box_fill(left_x, list_y, usable_w, list_h, e(8), p.card_border, 1.0);
    l.box_fill(
        left_x + 1.0,
        list_y + 1.0,
        usable_w - 2.0,
        list_h - 2.0,
        e(7),
        p.card,
        1.0,
    );
    for (i, acc) in accounts.accounts.iter().take(shown).enumerate() {
        let (rx, ry, rw, rh) = account_row_rect(i, canvas_w);
        let is_active = accounts
            .active
            .as_deref()
            .is_some_and(|a| a.eq_ignore_ascii_case(acc));
        let is_hover = hover == Some(Hit::AccountRow(i));
        if is_hover && !is_active {
            l.box_fill(
                e(rx) + 2.0,
                e(ry),
                e(rw) - 4.0,
                e(rh),
                e(6),
                p.btn_hover,
                1.0,
            );
        }
        if i > 0 {
            l.box_fill(
                left_x + e(12),
                e(ry),
                usable_w - e(24),
                scale.round().max(1.0),
                0.0,
                p.line,
                0.8,
            );
        }
        // Avatar circle.
        let av_col = if is_active { p.accent_btn } else { p.track };
        l.box_fill(e(rx + 12), e(ry + 10), e(26), e(26), e(13), av_col, 1.0);
        // Right action/status pill.
        let (px_b, py_b, pw_b, ph_b) = (rx + rw - 92, ry + 10, 80, 26);
        if is_active {
            l.box_fill(
                e(px_b),
                e(py_b),
                e(pw_b),
                e(ph_b),
                e(13),
                p.green,
                if dark { 0.25 } else { 0.14 },
            );
            l.box_fill(e(px_b + 10), e(py_b + 10), e(6), e(6), e(3), p.green, 1.0);
        } else {
            let b_col = if is_hover { p.accent } else { p.btn_border };
            l.box_fill(e(px_b), e(py_b), e(pw_b), e(ph_b), e(6), b_col, 1.0);
            l.box_fill(
                e(px_b) + 1.0,
                e(py_b) + 1.0,
                e(pw_b) - 2.0,
                e(ph_b) - 2.0,
                e(5),
                if is_hover { p.btn_hover } else { p.btn },
                1.0,
            );
        }
    }

    // Footer buttons: Add account | Sign out (or Sign in) | Change folder...
    let has_active = accounts.active.is_some();
    let mid_hit = if has_active {
        Hit::LogoutActive
    } else {
        Hit::SignInActive
    };
    let btns = [
        (0, Hit::AddAccount, true),
        (1, mid_hit, false),
        (2, Hit::ChangeDest, false),
    ];
    for (idx, hit, primary) in btns {
        let (bx, by, bw, bh) = accounts_footer_rect(idx, canvas_w, canvas_h);
        let is_hover = hover == Some(hit);
        let (bg, border) = if primary {
            (
                if is_hover {
                    p.accent_btn_hover
                } else {
                    p.accent_btn
                },
                p.accent_btn,
            )
        } else {
            (if is_hover { p.btn_hover } else { p.btn }, p.btn_border)
        };
        l.box_fill(e(bx), e(by), e(bw), e(bh), e(4), border, 1.0);
        l.box_fill(
            e(bx) + 1.0,
            e(by) + 1.0,
            e(bw) - 2.0,
            e(bh) - 2.0,
            e(3),
            bg,
            1.0,
        );
    }

    let f_title = Font::new(e(18), true);
    let f_sm = Font::new(e(12), false);
    let f_sm_b = Font::new(e(12), true);
    let f_norm = Font::new(e(13), false);
    let f_bold = Font::new(e(13), true);
    let dc = l.dc;
    unsafe { gdi::GdiFlush() };

    text(
        dc,
        &f_title,
        t(T::CuentasTitulo),
        p.text,
        (left_x, e(TAB_BAR_H + 10), usable_w, e(26)),
        Align::Left,
    );
    if let Some(err) = &accounts.save_error {
        text(
            dc,
            &f_sm_b,
            err,
            p.red,
            (left_x, e(TAB_BAR_H + 38), usable_w, e(18)),
            Align::Left,
        );
    } else {
        text(
            dc,
            &f_sm,
            t(T::CuentasSub),
            p.secondary,
            (left_x, e(TAB_BAR_H + 38), usable_w, e(18)),
            Align::Left,
        );
    }

    text(
        dc,
        &f_sm_b,
        t(T::CuentasDestino),
        p.secondary,
        (left_x + e(12), dest_y + e(6), usable_w - e(114), e(16)),
        Align::Left,
    );
    let dest_str = accounts
        .base_dest
        .as_deref()
        .unwrap_or_else(|| t(T::CuentasSinDestino));
    text(
        dc,
        &f_norm,
        dest_str,
        p.text,
        (left_x + e(12), dest_y + e(25), usable_w - e(114), e(18)),
        Align::Left,
    );
    text(
        dc,
        &f_sm_b,
        t(T::CopiaAbrir),
        p.accent,
        (e(odx), e(ody), e(odw), e(odh)),
        Align::Center,
    );

    text(
        dc,
        &f_bold,
        t(T::CuentasSyncTodas),
        p.text,
        (e(sax + 12), e(say + 6), e(saw - 76), e(18)),
        Align::Left,
    );
    text(
        dc,
        &f_sm,
        t(T::CuentasSyncTodasDesc),
        p.secondary,
        (e(sax + 12), e(say + 25), e(saw - 76), e(16)),
        Align::Left,
    );

    text(
        dc,
        &f_sm_b,
        t(T::CuentasSecLista),
        p.accent,
        (left_x + e(2), e(ACCOUNTS_LIST_Y - 20), usable_w, e(16)),
        Align::Left,
    );

    if shown == 0 {
        text(
            dc,
            &f_norm,
            t(T::CuentasVacio),
            p.secondary,
            (
                left_x + e(12),
                list_y + e(2),
                usable_w - e(24),
                e(ACCOUNT_ROW_H),
            ),
            Align::Left,
        );
    } else {
        for (i, acc) in accounts.accounts.iter().take(shown).enumerate() {
            let (rx, ry, rw, rh) = account_row_rect(i, canvas_w);
            let is_active = accounts
                .active
                .as_deref()
                .is_some_and(|a| a.eq_ignore_ascii_case(acc));
            let initial: String = acc.chars().next().unwrap_or('i').to_uppercase().collect();
            let av_text_col = if is_active { [255, 255, 255] } else { p.text };
            text(
                dc,
                &f_bold,
                &initial,
                av_text_col,
                (e(rx + 12), e(ry + 10), e(26), e(26)),
                Align::Center,
            );
            let font = if is_active { &f_bold } else { &f_norm };
            text(
                dc,
                font,
                acc,
                p.text,
                (e(rx + 48), e(ry), e(rw - 148), e(rh)),
                Align::Left,
            );
            let (px_b, py_b, pw_b, ph_b) = (rx + rw - 92, ry + 10, 80, 26);
            if is_active {
                text(
                    dc,
                    &f_sm_b,
                    t(T::CuentasActiva),
                    p.green,
                    (e(px_b + 18), e(py_b), e(pw_b - 22), e(ph_b)),
                    Align::Center,
                );
            } else {
                text(
                    dc,
                    &f_sm_b,
                    t(T::CuentasUsar),
                    p.accent,
                    (e(px_b), e(py_b), e(pw_b), e(ph_b)),
                    Align::Center,
                );
            }
        }
    }

    let mid_label = if has_active {
        t(T::BotCerrarSesion)
    } else {
        t(T::BotIniciarSesion)
    };
    let labels = [
        (0, t(T::BotAnadirCuenta), true, p.accent_text),
        (1, mid_label, false, if has_active { p.red } else { p.text }),
        (2, t(T::BotCambiarDestino), false, p.text),
    ];
    for (idx, label, primary, color) in labels {
        let (bx, by, bw, bh) = accounts_footer_rect(idx, canvas_w, canvas_h);
        let font = if primary { &f_bold } else { &f_norm };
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

fn paint_free_body(
    l: &mut Canvas,
    fr: &FreeSpaceView,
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
    let (ox, cw) = desktop_bounds(canvas_w);
    let left_x = e(ox + P);
    let usable_w = e(cw - 2 * P);
    let footer_y = canvas_h - FOOTER_HEIGHT;
    let has_act = fr.active_release.is_some();
    let presets = fr.presets();
    let hist_count = fr.recent_deletions.len().min(MAX_FREE_HISTORY);
    let max_sc = free_max_scroll_for(fr, canvas_h);
    let sc = fr.scroll.clamp(0, max_sc);
    let fy = |y: i32| e(y - sc);

    l.box_fill(0.0, 0.0, w, h, 0.0, p.bg, 1.0);

    // Active account pill badge in top-right header.
    if fr.active_account.is_some() {
        let pill_w = e(220);
        let pill_x = left_x + usable_w - pill_w;
        let pill_y = fy(TAB_BAR_H + 10);
        l.box_fill(pill_x, pill_y, pill_w, e(24), e(12), p.card_border, 0.9);
        l.box_fill(
            pill_x + 1.0,
            pill_y + 1.0,
            pill_w - 2.0,
            e(22),
            e(11),
            p.card,
            1.0,
        );
    }

    // 3-step reassuring onboarding strip so users see nothing deletes immediately on click.
    let strip_y = fy(TAB_BAR_H + 58);
    let step_gap = e(8);
    let step_w = (usable_w - 2.0 * step_gap) / 3.0;
    for i in 0..3 {
        let sx = left_x + i as f32 * (step_w + step_gap);
        l.box_fill(sx, strip_y, step_w, e(26), e(13), p.card_border, 0.85);
        l.box_fill(
            sx + 1.0,
            strip_y + 1.0,
            step_w - 2.0,
            e(24),
            e(12),
            p.card,
            1.0,
        );
        l.box_fill(
            sx + e(5),
            strip_y + e(4),
            e(18),
            e(18),
            e(9),
            p.accent_btn,
            0.9,
        );
    }

    // Optional live/recent release progress banner at top of Free up tab.
    let act_color = fr.active_release.as_ref().map(|lv| match lv.tone {
        ReleaseTone::Active => p.amber,
        ReleaseTone::Done => p.green,
        ReleaseTone::Problem => p.orange,
    });
    if let (Some(lv), Some(col)) = (&fr.active_release, act_color) {
        let ay = fy(FREE_BASE_Y);
        let ah = e(FREE_ACTIVE_H);
        let border = if lv.tone == ReleaseTone::Active {
            col
        } else {
            p.card_border
        };
        l.box_fill(left_x, ay, usable_w, ah, e(8), border, 1.0);
        l.box_fill(
            left_x + 1.0,
            ay + 1.0,
            usable_w - 2.0,
            ah - 2.0,
            e(7),
            p.card,
            1.0,
        );
        l.box_fill(left_x + 1.0, ay + e(8), e(4), ah - e(16), e(2), col, 1.0);
        let (bx, by, bw) = (left_x + e(14), ay + e(58), usable_w - e(26));
        l.box_fill(bx, by, bw, e(6), e(3), p.track, 1.0);
        match lv.fraction {
            Some(f) if f > 0.0 => {
                l.box_fill(bx, by, (bw * f as f32).max(e(6)), e(6), e(3), col, 1.0)
            }
            Some(_) => {}
            None => {
                let seg = bw * 0.3;
                let x = bx - seg + (bw + seg) * pulse;
                let (x0, x1) = (x.max(bx), (x + seg).min(bx + bw));
                if x1 > x0 {
                    l.box_fill(x0, by, x1 - x0, e(6), e(3), col, 1.0);
                }
            }
        }
        let (ox_b, oy_b, ow_b, oh_b) = free_active_open_rect(canvas_w);
        let open_h = hover == Some(Hit::FreeActiveOpen);
        l.box_fill(e(ox_b), fy(oy_b), e(ow_b), e(oh_b), e(5), p.accent_btn, 1.0);
        l.box_fill(
            e(ox_b) + 1.0,
            fy(oy_b) + 1.0,
            e(ow_b) - 2.0,
            e(oh_b) - 2.0,
            e(4),
            if open_h {
                p.accent_btn_hover
            } else {
                p.accent_btn
            },
            1.0,
        );
        if fr.release_can_pause {
            let (px_b, py_b, pw_b, ph_b) = free_active_pause_rect(canvas_w);
            let pause_h = hover == Some(Hit::FreeActivePause);
            l.box_fill(e(px_b), fy(py_b), e(pw_b), e(ph_b), e(5), p.btn_border, 1.0);
            l.box_fill(
                e(px_b) + 1.0,
                fy(py_b) + 1.0,
                e(pw_b) - 2.0,
                e(ph_b) - 2.0,
                e(4),
                if pause_h { p.btn_hover } else { p.btn },
                1.0,
            );
        }
    }

    // Visual storage breakdown summary card.
    let sum_y_i = FREE_BASE_Y + free_active_offset(has_act);
    let sum_y = fy(sum_y_i);
    let sum_h = e(FREE_SUM_H);
    l.box_fill(left_x, sum_y, usable_w, sum_h, e(8), p.card_border, 1.0);
    l.box_fill(
        left_x + 1.0,
        sum_y + 1.0,
        usable_w - 2.0,
        sum_h - 2.0,
        e(7),
        p.card,
        1.0,
    );
    let sum_stripe = if fr.verifying.is_some() {
        p.accent
    } else if fr.all_items > 0 {
        p.green
    } else {
        p.gray
    };
    l.box_fill(
        left_x + 1.0,
        sum_y + e(10),
        e(4),
        sum_h - e(20),
        e(2),
        sum_stripe,
        1.0,
    );
    if let Some((vd, vt)) = fr.verifying {
        let frac = if vt > 0 {
            (vd as f32 / vt as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (bx, by, bw) = (left_x + e(14), sum_y + e(60), usable_w - e(26));
        l.box_fill(bx, by, bw, e(8), e(4), p.track, 1.0);
        if frac > 0.0 {
            l.box_fill(bx, by, (bw * frac).max(e(8)), e(8), e(4), p.accent, 1.0);
        }
    } else {
        if fr.all_items > 0 {
            let vp_w = e(156);
            let vp_x = left_x + usable_w - vp_w - e(12);
            l.box_fill(vp_x, sum_y + e(10), vp_w, e(22), e(11), p.green, 0.16);
        }
        let total_b = (fr.videos_bytes + fr.photos_bytes + fr.protected_bytes).max(1) as f32;
        let (bx, by, bw, bh) = (left_x + e(14), sum_y + e(58), usable_w - e(26), e(9));
        l.box_fill(bx, by, bw, bh, e(4), p.track, 1.0);
        if fr.all_bytes > 0 || fr.protected_bytes > 0 {
            let vw = if fr.videos_bytes > 0 {
                (bw * (fr.videos_bytes as f32 / total_b)).max(e(5))
            } else {
                0.0
            };
            let pw = if fr.photos_bytes > 0 {
                (bw * (fr.photos_bytes as f32 / total_b)).max(e(5))
            } else {
                0.0
            };
            let used = (vw + pw).min(bw);
            let scale_f = if vw + pw > bw && vw + pw > 0.0 {
                bw / (vw + pw)
            } else {
                1.0
            };
            let (vw, pw) = (vw * scale_f, pw * scale_f);
            if pw > 0.0 {
                l.box_fill(bx, by, pw, bh, e(4), p.green, 1.0);
            }
            if vw > 0.0 {
                l.box_fill(
                    bx + pw,
                    by,
                    vw,
                    bh,
                    if pw == 0.0 { e(4) } else { 0.0 },
                    p.accent,
                    1.0,
                );
            }
            if fr.protected_bytes > 0 && used + e(4) < bw {
                l.box_fill(bx + used, by, bw - used, bh, e(4), p.gray, 0.45);
            }
        }
        // Evenly spaced legend color dots across 3 columns.
        let col_w = (usable_w - e(28)) / 3.0;
        let ly = sum_y + e(81);
        l.box_fill(left_x + e(14), ly, e(8), e(8), e(4), p.green, 1.0);
        l.box_fill(left_x + e(14) + col_w, ly, e(8), e(8), e(4), p.accent, 1.0);
        if fr.protected_items > 0 {
            l.box_fill(
                left_x + e(14) + 2.0 * col_w,
                ly,
                e(8),
                e(8),
                e(4),
                p.gray,
                0.85,
            );
        }
    }

    // Two-line explained Quick space-goal bar card.
    let goal_y_i = free_goal_y(has_act);
    l.box_fill(
        left_x,
        fy(goal_y_i),
        usable_w,
        e(FREE_GOAL_H),
        e(8),
        p.card_border,
        1.0,
    );
    l.box_fill(
        left_x + 1.0,
        fy(goal_y_i) + 1.0,
        usable_w - 2.0,
        e(FREE_GOAL_H) - 2.0,
        e(7),
        p.card,
        1.0,
    );
    for (i, &gb) in FREE_QUICK_GBS.iter().enumerate() {
        let (gx, gy, gw, gh) = free_quick_goal_rect(has_act, i, canvas_w);
        let is_hover = fr.all_bytes > 0 && hover == Some(Hit::FreeQuickGoal(gb));
        let border = if is_hover { p.accent } else { p.btn_border };
        let bg = if is_hover { p.btn_hover } else { p.btn };
        let alpha = if fr.all_bytes > 0 { 1.0 } else { 0.5 };
        l.box_fill(e(gx), fy(gy), e(gw), e(gh), e(13), border, alpha);
        l.box_fill(
            e(gx) + 1.0,
            fy(gy) + 1.0,
            e(gw) - 2.0,
            e(gh) - 2.0,
            e(12),
            bg,
            alpha,
        );
    }
    {
        let (ox_q, oy_q, ow_q, oh_q) = free_quick_order_rect(has_act, canvas_w);
        let is_hover = hover == Some(Hit::FreeQuickOrder);
        paint_select_box(
            l,
            p,
            scale,
            (e(ox_q), fy(oy_q), e(ow_q), e(oh_q)),
            fr.order_dropdown_open,
            is_hover,
        );
    }

    // Preset options card with icon badges and right-aligned action pills.
    let list_y_i = free_list_y(has_act);
    let list_h = e(presets.len() as i32 * FREE_ROW_H + 4);
    let list_y = fy(list_y_i);
    l.box_fill(left_x, list_y, usable_w, list_h, e(8), p.card_border, 1.0);
    l.box_fill(
        left_x + 1.0,
        list_y + 1.0,
        usable_w - 2.0,
        list_h - 2.0,
        e(7),
        p.card,
        1.0,
    );
    let preset_has_items = |preset: FreePreset| -> bool {
        match preset {
            FreePreset::AllDownloaded => fr.all_items > 0,
            FreePreset::VideosOnly => fr.videos_count > 0,
            FreePreset::DownloadedPeriods => fr.periods_items > 0,
            FreePreset::Keep6Months => fr.keep_6m_items > 0,
            FreePreset::Keep1Year => fr.keep_1y_items > 0,
            FreePreset::CustomPeriods | FreePreset::TargetGb { .. } => true,
        }
    };
    for (idx, preset) in presets.iter().enumerate() {
        let (rx, ry, rw, rh) = free_row_rect_with(has_act, idx, canvas_w);
        let is_hover = hover == Some(Hit::FreePresetRow(*preset));
        let has_items = preset_has_items(*preset);
        if is_hover {
            l.box_fill(
                e(rx) + 2.0,
                fy(ry),
                e(rw) - 4.0,
                e(rh),
                e(6),
                p.btn_hover,
                0.85,
            );
        }
        if idx > 0 {
            l.box_fill(
                left_x + e(56),
                fy(ry),
                usable_w - e(68),
                scale.round().max(1.0),
                0.0,
                p.line,
                0.8,
            );
        }
        // Left 34x34 rounded icon badge.
        let badge_col = if !has_items {
            p.gray
        } else if *preset == FreePreset::AllDownloaded {
            p.green
        } else {
            p.accent
        };
        l.box_fill(
            e(rx + 12),
            fy(ry + 10),
            e(34),
            e(34),
            e(9),
            badge_col,
            if has_items { 0.16 } else { 0.10 },
        );
        // Right action pill.
        let pill_w = 132;
        let (px_p, py_p, pw_p, ph_p) = (rx + rw - pill_w - 12, ry + 14, pill_w, 26);
        if has_items {
            let (p_bg, p_border) = if is_hover {
                (p.accent_btn, p.accent_btn)
            } else {
                (p.btn, p.btn_border)
            };
            l.box_fill(e(px_p), fy(py_p), e(pw_p), e(ph_p), e(13), p_border, 1.0);
            l.box_fill(
                e(px_p) + 1.0,
                fy(py_p) + 1.0,
                e(pw_p) - 2.0,
                e(ph_p) - 2.0,
                e(12),
                p_bg,
                1.0,
            );
        } else {
            l.box_fill(e(px_p), fy(py_p), e(pw_p), e(ph_p), e(13), p.track, 0.5);
        }
    }

    // Recent deletions card (up to 5 restorable sessions).
    let hist_card_y_i = free_hist_card_y(has_act, presets.len());
    if hist_count > 0 {
        let hist_h = e(34 + hist_count as i32 * 34);
        l.box_fill(
            left_x,
            fy(hist_card_y_i),
            usable_w,
            hist_h,
            e(8),
            p.card_border,
            1.0,
        );
        l.box_fill(
            left_x + 1.0,
            fy(hist_card_y_i) + 1.0,
            usable_w - 2.0,
            hist_h - 2.0,
            e(7),
            p.card,
            1.0,
        );
        let (ix, iy, iw, ih) = free_icloud_btn_rect(has_act, presets.len(), canvas_w);
        let ic_hover = hover == Some(Hit::FreeOpenIcloud);
        l.box_fill(e(ix), fy(iy), e(iw), e(ih), e(5), p.btn_border, 1.0);
        l.box_fill(
            e(ix) + 1.0,
            fy(iy) + 1.0,
            e(iw) - 2.0,
            e(ih) - 2.0,
            e(4),
            if ic_hover { p.btn_hover } else { p.btn },
            1.0,
        );
        for idx in 0..hist_count {
            let row_y = hist_card_y_i + 34 + idx as i32 * 34;
            l.box_fill(
                left_x + e(12),
                fy(row_y),
                usable_w - e(24),
                scale.round().max(1.0),
                0.0,
                p.line,
                0.75,
            );
            let (bx, by, bw, bh) =
                free_restore_btn_rect_with(has_act, presets.len(), idx, canvas_w);
            let is_conf = fr.confirm_restore == Some(idx);
            let is_hover = hover == Some(Hit::FreeRestore(idx));
            let (bg, border) = if is_conf {
                (p.amber, p.amber)
            } else {
                (if is_hover { p.btn_hover } else { p.btn }, p.btn_border)
            };
            l.box_fill(e(bx), fy(by), e(bw), e(bh), e(5), border, 1.0);
            l.box_fill(
                e(bx) + 1.0,
                fy(by) + 1.0,
                e(bw) - 2.0,
                e(bh) - 2.0,
                e(4),
                bg,
                1.0,
            );
        }
    }

    let f_hero = Font::new(e(20), true);
    let f_title = Font::new(e(18), true);
    let f_h = Font::new(e(15), true);
    let f_sm = Font::new(e(12), false);
    let f_sm_b = Font::new(e(12), true);
    let f_norm = Font::new(e(13), false);
    let f_bold = Font::new(e(13), true);
    let f_icon = Font::family(e(15), false, "Segoe MDL2 Assets");
    let dc = l.dc;
    unsafe { gdi::GdiFlush() };

    text(
        dc,
        &f_title,
        t(T::LibTabTitulo),
        p.text,
        (left_x, fy(TAB_BAR_H + 8), usable_w - e(228), e(26)),
        Align::Left,
    );
    if let Some(acc) = &fr.active_account {
        let acc_txt = crate::i18n::tf(T::LibTabCuenta, &[("c", acc)]);
        let pill_w = e(220);
        text(
            dc,
            &f_sm_b,
            &acc_txt,
            p.accent,
            (
                left_x + usable_w - pill_w + e(8),
                fy(TAB_BAR_H + 10),
                pill_w - e(16),
                e(24),
            ),
            Align::Center,
        );
    }
    text(
        dc,
        &f_sm,
        t(T::LibTabSub),
        p.secondary,
        (left_x, fy(TAB_BAR_H + 36), usable_w, e(18)),
        Align::Left,
    );

    // 3-step onboarding strip text.
    for (i, key) in [T::LibPaso1, T::LibPaso2, T::LibPaso3].iter().enumerate() {
        let sx = left_x + i as f32 * (step_w + step_gap);
        text(
            dc,
            &f_sm_b,
            &(i + 1).to_string(),
            [255, 255, 255],
            (sx + e(5), strip_y + e(4), e(18), e(18)),
            Align::Center,
        );
        text(
            dc,
            &f_sm_b,
            t(*key),
            p.text,
            (sx + e(28), strip_y, step_w - e(34), e(26)),
            Align::Left,
        );
    }

    text(
        dc,
        &f_sm_b,
        t(T::LibSecResumen),
        p.accent,
        (left_x + e(2), fy(sum_y_i - 18), usable_w, e(16)),
        Align::Left,
    );
    text(
        dc,
        &f_sm_b,
        t(T::LibSecModos),
        p.accent,
        (left_x + e(2), fy(goal_y_i - 18), usable_w, e(16)),
        Align::Left,
    );

    if let (Some(lv), Some(col)) = (&fr.active_release, act_color) {
        let ay = fy(FREE_BASE_Y);
        let right_reserve = if fr.release_can_pause { e(224) } else { e(134) };
        text(
            dc,
            &f_bold,
            &lv.title,
            p.text,
            (
                left_x + e(14),
                ay + e(8),
                usable_w - right_reserve - e(18),
                e(22),
            ),
            Align::Left,
        );
        let r_pct = lv
            .fraction
            .map(|fr_v| format!("{}%", (fr_v.clamp(0.0, 1.0) * 100.0).round() as u32));
        let sub_w = if r_pct.is_some() {
            usable_w - e(78)
        } else {
            usable_w - e(26)
        };
        text(
            dc,
            &f_sm_b,
            &lv.subtitle,
            col,
            (left_x + e(14), ay + e(34), sub_w, e(18)),
            Align::Left,
        );
        if let Some(pct) = &r_pct {
            text(
                dc,
                &f_bold,
                pct,
                col,
                (left_x + usable_w - e(64), ay + e(34), e(52), e(18)),
                Align::Right,
            );
        }
        text(
            dc,
            &f_sm,
            &lv.line,
            p.text,
            (left_x + e(14), ay + e(68), usable_w - e(26), e(18)),
            Align::Left,
        );
        let (ox_b, oy_b, ow_b, oh_b) = free_active_open_rect(canvas_w);
        text(
            dc,
            &f_sm_b,
            t(T::LibTabVerProgreso),
            p.accent_text,
            (e(ox_b), fy(oy_b), e(ow_b), e(oh_b)),
            Align::Center,
        );
        if fr.release_can_pause {
            let (px_b, py_b, pw_b, ph_b) = free_active_pause_rect(canvas_w);
            let lbl = if fr.release_paused {
                t(T::AsReanudar)
            } else {
                t(T::AsPausar)
            };
            text(
                dc,
                &f_sm,
                lbl,
                p.text,
                (e(px_b), fy(py_b), e(pw_b), e(ph_b)),
                Align::Center,
            );
        }
    }

    text(
        dc,
        &f_sm_b,
        t(T::LibTabListo),
        p.secondary,
        (left_x + e(14), sum_y + e(8), usable_w - e(184), e(18)),
        Align::Left,
    );
    if let Some((vd, vt)) = fr.verifying {
        let pct = if vt > 0 {
            (vd as f64 * 100.0 / vt as f64).round() as u64
        } else {
            0
        };
        let vline = crate::i18n::tf(
            T::LibTabVerifInline,
            &[
                ("p", &pct),
                ("d", &crate::i18n::miles(vd as u64)),
                ("t", &crate::i18n::miles(vt as u64)),
            ],
        );
        text(
            dc,
            &f_h,
            &vline,
            p.accent,
            (left_x + e(14), sum_y + e(28), usable_w - e(26), e(24)),
            Align::Left,
        );
    } else if fr.all_items > 0 || fr.protected_items > 0 {
        if fr.all_items > 0 {
            let vp_w = e(156);
            let vp_x = left_x + usable_w - vp_w - e(12);
            let vp_txt = format!(
                "✓ {}",
                crate::i18n::tf(
                    T::LibVerificadosPill,
                    &[("n", &crate::i18n::miles(fr.all_items))]
                )
            );
            text(
                dc,
                &f_sm_b,
                &vp_txt,
                p.green,
                (vp_x + e(6), sum_y + e(10), vp_w - e(12), e(22)),
                Align::Center,
            );
            let bytes_hero = crate::tray::panel::bytes_dec(fr.all_bytes);
            text(
                dc,
                &f_hero,
                &bytes_hero,
                p.green,
                (left_x + e(14), sum_y + e(25), e(160), e(26)),
                Align::Left,
            );
            let hero_sub = crate::i18n::tf(
                T::LibTabListoCifras,
                &[("n", &crate::i18n::miles(fr.all_items)), ("b", &bytes_hero)],
            );
            text(
                dc,
                &f_sm,
                &hero_sub,
                p.secondary,
                (left_x + e(152), sum_y + e(29), usable_w - e(172), e(20)),
                Align::Left,
            );
        } else {
            text(
                dc,
                &f_norm,
                t(T::LibTabNada),
                p.secondary,
                (left_x + e(14), sum_y + e(27), usable_w - e(26), e(22)),
                Align::Left,
            );
        }
        let col_w = (usable_w - e(28)) / 3.0;
        let ph_lbl = format!(
            "{}: {} ({})",
            t(T::AsFiltroFotos),
            crate::i18n::miles(fr.photos_count),
            crate::tray::panel::bytes_dec(fr.photos_bytes)
        );
        let vd_lbl = format!(
            "{}: {} ({})",
            t(T::AsFiltroVideos),
            crate::i18n::miles(fr.videos_count),
            crate::tray::panel::bytes_dec(fr.videos_bytes)
        );
        text(
            dc,
            &f_sm,
            &ph_lbl,
            p.secondary,
            (left_x + e(26), sum_y + e(76), col_w - e(16), e(18)),
            Align::Left,
        );
        text(
            dc,
            &f_sm,
            &vd_lbl,
            p.secondary,
            (left_x + e(26) + col_w, sum_y + e(76), col_w - e(16), e(18)),
            Align::Left,
        );
        if fr.protected_items > 0 {
            let pr_lbl = crate::i18n::tf(
                T::LibTabProtegidos,
                &[
                    ("n", &crate::i18n::miles(fr.protected_items)),
                    ("b", &crate::tray::panel::bytes_dec(fr.protected_bytes)),
                ],
            );
            text(
                dc,
                &f_sm,
                &pr_lbl,
                p.secondary,
                (
                    left_x + e(26) + 2.0 * col_w,
                    sum_y + e(76),
                    col_w - e(12),
                    e(18),
                ),
                Align::Left,
            );
        }
    } else {
        text(
            dc,
            &f_norm,
            t(T::LibTabNada),
            p.secondary,
            (left_x + e(14), sum_y + e(28), usable_w - e(26), e(22)),
            Align::Left,
        );
    }

    // Quick space-goal two-line explained header + controls.
    let goal_text_w = (usable_w - e(326)).max(e(80));
    text(
        dc,
        &f_bold,
        t(T::LibMetaTit),
        p.text,
        (left_x + e(14), fy(goal_y_i + 8), goal_text_w, e(18)),
        Align::Left,
    );
    text(
        dc,
        &f_sm,
        t(T::LibMetaSub),
        p.secondary,
        (left_x + e(14), fy(goal_y_i + 28), goal_text_w, e(16)),
        Align::Left,
    );
    for (i, &gb) in FREE_QUICK_GBS.iter().enumerate() {
        let (gx, gy, gw, gh) = free_quick_goal_rect(has_act, i, canvas_w);
        let is_hover = fr.all_bytes > 0 && hover == Some(Hit::FreeQuickGoal(gb));
        let col = if fr.all_bytes == 0 {
            p.secondary
        } else if is_hover {
            p.accent
        } else {
            p.text
        };
        text(
            dc,
            &f_sm_b,
            &format!("+{gb} GB"),
            col,
            (e(gx), fy(gy), e(gw), e(gh)),
            Align::Center,
        );
    }
    {
        let (ox_q, oy_q, ow_q, oh_q) = free_quick_order_rect(has_act, canvas_w);
        let ord_lbl = if fr.quick_largest_first {
            t(T::LibTabMetaMayor)
        } else {
            t(T::LibTabMetaAntiguo)
        };
        text(
            dc,
            &f_sm_b,
            ord_lbl,
            p.text,
            (e(ox_q + 10), fy(oy_q), e(ow_q - 28), e(oh_q)),
            Align::Left,
        );
    }

    for (idx, preset) in presets.iter().enumerate() {
        let (rx, ry, rw, _rh) = free_row_rect_with(has_act, idx, canvas_w);
        let is_hover = hover == Some(Hit::FreePresetRow(*preset));
        let fmt_badge = |items: u64, bytes: u64| -> (String, bool) {
            if items > 0 {
                (
                    format!(
                        "{} · {} ›",
                        crate::tray::panel::bytes_dec(bytes),
                        crate::i18n::miles(items)
                    ),
                    true,
                )
            } else {
                (t(T::LibTabSinElegibles).into(), false)
            }
        };
        let (glyph, title, sub, (badge, has_items)) = match preset {
            FreePreset::AllDownloaded => (
                "\u{E73E}",
                t(T::LibTabOptDescargado).to_string(),
                t(T::LibTabOptDescargadoSub).to_string(),
                fmt_badge(fr.all_items, fr.all_bytes),
            ),
            FreePreset::VideosOnly => (
                "\u{E714}",
                t(T::LibTabOptVideos).to_string(),
                t(T::LibTabOptVideosSub).to_string(),
                fmt_badge(fr.videos_count, fr.videos_bytes),
            ),
            FreePreset::DownloadedPeriods => (
                "\u{E787}",
                t(T::LibTabOptPeriodos).to_string(),
                crate::i18n::tf(
                    T::LibTabOptPeriodosSub,
                    &[("p", &fr.periods_spec.as_deref().unwrap_or(""))],
                ),
                fmt_badge(fr.periods_items, fr.periods_bytes),
            ),
            FreePreset::Keep6Months => (
                "\u{E823}",
                t(T::LibTabOpt6Meses).to_string(),
                t(T::LibTabOpt6MesesSub).to_string(),
                fmt_badge(fr.keep_6m_items, fr.keep_6m_bytes),
            ),
            FreePreset::Keep1Year => (
                "\u{E787}",
                t(T::LibTabOpt1Anio).to_string(),
                t(T::LibTabOpt1AnioSub).to_string(),
                fmt_badge(fr.keep_1y_items, fr.keep_1y_bytes),
            ),
            FreePreset::CustomPeriods | FreePreset::TargetGb { .. } => (
                "\u{E713}",
                t(T::LibTabOptPersonal).to_string(),
                t(T::LibTabOptPersonalSub).to_string(),
                (t(T::LibElegirPill).to_string(), true),
            ),
        };
        let icon_col = if !has_items {
            p.secondary
        } else if *preset == FreePreset::AllDownloaded {
            p.green
        } else {
            p.accent
        };
        text(
            dc,
            &f_icon,
            glyph,
            icon_col,
            (e(rx + 12), fy(ry + 10), e(34), e(34)),
            Align::Center,
        );
        let pill_w = 132;
        let mid_w = e(rw - 56 - pill_w - 22);
        text(
            dc,
            &f_bold,
            &title,
            if has_items { p.text } else { p.secondary },
            (e(rx + 56), fy(ry + 8), mid_w, e(19)),
            Align::Left,
        );
        text(
            dc,
            &f_sm,
            &sub,
            p.secondary,
            (e(rx + 56), fy(ry + 28), mid_w, e(17)),
            Align::Left,
        );
        let pill_col = if !has_items {
            p.secondary
        } else if is_hover {
            p.accent_text
        } else {
            p.accent
        };
        text(
            dc,
            if has_items { &f_sm_b } else { &f_sm },
            &badge,
            pill_col,
            (e(rx + rw - pill_w - 12), fy(ry + 14), e(pill_w), e(26)),
            Align::Center,
        );
    }

    let sec_y_i = if hist_count > 0 {
        text(
            dc,
            &f_sm_b,
            t(T::LibSecHistorial),
            p.accent,
            (left_x + e(2), fy(hist_card_y_i - 18), usable_w, e(16)),
            Align::Left,
        );
        text(
            dc,
            &f_sm_b,
            t(T::LibTabHistorial),
            p.secondary,
            (
                left_x + e(14),
                fy(hist_card_y_i + 8),
                usable_w - e(150),
                e(18),
            ),
            Align::Left,
        );
        let (ix, iy, iw, ih) = free_icloud_btn_rect(has_act, presets.len(), canvas_w);
        text(
            dc,
            &f_sm_b,
            t(T::LibTabAbrirIcloud),
            p.accent,
            (e(ix), fy(iy), e(iw), e(ih)),
            Align::Center,
        );
        let today = chrono::Utc::now().date_naive();
        for (idx, sess) in fr.recent_deletions.iter().take(hist_count).enumerate() {
            let (bx, by, bw, bh) =
                free_restore_btn_rect_with(has_act, presets.len(), idx, canvas_w);
            let date_short = sess.deleted_at.get(..10).unwrap_or(&sess.deleted_at);
            let days_left = chrono::NaiveDate::parse_from_str(date_short, "%Y-%m-%d")
                .ok()
                .map(|d| (30 - (today - d).num_days()).clamp(0, 30));
            let urgent = days_left.is_some_and(|d| d <= 7);
            let suffix = days_left
                .map(|d| {
                    format!(
                        " · {}",
                        crate::i18n::tf(T::LibTabDiasRestantes, &[("d", &d)])
                    )
                })
                .unwrap_or_default();
            let line = format!(
                "{date_short}   ·   {}   ·   {}{suffix}",
                crate::tray::panel::bytes_dec(sess.bytes),
                crate::i18n::miles(sess.items),
            );
            text(
                dc,
                &f_sm,
                &line,
                if urgent { p.orange } else { p.text },
                (left_x + e(14), fy(by), usable_w - e(126), e(bh)),
                Align::Left,
            );
            let is_conf = fr.confirm_restore == Some(idx);
            let label = if is_conf {
                t(T::LibTabRestaurarConf)
            } else {
                t(T::LibTabRestaurar)
            };
            let color = if is_conf { [255, 255, 255] } else { p.text };
            text(
                dc,
                &f_sm_b,
                label,
                color,
                (e(bx), fy(by), e(bw), e(bh)),
                Align::Center,
            );
        }
        hist_card_y_i + 34 + hist_count as i32 * 34 + 12
    } else {
        list_y_i + presets.len() as i32 * FREE_ROW_H + 16
    };
    // Reassuring green-striped safety callout card.
    l.box_fill(
        left_x,
        fy(sec_y_i),
        usable_w,
        e(44),
        e(8),
        p.card_border,
        1.0,
    );
    l.box_fill(
        left_x + 1.0,
        fy(sec_y_i) + 1.0,
        usable_w - 2.0,
        e(42),
        e(7),
        p.card,
        1.0,
    );
    l.box_fill(
        left_x + 1.0,
        fy(sec_y_i) + e(6),
        e(4),
        e(32),
        e(2),
        p.green,
        1.0,
    );
    paint_checkmark_small(l, left_x + e(12), fy(sec_y_i) + e(15), e(14), p.green);
    let dc = l.dc;
    unsafe { gdi::GdiFlush() };
    wrapped_text(
        dc,
        &f_sm,
        t(T::LibTabSeguridad),
        p.secondary,
        (left_x + e(32), fy(sec_y_i + 6), usable_w - e(44), e(34)),
    );

    if max_sc > 0 {
        let track = (
            ox + cw - P + 2,
            TAB_BAR_H + 8,
            12,
            (footer_y - TAB_BAR_H - 16).max(24),
        );
        let view_h = (footer_y - TAB_BAR_H) as f32;
        let total_h =
            (free_content_bottom_with(has_act, presets.len(), hist_count) - TAB_BAR_H) as f32;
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

    // Paint footer LAST so scrolled content cleanly clips behind it.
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
    for (idx, hit, primary) in [
        (0, Hit::FreeOpenWizard, true),
        (1, Hit::FreeVerifyAll, false),
        (2, Hit::FreeVerifyFolder, false),
        (3, Hit::FreeViewDeleted, false),
    ] {
        let (bx, by, bw, bh) = free_footer_rect(idx, canvas_w, canvas_h);
        let is_hover = hover == Some(hit);
        let (bg, border) = if primary {
            (
                if is_hover {
                    p.accent_btn_hover
                } else {
                    p.accent_btn
                },
                p.accent_btn,
            )
        } else {
            (if is_hover { p.btn_hover } else { p.btn }, p.btn_border)
        };
        l.box_fill(e(bx), e(by), e(bw), e(bh), e(4), border, 1.0);
        l.box_fill(
            e(bx) + 1.0,
            e(by) + 1.0,
            e(bw) - 2.0,
            e(bh) - 2.0,
            e(3),
            bg,
            1.0,
        );
    }
    let dc = l.dc;
    unsafe { gdi::GdiFlush() };
    let labels = [
        (0, t(T::LibTabAbrirAsistente), true, p.accent_text),
        (1, t(T::LibTabVerificar), false, p.text),
        (2, t(T::LibTabVerificarOtra), false, p.text),
        (
            3,
            t(T::LibTabBorrados),
            false,
            if fr.has_deleted_csv {
                p.text
            } else {
                p.secondary
            },
        ),
    ];
    for (idx, label, primary, color) in labels {
        let (bx, by, bw, bh) = free_footer_rect(idx, canvas_w, canvas_h);
        let font = if primary { &f_bold } else { &f_norm };
        text(
            dc,
            font,
            label,
            color,
            (e(bx), e(by), e(bw), e(bh)),
            Align::Center,
        );
    }

    if fr.order_dropdown_open {
        let opts = vec![
            t(T::LibTabMetaMayor).to_string(),
            t(T::LibTabMetaAntiguo).to_string(),
        ];
        let sel_idx = usize::from(!fr.quick_largest_first);
        let hov_idx = match hover {
            Some(Hit::FreeOrderOption(i)) => Some(i),
            _ => None,
        };
        paint_dropdown_popup(
            l,
            p,
            dark,
            scale,
            free_order_menu_rect(fr, canvas_w, canvas_h),
            &opts,
            sel_idx,
            hov_idx,
        );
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
    l.box_fill(x, y, w, h, e(6), border, 1.0);
    l.box_fill(
        x + inset,
        y + inset,
        w - 2.0 * inset,
        h - 2.0 * inset,
        e(5),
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
        e(8),
        [0, 0, 0],
        if dark { 0.45 } else { 0.18 },
    );
    l.box_fill(
        e(mx),
        e(my + 2),
        e(mw),
        e(mh),
        e(8),
        [0, 0, 0],
        if dark { 0.28 } else { 0.10 },
    );
    let surface = if dark { [48, 56, 66] } else { [255, 255, 255] };
    l.box_fill(e(mx), e(my), e(mw), e(mh), e(7), p.accent, 0.9);
    l.box_fill(
        e(mx) + 1.0,
        e(my) + 1.0,
        e(mw) - 2.0,
        e(mh) - 2.0,
        e(6),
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
                e(5),
                p.btn_hover,
                1.0,
            );
        } else if is_sel {
            l.box_fill(
                e(mx + 4),
                e(oy),
                e(mw - 8),
                e(DROPDOWN_ITEM_H),
                e(5),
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
    l.box_fill(left_x, c1_y, usable_w, c1_h, e(8), p.card_border, 1.0);
    l.box_fill(
        left_x + 1.0,
        c1_y + 1.0,
        usable_w - 2.0,
        c1_h - 2.0,
        e(7),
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
                e(6),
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
    l.box_fill(left_x, c2_y, usable_w, c2_h, e(8), p.card_border, 1.0);
    l.box_fill(
        left_x + 1.0,
        c2_y + 1.0,
        usable_w - 2.0,
        c2_h - 2.0,
        e(7),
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
        l.box_fill(e(px), sy(py), e(pw), e(ph), e(7), border, 1.0);
        if active {
            l.box_fill(
                e(px) + inset,
                sy(py) + inset,
                e(pw) - 2.0 * inset,
                e(ph) - 2.0 * inset,
                e(6),
                p.card,
                1.0,
            );
            l.box_fill(
                e(px) + inset,
                sy(py) + inset,
                e(pw) - 2.0 * inset,
                e(ph) - 2.0 * inset,
                e(6),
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
                e(6),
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
        l.box_fill(e(ix), sy(iy), e(iw), e(ih), e(5), border, 1.0);
        let inset = if s.periods_focused { 2.0 } else { 1.0 };
        l.box_fill(
            e(ix) + inset,
            sy(iy) + inset,
            e(iw) - 2.0 * inset,
            e(ih) - 2.0 * inset,
            e(4),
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
            l.box_fill(e(cx), sy(cy), e(cw), e(ch), e(4), p.accent_btn, 1.0);
            l.box_fill(
                e(cx) + 1.0,
                sy(cy) + 1.0,
                e(cw) - 2.0,
                e(ch) - 2.0,
                e(3),
                bg,
                1.0,
            );
            for i in 0..4 {
                let (qx, qy, qw, qh) = settings_period_quick_rect(i, canvas_w);
                let is_hover = hover == Some(Hit::SetPeriodQuick(i));
                let bg = if is_hover { p.btn_hover } else { p.btn };
                l.box_fill(e(qx), sy(qy), e(qw), e(qh), e(4), p.btn_border, 1.0);
                l.box_fill(
                    e(qx) + 1.0,
                    sy(qy) + 1.0,
                    e(qw) - 2.0,
                    e(qh) - 2.0,
                    e(3),
                    bg,
                    1.0,
                );
            }
        } else {
            let (cx, cy, cw, ch) = settings_check_now_rect(true, canvas_w);
            let is_hover = hover == Some(Hit::SetCheckNow);
            let bg = if is_hover { p.btn_hover } else { p.btn };
            l.box_fill(e(cx), sy(cy), e(cw), e(ch), e(4), p.btn_border, 1.0);
            l.box_fill(
                e(cx) + 1.0,
                sy(cy) + 1.0,
                e(cw) - 2.0,
                e(ch) - 2.0,
                e(3),
                bg,
                1.0,
            );
            if let Some(ey) = s.expanded_year {
                let (bx, by, bw, bh) = settings_back_years_rect(canvas_w);
                let is_hover = hover == Some(Hit::SetBackToYears);
                let bg = if is_hover { p.btn_hover } else { p.btn };
                l.box_fill(e(bx), sy(by), e(bw), e(bh), e(4), p.btn_border, 1.0);
                l.box_fill(
                    e(bx) + 1.0,
                    sy(by) + 1.0,
                    e(bw) - 2.0,
                    e(bh) - 2.0,
                    e(3),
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
                    l.box_fill(e(mx), sy(my), e(mw), e(mh), e(4), border, 1.0);
                    l.box_fill(
                        e(mx) + 1.0,
                        sy(my) + 1.0,
                        e(mw) - 2.0,
                        e(mh) - 2.0,
                        e(3),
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
                    l.box_fill(e(yx), sy(yy), e(yw), e(yh), e(4), border, 1.0);
                    l.box_fill(
                        e(yx) + 1.0,
                        sy(yy) + 1.0,
                        e(yw) - 2.0,
                        e(yh) - 2.0,
                        e(3),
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
    l.box_fill(left_x, c3_y, usable_w, c3_h, e(8), p.card_border, 1.0);
    l.box_fill(
        left_x + 1.0,
        c3_y + 1.0,
        usable_w - 2.0,
        c3_h - 2.0,
        e(7),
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
                e(6),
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
    l.box_fill(left_x, c4_y, usable_w, c4_h, e(8), p.card_border, 1.0);
    l.box_fill(
        left_x + 1.0,
        c4_y + 1.0,
        usable_w - 2.0,
        c4_h - 2.0,
        e(7),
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
                e(6),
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
                e(6),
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

    let f_title = Font::new(e(18), true);
    let f_xs = Font::new(e(11), false);
    let f_sm = Font::new(e(12), false);
    let f_sm_b = Font::new(e(12), true);
    let f_norm = Font::new(e(13), false);
    let f_bold = Font::new(e(13), true);
    let f_mono = Font::family(e(12), false, "Consolas");
    let dc = l.dc;
    unsafe { gdi::GdiFlush() };

    text(
        dc,
        &f_title,
        t(T::AjustesTitulo),
        p.text,
        (left_x, sy(TAB_BAR_H + 8), usable_w - e(180), e(26)),
        Align::Left,
    );
    if s.dirty && !s.saved_flash {
        text(
            dc,
            &f_sm_b,
            &format!("● {}", t(T::AjustesSinGuardar)),
            p.orange,
            (
                left_x + usable_w - e(190),
                sy(TAB_BAR_H + 12),
                e(190),
                e(20),
            ),
            Align::Right,
        );
    }
    if let Some(err) = &s.save_error {
        text(
            dc,
            &f_sm_b,
            err,
            p.red,
            (left_x, sy(TAB_BAR_H + 34), usable_w, e(18)),
            Align::Left,
        );
    } else {
        text(
            dc,
            &f_sm,
            t(T::AjustesSub),
            p.secondary,
            (left_x, sy(TAB_BAR_H + 34), usable_w, e(18)),
            Align::Left,
        );
    }

    // Section headers above each of the 4 cards.
    text(
        dc,
        &f_sm_b,
        t(T::AjustesSecSync),
        p.accent,
        (left_x + e(2), sy(SET_SYNC_Y - 18), usable_w, e(16)),
        Align::Left,
    );
    text(
        dc,
        &f_sm_b,
        t(T::AjustesSecAlcance),
        p.accent,
        (left_x + e(2), sy(SET_SCOPE_Y - 18), usable_w, e(16)),
        Align::Left,
    );
    text(
        dc,
        &f_sm_b,
        t(T::AjustesSecAlmacen),
        p.accent,
        (
            left_x + e(2),
            sy(settings_storage_card_y(s.use_periods) - 18),
            usable_w,
            e(16),
        ),
        Align::Left,
    );
    text(
        dc,
        &f_sm_b,
        t(T::AjustesSecApp),
        p.accent,
        (
            left_x + e(2),
            sy(settings_app_card_y(s.use_periods) - 18),
            usable_w,
            e(16),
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
            if s.auto_check { p.green } else { p.orange },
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
            if s.auto_save { p.green } else { p.orange },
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
            (e(rx + 12), sy(ry + 6), e(rw - 182), e(18)),
            Align::Left,
        );
        text(
            dc,
            &f_xs,
            desc,
            p.secondary,
            (e(rx + 12), sy(ry + 25), e(rw - 182), e(15)),
            Align::Left,
        );
        text(
            dc,
            &f_bold,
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
                    let label = format!("{} ({total})", names[(m - 1) as usize]);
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
                        format!("{yr} ({total})")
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
                p.green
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
                p.orange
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
                p.green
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
            (e(rx + 12), sy(ry + 6), e(rw - 182), e(18)),
            Align::Left,
        );
        text(
            dc,
            &f_xs,
            desc,
            p.secondary,
            (e(rx + 12), sy(ry + 25), e(rw - 182), e(15)),
            Align::Left,
        );
        text(
            dc,
            &f_bold,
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
            (e(rx + 12), sy(ry + 6), e(rw - 182), e(18)),
            Align::Left,
        );
        text(
            dc,
            &f_xs,
            desc,
            p.secondary,
            (e(rx + 12), sy(ry + 25), e(rw - 182), e(15)),
            Align::Left,
        );
        text(
            dc,
            &f_bold,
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
            (e(rx + 12), sy(ry + 6), e(rw - 156), e(18)),
            Align::Left,
        );
        text(
            dc,
            &f_xs,
            desc,
            p.secondary,
            (e(rx + 12), sy(ry + 25), e(rw - 156), e(15)),
            Align::Left,
        );
        let st_lbl = if on { t(T::AjustesSi) } else { t(T::AjustesNo) };
        let st_col = if on { p.green } else { p.secondary };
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

    // Paint footer LAST so scrolled content cleanly clips behind it (top bar is painted after us).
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
    for (idx, hit, primary) in [(0, Hit::SettingsSave, true), (1, Hit::SettingsReset, false)] {
        let (bx, by, bw, bh) = settings_footer_rect(idx, canvas_w, canvas_h);
        let is_hover = hover == Some(hit);
        let (bg, border) = if primary {
            (
                if is_hover {
                    p.accent_btn_hover
                } else {
                    p.accent_btn
                },
                p.accent_btn,
            )
        } else {
            (if is_hover { p.btn_hover } else { p.btn }, p.btn_border)
        };
        l.box_fill(e(bx), e(by), e(bw), e(bh), e(4), border, 1.0);
        l.box_fill(
            e(bx) + 1.0,
            e(by) + 1.0,
            e(bw) - 2.0,
            e(bh) - 2.0,
            e(3),
            bg,
            1.0,
        );
    }
    let dc = l.dc;
    unsafe { gdi::GdiFlush() };
    let save_label = if s.saved_flash {
        t(T::BotAjustesGuardados).to_string()
    } else if s.dirty {
        format!("● {}", t(T::BotGuardarAjustes))
    } else {
        t(T::BotGuardarAjustes).to_string()
    };
    let (bx0, by0, bw0, bh0) = settings_footer_rect(0, canvas_w, canvas_h);
    text(
        dc,
        &f_bold,
        &save_label,
        p.accent_text,
        (e(bx0), e(by0), e(bw0), e(bh0)),
        Align::Center,
    );
    let (bx1, by1, bw1, bh1) = settings_footer_rect(1, canvas_w, canvas_h);
    text(
        dc,
        &f_norm,
        t(T::BotRestablecer),
        p.text,
        (e(bx1), e(by1), e(bw1), e(bh1)),
        Align::Center,
    );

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
    let p = if dark { &DARK } else { &LIGHT };
    let e = |x: i32| x as f32 * scale;
    let (w, h) = (l.width as f32, l.height as f32);
    let canvas_w = (w / scale).round() as i32;
    let canvas_h = (h / scale).round() as i32;
    let (ox, cw) = desktop_bounds(canvas_w);
    let left_x = e(ox + P);
    let usable_w = e(cw - 2 * P);
    let footer_y = canvas_h - FOOTER_HEIGHT;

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

    // About card.
    let c1_y = e(TAB_BAR_H + 14);
    let c1_h = e(96);
    l.box_fill(left_x, c1_y, usable_w, c1_h, e(8), p.card_border, 1.0);
    l.box_fill(
        left_x + 1.0,
        c1_y + 1.0,
        usable_w - 2.0,
        c1_h - 2.0,
        e(7),
        p.card,
        1.0,
    );

    // Interactive "Find the right tab" guide card.
    let c2_y = e(TAB_BAR_H + 122);
    let c2_h = e(282);
    l.box_fill(left_x, c2_y, usable_w, c2_h, e(8), p.card_border, 1.0);
    l.box_fill(
        left_x + 1.0,
        c2_y + 1.0,
        usable_w - 2.0,
        c2_h - 2.0,
        e(7),
        p.card,
        1.0,
    );
    for (idx, &(target_tab, _)) in HELP_TABS.iter().enumerate() {
        let (rx, ry, rw, rh) = help_step_row_rect(idx, canvas_w);
        let is_hov = hover == Some(Hit::HelpJumpTab(target_tab));
        let row_bg = if is_hov { p.btn_hover } else { p.bg };
        let row_border = if is_hov { p.accent } else { p.line };
        l.box_fill(e(rx), e(ry), e(rw), e(rh), e(6), row_border, 0.9);
        l.box_fill(
            e(rx) + 1.0,
            e(ry) + 1.0,
            e(rw) - 2.0,
            e(rh) - 2.0,
            e(5),
            row_bg,
            1.0,
        );
        l.box_fill(
            e(rx + 8),
            e(ry + 9),
            e(82),
            e(26),
            e(5),
            p.accent_btn,
            if is_hov { 1.0 } else { 0.88 },
        );
    }

    // Footer button: Open photos folder.
    let (bx, by, bw, bh) = help_footer_rect(canvas_w, canvas_h);
    let is_hover = hover == Some(Hit::HelpOpenFolder);
    let bg = if is_hover { p.btn_hover } else { p.btn };
    l.box_fill(e(bx), e(by), e(bw), e(bh), e(4), p.btn_border, 1.0);
    l.box_fill(
        e(bx) + 1.0,
        e(by) + 1.0,
        e(bw) - 2.0,
        e(bh) - 2.0,
        e(3),
        bg,
        1.0,
    );

    let f_name = Font::new(e(15), true);
    let f_bold = Font::new(e(12), true);
    let f_norm = Font::new(e(13), false);
    let f_sm = Font::new(e(12), false);
    let dc = l.dc;
    unsafe { gdi::GdiFlush() };

    let pad = e(14);
    let inner_w = usable_w - 2.0 * pad;
    let title = format!("{} (v{})", t(T::AyudaTitulo), env!("CARGO_PKG_VERSION"));
    text(
        dc,
        &f_name,
        &title,
        p.text,
        (left_x + pad, c1_y + e(10), inner_w, e(22)),
        Align::Left,
    );
    wrapped_text(
        dc,
        &f_norm,
        t(T::AyudaDesc),
        p.secondary,
        (left_x + pad, c1_y + e(38), inner_w, e(52)),
    );

    text(
        dc,
        &f_name,
        t(T::AyudaComoTitulo),
        p.text,
        (left_x + pad, c2_y + e(10), inner_w, e(22)),
        Align::Left,
    );
    for (index, &(target_tab, action)) in HELP_TABS.iter().enumerate() {
        let (rx, ry, rw, rh) = help_step_row_rect(index, canvas_w);
        text(
            dc,
            &f_bold,
            target_tab.label(),
            p.accent_text,
            (e(rx + 8), e(ry + 9), e(82), e(26)),
            Align::Center,
        );
        wrapped_text(
            dc,
            &f_sm,
            t(action),
            p.text,
            (e(rx + 100), e(ry + 5), e(rw - 166), e(36)),
        );
        text(
            dc,
            &f_bold,
            t(T::AyudaIr),
            p.accent,
            (e(rx + rw - 62), e(ry), e(54), e(rh)),
            Align::Right,
        );
    }
    wrapped_text(
        dc,
        &f_sm,
        t(T::AyudaAdp),
        p.secondary,
        (left_x + pad, c2_y + e(236), inner_w, e(36)),
    );

    text(
        dc,
        &f_norm,
        t(T::BotCarpeta),
        p.text,
        (e(bx), e(by), e(bw), e(bh)),
        Align::Center,
    );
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
        p.green
    } else {
        p.text
    }
}

fn paint_logs_body(l: &mut Canvas, logs: &LogsView, dark: bool, scale: f32, hover: Option<Hit>) {
    let p = if dark { &DARK } else { &LIGHT };
    let e = |x: i32| x as f32 * scale;
    let (w, h) = (l.width as f32, l.height as f32);
    let canvas_w = (w / scale).round() as i32;
    let canvas_h = (h / scale).round() as i32;
    let (ox, cw) = desktop_bounds(canvas_w);
    let left_x = e(ox + P);
    let usable_w = e(cw - 2 * P);
    let footer_y = canvas_h - FOOTER_HEIGHT;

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

    // Source toggle pills (App | iCloud).
    for src in [LogSource::App, LogSource::Bridge, LogSource::Summary] {
        let (sx, sy, sw, sh) = logs_source_rect(src, canvas_w);
        let is_active = logs.source == src;
        let is_hover = hover == Some(Hit::LogsSource(src));
        let (bg, border) = if is_active {
            (p.accent_btn, p.accent_btn)
        } else {
            (if is_hover { p.btn_hover } else { p.btn }, p.btn_border)
        };
        l.box_fill(e(sx), e(sy), e(sw), e(sh), e(5), border, 1.0);
        l.box_fill(
            e(sx) + 1.0,
            e(sy) + 1.0,
            e(sw) - 2.0,
            e(sh) - 2.0,
            e(4),
            bg,
            1.0,
        );
    }

    // Log viewer card (stretches dynamically with window height).
    let card_h_i = (footer_y - 12 - LOGS_CARD_TOP).max(40);
    let card_y = e(LOGS_CARD_TOP);
    let card_h = e(card_h_i);
    l.box_fill(left_x, card_y, usable_w, card_h, e(8), p.card_border, 1.0);
    l.box_fill(
        left_x + 1.0,
        card_y + 1.0,
        usable_w - 2.0,
        card_h - 2.0,
        e(7),
        p.card,
        1.0,
    );

    // Scrollbar track & thumb when content overflows.
    let visible = logs_visible_lines(canvas_h);
    let total = logs.lines.len();
    let max_scroll = total.saturating_sub(visible);
    let scroll = logs.scroll.min(max_scroll);
    if total > visible {
        let track = (
            ox + cw - P - 14,
            LOGS_CARD_TOP + 8,
            12,
            (card_h_i - 16).max(24),
        );
        let ratio = if max_scroll == 0 {
            1.0
        } else {
            1.0 - (scroll as f32 / max_scroll as f32)
        };
        paint_scrollbar(
            l,
            p,
            scale,
            track,
            visible as f32 / total as f32,
            ratio,
            hover == Some(Hit::Scrollbar),
        );
    }

    // Footer buttons: Refresh | Copy | Export .zip | Open folder | Clear.
    let btns = [
        (0, Hit::LogsRefresh, true),
        (1, Hit::LogsCopy, false),
        (2, Hit::LogsExportZip, false),
        (3, Hit::LogsOpenFolder, false),
        (4, Hit::LogsClear, false),
    ];
    for (idx, hit, primary) in btns {
        let (bx, by, bw, bh) = logs_footer_rect(idx, canvas_w, canvas_h);
        let is_hover = hover == Some(hit);
        let (bg, border) = if primary {
            (
                if is_hover {
                    p.accent_btn_hover
                } else {
                    p.accent_btn
                },
                p.accent_btn,
            )
        } else {
            (if is_hover { p.btn_hover } else { p.btn }, p.btn_border)
        };
        l.box_fill(e(bx), e(by), e(bw), e(bh), e(4), border, 1.0);
        l.box_fill(
            e(bx) + 1.0,
            e(by) + 1.0,
            e(bw) - 2.0,
            e(bh) - 2.0,
            e(3),
            bg,
            1.0,
        );
    }

    let f_title = Font::new(e(18), true);
    let f_sm = Font::new(e(12), false);
    let f_norm = Font::new(e(13), false);
    let f_bold = Font::new(e(13), true);
    let f_mono = Font::family(e(12), false, "Consolas");
    let dc = l.dc;
    unsafe { gdi::GdiFlush() };

    text(
        dc,
        &f_title,
        t(T::LogsTitulo),
        p.text,
        (
            left_x,
            e(TAB_BAR_H + 8),
            (usable_w - e(164)).max(e(100)),
            e(26),
        ),
        Align::Left,
    );
    let src_sub = match logs.source {
        LogSource::Summary => t(T::SummaryDescription),
        LogSource::App => t(T::LogsSubApp),
        LogSource::Bridge => t(T::LogsSubPuente),
    };
    text(
        dc,
        &f_sm,
        src_sub,
        p.secondary,
        (left_x, e(TAB_BAR_H + 34), usable_w, e(16)),
        Align::Left,
    );
    let path_str = match logs.source {
        LogSource::Summary => "",
        _ => logs.path.as_deref().unwrap_or_else(|| t(T::LogsSinArchivo)),
    };
    let count_str = crate::i18n::tf(T::LogsLineas, &[("n", &total)]);
    text(
        dc,
        &f_sm,
        path_str,
        p.secondary,
        (left_x, e(TAB_BAR_H + 54), usable_w - e(100), e(16)),
        Align::Left,
    );
    text(
        dc,
        &f_bold,
        &count_str,
        p.accent,
        (left_x + usable_w - e(96), e(TAB_BAR_H + 54), e(96), e(16)),
        Align::Right,
    );

    for src in [LogSource::App, LogSource::Bridge, LogSource::Summary] {
        let (sx, sy, sw, sh) = logs_source_rect(src, canvas_w);
        let is_active = logs.source == src;
        let label = match src {
            LogSource::Summary => t(T::SummaryLabel),
            LogSource::App => t(T::LogsFuenteApp),
            LogSource::Bridge => t(T::LogsFuentePuente),
        };
        let (font, color) = if is_active {
            (&f_bold, p.accent_text)
        } else {
            (&f_norm, p.text)
        };
        text(
            dc,
            font,
            label,
            color,
            (e(sx), e(sy), e(sw), e(sh)),
            Align::Center,
        );
    }

    let inner_x = left_x + e(12);
    let inner_w = usable_w - e(28);
    if logs.lines.is_empty() {
        text(
            dc,
            &f_norm,
            t(T::LogsVacio),
            p.secondary,
            (inner_x, card_y + e(12), inner_w, e(24)),
            Align::Left,
        );
    } else {
        let end = total.saturating_sub(scroll);
        let start = end.saturating_sub(visible);
        for (row, line) in logs.lines[start..end].iter().enumerate() {
            let ly = card_y + e(10 + row as i32 * LOGS_LINE_H);
            let color = log_line_color(line, p);
            text(
                dc,
                &f_mono,
                line,
                color,
                (inner_x, ly, inner_w, e(LOGS_LINE_H)),
                Align::Left,
            );
        }
    }

    let copy_label = if logs.copied {
        t(T::BotLogsCopiados)
    } else {
        t(T::BotCopiarLogs)
    };
    let copy_color = if logs.copied {
        p.green
    } else if logs.lines.is_empty() {
        p.secondary
    } else {
        p.text
    };
    let exp_label = if logs.exported {
        t(T::BotDiagExportado)
    } else {
        t(T::BotExportarDiag)
    };
    let exp_color = if logs.exported { p.green } else { p.text };
    let labels = [
        (0, t(T::BotActualizar), true, p.accent_text),
        (1, copy_label, false, copy_color),
        (2, exp_label, false, exp_color),
        (3, t(T::BotCarpeta), false, p.text),
        (
            4,
            t(T::BotLimpiarLogs),
            false,
            if logs.lines.is_empty() {
                p.secondary
            } else {
                p.red
            },
        ),
    ];
    for (idx, label, primary, color) in labels {
        let (bx, by, bw, bh) = logs_footer_rect(idx, canvas_w, canvas_h);
        let font = if primary { &f_bold } else { &f_norm };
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

#[allow(clippy::too_many_arguments)]
fn paint_backup_body(
    l: &mut Canvas,
    v: &View,
    dark: bool,
    scale: f32,
    hover: Option<Hit>,
    pulse: f32,
    top_offset: i32,
    accounts: Option<&AccountsView>,
    _settings: Option<&SettingsView>,
    free: Option<&FreeSpaceView>,
) {
    let p = if dark { &DARK } else { &LIGHT };
    let e = |x: i32| x as f32 * scale;
    let (w, h) = (l.width as f32, l.height as f32);
    let canvas_w = (w / scale).round() as i32;
    let canvas_h = (h / scale).round() as i32;
    let disp = footer(v);
    let min_h = disp.height + top_offset;
    let eff_h = canvas_h.max(min_h);
    let footer_y = eff_h - FOOTER_HEIGHT;
    let is_desktop = top_offset > 0;
    let (ox, cw) = if is_desktop {
        desktop_bounds(canvas_w)
    } else {
        content_bounds(canvas_w)
    };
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
    let f_hero = Font::new(e(24), true);
    let f_kpi = Font::new(e(19), true);
    let f_title = Font::new(e(19), true);
    let f_name = Font::new(e(14), true);
    let f_btn = Font::new(e(13), true);
    let f_norm = Font::new(e(13), false);
    let f_sm = Font::new(e(12), false);
    let f_sm_b = Font::new(e(12), true);
    let f_icon = Font::family(e(14), false, "Segoe MDL2 Assets");

    let release_color = v.release.as_ref().map(|lv| match lv.tone {
        ReleaseTone::Active => p.amber,
        ReleaseTone::Done => p.green,
        ReleaseTone::Problem => p.orange,
    });
    let pad = e(14);
    let pct_str = v
        .fraction
        .map(|fr| format!("{}%", (fr.clamp(0.0, 1.0) * 100.0).round() as u32));

    if is_desktop {
        // ---- Desktop Bento Dashboard (Donezo / Analytics inspired) ----
        // Row 1: 3 Bento KPI Cards.
        let (k0x, k0y, k0w, k0h) = backup_kpi_rect(0, canvas_w);
        l.box_fill(e(k0x), e(k0y), e(k0w), e(k0h), e(12), p.accent_btn, 1.0);
        // Subtle inner highlight ring on top-right badge & bottom pill.
        l.box_fill(
            e(k0x + k0w - 40),
            e(k0y + 12),
            e(28),
            e(28),
            e(14),
            [255, 255, 255],
            0.18,
        );
        l.box_fill(
            e(k0x + 12),
            e(k0y + k0h - 30),
            e(k0w - 24),
            e(20),
            e(10),
            [255, 255, 255],
            0.16,
        );

        let (k1x, k1y, k1w, k1h) = backup_kpi_rect(1, canvas_w);
        l.box_fill(e(k1x), e(k1y), e(k1w), e(k1h), e(12), p.card_border, 1.0);
        l.box_fill(
            e(k1x) + 1.0,
            e(k1y) + 1.0,
            e(k1w) - 2.0,
            e(k1h) - 2.0,
            e(11),
            p.card,
            1.0,
        );
        l.box_fill(
            e(k1x + k1w - 40),
            e(k1y + 12),
            e(28),
            e(28),
            e(14),
            p.accent_btn,
            if dark { 0.22 } else { 0.12 },
        );

        let (k2x, k2y, k2w, k2h) = backup_kpi_rect(2, canvas_w);
        let free_hov = hover == Some(Hit::BackupFreeKpi);
        l.box_fill(
            e(k2x),
            e(k2y),
            e(k2w),
            e(k2h),
            e(12),
            if free_hov { p.accent } else { p.card_border },
            1.0,
        );
        l.box_fill(
            e(k2x) + 1.0,
            e(k2y) + 1.0,
            e(k2w) - 2.0,
            e(k2h) - 2.0,
            e(11),
            if free_hov { p.btn_hover } else { p.card },
            1.0,
        );
        l.box_fill(
            e(k2x + k2w - 40),
            e(k2y + 12),
            e(28),
            e(28),
            e(14),
            if free_hov { p.accent_btn } else { p.track },
            if free_hov { 1.0 } else { 0.65 },
        );

        // Row 2: Main Sync Progress & 2x2 Telemetry Bento Card.
        let main_y = e(TAB_BAR_H + 182);
        let main_h = e(196);
        l.box_fill(left_x, main_y, usable_w, main_h, e(12), p.card_border, 1.0);
        l.box_fill(
            left_x + 1.0,
            main_y + 1.0,
            usable_w - 2.0,
            main_h - 2.0,
            e(11),
            p.card,
            1.0,
        );
        if pct_str.is_some() {
            l.box_fill(
                left_x + usable_w - e(72),
                main_y + e(14),
                e(56),
                e(24),
                e(12),
                p.accent_btn,
                if dark { 0.24 } else { 0.12 },
            );
        }
        let (bar_x, bar_y, bar_w, bar_h) = (left_x + e(16), main_y + e(46), usable_w - e(32), e(9));
        l.box_fill(bar_x, bar_y, bar_w, bar_h, bar_h / 2.0, p.track, 1.0);
        match v.fraction {
            Some(f) if f > 0.0 => l.box_fill(
                bar_x,
                bar_y,
                (bar_w * f as f32).max(bar_h),
                bar_h,
                bar_h / 2.0,
                p.accent_btn,
                1.0,
            ),
            Some(_) => {}
            None => {
                let seg = bar_w * 0.3;
                let x = bar_x - seg + (bar_w + seg) * pulse;
                let (x0, x1) = (x.max(bar_x), (x + seg).min(bar_x + bar_w));
                if x1 > x0 {
                    l.box_fill(x0, bar_y, x1 - x0, bar_h, bar_h / 2.0, p.accent_btn, 1.0);
                }
            }
        }
        // Horizontal + vertical dividers inside 2x2 telemetry grid.
        l.box_fill(
            left_x + e(16),
            main_y + e(108),
            usable_w - e(32),
            scale.round().max(1.0),
            0.0,
            p.line,
            0.85,
        );
        l.box_fill(
            left_x + e(16),
            main_y + e(150),
            usable_w - e(32),
            scale.round().max(1.0),
            0.0,
            p.line,
            0.55,
        );
        l.box_fill(
            left_x + usable_w / 2.0,
            main_y + e(118),
            scale.round().max(1.0),
            e(66),
            0.0,
            p.line,
            0.7,
        );

        // Row 3: Active Release Banner OR Destination Folder Card.
        if let (Some(lv), Some(color)) = (&v.release, release_color) {
            if let Some((rx, ry, rw, rh)) = backup_release_card_rect(disp, canvas_w, canvas_h) {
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
                l.box_fill(e(rx), e(ry), e(rw), e(rh), e(12), border, 1.0);
                l.box_fill(
                    e(rx) + 1.0,
                    e(ry) + 1.0,
                    e(rw) - 2.0,
                    e(rh) - 2.0,
                    e(11),
                    bg,
                    1.0,
                );
                l.box_fill(e(rx) + 1.0, e(ry + 10), e(4), e(rh - 20), e(2), color, 1.0);
                let (bx, by, bw) = (e(rx) + pad, e(ry + 58), e(rw) - 2.0 * pad);
                l.box_fill(bx, by, bw, e(6), e(3), p.track, 1.0);
                match lv.fraction {
                    Some(f) if f > 0.0 => {
                        l.box_fill(bx, by, (bw * f as f32).max(e(6)), e(6), e(3), color, 1.0)
                    }
                    Some(_) => {}
                    None => {
                        let seg = bw * 0.3;
                        let x = bx - seg + (bw + seg) * pulse;
                        let (x0, x1) = (x.max(bx), (x + seg).min(bx + bw));
                        if x1 > x0 {
                            l.box_fill(x0, by, x1 - x0, e(6), e(3), color, 1.0);
                        }
                    }
                }
            }
        } else if let Some((dx, dy, dw, dh)) = backup_dest_card_rect(disp, canvas_w, canvas_h) {
            let dst_hov = hover == Some(Hit::BackupDestChip);
            l.box_fill(
                e(dx),
                e(dy),
                e(dw),
                e(dh),
                e(12),
                if dst_hov { p.accent } else { p.card_border },
                1.0,
            );
            l.box_fill(
                e(dx) + 1.0,
                e(dy) + 1.0,
                e(dw) - 2.0,
                e(dh) - 2.0,
                e(11),
                if dst_hov { p.btn_hover } else { p.card },
                1.0,
            );
            l.box_fill(
                e(dx + 12),
                e(dy + 11),
                e(36),
                e(36),
                e(10),
                p.accent_btn,
                if dark { 0.22 } else { 0.12 },
            );
            l.box_fill(
                e(dx + dw - 94),
                e(dy + 15),
                e(82),
                e(28),
                e(14),
                if dst_hov { p.accent_btn } else { p.btn },
                1.0,
            );
            if !dst_hov {
                l.box_fill(
                    e(dx + dw - 94),
                    e(dy + 15),
                    e(82),
                    e(28),
                    e(14),
                    p.btn_border,
                    1.0,
                );
                l.box_fill(e(dx + dw - 93), e(dy + 16), e(80), e(26), e(13), p.btn, 1.0);
            }
        }

        // Footer buttons (desktop pane aligned).
        for b in disp.buttons() {
            let (bx, by, bw, bh) = desktop_button_rect_in(b, disp, canvas_w, eff_h);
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
            l.box_fill(e(bx), e(by), e(bw), e(bh), e(8), border, 1.0);
            l.box_fill(
                e(bx) + 1.0,
                e(by) + 1.0,
                e(bw) - 2.0,
                e(bh) - 2.0,
                e(7),
                bg,
                1.0,
            );
        }

        // ---- Desktop Text ----
        let dc = l.dc;
        unsafe { gdi::GdiFlush() };
        text(
            dc,
            &f_title,
            t(T::DashTitulo),
            p.text,
            (left_x, e(TAB_BAR_H + 12), usable_w, e(26)),
            Align::Left,
        );
        text(
            dc,
            &f_sm,
            &v.total_line,
            p.secondary,
            (left_x, e(TAB_BAR_H + 38), usable_w, e(18)),
            Align::Left,
        );

        // KPI 0: Hero Emerald Card text.
        text(
            dc,
            &f_sm_b,
            t(T::DashKpiProgreso),
            [225, 245, 236],
            (e(k0x + 14), e(k0y + 14), e(k0w - 58), e(18)),
            Align::Left,
        );
        text(
            dc,
            &f_icon,
            "\u{E73E}",
            [255, 255, 255],
            (e(k0x + k0w - 40), e(k0y + 12), e(28), e(28)),
            Align::Center,
        );
        let hero_val = pct_str.as_deref().unwrap_or_else(|| v.indicator.text());
        text(
            dc,
            &f_hero,
            hero_val,
            [255, 255, 255],
            (e(k0x + 14), e(k0y + 38), e(k0w - 28), e(32)),
            Align::Left,
        );
        text(
            dc,
            &f_sm,
            &v.title,
            [240, 252, 246],
            (e(k0x + 20), e(k0y + k0h - 30), e(k0w - 40), e(20)),
            Align::Left,
        );

        // KPI 1: Speed / Activity Card text.
        text(
            dc,
            &f_sm_b,
            v.speed_label,
            p.secondary,
            (e(k1x + 14), e(k1y + 14), e(k1w - 58), e(18)),
            Align::Left,
        );
        text(
            dc,
            &f_icon,
            "\u{EC4A}",
            p.accent,
            (e(k1x + k1w - 40), e(k1y + 12), e(28), e(28)),
            Align::Center,
        );
        text(
            dc,
            &f_kpi,
            &v.speed,
            p.text,
            (e(k1x + 14), e(k1y + 40), e(k1w - 28), e(28)),
            Align::Left,
        );
        let now_sub = format!("{}: {}", t(T::FilaAhora), v.now);
        text(
            dc,
            &f_sm,
            &now_sub,
            p.secondary,
            (e(k1x + 14), e(k1y + k1h - 28), e(k1w - 28), e(18)),
            Align::Left,
        );

        // KPI 2: Freeable iCloud Space Card text.
        let (free_bytes, free_items) = free
            .map(|fr| (fr.all_bytes, fr.all_items))
            .unwrap_or((0, 0));
        text(
            dc,
            &f_sm_b,
            t(T::DashKpiLiberar),
            p.secondary,
            (e(k2x + 14), e(k2y + 14), e(k2w - 58), e(18)),
            Align::Left,
        );
        text(
            dc,
            &f_sm_b,
            "↗",
            if free_hov { [255, 255, 255] } else { p.text },
            (e(k2x + k2w - 40), e(k2y + 12), e(28), e(28)),
            Align::Center,
        );
        let free_val = crate::tray::panel::bytes_dec(free_bytes);
        let free_col = if free_bytes > 0 { p.green } else { p.secondary };
        text(
            dc,
            &f_kpi,
            &free_val,
            free_col,
            (e(k2x + 14), e(k2y + 40), e(k2w - 28), e(28)),
            Align::Left,
        );
        let free_sub = if free_items > 0 {
            format!(
                "{} · {}",
                crate::i18n::miles(free_items),
                t(T::DashKpiAbrir)
            )
        } else {
            t(T::DashKpiAbrir).to_string()
        };
        text(
            dc,
            &f_sm,
            &free_sub,
            if free_hov { p.accent } else { p.secondary },
            (e(k2x + 14), e(k2y + k2h - 28), e(k2w - 28), e(18)),
            Align::Left,
        );

        // Row 2: Main Sync Progress & 2x2 Telemetry text.
        text(
            dc,
            &f_name,
            &v.title,
            p.text,
            (left_x + e(16), main_y + e(14), usable_w - e(96), e(24)),
            Align::Left,
        );
        if let Some(pct) = &pct_str {
            text(
                dc,
                &f_sm_b,
                pct,
                p.accent,
                (left_x + usable_w - e(72), main_y + e(14), e(56), e(24)),
                Align::Center,
            );
        }
        text(
            dc,
            &f_norm,
            &v.line,
            p.text,
            (left_x + e(16), main_y + e(62), usable_w - e(32), e(18)),
            Align::Left,
        );
        text(
            dc,
            &f_sm,
            &v.total_line,
            p.secondary,
            (left_x + e(16), main_y + e(82), usable_w - e(32), e(18)),
            Align::Left,
        );

        let grid_rows = [
            (t(T::FilaAhora), &v.now),
            (v.speed_label, &v.speed),
            (t(T::FilaListado), &v.listing),
            (t(T::FilaErrores), &v.errors),
        ];
        let half_w = usable_w / 2.0 - e(28);
        for (i, (name, val)) in grid_rows.iter().enumerate() {
            let (col_i, row_i) = (i % 2, i / 2);
            let gx = if col_i == 0 {
                left_x + e(16)
            } else {
                left_x + usable_w / 2.0 + e(14)
            };
            let gy = main_y + e(112 + row_i as i32 * 40);
            text(
                dc,
                &f_sm,
                name,
                p.secondary,
                (gx, gy, half_w, e(36)),
                Align::Left,
            );
            let name_w = text_width(dc, &f_sm, name) + e(10);
            text(
                dc,
                &f_sm_b,
                val,
                p.text,
                (gx + name_w, gy, (half_w - name_w).max(e(40)), e(36)),
                Align::Right,
            );
        }

        // Row 3: Release or Destination text.
        if let (Some(lv), Some(color)) = (&v.release, release_color) {
            if let Some((rx, ry, rw, _)) = backup_release_card_rect(disp, canvas_w, canvas_h) {
                let (x, width) = (e(rx) + pad, e(rw) - 2.0 * pad);
                text(
                    dc,
                    &f_name,
                    &lv.title,
                    p.text,
                    (x, e(ry + 10), width, e(20)),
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
                    &f_sm_b,
                    &lv.subtitle,
                    color,
                    (x, e(ry + 32), sub_w, e(18)),
                    Align::Left,
                );
                if let Some(pct) = &r_pct {
                    text(
                        dc,
                        &f_btn,
                        pct,
                        color,
                        (x + width - e(48), e(ry + 31), e(48), e(18)),
                        Align::Right,
                    );
                }
                text(
                    dc,
                    &f_sm,
                    &lv.line,
                    p.text,
                    (x, e(ry + 68), width, e(18)),
                    Align::Left,
                );
                text(
                    dc,
                    &f_sm,
                    &lv.line2,
                    p.secondary,
                    (x, e(ry + 86), width, e(18)),
                    Align::Left,
                );
            }
        } else if let Some((dx, dy, dw, dh)) = backup_dest_card_rect(disp, canvas_w, canvas_h) {
            let dst_hov = hover == Some(Hit::BackupDestChip);
            let dest_str = accounts
                .and_then(|a| a.base_dest.as_deref())
                .unwrap_or_else(|| t(T::CuentasSinDestino));
            text(
                dc,
                &f_icon,
                "\u{E8B7}",
                p.accent,
                (e(dx + 12), e(dy + 11), e(36), e(36)),
                Align::Center,
            );
            text(
                dc,
                &f_sm_b,
                t(T::CopiaCarpeta),
                p.secondary,
                (e(dx + 58), e(dy + 10), e(dw - 160), e(16)),
                Align::Left,
            );
            text(
                dc,
                &f_norm,
                dest_str,
                p.text,
                (e(dx + 58), e(dy + 29), e(dw - 160), e(18)),
                Align::Left,
            );
            text(
                dc,
                &f_sm_b,
                t(T::CopiaAbrir),
                if dst_hov { p.accent_text } else { p.accent },
                (e(dx + dw - 94), e(dy + 15), e(82), e(28)),
                Align::Center,
            );
            let _ = dh;
        }

        for b in disp.buttons() {
            let (bx, by, bw, bh) = desktop_button_rect_in(b, disp, canvas_w, eff_h);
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
        return;
    }

    // ---- Classic compact single-view layout (used by panel_demo & unit tests) ----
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
