//! "Verify all": re-checks everything copied and reschedules damaged or missing files.
use crate::config::Config;
use crate::layout;
use crate::registry::Registry;
use crate::verify;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// Resolves `(files_dir, registry_db_path)` when verifying a user-selected folder (e.g. an external HD).
/// 1. If `<chosen>/.icopia/registro.db` exists -> uses `<chosen>` and its own registry.
/// 2. Else if `<chosen>/<account>/.icopia/registro.db` exists -> uses `<chosen>/<account>` and its registry.
/// 3. Else if `<chosen>/<account>` is a directory -> uses `<chosen>/<account>` with the active account's registry.
/// 4. Else -> uses `<chosen>` directly with the active account's registry.
pub fn resolve_verify_target(chosen: &Path, cfg: &Config) -> Option<(PathBuf, PathBuf)> {
    let own_db = chosen.join(".icopia").join("registro.db");
    if own_db.is_file() {
        return Some((chosen.to_path_buf(), own_db));
    }
    let account_sub = cfg
        .apple_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|id| chosen.join(layout::sanitize(id)));
    if let Some(sub) = &account_sub {
        let sub_db = sub.join(".icopia").join("registro.db");
        if sub_db.is_file() {
            return Some((sub.clone(), sub_db));
        }
    }
    let default_db = cfg.account_dest()?.join(".icopia").join("registro.db");
    if !default_db.is_file() {
        return None;
    }
    if let Some(sub) = account_sub.filter(|s| s.is_dir()) {
        return Some((sub, default_db));
    }
    Some((chosen.to_path_buf(), default_db))
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct AuditResult {
    pub checked: usize,
    /// (relative path, reason)
    pub bad: Vec<(String, String)>,
}

pub fn verify_all(
    dest: &Path,
    registry: &Mutex<Registry>,
    cancel: &AtomicBool,
    progress: &dyn Fn(usize, usize),
) -> anyhow::Result<AuditResult> {
    verify_periods(dest, registry, cancel, None, progress)
}

pub fn verify_periods(
    dest: &Path,
    registry: &Mutex<Registry>,
    cancel: &AtomicBool,
    periods: Option<&std::collections::BTreeSet<(i32, u8)>>,
    progress: &dyn Fn(usize, usize),
) -> anyhow::Result<AuditResult> {
    let parts = registry.lock().unwrap().verified_parts_in(periods)?;
    let total = parts.len();
    let mut r = AuditResult::default();
    for p in &parts {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let reason = match verify::reverify(&layout::on_disk(dest, &p.path), p.size, &p.extension, p.atypical_structure) {
            Ok(sha) if sha == p.sha256 => None,
            Ok(_) => Some("content changed (different SHA-256)".to_string()),
            Err(f) => Some(f.to_string()),
        };
        if let Some(mut m) = reason {
            registry.lock().unwrap().mark_for_redownload(&p.asset_id, p.kind, &m)?;
            if let Err(e) = quarantine_damaged(dest, &p.path) {
                m = format!("{m} (could not quarantine: {e})");
            }
            r.bad.push((p.path.clone(), m));
        }
        r.checked += 1;
        progress(r.checked, total);
    }
    Ok(r)
}

/// Read-only verification against any folder (e.g. an external HD where copies were moved).
/// Checks existence, size, container structure, and SHA-256 without modifying files or registry state.
pub fn verify_folder_readonly(
    folder: &Path,
    registry: &Mutex<Registry>,
    cancel: &AtomicBool,
    progress: &dyn Fn(usize, usize),
) -> anyhow::Result<AuditResult> {
    let parts = registry.lock().unwrap().verified_parts()?;
    let total = parts.len();
    let mut r = AuditResult::default();
    for p in &parts {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let reason = match verify::reverify(&layout::on_disk(folder, &p.path), p.size, &p.extension, p.atypical_structure) {
            Ok(sha) if sha == p.sha256 => None,
            Ok(_) => Some("content changed (different SHA-256)".to_string()),
            Err(f) => Some(f.to_string()),
        };
        if let Some(m) = reason {
            r.bad.push((p.path.clone(), m));
        }
        r.checked += 1;
        progress(r.checked, total);
    }
    Ok(r)
}

/// Moves a damaged file to `<dest>\.icopia\danados\<unix>_<name>` so it is never
/// adopted as good again. Does nothing if it no longer exists.
fn quarantine_damaged(dest: &Path, rel_path: &str) -> std::io::Result<()> {
    let src = layout::on_disk(dest, rel_path);
    if !src.exists() {
        return Ok(());
    }
    let dir = dest.join(".icopia").join("danados");
    std::fs::create_dir_all(&dir)?;
    let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
    let unix = chrono::Utc::now().timestamp();
    let mut final_dest = dir.join(format!("{unix}_{name}"));
    let mut n = 2;
    while final_dest.exists() {
        final_dest = dir.join(format!("{unix}_{n}_{name}"));
        n += 1;
    }
    std::fs::rename(&src, &final_dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_verify_target_prefers_own_db_then_default_db() {
        let base = tempfile::tempdir().unwrap();
        let hd = tempfile::tempdir().unwrap();
        let mut cfg = Config { dest: Some(base.path().to_path_buf()), ..Config::default() };
        cfg.add_account("user@example.com");

        // Create default account registry.
        let def_db = cfg.account_dest().unwrap().join(".icopia").join("registro.db");
        std::fs::create_dir_all(def_db.parent().unwrap()).unwrap();
        std::fs::write(&def_db, b"").unwrap();

        // Case 4: HD has only photo folders (no .icopia) -> uses HD + default db.
        assert_eq!(resolve_verify_target(hd.path(), &cfg), Some((hd.path().to_path_buf(), def_db.clone())));

        // Case 3: HD has <email>/ subfolder without .icopia -> uses HD/<email> + default db.
        let hd_acc = hd.path().join("user@example.com");
        std::fs::create_dir_all(&hd_acc).unwrap();
        assert_eq!(resolve_verify_target(hd.path(), &cfg), Some((hd_acc.clone(), def_db)));

        // Case 2: HD/<email>/.icopia/registro.db exists -> uses HD/<email> + its own db.
        let hd_sub_db = hd_acc.join(".icopia").join("registro.db");
        std::fs::create_dir_all(hd_sub_db.parent().unwrap()).unwrap();
        std::fs::write(&hd_sub_db, b"").unwrap();
        assert_eq!(resolve_verify_target(hd.path(), &cfg), Some((hd_acc, hd_sub_db)));

        // Case 1: Chosen dir itself has .icopia/registro.db -> uses chosen dir + its own db.
        let hd_own_db = hd.path().join(".icopia").join("registro.db");
        std::fs::create_dir_all(hd_own_db.parent().unwrap()).unwrap();
        std::fs::write(&hd_own_db, b"").unwrap();
        assert_eq!(resolve_verify_target(hd.path(), &cfg), Some((hd.path().to_path_buf(), hd_own_db)));
    }
}
