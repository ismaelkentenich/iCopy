mod common;
use common::*;
use icopia::audit;
use icopia::download;
use icopia::engine::{self, ProgressEvent, RoundOptions};
use icopia::model::PartKind;
use icopia::registry::Registry;
use icopia::source::FakeSource;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

#[test]
fn detects_damaged_and_missing_files_and_reschedules_them() {
    let (a, b, c) = (jpeg(300), jpeg(400), jpeg(500));
    let s = server(vec![("/a", Behavior::Serve(a.clone())), ("/b", Behavior::Serve(b.clone())), ("/c", Behavior::Serve(c.clone()))]);
    let d8 = "2026-08-10T19:37:18-04:00";
    let mut f = FakeSource {
        assets: vec![
            asset("A1", "IMG_A", d8, "PrimarySync", vec![part(PartKind::Original, &a, s.url("/a"), "JPG")]),
            asset("A2", "IMG_B", d8, "PrimarySync", vec![part(PartKind::Original, &b, s.url("/b"), "JPG")]),
            asset("A3", "IMG_C", d8, "PrimarySync", vec![part(PartKind::Original, &c, s.url("/c"), "JPG")]),
        ],
        ..Default::default()
    };
    let d = tempfile::tempdir().unwrap();
    let reg = Mutex::new(Registry::in_memory().unwrap());
    let op = RoundOptions { concurrency: 2, month: None };
    engine::run_round(d.path(), &reg, &mut f, &download::client(), &op, &AtomicBool::new(false), &|_: ProgressEvent| {}).unwrap();
    let folder = icopia::layout::on_disk(d.path(), r"2026\2026-08");
    let mut damaged = b.clone();
    damaged[10] ^= 0xFF; // same size, different content
    std::fs::write(folder.join("IMG_B.JPG"), damaged).unwrap();
    std::fs::remove_file(folder.join("IMG_C.JPG")).unwrap();

    let r = audit::verify_all(d.path(), &reg, &AtomicBool::new(false), &|_, _| {}).unwrap();
    assert_eq!(r.checked, 3);
    let mut bad: Vec<&str> = r.bad.iter().map(|(path, _)| path.as_str()).collect();
    bad.sort();
    assert_eq!(bad, vec![r"2026\2026-08\IMG_B.JPG", r"2026\2026-08\IMG_C.JPG"]);
    assert_eq!(reg.lock().unwrap().summary().unwrap().verified, 1);
    assert_eq!(reg.lock().unwrap().pending_parts(engine::now(), None).unwrap().len(), 2);
}

#[test]
fn confirmed_atypical_is_reverified_by_sha_without_structure() {
    let j = atypical_jpeg(400);
    let s = server(vec![("/j", Behavior::Serve(j.clone()))]);
    let d8 = "2026-08-10T19:37:18-04:00";
    let mut f = FakeSource { assets: vec![asset("A1", "IMG_A", d8, "PrimarySync", vec![part(PartKind::Original, &j, s.url("/j"), "JPG")])], ..Default::default() };
    let d = tempfile::tempdir().unwrap();
    let reg = Mutex::new(Registry::in_memory().unwrap());
    let op = RoundOptions { concurrency: 1, month: None };
    engine::run_round(d.path(), &reg, &mut f, &download::client(), &op, &AtomicBool::new(false), &|_: ProgressEvent| {}).unwrap();
    assert_eq!(reg.lock().unwrap().summary().unwrap().atypical_structure, 1);

    let r = audit::verify_all(d.path(), &reg, &AtomicBool::new(false), &|_, _| {}).unwrap();
    assert_eq!((r.checked, r.bad.len()), (1, 0), "{:?}", r.bad);

    let path = icopia::layout::on_disk(d.path(), r"2026\2026-08\IMG_A.JPG");
    let mut damaged = j.clone();
    damaged[100] ^= 0x01;
    std::fs::write(&path, &damaged).unwrap();
    let r = audit::verify_all(d.path(), &reg, &AtomicBool::new(false), &|_, _| {}).unwrap();
    assert_eq!(r.bad.len(), 1);
    assert!(r.bad[0].1.contains("SHA-256"), "{:?}", r.bad);
}

#[test]
fn damaged_file_is_redownloaded_and_not_readopted() {
    let b = jpeg(400);
    let s = server(vec![("/b", Behavior::Serve(b.clone()))]);
    let d8 = "2026-08-10T19:37:18-04:00";
    let mut f = FakeSource { assets: vec![asset("A2", "IMG_B", d8, "PrimarySync", vec![part(PartKind::Original, &b, s.url("/b"), "JPG")])], ..Default::default() };
    let d = tempfile::tempdir().unwrap();
    let reg = Mutex::new(Registry::in_memory().unwrap());
    let op = RoundOptions { concurrency: 1, month: None };
    engine::run_round(d.path(), &reg, &mut f, &download::client(), &op, &AtomicBool::new(false), &|_: ProgressEvent| {}).unwrap();
    assert_eq!(s.total_requests(), 1);
    let path = icopia::layout::on_disk(d.path(), r"2026\2026-08\IMG_B.JPG");
    let mut damaged = b.clone();
    damaged[10] ^= 0xFF; // same size, intact structure
    std::fs::write(&path, &damaged).unwrap();

    let r = audit::verify_all(d.path(), &reg, &AtomicBool::new(false), &|_, _| {}).unwrap();
    assert_eq!(r.bad.len(), 1);
    let quarantined: Vec<_> = std::fs::read_dir(icopia::layout::on_disk(d.path(), r".icopia\danados")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    assert_eq!(quarantined.len(), 1);
    assert!(quarantined[0].ends_with("_IMG_B.JPG"), "{quarantined:?}");

    let r2 = engine::run_round(d.path(), &reg, &mut f, &download::client(), &op, &AtomicBool::new(false), &|_: ProgressEvent| {}).unwrap();
    assert_eq!(r2.verified, 1);
    assert_eq!(s.total_requests(), 2, "must be re-downloaded from server");
    assert_eq!(std::fs::read(&path).unwrap(), b);
}

#[test]
fn unquarantined_damaged_file_is_not_readopted_either() {
    // Even if the damaged file stays in place (e.g. could not be quarantined), it is not accepted.
    let b = jpeg(400);
    let s = server(vec![("/b", Behavior::Serve(b.clone()))]);
    let d8 = "2026-08-10T19:37:18-04:00";
    let mut f = FakeSource { assets: vec![asset("A2", "IMG_B", d8, "PrimarySync", vec![part(PartKind::Original, &b, s.url("/b"), "JPG")])], ..Default::default() };
    let d = tempfile::tempdir().unwrap();
    let reg = Mutex::new(Registry::in_memory().unwrap());
    let op = RoundOptions { concurrency: 1, month: None };
    engine::run_round(d.path(), &reg, &mut f, &download::client(), &op, &AtomicBool::new(false), &|_: ProgressEvent| {}).unwrap();
    let path = icopia::layout::on_disk(d.path(), r"2026\2026-08\IMG_B.JPG");
    let mut damaged = b.clone();
    damaged[10] ^= 0xFF;
    std::fs::write(&path, &damaged).unwrap();
    reg.lock().unwrap().mark_for_redownload("A2", PartKind::Original, "test").unwrap();
    engine::run_round(d.path(), &reg, &mut f, &download::client(), &op, &AtomicBool::new(false), &|_: ProgressEvent| {}).unwrap();
    assert_eq!(s.total_requests(), 2);
    assert_eq!(std::fs::read(&path).unwrap(), b);
}
