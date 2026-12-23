mod common;
use common::*;
use icopia::config::Config;
use icopia::model::{IcloudAsset, PartKind};
use icopia::source::{DeleteResult, FakeSource, IcloudSource, SourceError};
use icopia::tray::engine_thread::{self, Command};
use icopia::tray::state::{Phase, UiEvent};
use std::sync::atomic::AtomicBool;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

#[test]
fn first_round_copies_and_notifies() {
    let data = jpeg(1000);
    let s = server(vec![("/a", Behavior::Serve(data.clone()))]);
    let dest = tempfile::tempdir().unwrap();
    let cfg = Config {
        dest: Some(dest.path().to_path_buf()),
        apple_id: Some("me@x.com".into()),
        ..Config::default()
    };
    let a = asset(
        "A1",
        "IMG_0001",
        "2026-08-10T19:37:18-04:00",
        "PrimarySync",
        vec![part(PartKind::Original, &data, s.url("/a"), "JPG")],
    );

    let (tx, rx) = mpsc::channel();
    let (tx_ev, rx_ev) = mpsc::channel::<UiEvent>();
    let tx_ev = Mutex::new(tx_ev);
    let h = engine_thread::spawn(
        rx,
        Arc::new(AtomicBool::new(false)),
        Box::new(move || cfg.clone()),
        Box::new(move |_| {
            Ok(Box::new(FakeSource {
                assets: vec![a.clone()],
                ..Default::default()
            }) as Box<dyn IcloudSource>)
        }),
        Box::new(move |e| {
            let _ = tx_ev.lock().unwrap().send(e);
        }),
    );

    let deadline = Instant::now() + Duration::from_secs(20);
    let (mut notice, mut up_to_date) = (false, false);
    while Instant::now() < deadline && !(notice && up_to_date) {
        match rx_ev.recv_timeout(Duration::from_secs(1)) {
            // Text is in the system language: Spanish, English, or Portuguese.
            Ok(UiEvent::Notice { text, .. })
                if ["1 archivos", "1 new files", "1 arquivos"].iter().any(|s| text.starts_with(s)) =>
            {
                notice = true
            }
            Ok(UiEvent::State(e)) if e.phase == Phase::Idle && e.verified == 1 && e.total == 1 => {
                up_to_date = true
            }
            _ => {}
        }
    }
    assert!(
        notice && up_to_date,
        "notice={notice} up_to_date={up_to_date}"
    );
    assert!(icopia::layout::on_disk(dest.path(), r"me@x.com\2026\2026-08\IMG_0001.JPG").exists());
    tx.send(Command::Quit).unwrap();
    h.join().unwrap();
}

#[test]
fn pause_arriving_just_before_round_is_not_lost() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let data = jpeg(1000);
    let s = server(vec![("/a", Behavior::Serve(data.clone()))]);
    let dest = tempfile::tempdir().unwrap();
    let cfg = Config {
        dest: Some(dest.path().to_path_buf()),
        apple_id: Some("me@x.com".into()),
        ..Config::default()
    };
    let a = asset(
        "A1",
        "IMG_0001",
        "2026-08-10T19:37:18-04:00",
        "PrimarySync",
        vec![part(PartKind::Original, &data, s.url("/a"), "JPG")],
    );

    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    // Just like the tray does: CopyNow and immediately Pause (with `cancel` set to true).
    tx.send(Command::CopyNow).unwrap();
    cancel.store(true, Ordering::SeqCst);
    tx.send(Command::Pause).unwrap();
    let opens = Arc::new(AtomicUsize::new(0));
    let op = opens.clone();
    let (tx_ev, rx_ev) = mpsc::channel::<UiEvent>();
    let tx_ev = Mutex::new(tx_ev);
    let h = engine_thread::spawn(
        rx,
        cancel,
        Box::new(move || cfg.clone()),
        Box::new(move |_| {
            op.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(FakeSource {
                assets: vec![a.clone()],
                ..Default::default()
            }) as Box<dyn IcloudSource>)
        }),
        Box::new(move |e| {
            let _ = tx_ev.lock().unwrap().send(e);
        }),
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut paused = false;
    while Instant::now() < deadline && !paused {
        if let Ok(UiEvent::State(e)) = rx_ev.recv_timeout(Duration::from_secs(1)) {
            paused = e.phase == Phase::Paused;
        }
    }
    tx.send(Command::Quit).unwrap();
    h.join().unwrap();
    assert!(paused);
    assert_eq!(
        opens.load(Ordering::SeqCst),
        0,
        "must not start a round while paused"
    );
    assert!(!icopia::layout::on_disk(dest.path(), r"me@x.com\2026\2026-08\IMG_0001.JPG").exists());
}

