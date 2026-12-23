//! Second copy, catalog, albums, and recovery with real files in temporary folders.
mod common;
use common::*;
use icopia::catalog::{self, Catalog};
use icopia::criteria::Criteria;
use icopia::engine::{self, RoundEnd, RoundOptions};
use icopia::mirror::{self, BadMirror, MirrorEnd};
use icopia::model::{IcloudAlbum, IcloudAsset, PartKind};
use icopia::registry::{GalleryQuery, Registry};
use icopia::release::{self, Rules, SecondCopy};
use icopia::source::FakeSource;
use icopia::{audit, dates, download, layout, recover};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

const OLD: &str = "2020-05-10T12:00:00-03:00";
static NO: AtomicBool = AtomicBool::new(false);

struct Env {
    dest: tempfile::TempDir,
    mirror: tempfile::TempDir,
    server: Server,
    assets: Vec<IcloudAsset>,
}

/// Three items: photo, Live Photo, and a photo already absent from iCloud when `gone` is used.
fn env() -> Env {
    let (a, b, m, c) = (heic(5000), jpeg(4000), mov(3000), jpeg(4100));
    let server = server(vec![
        ("/a", Behavior::Serve(a.clone())),
        ("/b", Behavior::Serve(b.clone())),
        ("/m", Behavior::Serve(m.clone())),
        ("/c", Behavior::Serve(c.clone())),
    ]);
    let assets = vec![
        asset("A1", "IMG_1", OLD, "PrimarySync", vec![part(PartKind::Original, &a, server.url("/a"), "HEIC")]),
        asset("B2", "IMG_2", OLD, "PrimarySync", vec![part(PartKind::Original, &b, server.url("/b"), "JPG"), part(PartKind::Live, &m, server.url("/m"), "MOV")]),
        asset("C3", "IMG_2", OLD, "PrimarySync", vec![part(PartKind::Original, &c, server.url("/c"), "JPG")]),
    ];
    Env { dest: tempfile::tempdir().unwrap(), mirror: tempfile::tempdir().unwrap(), server, assets }
}

impl Env {
    fn source(&self) -> FakeSource {
        FakeSource { assets: self.assets.clone(), ..Default::default() }
    }
    fn open(&self) -> Mutex<Registry> {
        Mutex::new(Registry::open(&recover::db_path(self.dest.path())).unwrap())
    }
    fn round(&self, reg: &Mutex<Registry>) -> engine::RoundResult {
        let opt = RoundOptions { concurrency: 2, month: None };
        let r = engine::run_round(self.dest.path(), reg, &mut self.source(), &download::client(), &opt, &NO, &|_| {}).unwrap();
        assert_eq!(r.end, RoundEnd::Complete);
        r
    }
    fn sync(&self, reg: &Mutex<Registry>) -> mirror::MirrorReport {
        mirror::sync(self.dest.path(), reg, self.mirror.path(), &NO, &|_, _| {}).unwrap()
    }
    fn plan(&self, reg: &Mutex<Registry>, second: &SecondCopy) -> anyhow::Result<release::ReleasePlan> {
        release::prepare_with_copies(self.dest.path(), reg, &Criteria::KeepDays(30), engine::now(), &Rules { second: second.clone(), keep_hidden: false }, &|_, _| {}, &NO)
    }
    fn required(&self) -> SecondCopy {
        SecondCopy::Required(self.mirror.path().into())
    }
}

fn paths(reg: &Mutex<Registry>) -> Vec<String> {
    reg.lock().unwrap().verified_parts().unwrap().into_iter().map(|p| p.path).collect()
}

fn corrupt(p: &Path) {
    let mut b = std::fs::read(p).unwrap();
    let i = b.len() / 2;
    b[i] ^= 1;
    std::fs::write(p, b).unwrap();
}

#[test]
fn mirrors_verified_files_once() {
    let e = env();
    let reg = e.open();
    e.round(&reg);
    let r = e.sync(&reg);
    assert_eq!((r.end, r.total, r.present, r.copied), (MirrorEnd::Complete, 4, 4, 4));
    for p in paths(&reg) {
        assert_eq!(std::fs::read(layout::on_disk(e.dest.path(), &p)).unwrap(), std::fs::read(layout::on_disk(e.mirror.path(), &p)).unwrap());
    }
    assert_eq!(e.sync(&reg).copied, 0);
    // The mirror carries its own registry: it can be verified on its own.
    let own = Mutex::new(Registry::open_readonly(&recover::db_path(e.mirror.path())).unwrap());
    assert!(audit::verify_folder_readonly(e.mirror.path(), &own, &NO, &|_, _| {}).unwrap().bad.is_empty());
}

