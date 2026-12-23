//! Configuration in %APPDATA%\icopia\config.json (or ICOPIA_DIR for development).
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Which media types to download locally during backup rounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaFilter {
    #[default]
    All,
    PhotosOnly,
    VideosOnly,
    SkipLiveMov,
}

/// Which OS toast notifications to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotifyMode {
    #[default]
    All,
    ErrorsOnly,
    Off,
}

/// Per-account overrides (optional destination folder and/or backup periods).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountOverride {
    pub dest: Option<PathBuf>,
    pub backup_periods: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    #[serde(alias = "destino")]
    pub dest: Option<PathBuf>,
    pub apple_id: Option<String>,
    /// All iCloud accounts saved for quick switching.
    #[serde(default)]
    pub accounts: Vec<String>,
    /// Base folder of the second copy (another disk or a NAS). `None` = one copy only.
    pub mirror: Option<PathBuf>,
    /// With a second copy configured: only free up from iCloud what is verified in both places.
    pub require_second_copy: bool,
    /// Per-account overrides keyed by lowercase Apple ID.
    #[serde(default)]
    pub account_overrides: BTreeMap<String, AccountOverride>,
    /// Automatically rotate through all saved accounts on periodic syncs.
    #[serde(default)]
    pub sync_all_accounts: bool,
    #[serde(alias = "mantener_dias")]
    pub keep_days: u32,
    #[serde(alias = "concurrencia")]
    pub concurrency: usize,
    #[serde(alias = "intervalo_horas")]
    pub interval_hours: u64,
    /// iCloud servers: `com` (worldwide) or `cn` (Mainland China accounts).
    #[serde(alias = "dominio")]
    pub domain: Domain,
    /// Automatically install updates when nothing is running.
    #[serde(alias = "actualizar_auto")]
    pub auto_update: bool,
    /// Automatically run periodic iCloud checks every `interval_hours` (`false` = manual only).
    pub auto_check: bool,
    /// Automatically download & save new files during periodic checks (`false` = scan only until manual Copy).
    pub auto_save: bool,
    /// Optional local backup period filter (e.g. `"2026, 2025-11, 2025-12"`). `None` = save all.
    pub backup_periods: Option<String>,
    /// Media filter for local downloads (`all`, `photos_only`, `videos_only`, `skip_live_mov`).
    pub media_filter: MediaFilter,
    /// Minimum free disk space to reserve (in GB, 0 = disabled).
    pub min_free_gb: u64,
    /// Quiet hours window where automatic checks pause (e.g. `"09:00-18:00"` or `"22:00-07:00"`).
    pub quiet_hours: Option<String>,
    /// Periodic integrity verification interval in days (0 = disabled).
    pub verify_interval_days: u32,
    /// Notify when verified freeable iCloud space exceeds this many GB (0 = disabled).
    pub free_alert_gb: u64,
    /// Toast notification verbosity (`all`, `errors_only`, `off`).
    pub notify_mode: NotifyMode,
    /// UI language override (`None` = OS auto, `"en"`, `"es"`, `"pt"`).
    pub language: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Domain {
    #[default]
    Com,
    Cn,
}

impl Domain {
    pub fn as_str(self) -> &'static str {
        match self {
            Domain::Com => "com",
            Domain::Cn => "cn",
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            dest: None,
            apple_id: None,
            accounts: Vec::new(),
            mirror: None,
            require_second_copy: true,
            account_overrides: BTreeMap::new(),
            sync_all_accounts: false,
            keep_days: 30,
            concurrency: 3,
            interval_hours: 4,
            domain: Domain::Com,
            auto_update: true,
            auto_check: true,
            auto_save: true,
            backup_periods: None,
            media_filter: MediaFilter::All,
            min_free_gb: 0,
            quiet_hours: None,
            verify_interval_days: 0,
            free_alert_gb: 0,
            notify_mode: NotifyMode::All,
            language: None,
        }
    }
}

/// Checks whether `(hour, minute)` falls inside a `"HH:MM-HH:MM"` quiet hours window
/// (supports both same-day windows like `"09:00-18:00"` and overnight windows like `"22:00-07:00"`).
pub fn is_quiet_hour(spec: &str, hour: u32, minute: u32) -> bool {
    let parse_hm = |s: &str| -> Option<u32> {
        let (h, m) = s.trim().split_once(':')?;
        let h: u32 = h.trim().parse().ok()?;
        let m: u32 = m.trim().parse().ok()?;
        (h < 24 && m < 60).then_some(h * 60 + m)
    };
    let Some((a, b)) = spec.trim().split_once('-') else { return false };
    let (Some(start), Some(end)) = (parse_hm(a), parse_hm(b)) else { return false };
    let cur = hour * 60 + minute;
    if start == end {
        return false;
    }
    if start < end {
        cur >= start && cur < end
    } else {
        cur >= start || cur < end
    }
}