/// Fake source shared across opens (like a real iCloud account: deleted items stay deleted).
struct Shared(Arc<Mutex<FakeSource>>);

#[test]
fn pause_queued_behind_verify_is_not_erased_by_verify() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let dest = tempfile::tempdir().unwrap();
    let cfg = Config {
        dest: Some(dest.path().to_path_buf()),
        apple_id: Some("me@x.com".into()),
        ..Config::default()
    };
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    // Same order as the tray: command first, then the cancel flag.
    tx.send(Command::Verify).unwrap();
    tx.send(Command::Pause).unwrap();
    cancel.store(true, Ordering::SeqCst);
    let opens = Arc::new(AtomicUsize::new(0));
    let op = opens.clone();
    let (tx_ev, rx_ev) = mpsc::channel::<UiEvent>();
    let tx_ev = Mutex::new(tx_ev);
    let h = engine_thread::spawn(
        rx,
        cancel,
        Box::new(move || cfg.clone()),
        Box::new(move |_| {
            op.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(FakeSource::default()) as Box<dyn IcloudSource>)
        }),
        Box::new(move |e| {
            let _ = tx_ev.lock().unwrap().send(e);
        }),
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    let (mut paused, mut verified_started) = (false, false);
    while Instant::now() < deadline && !paused {
        if let Ok(UiEvent::State(e)) = rx_ev.recv_timeout(Duration::from_secs(1)) {
            verified_started |= matches!(e.phase, Phase::Verifying { .. });
            paused = e.phase == Phase::Paused;
        }
    }
    tx.send(Command::Quit).unwrap();
    h.join().unwrap();
    assert!(paused, "Pause after Verify must win");
    assert!(
        !verified_started,
        "verification must not start once a pause is pending"
    );
    assert_eq!(
        opens.load(Ordering::SeqCst),
        0,
        "no round may start while paused"
    );
}

