//! Second copy: a verified mirror of the backup on another disk or a NAS.
//! Only adds files: what is deleted or damaged in the main copy never reaches the mirror.
use crate::catalog;
use crate::config::Config;
use crate::dates;
use crate::disk;
use crate::layout;
use crate::logger;
use crate::registry::{Registry, SavedPart};
use crate::verify;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MirrorEnd {
    #[default]
    Complete,
    /// The disk or NAS is not reachable (or disappeared halfway).
    Missing,
    NoSpace,
    Cancelled,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MirrorReport {
    pub end: MirrorEnd,
    /// Verified files in the main copy.
    pub total: usize,
    /// Of those, how many are now in the second copy.
    pub present: usize,
    pub copied: usize,
    pub bytes: u64,
    /// (relative path, reason)
    pub failed: Vec<(String, String)>,
}

/// Why a folder cannot be used as the second copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadMirror {
    NotFound,
    /// Same folder as the backup, inside it, or containing it.
    Overlaps,
}

/// Checks a folder chosen for the second copy against every backup folder in use.
pub fn check_folder(mirror: &Path, dests: &[PathBuf]) -> std::result::Result<(), BadMirror> {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    if !mirror.is_dir() {
        return Err(BadMirror::NotFound);
    }
    let m = real(mirror);
    if dests.iter().map(|d| real(d)).any(|d| m.starts_with(&d) || d.starts_with(&m)) {
        return Err(BadMirror::Overlaps);
    }
    Ok(())
}

/// Both folders are on the same drive: a second copy there does not survive a disk failure.
pub fn same_drive(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        matches!((std::fs::metadata(a), std::fs::metadata(b)), (Ok(x), Ok(y)) if x.dev() == y.dev())
    }
    #[cfg(not(unix))]
    {
        let prefix = |p: &Path| {
            let p = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
            p.components().next().map(|c| c.as_os_str().to_ascii_lowercase())
        };
        prefix(a).is_some() && prefix(a) == prefix(b)
    }
}

/// File names (lowercase) and sizes per folder, read once: cheap even over the network.
#[derive(Default)]
struct Listing(HashMap<PathBuf, HashMap<String, u64>>);

impl Listing {
    fn size(&mut self, path: &Path) -> Option<u64> {
        let (dir, name) = (path.parent()?, path.file_name()?);
        let files = self.0.entry(dir.to_path_buf()).or_insert_with(|| {
            let Ok(rd) = std::fs::read_dir(dir) else { return HashMap::new() };
            rd.flatten()
                .filter_map(|e| Some((e.file_name().to_string_lossy().to_lowercase(), e.metadata().ok().filter(|m| m.is_file())?.len())))
                .collect()
        });
        files.get(&name.to_string_lossy().to_lowercase()).copied()
    }
}

/// Copies to `mirror` every verified file that is missing there, verifying each one after writing it.
pub fn sync(
    dest: &Path,
    registry: &Mutex<Registry>,
    mirror: &Path,
    cancel: &AtomicBool,
    progress: &dyn Fn(usize, usize),
) -> Result<MirrorReport> {
    let mut r = MirrorReport::default();
    let data_dir = dest.join(".icopia");
    let parts = {
        let mut reg = registry.lock().unwrap();
        reg.set_second_copy_folder(&mirror.to_string_lossy())?;
        reg.second_copy_state()?
    };
    r.total = parts.len();
    if !mirror.is_dir() {
        r.end = MirrorEnd::Missing;
        return Ok(r);
    }
    restore_lost(dest, registry, mirror, cancel)?;
    let mut listing = Listing::default();
    let mut todo = Vec::new();
    for (p, recorded) in parts {
        if recorded && listing.size(&layout::on_disk(mirror, &p.path)) == Some(p.size) {
            r.present += 1;
        } else {
            todo.push((p, recorded));
        }
    }
    let total = todo.len();
    for (i, (p, recorded)) in todo.into_iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            r.end = MirrorEnd::Cancelled;
            return Ok(r);
        }
        progress(i, total);
        if recorded {
            registry.lock().unwrap().forget_second_copy(&p.asset_id, p.kind)?;
        }
        let target = layout::on_disk(mirror, &p.path);
        let result = match listing.size(&target) {
            Some(size) if size == p.size && reverify(&target, &p).is_ok() => Ok(false),
            existing => {
                if !disk::fits(mirror, p.size) {
                    r.end = if mirror.is_dir() { MirrorEnd::NoSpace } else { MirrorEnd::Missing };
                    return Ok(r);
                }
                copy_into(dest, mirror, &p, existing.is_some().then_some("reemplazados"), cancel).map(|_| true)
            }
        };
        match result {
            Ok(copied) => {
                registry.lock().unwrap().record_second_copy(&p.asset_id, p.kind, &p.sha256)?;
                r.present += 1;
                if copied {
                    r.copied += 1;
                    r.bytes += p.size;
                }
            }
            Err(_) if cancel.load(Ordering::Relaxed) => {
                r.end = MirrorEnd::Cancelled;
                return Ok(r);
            }
            Err(_) if !mirror.is_dir() => {
                r.end = MirrorEnd::Missing;
                return Ok(r);
            }
            Err(e) if e.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == ErrorKind::StorageFull) => {
                r.end = MirrorEnd::NoSpace;
                return Ok(r);
            }
            Err(e) => {
                logger::write(&data_dir, &format!("ERROR second copy {}: {e:#}", p.path));
                r.failed.push((p.path, format!("{e:#}")));
            }
        }
    }
    progress(total, total);
    save_index(dest, registry, mirror, r.copied > 0)?;
    Ok(r)
}

