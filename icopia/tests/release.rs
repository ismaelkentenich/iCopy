mod common;
use common::*;
use icopia::download;
use icopia::engine::{self, ProgressEvent, RoundOptions};
use icopia::model::PartKind;
use icopia::registry::Registry;
use icopia::release;
use icopia::source::FakeSource;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

struct Scenario {
    _s: Server,
    dir: tempfile::TempDir,
    reg: Mutex<Registry>,
    source: FakeSource,
}

/// V1 and V2 old and personal; C1 old from Shared Library; P1 old that failed to copy (403);
/// N1 from yesterday.
fn scenario() -> Scenario {
    let (v1, v2, c1, n1) = (jpeg(100), jpeg(200), jpeg(300), jpeg(400));
    let s = server(vec![
        ("/v1", Behavior::Serve(v1.clone())),
        ("/v2", Behavior::Serve(v2.clone())),
        ("/c1", Behavior::Serve(c1.clone())),
        ("/p1", Behavior::Status(403)),
        ("/n1", Behavior::Serve(n1.clone())),
    ]);
    let yesterday = (chrono::Local::now() - chrono::Duration::days(1)).fixed_offset().to_rfc3339();
    let source = FakeSource {
        assets: vec![
            asset("V1", "IMG_V1", "2025-01-10T10:00:00-05:00", "PrimarySync", vec![part(PartKind::Original, &v1, s.url("/v1"), "JPG")]),
            asset("V2", "IMG_V2", "2025-01-11T10:00:00-05:00", "PrimarySync", vec![part(PartKind::Original, &v2, s.url("/v2"), "JPG")]),
            asset("C1", "IMG_C1", "2025-01-12T10:00:00-05:00", "SharedSync-AB", vec![part(PartKind::Original, &c1, s.url("/c1"), "JPG")]),
            asset("P1", "IMG_P1", "2025-03-01T10:00:00-05:00", "PrimarySync", vec![part(PartKind::Original, &jpeg(10), s.url("/p1"), "JPG")]),
            asset("N1", "IMG_N1", &yesterday, "PrimarySync", vec![part(PartKind::Original, &n1, s.url("/n1"), "JPG")]),
        ],
        ..Default::default()
    };
    let mut e = Scenario { _s: s, dir: tempfile::tempdir().unwrap(), reg: Mutex::new(Registry::in_memory().unwrap()), source };
    let op = RoundOptions { concurrency: 1, month: None };
    engine::run_round(e.dir.path(), &e.reg, &mut e.source, &download::client(), &op, &AtomicBool::new(false), &|_: ProgressEvent| {}).unwrap();
    e
}

#[test]
fn batch_without_confirmation_records_no_deletions() {
    let mut e = scenario();
    let plan = release::prepare(e.dir.path(), &e.reg, 30, engine::now(), &|_, _| {}).unwrap();
    e.source.session_expired = true;
    let error = release::execute(e.dir.path(), &e.reg, &mut e.source, &plan.ready, &|_, _| {}).unwrap_err();
    assert!(error.to_string().contains("No confirmation"));
    assert_eq!(e.reg.lock().unwrap().summary().unwrap().deleted_icloud, 0);
}

#[test]
fn prepares_only_safe_items_and_deletes() {
    let mut e = scenario();
    // V2 is altered on disk after verification
    let path_v2 = icopia::layout::on_disk(e.dir.path(), r"2025\2025-01\IMG_V2.JPG");
    let mut v2 = std::fs::read(&path_v2).unwrap();
    v2[15] ^= 0xFF;
    std::fs::write(&path_v2, v2).unwrap();

    let plan = release::prepare(e.dir.path(), &e.reg, 30, engine::now(), &|_, _| {}).unwrap();
    assert_eq!(plan.ready.iter().map(|c| c.asset_id.as_str()).collect::<Vec<_>>(), vec!["V1"]);
    assert_eq!(plan.excluded.iter().map(|(c, _)| c.asset_id.as_str()).collect::<Vec<_>>(), vec!["V2"]);
    assert_eq!(plan.unverified, 1); // P1
    assert_eq!(plan.bytes, 114);

    let r = release::execute(e.dir.path(), &e.reg, &mut e.source, &plan.ready, &|_, _| {}).unwrap();
    assert_eq!(r.deleted, 1);
    assert_eq!(e.source.deleted, vec!["V1"]);
    let csv = std::fs::read_to_string(icopia::layout::on_disk(e.dir.path(), r".icopia\borrados.csv")).unwrap();
    assert!(csv.starts_with("deleted_at,asset_id,name,capture_date,files"));
    assert!(csv.contains("\"V1\""));
    assert!(icopia::layout::on_disk(e.dir.path(), r"2025\2025-01\IMG_V1.JPG").exists(), "never deleted from PC");

    let again = release::prepare(e.dir.path(), &e.reg, 30, engine::now(), &|_, _| {}).unwrap();
    assert!(again.ready.is_empty());
}

