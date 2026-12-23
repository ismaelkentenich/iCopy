mod common;
use common::*;
use icopia::download;
use icopia::engine::{self, ProgressEvent, RoundEnd, RoundOptions, RoundResult};
use icopia::model::PartKind;
use icopia::registry::Registry;
use icopia::source::FakeSource;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

const AUG: &str = "2026-08-10T19:37:18-04:00";
const SEP: &str = "2026-09-02T10:00:00-04:00";

fn round_with(dest: &Path, reg: &Mutex<Registry>, f: &mut FakeSource, conc: usize, month: Option<&str>) -> RoundResult {
    let op = RoundOptions { concurrency: conc, month: month.map(String::from) };
    engine::run_round(dest, reg, f, &download::client(), &op, &AtomicBool::new(false), &|_: ProgressEvent| {}).unwrap()
}

fn round(dest: &Path, reg: &Mutex<Registry>, f: &mut FakeSource) -> RoundResult {
    round_with(dest, reg, f, 2, None)
}

fn new_registry() -> Mutex<Registry> {
    Mutex::new(Registry::in_memory().unwrap())
}

#[test]
fn copies_live_photo_and_jpg_into_monthly_folders() {
    let (h, m, j) = (heic(5000), mov(3000), jpeg(2000));
    let s = server(vec![("/h", Behavior::Serve(h.clone())), ("/m", Behavior::Serve(m.clone())), ("/j", Behavior::Serve(j.clone()))]);
    let mut f = FakeSource {
        assets: vec![
            asset("A1", "IMG_0001", AUG, "PrimarySync", vec![part(PartKind::Original, &h, s.url("/h"), "HEIC"), part(PartKind::Live, &m, s.url("/m"), "MOV")]),
            asset("A2", "IMG_0002", SEP, "PrimarySync", vec![part(PartKind::Original, &j, s.url("/j"), "JPG")]),
        ],
        ..Default::default()
    };
    let d = tempfile::tempdir().unwrap();
    let reg = new_registry();
    let r = round(d.path(), &reg, &mut f);
    assert_eq!((r.end, r.verified, r.failed), (RoundEnd::Complete, 3, 0));
    let aug = d.path().join("2026").join("2026-08");
    assert_eq!(std::fs::read(aug.join("IMG_0001.HEIC")).unwrap(), h);
    assert_eq!(std::fs::read(aug.join("IMG_0001.MOV")).unwrap(), m);
    assert_eq!(std::fs::read(d.path().join("2026").join("2026-09").join("IMG_0002.JPG")).unwrap(), j);
    assert!(!aug.join("IMG_0001.HEIC.part").exists());
    let r2 = round(d.path(), &reg, &mut f);
    assert_eq!(r2.verified, 0);
    assert_eq!(s.total_requests(), 3);
}

#[test]
fn hidden_photos_are_not_requested_when_they_are_left_out() {
    let (a, h) = (jpeg(2000), jpeg(3000));
    let s = server(vec![("/a", Behavior::Serve(a.clone())), ("/h", Behavior::Serve(h.clone()))]);
    let mut hidden = asset("H1", "IMG_0002", AUG, "PrimarySync", vec![part(PartKind::Original, &h, s.url("/h"), "JPG")]);
    hidden.hidden = true;
    let mut f = FakeSource {
        assets: vec![asset("A1", "IMG_0001", AUG, "PrimarySync", vec![part(PartKind::Original, &a, s.url("/a"), "JPG")]), hidden],
        ..Default::default()
    };
    let d = tempfile::tempdir().unwrap();
    let reg = new_registry();
    let mut go = |skip_hidden| {
        let policy = engine::RoundPolicy { skip_hidden, ..Default::default() };
        let opt = RoundOptions { concurrency: 2, month: None };
        engine::run_round_with(d.path(), &reg, &mut f, &download::client(), &opt, &policy, &AtomicBool::new(false), &|_: ProgressEvent| {}).unwrap()
    };
    let r = go(true);
    assert_eq!((r.end, r.verified), (RoundEnd::Complete, 1));
    assert!(s.requests_to("/h").is_empty());
    let p = reg.lock().unwrap().progress().unwrap();
    assert_eq!((p.verified, p.parts), (1, 1), "nothing is missing");
    assert_eq!(go(false).verified, 1, "back on: it is copied");
    assert_eq!(go(true).verified, 0);
    assert_eq!(reg.lock().unwrap().progress().unwrap().verified, 2, "the saved one stays");
}

