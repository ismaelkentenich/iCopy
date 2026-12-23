//! Free space: delete from iCloud only what is copied, verified, and re-verified.
use crate::criteria::Criteria;
use crate::layout;
use crate::registry::{Candidate, Eligible, Registry};
use crate::release_progress::{self, ReleasePhase, Tracker};
use crate::source::IcloudSource;
use crate::verify;
use anyhow::{anyhow, Result};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Items per batch: the bridge sends them to iCloud in requests of 100 (batched records/modify).
pub const BATCH_SIZE: usize = 200;
const CSV_HEADER: &str = "deleted_at,asset_id,name,capture_date,files,session";

#[derive(Debug, Clone, PartialEq)]
pub struct ReleasePlan {
    pub ready: Vec<Candidate>,
    pub excluded: Vec<(Candidate, String)>,
    pub unverified: u64,
    /// With data in iCloud that icopia does not yet know how to copy.
    pub non_releasable: u64,
    pub bytes: u64,
    /// Copied, but left out because the second copy does not have them yet.
    pub no_second_copy: u64,
    /// Hidden photos that stay in iCloud because the user chose so.
    pub kept_hidden: u64,
    /// Everything in `ready` was also re-verified in the second copy.
    pub second_copy: bool,
    /// Ready parts with atypical structure, confirmed by double download.
    pub atypical: u64,
}

/// What the second copy (another disk or NAS) must have before anything is deleted from iCloud.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum SecondCopy {
    #[default]
    Optional,
    /// Only what is also in this folder, re-verified there.
    Required(PathBuf),
}

/// What the user decided about what may be deleted from iCloud.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rules {
    pub second: SecondCopy,
    /// Hidden photos are never deleted from iCloud.
    pub keep_hidden: bool,
}