#[test]
fn copies_live_in_real_folders_and_reverify_there() {
    // On macOS, a registry path with `\` joined verbatim would create a file with backslashes
    // in its name. Copies must be in real folders (OS separator) and pre-delete reverification
    // must find them there.
    let e = scenario();
    let folder = e.dir.path().join("2025").join("2025-01");
    assert!(folder.join("IMG_V1.JPG").is_file());
    assert!(folder.join("IMG_V2.JPG").is_file());
    let plan = release::prepare(e.dir.path(), &e.reg, 30, engine::now(), &|_, _| {}).unwrap();
    assert_eq!(plan.ready.iter().map(|c| c.asset_id.as_str()).collect::<Vec<_>>(), vec!["V1", "V2"]);
    assert!(plan.excluded.is_empty(), "{:?}", plan.excluded.iter().map(|(_, m)| m).collect::<Vec<_>>());
}

#[test]
fn rejected_items_are_not_marked_deleted() {
    let mut e = scenario();
    e.source.reject = vec!["V1".into()];
    let plan = release::prepare(e.dir.path(), &e.reg, 30, engine::now(), &|_, _| {}).unwrap();
    // Here V2 is untouched: ready = [V1, V2]; V1 is rejected by iCloud (after retries) and V2 is deleted.
    let r = release::execute_with(e.dir.path(), &e.reg, &mut e.source, &plan.ready, &|_, _| {}, &fast()).unwrap();
    assert_eq!((r.deleted, r.failed.len()), (1, 1));
    let again = release::prepare(e.dir.path(), &e.reg, 30, engine::now(), &|_, _| {}).unwrap();
    assert!(again.ready.iter().any(|c| c.asset_id == "V1"));
}

#[test]
fn cannot_release_without_listing() {
    let d = tempfile::tempdir().unwrap();
    let reg = Mutex::new(Registry::in_memory().unwrap());
    assert!(release::prepare(d.path(), &reg, 30, engine::now(), &|_, _| {}).is_err());
}

#[test]
fn assets_with_uncopyable_data_are_never_proposed() {
    let v1 = jpeg(100);
    let s = server(vec![("/v1", Behavior::Serve(v1.clone()))]);
    let mut a = asset("V1", "IMG_V1", "2025-01-10T10:00:00-05:00", "PrimarySync", vec![part(PartKind::Original, &v1, s.url("/v1"), "JPG")]);
    a.releasable = false;
    let mut source = FakeSource { assets: vec![a], ..Default::default() };
    let d = tempfile::tempdir().unwrap();
    let reg = Mutex::new(Registry::in_memory().unwrap());
    let op = RoundOptions { concurrency: 1, month: None };
    let r = engine::run_round(d.path(), &reg, &mut source, &download::client(), &op, &AtomicBool::new(false), &|_: ProgressEvent| {}).unwrap();
    assert_eq!(r.verified, 1, "still copied");
    let plan = release::prepare(d.path(), &reg, 30, engine::now(), &|_, _| {}).unwrap();
    assert!(plan.ready.is_empty());
    assert_eq!((plan.unverified, plan.non_releasable), (0, 1));
}

