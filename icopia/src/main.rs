use anyhow::{anyhow, bail, Context, Result};
use icopia::audit;
use icopia::bridge::Bridge;
use icopia::config::{self, Config};
use icopia::criteria::Criteria;
use icopia::download;
use icopia::engine::{self, ListingResult, ProgressEvent, RoundEnd, RoundOptions};
use icopia::lock;
use icopia::mirror::{self, BadMirror, MirrorEnd};
use icopia::login::{LoginFlow, Step};
use icopia::model::PERSONAL_LIBRARY;
use icopia::power::KeepAwake;
use icopia::registry::Registry;
use icopia::recover;
use icopia::release;
use icopia::release_progress::{self, ReleasePhase, Tracker};
use icopia::source::IcloudSource;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

const HELP: &str = "icopia — back up your iCloud Photos to your PC

Usage:
  icopia --version               Show version
  icopia dest <folder>           Set destination folder for photos
  icopia login                   Sign in to iCloud (password + 2FA code)
  icopia logout                  Sign out of the active iCloud account
  icopia diagnose                Check session and verify downloads work
  icopia scan [--all | --periods SPEC] List iCloud and report pending files without downloading
  icopia copy [--periods SPEC]   Copy and verify any missing files
  icopia status                  Summary of backed-up items
  icopia verify [--periods SPEC | --dir <folder>] Validate local copies (all by default)
  icopia mirror <folder> | --off Set (or stop using) a second copy on another disk or NAS
  icopia mirror                  Update the second copy now
  icopia recover [--redownload-unproven]
                                 Rebuild the registry from the folder, repair damaged files, and
                                 download only what is missing
  icopia free [--days N | --years 2011-2019,2021 | --until-year 2025]
                                 Delete already-copied & verified items from iCloud
                                 (asks confirmation; always keeps at least the last 30 days)
  icopia restore --last | --session ID
                                 Restore items from \"Recently Deleted\" for a release session
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let pause = args.iter().any(|a| a == "--pause" || a == "--pausa");
    let args: Vec<String> = args
        .into_iter()
        .filter(|a| a != "--pause" && a != "--pausa")
        .collect();
    let r = run(&args);
    if config::take_restored() {
        eprintln!("\nNote: the settings file was damaged and was restored from its last copy.");
    }
    if let Err(e) = &r {
        eprintln!("\nError: {e:#}");
    }
    if pause {
        eprint!("\nPress Enter to close...");
        let _ = io::stdin().lock().read_line(&mut String::new());
    }
    if r.is_err() {
        std::process::exit(1);
    }
}

fn run(args: &[String]) -> Result<()> {
    match args.first().map(String::as_str) {
        Some("--version") | Some("-V") => {
            println!("iCopy {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("dest") | Some("destino") => cmd_dest(args.get(1)),
        Some("login") => cmd_login(),
        Some("logout") => cmd_logout(),
        Some("diagnose") | Some("diagnostico") => cmd_diagnose(),
        Some("copy") | Some("copiar") => cmd_copy(args),
        Some("scan") | Some("varrer") => cmd_copy(args),
        Some("status") | Some("estado") => cmd_status(),
        Some("verify") | Some("verificar") => cmd_verify(&args[1..]),
        Some("mirror") | Some("espejo") => cmd_mirror(args.get(1)),
        Some("recover") | Some("recuperar") => cmd_recover(args),
        Some("free") | Some("liberar") => cmd_free(args),
        Some("restore") | Some("restaurar") => cmd_restore(args),
        _ => {
            print!("{HELP}");
            Ok(())
        }
    }
}

fn option<'a>(args: &'a [String], name: &str, alias: Option<&str>) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name || alias.is_some_and(|al| a == al))
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn prompt(text: &str) -> Result<String> {
    print!("{text}");
    io::stdout().flush()?;
    let mut s = String::new();
    io::stdin().lock().read_line(&mut s)?;
    Ok(s.trim().to_string())
}

fn open_bridge(cfg: &Config) -> Result<Bridge> {
    let apple_id = cfg
        .apple_id
        .as_deref()
        .context("No Apple ID configured: run `icopia login`")?;
    Bridge::start(apple_id, &config::session_dir(), &config::bridge_log())
}