#[test]
fn resumes_after_cut() {
    let h = heic(3_000_000);
    let s = server(vec![("/h", Behavior::CutFirstTime { data: h.clone(), after: 1_000_000 })]);
    let mut f = FakeSource { assets: vec![asset("A1", "IMG_0001", AUG, "PrimarySync", vec![part(PartKind::Original, &h, s.url("/h"), "HEIC")])], ..Default::default() };
    let d = tempfile::tempdir().unwrap();
    let reg = new_registry();
    assert_eq!(round(d.path(), &reg, &mut f).failed, 1);
    reg.lock().unwrap().retry_now().unwrap();
    assert_eq!(round(d.path(), &reg, &mut f).verified, 1);
    assert_eq!(std::fs::read(icopia::layout::on_disk(d.path(), r"2026\2026-08\IMG_0001.HEIC")).unwrap(), h);
    assert!(s.requests_to("/h")[1].range.is_some());
}

#[test]
fn expired_url_requests_relist() {
    let h = heic(100);
    let (a, b) = (jpeg(100), jpeg(200));
    let s = server(vec![("/h", Behavior::Status(403)), ("/a", Behavior::Serve(a.clone())), ("/b", Behavior::Serve(b.clone()))]);
    let mut f = FakeSource {
        assets: vec![
            asset("A1", "IMG_0001", AUG, "PrimarySync", vec![part(PartKind::Original, &h, s.url("/h"), "HEIC")]),
            asset("A2", "IMG_0002", AUG, "PrimarySync", vec![part(PartKind::Original, &a, s.url("/a"), "JPG")]),
            asset("A3", "IMG_0003", SEP, "PrimarySync", vec![part(PartKind::Original, &b, s.url("/b"), "JPG")]),
        ],
        ..Default::default()
    };
    let d = tempfile::tempdir().unwrap();
    let r = round_with(d.path(), &new_registry(), &mut f, 1, None);
    assert_eq!((r.end, r.failed, r.verified), (RoundEnd::Relist, 1, 2), "the rest of the round keeps copying");
}

fn no_temp_files(folder: &Path) {
    let leftover: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.contains(".part"))
        .collect();
    assert!(leftover.is_empty(), "leftover temp files: {leftover:?}");
}

#[test]
fn consistent_atypical_structure_is_accepted_by_double_download() {
    let j = atypical_jpeg(1000);
    let s = server(vec![("/j", Behavior::Serve(j.clone()))]);
    let mut f = FakeSource { assets: vec![asset("A1", "IMG_0001", AUG, "PrimarySync", vec![part(PartKind::Original, &j, s.url("/j"), "JPG")])], ..Default::default() };
    let d = tempfile::tempdir().unwrap();
    let reg = new_registry();
    let r = round(d.path(), &reg, &mut f);
    assert_eq!((r.verified, r.failed), (1, 0));
    let folder = icopia::layout::on_disk(d.path(), r"2026\2026-08");
    assert_eq!(std::fs::read(folder.join("IMG_0001.JPG")).unwrap(), j);
    no_temp_files(&folder);
    let p = s.requests_to("/j");
    assert_eq!(p.len(), 2, "exactly two downloads");
    assert!(p.iter().all(|x| x.range.is_none()), "both from byte 0: {p:?}");
    let g = reg.lock().unwrap().verified_parts().unwrap();
    assert!(g[0].atypical_structure);
    assert_eq!(reg.lock().unwrap().summary().unwrap().atypical_structure, 1);
    assert!(errors(&reg).is_empty());
    assert!(read_log(d.path()).contains("ATYPICAL IMG_0001 (original): non-standard structure in iCloud; confirmed by double download"));
    // Already verified: another round downloads nothing.
    assert_eq!(round(d.path(), &reg, &mut f).verified, 0);
    assert_eq!(s.total_requests(), 2);
}