fn modified(p: &Path) -> chrono::DateTime<chrono::Utc> {
    std::fs::metadata(p).unwrap().modified().unwrap().into()
}

#[test]
fn files_carry_their_capture_date_in_both_copies() {
    let e = env();
    let reg = e.open();
    e.round(&reg);
    e.sync(&reg);
    for p in paths(&reg) {
        for root in [e.dest.path(), e.mirror.path()] {
            let f = layout::on_disk(root, &p);
            assert_eq!(modified(&f), layout::parse_date(OLD).unwrap(), "{p}");
            if cfg!(any(windows, target_os = "macos")) {
                let created: chrono::DateTime<chrono::Utc> = std::fs::metadata(&f).unwrap().created().unwrap().into();
                assert_eq!(created, layout::parse_date(OLD).unwrap(), "{p}");
            }
        }
    }
}

#[test]
fn files_saved_earlier_get_their_date_once_and_foreign_ones_are_left_alone() {
    let e = env();
    let reg = e.open();
    e.round(&reg);
    let files: Vec<_> = paths(&reg).iter().map(|p| layout::on_disk(e.dest.path(), p)).collect();
    let now = || std::time::SystemTime::now();
    let touch = |p: &Path| std::fs::OpenOptions::new().write(true).open(p).unwrap().set_modified(now()).unwrap();
    files.iter().for_each(|p| touch(p));
    std::fs::write(&files[0], b"replaced by the user").unwrap();
    let run = || dates::set_saved(e.dest.path(), &reg, dates::DONE_KEY, "1", &NO).unwrap();
    assert_eq!(run(), 3);
    assert_eq!(modified(&files[1]), layout::parse_date(OLD).unwrap());
    assert_ne!(modified(&files[0]), layout::parse_date(OLD).unwrap());
    // Done: a date changed later by the user is respected.
    touch(&files[1]);
    assert_eq!(run(), 0);
    assert_ne!(modified(&files[1]), layout::parse_date(OLD).unwrap());
}

#[test]
fn identical_files_are_adopted_and_different_ones_set_aside() {
    let e = env();
    let reg = e.open();
    e.round(&reg);
    let p = paths(&reg);
    let (same, other) = (layout::on_disk(e.mirror.path(), &p[0]), layout::on_disk(e.mirror.path(), &p[1]));
    std::fs::create_dir_all(same.parent().unwrap()).unwrap();
    std::fs::copy(layout::on_disk(e.dest.path(), &p[0]), &same).unwrap();
    std::fs::write(&other, b"mine").unwrap();
    assert_eq!(e.sync(&reg).copied, 3);
    let kept: Vec<_> = std::fs::read_dir(e.mirror.path().join(".icopia/reemplazados")).unwrap().flatten().collect();
    assert_eq!(kept.len(), 1);
    assert_eq!(std::fs::read(kept[0].path()).unwrap(), b"mine");
}

#[test]
fn damage_and_deletions_never_reach_the_mirror() {
    let e = env();
    let reg = e.open();
    e.round(&reg);
    let p = paths(&reg);
    corrupt(&layout::on_disk(e.dest.path(), &p[0]));
    let r = e.sync(&reg);
    assert_eq!((r.present, r.failed.len()), (3, 1));
    assert!(!layout::on_disk(e.mirror.path(), &p[0]).exists());
    std::fs::remove_file(layout::on_disk(e.dest.path(), &p[1])).unwrap();
    e.sync(&reg);
    assert!(layout::on_disk(e.mirror.path(), &p[1]).exists());
}

#[test]
fn unplugged_mirror_is_reported_and_keeps_its_records() {
    let e = env();
    let reg = e.open();
    e.round(&reg);
    let away = e.mirror.path().join("usb");
    std::fs::create_dir(&away).unwrap();
    let sync = || mirror::sync(e.dest.path(), &reg, &away, &NO, &|_, _| {}).unwrap();
    assert_eq!(sync().copied, 4);
    let hidden = e.mirror.path().join("unplugged");
    std::fs::rename(&away, &hidden).unwrap();
    assert_eq!(sync().end, MirrorEnd::Missing);
    std::fs::rename(&hidden, &away).unwrap();
    let r = sync();
    assert_eq!((r.end, r.copied, r.present), (MirrorEnd::Complete, 0, 4));
}

