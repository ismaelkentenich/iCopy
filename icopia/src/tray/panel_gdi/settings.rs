//! Settings tab: its state, where everything goes, and what is clickable. Drawn in `settings/paint.rs`.
use super::*;

mod paint;
pub(super) use paint::paint_settings_body;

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
    /// Folder of the second copy (saved as soon as it is chosen).
    pub mirror: Option<String>,
    pub require_second_copy: bool,
    pub backup_hidden: bool,
    pub free_hidden: bool,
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

pub(super) const SET_SYNC_Y: i32 = TAB_BAR_H + 34;
pub(super) const SET_ROW_H: i32 = 52;

pub(super) const SET_SCOPE_Y: i32 = SET_SYNC_Y + SET_ROW_H * 4 + 50;

pub(super) fn settings_scope_card_h(use_periods: bool) -> i32 {
    if use_periods {
        200
    } else {
        70
    }
}

pub(super) fn settings_storage_card_y(use_periods: bool) -> i32 {
    SET_SCOPE_Y + settings_scope_card_h(use_periods) + 48
}

/// Second copy: after storage, before the app preferences.
pub(super) fn settings_second_card_y(use_periods: bool) -> i32 {
    settings_storage_card_y(use_periods) + SET_ROW_H * 5 + 50
}

pub fn settings_second_row_rect(row: i32, use_periods: bool, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (ox + P, settings_second_card_y(use_periods) + 2 + row * SET_ROW_H, cw - 2 * P, SET_ROW_H)
}

pub(super) fn settings_second_button_rect(use_periods: bool, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (x, y, w, h) = settings_second_row_rect(0, use_periods, canvas_w);
    (x + w - 142, y + (h - 30) / 2, 128, 30)
}

/// Scroll that shows the second-copy card.
pub fn settings_second_scroll(use_periods: bool, canvas_h: i32) -> i32 {
    (settings_second_card_y(use_periods) - 44 - TAB_BAR_H).clamp(0, settings_max_scroll(use_periods, canvas_h))
}

pub(super) fn settings_app_card_y(use_periods: bool) -> i32 {
    settings_hidden_card_y(use_periods) + SET_ROW_H * 2 + 50
}

/// Hidden photos: after the second copy.
fn settings_hidden_card_y(use_periods: bool) -> i32 {
    settings_second_card_y(use_periods) + SET_ROW_H * 2 + 50
}

pub(super) fn settings_hidden_row_rect(row: i32, use_periods: bool, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (ox + P, settings_hidden_card_y(use_periods) + 2 + row * SET_ROW_H, cw - 2 * P, SET_ROW_H)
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

/// With a list open: its options; anything else closes it.
pub(super) fn settings_menu_hit(x: f64, y: f64, settings: &SettingsView, canvas_w: i32, canvas_h: i32) -> Option<Hit> {
    let sel = settings.open_dropdown?;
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
    Some(Hit::DismissDropdown)
}

/// Clickable element of the Settings body.
pub(super) fn settings_hit(x: f64, y: f64, settings: &SettingsView, canvas_w: i32, canvas_h: i32) -> Option<Hit> {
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
    if settings.mirror.is_some() && in_rect(x, sy, settings_second_button_rect(settings.use_periods, canvas_w)) {
        return Some(Hit::SetMirrorOff);
    }
    for (row, hit) in [(0, Hit::SetMirrorFolder), (1, Hit::SetRequireSecond)] {
        if in_rect(x, sy, settings_second_row_rect(row, settings.use_periods, canvas_w)) {
            return Some(hit);
        }
    }
    for (row, hit) in [(0, Hit::SetBackupHidden), (1, Hit::SetFreeHidden)] {
        if in_rect(x, sy, settings_hidden_row_rect(row, settings.use_periods, canvas_w)) {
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

#[cfg(test)]
mod tests {
    use super::*;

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
                440.0,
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
