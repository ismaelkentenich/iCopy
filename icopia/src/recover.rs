//! Rebuilds a lost or damaged registry from what is on disk, without downloading everything again.
//! Sources, most recent first: `iCopy-catalog.json`, the daily copy of the registry, and the second copy. Anything still
//! unknown after listing iCloud is matched by name, month, and exact size (see `adopt_files`).
use crate::catalog::{self, Catalog};
use crate::layout;
use crate::logger;
use crate::mirror;
use crate::model::PartKind;
use crate::registry::{CatalogAsset, CatalogPart, PartJob, Registry, SavedPart};
use crate::verify;
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// The next listing must look for files that are already in the folder.
const ADOPT_KEY: &str = "adoptar_archivos";
/// Library name for files that exist only in the folder.
pub const LOCAL_LIBRARY: &str = "Local";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rebuilt {
    /// The registry was unreadable: it was kept as `registro.danado-*.db`.
    pub was_damaged: bool,
    /// Items recovered from a registry copy or catalog.
    pub items: usize,
    /// Files brought back from the second copy.
    pub repaired: usize,
    /// Files that were registered but are in neither copy.
    pub missing: usize,
}

pub fn db_path(dest: &Path) -> PathBuf {
    dest.join(".icopia").join("registro.db")
}

fn backup_path(dest: &Path) -> PathBuf {
    dest.join(".icopia").join("registro.bak.db")
}

fn is_corruption(e: &anyhow::Error) -> bool {
    use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
    e.chain().any(|c| matches!(
        c.downcast_ref::<rusqlite::Error>().and_then(|e| e.sqlite_error_code()),
        Some(DatabaseCorrupt | NotADatabase)
    ))
}

/// Opens the registry; if it is damaged, moves it aside (never deletes it); if it is empty, rebuilds it.
/// Must hold the destination lock.
pub fn open(dest: &Path, mirror: Option<&Path>) -> Result<(Registry, Option<Rebuilt>)> {
    let path = db_path(dest);
    let mut r = Rebuilt::default();
    // Touching the main table is enough to notice the usual damage on every start.
    let opened = Registry::open(&path).and_then(|reg| reg.is_blank().map(|b| (reg, b)));
    let (mut reg, blank) = match opened {
        Ok(ok) => ok,
        Err(e) if is_corruption(&e) => {
            r.was_damaged = true;
            logger::write(&dest.join(".icopia"), &format!("ERROR damaged registry ({e:#}); rebuilding it"));
            set_registry_aside(dest)?;
            (Registry::open(&path)?, true)
        }
        Err(e) => return Err(e),
    };
    if !blank {
        return Ok((reg, None));
    }
    rebuild(dest, mirror, &mut reg, &mut r)?;
    let found = r != Rebuilt::default();
    Ok((reg, found.then_some(r)))
}

