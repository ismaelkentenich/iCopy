//! Free up space from the tray, on the engine thread: review (list iCloud and re-verify),
//! delete in batches (with pause and cancel), and restore. Meanwhile no backup rounds run.
use crate::config::Config;
use crate::criteria::Criteria;
use crate::i18n::{miles, t, tf, T};
use crate::layout;
use crate::lock;
use crate::logger;
use crate::power::KeepAwake;
use crate::registry::{Candidate, Registry};
use crate::release::{self, DeleteControl, ReleasePlan, SecondCopy};
use crate::release_progress::{self, ReleasePhase, Tracker};
use crate::source::IcloudSource;
use crate::tray::state::UiEvent;
use crate::tray::wizard::{FinalSummary, PlanSummary, ReleaseEvent};
use crate::{engine, engine::ListingResult, engine::ProgressEvent, engine::RoundEnd};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A ready plan waiting for confirmation. Holds the bridge that listed: only it can delete those ids.
pub struct PendingPlan {
    dest: PathBuf,
    registry: Mutex<Registry>,
    source: Box<dyn IcloudSource>,
    plan: ReleasePlan,
    rules: release::Rules,
    since: Instant,
}

/// How often progress is refreshed while waiting for confirmation.
pub const HEARTBEAT: Duration = Duration::from_secs(20);

impl PendingPlan {
    pub fn expired(&self, expiry: Duration) -> bool {
        self.since.elapsed() >= expiry
    }

    /// Was reviewed under the current settings.
    pub fn follows(&self, cfg: &Config) -> bool {
        self.rules == cfg.release_rules()
    }

    pub fn heartbeat(&self) {
        release_progress::heartbeat(&self.registry);
    }

    /// Discards a plan that was not confirmed in time and tells the wizard.
    pub fn expire(self, emit: &(dyn Fn(UiEvent) + Sync)) {
        logger::write(&self.dest.join(".icopia"), "RELEASE plan no longer valid (time or settings); nothing deleted");
        self.discard();
        emit_release(emit, ReleaseEvent::PlanExpired);
    }

    pub fn discard(self) {
        let _ = self.registry.lock().unwrap().delete_meta(release_progress::KEY);
    }
}

fn emit_release(emit: &(dyn Fn(UiEvent) + Sync), e: ReleaseEvent) {
    emit(UiEvent::Release(e));
}

fn notice(emit: &(dyn Fn(UiEvent) + Sync), text: String) {
    emit(UiEvent::Notice { title: "icopia".into(), text });
}

fn open_registry(dest: &std::path::Path) -> anyhow::Result<Registry> {
    Registry::open(&dest.join(".icopia").join("registro.db"))
}