impl Rules {
    pub fn eligible(&self) -> Eligible {
        Eligible { second_copy: self.second != SecondCopy::Optional, keep_hidden: self.keep_hidden }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeleteSummary {
    pub deleted: usize,
    pub failed: Vec<(String, String)>,
    /// Deleted in iCloud that could not be fully recorded (CSV or registry): (id, reason).
    pub errors: Vec<(String, String)>,
    /// Identifier of this release (in registry and borrados.csv): used to restore it.
    pub session: String,
    /// Stopped by request before finishing (after current batch).
    pub cancelled: bool,
    pub bytes: u64,
}

/// Pause or cancel an in-progress deletion from another thread (checked between batches), plus pacing.
#[derive(Debug, Default)]
pub struct DeleteControl {
    pub pause: AtomicBool,
    pub cancel: AtomicBool,
    pub policy: Policy,
}

/// Deletion pacing. Apple throttles mass deletions (HTTP 503 "temporary refusing" after thousands
/// of deletions, or TRY_AGAIN_LATER per item): go slowly, back off increasingly when requested,
/// and retry; only count as failed if retries are exhausted.
#[derive(Debug, Clone, PartialEq)]
pub struct Policy {
    /// Pause between batches (grows after throttling and decays gradually).
    pub batch_pause: Duration,
    pub max_pause: Duration,
    /// Wait after the first "Apple asks to wait"; doubles on consecutive throttles.
    pub initial_wait: Duration,
    pub max_wait: Duration,
    /// Consecutive throttles (without progress) before deferring to another run.
    pub max_waits: u32,
    /// Extra passes for items returning "retry", and pause before each pass.
    pub retry_passes: u32,
    pub retry_pause: Duration,
    /// An unconfirmed plan expires after this long (iCloud or disk may have changed).
    pub plan_expiry: Duration,
}

impl Default for Policy {
    fn default() -> Self {
        Policy {
            batch_pause: Duration::from_millis(1500),
            max_pause: Duration::from_secs(15),
            initial_wait: Duration::from_secs(30),
            max_wait: Duration::from_secs(300),
            max_waits: 10,
            retry_passes: 3,
            retry_pause: Duration::from_secs(20),
            plan_expiry: Duration::from_secs(30 * 60),
        }
    }
}

impl Policy {
    /// Without appreciable waits (tests).
    pub fn fast() -> Policy {
        Policy {
            batch_pause: Duration::ZERO,
            max_pause: Duration::from_millis(5),
            initial_wait: Duration::from_millis(5),
            max_wait: Duration::from_millis(20),
            max_waits: 3,
            retry_passes: 2,
            retry_pause: Duration::from_millis(1),
            plan_expiry: Duration::from_secs(30 * 60),
        }
    }
}

/// Failure reason meaning "Apple asks to wait" (not the item's fault).
pub const APPLE_LIMIT: &str = "apple_limit";

fn is_limit(e: &crate::source::SourceError) -> bool {
    let d = e.to_string();
    d.contains(APPLE_LIMIT) || d.contains("503") || d.contains("temporary refusing") || d.contains("ServiceUnavailable")
}

/// Requires a recent complete listing (`list_mark`): only proposes items still in iCloud.
/// Records progress in the registry (phase "reverifying" and, if anything to delete, "confirming").
pub fn prepare(dest: &Path, registry: &Mutex<Registry>, keep_days: u32, now: i64, progress: &dyn Fn(usize, usize)) -> Result<ReleasePlan> {
    prepare_criteria(dest, registry, &Criteria::KeepDays(keep_days), now, progress)
}

/// Like `prepare`, with any criteria (days to keep or capture years).
pub fn prepare_criteria(dest: &Path, registry: &Mutex<Registry>, criteria: &Criteria, now: i64, progress: &dyn Fn(usize, usize)) -> Result<ReleasePlan> {
    prepare_cancellable(dest, registry, criteria, now, progress, &AtomicBool::new(false))
}

/// Like `prepare_criteria`; with `cancel` set to `true` it stops (no plan and no progress left behind).
pub fn prepare_cancellable(
    dest: &Path,
    registry: &Mutex<Registry>,
    criteria: &Criteria,
    now: i64,
    progress: &dyn Fn(usize, usize),
    cancel: &AtomicBool,
) -> Result<ReleasePlan> {
    prepare_with_copies(dest, registry, criteria, now, &Rules::default(), progress, cancel)
}

/// Like `prepare_cancellable`, under the user's `rules`.
pub fn prepare_with_copies(
    dest: &Path,
    registry: &Mutex<Registry>,
    criteria: &Criteria,
    now: i64,
    rules: &Rules,
    progress: &dyn Fn(usize, usize),
    cancel: &AtomicBool,
) -> Result<ReleasePlan> {
    let mut tracker = Tracker::resume(registry, Some(criteria.days()));
    let r = prepare_with(dest, registry, criteria, now, rules, progress, &mut tracker, cancel);
    match &r {
        Ok(plan) if plan.ready.is_empty() => tracker.discard(),
        Ok(plan) => tracker.phase(ReleasePhase::Confirming, plan.ready.len() as u64, plan.bytes),
        Err(_) if cancel.load(Ordering::SeqCst) => tracker.discard(),
        Err(e) => tracker.fail(&format!("{e:#}")),
    }
    r
}

#[allow(clippy::too_many_arguments)]
fn prepare_with(
    dest: &Path,
    registry: &Mutex<Registry>,
    criteria: &Criteria,
    now: i64,
    rules: &Rules,
    progress: &dyn Fn(usize, usize),
    tracker: &mut Tracker,
    cancel: &AtomicBool,
) -> Result<ReleasePlan> {
    let mirror = match &rules.second {
        SecondCopy::Optional => None,
        SecondCopy::Required(m) if m.is_dir() => Some(m.as_path()),
        SecondCopy::Required(m) => return Err(anyhow!("The second copy is not connected: {}", m.display())),
    };
    let c = {
        let mut reg = registry.lock().unwrap();
        let mark = reg.list_mark()?.ok_or_else(|| anyhow!("No complete iCloud listing found; cannot release"))?;
        if let Some(m) = mirror {
            // Records of another folder say nothing about this one.
            reg.set_second_copy_folder(&m.to_string_lossy())?;
        }
        reg.release_candidates_with(mark, criteria, now, rules.eligible())?
    };
    let candidates = c.candidates;
    let total = candidates.len();
    let bytes_total: u64 = candidates.iter().map(bytes_of).sum();
    tracker.phase(ReleasePhase::Reverifying, total as u64, bytes_total);
    let mut plan = ReleasePlan { ready: vec![], excluded: vec![], unverified: c.unverified, non_releasable: c.non_releasable, no_second_copy: c.no_second_copy, kept_hidden: c.kept_hidden, second_copy: mirror.is_some(), bytes: 0, atypical: 0 };
    let mut checked = 0u64;
    for (i, c) in candidates.into_iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            return Err(anyhow!("cancelled"));
        }
        checked += bytes_of(&c);
        match exclusion_reason(dest, &c).or_else(|| Some(format!("second copy: {}", exclusion_reason(mirror?, &c)?))) {
            None => {
                plan.bytes += bytes_of(&c);
                plan.atypical += c.parts.iter().filter(|p| p.atypical_structure).count() as u64;
                plan.ready.push(c);
            }
            Some(m) => plan.excluded.push((c, m)),
        }
        tracker.advance(i as u64 + 1, checked);
        progress(i + 1, total);
    }
    Ok(plan)
}