#[test]
fn round_reports_its_plan_once_with_file_count_and_bytes() {
    let (d1, d2) = (jpeg(1000), jpeg(2000));
    let (d1_len, d2_len) = (d1.len(), d2.len());
    let s = server(vec![
        ("/a", Behavior::Serve(d1.clone())),
        ("/b", Behavior::Serve(d2.clone())),
    ]);
    let dest = tempfile::tempdir().unwrap();
    let cfg = Config {
        dest: Some(dest.path().to_path_buf()),
        apple_id: Some("me@x.com".into()),
        ..Config::default()
    };
    let assets = vec![
        asset(
            "A1",
            "IMG_0001",
            "2024-08-10T19:37:18-04:00",
            "PrimarySync",
            vec![part(PartKind::Original, &d1, s.url("/a"), "JPG")],
        ),
        asset(
            "B1",
            "IMG_0002",
            "2025-03-10T19:37:18-04:00",
            "PrimarySync",
            vec![part(PartKind::Original, &d2, s.url("/b"), "JPG")],
        ),
    ];
    let (tx, rx) = mpsc::channel();
    let (tx_ev, rx_ev) = mpsc::channel::<UiEvent>();
    let tx_ev = Mutex::new(tx_ev);
    let h = engine_thread::spawn(
        rx,
        Arc::new(AtomicBool::new(false)),
        Box::new(move || cfg.clone()),
        Box::new(move |_| {
            Ok(Box::new(FakeSource {
                assets: assets.clone(),
                ..Default::default()
            }) as Box<dyn IcloudSource>)
        }),
        Box::new(move |e| {
            let _ = tx_ev.lock().unwrap().send(e);
        }),
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut round = None;
    let mut idle = false;
    while Instant::now() < deadline && !idle {
        if let Ok(UiEvent::State(e)) = rx_ev.recv_timeout(Duration::from_secs(1)) {
            if let (Some(r), None) = (&e.detail.round, &round) {
                round = Some(r.clone());
            }
            idle = e.phase == Phase::Idle && e.verified == 2;
        }
    }
    tx.send(Command::Quit).unwrap();
    h.join().unwrap();
    let r = round.expect("a state with the round plan");
    assert_eq!((r.files, r.bytes), (2, (d1_len + d2_len) as u64));
}

impl IcloudSource for Shared {
    fn list(&mut self, f: &mut dyn FnMut(IcloudAsset) -> bool) -> Result<usize, SourceError> {
        self.0.lock().unwrap().list(f)
    }
    fn refresh(
        &mut self,
        ids: &[String],
        f: &mut dyn FnMut(IcloudAsset) -> bool,
    ) -> Result<Vec<String>, SourceError> {
        self.0.lock().unwrap().refresh(ids, f)
    }
    fn delete(&mut self, ids: &[String]) -> Result<DeleteResult, SourceError> {
        self.0.lock().unwrap().delete(ids)
    }
    fn restore(&mut self, ids: &[String]) -> Result<DeleteResult, SourceError> {
        self.0.lock().unwrap().restore(ids)
    }
}

#[test]
fn release_from_tray_reviews_deletes_and_restores() {
    use icopia::criteria::Criteria;
    use icopia::release_progress::{self, ReleasePhase};
    use icopia::tray::wizard::ReleaseEvent;
    let (d1, d2) = (jpeg(1000), jpeg(2000));
    let s = server(vec![
        ("/a", Behavior::Serve(d1.clone())),
        ("/b", Behavior::Serve(d2.clone())),
    ]);
    let dest = tempfile::tempdir().unwrap();
    let cfg = Config {
        dest: Some(dest.path().to_path_buf()),
        apple_id: Some("me@x.com".into()),
        ..Config::default()
    };
    let source = Arc::new(Mutex::new(FakeSource {
        assets: vec![
            asset(
                "A1",
                "IMG_0001",
                "2024-08-10T19:37:18-04:00",
                "PrimarySync",
                vec![part(PartKind::Original, &d1, s.url("/a"), "JPG")],
            ),
            asset(
                "B1",
                "IMG_0002",
                "2025-03-10T19:37:18-04:00",
                "PrimarySync",
                vec![part(PartKind::Original, &d2, s.url("/b"), "JPG")],
            ),
        ],
        ..Default::default()
    }));
    let (tx, rx) = mpsc::channel();
    let (tx_ev, rx_ev) = mpsc::channel::<UiEvent>();
    let tx_ev = Mutex::new(tx_ev);
    let f2 = source.clone();
    let control = Arc::new(icopia::release::DeleteControl::default());
    let h = engine_thread::spawn_with(
        rx,
        Arc::new(AtomicBool::new(false)),
        control,
        Box::new(move || cfg.clone()),
        Box::new(move |_| Ok(Box::new(Shared(f2.clone())) as Box<dyn IcloudSource>)),
        Box::new(move |e| {
            let _ = tx_ev.lock().unwrap().send(e);
        }),
    );
    let wait_for = |pred: &dyn Fn(&UiEvent) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if let Ok(e) = rx_ev.recv_timeout(Duration::from_millis(200)) {
                if pred(&e) {
                    return Some(e);
                }
            }
        }
        None
    };
    // First round: everything copied.
    wait_for(&|e| matches!(e, UiEvent::State(e) if e.phase == Phase::Idle && e.verified == 2))
        .expect("round");
    // 2024 only.
    tx.send(Command::ReleaseReview(Criteria::Years(
        [2024].into_iter().collect(),
    )))
    .unwrap();
    let Some(UiEvent::Release(ReleaseEvent::Plan(plan))) =
        wait_for(&|e| matches!(e, UiEvent::Release(_)))
    else {
        panic!("no plan")
    };
    assert_eq!((plan.items, plan.bytes), (1, d1.len() as u64));
    assert!(plan.list.as_ref().is_some_and(|l| l.exists()));
    let reg = icopia::registry::Registry::open_readonly(&icopia::layout::on_disk(
        dest.path(),
        r"me@x.com\.icopia\registro.db",
    ))
    .unwrap();
    assert_eq!(
        release_progress::read(&reg).unwrap().phase,
        ReleasePhase::Confirming
    );
    tx.send(Command::ReleaseExecute).unwrap();
    let Some(UiEvent::Release(ReleaseEvent::Finished(fin))) =
        wait_for(&|e| matches!(e, UiEvent::Release(_)))
    else {
        panic!("no finished")
    };
    assert_eq!((fin.deleted, fin.failed, fin.cancelled), (1, 0, false));
    assert_eq!(source.lock().unwrap().deleted, vec!["A1"]);
    assert_eq!(
        release_progress::read(&reg).unwrap().phase,
        ReleasePhase::Finished
    );
    tx.send(Command::ReleaseRestore(fin.session.clone()))
        .unwrap();
    let Some(UiEvent::Release(r)) = wait_for(&|e| matches!(e, UiEvent::Release(_))) else {
        panic!("no restore")
    };
    assert_eq!(
        r,
        ReleaseEvent::Restored {
            restored: 1,
            failed: 0
        }
    );
    assert_eq!(source.lock().unwrap().assets.len(), 2);
    // Review and discard: nothing is deleted and no progress remains.
    tx.send(Command::ReleaseReview(Criteria::KeepDays(30)))
        .unwrap();
    assert!(
        matches!(wait_for(&|e| matches!(e, UiEvent::Release(_))), Some(UiEvent::Release(ReleaseEvent::Plan(p))) if p.items == 2)
    );
    tx.send(Command::ReleaseDiscard).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(release_progress::read(&reg), None);
    tx.send(Command::Quit).unwrap();
    h.join().unwrap();
    assert_eq!(
        source.lock().unwrap().deleted,
        vec!["A1"],
        "nothing else was deleted"
    );
}