#[test]
fn atypical_confirmed_by_double_download_are_releasable() {
    let (v1, a1) = (jpeg(100), atypical_jpeg(200));
    let s = server(vec![("/v1", Behavior::Serve(v1.clone())), ("/a1", Behavior::Serve(a1.clone()))]);
    let mut source = FakeSource {
        assets: vec![
            asset("V1", "IMG_V1", "2025-01-10T10:00:00-05:00", "PrimarySync", vec![part(PartKind::Original, &v1, s.url("/v1"), "JPG")]),
            asset("A1", "IMG_A1", "2025-01-11T10:00:00-05:00", "PrimarySync", vec![part(PartKind::Original, &a1, s.url("/a1"), "JPG")]),
        ],
        ..Default::default()
    };
    let d = tempfile::tempdir().unwrap();
    let reg = Mutex::new(Registry::in_memory().unwrap());
    let op = RoundOptions { concurrency: 1, month: None };
    let r = engine::run_round(d.path(), &reg, &mut source, &download::client(), &op, &AtomicBool::new(false), &|_: ProgressEvent| {}).unwrap();
    assert_eq!(r.verified, 2);
    let plan = release::prepare(d.path(), &reg, 30, engine::now(), &|_, _| {}).unwrap();
    assert_eq!(plan.ready.iter().map(|c| c.asset_id.as_str()).collect::<Vec<_>>(), vec!["V1", "A1"]);
    assert!(plan.excluded.is_empty(), "{:?}", plan.excluded);
    assert_eq!(plan.atypical, 1);
}

#[test]
fn csv_write_failure_does_not_stop_deletion_or_lose_records() {
    let mut e = scenario();
    // CSV cannot be written (a folder is in its place).
    std::fs::create_dir_all(icopia::layout::on_disk(e.dir.path(), r".icopia\borrados.csv")).unwrap();
    let plan = release::prepare(e.dir.path(), &e.reg, 30, engine::now(), &|_, _| {}).unwrap();
    assert_eq!(plan.ready.len(), 2);
    let r = release::execute(e.dir.path(), &e.reg, &mut e.source, &plan.ready, &|_, _| {}).unwrap();
    assert_eq!(r.deleted, 2);
    assert_eq!(r.errors.iter().filter(|(id, _)| !id.is_empty()).count(), 2, "{:?}", r.errors);
    let again = release::prepare(e.dir.path(), &e.reg, 30, engine::now(), &|_, _| {}).unwrap();
    assert!(again.ready.is_empty(), "deleted items are recorded in the registry");
}

#[test]
fn progress_is_recorded_in_registry_by_phase() {
    use icopia::release_progress::{self, ReleasePhase};
    let mut e = scenario();
    let phases = std::cell::RefCell::new(Vec::new());
    let current_phase = |reg: &Mutex<Registry>| release_progress::read(&reg.lock().unwrap()).map(|p| p.phase);
    let plan = release::prepare(e.dir.path(), &e.reg, 30, engine::now(), &|_, _| phases.borrow_mut().push(current_phase(&e.reg))).unwrap();
    let p = release_progress::read(&e.reg.lock().unwrap()).unwrap();
    assert_eq!((p.phase, p.total, p.bytes_total, p.days), (ReleasePhase::Confirming, 2, plan.bytes, 30));
    let reg = &e.reg;
    let r = release::execute(e.dir.path(), reg, &mut e.source, &plan.ready, &|_, _| phases.borrow_mut().push(current_phase(reg))).unwrap();
    assert_eq!(r.deleted, 2);
    let phases = phases.into_inner();
    assert!(phases.contains(&Some(ReleasePhase::Reverifying)), "{phases:?}");
    assert!(phases.contains(&Some(ReleasePhase::Deleting)), "{phases:?}");
    let p = release_progress::read(&e.reg.lock().unwrap()).unwrap();
    assert_eq!((p.phase, p.done, p.total, p.deleted, p.failed, p.bytes_done), (ReleasePhase::Finished, 2, 2, 2, 0, plan.bytes));
    assert!(p.started_unix <= p.updated_unix);
    // A new release with nothing to delete leaves nothing to display.
    let again = release::prepare(e.dir.path(), &e.reg, 30, engine::now(), &|_, _| {}).unwrap();
    assert!(again.ready.is_empty());
    assert_eq!(release_progress::read(&e.reg.lock().unwrap()), None);
}

#[test]
fn icloud_error_marks_progress_as_failed() {
    use icopia::release_progress::{self, ReleasePhase};
    let mut e = scenario();
    let plan = release::prepare(e.dir.path(), &e.reg, 30, engine::now(), &|_, _| {}).unwrap();
    e.source.session_expired = true;
    assert!(release::execute(e.dir.path(), &e.reg, &mut e.source, &plan.ready, &|_, _| {}).is_err());
    let p = release_progress::read(&e.reg.lock().unwrap()).unwrap();
    assert_eq!((p.phase, p.deleted), (ReleasePhase::Failed, 0));
    assert!(p.error.unwrap().contains("No confirmation for the current iCloud batch"));
}