fn bytes_of(c: &Candidate) -> u64 {
    c.parts.iter().map(|p| p.size).sum()
}

fn exclusion_reason(dest: &Path, c: &Candidate) -> Option<String> {
    for p in &c.parts {
        match verify::reverify(&layout::on_disk(dest, &p.path), p.size, &p.extension, p.atypical_structure) {
            Ok(sha) if sha == p.sha256 => {}
            Ok(_) => return Some(format!("{}: content changed (different SHA-256)", p.path)),
            Err(f) => return Some(format!("{}: {f}", p.path)),
        }
    }
    None
}

/// List of what will be deleted (for review before confirming): `.icopia\plan_liberar.csv`.
pub fn write_plan_csv(dest: &Path, plan: &ReleasePlan) -> Result<std::path::PathBuf> {
    let path = dest.join(".icopia").join("plan_liberar.csv");
    let mut f = std::io::BufWriter::new(std::fs::File::create(&path)?);
    writeln!(f, "asset_id,name,capture_date,bytes,files")?;
    for c in &plan.ready {
        let files: Vec<&str> = c.parts.iter().map(|p| p.path.as_str()).collect();
        writeln!(f, "{},{},{},{},{}", csv_field(&c.asset_id), csv_field(&c.base_name), csv_field(&c.date), bytes_of(c), csv_field(&files.join(" | ")))?;
    }
    f.flush()?;
    Ok(path)
}

/// Ids in a list written by `write_plan_csv`.
pub fn read_plan_ids(csv: &Path) -> Result<Vec<String>> {
    let text = std::fs::read_to_string(csv)?;
    Ok(text.lines().skip(1).filter_map(|l| Some(l.strip_prefix('"')?.split("\",\"").next()?.replace("\"\"", "\""))).collect())
}

/// Deletes in batches and records progress in the registry (phase "deleting" and, at the end,
/// "finished"; if iCloud fails, "failed" with progress so far).
pub fn execute(dest: &Path, registry: &Mutex<Registry>, source: &mut dyn IcloudSource, ready: &[Candidate], progress: &dyn Fn(usize, usize)) -> Result<DeleteSummary> {
    execute_with(dest, registry, source, ready, progress, &DeleteControl::default())
}