#[test]
fn expired_plan_is_reported_and_never_deletes() {
    use icopia::criteria::Criteria;
    use icopia::release::{DeleteControl, Policy};
    use icopia::release_progress;
    use icopia::tray::wizard::ReleaseEvent;
    let d = jpeg(1000);
    let s = server(vec![("/a", Behavior::Serve(d.clone()))]);
    let dest = tempfile::tempdir().unwrap();
    let cfg = Config {
        dest: Some(dest.path().to_path_buf()),
        apple_id: Some("me@x.com".into()),
        ..Config::default()
    };
    let source = Arc::new(Mutex::new(FakeSource {
        assets: vec![asset(
            "A1",
            "IMG_0001",
            "2024-08-10T19:37:18-04:00",
            "PrimarySync",
            vec![part(PartKind::Original, &d, s.url("/a"), "JPG")],
        )],
        ..Default::default()
    }));
    let (tx, rx) = mpsc::channel();
    let (tx_ev, rx_ev) = mpsc::channel::<UiEvent>();
    let tx_ev = Mutex::new(tx_ev);
    let f2 = source.clone();
    let control = Arc::new(DeleteControl {
        policy: Policy { plan_expiry: Duration::from_millis(300), ..Policy::fast() },
        ..Default::default()
    });
    let h = engine_thread::spawn_with(
        rx,
        Arc::new(AtomicBool::new(false)),
        control,
        Box::new(move || cfg.clone()),
        Box::new(move |_| Ok(Box::new(Shared(f2.clone())) as Box<dyn IcloudSource>)),
        Box::new(move |e| {
            let _ = tx_ev.lock().unwrap().send(e);
        }),
    );
    let wait_for = |pred: &dyn Fn(&UiEvent) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if let Ok(e) = rx_ev.recv_timeout(Duration::from_millis(200)) {
                if pred(&e) {
                    return Some(e);
                }
            }
        }
        None
    };
    let release = || match wait_for(&|e| matches!(e, UiEvent::Release(_))) {
        Some(UiEvent::Release(e)) => e,
        _ => panic!("no release event"),
    };
    wait_for(&|e| matches!(e, UiEvent::State(e) if e.phase == Phase::Idle && e.verified == 1))
        .expect("round");
    tx.send(Command::ReleaseReview(Criteria::KeepDays(30))).unwrap();
    assert!(matches!(release(), ReleaseEvent::Plan(p) if p.items == 1));
    assert_eq!(release(), ReleaseEvent::PlanExpired, "expires on its own");
    // Confirming afterwards gets an answer instead of silence.
    tx.send(Command::ReleaseExecute).unwrap();
    assert_eq!(release(), ReleaseEvent::PlanExpired);
    tx.send(Command::Quit).unwrap();
    h.join().unwrap();
    assert!(source.lock().unwrap().deleted.is_empty());
    let reg = icopia::registry::Registry::open_readonly(&icopia::layout::on_disk(
        dest.path(),
        r"me@x.com\.icopia\registro.db",
    ))
    .unwrap();
    assert_eq!(release_progress::read(&reg), None);
}

