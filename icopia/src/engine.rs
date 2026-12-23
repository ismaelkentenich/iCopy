//! One backup round: list iCloud -> register -> copy and verify pending parts.
use crate::dates;
use crate::disk;
use crate::download::{self, DownloadError};
use crate::layout;
use crate::logger;
use crate::model::PartKind;
use crate::registry::{PartJob, PendingCursor, Registry};
use crate::source::{IcloudSource, SourceError};
use crate::verify::{self, VerifyError};
use reqwest::blocking::Client;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::fmt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoundEnd {
    Complete,
    Relist,
    SessionExpired,
    NoSpace,
    DestMissing,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoundResult {
    pub end: RoundEnd,
    pub listed: usize,
    pub downloaded: usize,
    pub issues: Vec<String>,
    pub verified: usize,
    pub failed: usize,
    /// Not attempted (or cut short) because their URL was expiring: remain pending, unpenalized.
    pub deferred: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ProgressEvent {
    Listing {
        seen: usize,
    },
    Copying {
        done: usize,
        total: usize,
        current: String,
    },
    /// Periodic in-flight byte progress while a file is streaming from iCloud.
    CopyingBytes {
        done: usize,
        total: usize,
        current: String,
        in_flight_bytes: u64,
    },
    /// Requesting fresh URLs for the next `n` assets (without re-listing).
    RefreshingLinks {
        n: usize,
        done: usize,
        total: usize,
    },
    /// After a recovery: looking for files that are already in the folder.
    Matching {
        done: usize,
        total: usize,
    },
    /// Work of this round, computed once by the engine right after listing (no second scan needed by the UI).
    RoundPlan {
        files: usize,
        bytes: u64,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoundOptions {
    pub concurrency: usize,
    pub month: Option<String>,
}

/// Optional period filter, media filter, disk reserve, and download toggle for a backup round.
#[derive(Debug, Clone, PartialEq)]
pub struct RoundPolicy {
    /// When `Some`, only copy items captured in these `(year, month)` periods.
    pub periods: Option<BTreeSet<(i32, u8)>>,
    /// When `false`, only list iCloud (scan-only mode); do not download files yet.
    pub download: bool,
    /// Which media types to download locally.
    pub media_filter: crate::config::MediaFilter,
    /// Do not download the photos of the Hidden album.
    pub skip_hidden: bool,
    /// Minimum free disk space to reserve on `dest` (in bytes).
    pub min_free_bytes: u64,
}

impl Default for RoundPolicy {
    fn default() -> Self {
        RoundPolicy {
            periods: None,
            download: true,
            media_filter: crate::config::MediaFilter::All,
            skip_hidden: false,
            min_free_bytes: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ListingResult {
    Complete(usize),
    Interrupted(RoundEnd, usize),
}

#[derive(Debug)]
pub enum PartError {
    Download(DownloadError),
    Verification(VerifyError),
    Path(String),
    Disk(String),
    Registry(String),
    /// Atypical structure and the second download did not produce identical bytes.
    Mismatch,
    Cancelled,
}

/// Copied and verified part. `atypical`: non-standard structure in iCloud, confirmed by double download.
#[derive(Debug)]
struct Verified {
    downloaded: bool,
    sha: String,
    atypical: bool,
}

impl fmt::Display for PartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PartError::Download(e) => write!(f, "{e}"),
            PartError::Verification(e) => write!(f, "verification: {e}"),
            PartError::Path(m) => write!(f, "path: {m}"),
            PartError::Disk(m) => write!(f, "disk: {m}"),
            PartError::Registry(m) => write!(f, "registry: {m}"),
            PartError::Mismatch => write!(f, "the two downloads do not match"),
            PartError::Cancelled => write!(f, "cancelled"),
        }
    }
}

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn result(end: RoundEnd, listed: usize) -> RoundResult {
    RoundResult {
        end,
        listed,
        downloaded: 0,
        issues: Vec::new(),
        verified: 0,
        failed: 0,
        deferred: 0,
    }
}

/// Do not start a download if its link expires before `now + MARGIN + size / CONSERVATIVE_RATE`.
const EXPIRY_MARGIN: i64 = 120;
const CONSERVATIVE_RATE: u64 = 2 * 1024 * 1024;
/// A rejection (401/403/404/410) with a listing newer than this is a real asset failure.
pub const RECENT_LISTING: i64 = 600;
/// Parts whose links are refreshed together (the next expiring items in the queue).
pub const REFRESH_BATCH: usize = 200;
/// Maximum pending parts held in RAM at once while streaming jobs via keyset cursor.
const QUEUE_BATCH: usize = 500;
/// Along with one part's link, also refresh queued links expiring within this horizon.
const REFRESH_HORIZON: i64 = 600;

/// Bounded in-memory queue backed by keyset-paginated SQLite queries so huge libraries
/// never allocate all pending URLs in RAM at once.
struct JobBatcher<'a> {
    buf: VecDeque<PartJob>,
    cursor: Option<PendingCursor>,
    exhausted: bool,
    now_ts: i64,
    month: Option<&'a str>,
    periods: Option<&'a BTreeSet<(i32, u8)>>,
    media: crate::config::MediaFilter,
}

impl<'a> JobBatcher<'a> {
    fn new(
        now_ts: i64,
        month: Option<&'a str>,
        periods: Option<&'a BTreeSet<(i32, u8)>>,
        media: crate::config::MediaFilter,
    ) -> Self {
        Self {
            buf: VecDeque::new(),
            cursor: None,
            exhausted: false,
            now_ts,
            month,
            periods,
            media,
        }
    }

    fn refill(&mut self, registry: &Mutex<Registry>) -> anyhow::Result<()> {
        if self.exhausted || self.buf.len() >= REFRESH_BATCH {
            return Ok(());
        }
        let batch = registry.lock().unwrap().pending_parts_batch(
            self.now_ts,
            self.month,
            self.periods,
            self.media,
            self.cursor.as_ref(),
            QUEUE_BATCH,
        )?;
        if batch.len() < QUEUE_BATCH {
            self.exhausted = true;
        }
        if let Some((last_cursor, _)) = batch.last() {
            self.cursor = Some(last_cursor.clone());
        }
        for (_, job) in batch {
            self.buf.push_back(job);
        }
        Ok(())
    }

    fn pop_front(&mut self, registry: &Mutex<Registry>) -> Option<PartJob> {
        if self.buf.is_empty() {
            let _ = self.refill(registry);
        }
        self.buf.pop_front()
    }
}
/// Maximum times a single part can request a fresh link in one round (very long downloads).
const MAX_PART_REFRESHES: u32 = 5;

/// Result of requesting a fresh link for a part.
#[allow(clippy::large_enum_variant)]
enum Refreshed {
    New(PartJob),
    /// No longer in iCloud (or unknown to the bridge): stays pending until next listing.
    Missing,
    /// Could not refresh (bridge without `refresh`, error...): fall back to re-listing.
    Unavailable,
}

/// Shared state across threads for refreshing links without re-listing.
struct Refresher<'a> {
    /// Only one thread refreshes at a time (the bridge handles one request at a time).
    source: Mutex<&'a mut dyn IcloudSource>,
    broken: AtomicBool,
    /// Per part: when its link was refreshed (to judge rejections) and how many times it requested one.
    refreshed: Mutex<HashMap<(String, PartKind), (i64, u32)>>,
    batches: AtomicUsize,
    links: AtomicUsize,
}

/// Expiry (unix) of an iCloud URL: `e` query parameter. `None` if absent.
pub fn url_expiry(url: &str) -> Option<i64> {
    let without_frag = url.split('#').next()?;
    let (_, query) = without_frag.split_once('?')?;
    query
        .split('&')
        .find_map(|kv| kv.strip_prefix("e="))
        .and_then(|v| v.parse().ok())
}

/// Link will expire before `size` bytes can be downloaded at a conservative rate.
pub fn expires_soon(url: &str, size: u64, now: i64) -> bool {
    url_expiry(url).is_some_and(|e| e <= now + EXPIRY_MARGIN + (size / CONSERVATIVE_RATE) as i64)
}

/// After a server rejection: was it caused by link expiry (request another without penalty)
/// or is it a real asset failure (counts as an attempt, to avoid infinite retries)?
/// `trust_e` is false when the clock disagrees with expiries (see `run_round`).
pub fn rejected_due_to_expiry(url: &str, list_end: i64, now: i64, trust_e: bool) -> bool {
    now - list_end > RECENT_LISTING
        || (trust_e && url_expiry(url).is_some_and(|e| e <= now + EXPIRY_MARGIN))
}

/// Lists iCloud into the registry. Only saves the list mark if listing finished cleanly.
pub fn list_into_registry(
    registry: &Mutex<Registry>,
    source: &mut dyn IcloudSource,
    cancel: &AtomicBool,
    progress: &(dyn Fn(ProgressEvent) + Sync),
) -> anyhow::Result<ListingResult> {
    let mark = now();
    let mut reg_error: Option<anyhow::Error> = None;
    let mut seen = 0usize;
    let r = source.list(&mut |asset| {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        if let Err(e) = registry.lock().unwrap().upsert_asset(&asset, mark) {
            reg_error = Some(e);
            return false;
        }
        seen += 1;
        if seen.is_multiple_of(25) {
            progress(ProgressEvent::Listing { seen });
        }
        true
    });
    if let Some(e) = reg_error {
        return Err(e);
    }
    match r {
        Ok(_) => {
            registry.lock().unwrap().save_list_mark(mark)?;
            progress(ProgressEvent::Listing { seen });
            Ok(ListingResult::Complete(seen))
        }
        Err(SourceError::SessionExpired) => {
            Ok(ListingResult::Interrupted(RoundEnd::SessionExpired, seen))
        }
        Err(SourceError::Cancelled) => Ok(ListingResult::Interrupted(RoundEnd::Cancelled, seen)),
        Err(e) => Err(anyhow::anyhow!("listing iCloud: {e}")),
    }
}

const ALBUMS_KEY: &str = "albumes_unix";

/// Reads the user's albums if the last reading is older than `max_age` seconds. Albums are extra
/// information: a failure is logged and nothing already saved is lost.
pub fn sync_albums(dest: &Path, registry: &Mutex<Registry>, source: &mut dyn IcloudSource, max_age: i64) {
    let last = registry.lock().unwrap().read_meta(ALBUMS_KEY).ok().flatten().and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
    if now() - last < max_age {
        return;
    }
    let mut albums = Vec::new();
    let r = source.albums(&mut |a| albums.push(a)).map_err(|e| anyhow::anyhow!("{e}")).and_then(|_| {
        let mut reg = registry.lock().unwrap();
        for a in &albums {
            reg.save_album(a)?;
        }
        reg.drop_albums_except(&albums.iter().map(|a| a.id.clone()).collect())?;
        reg.save_meta(ALBUMS_KEY, &now().to_string())
    });
    let msg = match r {
        Ok(()) => format!("INFO albums saved: {}", albums.len()),
        Err(e) => format!("WARN albums could not be read: {e:#}"),
    };
    logger::write(&dest.join(".icopia"), &msg);
}

pub fn run_round(
    dest: &Path,
    registry: &Mutex<Registry>,
    source: &mut dyn IcloudSource,
    http: &Client,
    opt: &RoundOptions,
    cancel: &AtomicBool,
    progress: &(dyn Fn(ProgressEvent) + Sync),
) -> anyhow::Result<RoundResult> {
    run_round_with(
        dest,
        registry,
        source,
        http,
        opt,
        &RoundPolicy::default(),
        cancel,
        progress,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn run_round_with(
    dest: &Path,
    registry: &Mutex<Registry>,
    source: &mut dyn IcloudSource,
    http: &Client,
    opt: &RoundOptions,
    policy: &RoundPolicy,
    cancel: &AtomicBool,
    progress: &(dyn Fn(ProgressEvent) + Sync),
) -> anyhow::Result<RoundResult> {
    if !dest.is_dir() {
        return Ok(result(RoundEnd::DestMissing, 0));
    }
    if cancel.load(Ordering::Relaxed) {
        return Ok(result(RoundEnd::Cancelled, 0));
    }
    let data_dir = dest.join(".icopia");
    registry.lock().unwrap().set_skip_hidden(policy.skip_hidden)?;
    let t_list = std::time::Instant::now();
    logger::write(&data_dir, "INFO listing iCloud library...");
    let listed = match list_into_registry(registry, source, cancel, progress)? {
        ListingResult::Complete(n) => {
            logger::write(
                &data_dir,
                &format!(
                    "INFO listing complete: {n} items in {:.1}s",
                    t_list.elapsed().as_secs_f64()
                ),
            );
            n
        }
        ListingResult::Interrupted(end, n) => {
            logger::write(
                &data_dir,
                &format!("WARN listing interrupted ({end:?}) after {n} items"),
            );
            return Ok(result(end, n));
        }
    };
    if policy.download {
        crate::recover::adopt_files(dest, registry, cancel, &|done, total| {
            progress(ProgressEvent::Matching { done, total })
        })?;
    }
    let list_end = now();

    if let Some(p) = &policy.periods {
        logger::write(
            &data_dir,
            &format!(
                "INFO local backup period filter active: {} month(s)",
                p.len()
            ),
        );
    }
    if policy.media_filter != crate::config::MediaFilter::All {
        logger::write(
            &data_dir,
            &format!("INFO media filter active: {:?}", policy.media_filter),
        );
    }
    if policy.skip_hidden {
        logger::write(&data_dir, "INFO hidden photos are not downloaded (settings)");
    }
    let query_now = now();
    let (total, total_bytes) = registry.lock().unwrap().pending_parts_stats(
        query_now,
        opt.month.as_deref(),
        policy.periods.as_ref(),
        policy.media_filter,
    )?;
    if !policy.download {
        logger::write(
            &data_dir,
            &format!("INFO scan-only mode (auto-save off): {total} pending file(s) ready for manual copy"),
        );
        return Ok(result(RoundEnd::Complete, listed));
    }
    progress(ProgressEvent::RoundPlan {
        files: total,
        bytes: total_bytes,
    });
    let mut initial_batcher = JobBatcher::new(
        query_now,
        opt.month.as_deref(),
        policy.periods.as_ref(),
        policy.media_filter,
    );
    initial_batcher.refill(registry)?;
    // If right after listing all links already appear expired, re-listing would not help
    // (skewed clock or listing took longer than link lifetime): ignore `e` and try anyway.
    let mut with_e = initial_batcher
        .buf
        .iter()
        .filter(|t| url_expiry(&t.url).is_some())
        .peekable();
    let trust_e =
        with_e.peek().is_none() || !with_e.all(|t| expires_soon(&t.url, t.size, list_end));
    if !trust_e {
        logger::write(
            &data_dir,
            "WARN all links appear expired right after listing (skewed clock?); trying anyway",
        );
    }
    if total == 0 {
        logger::write(&data_dir, "INFO library up to date: 0 pending files");
    } else {
        logger::write(
            &data_dir,
            &format!(
                "INFO queued {total} pending file(s) ({:.1} MB) with concurrency={}",
                total_bytes as f64 / (1024.0 * 1024.0),
                opt.concurrency.max(1)
            ),
        );
    }
    let queue = Mutex::new(initial_batcher);
    let done = AtomicUsize::new(0);
    let issues = Mutex::new(Vec::new());
    let downloaded = AtomicUsize::new(0);
    let verified = AtomicUsize::new(0);
    let failed = AtomicUsize::new(0);
    let deferred = AtomicUsize::new(0);
    let in_flight_bytes = AtomicU64::new(0);
    let relist = AtomicBool::new(false);
    // A link expired mid-download and could not be refreshed: remaining queued items wait for next listing.
    let stop = AtomicBool::new(false);
    let no_space = AtomicBool::new(false);
    let refresher = Refresher {
        source: Mutex::new(source),
        broken: AtomicBool::new(false),
        refreshed: Mutex::new(HashMap::new()),
        batches: AtomicUsize::new(0),
        links: AtomicUsize::new(0),
    };
    let on_refresh = |n: usize| {
        progress(ProgressEvent::RefreshingLinks {
            n,
            done: done.load(Ordering::Relaxed),
            total,
        })
    };
    let report_deferred = |job: &PartJob, reason: &str| {
        issues.lock().unwrap().push(format!("{} ({}): {reason}; retry after the next inventory", job.base_name, job.kind.as_str()));
    };
    let refresh = |t: &PartJob| {
        refresh_links(
            &refresher,
            t,
            &queue,
            registry,
            &data_dir,
            cancel,
            &deferred,
            &on_refresh,
            &report_deferred,
        )
    };

    std::thread::scope(|s| {
        for _ in 0..opt.concurrency.max(1) {
            s.spawn(|| loop {
                if cancel.load(Ordering::Relaxed) || no_space.load(Ordering::Relaxed) || stop.load(Ordering::Relaxed) {
                    break;
                }
                let Some(mut t) = queue.lock().unwrap().pop_front(registry) else { break };
                // Link about to expire: request fresh links for this and upcoming queued items without
                // re-listing. If unavailable, skip without counting as failure and continue with others.
                if trust_e && expires_soon(&t.url, t.size, now()) {
                    match refresh(&t) {
                        Refreshed::New(n) => t = n,
                        other => {
                            if matches!(other, Refreshed::Unavailable) {
                                relist.store(true, Ordering::Relaxed);
                            }
                            report_deferred(&t, if matches!(other, Refreshed::Unavailable) {
                                "link refresh unavailable"
                            } else { "no usable refreshed link" });
                            deferred.fetch_add(1, Ordering::Relaxed);
                            done.fetch_add(1, Ordering::Relaxed);
                            continue;
                        }
                    }
                }
                let needed = t.size.saturating_add(policy.min_free_bytes);
                if !disk::fits(dest, needed) {
                    logger::write(
                        &data_dir,
                        &format!("WARN disk space limit reached while preparing {} (need {} bytes including reserve)", t.base_name, needed),
                    );
                    no_space.store(true, Ordering::Relaxed);
                    break;
                }
                let current = format!("{} ({})", t.base_name, t.kind.as_str());
                progress(ProgressEvent::Copying { done: done.load(Ordering::Relaxed), total, current: current.clone() });
                let refreshed_info = refresher.refreshed.lock().unwrap().get(&(t.asset_id.clone(), t.kind)).copied();
                let tracker = InFlightTracker::new(&in_flight_bytes);
                let on_bytes = |written: u64, _size: u64| {
                    let live = tracker.update(written);
                    progress(ProgressEvent::CopyingBytes {
                        done: done.load(Ordering::Relaxed),
                        total,
                        current: current.clone(),
                        in_flight_bytes: live,
                    });
                };
                let part_res = process_part(dest, registry, http, &t, cancel, Some(&on_bytes));
                drop(tracker);
                match part_res {
                    Ok(v) => {
                        downloaded.fetch_add(usize::from(v.downloaded), Ordering::Relaxed);
                        if let Err(e) = registry.lock().unwrap().mark_verified_with(&t.asset_id, t.kind, &v.sha, v.atypical) {
                            issues.lock().unwrap().push(format!("{}: {e}", t.base_name));
                            logger::write(&data_dir, &format!("ERROR registry {}: {e:#}", t.asset_id));
                            failed.fetch_add(1, Ordering::Relaxed);
                        } else {
                            let label = t.path.as_deref().unwrap_or(&t.base_name);
                            let short_sha = &v.sha[..v.sha.len().min(12)];
                            let extra = if v.atypical { " [atypical]" } else { "" };
                            logger::write(
                                &data_dir,
                                &format!(
                                    "OK verified {label} ({}, {:.2} MB, sha256={short_sha}){extra}",
                                    t.kind.as_str(),
                                    t.size as f64 / (1024.0 * 1024.0),
                                ),
                            );
                            verified.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                    Err(PartError::Cancelled) => break,
                    Err(PartError::Download(DownloadError::UrlExpired(_)))
                        if rejected_due_to_expiry(&t.url, refreshed_info.map_or(list_end, |r| r.0), now(), trust_e) =>
                    {
                        // Request another link and resume (`.part` is preserved); if not possible, defer.
                        let next = if refreshed_info.map_or(0, |r| r.1) < MAX_PART_REFRESHES { refresh(&t) } else { Refreshed::Missing };
                        match next {
                            Refreshed::New(n) => {
                                queue.lock().unwrap().buf.push_front(n);
                                continue;
                            }
                            Refreshed::Missing => {
                                report_deferred(&t, "no usable replacement for the expired link");
                                deferred.fetch_add(1, Ordering::Relaxed);
                            }
                            Refreshed::Unavailable => {
                                report_deferred(&t, "refresh unavailable after the link expired");
                                deferred.fetch_add(1, Ordering::Relaxed);
                                relist.store(true, Ordering::Relaxed);
                                stop.store(true, Ordering::Relaxed);
                            }
                        }
                    }
                    Err(e) => {
                        let msg = match e {
                            // Freshly requested link still rejected: real failure, using distinct text
                            // so re-listing does not forgive it.
                            PartError::Download(DownloadError::UrlExpired(c)) => {
                                relist.store(true, Ordering::Relaxed);
                                format!("iCloud rejected a freshly requested link (HTTP {c})")
                            }
                            other => other.to_string(),
                        };

                        logger::write(&data_dir, &format!("FAIL {} {} ({}): {msg}", t.base_name, t.kind.as_str(), t.asset_id));
                        let retry = match registry.lock().unwrap().record_failure(&t.asset_id, t.kind, &msg, now()) {
                            Ok(at) => chrono::DateTime::from_timestamp(at, 0).map(|dt| dt.with_timezone(&chrono::Local).to_string()).unwrap_or_else(|| at.to_string()),
                            Err(e) => format!("could not schedule retry: {e}"),
                        };
                        issues.lock().unwrap().push(format!("{} ({}): {msg}; retry: {retry}", t.base_name, t.kind.as_str()));
                        failed.fetch_add(1, Ordering::Relaxed);
                    }
                }
                let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                progress(ProgressEvent::Copying { done: n, total, current });
            });
        }
    });

    if stop.load(Ordering::Relaxed)
        && !cancel.load(Ordering::Relaxed)
        && !no_space.load(Ordering::Relaxed)
    {
        let already_accounted = verified.load(Ordering::Relaxed)
            + failed.load(Ordering::Relaxed)
            + deferred.load(Ordering::Relaxed);
        let remaining = total.saturating_sub(already_accounted);
        let mut jobs = queue.lock().unwrap();
        for _ in 0..remaining {
            let Some(job) = jobs.pop_front(registry) else { break };
            report_deferred(&job, "queue paused pending fresh links");
        }
        deferred.fetch_add(remaining, Ordering::Relaxed);
    }
    let (batches, links) = (
        refresher.batches.load(Ordering::Relaxed),
        refresher.links.load(Ordering::Relaxed),
    );
    let draining = download::active_readers();
    if draining > 0 {
        logger::write(
            &data_dir,
            &format!("INFO {draining} download reader thread(s) still draining after round end"),
        );
    }
    if batches > 0 {
        logger::write(
            &data_dir,
            &format!("LINKS REFRESHED: {links} assets in {batches} batches, without re-listing"),
        );
    }
    let deferred = deferred.load(Ordering::Relaxed);
    if deferred > 0 {
        logger::write(
            &data_dir,
            &format!("LINKS EXPIRING: {deferred} files deferred until next listing"),
        );
    }

    let end = if cancel.load(Ordering::Relaxed) {
        RoundEnd::Cancelled
    } else if no_space.load(Ordering::Relaxed) {
        RoundEnd::NoSpace
    } else if relist.load(Ordering::Relaxed) {
        RoundEnd::Relist
    } else {
        RoundEnd::Complete
    };
    let reg = registry.lock().unwrap();
    let (pending, _) = reg.pending_parts_stats(i64::MAX, opt.month.as_deref(), policy.periods.as_ref(), policy.media_filter)?;
    let next_retry = reg.next_retry_in(opt.month.as_deref(), policy.periods.as_ref())?;
    logger::write(&data_dir, &format!(
        "INFO stage summary: inventoried={listed}, copied_and_validated={}, failed={}, deferred={deferred}, pending={pending}, next_retry_unix={next_retry:?}",
        verified.load(Ordering::Relaxed), failed.load(Ordering::Relaxed),
    ));
    Ok(RoundResult {
        end,
        listed,
        downloaded: downloaded.load(Ordering::Relaxed),
        issues: issues.into_inner().unwrap(),
        verified: verified.load(Ordering::Relaxed),
        failed: failed.load(Ordering::Relaxed),
        deferred,
    })
}

/// Requests fresh links for `t` (already popped from queue) and upcoming expiring parts in queue,
/// without re-listing. Updates registry (without touching list mark) and queue.
/// Parts of assets no longer present are removed from queue and counted as deferred.
#[allow(clippy::too_many_arguments)]
fn refresh_links(
    r: &Refresher,
    t: &PartJob,
    queue: &Mutex<JobBatcher<'_>>,
    registry: &Mutex<Registry>,
    data_dir: &Path,
    cancel: &AtomicBool,
    deferred: &AtomicUsize,
    notify: &dyn Fn(usize),
    report_deferred: &dyn Fn(&PartJob, &str),
) -> Refreshed {
    if r.broken.load(Ordering::Relaxed) {
        return Refreshed::Unavailable;
    }
    let mut source = r.source.lock().unwrap();
    if r.broken.load(Ordering::Relaxed) {
        return Refreshed::Unavailable;
    }
    let start = now();
    let mut ids: Vec<String> = vec![t.asset_id.clone()];
    {
        let mut c = queue.lock().unwrap();
        let _ = c.refill(registry);
        let mut seen: HashSet<&str> = HashSet::from([t.asset_id.as_str()]);
        for j in c
            .buf
            .iter()
            .filter(|j| expires_soon(&j.url, j.size, start + REFRESH_HORIZON))
            .take(REFRESH_BATCH - 1)
        {
            if seen.insert(j.asset_id.as_str()) {
                ids.push(j.asset_id.clone());
            }
        }
    }
    notify(ids.len());
    logger::write(
        data_dir,
        &format!("INFO refreshing {} expiring iCloud link(s)...", ids.len()),
    );
    let mut refreshed_ids: HashSet<String> = HashSet::new();
    let mut reg_error: Option<anyhow::Error> = None;
    let res = source.refresh(&ids, &mut |a| {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        if let Err(e) = registry.lock().unwrap().update_links(&a) {
            reg_error = Some(e);
            return false;
        }
        refreshed_ids.insert(a.id);
        true
    });
    drop(source);
    let err_msg = match (&res, &reg_error) {
        (_, Some(e)) => Some(format!("registry: {e:#}")),
        (Err(e), None) => Some(e.to_string()),
        // Nothing refreshed (e.g. bridge doesn't know the last listing): better to re-list.
        (Ok(_), None) if refreshed_ids.is_empty() => Some("bridge returned no assets".into()),
        _ => None,
    };
    if let Some(m) = err_msg {
        if !cancel.load(Ordering::Relaxed) {
            logger::write(
                data_dir,
                &format!("WARNING: could not refresh links ({m}); will re-list"),
            );
        }
        r.broken.store(true, Ordering::Relaxed);
        return Refreshed::Unavailable;
    }
    r.batches.fetch_add(1, Ordering::Relaxed);
    r.links.fetch_add(refreshed_ids.len(), Ordering::Relaxed);
    let missing: HashSet<&str> = ids
        .iter()
        .map(String::as_str)
        .filter(|i| !refreshed_ids.contains(*i))
        .collect();
    if !missing.is_empty() {
        logger::write(
            data_dir,
            &format!(
                "WARNING: {} assets no longer in iCloud; waiting for next listing",
                missing.len()
            ),
        );
    }
    // Fresh jobs from registry (url, size, checksum, path... already updated).
    let mut fresh: HashMap<(String, PartKind), PartJob> = HashMap::new();
    {
        let reg = registry.lock().unwrap();
        for id in &refreshed_ids {
            for j in reg.jobs_for(id).unwrap_or_default() {
                fresh.insert((j.asset_id.clone(), j.kind), j);
            }
        }
    }
    {
        let mut map = r.refreshed.lock().unwrap();
        for key in fresh.keys() {
            map.entry(key.clone()).or_insert((0, 0)).0 = start;
        }
        if let Some(e) = map.get_mut(&(t.asset_id.clone(), t.kind)) {
            e.1 += 1;
        }
    }
    {
        let mut c = queue.lock().unwrap();
        let before = c.buf.len();
        c.buf.retain(|job| {
            if missing.contains(job.asset_id.as_str()) {
                report_deferred(job, "asset absent from the link refresh response");
                false
            } else { true }
        });
        deferred.fetch_add(before - c.buf.len(), Ordering::Relaxed);
        for j in c.buf.iter_mut() {
            if let Some(n) = fresh.get(&(j.asset_id.clone(), j.kind)) {
                *j = n.clone();
            }
        }
    }
    match fresh.remove(&(t.asset_id.clone(), t.kind)) {
        // Freshly refreshed is the newest available: attempt even if the file is so large
        // the link might expire before finishing (download will resume with another link).
        Some(n) if url_expiry(&n.url).is_none_or(|e| e > now() + EXPIRY_MARGIN) => {
            Refreshed::New(n)
        }
        _ => Refreshed::Missing,
    }
}

/// Tracks one worker's in-flight downloaded bytes and automatically subtracts them on drop
/// so concurrent progress stays accurate and never double-counts once verified.
struct InFlightTracker<'a> {
    shared: &'a AtomicU64,
    reported: AtomicU64,
}

impl<'a> InFlightTracker<'a> {
    fn new(shared: &'a AtomicU64) -> Self {
        Self {
            shared,
            reported: AtomicU64::new(0),
        }
    }

    fn update(&self, written: u64) -> u64 {
        let prev = self.reported.swap(written, Ordering::Relaxed);
        if written >= prev {
            self.shared.fetch_add(written - prev, Ordering::Relaxed) + (written - prev)
        } else {
            let diff = prev - written;
            self.shared
                .fetch_sub(diff, Ordering::Relaxed)
                .saturating_sub(diff)
        }
    }
}

impl Drop for InFlightTracker<'_> {
    fn drop(&mut self) {
        let prev = self.reported.swap(0, Ordering::Relaxed);
        if prev > 0 {
            self.shared.fetch_sub(prev, Ordering::Relaxed);
        }
    }
}

fn process_part(
    dest: &Path,
    registry: &Mutex<Registry>,
    http: &Client,
    t: &PartJob,
    cancel: &AtomicBool,
    on_bytes: Option<&dyn Fn(u64, u64)>,
) -> Result<Verified, PartError> {
    let rel = match &t.path {
        Some(r) => r.clone(),
        None => {
            let mut reg = registry.lock().unwrap();
            let rel = {
                let query = &*reg;
                layout::choose_path(
                    &t.base_name,
                    &t.asset_id,
                    &t.date,
                    t.kind,
                    &t.extension,
                    &mut |key| {
                        let on_disk = layout::on_disk(dest, key);
                        query.path_taken(key).unwrap_or(true)
                            || on_disk.exists()
                            || download::part_path(&on_disk).exists()
                    },
                )
                .map_err(|e| PartError::Path(e.to_string()))?
            };
            reg.assign_path(&t.asset_id, t.kind, &rel)
                .map_err(|e| PartError::Path(e.to_string()))?;
            rel
        }
    };
    let final_path = layout::on_disk(dest, &rel);
    if let Some(p) = final_path.parent() {
        std::fs::create_dir_all(p).map_err(|e| PartError::Disk(e.to_string()))?;
    }
    // Recovery from a crash between "rename" and "mark verified": only adopt the final file
    // if it is the exact `.part` that was verified (matching recorded SHA-256).
    if let Some(expected) = &t.pending_sha {
        if final_path.exists() {
            let v = if t.atypical_structure {
                verify::verify_file_without_structure(&final_path, t.size)
            } else {
                verify::verify_file(&final_path, t.size, &t.extension)
            };
            if let Ok(sha) = v {
                if &sha == expected {
                    let _ = dates::set(&final_path, &t.date);
                    return Ok(Verified {
                        downloaded: false,
                        sha,
                        atypical: t.atypical_structure,
                    });
                }
            }
        }
    }
    let part = download::part_path(&final_path);
    let identity = format!("{}:{}", t.size, t.checksum);
    download::download_with_progress(
        http,
        &t.url,
        &part,
        t.size,
        &identity,
        cancel,
        download::READ_TIMEOUT,
        on_bytes,
    )
    .map_err(download_error)?;
    let (sha, atypical) = match verify::verify_file(&part, t.size, &t.extension) {
        Ok(sha) => (sha, false),
        // Exact size but non-standard structure: may be the original as stored by Apple
        // (e.g. JPEG without EOI saved from WhatsApp). Accept only if a second independent
        // download yields the exact same bytes.
        Err(VerifyError::Structure(_)) => (
            confirm_by_double_download(dest, http, t, &part, &final_path, &identity, cancel)?,
            true,
        ),
        Err(f) => {
            download::delete_part(&part);
            return Err(PartError::Verification(f));
        }
    };
    registry
        .lock()
        .unwrap()
        .record_pending_sha(&t.asset_id, t.kind, &sha, atypical)
        .map_err(|e| PartError::Registry(e.to_string()))?;
    if let Err(e) = dates::set(&part, &t.date) {
        logger::write(&dest.join(".icopia"), &format!("WARN could not set the capture date of {rel}: {e}"));
    }
    std::fs::rename(&part, &final_path).map_err(|e| PartError::Disk(e.to_string()))?;
    let _ = std::fs::remove_file(download::meta_path(&part));
    Ok(Verified { sha, atypical, downloaded: true })
}

fn download_error(e: DownloadError) -> PartError {
    match e {
        DownloadError::Cancelled => PartError::Cancelled,
        other => PartError::Download(other),
    }
}

/// `<final>.part2`: second independent download to confirm an atypical-structure file.
pub fn part2_path(final_path: &Path) -> std::path::PathBuf {
    let mut s = final_path.as_os_str().to_owned();
    s.push(".part2");
    s.into()
}

/// Downloads the part again from byte 0 into `<final>.part2` (fresh request, no resume) and
/// compares SHA-256. Match: returns SHA (`.part` is ready to rename). Mismatch: deletes both.
/// If the second download fails (network, expired link, cancelled), `.part` is kept for the
/// next attempt and `.part2` is discarded.
fn confirm_by_double_download(
    dest: &Path,
    http: &Client,
    t: &PartJob,
    part: &Path,
    final_path: &Path,
    identity: &str,
    cancel: &AtomicBool,
) -> Result<String, PartError> {
    let part2 = part2_path(final_path);
    download::delete_part(&part2);
    let second = download::download(
        http,
        &t.url,
        &part2,
        t.size,
        &format!("{identity}:2"),
        cancel,
    );
    let compare = second.map_err(download_error).and_then(|_| {
        let a =
            verify::verify_file_without_structure(part, t.size).map_err(PartError::Verification)?;
        let b = verify::verify_file_without_structure(&part2, t.size)
            .map_err(PartError::Verification)?;
        Ok((a, b))
    });
    download::delete_part(&part2);
    let (a, b) = compare?;
    let data_dir = dest.join(".icopia");
    let label = format!("{} ({})", t.base_name, t.kind.as_str());
    if a == b {
        logger::write(
            &data_dir,
            &format!(
                "ATYPICAL {label}: non-standard structure in iCloud; confirmed by double download"
            ),
        );
        Ok(a)
    } else {
        logger::write(&data_dir, &format!("ATYPICAL {label}: non-standard structure in iCloud; the two downloads do not match"));
        download::delete_part(part);
        Err(PartError::Mismatch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://cvws-h2.icloud-content.com/B/AbC/${f}?o=AtX&v=1&x=3&a=CAog&e=1762538400&fl=&r=d1&k=$k&ckc=com.apple.photos.cloud";

    #[test]
    fn reads_link_expiry() {
        assert_eq!(url_expiry(URL), Some(1_762_538_400));
        assert_eq!(url_expiry("http://x/a?e=5"), Some(5));
        assert_eq!(url_expiry("http://x/a?le=5&e=7#frag"), Some(7));
        assert_eq!(url_expiry("http://x/a"), None);
        assert_eq!(url_expiry("http://x/a?e="), None);
        assert_eq!(url_expiry("http://x/a?v=1"), None);
    }

    #[test]
    fn expires_soon_accounts_for_margin_and_size() {
        let e = 1_762_538_400;
        assert!(!expires_soon(URL, 1000, e - 121));
        assert!(expires_soon(URL, 1000, e - 120));
        // 200 MiB at 2 MiB/s = 100 s extra margin.
        assert!(expires_soon(URL, 200 * 1024 * 1024, e - 220));
        assert!(!expires_soon(URL, 200 * 1024 * 1024, e - 221));
        assert!(
            !expires_soon("http://x/no-expiry", u64::MAX / 2, 0),
            "without `e` never deferred"
        );
    }

    #[test]
    fn recent_rejection_is_real_failure_and_late_is_expiry() {
        let e = 1_762_538_400;
        // Recent listing and `e` far away: asset is genuinely broken.
        assert!(!rejected_due_to_expiry(URL, e - 3000, e - 2500, true));
        // `e` reached (or about to): expiry.
        assert!(rejected_due_to_expiry(URL, e - 500, e - 60, true));
        assert!(rejected_due_to_expiry(URL, e - 500, e + 10, true));
        // Listing older than 10 min: expiry even without `e`.
        assert!(rejected_due_to_expiry("http://x/a", 1000, 1000 + 601, true));
        assert!(!rejected_due_to_expiry(
            "http://x/a",
            1000,
            1000 + 600,
            true
        ));
        // Without trusting `e` (skewed clock) only listing age counts.
        assert!(!rejected_due_to_expiry(URL, e + 5000, e + 5100, false));
        assert!(rejected_due_to_expiry(URL, e + 5000, e + 5700, false));
    }
}