fn cmd_dest(path: Option<&String>) -> Result<()> {
    let path = PathBuf::from(path.context("Usage: icopia dest <folder>")?);
    std::fs::create_dir_all(&path).with_context(|| format!("cannot create {}", path.display()))?;
    let mut cfg = Config::load()?;
    cfg.dest = Some(path.clone());
    cfg.save()?;
    println!("Destination: {}", path.display());
    Ok(())
}

fn cmd_login() -> Result<()> {
    let mut cfg = Config::load()?;
    let default = cfg.apple_id.clone().unwrap_or_default();
    let typed = prompt(&format!("Apple ID [{default}]: "))?;
    let apple_id = if typed.is_empty() { default } else { typed };
    if apple_id.is_empty() {
        bail!("Apple ID is required");
    }
    let password = rpassword::prompt_password("Password (not stored): ")?;
    let bridge = Bridge::start(&apple_id, &config::session_dir(), &config::bridge_log())?;
    let mut flow = LoginFlow::new(bridge);
    let mut step = flow.sign_in(&password);
    while step == Step::AskCode {
        let code = prompt("6-digit code shown on your iPhone: ")?;
        step = match flow.verify(&code) {
            Step::Retry(m) => {
                println!("{m}");
                Step::AskCode
            }
            other => other,
        };
    }
    match step {
        Step::Done => {}
        Step::Retry(m) | Step::Failed(m) => bail!("{m}"),
        Step::AskCode => unreachable!(),
    }
    cfg.add_account(&apple_id);
    cfg.save()?;
    println!("Signed in. Session lasts ~2 months; icopia will notify you when it expires.");
    Ok(())
}

fn cmd_logout() -> Result<()> {
    let mut cfg = Config::load()?;
    let Some(id) = cfg.apple_id.clone() else {
        println!("Not signed in.");
        return Ok(());
    };
    config::clear_session_for(&id);
    cfg.remove_account(&id);
    cfg.save()?;
    println!("Signed out of {id}. Local photos were not touched.");
    if let Some(next) = &cfg.apple_id {
        println!("Active account switched to {next}.");
    }
    Ok(())
}

fn cmd_diagnose() -> Result<()> {
    let cfg = Config::load()?;
    let mut bridge = open_bridge(&cfg)?;
    bridge.session().map_err(|e| anyhow!("{e}"))?;
    println!("Session: valid");
    let (mut assets, mut parts, mut bytes, mut shared) = (0u64, 0u64, 0u64, 0u64);
    let mut first: Option<(String, u64)> = None;
    let total = bridge
        .list(&mut |a| {
            assets += 1;
            if a.library != PERSONAL_LIBRARY {
                shared += 1;
            }
            for p in &a.parts {
                parts += 1;
                bytes += p.size;
                if first.is_none() {
                    first = Some((p.url.clone(), p.size));
                }
            }
            if assets % 500 == 0 {
                eprint!("\r  listed {assets}...");
            }
            true
        })
        .map_err(|e| anyhow!("{e}"))?;
    println!(
        "\nIn iCloud: {total} items ({shared} from Shared Photo Library), {parts} files, {:.1} GB",
        bytes as f64 / 1e9
    );
    let (url, size) = first.context("Library is empty")?;
    let end = size.min(1024).saturating_sub(1);
    let resp = reqwest::blocking::Client::new()
        .get(&url)
        .header("Range", format!("bytes=0-{end}"))
        .send()?;
    let status = resp.status().as_u16();
    let range = resp
        .headers()
        .get("content-range")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("-")
        .to_string();
    println!("Test download without cookies: HTTP {status}, Content-Range: {range}");
    match status {
        206 => println!("OK: downloads work and support resuming."),
        200 => println!("WARNING: works, but server ignores Range (mid-file resume unavailable)."),
        _ => bail!("Direct download failed: check configuration before continuing."),
    }
    Ok(())
}

fn dest_of(cfg: &Config) -> Result<PathBuf> {
    let base = cfg
        .dest
        .as_ref()
        .context("No destination configured: run `icopia dest <folder>`")?;
    if !base.is_dir() {
        return Ok(cfg.account_dest().expect("base exists"));
    }
    cfg.ensure_account_dest()?
        .context("No destination configured: run `icopia dest <folder>`")
}

