//! Drawing of the main window and the tray panel onto an in-memory bitmap (used also by the examples).
//!
//! This file holds what is common to the window: tabs, clickable elements, sidebar, and header. Each tab
//! lives in its own module (state, layout, clicks, and drawing); `canvas` and `widgets` are shared by all.
use crate::i18n::{t, T};
use crate::tray::icon::{self, APP};
use crate::tray::panel::{Indicator, ReleaseTone, View};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi as gdi;

mod accounts;
mod canvas;
mod compact;
mod free;
mod help;
mod home;
mod logs;
pub mod nav;
pub mod photos;
mod settings;
mod widgets;

pub use accounts::*;
pub use canvas::*;
pub use compact::*;
pub use free::*;
pub use help::*;
pub use home::*;
pub use logs::*;
pub use photos::{PhotoFilter, PhotosView};
pub use settings::*;
use widgets::*;

/// Fixed left navigation sidebar width in logical pixels at 96 dpi.
pub const SIDEBAR_W: i32 = 228;
/// Comfortable default window size in logical pixels at 96 dpi.
pub const DEFAULT_WIDTH: i32 = 1016;
pub const DEFAULT_HEIGHT: i32 = 720;

/// Top header bar height in pixels at 96 dpi (inside the desktop main pane).
pub const TAB_BAR_H: i32 = 76;
/// Maximum width of the main pane's content when the window is wide or maximized.
const MAX_PANE_WIDTH: i32 = 900;
const P: i32 = 16;

/// Height of the footer with buttons.
const FOOTER_HEIGHT: i32 = 64;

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
    Photos,
    Accounts,
    FreeSpace,
    Settings,
    Logs,
    Help,
}

impl Tab {
    pub const ALL: [Tab; 7] = [
        Tab::Backup,
        Tab::Photos,
        Tab::Accounts,
        Tab::FreeSpace,
        Tab::Settings,
        Tab::Logs,
        Tab::Help,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tab::Backup => t(T::TabCopia),
            Tab::Photos => t(T::TabFotos),
            Tab::Accounts => t(T::TabCuentas),
            Tab::FreeSpace => t(T::TabLiberar),
            Tab::Settings => t(T::TabAjustes),
            Tab::Logs => t(T::TabLogs),
            Tab::Help => t(T::TabAyuda),
        }
    }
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
    BackupSecondCard,
    Photo(usize),
    PhotosSearch,
    PhotosClear,
    PhotosFilter(PhotoFilter),
    /// To the next month: older (`true`) or newer.
    PhotosJump(bool),
    PhotosShowAll,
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
    FreeRecover,
    FreeViewDeleted,
    SetMirrorFolder,
    SetMirrorOff,
    SetRequireSecond,
    SetBackupHidden,
    SetFreeHidden,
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
    LogsOnlyProblems,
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

/// Horizontal content bounds `(offset_x, content_width)` for the desktop window's main pane
/// (positioned cleanly to the right of the fixed left sidebar).
pub fn desktop_bounds(canvas_w: i32) -> (i32, i32) {
    let avail = (canvas_w - SIDEBAR_W).max(WIDTH);
    let cw = avail.clamp(WIDTH, MAX_PANE_WIDTH);
    let ox = SIDEBAR_W + ((avail - cw) / 2).max(0);
    (ox, cw)
}

/// Rectangle `(x, y, w, h)` of a navigation item in the left sidebar at 96 dpi.
pub fn tab_rect(tab: Tab, _canvas_w: i32) -> (i32, i32, i32, i32) {
    let y = match tab {
        Tab::Backup => 106,
        Tab::Photos => 148,
        Tab::FreeSpace => 190,
        Tab::Accounts => 232,
        Tab::Settings => 308,
        Tab::Logs => 350,
        Tab::Help => 392,
    };
    (22, y, SIDEBAR_W - 32, 38)
}

/// Bottom account & status mini-card in the left sidebar at 96 dpi.
pub fn sidebar_account_rect(canvas_h: i32) -> (i32, i32, i32, i32) {
    (22, (canvas_h - 82).max(442), SIDEBAR_W - 32, 60)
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
    if tab == Tab::Settings && settings.open_dropdown.is_some() {
        return settings_menu_hit(x, y, settings, canvas_w, canvas_h);
    }
    if tab == Tab::FreeSpace && free.order_dropdown_open {
        return free_menu_hit(x, y, free, canvas_w, canvas_h);
    }
    if let Some(track) = scrollbar_track_rect(tab, free, settings, logs, canvas_w, canvas_h) {
        if in_rect(x, y, track) {
            return Some(Hit::Scrollbar);
        }
    }
    match tab {
        Tab::Backup => home_hit(x, y, footer, canvas_w, canvas_h),
        // Its own content is resolved by `photos::hit_at`.
        Tab::Photos => None,
        Tab::Accounts => accounts_hit(x, y, accounts_count, has_active, canvas_w, canvas_h),
        Tab::FreeSpace => free_hit(x, y, free, canvas_w, canvas_h),
        Tab::Settings => settings_hit(x, y, settings, canvas_w, canvas_h),
        Tab::Logs => logs_hit(x, y, logs, canvas_w, canvas_h),
        Tab::Help => help_hit(x, y, canvas_w, canvas_h),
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
    photos: &PhotosView,
    dark: bool,
    scale: f32,
    hover: Option<Hit>,
    pulse: f32,
) {
    match tab {
        Tab::Photos => photos::paint(l, photos, dark, scale, hover),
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
        Tab::Photos => (T::FotosTit, T::FotosSub),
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
    for (key, y) in [(T::NavSecPrincipal, 82), (T::NavSecSistema, 284)] {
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
            Tab::Photos => "\u{EB9F}",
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

#[cfg(test)]
mod tests {
    use super::*;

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
            mirror: Some("E:\\Photos".into()),
            ..Default::default()
        };
        let logs = LogsView::default();
        for (cw, ch) in [(760, 604), (DEFAULT_WIDTH, DEFAULT_HEIGHT), (1920, 1040)] {
            let mut seen: Vec<Hit> = Vec::new();
            for tab in Tab::ALL {
                let sessions: &[bool] = if tab == Tab::Accounts { &[true, false] } else { &[true] };
                for &signed_in in sessions {
                    for scroll in (0..=1800).step_by(300) {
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
                Hit::BackupDestChip, Hit::BackupSecondCard, Hit::FreeRecover, Hit::SetMirrorFolder, Hit::SetMirrorOff,
                Hit::SetRequireSecond, Hit::SetBackupHidden, Hit::SetFreeHidden, Hit::AccountRow(0), Hit::AccountRow(1), Hit::AccountsSyncAll,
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
}
