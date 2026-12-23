//! Thread that runs periodic rounds and obeys menu commands.
use crate::audit;
use crate::config::{self, Config};
use crate::criteria::Criteria;
use crate::download;
use crate::engine::{self, ProgressEvent, RoundEnd, RoundOptions, RoundPolicy};
use crate::i18n::{miles, t, tf, T};
use crate::lock;
use crate::logger;
use crate::mirror::{self, MirrorEnd};
use crate::power::KeepAwake;
use crate::registry::Registry;
use crate::recover;
use crate::release::DeleteControl;
use crate::scheduler;
use crate::source::IcloudSource;
use crate::tray::release_thread::{self, PendingPlan};
use crate::tray::state::{Phase, Round, UiEvent, UiState};
use crate::tray::wizard::ReleaseEvent;
use reqwest::blocking::Client;
use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    CopyNow,
    /// The saved account or destination changed; finish the current operation, then reload config.
    Reconfigure,
    /// List/scan iCloud only (discovers available periods without downloading files).
    ScanOnly,
    ScanAll,
    Pause,
    Resume,
    Verify,
    VerifyPeriods,
    ResetAndVerify,
    /// Bring the backup back in order: check everything, repair it, and look for files already in the folder.
    Recover,
    /// Update the second copy now, without contacting iCloud.
    Mirror,
    /// Read-only verification against a custom folder (e.g. an external HD where copies were moved).
    VerifyIn(std::path::PathBuf),
    Quit,
    /// List iCloud and re-verify what would be freed (the plan waits for confirmation).
    ReleaseReview(Criteria),
    /// Delete the reviewed plan (pause and cancel via the shared `DeleteControl`).
    ReleaseExecute,
    /// Discard the plan without deleting anything.
    ReleaseDiscard,
    /// Restore items deleted in a release.
    ReleaseRestore(String),
}

impl Command {
    fn is_release(&self) -> bool {
        matches!(
            self,
            Command::ReleaseReview(_)
                | Command::ReleaseExecute
                | Command::ReleaseDiscard
                | Command::ReleaseRestore(_)
        )
    }
}

pub type LoadConfig = Box<dyn Fn() -> Config + Send>;
pub type OpenSource = Box<dyn Fn(&Config) -> anyhow::Result<Box<dyn IcloudSource>> + Send>;
pub type Emit = Box<dyn Fn(UiEvent) + Send + Sync>;

pub fn spawn(
    rx: Receiver<Command>,
    cancel: Arc<AtomicBool>,
    load_config: LoadConfig,
    open_source: OpenSource,
    emit: Emit,
) -> JoinHandle<()> {
    spawn_with(
        rx,
        cancel,
        Arc::new(DeleteControl::default()),
        load_config,
        open_source,
        emit,
    )
}

/// Like `spawn`, with the control (pause/cancel) for deletions run by the engine.
pub fn spawn_with(
    rx: Receiver<Command>,
    cancel: Arc<AtomicBool>,
    control: Arc<DeleteControl>,
    load_config: LoadConfig,
    open_source: OpenSource,
    emit: Emit,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        supervise(&rx, &cancel, &control, &*load_config, &*open_source, &*emit)
    })
}

/// What was being done to free up space, to tell the wizard if it fails.
#[derive(Debug, Clone, Copy)]
enum ReleaseStep {
    Review,
    Delete,
    Restore,
}

/// What survives an unexpected failure of the engine.
#[derive(Debug, Default)]
struct Carry {
    paused: bool,
    /// Failures in a row (a finished round resets it).
    failures: u32,
    /// Wait before the automatic round after a failure.
    retry: Option<Duration>,
    release: Option<ReleaseStep>,
}

/// Wait before trying again: 1 min, doubling up to 1 h.
fn retry_after(failures: u32) -> Duration {
    Duration::from_secs(60 << failures.saturating_sub(1).min(6)).min(Duration::from_secs(3600))
}

fn panic_text(p: &(dyn std::any::Any + Send)) -> &str {
    p.downcast_ref::<String>().map(String::as_str).or_else(|| p.downcast_ref::<&str>().copied()).unwrap_or("unknown")
}

/// Keeps the engine alive: an unexpected error (panic) is logged and shown, and the engine starts again.
/// An interrupted deletion is never resumed on its own: it has to be reviewed and confirmed again.
fn supervise(
    rx: &Receiver<Command>,
    cancel: &AtomicBool,
    control: &DeleteControl,
    load_config: &dyn Fn() -> Config,
    open_source: &dyn Fn(&Config) -> anyhow::Result<Box<dyn IcloudSource>>,
    emit: &(dyn Fn(UiEvent) + Sync),
) {
    let mut carry = Carry::default();
    loop {
        // Nothing half-done is reused: registry, bridge, and locks are opened again.
        let run = catch_unwind(AssertUnwindSafe(|| event_loop(rx, cancel, control, load_config, open_source, emit, &mut carry)));
        let Err(panic) = run else { return };
        carry.failures += 1;
        let reason = panic_text(&*panic);
        let cfg = load_config();
        if let Some(d) = cfg.account_dest().filter(|d| d.is_dir()) {
            logger::write(&d.join(".icopia"), &format!("ERROR engine stopped unexpectedly: {reason}; starting again"));
        }
        carry.retry = (!carry.paused && cfg.auto_check).then(|| retry_after(carry.failures));
        let text = match carry.retry {
            Some(d) => tf(T::AvMotorFallo, &[("m", &(d.as_secs() / 60))]),
            None => t(T::AvMotorFalloManual).to_string(),
        };
        let release = carry.release.take().map(|step| match step {
            ReleaseStep::Review => ReleaseEvent::ReviewFailed(text.clone()),
            ReleaseStep::Delete => ReleaseEvent::Failed(text.clone()),
            ReleaseStep::Restore => ReleaseEvent::RestoreFailed(text.clone()),
        });
        if let Some(e) = release {
            emit(UiEvent::Release(e));
        }
        if carry.failures == 1 {
            notice_err(&cfg, emit, text.clone());
        }
        // The registry could be what fails.
        let progress = catch_unwind(AssertUnwindSafe(|| saved_progress(&cfg))).unwrap_or_default();
        let mut state = UiState::with_progress(Phase::Error(text), &progress);
        state.detail.next_round = carry.retry.map(|d| engine::now() + d.as_secs() as i64);
        emit(UiEvent::State(state));
        // In case it fails right at the start, before listening to anything.
        std::thread::sleep(Duration::from_millis(250 << carry.failures.min(5)));
    }
}