fn open_registry(dest: &Path) -> Result<Registry> {
    Registry::open(&dest.join(".icopia").join("registro.db"))
}

fn print_summary(reg: &Registry) -> Result<()> {
    let r = reg.summary()?;
    println!(
        "Known iCloud items: {} (complete: {})",
        r.assets, r.complete_assets
    );
    println!(
        "Verified files: {} of {} ({:.1} of {:.1} GB)",
        r.verified,
        r.parts,
        r.verified_bytes as f64 / 1e9,
        r.total_bytes as f64 / 1e9
    );
    println!(
        "Pending: {}   With error: {}   Deleted from iCloud: {}",
        r.pending, r.with_error, r.deleted_icloud
    );
    if r.atypical_structure > 0 {
        println!(
            "Atypical structure (confirmed by double download): {}",
            r.atypical_structure
        );
    }
    if let Some(m) = reg.list_mark()? {
        if let Some(f) = chrono::DateTime::from_timestamp(m, 0) {
            println!(
                "Last iCloud listing: {}",
                f.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M")
            );
        }
    }
    let errors = reg.errors(10)?;
    if !errors.is_empty() {
        println!("Recent errors:");
        for e in errors {
            println!("  - {e}");
        }
    }
    Ok(())
}

fn cmd_status() -> Result<()> {
    let cfg = Config::load()?;
    let dest = dest_of(&cfg)?;
    println!("Destination: {}", dest.display());
    let reg = open_registry(&dest)?;
    print_summary(&reg)?;
    if let Some(m) = cfg.account_mirror() {
        let s = reg.second_copy_stats()?;
        let connected = if m.is_dir() { "" } else { " (not connected)" };
        println!("Second copy: {} of {} files in {}{connected}", s.files, s.total, m.display());
    }
    let unproven = reg.unproven_count()?;
    if unproven > 0 {
        println!("Found in the folder but not compared with iCloud: {unproven} (never freed from iCloud; `icopia recover --redownload-unproven` compares them)");
    }
    Ok(())
}

fn cmd_mirror(arg: Option<&String>) -> Result<()> {
    let mut cfg = Config::load()?;
    if arg.map(String::as_str) == Some("--off") {
        cfg.mirror = None;
        cfg.save()?;
        println!("Second copy turned off. Its files were not touched.");
        return Ok(());
    }
    if let Some(folder) = arg {
        let folder = PathBuf::from(folder);
        mirror::check_folder(&folder, &cfg.all_dests()).map_err(|e| match e {
            BadMirror::NotFound => anyhow!("Folder not found: {}", folder.display()),
            BadMirror::Overlaps => anyhow!("The second copy must be outside the backup folder"),
        })?;
        if cfg.dest.as_ref().is_some_and(|d| mirror::same_drive(d, &folder)) {
            println!("WARNING: it is on the same drive as the backup; if that drive fails, both copies are lost.");
        }
        cfg.mirror = Some(folder);
        cfg.save()?;
    }
    if cfg.mirror.is_none() {
        bail!("Usage: icopia mirror <folder>");
    }
    let dest = dest_of(&cfg)?;
    let _lock = lock::try_acquire(&dest.join(".icopia"))?.context("A backup is currently running; try again later.")?;
    let registry = Mutex::new(open_registry(&dest)?);
    finish_backup(&cfg, &dest, &registry)
}

/// Catalog, registry copy, and second copy (if configured).
fn finish_backup(cfg: &Config, dest: &Path, registry: &Mutex<Registry>) -> Result<()> {
    let r = mirror::finish(dest, registry, cfg, &AtomicBool::new(false), &|done, total| {
        if total > 0 && (done % 20 == 0 || done == total) {
            eprint!("\rSecond copy {done}/{total}...");
        }
    });
    if let Some(r) = r {
        eprintln!();
        println!("Second copy: {} of {} files ({} new, {} failed)", r.present, r.total, r.copied, r.failed.len());
        for (path, m) in r.failed.iter().take(20) {
            println!("  - {path}: {m}");
        }
        match r.end {
            MirrorEnd::Missing => println!("WARNING: the second copy is not connected."),
            MirrorEnd::NoSpace => println!("WARNING: not enough free space for the second copy."),
            MirrorEnd::Complete | MirrorEnd::Cancelled => {}
        }
    }
    Ok(())
}