#[test]
fn atypical_structure_in_png_and_isobmff_too() {
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    png.extend(pattern(300));
    let mut truncated_mov = mov(3000);
    truncated_mov.truncate(2000);
    let s = server(vec![("/p", Behavior::Serve(png.clone())), ("/m", Behavior::Serve(truncated_mov.clone()))]);
    let mut f = FakeSource {
        assets: vec![
            asset("A1", "IMG_0001", AUG, "PrimarySync", vec![part(PartKind::Original, &png, s.url("/p"), "PNG")]),
            asset("A2", "IMG_0002", AUG, "PrimarySync", vec![part(PartKind::Original, &truncated_mov, s.url("/m"), "MOV")]),
        ],
        ..Default::default()
    };
    let d = tempfile::tempdir().unwrap();
    let reg = new_registry();
    assert_eq!(round(d.path(), &reg, &mut f).verified, 2);
    assert_eq!((s.requests_to("/p").len(), s.requests_to("/m").len()), (2, 2));
    assert_eq!(reg.lock().unwrap().summary().unwrap().atypical_structure, 2);
}

#[test]
fn two_different_downloads_are_rejected() {
    let bad = atypical_jpeg(1000);
    let mut other = bad.clone();
    other[500] ^= 0x01;
    let s = server(vec![("/j", Behavior::PerRequest(vec![bad.clone(), other]))]);
    let mut f = FakeSource { assets: vec![asset("A1", "IMG_0001", AUG, "PrimarySync", vec![part(PartKind::Original, &bad, s.url("/j"), "JPG")])], ..Default::default() };
    let d = tempfile::tempdir().unwrap();
    let reg = new_registry();
    let r = round(d.path(), &reg, &mut f);
    assert_eq!((r.verified, r.failed), (0, 1));
    assert_eq!(s.requests_to("/j").len(), 2);
    let folder = icopia::layout::on_disk(d.path(), r"2026\2026-08");
    assert!(!folder.join("IMG_0001.JPG").exists());
    no_temp_files(&folder);
    let e = errors(&reg);
    assert_eq!(e.len(), 1);
    assert!(e[0].contains("the two downloads do not match"), "{e:?}");
    assert!(read_log(d.path()).contains("ATYPICAL IMG_0001 (original): non-standard structure in iCloud; the two downloads do not match"));
    assert!(reg.lock().unwrap().pending_parts(engine::now(), None).unwrap().is_empty(), "waits with normal retry backoff");
}

#[test]
fn already_confirmed_atypical_is_adopted_after_cut() {
    let j = atypical_jpeg(500);
    let s = server(vec![("/j", Behavior::Serve(j.clone()))]);
    let mut f = FakeSource { assets: vec![asset("A1", "IMG_0001", AUG, "PrimarySync", vec![part(PartKind::Original, &j, s.url("/j"), "JPG")])], ..Default::default() };
    let d = tempfile::tempdir().unwrap();
    let reg = new_registry();
    round(d.path(), &reg, &mut f);
    assert_eq!(s.total_requests(), 2);
    // Simulates a crash between renaming the confirmed .part and marking it verified.
    let sha = reg.lock().unwrap().verified_parts().unwrap()[0].sha256.clone();
    reg.lock().unwrap().mark_for_redownload("A1", PartKind::Original, "test").unwrap();
    reg.lock().unwrap().record_pending_sha("A1", PartKind::Original, &sha, true).unwrap();
    assert_eq!(round(d.path(), &reg, &mut f).verified, 1);
    assert_eq!(s.total_requests(), 2, "adopted without downloading");
    assert!(reg.lock().unwrap().verified_parts().unwrap()[0].atypical_structure);
}

#[test]
fn name_collision_does_not_overwrite() {
    let (a, b) = (jpeg(100), jpeg(200));
    let s = server(vec![("/a", Behavior::Serve(a.clone())), ("/b", Behavior::Serve(b.clone()))]);
    let mut f = FakeSource {
        assets: vec![
            asset("A1xxxx", "IMG_0001", AUG, "PrimarySync", vec![part(PartKind::Original, &a, s.url("/a"), "JPG")]),
            asset("Bq9zzz", "IMG_0001", AUG, "PrimarySync", vec![part(PartKind::Original, &b, s.url("/b"), "JPG")]),
        ],
        ..Default::default()
    };
    let d = tempfile::tempdir().unwrap();
    assert_eq!(round_with(d.path(), &new_registry(), &mut f, 1, None).verified, 2);
    let folder = icopia::layout::on_disk(d.path(), r"2026\2026-08");
    assert_eq!(std::fs::read(folder.join("IMG_0001.JPG")).unwrap(), a);
    assert_eq!(std::fs::read(folder.join("IMG_0001 (bq9zzz).JPG")).unwrap(), b);
}