/// Files damaged while the second copy was unplugged and no longer in iCloud: this is the only place left.
fn restore_lost(dest: &Path, registry: &Mutex<Registry>, mirror: &Path, cancel: &AtomicBool) -> Result<()> {
    let lost = registry.lock().unwrap().lost_in_second_copy()?;
    for p in lost {
        if repair(dest, mirror, &p, cancel).unwrap_or(false) {
            let atypical = verify::verify_file(&layout::on_disk(dest, &p.path), p.size, &p.extension).is_err();
            registry.lock().unwrap().mark_verified_with(&p.asset_id, p.kind, &p.sha256, atypical)?;
            logger::write(&dest.join(".icopia"), &format!("OK repaired from the second copy {}", p.path));
        }
    }
    Ok(())
}

/// Result of the last sync, for the panel.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MirrorStatus {
    pub end: MirrorEnd,
    pub failed: usize,
    pub unix: i64,
}

const STATUS_KEY: &str = "segunda_copia_estado";

pub fn status(reg: &Registry) -> Option<MirrorStatus> {
    serde_json::from_str(&reg.read_meta(STATUS_KEY).ok()??).ok()
}

/// What follows every backup: catalog, daily copy of the registry, and second copy if configured.
/// A failure here is logged and never spoils the backup itself.
pub fn finish(dest: &Path, registry: &Mutex<Registry>, cfg: &Config, cancel: &AtomicBool, progress: &dyn Fn(usize, usize)) -> Option<MirrorReport> {
    let log = |what: &str, e: anyhow::Error| logger::write(&dest.join(".icopia"), &format!("ERROR {what}: {e:#}"));
    if let Err(e) = catalog::save(dest, &mut registry.lock().unwrap()) {
        log("saving the catalog", e);
    }
    if let Err(e) = crate::recover::daily_backup(dest, &registry.lock().unwrap()) {
        log("copying the registry", e);
    }
    match dates::set_saved(dest, registry, dates::DONE_KEY, "1", cancel) {
        Ok(0) => {}
        Ok(n) => logger::write(&dest.join(".icopia"), &format!("INFO capture date set on {n} files saved earlier")),
        Err(e) => log("setting capture dates", e),
    }
    let folder = cfg.account_mirror()?;
    cfg.ensure_account_mirror();
    match sync(dest, registry, &folder, cancel, progress) {
        Ok(r) => {
            logger::write(
                &dest.join(".icopia"),
                &format!("INFO second copy ({:?}): {} of {} files, {} copied, {} failed", r.end, r.present, r.total, r.copied, r.failed.len()),
            );
            if r.end == MirrorEnd::Complete {
                if let Err(e) = dates::set_saved(&folder, registry, dates::MIRROR_KEY, &folder.to_string_lossy(), cancel) {
                    log("setting capture dates in the second copy", e);
                }
            }
            let s = MirrorStatus { end: r.end, failed: r.failed.len(), unix: chrono::Utc::now().timestamp() };
            let _ = registry.lock().unwrap().save_meta(STATUS_KEY, &serde_json::to_string(&s).expect("status as JSON"));
            Some(r)
        }
        Err(e) => {
            log("second copy", e);
            None
        }
    }
}