#[test]
fn changing_what_may_be_deleted_after_the_review_asks_for_another_one() {
    use icopia::criteria::Criteria;
    use icopia::release::{DeleteControl, Policy};
    use icopia::release_progress;
    use icopia::tray::wizard::ReleaseEvent;
    let d = jpeg(1000);
    let s = server(vec![("/a", Behavior::Serve(d.clone()))]);
    let dest = tempfile::tempdir().unwrap();
    let cfg = Arc::new(Mutex::new(Config {
        dest: Some(dest.path().to_path_buf()),
        apple_id: Some("me@x.com".into()),
        ..Config::default()
    }));
    let source = Arc::new(Mutex::new(FakeSource {
        assets: vec![asset(
            "A1",
            "IMG_0001",
            "2024-08-10T19:37:18-04:00",
            "PrimarySync",
            vec![part(PartKind::Original, &d, s.url("/a"), "JPG")],
        )],
        ..Default::default()
    }));
    let (tx, rx) = mpsc::channel();
    let (tx_ev, rx_ev) = mpsc::channel::<UiEvent>();
    let tx_ev = Mutex::new(tx_ev);
    let f2 = source.clone();
    let control = Arc::new(DeleteControl {
        policy: Policy::fast(),
        ..Default::default()
    });
    let h = engine_thread::spawn_with(
        rx,
        Arc::new(AtomicBool::new(false)),
        control,
        {
            let cfg = cfg.clone();
            Box::new(move || cfg.lock().unwrap().clone())
        },
        Box::new(move |_| Ok(Box::new(Shared(f2.clone())) as Box<dyn IcloudSource>)),
        Box::new(move |e| {
            let _ = tx_ev.lock().unwrap().send(e);
        }),
    );
    let wait_for = |pred: &dyn Fn(&UiEvent) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if let Ok(e) = rx_ev.recv_timeout(Duration::from_millis(200)) {
                if pred(&e) {
                    return Some(e);
                }
            }
        }
        None
    };
    let release = || match wait_for(&|e| matches!(e, UiEvent::Release(_))) {
        Some(UiEvent::Release(e)) => e,
        _ => panic!("no release event"),
    };
    wait_for(&|e| matches!(e, UiEvent::State(e) if e.phase == Phase::Idle && e.verified == 1))
        .expect("round");
    tx.send(Command::ReleaseReview(Criteria::KeepDays(30))).unwrap();
    assert!(matches!(release(), ReleaseEvent::Plan(p) if p.items == 1));
    cfg.lock().unwrap().free_hidden = false;
    tx.send(Command::ReleaseExecute).unwrap();
    assert_eq!(release(), ReleaseEvent::PlanExpired);
    tx.send(Command::Quit).unwrap();
    h.join().unwrap();
    assert!(source.lock().unwrap().deleted.is_empty());
    let reg = icopia::registry::Registry::open_readonly(&icopia::layout::on_disk(
        dest.path(),
        r"me@x.com\.icopia\registro.db",
    ))
    .unwrap();
    assert_eq!(release_progress::read(&reg), None);
}