#[test]
fn expired_session() {
    let mut f = FakeSource { session_expired: true, ..Default::default() };
    let d = tempfile::tempdir().unwrap();
    assert_eq!(round(d.path(), &new_registry(), &mut f).end, RoundEnd::SessionExpired);
}

#[test]
fn missing_destination() {
    let mut f = FakeSource::default();
    let d = tempfile::tempdir().unwrap();
    assert_eq!(round(&d.path().join("does-not-exist"), &new_registry(), &mut f).end, RoundEnd::DestMissing);
}

#[test]
fn existing_final_file_is_adopted_without_downloading() {
    let j = jpeg(500);
    let s = server(vec![("/j", Behavior::Serve(j.clone()))]);
    let mut f = FakeSource { assets: vec![asset("A1", "IMG_0001", AUG, "PrimarySync", vec![part(PartKind::Original, &j, s.url("/j"), "JPG")])], ..Default::default() };
    let d = tempfile::tempdir().unwrap();
    let reg = new_registry();
    round(d.path(), &reg, &mut f);
    // Simulates a crash between renaming the verified .part and marking it verified.
    let sha = reg.lock().unwrap().verified_parts().unwrap()[0].sha256.clone();
    reg.lock().unwrap().mark_for_redownload("A1", PartKind::Original, "test").unwrap();
    reg.lock().unwrap().record_pending_sha("A1", PartKind::Original, &sha, false).unwrap();
    let recovered = round(d.path(), &reg, &mut f);
    assert_eq!(recovered.verified, 1);
    assert_eq!(recovered.downloaded, 0);
    assert_eq!(s.total_requests(), 1);
}

#[test]
fn final_file_with_different_pending_sha_is_not_adopted() {
    let j = jpeg(500);
    let s = server(vec![("/j", Behavior::Serve(j.clone()))]);
    let mut f = FakeSource { assets: vec![asset("A1", "IMG_0001", AUG, "PrimarySync", vec![part(PartKind::Original, &j, s.url("/j"), "JPG")])], ..Default::default() };
    let d = tempfile::tempdir().unwrap();
    let reg = new_registry();
    round(d.path(), &reg, &mut f);
    reg.lock().unwrap().mark_for_redownload("A1", PartKind::Original, "test").unwrap();
    reg.lock().unwrap().record_pending_sha("A1", PartKind::Original, "other", false).unwrap();
    assert_eq!(round(d.path(), &reg, &mut f).verified, 1);
    assert_eq!(s.total_requests(), 2);
}

#[test]
fn month_filter() {
    let (a, b) = (jpeg(100), jpeg(200));
    let s = server(vec![("/a", Behavior::Serve(a.clone())), ("/b", Behavior::Serve(b.clone()))]);
    let mut f = FakeSource {
        assets: vec![
            asset("A1", "IMG_0001", AUG, "PrimarySync", vec![part(PartKind::Original, &a, s.url("/a"), "JPG")]),
            asset("A2", "IMG_0002", SEP, "PrimarySync", vec![part(PartKind::Original, &b, s.url("/b"), "JPG")]),
        ],
        ..Default::default()
    };
    let d = tempfile::tempdir().unwrap();
    assert_eq!(round_with(d.path(), &new_registry(), &mut f, 2, Some("2026-08")).verified, 1);
    assert_eq!(s.requests_to("/b").len(), 0);
}

#[test]
fn foreign_part_occupies_the_name() {
    let j = jpeg(100);
    let s = server(vec![("/j", Behavior::Serve(j.clone()))]);
    let mut f = FakeSource { assets: vec![asset("A1xxxx", "IMG_0001", AUG, "PrimarySync", vec![part(PartKind::Original, &j, s.url("/j"), "JPG")])], ..Default::default() };
    let d = tempfile::tempdir().unwrap();
    let folder = icopia::layout::on_disk(d.path(), r"2026\2026-08");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("IMG_0001.JPG.part"), b"someone else's").unwrap();
    assert_eq!(round(d.path(), &new_registry(), &mut f).verified, 1);
    assert_eq!(std::fs::read(folder.join("IMG_0001 (a1xxxx).JPG")).unwrap(), j);
    assert_eq!(std::fs::read(folder.join("IMG_0001.JPG.part")).unwrap(), b"someone else's");
}