/// Registry and catalog next to the mirrored photos, so that folder can be verified and recovered on its own.
fn save_index(dest: &Path, registry: &Mutex<Registry>, mirror: &Path, changed: bool) -> Result<()> {
    let db = mirror.join(".icopia").join("registro.db");
    let old = std::fs::metadata(&db).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_none_or(|e| e.as_secs() > 86_400);
    if changed || old {
        registry.lock().unwrap().copy_to(&db).context("saving the registry in the second copy")?;
    }
    let source = dest.join(catalog::FILE);
    if source.is_file() {
        let read = |p: &Path| std::fs::read(p).ok();
        let target = mirror.join(catalog::FILE);
        let bytes = std::fs::read(&source)?;
        if read(&target).as_deref() != Some(&bytes[..]) {
            write_atomic(&target, &bytes)?;
        }
    }
    Ok(())
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let tmp = path.with_extension("tmp");
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn reverify(path: &Path, p: &SavedPart) -> Result<()> {
    let sha = verify::reverify(path, p.size, &p.extension, p.atypical_structure).map_err(|e| anyhow::anyhow!("{e}"))?;
    anyhow::ensure!(sha == p.sha256, "content changed (different SHA-256)");
    Ok(())
}

/// Copies one file between the main folder and the second copy (either way). Nothing is left under its
/// final name unless it was read back from `to` and matches the registered SHA-256. A different file already
/// there goes to `.icopia\\<old>`.
fn copy_into(from: &Path, to: &Path, p: &SavedPart, old: Option<&str>, cancel: &AtomicBool) -> Result<()> {
    let source = layout::on_disk(from, &p.path);
    let target = layout::on_disk(to, &p.path);
    let dir = target.parent().context("invalid path")?;
    std::fs::create_dir_all(dir)?;
    let mut tmp = target.as_os_str().to_owned();
    tmp.push(".copy");
    let tmp = PathBuf::from(tmp);
    let r = (|| -> Result<()> {
        let mut input = std::fs::File::open(&source)?;
        let mut out = std::fs::File::create(&tmp)?;
        let mut h = Sha256::new();
        let mut buf = vec![0u8; 1 << 20];
        loop {
            anyhow::ensure!(!cancel.load(Ordering::Relaxed), "cancelled");
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
            out.write_all(&buf[..n])?;
        }
        anyhow::ensure!(hex::encode(h.finalize()) == p.sha256, "the source file changed or is damaged (different SHA-256)");
        out.sync_all()?;
        let _ = input.metadata().and_then(|m| dates::copy(&m, &out));
        drop(out);
        reverify(&tmp, p).context("after copying")?;
        if let Some(folder) = old {
            set_aside(to, &p.path, folder)?;
        }
        std::fs::rename(&tmp, &target)?;
        Ok(())
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

/// Brings a damaged or missing file back from the second copy. `Ok(false)`: it is not there in good condition.
pub fn repair(dest: &Path, mirror: &Path, p: &SavedPart, cancel: &AtomicBool) -> Result<bool> {
    let good = layout::on_disk(mirror, &p.path);
    if !std::fs::metadata(&good).is_ok_and(|m| m.is_file() && m.len() == p.size) || reverify(&good, p).is_err() {
        return Ok(false);
    }
    copy_into(mirror, dest, p, Some("danados"), cancel)?;
    Ok(true)
}

/// Re-reads the second copy. Damaged files are set aside and copied again on the next sync.
pub fn verify_copy(
    dest: &Path,
    registry: &Mutex<Registry>,
    mirror: &Path,
    cancel: &AtomicBool,
    progress: &dyn Fn(usize, usize),
) -> Result<Vec<(String, String)>> {
    let parts: Vec<SavedPart> = registry.lock().unwrap().second_copy_state()?.into_iter().filter(|(_, ok)| *ok).map(|(p, _)| p).collect();
    let mut bad = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let target = layout::on_disk(mirror, &p.path);
        if let Err(e) = reverify(&target, p) {
            // Unplugged halfway: nothing to conclude about the files.
            if !mirror.is_dir() {
                break;
            }
            registry.lock().unwrap().forget_second_copy(&p.asset_id, p.kind)?;
            if target.exists() {
                if let Err(e) = set_aside(mirror, &p.path, "danados") {
                    logger::write(&dest.join(".icopia"), &format!("ERROR second copy, setting aside {}: {e:#}", p.path));
                }
            }
            bad.push((p.path.clone(), format!("{e:#}")));
        }
        progress(i + 1, parts.len());
    }
    Ok(bad)
}

/// Moves `<root>\<rel>` to `<root>\.icopia\<folder>\<unix>_<name>`.
pub(crate) fn set_aside(root: &Path, rel: &str, folder: &str) -> std::io::Result<()> {
    let src = layout::on_disk(root, rel);
    if !src.exists() {
        return Ok(());
    }
    let dir = root.join(".icopia").join(folder);
    std::fs::create_dir_all(&dir)?;
    let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
    let unix = chrono::Utc::now().timestamp();
    let mut target = dir.join(format!("{unix}_{name}"));
    let mut n = 2;
    while target.exists() {
        target = dir.join(format!("{unix}_{n}_{name}"));
        n += 1;
    }
    std::fs::rename(&src, &target)
}