/// Choosing the folder of the second copy fills it without contacting iCloud, and "Recover" brings back
/// a lost registry, a damaged file (from the second copy), and a file that is only in iCloud.
#[test]
fn mirror_and_recover_from_the_tray() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (one, two) = (jpeg(1000), jpeg(2000));
    let s = server(vec![("/a", Behavior::Serve(one.clone())), ("/b", Behavior::Serve(two.clone()))]);
    let (dest, second) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let cfg = Arc::new(Mutex::new(Config {
        dest: Some(dest.path().to_path_buf()),
        apple_id: Some("me@x.com".into()),
        ..Config::default()
    }));
    let day = "2026-08-10T19:37:18-04:00";
    let assets = vec![
        asset("A1", "IMG_0001", day, "PrimarySync", vec![part(PartKind::Original, &one, s.url("/a"), "JPG")]),
        asset("A2", "IMG_0002", day, "PrimarySync", vec![part(PartKind::Original, &two, s.url("/b"), "JPG")]),
    ];
    let (tx, rx) = mpsc::channel();
    let (tx_ev, rx_ev) = mpsc::channel::<UiEvent>();
    let tx_ev = Mutex::new(tx_ev);
    let opens = Arc::new(AtomicUsize::new(0));
    let (opened, shared) = (opens.clone(), cfg.clone());
    let h = engine_thread::spawn(
        rx,
        Arc::new(AtomicBool::new(false)),
        Box::new(move || shared.lock().unwrap().clone()),
        Box::new(move |_| {
            opened.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(FakeSource { assets: assets.clone(), ..Default::default() }) as Box<dyn IcloudSource>)
        }),
        Box::new(move |e| {
            let _ = tx_ev.lock().unwrap().send(e);
        }),
    );
    let wait = |what: &str, done: &dyn Fn(&UiEvent) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if rx_ev.recv_timeout(Duration::from_secs(1)).is_ok_and(|e| done(&e)) {
                return;
            }
        }
        panic!("timed out: {what}");
    };
    let idle = |e: &UiEvent| matches!(e, UiEvent::State(s) if s.phase == Phase::Idle && s.verified == 2);
    wait("first round", &idle);

    let account = dest.path().join("me@x.com");
    let copy = |n: &str| icopia::layout::on_disk(second.path(), &format!(r"me@x.com\2026\2026-08\{n}.JPG"));
    let main = |n: &str| icopia::layout::on_disk(&account, &format!(r"2026\2026-08\{n}.JPG"));
    cfg.lock().unwrap().mirror = Some(second.path().to_path_buf());
    let before = opens.load(Ordering::SeqCst);
    tx.send(Command::Mirror).unwrap();
    wait("mirroring", &|e| matches!(e, UiEvent::State(s) if matches!(s.phase, Phase::Mirroring { .. })));
    wait("second copy", &idle);
    assert_eq!(std::fs::read(copy("IMG_0001")).unwrap(), one);
    assert_eq!(std::fs::read(copy("IMG_0002")).unwrap(), two);
    assert_eq!(opens.load(Ordering::SeqCst), before, "the second copy does not need iCloud");

    for f in ["registro.db", "registro.db-wal", "registro.db-shm"] {
        let _ = std::fs::remove_file(account.join(".icopia").join(f));
    }
    std::fs::write(main("IMG_0001"), b"damaged").unwrap();
    std::fs::remove_file(main("IMG_0002")).unwrap();
    std::fs::remove_file(copy("IMG_0002")).unwrap();
    tx.send(Command::Recover).unwrap();
    wait("recovery", &|e| idle(e) && main("IMG_0002").exists());
    assert_eq!(std::fs::read(main("IMG_0001")).unwrap(), one);
    assert_eq!(std::fs::read(main("IMG_0002")).unwrap(), two);
    tx.send(Command::Quit).unwrap();
    h.join().unwrap();
}

/// Engine whose source panics while `broken` is set, with everything it says.
#[allow(clippy::type_complexity)]
fn breakable_engine(
    cfg: Config,
    assets: Vec<IcloudAsset>,
    broken: &Arc<AtomicBool>,
) -> (mpsc::Sender<Command>, mpsc::Receiver<UiEvent>, std::thread::JoinHandle<()>, Arc<Mutex<FakeSource>>) {
    let (tx, rx) = mpsc::channel();
    let (tx_ev, rx_ev) = mpsc::channel::<UiEvent>();
    let tx_ev = Mutex::new(tx_ev);
    let source = Arc::new(Mutex::new(FakeSource { assets, ..Default::default() }));
    let (shared, broken) = (source.clone(), broken.clone());
    let h = engine_thread::spawn_with(
        rx,
        Arc::new(AtomicBool::new(false)),
        Arc::new(icopia::release::DeleteControl { policy: icopia::release::Policy::fast(), ..Default::default() }),
        Box::new(move || cfg.clone()),
        Box::new(move |_| {
            if broken.load(std::sync::atomic::Ordering::SeqCst) {
                panic!("made-up failure");
            }
            Ok(Box::new(Shared(shared.clone())) as Box<dyn IcloudSource>)
        }),
        Box::new(move |e| {
            let _ = tx_ev.lock().unwrap().send(e);
        }),
    );
    (tx, rx_ev, h, source)
}