#[test]
fn new_edit_does_not_resume_old_part() {
    let old = heic(3_000_000);
    let mut new = old.clone();
    let n = new.len();
    new[n - 1] ^= 0xFF; // same size, different content
    let s = server(vec![
        ("/v", Behavior::CutFirstTime { data: old.clone(), after: 1_000_000 }),
        ("/n", Behavior::Serve(new.clone())),
    ]);
    let mut p = part(PartKind::Original, &old, s.url("/v"), "HEIC");
    let mut f = FakeSource { assets: vec![asset("A1", "IMG_0001", AUG, "PrimarySync", vec![p.clone()])], ..Default::default() };
    let d = tempfile::tempdir().unwrap();
    let reg = new_registry();
    assert_eq!(round(d.path(), &reg, &mut f).failed, 1);
    p.url = s.url("/n");
    p.checksum = "other".into();
    f.assets[0].parts = vec![p];
    reg.lock().unwrap().retry_now().unwrap();
    assert_eq!(round(d.path(), &reg, &mut f).verified, 1);
    assert_eq!(s.requests_to("/n")[0].range, None);
    let final_path = icopia::layout::on_disk(d.path(), r"2026\2026-08\IMG_0001.HEIC");
    assert_eq!(std::fs::read(&final_path).unwrap(), new);
    assert!(!download::meta_path(&download::part_path(&final_path)).exists());
}

/// URL with expiry `e=<unix>` like iCloud's (cvws-h2.icloud-content.com).
fn with_expiry(url: String, e: i64) -> String {
    format!("{url}?o=x&e={e}&v=1")
}

fn errors(reg: &Mutex<Registry>) -> Vec<String> {
    reg.lock().unwrap().errors(100).unwrap()
}

fn read_log(dest: &Path) -> String {
    let Ok(dir) = std::fs::read_dir(dest.join(".icopia").join("logs")) else { return String::new() };
    dir.map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap()).collect()
}

#[test]
fn link_about_to_expire_is_deferred_without_counting_failure() {
    let (a, b) = (jpeg(100), jpeg(200));
    let s = server(vec![("/a", Behavior::Serve(a.clone())), ("/b", Behavior::Serve(b.clone()))]);
    let now = engine::now();
    let mut f = FakeSource {
        assets: vec![
            // First job already expiring (e.g. listing took too long).
            asset("A1", "IMG_0001", AUG, "PrimarySync", vec![part(PartKind::Original, &a, with_expiry(s.url("/a"), now + 30), "JPG")]),
            asset("A2", "IMG_0002", SEP, "PrimarySync", vec![part(PartKind::Original, &b, with_expiry(s.url("/b"), now + 3600), "JPG")]),
        ],
        ..Default::default()
    };
    let d = tempfile::tempdir().unwrap();
    let reg = new_registry();
    let r = round_with(d.path(), &reg, &mut f, 1, None);
    assert_eq!((r.end, r.failed, r.deferred, r.verified), (RoundEnd::Relist, 0, 1, 1));
    assert!(r.issues.iter().any(|issue| issue.contains("IMG_0001") && issue.contains("next inventory")));
    assert_eq!(s.requests_to("/a").len(), 0, "do not download an expiring link");
    // Still pending, unpenalized: with a fresh link it is copied in the next round.
    let p = reg.lock().unwrap().pending_parts(engine::now(), None).unwrap();
    assert_eq!(p.len(), 1);
    assert!(errors(&reg).is_empty(), "no failure recorded");
    f.assets[0].parts[0].url = with_expiry(s.url("/a"), engine::now() + 3600);
    let r = round_with(d.path(), &reg, &mut f, 1, None);
    assert_eq!((r.end, r.verified, r.deferred), (RoundEnd::Complete, 1, 0));
}