#[test]
fn mirror_folder_must_be_separate() {
    let d = tempfile::tempdir().unwrap();
    let (dest, inside, other) = (d.path().join("photos"), d.path().join("photos/copy"), d.path().join("other"));
    for p in [&inside, &other] {
        std::fs::create_dir_all(p).unwrap();
    }
    let dests = [dest.clone()];
    assert_eq!(mirror::check_folder(&dest, &dests), Err(BadMirror::Overlaps));
    assert_eq!(mirror::check_folder(&inside, &dests), Err(BadMirror::Overlaps));
    assert_eq!(mirror::check_folder(d.path(), &dests), Err(BadMirror::Overlaps));
    assert_eq!(mirror::check_folder(&d.path().join("no"), &dests), Err(BadMirror::NotFound));
    assert_eq!(mirror::check_folder(&other, &dests), Ok(()));
    assert!(mirror::same_drive(&dest, &other));
}

#[test]
fn release_requires_the_second_copy() {
    let e = env();
    let reg = e.open();
    e.round(&reg);
    // Nothing mirrored yet: nothing to free, and it says why.
    let plan = e.plan(&reg, &e.required()).unwrap();
    assert_eq!((plan.ready.len(), plan.no_second_copy), (0, 3));
    assert!(reg.lock().unwrap().release_inventory_with(true).unwrap().iter().all(|r| !r.complete));
    assert_eq!(e.plan(&reg, &SecondCopy::Optional).unwrap().ready.len(), 3);
    e.sync(&reg);
    let plan = e.plan(&reg, &e.required()).unwrap();
    assert_eq!((plan.ready.len(), plan.no_second_copy, plan.second_copy), (3, 0, true));
    let complete = |second| reg.lock().unwrap().release_inventory_with(second).unwrap().iter().filter(|r| r.complete).count();
    assert_eq!((complete(false), complete(true)), (3, 3));
    // Damaged in the second copy: detected by reading it again, even if it was recorded as good.
    corrupt(&layout::on_disk(e.mirror.path(), &paths(&reg)[0]));
    let plan = e.plan(&reg, &e.required()).unwrap();
    assert_eq!((plan.ready.len(), plan.excluded.len()), (2, 1));
    assert!(plan.excluded[0].1.starts_with("second copy:"));
    // Another folder: what was recorded for the first one does not count.
    let other = tempfile::tempdir().unwrap();
    assert!(e.plan(&reg, &SecondCopy::Required(other.path().into())).unwrap().ready.is_empty());
    assert!(e.plan(&reg, &SecondCopy::Required(other.path().join("gone"))).is_err());
}

#[test]
fn the_list_of_the_plan_gives_back_its_ids() {
    let mut e = env();
    e.assets[0].id = r#"A"1,x"#.into();
    let reg = e.open();
    e.round(&reg);
    let plan = e.plan(&reg, &SecondCopy::Optional).unwrap();
    let ids: Vec<_> = plan.ready.iter().map(|c| c.asset_id.clone()).collect();
    assert_eq!(release::read_plan_ids(&release::write_plan_csv(e.dest.path(), &plan).unwrap()).unwrap(), ids);
}

#[test]
fn verification_repairs_from_the_mirror() {
    let e = env();
    let reg = e.open();
    e.round(&reg);
    e.sync(&reg);
    let p = paths(&reg);
    corrupt(&layout::on_disk(e.dest.path(), &p[0]));
    std::fs::remove_file(layout::on_disk(e.dest.path(), &p[1])).unwrap();
    let r = audit::verify_and_repair(e.dest.path(), &reg, &NO, None, Some(e.mirror.path()), &|_, _| {}).unwrap();
    assert_eq!((r.checked, r.repaired.len(), r.bad.len(), r.lost.len()), (4, 2, 0, 0));
    assert_eq!(paths(&reg), p);
    assert!(audit::verify_all(e.dest.path(), &reg, &NO, &|_, _| {}).unwrap().bad.is_empty());
    assert_eq!(std::fs::read_dir(e.dest.path().join(".icopia/danados")).unwrap().count(), 1);
}