/// Lists iCloud and re-verifies what would be freed with `criteria`. Emits `Plan` or `ReviewFailed`.
pub fn review(
    cfg: &Config,
    cancel: &AtomicBool,
    open_source: &dyn Fn(&Config) -> anyhow::Result<Box<dyn IcloudSource>>,
    emit: &(dyn Fn(UiEvent) + Sync),
    criteria: &Criteria,
) -> Option<PendingPlan> {
    cancel.store(false, Ordering::SeqCst);
    let fail = |m: String| {
        emit_release(emit, ReleaseEvent::ReviewFailed(m));
        None
    };
    let dest = match cfg.ensure_account_dest() {
        Ok(Some(d)) => d,
        Ok(None) => return fail(t(T::TitElige).into()),
        Err(e) => return fail(format!("{e:#}")),
    };
    let data_dir = dest.join(".icopia");
    let Ok(Some(_lock)) = lock::try_acquire(&data_dir) else { return fail(t(T::AsOcupado).into()) };
    let registry = match open_registry(&dest) {
        Ok(r) => Mutex::new(r),
        Err(e) => return fail(format!("{e:#}")),
    };
    let _awake = KeepAwake::activate();
    let expected = registry.lock().unwrap().last_listing_assets().ok().flatten().unwrap_or(0);
    let mut tracker = Tracker::start(&registry, criteria.days());
    tracker.phase(ReleasePhase::Listing, expected, 0);
    let mut source = match open_source(cfg) {
        Ok(f) => f,
        Err(e) => {
            tracker.fail(&format!("{e:#}"));
            return fail(format!("{e:#}"));
        }
    };
    let tracker = Mutex::new(tracker);
    let on_progress = |a: ProgressEvent| {
        if let ProgressEvent::Listing { seen } = a {
            tracker.lock().unwrap().advance(seen as u64, 0);
        }
    };
    let listing = engine::list_into_registry(&registry, source.as_mut(), cancel, &on_progress);
    let mut tracker = tracker.into_inner().unwrap();
    match listing {
        Ok(ListingResult::Complete(_)) => {}
        Ok(ListingResult::Interrupted(RoundEnd::Cancelled, _)) => {
            tracker.discard();
            return fail(t(T::AsCancelar).into());
        }
        Ok(ListingResult::Interrupted(RoundEnd::SessionExpired, _)) => {
            tracker.fail(t(T::EstSesion));
            return fail(t(T::EstSesion).into());
        }
        Ok(ListingResult::Interrupted(end, _)) => {
            let m = format!("{end:?}");
            tracker.fail(&m);
            return fail(m);
        }
        Err(e) => {
            tracker.fail(&format!("{e:#}"));
            return fail(format!("{e:#}"));
        }
    }
    drop(tracker);
    // Once freed, iCloud no longer says which albums they were in.
    engine::sync_albums(&dest, &registry, source.as_mut(), 0);
    let rules = cfg.release_rules();
    if let SecondCopy::Required(m) = &rules.second {
        if !m.is_dir() {
            let m = tf(T::AvSegundaFalta, &[("d", &m.display())]);
            release_progress::mark_failed(&registry, &m);
            return fail(m);
        }
    }
    let plan = match release::prepare_with_copies(&dest, &registry, criteria, engine::now(), &rules, &|_, _| {}, cancel) {
        Ok(p) => p,
        Err(e) => return fail(format!("{e:#}")),
    };
    let list = if plan.ready.is_empty() { None } else { release::write_plan_csv(&dest, &plan).ok() };
    let date = |c: &Candidate| layout::parse_date(&c.date).ok().map(|f| f.timestamp());
    let mut by_year: std::collections::BTreeMap<i32, (u64, u64)> = Default::default();
    let (mut photos, mut photo_bytes, mut videos, mut video_bytes) = (0u64, 0u64, 0u64, 0u64);
    for c in &plan.ready {
        let cb: u64 = c.parts.iter().map(|p| p.size).sum();
        let is_vid = c
            .parts
            .iter()
            .any(|p| p.kind == crate::model::PartKind::Original && crate::criteria::is_video_ext(&p.extension));
        if is_vid {
            videos += 1;
            video_bytes += cb;
        } else {
            photos += 1;
            photo_bytes += cb;
        }
        if let Some(y) = c.date.get(..4).and_then(|s| s.parse::<i32>().ok()) {
            let e = by_year.entry(y).or_insert((0, 0));
            e.0 += 1;
            e.1 += cb;
        }
    }
    let mut top_years: Vec<(i32, u64, u64)> = by_year.into_iter().map(|(y, (n, b))| (y, n, b)).collect();
    top_years.sort_by_key(|a| std::cmp::Reverse(a.2));
    top_years.truncate(4);
    let summary = PlanSummary {
        items: plan.ready.len() as u64,
        bytes: plan.bytes,
        photos,
        photo_bytes,
        videos,
        video_bytes,
        from: plan.ready.first().and_then(date),
        to: plan.ready.last().and_then(date),
        reverified: (plan.ready.len() + plan.excluded.len()) as u64,
        excluded_reverification: plan.excluded.len() as u64,
        unverified: plan.unverified,
        non_releasable: plan.non_releasable,
        atypical: plan.atypical,
        no_second_copy: plan.no_second_copy,
        kept_hidden: plan.kept_hidden,
        second_copy: plan.second_copy,
        list,
        top_years,
    };
    logger::write(
        &data_dir,
        &format!(
            "RELEASE reviewed {criteria:?}: {} ready, {} bytes, {} excluded",
            summary.items, summary.bytes, summary.excluded_reverification
        ),
    );
    for (c, m) in &plan.excluded {
        logger::write(&data_dir, &format!("RELEASE excluded {} ({}): {m}", c.base_name, c.asset_id));
    }
    emit_release(emit, ReleaseEvent::Plan(summary));
    (!plan.ready.is_empty()).then(|| PendingPlan { dest, registry, source, plan, rules, since: Instant::now() })
}