fn cmd_recover(args: &[String]) -> Result<()> {
    let cfg = Config::load()?;
    let dest = dest_of(&cfg)?;
    {
        let _lock = lock::try_acquire(&dest.join(".icopia"))?.context("A backup is currently running; try again later.")?;
        let second = cfg.ensure_account_mirror();
        let (mut reg, rebuilt) = recover::open(&dest, second.as_deref())?;
        if let Some(r) = rebuilt {
            println!("Registry rebuilt: {} items, {} files from the second copy, {} missing", r.items, r.repaired, r.missing);
        }
        recover::request_adoption(&mut reg)?;
        if args.iter().any(|a| a == "--redownload-unproven") {
            println!("Files to download again and compare: {}", reg.redownload_unproven()?);
        }
        let registry = Mutex::new(reg);
        let r = audit::verify_and_repair(&dest, &registry, &AtomicBool::new(false), None, second.as_deref(), &|done, total| {
            if done % 100 == 0 || done == total {
                eprint!("\rChecking {done}/{total}...");
            }
        })?;
        eprintln!();
        println!("Checked: {}   Repaired from the second copy: {}   To download again: {}   In neither place: {}", r.checked, r.repaired.len(), r.bad.len() - r.lost.len(), r.lost.len());
    }
    cmd_copy(&["copy".to_string()])
}

fn cmd_copy(args: &[String]) -> Result<()> {
    let scan_only = matches!(args.first().map(String::as_str), Some("scan" | "varrer"));
    let cfg = Config::load()?;
    let dest = dest_of(&cfg)?;
    let month = option(args, "--month", Some("--mes")).map(str::to_string);
    let periods = match option(args, "--periods", Some("--periodos")) {
        Some(spec) => {
            Some(icopia::criteria::parse_periods(spec).map_err(|e| anyhow!("--periods: {e}"))?)
        }
        None if args.iter().any(|a| a == "--all") => None,
        None => cfg
            .parsed_backup_periods()
            .map_err(|e| anyhow!("backup_periods: {e}"))?,
    };
    let data_dir = dest.join(".icopia");
    let _lock = lock::try_acquire(&data_dir)?
        .context("Another backup is already running (tray icon?). Pause it first.")?;
    let _power = KeepAwake::activate();
    let (reg, rebuilt) = recover::open(&dest, cfg.ensure_account_mirror().as_deref())?;
    if let Some(r) = rebuilt {
        println!("Registry rebuilt: {} items, {} files from the second copy, {} missing", r.items, r.repaired, r.missing);
    }
    let registry = Mutex::new(reg);
    if !scan_only {
        registry.lock().unwrap().retry_now()?;
    }
    let http = download::client();
    let cancel = AtomicBool::new(false);
    let progress = |a: ProgressEvent| match a {
        ProgressEvent::Listing { seen } => eprint!("\rChecking iCloud... {seen} items      "),
        ProgressEvent::Copying {
            done,
            total,
            current,
        }
        | ProgressEvent::CopyingBytes {
            done,
            total,
            current,
            ..
        } => eprint!("\r[{done}/{total}] {current}                    "),
        ProgressEvent::RefreshingLinks { n, done, total } => {
            eprint!("\r[{done}/{total}] Refreshing links ({n})...                    ")
        }
        ProgressEvent::Matching { done, total } => eprint!("\rFiles already in the folder: {done}/{total}      "),
        ProgressEvent::RoundPlan { .. } => {}
    };
    loop {
        let mut bridge = open_bridge(&cfg)?;
        let opt = RoundOptions {
            concurrency: cfg.concurrency,
            month: month.clone(),
        };
        let policy = icopia::engine::RoundPolicy {
            periods: periods.clone(),
            download: !scan_only,
            media_filter: cfg.media_filter,
            skip_hidden: !cfg.backup_hidden,
            min_free_bytes: cfg.min_free_gb.saturating_mul(1024 * 1024 * 1024),
        };
        let r = engine::run_round_with(
            &dest,
            &registry,
            &mut bridge,
            &http,
            &opt,
            &policy,
            &cancel,
            &progress,
        )?;
        if r.end == RoundEnd::Complete {
            engine::sync_albums(&dest, &registry, &mut bridge, 86_400);
        }
        drop(bridge);
        eprintln!();
        println!(
            "Round: {} files copied and verified, {} failed",
            r.verified, r.failed
        );
        if scan_only && r.end == RoundEnd::Complete {
            let report = audit::verify_periods(&dest, &registry, &cancel, periods.as_ref(), &|_, _| {})?;
            println!("Local validation: {} passed, {} failed", report.checked - report.bad.len(), report.bad.len());
            for (path, reason) in report.bad {
                println!("  {path}: {reason}");
            }
            let (files, bytes) = registry.lock().unwrap().pending_parts_stats(
                i64::MAX, month.as_deref(), periods.as_ref(), cfg.media_filter,
            )?;
            println!("Pending in selected scope: {files} files ({:.1} GB)", bytes as f64 / 1e9);
        }
        for issue in &r.issues {
            println!("  {issue}");
        }
        if r.deferred > 0 {
            println!(
                "{} files deferred: their download links are expiring",
                r.deferred
            );
        }
        match r.end {
            RoundEnd::Relist => {
                println!("Some download links expired; requesting fresh links from iCloud...");
                continue;
            }
            RoundEnd::SessionExpired => bail!("iCloud session expired: run `icopia login`"),
            RoundEnd::NoSpace => bail!("Not enough free space on {}", dest.display()),
            RoundEnd::DestMissing => bail!("Cannot find {}", dest.display()),
            RoundEnd::Cancelled => return Ok(()),
            RoundEnd::Complete => {}
        }
        if scan_only {
            break;
        }
        let next = registry
            .lock()
            .unwrap()
            .next_retry_in(month.as_deref(), periods.as_ref())?;
        match next {
            Some(t) if t - engine::now() <= 3600 => {
                let s = (t - engine::now()).max(1) as u64;
                println!("Retrying failed items in {s}s...");
                std::thread::sleep(Duration::from_secs(s));
            }
            _ => break,
        }
    }
    if !scan_only {
        finish_backup(&cfg, &dest, &registry)?;
    }
    let guard = registry.lock().unwrap();
    print_summary(&guard)
}