#[test]
fn damaged_mirror_file_is_found_and_copied_again() {
    let e = env();
    let reg = e.open();
    e.round(&reg);
    e.sync(&reg);
    corrupt(&layout::on_disk(e.mirror.path(), &paths(&reg)[0]));
    assert_eq!(e.sync(&reg).copied, 0, "same size: only a full check sees it");
    assert_eq!(mirror::verify_copy(e.dest.path(), &reg, e.mirror.path(), &NO, &|_, _| {}).unwrap().len(), 1);
    assert_eq!(e.sync(&reg).copied, 1);
    assert!(mirror::verify_copy(e.dest.path(), &reg, e.mirror.path(), &NO, &|_, _| {}).unwrap().is_empty());
}

#[test]
fn freed_file_lost_while_the_mirror_was_away_comes_back() {
    let e = env();
    let reg = e.open();
    e.round(&reg);
    e.sync(&reg);
    reg.lock().unwrap().mark_deleted("A1", "2026-01-01").unwrap();
    let p = reg.lock().unwrap().verified_parts().unwrap().into_iter().find(|p| p.asset_id == "A1").unwrap().path;
    std::fs::remove_file(layout::on_disk(e.dest.path(), &p)).unwrap();
    let r = audit::verify_all(e.dest.path(), &reg, &NO, &|_, _| {}).unwrap();
    assert_eq!(r.lost, vec![p.clone()]);
    e.sync(&reg);
    assert!(layout::on_disk(e.dest.path(), &p).is_file());
    assert_eq!(paths(&reg).len(), 4);
}

fn album(id: &str, name: &str, items: &[&str]) -> IcloudAlbum {
    IcloudAlbum { id: id.into(), name: name.into(), library: "PrimarySync".into(), items: items.iter().map(|s| s.to_string()).collect() }
}

#[test]
fn albums_follow_icloud_but_freed_items_keep_theirs() {
    let mut e = env();
    e.assets[0].favorite = true;
    let reg = e.open();
    e.round(&reg);
    let sync = |albums| {
        let mut s = FakeSource { albums, ..Default::default() };
        engine::sync_albums(e.dest.path(), &reg, &mut s, 0);
        reg.lock().unwrap().albums().unwrap()
    };
    let first = vec![album("X", "Family", &["A1", "B2"]), album("Y", "Trips/Lisbon", &["C3"])];
    assert_eq!(sync(Some(first.clone())), first);
    assert_eq!(sync(None), first, "a failure changes nothing");
    reg.lock().unwrap().mark_deleted("A1", "2026-01-01").unwrap();
    assert_eq!(sync(Some(vec![album("X", "Family 2", &["C3"])])), vec![album("X", "Family 2", &["A1", "C3"])]);
    let g = |q: GalleryQuery| reg.lock().unwrap().gallery(&q).unwrap().into_iter().map(|i| i.asset_id).collect::<Vec<_>>();
    assert_eq!(g(GalleryQuery { text: Some("family".into()), ..Default::default() }), ["A1", "C3"]);
    assert_eq!(g(GalleryQuery { favorites: true, ..Default::default() }), ["A1"]);
    assert_eq!(g(GalleryQuery { text: Some("%".into()), ..Default::default() }), [""; 0]);
    assert_eq!(g(GalleryQuery { ids: Some(vec!["B2".into()]), ..Default::default() }), ["B2"]);
    assert_eq!(g(GalleryQuery { date: Some("2020-05".into()), ..Default::default() }).len(), 3);
    assert_eq!(g(GalleryQuery { date: Some("2021".into()), ..Default::default() }).len(), 0);
    assert_eq!(reg.lock().unwrap().gallery_months().unwrap(), [("2020-05".to_string(), 3)]);
}

#[test]
fn hidden_photos_stay_out_of_the_gallery() {
    let mut e = env();
    e.assets[0].hidden = true;
    let reg = e.open();
    assert!(!reg.lock().unwrap().has_hidden().unwrap(), "nothing saved yet");
    e.round(&reg);
    let reg = reg.lock().unwrap();
    let ids = |q: GalleryQuery| reg.gallery(&q).unwrap().into_iter().map(|i| (i.asset_id, i.hidden)).collect::<Vec<_>>();
    let no = |id: &str| (id.to_string(), false);
    let a1 = ("A1".to_string(), true);
    assert!(reg.has_hidden().unwrap());
    assert!(!ids(GalleryQuery::default()).contains(&a1));
    assert_eq!(ids(GalleryQuery::default()).len(), 2);
    assert_eq!(ids(GalleryQuery { hidden: true, ..Default::default() }), std::slice::from_ref(&a1));
    // A review lists everything that would be freed, marked so that it can be covered.
    let mut review = ids(GalleryQuery { ids: Some(vec!["A1".into(), "B2".into()]), ..Default::default() });
    review.sort();
    assert_eq!(review, [a1, no("B2")]);
    assert_eq!(reg.gallery_months().unwrap(), [("2020-05".to_string(), 2)]);
}