#[test]
fn all_expired_after_recent_listing_is_attempted_anyway() {
    // Skewed clock: everything looks expired right after listing. Must not re-list forever.
    let a = jpeg(100);
    let s = server(vec![("/a", Behavior::Serve(a.clone())), ("/g", Behavior::Status(410))]);
    let past = engine::now() - 7200;
    let mut f = FakeSource {
        assets: vec![
            asset("A1", "IMG_0001", AUG, "PrimarySync", vec![part(PartKind::Original, &a, with_expiry(s.url("/a"), past), "JPG")]),
            asset("A2", "IMG_0002", SEP, "PrimarySync", vec![part(PartKind::Original, &a, with_expiry(s.url("/g"), past), "JPG")]),
        ],
        ..Default::default()
    };
    let d = tempfile::tempdir().unwrap();
    let reg = new_registry();
    let r = round_with(d.path(), &reg, &mut f, 1, None);
    assert_eq!((r.verified, r.failed, r.deferred), (1, 1, 0));
    assert_eq!(s.requests_to("/g").len(), 1);
    assert_eq!(reg.lock().unwrap().pending_parts(engine::now(), None).unwrap().len(), 0, "failure counts and backs off");
}

#[test]
fn rejected_fresh_link_counts_as_real_failure() {
    let a = jpeg(100);
    let s = server(vec![("/g", Behavior::Status(410))]);
    let mut f = FakeSource {
        assets: vec![asset("A1", "IMG_0001", AUG, "PrimarySync", vec![part(PartKind::Original, &a, with_expiry(s.url("/g"), engine::now() + 3600), "JPG")])],
        ..Default::default()
    };
    let d = tempfile::tempdir().unwrap();
    let reg = new_registry();
    let r = round_with(d.path(), &reg, &mut f, 1, None);
    assert_eq!((r.failed, r.deferred), (1, 0));
    // Re-listing does not clear a real failure: otherwise a broken asset would retry forever.
    round_with(d.path(), &reg, &mut f, 1, None);
    assert!(reg.lock().unwrap().pending_parts(engine::now(), None).unwrap().is_empty());
}

#[test]
fn deferred_links_leave_a_single_log_line() {
    let a = jpeg(100);
    let s = server(vec![("/a", Behavior::Serve(a.clone()))]);
    let now = engine::now();
    let mut assets = vec![asset("A0", "IMG_0000", AUG, "PrimarySync", vec![part(PartKind::Original, &a, with_expiry(s.url("/a"), now + 3600), "JPG")])];
    for i in 1..=5 {
        assets.push(asset(&format!("A{i}"), &format!("IMG_000{i}"), SEP, "PrimarySync", vec![part(PartKind::Original, &a, with_expiry(s.url("/a"), now + 10), "JPG")]));
    }
    let mut f = FakeSource { assets, ..Default::default() };
    let d = tempfile::tempdir().unwrap();
    let r = round_with(d.path(), &new_registry(), &mut f, 2, None);
    assert_eq!((r.end, r.deferred, r.failed), (RoundEnd::Relist, 5, 0));
    let log = read_log(d.path());
    assert!(!log.contains("FAIL"), "{log}");
    assert_eq!(log.matches("LINKS EXPIRING: 5 files deferred until next listing").count(), 1, "{log}");
}

#[test]
fn link_expiring_mid_round_defers_the_rest_without_counting_failures() {
    let a = jpeg(100);
    let s = server(vec![("/g", Behavior::StatusAfter { code: 410, ms: 3000 }), ("/a", Behavior::Serve(a.clone()))]);
    let now = engine::now();
    let far = now + 3600;
    let mut f = FakeSource {
        assets: vec![
            // Valid at start (122 s > 120 s margin), but when iCloud responds it is already within the margin.
            asset("A1", "IMG_0001", AUG, "PrimarySync", vec![part(PartKind::Original, &a, with_expiry(s.url("/g"), now + 122), "JPG")]),
            asset("A2", "IMG_0002", SEP, "PrimarySync", vec![part(PartKind::Original, &a, with_expiry(s.url("/a"), far), "JPG")]),
            asset("A3", "IMG_0003", SEP, "PrimarySync", vec![part(PartKind::Original, &a, with_expiry(s.url("/a"), far), "JPG")]),
        ],
        ..Default::default()
    };
    let d = tempfile::tempdir().unwrap();
    let reg = new_registry();
    let r = round_with(d.path(), &reg, &mut f, 1, None);
    assert_eq!((r.end, r.failed, r.deferred, r.verified), (RoundEnd::Relist, 0, 3, 0));
    assert_eq!(s.requests_to("/a").len(), 0, "no more downloads start after expiry");
    assert!(errors(&reg).is_empty());
    assert_eq!(reg.lock().unwrap().pending_parts(engine::now(), None).unwrap().len(), 3);
}

fn with_refresh(assets: Vec<icopia::model::IcloudAsset>) -> FakeSource {
    FakeSource { assets, can_refresh: true, ..Default::default() }
}