#[test]
fn by_years_and_restore_session() {
    use icopia::criteria::Criteria;
    let mut e = scenario();
    // V1 and V2 are from 2025; asking only for 2024 proposes nothing.
    let c = Criteria::Years([2024].into_iter().collect());
    assert!(release::prepare_criteria(e.dir.path(), &e.reg, &c, engine::now(), &|_, _| {}).unwrap().ready.is_empty());
    let c = Criteria::Years([2025].into_iter().collect());
    let plan = release::prepare_criteria(e.dir.path(), &e.reg, &c, engine::now(), &|_, _| {}).unwrap();
    assert_eq!(plan.ready.len(), 2);
    let list_csv = release::write_plan_csv(e.dir.path(), &plan).unwrap();
    assert_eq!(std::fs::read_to_string(list_csv).unwrap().lines().count(), 3);
    // borrados.csv from an older version: the session column is added.
    std::fs::write(icopia::layout::on_disk(e.dir.path(), r".icopia\borrados.csv"), "fecha_borrado,asset_id,nombre,fecha_captura,archivos\n\"x\",\"OLD\",\"n\",\"f\",\"a\"\n").unwrap();
    let r = release::execute(e.dir.path(), &e.reg, &mut e.source, &plan.ready, &|_, _| {}).unwrap();
    assert_eq!((r.deleted, r.bytes), (2, plan.bytes));
    let csv = std::fs::read_to_string(icopia::layout::on_disk(e.dir.path(), r".icopia\borrados.csv")).unwrap();
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(lines[0], "fecha_borrado,asset_id,nombre,fecha_captura,archivos,session");
    assert!(lines[1].contains("OLD"), "old rows are preserved");
    assert!(lines[2].ends_with(&format!("\"{}\"", r.session)), "{}", lines[2]);
    assert_eq!(e.reg.lock().unwrap().last_delete_session().unwrap(), Some(r.session.clone()));
    // Restore the release: items return to iCloud and registry; they can be released again.
    let rr = release::restore_session(e.dir.path(), &e.reg, &mut e.source, &r.session).unwrap();
    assert_eq!(rr.restored.len(), 2);
    assert!(rr.failed.is_empty());
    assert!(e.source.trash.is_empty());
    assert!(e.reg.lock().unwrap().session_ids(&r.session).unwrap().is_empty());
    assert!(std::fs::read_to_string(icopia::layout::on_disk(e.dir.path(), r".icopia\restaurados.csv")).unwrap().contains("\"V1\""));
    assert_eq!(release::prepare_criteria(e.dir.path(), &e.reg, &c, engine::now(), &|_, _| {}).unwrap().ready.len(), 2);
    // Restoring something not in "Recently Deleted" fails without touching anything.
    let rr = release::restore(e.dir.path(), &e.reg, &mut e.source, &["V1".into()]).unwrap();
    assert_eq!(rr.failed.len(), 1);
}

#[test]
fn cancel_and_pause_between_batches() {
    use icopia::release::DeleteControl;
    use icopia::release_progress::{self, ReleasePhase};
    use std::sync::atomic::Ordering;
    let mut e = scenario();
    let plan = release::prepare(e.dir.path(), &e.reg, 30, engine::now(), &|_, _| {}).unwrap();
    let control = DeleteControl::default();
    control.cancel.store(true, Ordering::SeqCst);
    let r = release::execute_with(e.dir.path(), &e.reg, &mut e.source, &plan.ready, &|_, _| {}, &control).unwrap();
    assert!(r.cancelled);
    assert_eq!(r.deleted, 0, "cancelled before the first batch");
    let p = release_progress::read(&e.reg.lock().unwrap()).unwrap();
    assert_eq!((p.phase, p.cancelled), (ReleasePhase::Finished, true));
    // Paused: waits; on resume, deletes everything.
    let control = std::sync::Arc::new(DeleteControl::default());
    control.pause.store(true, Ordering::SeqCst);
    let c2 = control.clone();
    let resume = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(400));
        c2.pause.store(false, Ordering::SeqCst);
    });
    let start = std::time::Instant::now();
    let r = release::execute_with(e.dir.path(), &e.reg, &mut e.source, &plan.ready, &|_, _| {}, &control).unwrap();
    resume.join().unwrap();
    assert!(start.elapsed() >= std::time::Duration::from_millis(350));
    assert_eq!((r.deleted, r.cancelled), (2, false));
}