/// Backs up, frees one item, saves the catalog, and loses the registry.
fn lose_registry(e: &Env, damage: bool) {
    {
        let reg = e.open();
        e.round(&reg);
        let mut r = reg.lock().unwrap();
        r.save_album(&album("X", "Family", &["A1"])).unwrap();
        r.mark_deleted_at("A1", "2026-01-01", Some("s1")).unwrap();
        assert!(catalog::save(e.dest.path(), &mut r).unwrap());
        assert!(!catalog::save(e.dest.path(), &mut r).unwrap(), "unchanged: not written again");
    }
    let db = recover::db_path(e.dest.path());
    for ext in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", db.display()));
    }
    if damage {
        std::fs::write(&db, vec![7u8; 9000]).unwrap();
    } else {
        std::fs::remove_file(&db).unwrap();
    }
}

#[test]
fn rebuilds_a_damaged_registry_from_the_catalog_without_downloading() {
    let mut e = env();
    lose_registry(&e, true);
    let before = e.server.total_requests();
    let (reg, r) = recover::open(e.dest.path(), None).unwrap();
    let r = r.unwrap();
    assert_eq!((r.was_damaged, r.items, r.missing), (true, 3, 0));
    assert!(std::fs::read_dir(e.dest.path().join(".icopia")).unwrap().flatten().any(|f| f.file_name().to_string_lossy().starts_with("registro.danado-")));
    assert_eq!(reg.session_ids("s1").unwrap(), ["A1"], "the release can still be undone");
    assert_eq!(reg.albums().unwrap(), [album("X", "Family", &["A1"])]);
    let reg = Mutex::new(reg);
    e.assets.remove(0);
    let round = e.round(&reg);
    assert_eq!((round.downloaded, e.server.total_requests()), (0, before));
    // Proven by its SHA-256: it can be freed as before.
    assert_eq!(e.plan(&reg, &SecondCopy::Optional).unwrap().ready.len(), 2);
    drop(reg);
    assert!(recover::open(e.dest.path(), None).unwrap().1.is_none(), "only once");
}

#[test]
fn missing_catalog_falls_back_to_the_daily_copy() {
    let e = env();
    {
        let reg = e.open();
        e.round(&reg);
        assert!(recover::daily_backup(e.dest.path(), &reg.lock().unwrap()).unwrap());
        assert!(!recover::daily_backup(e.dest.path(), &reg.lock().unwrap()).unwrap());
    }
    std::fs::write(recover::db_path(e.dest.path()), b"not a database, not a database").unwrap();
    std::fs::write(e.dest.path().join(catalog::FILE), b"{broken").unwrap();
    let (_, r) = recover::open(e.dest.path(), None).unwrap();
    assert_eq!(r.unwrap().items, 3);
}

#[test]
fn new_disk_is_filled_from_the_mirror() {
    let mut e = env();
    {
        let reg = e.open();
        e.round(&reg);
        reg.lock().unwrap().mark_deleted("A1", "2026-01-01").unwrap();
        catalog::save(e.dest.path(), &mut reg.lock().unwrap()).unwrap();
        e.sync(&reg);
    }
    let requests = e.server.total_requests();
    e.dest = tempfile::tempdir().unwrap();
    e.assets.remove(0);
    let (reg, r) = recover::open(e.dest.path(), Some(e.mirror.path())).unwrap();
    let r = r.unwrap();
    assert_eq!((r.items, r.repaired, r.missing), (3, 4, 0));
    let reg = Mutex::new(reg);
    e.round(&reg);
    assert_eq!(e.server.total_requests(), requests);
    assert_eq!(audit::verify_all(e.dest.path(), &reg, &NO, &|_, _| {}).unwrap().bad, []);
}