fn cmd_verify(args: &[String]) -> Result<()> {
    let periods = option(args, "--periods", Some("--periodos"))
        .map(icopia::criteria::parse_periods).transpose().map_err(|e| anyhow!("--periods: {e}"))?;
    let cfg = Config::load()?;
    let custom = option(args, "--dir", Some("--carpeta"))
        .or_else(|| {
            args.first()
                .filter(|a| !a.starts_with('-'))
                .map(String::as_str)
        })
        .map(PathBuf::from);
    if let Some(folder) = custom {
        if periods.is_some() {
            bail!("--periods cannot be combined with a custom folder");
        }
        if !folder.is_dir() {
            bail!("Folder not found: {}", folder.display());
        }
        let (files_dir, db_path) = audit::resolve_verify_target(&folder, &cfg).context(
            "Could not find registro.db in this folder or in the active account's default folder",
        )?;
        println!(
            "Verifying {} (read-only, using {})...",
            files_dir.display(),
            db_path.display()
        );
        let registry = Mutex::new(Registry::open_readonly(&db_path)?);
        let r = audit::verify_folder_readonly(
            &files_dir,
            &registry,
            &AtomicBool::new(false),
            &|done, total| {
                if done % 100 == 0 || done == total {
                    eprint!("\rVerifying {done}/{total}...");
                }
            },
        )?;
        eprintln!();
        if r.bad.is_empty() {
            println!(
                "All good: {} files verified in {}.",
                r.checked,
                files_dir.display()
            );
        } else {
            println!(
                "{} damaged or missing files in {}:",
                r.bad.len(),
                files_dir.display()
            );
            for (path, m) in r.bad.iter().take(20) {
                println!("  - {path}: {m}");
            }
        }
        return Ok(());
    }
    let dest = dest_of(&cfg)?;
    let data_dir = dest.join(".icopia");
    let _lock =
        lock::try_acquire(&data_dir)?.context("A backup is currently running; try again later.")?;
    let registry = Mutex::new(open_registry(&dest)?);
    let second = cfg.ensure_account_mirror();
    let r = audit::verify_and_repair(&dest, &registry, &AtomicBool::new(false), periods.as_ref(), second.as_deref(), &|done, total| {
        if done % 100 == 0 || done == total {
            eprint!("\rVerifying {done}/{total}...");
        }
    })?;
    eprintln!();
    if r.bad.is_empty() {
        println!("All good: {} files verified.", r.checked);
    }
    if !r.repaired.is_empty() {
        println!("{} files repaired from the second copy.", r.repaired.len());
    }
    if !r.lost.is_empty() {
        println!("{} files are no longer in iCloud or in the second copy.", r.lost.len());
    }
    if !r.bad.is_empty() {
        println!(
            "{} damaged or missing files (will be re-downloaded on next backup):",
            r.bad.len()
        );
        for (path, m) in r.bad.iter().take(20) {
            println!("  - {path}: {m}");
        }
    }
    if let Some(m) = second.filter(|_| periods.is_none()) {
        let bad = mirror::verify_copy(&dest, &registry, &m, &AtomicBool::new(false), &|done, total| {
            if done % 100 == 0 || done == total {
                eprint!("\rVerifying the second copy {done}/{total}...");
            }
        })?;
        eprintln!();
        println!("Second copy: {} damaged or missing files (copied again now).", bad.len());
        finish_backup(&cfg, &dest, &registry)?;
    }
    Ok(())
}