pub fn app_dir() -> PathBuf {
    if let Ok(p) = std::env::var("ICOPIA_DIR") {
        return PathBuf::from(p);
    }
    dirs::config_dir().expect("cannot find %APPDATA%").join("icopia")
}

pub fn config_path() -> PathBuf {
    app_dir().join("config.json")
}

pub fn session_dir() -> PathBuf {
    app_dir().join("sesion")
}

pub fn bridge_log() -> PathBuf {
    app_dir().join("puente.log")
}

/// Removes saved iCloud session and cookie files for `apple_id` from `dir`
/// (leaves other accounts' sessions and local photos untouched).
pub fn clear_session_in(dir: &Path, apple_id: &str) {
    let alnum: String = apple_id.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase();
    let sanitized = crate::layout::sanitize(apple_id).to_lowercase();
    if alnum.is_empty() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if name == alnum
            || name.starts_with(&format!("{alnum}."))
            || name == sanitized
            || name.starts_with(&format!("{sanitized}."))
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Removes saved iCloud session and cookie files for `apple_id` from the default session directory.
pub fn clear_session_for(apple_id: &str) {
    clear_session_in(&session_dir(), apple_id);
}

impl Config {
    pub fn load_from(path: &Path) -> anyhow::Result<Config> {
        if !path.exists() {
            return Ok(Config::default());
        }
        Ok(serde_json::from_str(&std::fs::read_to_string(path)?)?)
    }

    pub fn save_to(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn load() -> anyhow::Result<Config> {
        Self::load_from(&config_path())
    }

    pub fn save(&self) -> anyhow::Result<()> {
        self.save_to(&config_path())
    }

    /// Adds (or selects) an iCloud account in `accounts` and makes it the active `apple_id`,
    /// preserving any previously active `apple_id` in `accounts`.
    pub fn add_account(&mut self, id: &str) {
        let id = id.trim();
        if id.is_empty() {
            return;
        }
        if let Some(prev) = self.apple_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if !self.accounts.iter().any(|a| a.eq_ignore_ascii_case(prev)) {
                self.accounts.push(prev.to_string());
            }
        }
        if !self.accounts.iter().any(|a| a.eq_ignore_ascii_case(id)) {
            self.accounts.push(id.to_string());
        }
        self.apple_id = Some(id.to_string());
    }

    /// All known accounts (always includes the active `apple_id`, even for configs saved before `accounts` existed).
    pub fn all_accounts(&self) -> Vec<String> {
        let mut list = self.accounts.clone();
        if let Some(active) = self.apple_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if !list.iter().any(|a| a.eq_ignore_ascii_case(active)) {
                list.insert(0, active.to_string());
            }
        }
        list
    }

    /// Removes an account from the saved list (does not delete local files or iCloud data).
    pub fn remove_account(&mut self, id: &str) {
        self.accounts.retain(|a| !a.eq_ignore_ascii_case(id));
        if self.apple_id.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(id)) {
            self.apple_id = self.accounts.first().cloned();
        }
    }

    /// Returns the effective `backup_periods` string for the active account (per-account override or global).
    pub fn effective_backup_periods(&self) -> Option<&str> {
        if let Some(id) = self.apple_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(ov) = self.account_overrides.get(&id.to_lowercase()) {
                if let Some(p) = ov.backup_periods.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    return Some(p);
                }
            }
        }
        self.backup_periods.as_deref().map(str::trim).filter(|s| !s.is_empty())
    }

    /// Parses `backup_periods` into `(year, month)` pairs. `Ok(None)` means save everything.
    pub fn parsed_backup_periods(&self) -> Result<Option<BTreeSet<(i32, u8)>>, String> {
        let Some(spec) = self.effective_backup_periods() else {
            return Ok(None);
        };
        crate::criteria::parse_periods(spec).map(Some)
    }

    /// Returns `true` if local wall-clock time is currently inside configured `quiet_hours`.
    pub fn in_quiet_hours(&self) -> bool {
        use chrono::Timelike;
        let Some(spec) = self.quiet_hours.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            return false;
        };
        let now = chrono::Local::now();
        is_quiet_hour(spec, now.hour(), now.minute())
    }

    /// Applies `self.language` to the runtime `i18n` override.
    pub fn apply_language(&self) {
        let lang = self.language.as_deref().and_then(crate::i18n::Idioma::desde_codigo);
        crate::i18n::set_override(lang);
    }

    /// Account-scoped destination folder: per-account override if configured, else
    /// `<dest>\<sanitized_apple_id>` when `apple_id` is set, or `<dest>` otherwise.
    pub fn account_dest(&self) -> Option<PathBuf> {
        if let Some(id) = self.apple_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(ov) = self.account_overrides.get(&id.to_lowercase()) {
                if let Some(d) = &ov.dest {
                    return Some(d.clone());
                }
            }
        }
        let base = self.dest.as_ref()?;
        match self.apple_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(id) => Some(base.join(crate::layout::sanitize(id))),
            None => Some(base.clone()),
        }
    }

    /// Every folder with a backup: the base folder and those chosen for a single account.
    pub fn all_dests(&self) -> Vec<PathBuf> {
        self.dest.iter().cloned().chain(self.account_overrides.values().filter_map(|o| o.dest.clone())).collect()
    }

    /// Second-copy folder of the active account: `<mirror>\\<sanitized_apple_id>`.
    pub fn account_mirror(&self) -> Option<PathBuf> {
        let base = self.mirror.as_ref()?;
        Some(match self.apple_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(id) => base.join(crate::layout::sanitize(id)),
            None => base.clone(),
        })
    }

    /// Second-copy folder, created if its base is there. `None` if not configured or disconnected.
    pub fn ensure_account_mirror(&self) -> Option<PathBuf> {
        if !self.mirror.as_ref()?.is_dir() {
            return None;
        }
        let dir = self.account_mirror()?;
        std::fs::create_dir_all(&dir).ok()?;
        Some(dir)
    }

    /// What "Free up space" must require from the second copy.
    pub fn second_copy_rule(&self) -> crate::release::SecondCopy {
        match self.account_mirror() {
            Some(m) if self.require_second_copy => crate::release::SecondCopy::Required(m),
            _ => crate::release::SecondCopy::Optional,
        }
    }

    /// Returns the account destination folder and creates the `<email>` subfolder if `self.dest`
    /// exists. Returns `Ok(None)` if no destination is configured or base is missing
    /// (e.g. an external disk is disconnected).
    pub fn ensure_account_dest(&self) -> std::io::Result<Option<PathBuf>> {
        if let Some(id) = self.apple_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(ov) = self.account_overrides.get(&id.to_lowercase()) {
                if let Some(d) = &ov.dest {
                    return Ok(d.is_dir().then(|| d.clone()));
                }
            }
        }
        let Some(base) = self.dest.as_ref() else {
            return Ok(None);
        };
        if !base.is_dir() {
            return Ok(None);
        }
        let dir = self.account_dest().expect("base exists");
        if dir != *base {
            std::fs::create_dir_all(&dir)?;
        }
        Ok(Some(dir))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_returns_defaults() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(Config::load_from(&d.path().join("no.json")).unwrap(), Config::default());
    }

    #[test]
    fn saves_and_loads() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("sub").join("config.json");
        let c = Config { dest: Some(PathBuf::from(r"F:\iPhone Photos")), apple_id: Some("me@x.com".into()), ..Config::default() };
        assert_eq!(c.domain, Domain::Com);
        let cn: Config = serde_json::from_str(r#"{"domain":"cn"}"#).unwrap();
        assert_eq!((cn.domain, cn.domain.as_str()), (Domain::Cn, "cn"));
        let old: Config = serde_json::from_str(r#"{"keep_days":60}"#).unwrap();
        assert_eq!(old.domain, Domain::Com, "older config uses normal iCloud");
        c.save_to(&path).unwrap();
        assert_eq!(Config::load_from(&path).unwrap(), c);
    }

    #[test]
    fn partial_json_fills_defaults() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("c.json");
        std::fs::write(&path, r#"{"apple_id":"me@x.com"}"#).unwrap();
        let c = Config::load_from(&path).unwrap();
        assert_eq!(c.apple_id.as_deref(), Some("me@x.com"));
        assert_eq!(c.keep_days, 30);
        assert_eq!(c.concurrency, 3);
    }

    #[test]
    fn legacy_config_enables_auto_update_by_default() {
        let c: Config = serde_json::from_str(r#"{"apple_id":"me@x.com","keep_days":60}"#).unwrap();
        assert!(c.auto_update);
        let c: Config = serde_json::from_str(r#"{"auto_update":false}"#).unwrap();
        assert!(!c.auto_update);
    }

    #[test]
    fn account_dest_appends_sanitized_email() {
        let d = tempfile::tempdir().unwrap();
        let mut c = Config { dest: Some(d.path().to_path_buf()), apple_id: None, ..Config::default() };
        assert_eq!(c.account_dest(), Some(d.path().to_path_buf()));
        c.apple_id = Some("user@example.com".into());
        assert_eq!(c.account_dest(), Some(d.path().join("user@example.com")));
        let created = c.ensure_account_dest().unwrap().unwrap();
        assert_eq!(created, d.path().join("user@example.com"));
        assert!(created.is_dir());
    }

    #[test]
    fn multi_account_add_switch_remove() {
        let mut c = Config::default();
        c.add_account("alice@example.com");
        c.add_account("bob@example.com");
        c.add_account("ALICE@example.com");
        assert_eq!(c.all_accounts(), vec!["alice@example.com", "bob@example.com"]);
        assert_eq!(c.apple_id.as_deref(), Some("ALICE@example.com"));
        c.remove_account("alice@example.com");
        assert_eq!(c.all_accounts(), vec!["bob@example.com"]);
        assert_eq!(c.apple_id.as_deref(), Some("bob@example.com"));
    }

    #[test]
    fn add_account_preserves_legacy_apple_id_when_accounts_vec_is_empty() {
        // Legacy config.json had only `apple_id` and no `accounts` array.
        let mut c: Config = serde_json::from_str(r#"{"apple_id":"first@example.com"}"#).unwrap();
        assert!(c.accounts.is_empty());
        c.add_account("second@example.com");
        assert_eq!(c.all_accounts(), vec!["first@example.com", "second@example.com"]);
        assert_eq!(c.apple_id.as_deref(), Some("second@example.com"));
    }

    #[test]
    fn settings_defaults_and_backup_periods_parse() {
        let mut c: Config = serde_json::from_str(r#"{"apple_id":"me@x.com"}"#).unwrap();
        assert!(c.auto_check && c.auto_save);
        assert_eq!(c.parsed_backup_periods(), Ok(None));
        c.backup_periods = Some("2026, 2025-11, 2025-12".into());
        let set = c.parsed_backup_periods().unwrap().unwrap();
        assert!(set.contains(&(2026, 1)) && set.contains(&(2026, 12)));
        assert!(set.contains(&(2025, 11)) && set.contains(&(2025, 12)));
        assert!(!set.contains(&(2025, 10)));
    }

    #[test]
    fn quiet_hours_and_per_account_overrides() {
        assert!(is_quiet_hour("09:00-18:00", 12, 30));
        assert!(!is_quiet_hour("09:00-18:00", 18, 0));
        assert!(is_quiet_hour("22:00-07:00", 23, 15));
        assert!(is_quiet_hour("22:00-07:00", 3, 0));
        assert!(!is_quiet_hour("22:00-07:00", 12, 0));

        let mut c = Config { dest: Some(PathBuf::from("C:\\Base")), ..Config::default() };
        c.add_account("Alice@example.com");
        c.account_overrides.insert(
            "alice@example.com".into(),
            AccountOverride { dest: Some(PathBuf::from("D:\\AlicePhotos")), backup_periods: Some("2026".into()) },
        );
        assert_eq!(c.account_dest(), Some(PathBuf::from("D:\\AlicePhotos")));
        assert_eq!(c.effective_backup_periods(), Some("2026"));
    }

    #[test]
    fn clear_session_removes_only_matching_account_files() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("aliceexamplecom"), "cookie").unwrap();
        std::fs::write(d.path().join("aliceexamplecom.session"), "tok").unwrap();
        std::fs::write(d.path().join("bobexamplecom.session"), "keep").unwrap();
        clear_session_in(d.path(), "alice@example.com");
        assert!(!d.path().join("aliceexamplecom").exists());
        assert!(!d.path().join("aliceexamplecom.session").exists());
        assert!(d.path().join("bobexamplecom.session").exists());
    }
}