fn notice_info(cfg: &Config, emit: &(dyn Fn(UiEvent) + Sync), text: impl Into<String>) {
    if cfg.notify_mode == crate::config::NotifyMode::All {
        emit(UiEvent::Notice {
            title: "icopia".into(),
            text: text.into(),
        });
    }
}

fn notice_err(cfg: &Config, emit: &(dyn Fn(UiEvent) + Sync), text: impl Into<String>) {
    if cfg.notify_mode != crate::config::NotifyMode::Off {
        emit(UiEvent::Notice {
            title: "icopia".into(),
            text: text.into(),
        });
    }
}

fn open_registry(dest: &Path) -> anyhow::Result<Registry> {
    Registry::open(&dest.join(".icopia").join("registro.db"))
}

fn emit_summary(cfg: &Config, phase: Phase, emit: &(dyn Fn(UiEvent) + Sync)) {
    emit(UiEvent::State(UiState::with_progress(phase, &saved_progress(cfg))));
}

fn saved_progress(cfg: &Config) -> crate::registry::Progress {
    cfg.account_dest()
        .filter(|d| d.is_dir())
        .and_then(|d| open_registry(&d).ok())
        .and_then(|mut r| {
            let _ = r.set_skip_hidden(!cfg.backup_hidden);
            r.progress().ok()
        })
        .unwrap_or_default()
}

/// Concurrency policy between copying and verifying: both share the single `cancel` flag, and
/// the UI always sends the command *before* raising the flag. So before starting a cancellable
/// operation we clear the flag and then drain the queue: a `Pause`/`Quit` that was already
/// requested is detected (instead of being erased by the reset) and the operation is skipped.
/// Other commands drained on the way are kept in order in `backlog`.
enum Gate {
    Go,
    Skip,
    Disconnected,
}

fn begin_cancellable(
    rx: &Receiver<Command>,
    cancel: &AtomicBool,
    backlog: &mut VecDeque<Command>,
) -> Gate {
    cancel.store(false, Ordering::SeqCst);
    loop {
        match rx.try_recv() {
            Ok(c @ (Command::Pause | Command::Quit)) => {
                // Re-queue it at the end so the main loop applies it in order, and do not start.
                backlog.push_back(c);
                return Gate::Skip;
            }
            Ok(c) => backlog.push_back(c),
            Err(TryRecvError::Empty) => return Gate::Go,
            Err(TryRecvError::Disconnected) => return Gate::Disconnected,
        }
    }
}