fn cmd_restore(args: &[String]) -> Result<()> {
    let cfg = Config::load()?;
    let dest = dest_of(&cfg)?;
    let data_dir = dest.join(".icopia");
    let _lock = match lock::try_acquire(&data_dir)? {
        Some(c) => c,
        None => {
            println!("Waiting for the current backup to finish...");
            lock::wait_acquire(&data_dir)?
        }
    };
    let registry = Mutex::new(open_registry(&dest)?);
    let session = match (
        option(args, "--session", Some("--sesion")),
        args.iter().any(|a| a == "--last" || a == "--ultima"),
    ) {
        (Some(s), _) => s.to_string(),
        (None, true) => registry
            .lock()
            .unwrap()
            .last_delete_session()?
            .context("No release session to restore")?,
        (None, false) => bail!("Usage: icopia restore --last | --session ID"),
    };
    let ids = registry.lock().unwrap().session_ids(&session)?;
    if ids.is_empty() {
        println!("Release {session} has no deleted items to restore.");
        return Ok(());
    }
    println!(
        "Restore {} items from release {session} (returned from \"Recently Deleted\" to library).",
        ids.len()
    );
    let answer = prompt("Type RESTORE to confirm: ")?;
    if answer != "RESTORE" && answer != "RESTAURAR" {
        println!("Cancelled.");
        return Ok(());
    }
    let mut bridge = open_bridge(&cfg)?;
    let r = release::restore(&dest, &registry, &mut bridge, &ids)?;
    println!("Restored: {}", r.restored.len());
    if !r.failed.is_empty() {
        println!("Could not restore {}:", r.failed.len());
        for (id, e) in r.failed.iter().take(10) {
            println!("  - {id}: {e}");
        }
    }
    Ok(())
}