#[test]
fn links_expiring_mid_round_refresh_without_relisting() {
    let a = jpeg(100);
    let s = server(vec![("/a", Behavior::Serve(a.clone()))]);
    let now = engine::now();
    let mut assets = vec![asset("A0", "IMG_0000", AUG, "PrimarySync", vec![part(PartKind::Original, &a, with_expiry(s.url("/a"), now + 3600), "JPG")])];
    for i in 1..=5 {
        assets.push(asset(&format!("A{i}"), &format!("IMG_000{i}"), SEP, "PrimarySync", vec![part(PartKind::Original, &a, with_expiry(s.url("/a"), now + 10), "JPG")]));
    }
    let mut f = with_refresh(assets);
    let d = tempfile::tempdir().unwrap();
    let reg = new_registry();
    let notices = Mutex::new(vec![]);
    let op = RoundOptions { concurrency: 1, month: None };
    let r = engine::run_round(d.path(), &reg, &mut f, &download::client(), &op, &AtomicBool::new(false), &|a: ProgressEvent| {
        if let ProgressEvent::RefreshingLinks { n, .. } = a {
            notices.lock().unwrap().push(n);
        }
    })
    .unwrap();
    assert_eq!((r.end, r.verified, r.deferred, r.failed), (RoundEnd::Complete, 6, 0, 0));
    assert_eq!(f.refreshes, vec![vec!["A1", "A2", "A3", "A4", "A5"]], "single batch with all expiring items");
    assert_eq!(*notices.lock().unwrap(), vec![5], "panel sees \"Refreshing links (5)…\"");
    assert_eq!(s.requests_to("/a").len(), 6);
    let r = reg.lock().unwrap();
    assert_eq!(r.last_listing_assets().unwrap(), Some(6), "refreshing does not change the listing mark");
    assert!(r.pending_parts(engine::now(), None).unwrap().is_empty());
    drop(r);
    let log = read_log(d.path());
    assert!(log.contains("LINKS REFRESHED: 5 assets in 1 batches"), "{log}");
    assert!(!log.contains("LINKS EXPIRING"), "{log}");
}

#[test]
fn refreshing_with_multiple_threads_completes_the_round() {
    let a = jpeg(100);
    let s = server(vec![("/a", Behavior::Serve(a.clone()))]);
    let now = engine::now();
    let mut assets = vec![asset("A0", "IMG_0000", AUG, "PrimarySync", vec![part(PartKind::Original, &a, with_expiry(s.url("/a"), now + 3600), "JPG")])];
    for i in 1..=30 {
        assets.push(asset(&format!("A{i}"), &format!("IMG_{i:04}"), SEP, "PrimarySync", vec![part(PartKind::Original, &a, with_expiry(s.url("/a"), now + 10), "JPG")]));
    }
    let mut f = with_refresh(assets);
    let d = tempfile::tempdir().unwrap();
    let reg = new_registry();
    let r = round_with(d.path(), &reg, &mut f, 3, None);
    assert_eq!((r.end, r.verified, r.deferred, r.failed), (RoundEnd::Complete, 31, 0, 0));
    assert!(!f.refreshes.is_empty() && f.refreshes.len() <= 3, "{:?}", f.refreshes);
}

#[test]
fn if_refresh_fails_it_relists_as_before() {
    let a = jpeg(100);
    let s = server(vec![("/a", Behavior::Serve(a.clone()))]);
    let now = engine::now();
    let mut assets = vec![asset("A0", "IMG_0000", AUG, "PrimarySync", vec![part(PartKind::Original, &a, with_expiry(s.url("/a"), now + 3600), "JPG")])];
    for i in 1..=3 {
        assets.push(asset(&format!("A{i}"), &format!("IMG_000{i}"), SEP, "PrimarySync", vec![part(PartKind::Original, &a, with_expiry(s.url("/a"), now + 10), "JPG")]));
    }
    // Older bridge: `refresh` fails.
    let mut f = FakeSource { assets, ..Default::default() };
    let d = tempfile::tempdir().unwrap();
    let reg = new_registry();
    let r = round_with(d.path(), &reg, &mut f, 1, None);
    assert_eq!((r.end, r.verified, r.deferred, r.failed), (RoundEnd::Relist, 1, 3, 0));
    assert_eq!(f.refreshes.len(), 1, "after a failure it does not keep trying in the same round");
    assert!(errors(&reg).is_empty());
    assert_eq!(reg.lock().unwrap().pending_parts(engine::now(), None).unwrap().len(), 3);
    let log = read_log(d.path());
    assert!(log.contains("could not refresh links"), "{log}");
}