fn fast() -> release::DeleteControl {
    release::DeleteControl { policy: release::Policy::fast(), ..Default::default() }
}

/// Many old already-copied assets (no server: marked verified in registry and on disk).
fn many(n: usize) -> (tempfile::TempDir, Mutex<Registry>, FakeSource, Vec<icopia::registry::Candidate>) {
    let dir = tempfile::tempdir().unwrap();
    let data = jpeg(64);
    let s = server(vec![("/x", Behavior::Serve(data.clone()))]);
    let assets: Vec<_> = (0..n)
        .map(|i| asset(&format!("A{i:03}"), &format!("IMG_{i:03}"), "2024-01-10T10:00:00-05:00", "PrimarySync", vec![part(PartKind::Original, &data, s.url("/x"), "JPG")]))
        .collect();
    let mut source = FakeSource { assets, can_refresh: true, ..Default::default() };
    let reg = Mutex::new(Registry::in_memory().unwrap());
    let op = RoundOptions { concurrency: 4, month: None };
    engine::run_round(dir.path(), &reg, &mut source, &download::client(), &op, &AtomicBool::new(false), &|_: ProgressEvent| {}).unwrap();
    let plan = release::prepare(dir.path(), &reg, 30, engine::now(), &|_, _| {}).unwrap();
    assert_eq!(plan.ready.len(), n);
    (dir, reg, source, plan.ready)
}

#[test]
fn if_apple_asks_to_wait_it_waits_and_retries_the_same_batch() {
    use icopia::release_progress;
    let n = 2 * release::BATCH_SIZE + 20; // 3 batches
    let (dir, reg, mut source, ready) = many(n);
    // Throttle the 2nd and 3rd calls (the second batch, twice in a row).
    source.throttle_calls = vec![1, 2];
    let r = release::execute_with(dir.path(), &reg, &mut source, &ready, &|_, _| {}, &fast()).unwrap();
    assert_eq!((r.deleted, r.failed.len()), (n, 0), "nothing fails due to throttling: {:?}", r.failed);
    assert_eq!(source.delete_calls, 5, "3 batches + 2 retries of the second");
    let p = release_progress::read(&reg.lock().unwrap()).unwrap();
    assert_eq!((p.deleted, p.wait_until), (n as u64, None));
}

#[test]
fn if_apple_never_allows_it_stops_without_marking_items_failed_for_their_own_fault() {
    let batch = release::BATCH_SIZE;
    let n = batch + batch / 2 + 20;
    let (dir, reg, mut source, ready) = many(n);
    source.throttle_calls = (1..100).collect();
    let r = release::execute_with(dir.path(), &reg, &mut source, &ready, &|_, _| {}, &fast()).unwrap();
    assert_eq!(r.deleted, batch);
    assert_eq!(r.failed.len(), n - batch);
    assert!(r.failed.iter().all(|(_, m)| m == release::APPLE_LIMIT));
    assert_eq!(source.delete_calls, 1 + 1 + release::Policy::fast().max_waits, "gives up after allowed consecutive throttles");
    // Undeleted items remain proposed for the next run.
    assert_eq!(release::prepare(dir.path(), &reg, 30, engine::now(), &|_, _| {}).unwrap().ready.len(), n - batch);
}

#[test]
fn try_again_later_retries_at_the_end_with_fresh_data() {
    let (dir, reg, mut source, ready) = many(60);
    source.busy_once = vec!["A003".into(), "A055".into()];
    let r = release::execute_with(dir.path(), &reg, &mut source, &ready, &|_, _| {}, &fast()).unwrap();
    assert_eq!((r.deleted, r.failed.len()), (60, 0));
    assert_eq!(source.refreshes, vec![vec!["A003".to_string(), "A055".to_string()]], "fresh data requested before retrying");
    assert_eq!(&source.deleted[58..], ["A003", "A055"]);
}