/// Like `execute`, but can be paused or cancelled between batches via `control`, which also sets
/// pacing (`Policy`) against Apple throttling.
pub fn execute_with(
    dest: &Path,
    registry: &Mutex<Registry>,
    source: &mut dyn IcloudSource,
    ready: &[Candidate],
    progress: &dyn Fn(usize, usize),
    control: &DeleteControl,
) -> Result<DeleteSummary> {
    let pol = &control.policy;
    let mut tracker = Tracker::resume(registry, None);
    let session = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    tracker.session(&session);
    tracker.phase(ReleasePhase::Deleting, ready.len() as u64, ready.iter().map(bytes_of).sum());
    let csv = dest.join(".icopia").join("borrados.csv");
    let mut summary = DeleteSummary { deleted: 0, failed: vec![], errors: vec![], session: session.clone(), cancelled: false, bytes: 0 };
    if let Err(e) = prepare_csv(&csv) {
        summary.errors.push((String::new(), format!("could not prepare {}: {e:#}", csv.display())));
    }
    // Indices into `ready` to delete; "retry" items wait for the next pass.
    let mut queue: std::collections::VecDeque<usize> = (0..ready.len()).collect();
    let mut later: Vec<usize> = Vec::new();
    let mut pass = 0;
    let mut done = 0usize;
    let mut pause = pol.batch_pause;
    let mut wait = pol.initial_wait;
    let mut consecutive_waits = 0;
    let mut first = true;
    loop {
        if queue.is_empty() {
            if later.is_empty() || pass >= pol.retry_passes {
                break;
            }
            pass += 1;
            if sleep_with_cancel(pol.retry_pause, control, &mut tracker) {
                summary.cancelled = true;
                break;
            }
            // Fresh data (recordChangeTag) for items to retry.
            let ids: Vec<String> = later.iter().map(|&i| ready[i].asset_id.clone()).collect();
            let missing = source.refresh(&ids, &mut |_| true).unwrap_or_default();
            for i in std::mem::take(&mut later) {
                if missing.contains(&ready[i].asset_id) {
                    summary.failed.push((ready[i].asset_id.clone(), "no longer in iCloud".into()));
                    done += 1;
                } else {
                    queue.push_back(i);
                }
            }
            continue;
        }
        if !first && sleep_with_cancel(pause, control, &mut tracker) || wait_if_paused(control, &mut tracker) {
            summary.cancelled = true;
            break;
        }
        first = false;
        let batch: Vec<usize> = (0..BATCH_SIZE).map_while(|_| queue.pop_front()).collect();
        let ids: Vec<String> = batch.iter().map(|&i| ready[i].asset_id.clone()).collect();
        crate::logger::write(&dest.join(".icopia"), &format!("RELEASE {session}: requesting batch of {} items; {done} processed", ids.len()));
        // The bridge can wait for Apple longer than the panel's stale-progress timeout.
        // Only the calling thread sends the request; the companion updates liveness.
        let response = std::thread::scope(|scope| {
            let (finished, signal) = std::sync::mpsc::channel::<()>();
            scope.spawn(move || {
                while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
                    signal.recv_timeout(Duration::from_secs(15))
                {
                    crate::release_progress::heartbeat(registry);
                }
            });
            let response = source.delete(&ids);
            drop(finished);
            response
        });
        let r = match response {
            Ok(r) => r,
            Err(e) if is_limit(&e) => crate::source::DeleteResult { deleted: vec![], failed: ids.iter().map(|i| (i.clone(), APPLE_LIMIT.into())).collect() },
            Err(e) => {
                let e = anyhow!("No confirmation for the current iCloud batch ({} items): {e}", ids.len());
                tracker.fail(&format!("{e:#}"));
                return Err(e);
            }
        };
        let when = chrono::Local::now().to_rfc3339();
        crate::logger::write(&dest.join(".icopia"), &format!("RELEASE {session}: batch response: {} confirmed, {} other results", r.deleted.len(), r.failed.len()));
        // Already deleted in iCloud: record as much as possible and a logging failure does not stop the rest.
        for id in &r.deleted {
            let Some(&i) = batch.iter().find(|&&i| &ready[i].asset_id == id) else { continue };
            let c = &ready[i];
            if let Err(e) = append_csv(&csv, &when, &session, c) {
                summary.errors.push((id.clone(), format!("could not write to {}: {e:#}", csv.display())));
            }
            if let Err(e) = registry.lock().unwrap().mark_deleted_at(id, &when, Some(&session)) {
                summary.errors.push((id.clone(), format!("could not update registry: {e:#}")));
            }
            summary.deleted += 1;
            summary.bytes += bytes_of(c);
            done += 1;
        }
        let mut throttled = Vec::new();
        for (id, reason) in r.failed {
            let Some(&i) = batch.iter().find(|&&i| ready[i].asset_id == id) else { continue };
            match reason.as_str() {
                APPLE_LIMIT => throttled.push(i),
                "retry" if pass < pol.retry_passes => later.push(i),
                _ => {
                    summary.failed.push((id, reason));
                    done += 1;
                }
            }
        }
        if throttled.is_empty() {
            consecutive_waits = 0;
            wait = pol.initial_wait;
            pause = pause.mul_f64(0.8).max(pol.batch_pause);
        } else if r.deleted.is_empty() && consecutive_waits >= pol.max_waits {
            // Apple keeps throttling: defer remaining items to another release (not the items' fault).
            for i in throttled.into_iter().chain(queue.drain(..)).chain(later.drain(..)) {
                summary.failed.push((ready[i].asset_id.clone(), APPLE_LIMIT.into()));
                done += 1;
            }
        } else {
            consecutive_waits = if r.deleted.is_empty() { consecutive_waits + 1 } else { 1 };
            for &i in throttled.iter().rev() {
                queue.push_front(i);
            }
            pause = (pause * 2).max(Duration::from_millis(1)).min(pol.max_pause);
            tracker.count(summary.deleted as u64, summary.failed.len() as u64);
            tracker.advance(done as u64, summary.bytes);
            tracker.wait_apple(chrono::Utc::now().timestamp() + wait.as_secs() as i64);
            let cancelled = sleep_with_cancel(wait, control, &mut tracker);
            tracker.wait_apple(0);
            wait = (wait * 2).min(pol.max_wait);
            if cancelled {
                summary.cancelled = true;
                break;
            }
        }
        tracker.count(summary.deleted as u64, summary.failed.len() as u64);
        tracker.advance(done as u64, summary.bytes);
        progress(done, ready.len());
    }
    // Anything left waiting to retry (passes exhausted) counts as failed.
    if !summary.cancelled {
        for i in later {
            summary.failed.push((ready[i].asset_id.clone(), "retry".into()));
        }
    }
    tracker.count(summary.deleted as u64, summary.failed.len() as u64);
    tracker.finish(summary.cancelled);
    Ok(summary)
}