fn cmd_free(args: &[String]) -> Result<()> {
    let cfg = Config::load()?;
    let dest = dest_of(&cfg)?;
    let videos_only = args
        .iter()
        .any(|a| a == "--videos-only" || a == "--solo-videos");
    let photos_only = args
        .iter()
        .any(|a| a == "--photos-only" || a == "--solo-fotos");
    let largest_first = args
        .iter()
        .any(|a| a == "--largest-first" || a == "--mayores");
    let media = if videos_only {
        icopia::criteria::ReleaseMedia::Videos
    } else if photos_only {
        icopia::criteria::ReleaseMedia::Photos
    } else {
        icopia::criteria::ReleaseMedia::All
    };
    let criteria = if let Some(gb_str) = option(args, "--target-gb", Some("--meta-gb")) {
        let gb: u64 = gb_str
            .parse()
            .context("--target-gb must be a positive integer (e.g. 10)")?;
        Criteria::TargetBytes {
            bytes: gb.saturating_mul(1_000_000_000),
            largest_first,
            media,
        }
    } else {
        match (
            option(args, "--keep-periods", Some("--mantener")),
            option(args, "--months", Some("--meses")),
            option(args, "--years", Some("--anios")),
            option(args, "--until-year", Some("--hasta-anio")),
            option(args, "--days", Some("--dias")),
        ) {
            (Some(k), _, _, _, _) => {
                let m = icopia::criteria::parse_periods(k)
                    .map_err(|e| anyhow!("--keep-periods: {e}"))?;
                if media == icopia::criteria::ReleaseMedia::All {
                    Criteria::ExcludeMonths(m)
                } else {
                    Criteria::PeriodMedia {
                        months: m,
                        keep: true,
                        media,
                    }
                }
            }
            (None, Some(m), _, _, _) => {
                let m = icopia::criteria::parse_periods(m).map_err(|e| anyhow!("--months: {e}"))?;
                if media == icopia::criteria::ReleaseMedia::All {
                    Criteria::Months(m)
                } else {
                    Criteria::PeriodMedia {
                        months: m,
                        keep: false,
                        media,
                    }
                }
            }
            (None, None, Some(a), _, _) => Criteria::Years(
                icopia::criteria::parse_years(a).map_err(|e| anyhow!("--years: {e}"))?,
            ),
            (None, None, None, Some(h), _) => Criteria::Years(icopia::criteria::until_year(
                h.trim()
                    .parse()
                    .context("--until-year: a year, e.g. 2025")?,
            )),
            (None, None, None, None, Some(d)) => {
                let days = d.parse().context("--days must be a number")?;
                match media {
                    icopia::criteria::ReleaseMedia::Videos => Criteria::VideosOnly(days),
                    icopia::criteria::ReleaseMedia::Photos => Criteria::PhotosOnly(days),
                    icopia::criteria::ReleaseMedia::All => Criteria::KeepDays(days),
                }
            }
            (None, None, None, None, None) => match media {
                icopia::criteria::ReleaseMedia::Videos => Criteria::VideosOnly(cfg.keep_days),
                icopia::criteria::ReleaseMedia::Photos => Criteria::PhotosOnly(cfg.keep_days),
                icopia::criteria::ReleaseMedia::All => Criteria::KeepDays(cfg.keep_days),
            },
        }
    };
    let data_dir = dest.join(".icopia");
    let _lock = match lock::try_acquire(&data_dir)? {
        Some(c) => c,
        None => {
            println!("Waiting for the current backup to finish...");
            lock::wait_acquire(&data_dir)?
        }
    };
    let registry = Mutex::new(open_registry(&dest)?);
    // Progress is saved in the registry so the tray can show it; any error marks it failed.
    let r = free_with_registry(&cfg, &dest, &registry, &criteria);
    if let Err(e) = &r {
        release_progress::mark_failed(&registry, &format!("{e:#}"));
    }
    r
}

/// While awaiting confirmation, refreshes progress every 20s (otherwise tray treats it as abandoned).
fn prompt_with_heartbeat(text: &str, registry: &Mutex<Registry>) -> Result<String> {
    let done = AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            let mut n = 0;
            while !done.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(250));
                n += 1;
                if n % 80 == 0 {
                    release_progress::heartbeat(registry);
                }
            }
        });
        let r = prompt(text);
        done.store(true, Ordering::Relaxed);
        r
    })
}