fn event_loop(
    rx: &Receiver<Command>,
    cancel: &AtomicBool,
    control: &DeleteControl,
    load_config: &dyn Fn() -> Config,
    open_source: &dyn Fn(&Config) -> anyhow::Result<Box<dyn IcloudSource>>,
    emit: &(dyn Fn(UiEvent) + Sync),
    carry: &mut Carry,
) {
    let http = download::client();
    let initial_cfg = load_config();
    let restarted = carry.failures > 0;
    let mut wait: Option<Duration> = if restarted {
        carry.retry
    } else {
        initial_cfg.auto_check.then_some(Duration::ZERO)
    };
    let mut last_end: Option<RoundEnd> = None;
    // The previous round deferred files due to expired links: the next listing refreshes them.
    let mut refresh = false;
    // Release plan waiting for confirmation, and the round wait that was active before it.
    let mut plan: Option<PendingPlan> = None;
    let mut normal_wait: Option<Option<Duration>> = None;
    // Commands that must be handled first, in order (release commands met while draining, backlog from gates).
    let mut deferred: VecDeque<Command> = VecDeque::new();
    // After a failure, the message stays on screen until there is something new.
    if !restarted {
        emit_summary(&initial_cfg, Phase::Idle, emit);
    }
    loop {
        carry.release = None;
        if config::take_restored() {
            notice_err(&load_config(), emit, t(T::AvConfigRestaurada));
        }
        let cmd = if let Some(c) = deferred.pop_front() {
            Some(c)
        } else {
            match wait {
                Some(d) => match rx.recv_timeout(d) {
                    Ok(c) => Some(c),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                None => match rx.recv() {
                    Ok(c) => Some(c),
                    Err(_) => return,
                },
            }
        };
        let mut force = false;
        let mut scan_only = false;
        let mut all_periods = false;
        match cmd {
            Some(Command::Quit) => {
                if let Some(p) = plan.take() {
                    p.discard();
                }
                return;
            }
            Some(Command::ReleaseReview(c)) => {
                if let Some(p) = plan.take() {
                    p.discard();
                }
                emit_summary(&load_config(), Phase::Idle, emit);
                carry.release = Some(ReleaseStep::Review);
                plan = release_thread::review(&load_config(), cancel, open_source, emit, &c);
                if plan.is_some() {
                    normal_wait.get_or_insert(wait);
                    wait = Some(release_thread::HEARTBEAT.min(control.policy.plan_expiry));
                }
                continue;
            }
            Some(Command::ReleaseExecute) => {
                match plan.take() {
                    // The heartbeat may not have run yet: never delete with an expired plan.
                    Some(p) if p.expired(control.policy.plan_expiry) => p.expire(emit),
                    // Neither with one made before the user changed what may be deleted.
                    Some(p) if !p.follows(&load_config()) => p.expire(emit),
                    Some(p) => {
                        control.pause.store(false, Ordering::SeqCst);
                        control.cancel.store(false, Ordering::SeqCst);
                        carry.release = Some(ReleaseStep::Delete);
                        release_thread::execute(p, control, emit);
                        emit_summary(&load_config(), Phase::Idle, emit);
                    }
                    None => release_thread::no_plan(&load_config(), emit),
                }
                wait = normal_wait.take().unwrap_or(wait);
                continue;
            }
            Some(Command::ReleaseDiscard) => {
                if let Some(p) = plan.take() {
                    p.discard();
                }
                wait = normal_wait.take().unwrap_or(wait);
                continue;
            }
            Some(Command::ReleaseRestore(session)) => {
                carry.release = Some(ReleaseStep::Restore);
                release_thread::restore(&load_config(), open_source, emit, &session);
                emit_summary(&load_config(), Phase::Idle, emit);
                continue;
            }
            // Waiting for confirmation: no rounds; refresh progress (or expire the plan).
            None if plan.is_some() => {
                if let Some(p) = plan.take_if(|p| p.expired(control.policy.plan_expiry)) {
                    p.expire(emit);
                    wait = normal_wait.take().unwrap_or(wait);
                } else if let Some(p) = &plan {
                    p.heartbeat();
                }
                continue;
            }
            Some(Command::Pause) => {
                carry.paused = true;
                wait = None;
                emit_summary(&load_config(), Phase::Paused, emit);
                continue;
            }
            Some(Command::Resume) | Some(Command::CopyNow) | Some(Command::Reconfigure) => {
                carry.paused = false;
                force = true;
            }
            Some(cmd @ (Command::ScanOnly | Command::ScanAll)) => {
                all_periods = cmd == Command::ScanAll;
                carry.paused = false;
                scan_only = true;
            }
            Some(Command::Verify) => {
                match begin_cancellable(rx, cancel, &mut deferred) {
                    Gate::Go => verify(&load_config(), cancel, emit),
                    Gate::Skip => {}
                    Gate::Disconnected => return,
                }
                continue;
            }
            Some(Command::VerifyPeriods) => {
                match begin_cancellable(rx, cancel, &mut deferred) {
                    Gate::Go => verify_scoped(&load_config(), cancel, emit, true),
                    Gate::Skip => {}
                    Gate::Disconnected => return,
                }
                continue;
            }
            Some(Command::ResetAndVerify) => {
                match begin_cancellable(rx, cancel, &mut deferred) {
                    Gate::Go => reset_and_verify(&load_config(), cancel, emit),
                    Gate::Skip => {}
                    Gate::Disconnected => return,
                }
                continue;
            }
            Some(Command::VerifyIn(folder)) => {
                match begin_cancellable(rx, cancel, &mut deferred) {
                    Gate::Go => verify_in_folder(&load_config(), &folder, cancel, emit),
                    Gate::Skip => {}
                    Gate::Disconnected => return,
                }
                continue;
            }
            Some(Command::Mirror) => {
                match begin_cancellable(rx, cancel, &mut deferred) {
                    Gate::Go => mirror_now(&load_config(), cancel, emit),
                    Gate::Skip => {}
                    Gate::Disconnected => return,
                }
                continue;
            }
            Some(Command::Recover) => {
                match begin_cancellable(rx, cancel, &mut deferred) {
                    Gate::Go => {}
                    Gate::Skip => continue,
                    Gate::Disconnected => return,
                }
                recover_backup(&load_config(), cancel, emit);
                if cancel.load(Ordering::Relaxed) {
                    continue;
                }
                carry.paused = false;
                force = true;
            }
            None => {}
        }
        if carry.paused {
            wait = None;
            continue;
        }
        // A command arriving right before clearing `cancel` (e.g. Pause) must not be lost:
        // after clearing it, process everything in the queue until empty.
        loop {
            cancel.store(false, Ordering::SeqCst);
            let mut had_any = false;
            loop {
                match rx.try_recv() {
                    Ok(Command::Quit) | Err(TryRecvError::Disconnected) => return,
                    Ok(Command::Pause) => carry.paused = true,
                    Ok(Command::Resume) | Ok(Command::CopyNow) | Ok(Command::Reconfigure) => {
                        carry.paused = false;
                        force = true;
                        scan_only = false;
                    }
                    Ok(cmd @ (Command::ScanOnly | Command::ScanAll)) => {
                        all_periods = cmd == Command::ScanAll;
                        carry.paused = false;
                        scan_only = true;
                    }
                    Ok(Command::Verify) => verify(&load_config(), cancel, emit),
                    Ok(Command::VerifyPeriods) => verify_scoped(&load_config(), cancel, emit, true),
                    Ok(Command::ResetAndVerify) => reset_and_verify(&load_config(), cancel, emit),
                    Ok(Command::VerifyIn(folder)) => {
                        verify_in_folder(&load_config(), &folder, cancel, emit)
                    }
                    Ok(c) if c.is_release() || matches!(c, Command::Recover | Command::Mirror) => {
                        deferred.push_back(c);
                        break;
                    }
                    Ok(_) => {}
                    Err(TryRecvError::Empty) => break,
                }
                had_any = true;
            }
            if !had_any || carry.paused || !deferred.is_empty() {
                break;
            }
        }
        if !deferred.is_empty() {
            continue;
        }
        if carry.paused {
            wait = None;
            emit_summary(&load_config(), Phase::Paused, emit);
            continue;
        }
        wait = one_round(
            &load_config(),
            &http,
            cancel,
            open_source,
            emit,
            force,
            scan_only,
            all_periods,
            &mut last_end,
            &mut refresh,
        );
        carry.failures = 0;
    }
}

#[allow(clippy::too_many_arguments)]
fn one_round(
    cfg: &Config,
    http: &Client,
    cancel: &AtomicBool,
    open_source: &dyn Fn(&Config) -> anyhow::Result<Box<dyn IcloudSource>>,
    emit: &(dyn Fn(UiEvent) + Sync),
    force: bool,
    scan_only: bool,
    all_periods: bool,
    last_end: &mut Option<RoundEnd>,
    refresh: &mut bool,
) -> Option<Duration> {
    // Quiet hours: defer automatic (non-forced, non-scan-only) rounds.
    if !force && !scan_only && cfg.in_quiet_hours() {
        if let Some(d) = cfg.account_dest().filter(|d| d.is_dir()) {
            logger::write(
                &d.join(".icopia"),
                "INFO quiet hours active; deferring automatic check (5 min)",
            );
        }
        return Some(Duration::from_secs(300));
    }
    let Some(base_dest) = cfg.dest.clone() else {
        emit(UiEvent::State(UiState::no_data(Phase::NoDest)));
        return None;
    };
    if cfg.apple_id.is_none() {
        emit(UiEvent::State(UiState::no_data(Phase::SessionExpired)));
        return None;
    }
    if !base_dest.is_dir() {
        emit(UiEvent::State(UiState::no_data(Phase::DestMissing)));
        return Some(Duration::from_secs(600));
    }
    let dest = match cfg.ensure_account_dest() {
        Ok(Some(d)) => d,
        Ok(None) => {
            emit(UiEvent::State(UiState::no_data(Phase::DestMissing)));
            return Some(Duration::from_secs(600));
        }
        Err(e) => {
            emit(UiEvent::State(UiState::no_data(Phase::Error(
                e.to_string(),
            ))));
            return Some(Duration::from_secs(600));
        }
    };
    let data_dir = dest.join(".icopia");
    let _lock = match lock::try_acquire(&data_dir) {
        Ok(Some(c)) => c,
        Ok(None) => return Some(Duration::from_secs(60)), // another process (e.g. "release") is working
        Err(e) => {
            emit(UiEvent::State(UiState::no_data(Phase::Error(
                e.to_string(),
            ))));
            return Some(Duration::from_secs(600));
        }
    };
    let registry = match recover::open(&dest, cfg.ensure_account_mirror().as_deref()) {
        Ok((r, rebuilt)) => {
            if let Some(r) = rebuilt {
                notice_err(cfg, emit, rebuilt_text(&r));
            }
            Mutex::new(r)
        }
        Err(e) => {
            emit(UiEvent::State(UiState::no_data(Phase::Error(
                e.to_string(),
            ))));
            return Some(Duration::from_secs(600));
        }
    };
    if force {
        let _ = registry.lock().unwrap().retry_now();
    }
    let periods = match cfg.parsed_backup_periods() {
        Ok(_) if scan_only && all_periods => None,
        Ok(p) => p,
        Err(e) => {
            logger::write(
                &data_dir,
                &format!("WARN invalid backup_periods ({e}); falling back to all"),
            );
            None
        }
    };
    let download = !scan_only && (cfg.auto_save || force);
    let account = cfg.apple_id.as_deref().unwrap_or("-");
    logger::write(
        &data_dir,
        &format!(
            "INFO round started: account={account}, dest={}, concurrency={}, force={force}, auto_check={}, auto_save={}",
            dest.display(),
            cfg.concurrency,
            cfg.auto_check,
            cfg.auto_save
        ),
    );
    let _awake = KeepAwake::activate();
    let mut source = match open_source(cfg) {
        Ok(f) => {
            logger::write(&data_dir, "INFO iCloud bridge connected");
            f
        }
        Err(e) => {
            if cancel.load(Ordering::Relaxed) {
                emit_summary(cfg, Phase::Paused, emit);
                return None;
            }
            logger::write(&data_dir, &format!("ERROR opening bridge: {e:#}"));
            emit(UiEvent::State(UiState::no_data(Phase::Error(
                e.to_string(),
            ))));
            return Some(Duration::from_secs(900));
        }
    };
    if cancel.load(Ordering::Relaxed) {
        drop(source);
        emit_summary(cfg, Phase::Paused, emit);
        return None;
    }
    // At most 4 UI updates per second and one registry query per second.
    let start = Instant::now() - Duration::from_secs(10);
    let throttle = Mutex::new((
        start,
        start,
        registry.lock().unwrap().progress().unwrap_or_default(),
        None::<Round>,
    ));
    let refreshing = std::mem::take(refresh);
    // What the last complete listing returned: expected total while re-listing.
    let expected = registry
        .lock()
        .unwrap()
        .last_listing_assets()
        .ok()
        .flatten();
    let on_progress = |a: ProgressEvent| {
        // The engine already computed the round's file count and bytes: reuse them (no second registry scan).
        if let ProgressEvent::RoundPlan { files, bytes } = a {
            let mut r = throttle.lock().unwrap();
            if let Ok(p) = registry.lock().unwrap().progress() {
                r.2 = p;
            }
            r.3 = Some(Round {
                files: files as u64,
                bytes,
                base_bytes: r.2.verified_bytes,
            });
            return;
        }
        let (phase, current, in_flight, last) = match a {
            ProgressEvent::Listing { seen } => (Phase::Listing { seen }, None, 0, false),
            ProgressEvent::Copying {
                done,
                total,
                current,
            } => (
                Phase::Copying { done, total },
                Some(current),
                0,
                done == total,
            ),
            ProgressEvent::CopyingBytes {
                done,
                total,
                current,
                in_flight_bytes,
            } => (
                Phase::Copying { done, total },
                Some(current),
                in_flight_bytes,
                false,
            ),
            // Brief, without re-listing: always show (not dropped by the rate limit).
            ProgressEvent::RefreshingLinks { n, done, total } => (
                Phase::Copying { done, total },
                Some(tf(T::AvRenovando, &[("n", &n)])),
                0,
                true,
            ),
            ProgressEvent::Matching { done, total } => (Phase::Verifying { done, total }, None, 0, done == total),
            ProgressEvent::RoundPlan { .. } => return,
        };
        let mut r = throttle.lock().unwrap();
        let now = Instant::now();
        if !last && now.duration_since(r.0) < Duration::from_millis(250) {
            return;
        }
        r.0 = now;
        if now.duration_since(r.1) >= Duration::from_secs(1) {
            r.1 = now;
            if let Ok(p) = registry.lock().unwrap().progress() {
                r.2 = p;
            }
        }
        let mut e = UiState::with_progress(phase, &r.2);
        e.detail.current = current;
        e.detail.in_flight_bytes = in_flight;
        e.detail.round = r.3.clone();
        e.detail.refreshing_links = refreshing && matches!(e.phase, Phase::Listing { .. });
        if matches!(e.phase, Phase::Listing { .. }) {
            e.detail.expected_listing = expected;
        }
        drop(r);
        emit(UiEvent::State(e));
    };
    let opt = RoundOptions {
        concurrency: cfg.concurrency,
        month: None,
    };
    let policy = RoundPolicy {
        periods: periods.clone(),
        download,
        media_filter: cfg.media_filter,
        skip_hidden: !cfg.backup_hidden,
        min_free_bytes: cfg.min_free_gb.saturating_mul(1024 * 1024 * 1024),
    };
    let mut r = engine::run_round_with(
        &dest,
        &registry,
        source.as_mut(),
        http,
        &opt,
        &policy,
        cancel,
        &on_progress,
    );
    if r.as_ref().is_ok_and(|r| r.end == RoundEnd::Complete) && !cancel.load(Ordering::Relaxed) {
        engine::sync_albums(&dest, &registry, source.as_mut(), 86_400);
    }
    drop(source);
    let local_check = if scan_only && r.as_ref().is_ok_and(|r| r.end == RoundEnd::Complete) {
        Some(audit::verify_and_repair(&dest, &registry, cancel, periods.as_ref(), cfg.ensure_account_mirror().as_deref(), &|done, total| {
            if done % 50 == 0 || done == total {
                emit(UiEvent::State(UiState::no_data(Phase::Verifying { done, total })));
            }
        }))
    } else { None };
    if local_check.is_some() && cancel.load(Ordering::Relaxed) {
        if let Ok(result) = &mut r {
            result.end = RoundEnd::Cancelled;
        }
    }
    let mut reg = registry.lock().unwrap();
    let progress = reg.progress().unwrap_or_default();
    let next_retry = reg.next_retry_in(None, periods.as_ref()).ok().flatten();
    let now_ts = engine::now();
    // Freeable space alert (at most once per 24h when threshold exceeded).
    if r.as_ref().is_ok_and(|res| res.end == RoundEnd::Complete) && cfg.free_alert_gb > 0 {
        let last_alert: i64 = reg
            .read_meta("alerta_liberar")
            .ok()
            .flatten()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        if now_ts - last_alert >= 86_400 {
            if let Ok(inv) = reg.release_inventory_for(cfg) {
                let sel =
                    crate::criteria::select(&inv, &crate::criteria::Criteria::KeepDays(30), now_ts);
                let threshold = cfg.free_alert_gb.saturating_mul(1_000_000_000);
                if sel.bytes >= threshold {
                    let _ = reg.save_meta("alerta_liberar", &now_ts.to_string());
                    notice_info(
                        cfg,
                        emit,
                        tf(
                            T::AvEspacioLiberable,
                            &[("b", &crate::tray::panel::bytes_dec(sel.bytes))],
                        ),
                    );
                }
            }
        }
    }
    // Check if scheduled integrity verification is due.
    let verify_due = !scan_only && r.as_ref().is_ok_and(|res| res.end == RoundEnd::Complete)
        && cfg.verify_interval_days > 0
        && {
            let last_v: i64 = reg
                .read_meta("ultima_verificacion")
                .ok()
                .flatten()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            now_ts - last_v >= i64::from(cfg.verify_interval_days) * 86_400
        };
    // Final state carries the scheduled time of the next round.
    let state = |phase: Phase, wait: Option<Duration>| {
        let mut e = UiState::with_progress(phase, &progress);
        e.detail.next_round = wait.map(|d| engine::now() + d.as_secs() as i64);
        UiEvent::State(e)
    };
    let last_state = std::cell::RefCell::new(None);
    let emit_last = |e: UiEvent| {
        *last_state.borrow_mut() = Some(e.clone());
        emit(e);
    };
    let out = match r {
        Err(_) if cancel.load(Ordering::Relaxed) => {
            emit_last(state(Phase::Paused, None));
            None
        }
        Err(e) => {
            logger::write(&data_dir, &format!("ERROR in round: {e:#}"));
            let _ = reg.save_meta("last_stage_summary", &format!("{}\nERROR: {e:#}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S")));
            let wait = Some(Duration::from_secs(900));
            emit_last(state(Phase::Error(e.to_string()), wait));
            wait
        }
        Ok(r) => {
            // Only if files were deferred for re-listing (not those already gone when refreshing links).
            *refresh = r.end == RoundEnd::Relist && r.deferred > 0;
            if r.verified > 0 {
                notice_info(
                    cfg,
                    emit,
                    tf(T::AvCopiados, &[("n", &miles(r.verified as u64))]),
                );
            }
            let is_new = *last_end != Some(r.end);
            *last_end = Some(r.end);
            let phase = match r.end {
                RoundEnd::Complete | RoundEnd::Relist => Phase::Idle,
                RoundEnd::Cancelled => Phase::Paused,
                RoundEnd::SessionExpired => {
                    if is_new {
                        notice_err(cfg, emit, t(T::AvSesion));
                    }
                    Phase::SessionExpired
                }
                RoundEnd::NoSpace => {
                    if is_new {
                        notice_err(cfg, emit, tf(T::AvSinEspacio, &[("d", &dest.display())]));
                    }
                    Phase::NoSpace
                }
                RoundEnd::DestMissing => Phase::DestMissing,
            };
            let retry_hint = if download { next_retry } else { None };
            let wait = if cfg.auto_check {
                scheduler::wait_after_round(&r, retry_hint, engine::now(), cfg.interval_hours)
            } else {
                None
            };
            let next_str = match wait {
                Some(d) => format!("{}s", d.as_secs()),
                None => "none".into(),
            };
            logger::write(
                &data_dir,
                &format!(
                    "INFO round finished ({:?}): listed={}, verified={}, failed={}, deferred={}, next_check={next_str}",
                    r.end, r.listed, r.verified, r.failed, r.deferred
                ),
            );
            {
                if let (Ok(valid), Ok((pending, _))) = (
                    reg.verified_parts_in(periods.as_ref()),
                    reg.pending_parts_stats(i64::MAX, None, periods.as_ref(), cfg.media_filter),
                ) {
                    let summary = tf(T::RoundStageSummary, &[
                        ("listed", &r.listed), ("valid", &valid.len()),
                        ("downloaded", &r.downloaded), ("copied", &r.verified), ("failed", &r.failed),
                        ("deferred", &r.deferred), ("pending", &pending), ("next", &next_str),
                    ]);
                    let mut saved = format!("{} · {:?}\n{summary}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), r.end);
                    if let Some(check) = &local_check {
                        match check {
                            Ok(report) => saved.push_str(&format!("\n{}", audit_report(report))),
                            Err(e) => saved.push_str(&format!("\nERROR: {e}")),
                        }
                    }
                    if !r.issues.is_empty() {
                        saved.push_str(&format!("\n{}", r.issues.join("\n")));
                    }
                    if let Some(at) = next_retry.and_then(|v| chrono::DateTime::from_timestamp(v, 0)) {
                        saved.push_str(&format!("\n{} {}", t(T::RetryFilesAt), at.with_timezone(&chrono::Local)));
                    }
                    if let Err(e) = reg.save_meta("last_stage_summary", &saved) {
                        logger::write(&data_dir, &format!("ERROR saving stage summary: {e}"));
                    }
                    if r.end == RoundEnd::Complete {
                        notice_info(cfg, emit, summary);
                    }
                }
            }
            emit_last(state(phase, wait));
            wait
        }
    };
    drop(reg);
    // Also after a failed round (no internet, expired session): it only needs the files already here.
    if !scan_only && !cancel.load(Ordering::Relaxed) && dest.is_dir() {
        second_copy(cfg, &dest, &registry, cancel, emit);
        if let Some(e) = last_state.take() {
            emit(e);
        }
    }
    drop(registry);
    drop(_lock);
    if verify_due && !cancel.load(Ordering::Relaxed) {
        verify(cfg, cancel, emit);
    }
    // Sequential multi-account sync: rotate to the next saved account if enabled.
    if cfg.sync_all_accounts && !scan_only && !cancel.load(Ordering::Relaxed) {
        let all = cfg.all_accounts();
        if all.len() > 1 {
            if let Some(cur) = cfg.apple_id.as_deref() {
                if let Some(pos) = all.iter().position(|a| a.eq_ignore_ascii_case(cur)) {
                    let next_acc = &all[(pos + 1) % all.len()];
                    let mut updated = cfg.clone();
                    updated.add_account(next_acc);
                    if updated.save().is_ok() {
                        logger::write(
                            &data_dir,
                            &format!("INFO sync-all rotating active account to {next_acc}"),
                        );
                        // If we haven't wrapped back to the first account yet, sync the next one right away.
                        if pos + 1 < all.len() {
                            return Some(Duration::from_secs(2));
                        }
                    }
                }
            }
        }
    }
    out
}

/// Catalog, registry copy, and second copy. Says something only when it fails or copied files.
fn second_copy(cfg: &Config, dest: &Path, registry: &Mutex<Registry>, cancel: &AtomicBool, emit: &(dyn Fn(UiEvent) + Sync)) {
    let before = mirror::status(&registry.lock().unwrap()).map(|s| s.end);
    let totals = registry.lock().unwrap().progress().unwrap_or_default();
    let last = std::cell::Cell::new(None::<Instant>);
    let r = mirror::finish(dest, registry, cfg, cancel, &|done, total| {
        if total > 0 && (done == total || last.get().is_none_or(|t| t.elapsed() >= Duration::from_millis(250))) {
            last.set(Some(Instant::now()));
            emit(UiEvent::State(UiState::with_progress(Phase::Mirroring { done, total }, &totals)));
        }
    });
    let Some(r) = r else { return };
    let folder = cfg.mirror.as_deref().map(|m| m.display().to_string()).unwrap_or_default();
    match r.end {
        MirrorEnd::Missing if before != Some(r.end) => notice_err(cfg, emit, tf(T::AvSegundaFalta, &[("d", &folder)])),
        MirrorEnd::NoSpace if before != Some(r.end) => notice_err(cfg, emit, tf(T::AvSinEspacio, &[("d", &folder)])),
        MirrorEnd::Complete if r.copied > 0 => notice_info(cfg, emit, tf(T::AvSegundaLista, &[("n", &miles(r.copied as u64))])),
        _ => {}
    }
}

fn mirror_now(cfg: &Config, cancel: &AtomicBool, emit: &(dyn Fn(UiEvent) + Sync)) {
    let Some(dest) = cfg.account_dest().filter(|d| d.is_dir()) else { return };
    let Ok(Some(_lock)) = lock::try_acquire(&dest.join(".icopia")) else {
        notice_info(cfg, emit, t(T::AvCopiaEnMarcha));
        return;
    };
    let _awake = KeepAwake::activate();
    if let Ok(reg) = open_registry(&dest) {
        second_copy(cfg, &dest, &Mutex::new(reg), cancel, emit);
    }
    emit_summary(cfg, Phase::Idle, emit);
}

fn rebuilt_text(r: &recover::Rebuilt) -> String {
    tf(T::AvReconstruido, &[("n", &miles(r.items as u64)), ("r", &miles(r.repaired as u64)), ("m", &miles(r.missing as u64))])
}

/// First half of "Recover backup": registry and files. The forced round that follows downloads what is missing.
fn recover_backup(cfg: &Config, cancel: &AtomicBool, emit: &(dyn Fn(UiEvent) + Sync)) {
    let Ok(Some(dest)) = cfg.ensure_account_dest() else { return };
    let data_dir = dest.join(".icopia");
    {
        let Ok(Some(_lock)) = lock::try_acquire(&data_dir) else {
            notice_info(cfg, emit, t(T::AvCopiaEnMarcha));
            return;
        };
        emit(UiEvent::State(UiState::no_data(Phase::Verifying { done: 0, total: 0 })));
        logger::write(&data_dir, "INFO backup recovery started");
        match recover::open(&dest, cfg.ensure_account_mirror().as_deref()) {
            Ok((mut reg, rebuilt)) => {
                if let Some(r) = rebuilt {
                    notice_err(cfg, emit, rebuilt_text(&r));
                }
                if let Err(e) = recover::request_adoption(&mut reg) {
                    logger::write(&data_dir, &format!("ERROR recovery: {e:#}"));
                }
            }
            Err(e) => {
                notice_err(cfg, emit, tf(T::AvNoVerificado, &[("e", &format!("{e:#}"))]));
                return;
            }
        }
    }
    verify(cfg, cancel, emit);
}

fn verify(cfg: &Config, cancel: &AtomicBool, emit: &(dyn Fn(UiEvent) + Sync)) {
    verify_scoped(cfg, cancel, emit, false);
}

fn reset_and_verify(cfg: &Config, cancel: &AtomicBool, emit: &(dyn Fn(UiEvent) + Sync)) {
    if let Some(dest) = cfg.account_dest().filter(|d| d.is_dir()) {
        let data_dir = dest.join(".icopia");
        if let Ok(Some(_lock)) = lock::try_acquire(&data_dir) {
            if let Ok(mut reg) = open_registry(&dest) {
                let _ = reg.save_meta("ultima_verificacion", "");
                let _ = reg.save_meta("last_stage_summary", "");
                logger::write(&data_dir, "INFO verification cache/history cleared; starting full revalidation");
            }
        }
    }
    verify_scoped(cfg, cancel, emit, false);
}

fn audit_report(report: &audit::AuditResult) -> String {
    let missing = report.bad.iter().filter(|(_, reason)| reason == "file does not exist").count();
    let mut text = tf(T::AuditCounts, &[("ok", &(report.checked - report.bad.len())), ("missing", &missing), ("bad", &(report.bad.len() - missing))]);
    if !report.repaired.is_empty() {
        text.push_str(&format!("\n{}", tf(T::AuditRepaired, &[("n", &report.repaired.len())])));
    }
    if !report.lost.is_empty() {
        text.push_str(&format!("\n{}", tf(T::AuditLost, &[("n", &report.lost.len())])));
    }
    for (path, reason) in &report.bad {
        text.push_str(&format!("\n{path}: {reason}"));
    }
    text
}

fn with_repairs(r: &audit::AuditResult, mut text: String) -> String {
    for (key, n) in [(T::AuditRepaired, r.repaired.len()), (T::AuditLost, r.lost.len())] {
        if n > 0 {
            text.push_str(&format!("\n{}", tf(key, &[("n", &miles(n as u64))])));
        }
    }
    text
}

fn verify_scoped(cfg: &Config, cancel: &AtomicBool, emit: &(dyn Fn(UiEvent) + Sync), selected: bool) {
    let periods = if selected {
        match cfg.parsed_backup_periods() {
            Ok(p) => p,
            Err(e) => { notice_err(cfg, emit, e.to_string()); return; }
        }
    } else { None };
    let Some(dest) = cfg.account_dest().filter(|d| d.is_dir()) else {
        return;
    };
    let data_dir = dest.join(".icopia");
    let Ok(Some(_lock)) = lock::try_acquire(&data_dir) else {
        notice_info(cfg, emit, t(T::AvCopiaEnMarcha));
        return;
    };
    let Ok(reg) = open_registry(&dest) else {
        return;
    };
    let reg = Mutex::new(reg);
    logger::write(&data_dir, "INFO full verification started");
    let mirror = cfg.ensure_account_mirror();
    let r = audit::verify_and_repair(&dest, &reg, cancel, periods.as_ref(), mirror.as_deref(), &|d, t| {
        if d % 50 == 0 || d == t {
            emit(UiEvent::State(UiState::no_data(Phase::Verifying {
                done: d,
                total: t,
            })));
        }
    });
    if let Ok(report) = &r {
        let summary = format!("{}\n{}", chrono::Local::now(), audit_report(report));
        let _ = reg.lock().unwrap().save_meta("last_stage_summary", &summary);
    }
    match r {
        Ok(_) if cancel.load(Ordering::Relaxed) => {
            logger::write(&data_dir, "INFO local verification cancelled; completion date preserved");
            emit_summary(cfg, Phase::Paused, emit);
        }
        Ok(res) if res.bad.is_empty() => {
            let _ = reg
                .lock()
                .unwrap()
                .save_meta(if selected { "ultima_verificacion_periodos" } else { "ultima_verificacion" }, &engine::now().to_string());
            logger::write(
                &data_dir,
                &format!(
                    "OK full verification complete: {} files checked, 0 corrupted",
                    res.checked
                ),
            );
            notice_info(
                cfg,
                emit,
                with_repairs(&res, tf(T::AvVerificado, &[("n", &miles(res.checked as u64))])),
            );
        }
        Ok(res) => {
            let _ = reg
                .lock()
                .unwrap()
                .save_meta(if selected { "ultima_verificacion_periodos" } else { "ultima_verificacion" }, &engine::now().to_string());
            for (path, m) in &res.bad {
                logger::write(&data_dir, &format!("CORRUPT {path}: {m}"));
            }
            logger::write(
                &data_dir,
                &format!(
                    "WARN full verification finished: {} checked, {} corrupted",
                    res.checked,
                    res.bad.len()
                ),
            );
            notice_err(
                cfg,
                emit,
                with_repairs(&res, tf(T::AvDanados, &[("n", &miles(res.bad.len() as u64))])),
            );
        }
        Err(e) => {
            logger::write(&data_dir, &format!("ERROR full verification failed: {e:#}"));
            notice_err(cfg, emit, tf(T::AvNoVerificado, &[("e", &e)]));
        }
    }
    // The full check covers both copies; what is damaged in the second one is copied again.
    if let Some(m) = mirror.filter(|_| !selected && !cancel.load(Ordering::Relaxed)) {
        let checked = mirror::verify_copy(&dest, &reg, &m, cancel, &|done, total| {
            if done % 50 == 0 || done == total {
                emit(UiEvent::State(UiState::no_data(Phase::Verifying { done, total })));
            }
        });
        match checked {
            Ok(bad) => {
                for (path, m) in &bad {
                    logger::write(&data_dir, &format!("CORRUPT in the second copy {path}: {m}"));
                }
                if !cancel.load(Ordering::Relaxed) {
                    second_copy(cfg, &dest, &reg, cancel, emit);
                }
            }
            Err(e) => logger::write(&data_dir, &format!("ERROR checking the second copy: {e:#}")),
        }
    }
    drop(reg);
    emit_summary(cfg, Phase::Idle, emit);
}

fn verify_in_folder(
    cfg: &Config,
    folder: &Path,
    cancel: &AtomicBool,
    emit: &(dyn Fn(UiEvent) + Sync),
) {
    if !folder.is_dir() {
        notice_err(
            cfg,
            emit,
            tf(
                T::AvNoVerificado,
                &[("e", &format!("folder not found: {}", folder.display()))],
            ),
        );
        return;
    }
    let Some((files_dir, db_path)) = audit::resolve_verify_target(folder, cfg) else {
        notice_err(
            cfg,
            emit,
            tf(
                T::AvNoVerificado,
                &[("e", &"no registro.db found for this account/folder")],
            ),
        );
        return;
    };
    let log_dir = cfg
        .account_dest()
        .filter(|d| d.is_dir())
        .map(|d| d.join(".icopia"))
        .unwrap_or_else(|| files_dir.join(".icopia"));
    let Ok(reg) = Registry::open_readonly(&db_path) else {
        notice_err(
            cfg,
            emit,
            tf(T::AvNoVerificado, &[("e", &"could not open registro.db")]),
        );
        return;
    };
    let reg = Mutex::new(reg);
    logger::write(
        &log_dir,
        &format!(
            "INFO custom folder verification started: dir={}, db={}",
            files_dir.display(),
            db_path.display()
        ),
    );
    let r = audit::verify_folder_readonly(&files_dir, &reg, cancel, &|d, t| {
        if d % 50 == 0 || d == t {
            emit(UiEvent::State(UiState::no_data(Phase::Verifying {
                done: d,
                total: t,
            })));
        }
    });
    match r {
        Ok(res) if res.bad.is_empty() => {
            logger::write(
                &log_dir,
                &format!(
                    "OK custom folder verification complete ({}): {} files verified, 0 issues",
                    files_dir.display(),
                    res.checked
                ),
            );
            notice_info(
                cfg,
                emit,
                tf(T::AvVerificado, &[("n", &miles(res.checked as u64))]),
            );
        }
        Ok(res) => {
            for (path, m) in &res.bad {
                logger::write(
                    &log_dir,
                    &format!("CORRUPT [{}] {path}: {m}", files_dir.display()),
                );
            }
            logger::write(
                &log_dir,
                &format!(
                    "WARN custom folder verification finished ({}): {} checked, {} damaged/missing",
                    files_dir.display(),
                    res.checked,
                    res.bad.len()
                ),
            );
            notice_err(
                cfg,
                emit,
                tf(T::AvDanados, &[("n", &miles(res.bad.len() as u64))]),
            );
        }
        Err(e) => {
            logger::write(
                &log_dir,
                &format!("ERROR custom folder verification failed: {e:#}"),
            );
            notice_err(cfg, emit, tf(T::AvNoVerificado, &[("e", &e)]));
        }
    }
    drop(reg);
    emit_summary(cfg, Phase::Idle, emit);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_wait_longer_each_time_up_to_an_hour() {
        let min: Vec<u64> = (1..=8).map(|n| retry_after(n).as_secs() / 60).collect();
        assert_eq!(min, [1, 2, 4, 8, 16, 32, 60, 60]);
        assert_eq!(retry_after(u32::MAX).as_secs(), 3600);
    }
}