#[test]
fn missing_on_refresh_stays_pending_without_relisting() {
    let a = jpeg(100);
    let s = server(vec![("/a", Behavior::Serve(a.clone()))]);
    let now = engine::now();
    let mut f = with_refresh(vec![
        asset("A0", "IMG_0000", AUG, "PrimarySync", vec![part(PartKind::Original, &a, with_expiry(s.url("/a"), now + 3600), "JPG")]),
        asset("A1", "IMG_0001", SEP, "PrimarySync", vec![
            part(PartKind::Original, &a, with_expiry(s.url("/a"), now + 10), "JPG"),
            part(PartKind::Live, &mov(50), with_expiry(s.url("/a"), now + 10), "MOV"),
        ]),
        asset("A2", "IMG_0002", SEP, "PrimarySync", vec![part(PartKind::Original, &a, with_expiry(s.url("/a"), now + 10), "JPG")]),
    ]);
    f.missing = vec!["A1".into()];
    let d = tempfile::tempdir().unwrap();
    let reg = new_registry();
    let r = round_with(d.path(), &reg, &mut f, 1, None);
    assert_eq!((r.end, r.verified, r.deferred, r.failed), (RoundEnd::Complete, 2, 2, 0));
    assert_eq!(f.refreshes, vec![vec!["A1", "A2"]], "both parts of A1 leave the queue at once");
    let p = reg.lock().unwrap().pending_parts(engine::now(), None).unwrap();
    assert_eq!(p.iter().map(|t| t.asset_id.as_str()).collect::<Vec<_>>(), vec!["A1", "A1"], "remain pending, unpenalized");
    assert!(errors(&reg).is_empty());
}

#[test]
fn link_rejected_mid_download_is_refreshed_and_retried() {
    let a = jpeg(100);
    let s = server(vec![("/g", Behavior::StatusAfter { code: 410, ms: 3000 }), ("/a", Behavior::Serve(a.clone()))]);
    let now = engine::now();
    let far = now + 3600;
    let mut f = with_refresh(vec![
        // Valid at start (122 s > 120 s margin), but when iCloud responds it is already within the margin.
        asset("A1", "IMG_0001", AUG, "PrimarySync", vec![part(PartKind::Original, &a, with_expiry(s.url("/g"), now + 122), "JPG")]),
        asset("A2", "IMG_0002", SEP, "PrimarySync", vec![part(PartKind::Original, &a, with_expiry(s.url("/a"), far), "JPG")]),
    ]);
    f.refreshed = vec![asset("A1", "IMG_0001", AUG, "PrimarySync", vec![part(PartKind::Original, &a, with_expiry(s.url("/a"), far), "JPG")])];
    let d = tempfile::tempdir().unwrap();
    let reg = new_registry();
    let r = round_with(d.path(), &reg, &mut f, 1, None);
    assert_eq!((r.end, r.verified, r.deferred, r.failed), (RoundEnd::Complete, 2, 0, 0));
    assert_eq!(f.refreshes, vec![vec!["A1"]]);
    assert!(errors(&reg).is_empty());
}

#[test]
fn freshly_refreshed_and_rejected_link_is_real_failure() {
    let a = jpeg(100);
    let s = server(vec![("/g", Behavior::StatusAfter { code: 410, ms: 3000 })]);
    let now = engine::now();
    let mut f = with_refresh(vec![asset("A1", "IMG_0001", AUG, "PrimarySync", vec![part(PartKind::Original, &a, with_expiry(s.url("/g"), now + 122), "JPG")])]);
    let d = tempfile::tempdir().unwrap();
    let reg = new_registry();
    let r = round_with(d.path(), &reg, &mut f, 1, None);
    // First rejection: expiry -> fresh link (far e). Second rejection with freshly requested link: real failure.
    assert_eq!((r.end, r.failed, r.deferred), (RoundEnd::Relist, 1, 0));
    assert_eq!(f.refreshes.len(), 1, "does not refresh endlessly");
    assert_eq!(s.requests_to("/g").len(), 2);
}
