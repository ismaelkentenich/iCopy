//! What each element does when it is clicked, or pressed with the keyboard or a screen reader.
use crate::platform;
use crate::config::{self, Config};
use crate::tray::autostart;
use crate::tray::panel::{primary_action, PrimaryAction};
use crate::tray::panel_gdi::{self, Button, FreePreset, Hit, LogSource, SettingSelect, Tab};
use crate::tray::state::UiState;
use std::time::Instant;
use super::{Action, Panel};
use super::loads::active_logs_dir;

fn append_period_token(current: &mut String, token: &str) {
    let trimmed = current.trim_end_matches([',', ' ']);
    if trimmed.is_empty() {
        *current = token.to_string();
    } else if !trimmed.split(',').any(|p| p.trim() == token) {
        *current = format!("{trimmed}, {token}");
    }
}

impl Panel {
    pub(super) fn save_settings(&mut self) -> bool {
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

    pub(super) fn switch_to_tab(&mut self, tab: Tab, state: &UiState) {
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

    pub(super) fn copy_logs(&mut self) {
        if self.logs.lines.is_empty() {
            return;
        }
        let text = self.logs.lines.join("\r\n");
        if platform::copy_to_clipboard(&text) {
            self.logs_copied_at = Some(Instant::now());
            self.logs.copied = true;
        }
    }

    /// Does what an element is for. Returns the requested action, if any.
    pub(super) fn click(&mut self, clicked: Hit, state: &UiState) -> Option<Action> {
        match clicked {
            Hit::Scrollbar => None,
            Hit::DismissDropdown => {
                self.settings.open_dropdown = None;
                self.free.order_dropdown_open = false;
                self.hover = self.hit();
                self.paint(state);
                self.blit();
                None
            }
            Hit::SetDropdownOption(sel, idx) => {
                sel.apply(idx, &mut self.settings);
                self.settings.dirty = true;
                self.settings.open_dropdown = None;
                self.hover = self.hit();
                self.paint(state);
                self.blit();
                None
            }
            Hit::Tab(tab) | Hit::HelpJumpTab(tab) => {
                self.switch_to_tab(tab, state);
                None
            }
            Hit::BackupSecondCard => {
                self.switch_to_tab(Tab::Settings, state);
                self.settings.scroll = panel_gdi::settings_second_scroll(self.settings.use_periods, self.logical_h);
                self.paint(state);
                self.blit();
                None
            }
            Hit::SetMirrorFolder => Some(Action::ChooseMirror),
            Hit::SetMirrorOff => Some(Action::StopMirror),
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
                None
            }
            Hit::FreeRecover => Some(Action::Recover),
            Hit::Photo(i) => self.photos.path(i).map(Action::OpenFile),
            Hit::PhotosSearch => {
                self.photos.focused = true;
                self.paint(state);
                self.blit();
                None
            }
            Hit::PhotosClear => {
                self.photos.search.clear();
                self.photos_changed(state);
                None
            }
            Hit::PhotosFilter(f) => {
                self.photos.filter = f;
                self.photos_changed(state);
                None
            }
            Hit::PhotosShowAll => {
                self.photos.review = None;
                self.photos_changed(state);
                None
            }
            Hit::PhotosJump(older) => {
                let to = self.photos.jump(older, self.logical_w, self.logical_h);
                self.scroll_photos(to, state);
                None
            }
            Hit::BackupAccountChip => {
                self.switch_to_tab(Tab::Accounts, state);
                None
            }
            Hit::BackupFreeKpi => {
                self.switch_to_tab(Tab::FreeSpace, state);
                None
            }
            Hit::BackupModeChip => {
                self.switch_to_tab(Tab::Settings, state);
                None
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
                None
            }
            Hit::SetScopeAll => {
                self.settings.use_periods = false;
                self.settings.periods_focused = false;
                self.settings.dirty = true;
                self.clamp_scrolls();
                self.paint(state);
                self.blit();
                None
            }
            Hit::SetScopePeriods => {
                self.settings.use_periods = true;
                self.settings.periods_focused = true;
                self.settings.dirty = true;
                self.clamp_scrolls();
                self.paint(state);
                self.blit();
                None
            }
            Hit::SetPeriodsInput => {
                self.settings.periods_focused = true;
                self.paint(state);
                self.blit();
                None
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
                None
            }
            Hit::SetCheckNow => {
                Some(Action::ScanAccount)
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
                None
            }
            Hit::SetExpandYear(yr) => {
                self.settings.expanded_year = Some(yr);
                self.paint(state);
                self.blit();
                None
            }
            Hit::SetBackToYears => {
                self.settings.expanded_year = None;
                self.paint(state);
                self.blit();
                None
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
                None
            }
            Hit::SetAutostart => {
                self.settings.autostart = !self.settings.autostart;
                self.settings.dirty = true;
                self.paint(state);
                self.blit();
                None
            }
            Hit::SetAutoUpdate => {
                self.settings.auto_update = !self.settings.auto_update;
                self.settings.dirty = true;
                self.paint(state);
                self.blit();
                None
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
                None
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
                None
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
                None
            }
            Hit::BackupButton(Button::Pause) => {
                Some(Action::Primary(primary_action(state)))
            }
            Hit::BackupButton(Button::Folder)
            | Hit::BackupDestChip
            | Hit::AccountsOpenDest
            | Hit::HelpOpenFolder => {
                Some(Action::OpenFolder)
            }
            Hit::BackupButton(Button::Release)
            | Hit::BackupReleaseCard
            | Hit::FreeActiveOpen => Some(Action::Release),
            Hit::FreeActivePause => Some(Action::ReleaseTogglePause),
            Hit::FreeQuickGoal(gb) => {
                Some(Action::ReleasePreset(FreePreset::TargetGb {
                    gb,
                    largest_first: self.free.quick_largest_first,
                }))
            }
            Hit::FreeQuickOrder => {
                self.free.order_dropdown_open = !self.free.order_dropdown_open;
                self.hover = self.hit();
                self.paint(state);
                self.blit();
                None
            }
            Hit::FreeOrderOption(idx) => {
                self.free.quick_largest_first = idx == 0;
                self.free.order_dropdown_open = false;
                self.hover = self.hit();
                self.paint(state);
                self.blit();
                None
            }
            Hit::FreeOpenIcloud => {
                let _ = std::process::Command::new("explorer")
                    .arg("https://www.icloud.com/photos/")
                    .spawn();
                None
            }
            Hit::AddAccount => Some(Action::AddAccount),
            Hit::SignInActive => Some(Action::Primary(PrimaryAction::SignIn)),
            Hit::LogoutActive => Some(Action::Logout),
            Hit::ChangeDest => Some(Action::ChangeDest),
            Hit::FreePresetRow(preset) => Some(Action::ReleasePreset(preset)),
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
                None
            }
            Hit::FreeOpenWizard => Some(Action::Release),
            Hit::FreeVerifyAll => Some(Action::VerifyAll),
            Hit::FreeResetAndVerify => Some(Action::ResetAndVerify),
            Hit::FreeVerifyFolder => Some(Action::VerifyFolder),
            Hit::FreeViewDeleted => {
                if let Some(dest) = Config::load().ok().and_then(|c| c.account_dest()) {
                    let csv = dest.join(".icopia").join("borrados.csv");
                    if csv.exists() {
                        platform::open(&csv);
                    } else if dest.exists() {
                        platform::open(&dest);
                    }
                }
                None
            }
            Hit::LogsSource(src) => {
                if src != self.logs.source {
                    self.logs.source = src;
                    self.restart_logs();
                    self.refresh(state);
                }
                None
            }
            Hit::LogsOnlyProblems => {
                self.logs.only_problems = !self.logs.only_problems;
                self.restart_logs();
                self.refresh(state);
                None
            }
            Hit::LogsRefresh => {
                self.restart_logs();
                self.refresh(state);
                None
            }
            Hit::LogsCopy => {
                self.copy_logs();
                self.paint(state);
                self.blit();
                None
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
                None
            }
            Hit::LogsOpenFolder => {
                platform::open(&active_logs_dir(self.logs.source));
                None
            }
            Hit::LogsClear => {
                self.logs.scroll = 0;
                self.logs_stamp = None;
                self.request_logs(true);
                self.refresh(state);
                None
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
                None
            }
        }
    }
}