fn set_registry_aside(dest: &Path) -> Result<()> {
    let path = db_path(dest);
    let target = path.with_file_name(format!("registro.danado-{}.db", chrono::Utc::now().timestamp()));
    // The panel may have it open for an instant.
    let mut tries = 0;
    while let Err(e) = std::fs::rename(&path, &target) {
        tries += 1;
        if tries == 20 {
            return Err(e).context("setting the damaged registry aside");
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    for ext in ["-wal", "-shm"] {
        let side = |p: &Path| PathBuf::from(format!("{}{ext}", p.display()));
        if side(&path).exists() {
            std::fs::rename(side(&path), side(&target)).context("setting the damaged registry aside")?;
        }
    }
    Ok(())
}

fn rebuild(dest: &Path, mirror: Option<&Path>, reg: &mut Registry, r: &mut Rebuilt) -> Result<()> {
    let data_dir = dest.join(".icopia");
    let from_db = |p: PathBuf| -> Option<Catalog> {
        p.is_file().then(|| {
            // Opened from a temporary copy: an older version may need its columns added.
            let tmp = data_dir.join("registro.leer.db");
            let c = std::fs::copy(&p, &tmp).map_err(anyhow::Error::from).and_then(|_| Registry::open(&tmp)).and_then(|r| Catalog::from_registry(&r));
            for ext in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{ext}", tmp.display()));
            }
            c.map_err(|e| logger::write(&data_dir, &format!("WARN cannot use {}: {e:#}", p.display()))).ok()
        })?
    };
    let from_json = |p: PathBuf| -> Option<Catalog> {
        p.is_file().then(|| Catalog::read(&p).map_err(|e| logger::write(&data_dir, &format!("WARN {e:#}"))).ok())?
    };
    let sources = [
        from_json(dest.join(catalog::FILE)),
        from_db(backup_path(dest)),
        mirror.and_then(|m| from_json(m.join(catalog::FILE))),
        mirror.and_then(|m| from_db(db_path(m))),
    ];
    // Older sources only add what the previous ones lack.
    let mut any = false;
    for c in sources.into_iter().flatten() {
        any |= !c.items.is_empty();
        c.import(reg)?;
    }
    if any {
        r.items = reg.catalog_assets()?.len();
        reconcile(dest, mirror, reg, r)?;
    }
    if has_photos(dest) {
        reg.save_meta(ADOPT_KEY, "1")?;
    }
    if r.items > 0 || r.was_damaged {
        logger::write(&data_dir, &format!("INFO registry rebuilt: {} items, {} files from the second copy, {} missing", r.items, r.repaired, r.missing));
    }
    Ok(())
}

/// What the recovered registry says must be in the folder: if it is not, from the second copy or pending again.
fn reconcile(dest: &Path, mirror: Option<&Path>, reg: &mut Registry, r: &mut Rebuilt) -> Result<()> {
    for p in reg.verified_parts()? {
        if std::fs::metadata(layout::on_disk(dest, &p.path)).is_ok_and(|m| m.is_file() && m.len() == p.size) {
            continue;
        }
        let repaired = mirror.is_some_and(|m| mirror::repair(dest, m, &p, &AtomicBool::new(false)).unwrap_or(false));
        if repaired {
            r.repaired += 1;
        } else {
            reg.mark_for_redownload(&p.asset_id, p.kind, "file does not exist")?;
            r.missing += 1;
        }
    }
    Ok(())
}

fn year_folders(dest: &Path) -> Vec<PathBuf> {
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    let dirs = |p: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(p).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()).unwrap_or_default()
    };
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut months: Vec<PathBuf> = dirs(dest)
        .into_iter()
        .filter(|y| digits(&name(y), 4))
        .flat_map(|y| dirs(&y))
        .filter(|m| name(m).split_once('-').is_some_and(|(y, m)| digits(y, 4) && digits(m, 2)))
        .collect();
    months.sort();
    months
}

fn has_photos(dest: &Path) -> bool {
    year_folders(dest).iter().any(|m| std::fs::read_dir(m).is_ok_and(|mut rd| rd.next().is_some()))
}

