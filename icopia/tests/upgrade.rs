//! Updating from 0.3.0: its registry, settings, and files must keep working without downloading anything again.
mod common;
use common::*;
use icopia::config::Config;
use icopia::engine::{self, RoundEnd, RoundOptions};
use icopia::model::{IcloudAsset, PartKind};
use icopia::registry::{GalleryQuery, Registry};
use icopia::source::FakeSource;
use icopia::{audit, download, layout, mirror, recover, release, release_progress};
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

static NO: AtomicBool = AtomicBool::new(false);

struct Old {
    dest: tempfile::TempDir,
    server: Server,
    source: FakeSource,
}

/// Folder as 0.3.0 left it: `registro-0.3.0.sql` plus the files it had saved (`IMG_5` failed, `IMG_4` was freed).
fn old() -> Old {
    let files = [
        ("A1", "/a", r"2020\2020-05\IMG_1.HEIC", heic(5000)),
        ("A1", "/am", r"2020\2020-05\IMG_1.MOV", mov(3000)),
        ("B1", "/b", r"2020\2020-05\IMG_2.JPG", jpeg(4000)),
        ("B1", "/be", r"2020\2020-05\IMG_2 (editada).JPG", jpeg(4100)),
        ("B1", "/ba", r"2020\2020-05\IMG_2 (alternativa).JPG", jpeg(4200)),
        ("B2", "/b2", r"2020\2020-05\IMG_2 (b2).JPG", jpeg(4300)),
        ("C1", "/c", r"2020\2020-06\IMG_3.JPG", jpeg(300)),
        ("D1", "/d", r"2019\2019-12\IMG_4.JPG", jpeg(200)),
        ("T1", "/t", r"2021\2021-02\IMG_6.JPG", atypical_jpeg(500)),
        ("U1", "/u", r"2021\2021-03\IMG_7.JPG", jpeg(600)),
    ];
    let dest = tempfile::tempdir().unwrap();
    for (_, _, path, data) in &files {
        let p = layout::on_disk(dest.path(), path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, data).unwrap();
    }
    std::fs::create_dir_all(dest.path().join(".icopia")).unwrap();
    let con = rusqlite::Connection::open(recover::db_path(dest.path())).unwrap();
    con.execute_batch(include_str!("datos/registro-0.3.0.sql")).unwrap();
    drop(con);

    let mut routes: Vec<_> = files.iter().map(|(_, url, _, data)| (*url, Behavior::Serve(data.clone()))).collect();
    routes.push(("/f", Behavior::Serve(jpeg(10))));
    let server = server(routes);
    let part = |kind, url: &str, ext: &str| {
        let data = files.iter().find(|f| f.1 == url).map(|f| f.3.clone()).unwrap_or(jpeg(10));
        part(kind, &data, server.url(url), ext)
    };
    let one = |id: &str, name: &str, date: &str, url: &str| asset(id, name, date, "PrimarySync", vec![part(PartKind::Original, url, "JPG")]);
    let mut a1 = one("A1", "IMG_1", "2020-05-10T12:00:00-03:00", "/a");
    a1.parts = vec![part(PartKind::Original, "/a", "HEIC"), part(PartKind::Live, "/am", "MOV")];
    let mut b1 = one("B1", "IMG_2", "2020-05-11T12:00:00-03:00", "/b");
    b1.parts.extend([part(PartKind::Edited, "/be", "JPG"), part(PartKind::Alternative, "/ba", "JPG")]);
    let shared = IcloudAsset { library: "SharedSync-AB".into(), ..one("C1", "IMG_3", "2020-06-01T12:00:00-03:00", "/c") };
    let u1 = IcloudAsset { releasable: false, ..one("U1", "IMG_7", "2021-03-01T10:00:00-03:00", "/u") };
    let assets = vec![
        a1,
        b1,
        one("B2", "IMG_2", "2020-05-11T13:00:00-03:00", "/b2"),
        shared,
        one("F1", "IMG_5", "2021-01-01T12:00:00-03:00", "/f"),
        one("T1", "IMG_6", "2021-02-01T12:00:00-03:00", "/t"),
        u1,
    ];
    Old { dest, server, source: FakeSource { assets, ..Default::default() } }
}

impl Old {
    fn open(&self) -> Mutex<Registry> {
        let (reg, rebuilt) = recover::open(self.dest.path(), None).unwrap();
        assert_eq!(rebuilt, None, "it is not a damaged registry");
        Mutex::new(reg)
    }
    fn round(&mut self, reg: &Mutex<Registry>) -> engine::RoundResult {
        reg.lock().unwrap().retry_now().unwrap();
        let opt = RoundOptions { concurrency: 2, month: None };
        engine::run_round(self.dest.path(), reg, &mut self.source, &download::client(), &opt, &NO, &|_| {}).unwrap()
    }
}