#[test]
fn without_any_index_files_are_matched_but_not_released_until_compared() {
    let e = env();
    e.round(&e.open());
    std::fs::remove_dir_all(e.dest.path().join(".icopia")).unwrap();
    std::fs::write(e.dest.path().join("2020/2020-05/scan.jpg"), jpeg(900)).unwrap();
    std::fs::write(e.dest.path().join("2020/2020-05/notes.txt"), b"hello").unwrap();
    let requests = e.server.total_requests();
    let (reg, r) = recover::open(e.dest.path(), None).unwrap();
    assert!(r.is_none());
    let reg = Mutex::new(reg);
    let round = e.round(&reg);
    assert_eq!((round.downloaded, e.server.total_requests()), (0, requests));
    assert_eq!(reg.lock().unwrap().unproven_count().unwrap(), 4);
    let all = reg.lock().unwrap().gallery(&GalleryQuery::default()).unwrap();
    assert_eq!(all.iter().filter(|i| i.asset_id.starts_with("local:")).count(), 1, "the user's own photo is registered; the text file is not");
    assert!(e.plan(&reg, &SecondCopy::Optional).unwrap().ready.is_empty());
    assert!(reg.lock().unwrap().release_inventory().unwrap().iter().all(|r| !r.complete));
    // Compared by downloading again: now it can be freed.
    assert_eq!(reg.lock().unwrap().redownload_unproven().unwrap(), 4);
    assert_eq!(e.round(&reg).downloaded, 4);
    assert_eq!(e.plan(&reg, &SecondCopy::Optional).unwrap().ready.len(), 3);
    assert_eq!(std::fs::read_dir(e.dest.path().join("2020/2020-05")).unwrap().count(), 6, "no duplicates");
}

#[test]
fn ambiguous_files_are_not_guessed() {
    let mut e = env();
    // Same name, month, and size as C3: impossible to tell which one the file belongs to.
    e.assets[1].parts.truncate(1);
    let twin = e.assets[2].clone();
    e.assets[1].parts = twin.parts;
    let folder = e.dest.path().join("2020/2020-05");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("IMG_2.JPG"), jpeg(4100)).unwrap();
    let (reg, _) = recover::open(e.dest.path(), None).unwrap();
    assert_eq!(e.round(&Mutex::new(reg)).downloaded, 3);
}

#[test]
fn catalog_cannot_point_outside_its_folder() {
    let json = |path: &str| {
        format!(r#"{{"version":1,"items":[{{"id":"Z","name":"n","date":"{OLD}","library":"PrimarySync","files":[{{"kind":"original","path":"{path}","size":1,"extension":"JPG","sha256":"{}"}}]}}]}}"#, "0".repeat(64))
    };
    let import = |path: &str| {
        let c: Catalog = serde_json::from_str(&json(path)).unwrap();
        c.import(&mut Registry::in_memory().unwrap()).unwrap()
    };
    assert_eq!(import("2020/2020-05/a.JPG"), 1);
    for bad in ["../a.JPG", "/a.JPG", "C:/a.JPG", "2020//a.JPG", ""] {
        assert_eq!(import(bad), 0, "{bad}");
    }
}

#[test]
fn hidden_photos_stay_in_icloud_when_the_user_says_so() {
    let mut e = env();
    e.assets[1].hidden = true;
    let reg = e.open();
    e.round(&reg);
    let plan = |keep_hidden| {
        let rules = Rules { second: SecondCopy::Optional, keep_hidden };
        release::prepare_with_copies(e.dest.path(), &reg, &Criteria::KeepDays(30), engine::now(), &rules, &|_, _| {}, &NO).unwrap()
    };
    let ids = |p: &release::ReleasePlan| p.ready.iter().map(|c| c.asset_id.clone()).collect::<Vec<_>>();
    let all = plan(false);
    assert_eq!((all.ready.len(), all.kept_hidden), (3, 0));
    let kept = plan(true);
    assert!(!ids(&kept).contains(&"B2".to_string()));
    assert_eq!((kept.ready.len(), kept.kept_hidden, kept.unverified), (2, 1, 0));
    // What the app announces beforehand is the same.
    let count = |free_hidden| {
        let cfg = icopia::config::Config { free_hidden, ..Default::default() };
        reg.lock().unwrap().release_inventory_for(&cfg).unwrap().len()
    };
    assert_eq!((count(true), count(false)), (3, 2));
}