/// Sleeps `d` while still checking for cancellation (and sending heartbeats). `true` = cancel.
fn sleep_with_cancel(d: Duration, control: &DeleteControl, tracker: &mut Tracker) -> bool {
    let end = Instant::now() + d;
    let mut beat = Instant::now();
    while Instant::now() < end {
        if control.cancel.load(Ordering::SeqCst) {
            return true;
        }
        std::thread::sleep((end - Instant::now()).min(Duration::from_millis(100)));
        if beat.elapsed() >= Duration::from_secs(20) {
            beat = Instant::now();
            tracker.heartbeat();
        }
    }
    control.cancel.load(Ordering::SeqCst)
}

/// Waits while paused (refreshing progress so it does not look interrupted). `true` = cancel.
fn wait_if_paused(control: &DeleteControl, tracker: &mut Tracker) -> bool {
    if control.pause.load(Ordering::SeqCst) && !control.cancel.load(Ordering::SeqCst) {
        tracker.pause(true);
        let mut beat = Instant::now();
        while control.pause.load(Ordering::SeqCst) && !control.cancel.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(100));
            if beat.elapsed() >= Duration::from_secs(20) {
                beat = Instant::now();
                tracker.pause(true);
            }
        }
        tracker.pause(false);
    }
    control.cancel.load(Ordering::SeqCst)
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RestoreSummary {
    pub restored: Vec<String>,
    /// (id, reason)
    pub failed: Vec<(String, String)>,
}

/// Restores items deleted in a release (`session`) from "Recently Deleted" and marks them
/// present in iCloud again. Recorded in `.icopia\restaurados.csv`.
pub fn restore_session(dest: &Path, registry: &Mutex<Registry>, source: &mut dyn IcloudSource, session: &str) -> Result<RestoreSummary> {
    let ids = registry.lock().unwrap().session_ids(session)?;
    restore(dest, registry, source, &ids)
}

pub fn restore(dest: &Path, registry: &Mutex<Registry>, source: &mut dyn IcloudSource, ids: &[String]) -> Result<RestoreSummary> {
    let csv = dest.join(".icopia").join("restaurados.csv");
    let mut r = RestoreSummary::default();
    for batch in ids.chunks(BATCH_SIZE * 4) {
        let done = source.restore(batch).map_err(|e| anyhow!("restoring in iCloud: {e}"))?;
        let when = chrono::Local::now().to_rfc3339();
        for id in &done.deleted {
            registry.lock().unwrap().mark_restored(id)?;
            let is_new = !csv.exists();
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&csv)?;
            if is_new {
                writeln!(f, "restored_at,asset_id")?;
            }
            writeln!(f, "{},{}", csv_field(&when), csv_field(id))?;
        }
        r.restored.extend(done.deleted);
        r.failed.extend(done.failed);
    }
    // Restored items return to the library: the panel summary is no longer valid.
    if !r.restored.is_empty() {
        let _ = registry.lock().unwrap().delete_meta(release_progress::KEY);
    }
    Ok(r)
}

fn csv_field(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// Creates borrados.csv with its header or, if from an older version (without `session` column),
/// adds the column to the header (old rows remain without session).
fn prepare_csv(csv: &Path) -> Result<()> {
    if let Some(p) = csv.parent() {
        std::fs::create_dir_all(p)?;
    }
    if !csv.exists() {
        std::fs::write(csv, format!("{CSV_HEADER}\n"))?;
        return Ok(());
    }
    let text = std::fs::read_to_string(csv)?;
    let (first, rest) = text.split_once('\n').unwrap_or((text.as_str(), ""));
    if first.trim_end().ends_with(",session") || first.trim_end().ends_with(",sesion") {
        return Ok(());
    }
    let tmp = csv.with_extension("csv.tmp");
    std::fs::write(&tmp, format!("{},session\n{rest}", first.trim_end()))?;
    std::fs::rename(&tmp, csv)?;
    Ok(())
}

fn append_csv(csv: &Path, when: &str, session: &str, c: &Candidate) -> Result<()> {
    if !csv.exists() {
        prepare_csv(csv)?;
    }
    let mut f = std::fs::OpenOptions::new().append(true).open(csv)?;
    let files: Vec<&str> = c.parts.iter().map(|p| p.path.as_str()).collect();
    writeln!(f, "{},{},{},{},{},{}", csv_field(when), csv_field(&c.asset_id), csv_field(&c.base_name), csv_field(&c.date), csv_field(&files.join(" | ")), csv_field(session))?;
    f.sync_all()?;
    Ok(())
}