/// Ask the next listing to look for files already in the folder.
pub fn request_adoption(reg: &mut Registry) -> Result<()> {
    reg.save_meta(ADOPT_KEY, "1")
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Adopted {
    /// Matched with an item in iCloud: not downloaded again.
    pub matched: usize,
    /// Only in the folder.
    pub local: usize,
}

/// After a complete listing: files in the folder that the registry does not know, if a recovery asked for it.
/// A match by name, month, size, and structure is not proof of being identical to iCloud's, so those files
/// count as backed up but are not freed from iCloud until downloaded and compared.
pub fn adopt_files(dest: &Path, registry: &Mutex<Registry>, cancel: &AtomicBool, progress: &dyn Fn(usize, usize)) -> Result<Option<Adopted>> {
    let (pending, known) = {
        let reg = registry.lock().unwrap();
        if reg.read_meta(ADOPT_KEY)?.is_none() {
            return Ok(None);
        }
        (reg.pending_parts(i64::MAX, None)?, reg.known_paths()?)
    };
    // Unknown files by registry path in lowercase.
    let mut files: HashMap<String, (String, u64)> = HashMap::new();
    for month in year_folders(dest) {
        let rel = month.strip_prefix(dest)?.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("\\");
        for e in std::fs::read_dir(&month)?.flatten() {
            let Ok(m) = e.metadata() else { continue };
            let path = format!("{rel}\\{}", e.file_name().to_string_lossy());
            let key = path.to_lowercase();
            if m.is_file() && !known.contains(&key) && ![".part", ".part2", ".meta", ".copy", ".tmp"].iter().any(|x| key.ends_with(x)) {
                files.insert(key, (path, m.len()));
            }
        }
    }
    let total = files.len();
    let mut done = 0;
    let mut r = Adopted::default();
    for (job, key) in matches(&pending, &files) {
        if cancel.load(Ordering::Relaxed) {
            return Ok(Some(r));
        }
        let (path, _) = files.remove(&key).expect("matched file");
        done += 1;
        progress(done, total);
        if let Ok(sha) = verify::verify_file(&layout::on_disk(dest, &path), job.size, &job.extension) {
            registry.lock().unwrap().adopt_part(&job.asset_id, job.kind, &path, &sha, true)?;
            r.matched += 1;
        }
    }
    for (path, size) in files.into_values() {
        if cancel.load(Ordering::Relaxed) {
            return Ok(Some(r));
        }
        done += 1;
        progress(done, total);
        r.local += usize::from(add_local(dest, registry, &path, size)?);
    }
    {
        let mut reg = registry.lock().unwrap();
        reg.delete_meta(ADOPT_KEY)?;
        // What was just found may have been copied by hand and lost its date.
        reg.delete_meta(crate::dates::DONE_KEY)?;
    }
    logger::write(&dest.join(".icopia"), &format!("INFO files found in the folder: {} match iCloud, {} only local", r.matched, r.local));
    Ok(Some(r))
}

/// Pairs pending parts with files. Ambiguous ones (same name, month, and size) are left out: they are downloaded.
fn matches<'a>(pending: &'a [PartJob], files: &HashMap<String, (String, u64)>) -> Vec<(&'a PartJob, String)> {
    let mut by_file: HashMap<String, Vec<&PartJob>> = HashMap::new();
    for j in pending {
        let Ok(date) = layout::parse_date(&j.date) else { continue };
        let folder = layout::relative_folder(&date);
        let key = |suffix: Option<&str>| format!("{folder}\\{}", layout::part_filename(&j.base_name, j.kind, &j.extension, suffix)).to_lowercase();
        // The name with the id suffix belongs to this item for sure; the plain one, only if nobody else claims it.
        for k in [key(Some(&layout::id_suffix(&j.asset_id))), key(None)] {
            if files.get(&k).is_some_and(|(_, size)| *size == j.size) {
                by_file.entry(k).or_default().push(j);
                break;
            }
        }
    }
    let mut out: Vec<_> = by_file.into_iter().filter(|(_, v)| v.len() == 1).map(|(k, v)| (v[0], k)).collect();
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

/// Photo that exists only in the folder: registered to be verified, mirrored, and shown.
fn add_local(dest: &Path, registry: &Mutex<Registry>, path: &str, size: u64) -> Result<bool> {
    let disk = layout::on_disk(dest, path);
    let Some((name, ext)) = disk.file_name().and_then(|n| n.to_str()).and_then(|n| n.rsplit_once('.')) else { return Ok(false) };
    if size == 0 || !is_media(ext) {
        return Ok(false);
    }
    let Ok(sha256) = verify::verify_file(&disk, size, ext) else { return Ok(false) };
    let Some(month) = path.split('\\').nth(1) else { return Ok(false) };
    // Without metadata only the month is certain.
    let date = std::fs::metadata(&disk)
        .and_then(|m| m.modified())
        .map(|t| chrono::DateTime::<chrono::Local>::from(t).to_rfc3339())
        .ok()
        .filter(|d| d.starts_with(month))
        .unwrap_or_else(|| format!("{month}-01T00:00:00+00:00"));
    let id = format!("local:{}", path.to_lowercase());
    registry.lock().unwrap().import_asset(&CatalogAsset {
        id: id.clone(),
        library: LOCAL_LIBRARY.into(),
        base_name: name.into(),
        date,
        added_unix: None,
        releasable: false,
        favorite: false,
        hidden: false,
        deleted: None,
        delete_session: None,
        parts: vec![CatalogPart {
            saved: SavedPart { asset_id: id, kind: PartKind::Original, path: path.into(), size, extension: ext.to_uppercase(), sha256, atypical_structure: false },
            checksum: String::new(),
            unproven: true,
        }],
    })?;
    Ok(true)
}

fn is_media(ext: &str) -> bool {
    const MEDIA: [&str; 20] = [
        "jpg", "jpeg", "png", "heic", "heif", "gif", "webp", "tif", "tiff", "bmp", "dng", "avif", "mov", "mp4", "m4v", "3gp", "avi", "mkv", "cr2", "nef",
    ];
    MEDIA.contains(&ext.to_ascii_lowercase().as_str())
}

/// Copy of the registry next to it, at most once a day: `.icopia\registro.bak.db`.
pub fn daily_backup(dest: &Path, reg: &Registry) -> Result<bool> {
    let path = backup_path(dest);
    let recent = std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|e| e.as_secs() < 86_400);
    if recent || reg.is_blank()? {
        return Ok(false);
    }
    // A damaged registry must not replace a good copy.
    reg.check_integrity()?;
    reg.copy_to(&path)?;
    Ok(true)
}