#[test]
fn everything_saved_is_still_known_and_good() {
    let o = old();
    let reg = o.open();
    let r = reg.lock().unwrap();
    let (p, s) = (r.progress().unwrap(), r.summary().unwrap());
    assert_eq!((s.assets, s.parts, s.verified, s.pending, s.deleted_icloud, s.atypical_structure), (8, 11, 10, 1, 1, 1));
    assert_eq!((p.parts, p.verified, p.total_bytes, p.verified_bytes), (s.parts, s.verified, s.total_bytes, s.verified_bytes));
    let mut kinds: Vec<_> = r.verified_parts().unwrap().into_iter().filter(|p| p.asset_id == "B1").map(|p| p.kind.as_str()).collect();
    kinds.sort();
    assert_eq!(kinds, ["alternative", "edited", "original"]);
    // What came later: nothing hidden or favorite until the next listing says so.
    assert_eq!(r.gallery(&GalleryQuery::default()).unwrap().len(), 7);
    assert!(!r.has_hidden().unwrap());
    let done = r.read_meta(release_progress::KEY).unwrap().and_then(|t| release_progress::ReleaseProgress::from_json(&t)).expect("last release");
    assert_eq!((done.phase, done.deleted, done.session.as_deref()), (release_progress::ReleasePhase::Finished, 1, Some("20261222-222823")));
    drop(r);
    assert!(audit::verify_folder_readonly(o.dest.path(), &reg, &NO, &|_, _| {}).unwrap().bad.is_empty());
    // Opening it again changes nothing.
    drop(reg);
    assert_eq!(o.open().lock().unwrap().summary().unwrap(), s);
}

#[test]
fn next_round_downloads_only_what_was_missing() {
    let mut o = old();
    let reg = o.open();
    let r = o.round(&reg);
    assert_eq!((r.end, r.downloaded, r.failed), (RoundEnd::Complete, 1, 0));
    assert_eq!((o.server.total_requests(), o.server.requests_to("/f").len()), (1, 1), "only the one that had failed");
    let s = reg.lock().unwrap().summary().unwrap();
    assert_eq!((s.parts, s.verified), (11, 11), "nothing registered twice");
    let files = std::fs::read_dir(o.dest.path().join("2020").join("2020-05")).unwrap().count();
    assert_eq!(files, 6);
}

#[test]
fn freeing_space_and_restoring_still_work() {
    let mut o = old();
    let reg = o.open();
    o.round(&reg);
    let plan = release::prepare(o.dest.path(), &reg, 30, engine::now(), &|_, _| {}).unwrap();
    let mut ids: Vec<_> = plan.ready.iter().map(|c| c.asset_id.as_str()).collect();
    ids.sort();
    // Not the shared one, the one with data that cannot be copied, or the one already freed.
    assert_eq!(ids, ["A1", "B1", "B2", "F1", "T1"]);
    assert!(plan.excluded.is_empty());
    assert_eq!(plan.ready.iter().find(|c| c.asset_id == "B1").unwrap().parts.len(), 3);
    // What 0.3.0 freed can still be brought back.
    let d1 = asset("D1", "IMG_4", "2019-12-31T22:30:00-03:00", "PrimarySync", vec![]);
    o.source.trash = vec![d1];
    let session = reg.lock().unwrap().last_delete_session().unwrap().expect("session");
    let r = release::restore_session(o.dest.path(), &reg, &mut o.source, &session).unwrap();
    assert_eq!(r.restored, ["D1"]);
    assert_eq!(reg.lock().unwrap().summary().unwrap().deleted_icloud, 0);
}

#[test]
fn features_added_later_work_on_an_old_folder() {
    let mut o = old();
    let reg = o.open();
    o.round(&reg);
    let second = tempfile::tempdir().unwrap();
    let cfg = Config { dest: Some(o.dest.path().into()), mirror: Some(second.path().into()), ..Config::default() };
    let r = mirror::finish(o.dest.path(), &reg, &cfg, &NO, &|_, _| {}).unwrap();
    assert_eq!((r.end, r.present, r.failed.len()), (mirror::MirrorEnd::Complete, 11, 0));
    // Files saved by 0.3.0 had the date of the download.
    for (path, _, date) in reg.lock().unwrap().dated_files().unwrap() {
        for root in [o.dest.path(), cfg.account_mirror().unwrap().as_path()] {
            let m = std::fs::metadata(layout::on_disk(root, &path)).unwrap().modified().unwrap();
            assert_eq!(chrono::DateTime::<chrono::Utc>::from(m), layout::parse_date(&date).unwrap(), "{path}");
        }
    }
    drop(reg);
    // The catalog written from the old registry is enough to rebuild it.
    std::fs::remove_file(recover::db_path(o.dest.path())).unwrap();
    let (new, rebuilt) = recover::open(o.dest.path(), None).unwrap();
    assert_eq!((rebuilt.unwrap().missing, new.summary().unwrap().verified), (0, 11));
}

#[test]
fn settings_of_0_3_0_are_read() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("config.json");
    std::fs::write(&p, r#"{"destino":"F:\\Fotos","apple_id":"me@x.com","mantener_dias":60,"concurrencia":5,"intervalo_horas":8,"dominio":"cn","actualizar_auto":false}"#).unwrap();
    let c = Config::load_from(&p).unwrap();
    assert_eq!(c.dest.as_deref(), Some(std::path::Path::new(r"F:\Fotos")));
    assert_eq!((c.apple_id.as_deref(), c.keep_days, c.concurrency, c.interval_hours), (Some("me@x.com"), 60, 5, 8));
    assert_eq!((c.domain.as_str(), c.auto_update), ("cn", false));
}