/// Confirmation received without a plan (it had already expired): never leave the wizard waiting.
pub fn no_plan(cfg: &Config, emit: &(dyn Fn(UiEvent) + Sync)) {
    if let Some(d) = cfg.account_dest().filter(|d| d.is_dir()) {
        logger::write(&d.join(".icopia"), "RELEASE confirmed without a valid plan; nothing deleted");
    }
    emit_release(emit, ReleaseEvent::PlanExpired);
}

/// Deletes the confirmed plan. `control` allows pausing or cancelling from the UI.
pub fn execute(mut p: PendingPlan, control: &DeleteControl, emit: &(dyn Fn(UiEvent) + Sync)) {
    let data_dir = p.dest.join(".icopia");
    let Ok(Some(_lock)) = lock::try_acquire(&data_dir) else {
        p.discard();
        emit_release(emit, ReleaseEvent::Failed(t(T::AsOcupado).into()));
        return;
    };
    let _awake = KeepAwake::activate();
    match release::execute_with(&p.dest, &p.registry, p.source.as_mut(), &p.plan.ready, &|_, _| {}, control) {
        Ok(r) => {
            logger::write(
                &data_dir,
                &format!("RELEASE session {}: {} deleted, {} failed, cancelled={}", r.session, r.deleted, r.failed.len(), r.cancelled),
            );
            for (id, e) in r.errors.iter().chain(&r.failed) {
                logger::write(&data_dir, &format!("RELEASE {id}: {e}"));
            }
            save_catalog(&p.dest, &p.registry);
            if r.deleted > 0 {
                notice(emit, tf(T::AvLiberado, &[("b", &crate::tray::panel::bytes_dec(r.bytes)), ("n", &miles(r.deleted as u64))]));
            }
            emit_release(
                emit,
                ReleaseEvent::Finished(FinalSummary {
                    deleted: r.deleted as u64,
                    bytes: r.bytes,
                    failed: r.failed.len() as u64,
                    cancelled: r.cancelled,
                    session: r.session,
                    csv: Some(data_dir.join("borrados.csv")),
                }),
            );
        }
        Err(e) => {
            logger::write(&data_dir, &format!("RELEASE error: {e:#}"));
            notice(emit, tf(T::AvLiberarFallo, &[("e", &format!("{e:#}"))]));
            emit_release(emit, ReleaseEvent::Failed(format!("{e:#}")));
        }
    }
}

/// What was freed (or restored) must be in the catalog right away: it is what a recovery starts from.
fn save_catalog(dest: &std::path::Path, registry: &Mutex<Registry>) {
    if let Err(e) = crate::catalog::save(dest, &mut registry.lock().unwrap()) {
        logger::write(&dest.join(".icopia"), &format!("ERROR saving the catalog: {e:#}"));
    }
}

/// Restores items from "Recently Deleted" for a release.
pub fn restore(
    cfg: &Config,
    open_source: &dyn Fn(&Config) -> anyhow::Result<Box<dyn IcloudSource>>,
    emit: &(dyn Fn(UiEvent) + Sync),
    session: &str,
) {
    let fail = |m: String| emit_release(emit, ReleaseEvent::RestoreFailed(m));
    let dest = match cfg.ensure_account_dest() {
        Ok(Some(d)) => d,
        Ok(None) => return fail(t(T::TitElige).into()),
        Err(e) => return fail(format!("{e:#}")),
    };
    let data_dir = dest.join(".icopia");
    let Ok(Some(_lock)) = lock::try_acquire(&data_dir) else { return fail(t(T::AsOcupado).into()) };
    let registry = match open_registry(&dest) {
        Ok(r) => Mutex::new(r),
        Err(e) => return fail(format!("{e:#}")),
    };
    let mut source = match open_source(cfg) {
        Ok(f) => f,
        Err(e) => return fail(format!("{e:#}")),
    };
    match release::restore_session(&dest, &registry, source.as_mut(), session) {
        Ok(r) => {
            logger::write(
                &data_dir,
                &format!("RESTORE session {session}: {} restored, {} failed", r.restored.len(), r.failed.len()),
            );
            save_catalog(&dest, &registry);
            notice(emit, tf(T::AvRestaurados, &[("n", &miles(r.restored.len() as u64))]));
            emit_release(
                emit,
                ReleaseEvent::Restored { restored: r.restored.len() as u64, failed: r.failed.len() as u64 },
            );
        }
        Err(e) => fail(format!("{e:#}")),
    }
}