fn free_with_registry(
    cfg: &Config,
    dest: &Path,
    registry: &Mutex<Registry>,
    criteria: &Criteria,
) -> Result<()> {
    let days = criteria.days();
    let data_dir = dest.join(".icopia");
    let expected = registry.lock().unwrap().last_listing_assets()?.unwrap_or(0);
    let mut tracker = Tracker::start(registry, days);
    tracker.phase(ReleasePhase::Listing, expected, 0);
    let mut bridge = open_bridge(cfg)?;
    let cancel = AtomicBool::new(false);
    println!("Querying iCloud to work with fresh data...");
    let tracker = Mutex::new(tracker);
    let list_progress = |a: ProgressEvent| {
        if let ProgressEvent::Listing { seen } = a {
            tracker.lock().unwrap().advance(seen as u64, 0);
            eprint!("\r  {seen} items...");
        }
    };
    match engine::list_into_registry(registry, &mut bridge, &cancel, &list_progress)? {
        ListingResult::Complete(n) => eprintln!("\r  {n} items in iCloud."),
        ListingResult::Interrupted(RoundEnd::SessionExpired, _) => {
            bail!("iCloud session expired: run `icopia login`")
        }
        ListingResult::Interrupted(..) => {
            bail!("iCloud listing did not complete; nothing will be deleted.")
        }
    }
    engine::sync_albums(dest, registry, &mut bridge, 0);
    let rules = cfg.release_rules();
    println!("Re-verifying each file on disk before proposing anything...");
    let plan =
        release::prepare_with_copies(dest, registry, criteria, engine::now(), &rules, &|done, total| {
            if done % 100 == 0 || done == total {
                eprint!("\r  {done}/{total}");
            }
        }, &cancel)?;
    eprintln!();
    println!("\n=== Free space in iCloud ===");
    println!(
        "Ready to delete from iCloud (and iPhone): {} items, {:.1} GB",
        plan.ready.len(),
        plan.bytes as f64 / 1e9
    );
    if let (Some(a), Some(b)) = (plan.ready.first(), plan.ready.last()) {
        println!("Dates: {} -> {}", &a.date[..10], &b.date[..10]);
    }
    if plan.second_copy {
        println!("All of them are verified in both copies. Left out, not in the second copy yet: {}", plan.no_second_copy);
    } else if !plan.ready.is_empty() {
        println!("WARNING: after this, the copy on this PC will be the only one you have.");
    }
    if plan.kept_hidden > 0 {
        println!("Hidden photos staying in iCloud, as set in the settings: {}", plan.kept_hidden);
    }
    if plan.atypical > 0 {
        println!(
            "Of these, {} have atypical structure (confirmed by double download)",
            plan.atypical
        );
    }
    if let Some(a) = criteria.years() {
        let (min, max) = (
            a.first().copied().unwrap_or_default(),
            a.last().copied().unwrap_or_default(),
        );
        if a.len() as i32 == max - min + 1 && min <= 1900 {
            println!("Selected capture years: through {max} inclusive");
        } else {
            println!(
                "Selected capture years: {}",
                a.iter()
                    .map(|x| x.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
    }
    println!("Keeping the last {days} days and everything in the Shared Photo Library.");
    if plan.unverified > 0 {
        println!(
            "Excluded because not fully copied and verified: {}",
            plan.unverified
        );
    }
    if plan.non_releasable > 0 {
        println!(
            "Excluded because they contain data icopia cannot copy yet: {}",
            plan.non_releasable
        );
    }
    if !plan.excluded.is_empty() {
        println!(
            "EXCLUDED for failing re-verification: {}",
            plan.excluded.len()
        );
        for (c, m) in plan.excluded.iter().take(10) {
            println!("  - {} ({}): {m}", c.base_name, &c.date[..10]);
        }
    }
    if plan.ready.is_empty() {
        println!("Nothing to delete.");
        return Ok(());
    }
    println!("\nDeleted items go to \"Recently Deleted\" (recoverable for 30 days). Local PC files are untouched.");
    let answer = prompt_with_heartbeat("Type DELETE to confirm: ", registry)?;
    if answer != "DELETE" && answer != "BORRAR" {
        Tracker::resume(registry, None).discard();
        println!("Cancelled. Nothing was deleted.");
        return Ok(());
    }
    let r = release::execute(dest, registry, &mut bridge, &plan.ready, &|done, total| {
        eprint!("\r  deleted {done}/{total}")
    })?;
    eprintln!();
    icopia::catalog::save(dest, &mut registry.lock().unwrap())?;
    println!("Deleted from iCloud: {}", r.deleted);
    if !r.failed.is_empty() {
        println!(
            "Could not delete {} (will retry next time):",
            r.failed.len()
        );
        for (id, e) in r.failed.iter().take(10) {
            println!("  - {id}: {e}");
        }
    }
    if !r.errors.is_empty() {
        println!(
            "WARNING: {} deletions could not be fully recorded:",
            r.errors.len()
        );
        for (id, e) in r.errors.iter().take(10) {
            println!("  - {id}: {e}");
        }
    }
    println!(
        "Deletion log: {} (release {})",
        data_dir.join("borrados.csv").display(),
        r.session
    );
    println!("To undo: icopia restore --session {}", r.session);
    println!("To reclaim space immediately: iPhone -> Photos -> Recently Deleted -> Delete All.");
    Ok(())
}