fn until(rx: &mpsc::Receiver<UiEvent>, what: &str, pred: impl Fn(&UiEvent) -> bool) -> Vec<UiEvent> {
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut seen = Vec::new();
    while Instant::now() < deadline {
        if let Ok(e) = rx.recv_timeout(Duration::from_millis(200)) {
            let found = pred(&e);
            seen.push(e);
            if found {
                return seen;
            }
        }
    }
    panic!("never happened: {what}");
}

#[test]
fn engine_survives_an_unexpected_failure() {
    use std::sync::atomic::Ordering;
    let d = jpeg(1000);
    let s = server(vec![("/a", Behavior::Serve(d.clone()))]);
    let dest = tempfile::tempdir().unwrap();
    let cfg = Config { dest: Some(dest.path().into()), apple_id: Some("me@x.com".into()), ..Config::default() };
    let a = asset("A1", "IMG_0001", "2024-08-10T19:37:18-04:00", "PrimarySync", vec![part(PartKind::Original, &d, s.url("/a"), "JPG")]);
    let broken = Arc::new(AtomicBool::new(true));
    let (tx, rx, h, _) = breakable_engine(cfg, vec![a], &broken);

    let seen = until(&rx, "error on screen", |e| matches!(e, UiEvent::State(s) if matches!(s.phase, Phase::Error(_))));
    assert!(seen.iter().any(|e| matches!(e, UiEvent::Notice { .. })), "the user is told");
    let Some(UiEvent::State(state)) = seen.last() else { unreachable!() };
    assert!(state.detail.next_round.is_some(), "and it says when it tries again");
    let log = icopia::logger::latest_app_log(&icopia::layout::on_disk(dest.path(), r"me@x.com\.icopia")).expect("log");
    assert!(std::fs::read_to_string(log).unwrap().contains("made-up failure"));

    // Failing again does not repeat the notice, and once the cause is gone everything works.
    tx.send(Command::CopyNow).unwrap();
    let seen = until(&rx, "second error", |e| matches!(e, UiEvent::State(s) if matches!(s.phase, Phase::Error(_))));
    assert!(!seen.iter().any(|e| matches!(e, UiEvent::Notice { .. })));
    broken.store(false, Ordering::SeqCst);
    tx.send(Command::CopyNow).unwrap();
    until(&rx, "copied", |e| matches!(e, UiEvent::State(s) if s.phase == Phase::Idle && s.verified == 1));
    tx.send(Command::Quit).unwrap();
    h.join().unwrap();
}

#[test]
fn failure_while_reviewing_is_told_to_the_wizard_and_deletes_nothing() {
    use icopia::tray::wizard::ReleaseEvent;
    use std::sync::atomic::Ordering;
    let d = jpeg(1000);
    let s = server(vec![("/a", Behavior::Serve(d.clone()))]);
    let dest = tempfile::tempdir().unwrap();
    let cfg = Config { dest: Some(dest.path().into()), apple_id: Some("me@x.com".into()), ..Config::default() };
    let a = asset("A1", "IMG_0001", "2024-08-10T19:37:18-04:00", "PrimarySync", vec![part(PartKind::Original, &d, s.url("/a"), "JPG")]);
    let broken = Arc::new(AtomicBool::new(false));
    let (tx, rx, h, source) = breakable_engine(cfg, vec![a], &broken);
    until(&rx, "round", |e| matches!(e, UiEvent::State(s) if s.phase == Phase::Idle && s.verified == 1));
    broken.store(true, Ordering::SeqCst);
    tx.send(Command::ReleaseReview(icopia::criteria::Criteria::KeepDays(30))).unwrap();
    until(&rx, "wizard told", |e| matches!(e, UiEvent::Release(ReleaseEvent::ReviewFailed(_))));
    broken.store(false, Ordering::SeqCst);
    // A confirmation left over from before is refused.
    tx.send(Command::ReleaseExecute).unwrap();
    until(&rx, "refused", |e| matches!(e, UiEvent::Release(ReleaseEvent::PlanExpired)));
    tx.send(Command::Quit).unwrap();
    h.join().unwrap();
    assert!(source.lock().unwrap().deleted.is_empty());
}
