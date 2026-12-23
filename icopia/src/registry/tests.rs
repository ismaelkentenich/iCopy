use super::*;
use crate::model::{IcloudAsset, IcloudPart, PartKind};
use PartKind::*;

const AUG: &str = "2026-08-10T19:37:18-04:00";
const OLD: &str = "2025-01-10T10:00:00-05:00";

fn asset(id: &str, lib: &str, date: &str, parts: &[(PartKind, u64)]) -> IcloudAsset {
    IcloudAsset {
        id: id.into(),
        library: lib.into(),
        base_name: format!("IMG_{id}"),
        date: date.into(),
        added_date: None,
        releasable: true,
        favorite: false,
        hidden: false,
        parts: parts
            .iter()
            .map(|(t, n)| IcloudPart { kind: *t, size: *n, url: format!("http://x/{id}/{}", t.as_str()), extension: "HEIC".into(), checksum: "c".into() })
            .collect(),
    }
}

fn list_all(r: &mut Registry, assets: &[IcloudAsset], mark: i64) {
    for a in assets {
        r.upsert_asset(a, mark).unwrap();
    }
    r.save_list_mark(mark).unwrap();
}

#[test]
fn hidden_photos_left_out_are_not_pending_but_saved_ones_count() {
    use crate::config::MediaFilter::All;
    let mut r = Registry::in_memory().unwrap();
    let d = "2020-05-10T12:00:00-03:00";
    let mut assets = vec![asset("A", "PrimarySync", d, &[(PartKind::Original, 10)]), asset("H", "PrimarySync", d, &[(PartKind::Original, 100)]), asset("S", "PrimarySync", d, &[(PartKind::Original, 1000)])];
    assets[1].hidden = true;
    assets[2].hidden = true;
    list_all(&mut r, &assets, 7);
    mark_copied(&mut r, "S", PartKind::Original);
    for _ in 0..20 {
        r.record_failure("H", PartKind::Original, "x", 1).unwrap();
    }
    let seen = |r: &Registry| {
        let ids: Vec<String> = r.pending_parts(1 << 40, None).unwrap().into_iter().map(|p| p.asset_id).collect();
        assert_eq!(r.pending_parts_stats(1 << 40, None, None, All).unwrap().0, ids.len());
        let p = r.progress().unwrap();
        let months = r.available_periods().unwrap();
        (ids, (p.verified, p.parts, p.with_error, p.total_bytes), (months[0].total, months[0].pending))
    };
    let before = seen(&r);
    assert_eq!(before, (vec!["A".to_string(), "H".into()], (1, 3, 1, 1110), (3, 2)));
    r.set_skip_hidden(true).unwrap();
    r.set_skip_hidden(true).unwrap();
    assert_eq!(seen(&r), (vec!["A".to_string()], (1, 2, 0, 1010), (2, 1)));
    assert_eq!(r.unverified_parts().unwrap().len(), 2, "recovery still recognizes their files");
    assert_eq!(r.saved_and_deleted().unwrap(), (1, 0));
    r.set_skip_hidden(false).unwrap();
    assert_eq!(seen(&r), before, "turning it on again brings them back");
}

fn mark_copied(r: &mut Registry, id: &str, kind: PartKind) {
    r.assign_path(id, kind, &format!(r"x\{id}.{}", kind.as_str())).unwrap();
    r.mark_verified(id, kind, "sha").unwrap();
}

#[test]
fn upsert_creates_pending_parts() {
    let mut r = Registry::in_memory().unwrap();
    list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Original, 10), (Live, 5)])], 100);
    let p = r.pending_parts(1000, None).unwrap();
    assert_eq!(p.len(), 2);
    assert_eq!(p[0].kind, Original);
    assert_eq!(p[0].path, None);
    assert_eq!(p[0].size, 10);
}

#[test]
fn relist_without_changes_keeps_verified() {
    let mut r = Registry::in_memory().unwrap();
    let a = asset("A1", "PrimarySync", AUG, &[(Original, 10)]);
    list_all(&mut r, std::slice::from_ref(&a), 100);
    mark_copied(&mut r, "A1", Original);
    list_all(&mut r, &[a], 200);
    assert!(r.pending_parts(1000, None).unwrap().is_empty());
    assert_eq!(r.verified_parts().unwrap()[0].sha256, "sha");
}

#[test]
fn size_change_returns_to_pending() {
    let mut r = Registry::in_memory().unwrap();
    list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Edited, 10)])], 100);
    mark_copied(&mut r, "A1", Edited);
    list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Edited, 11)])], 200);
    let p = r.pending_parts(1000, None).unwrap();
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].size, 11);
}

#[test]
fn checksum_change_with_same_size_returns_to_pending() {
    let mut r = Registry::in_memory().unwrap();
    list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Edited, 10)])], 100);
    mark_copied(&mut r, "A1", Edited);
    let mut other = asset("A1", "PrimarySync", AUG, &[(Edited, 10)]);
    other.parts[0].checksum = "other".into();
    list_all(&mut r, &[other], 200);
    let p = r.pending_parts(1000, None).unwrap();
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].checksum, "other");
    assert!(r.verified_parts().unwrap().is_empty());
}

#[test]
fn items_no_longer_in_icloud_are_not_attempted() {
    let mut r = Registry::in_memory().unwrap();
    list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Original, 10)])], 100);
    list_all(&mut r, &[asset("A2", "PrimarySync", AUG, &[(Original, 10)])], 200);
    let p = r.pending_parts(1000, None).unwrap();
    assert_eq!(p.iter().map(|t| t.asset_id.as_str()).collect::<Vec<_>>(), vec!["A2"]);
}

#[test]
fn failures_with_exponential_backoff_and_error_after_10() {
    let mut r = Registry::in_memory().unwrap();
    list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Original, 10)])], 100);
    r.record_failure("A1", Original, "cut", 1000).unwrap();
    assert!(r.pending_parts(1000, None).unwrap().is_empty());
    assert_eq!(r.pending_parts(1005, None).unwrap().len(), 1);
    assert_eq!(r.next_retry(None).unwrap(), Some(1005));
    for _ in 0..9 {
        r.record_failure("A1", Original, "cut", 1000).unwrap();
    }
    assert_eq!(r.summary().unwrap().with_error, 1);
    assert_eq!(retry_backoff(10), ("error", 6 * 3600));
    r.retry_now().unwrap();
    assert_eq!(r.pending_parts(1000, None).unwrap().len(), 1);
}

#[test]
fn relist_forgives_expired_link_failures() {
    let mut r = Registry::in_memory().unwrap();
    list_all(&mut r, &[
        asset("A1", "PrimarySync", AUG, &[(Original, 10)]),
        asset("A2", "PrimarySync", AUG, &[(Original, 10)]),
        asset("A3", "PrimarySync", AUG, &[(Original, 10)]),
    ], 100);
    for _ in 0..10 {
        r.record_failure("A1", Original, "download link expired (HTTP 410)", 1000).unwrap();
    }
    r.record_failure("A2", Original, "download link expired (HTTP 403)", 1000).unwrap();
    r.record_failure("A3", Original, "network error: cut", 1000).unwrap();
    assert_eq!(r.summary().unwrap().with_error, 1);
    list_all(&mut r, &[
        asset("A1", "PrimarySync", AUG, &[(Original, 10)]),
        asset("A2", "PrimarySync", AUG, &[(Original, 10)]),
        asset("A3", "PrimarySync", AUG, &[(Original, 10)]),
    ], 200);
    let ids: Vec<_> = r.pending_parts(1000, None).unwrap().into_iter().map(|t| t.asset_id).collect();
    assert_eq!(ids, vec!["A1", "A2"], "expired ones return immediately; real failure still waits");
    assert_eq!(r.summary().unwrap().with_error, 0);
    assert_eq!(r.errors(10).unwrap(), vec!["IMG_A3 (original): network error: cut"]);
    r.record_failure("A1", Original, "cut", 1000).unwrap();
    assert_eq!(r.pending_parts(1005, None).unwrap().len(), 3);
}

#[test]
fn relist_forgives_legacy_jpeg_missing_eoi_false_failure() {
    let mut r = Registry::in_memory().unwrap();
    let a = || vec![asset("A1", "PrimarySync", AUG, &[(Original, 10)]), asset("A2", "PrimarySync", AUG, &[(Original, 10)])];
    list_all(&mut r, &a(), 100);
    for _ in 0..10 {
        r.record_failure("A1", Original, "verificación: archivo incompleto o dañado: JPEG sin marcador de fin", 1000).unwrap();
    }
    r.record_failure("A2", Original, "network error: cut", 1000).unwrap();
    assert!(r.pending_parts(1000, None).unwrap().is_empty());
    list_all(&mut r, &a(), 200);
    let ids: Vec<_> = r.pending_parts(1000, None).unwrap().into_iter().map(|t| t.asset_id).collect();
    assert_eq!(ids, vec!["A1"]);
    assert_eq!(r.summary().unwrap().with_error, 0);
}

#[test]
fn relist_forgives_structure_failures_for_double_download() {
    let mut r = Registry::in_memory().unwrap();
    let ids = ["A1", "A2", "A3", "A4"];
    let a = || ids.iter().map(|i| asset(i, "PrimarySync", AUG, &[(Original, 10)])).collect::<Vec<_>>();
    list_all(&mut r, &a(), 100);
    for _ in 0..10 {
        r.record_failure("A1", Original, "verification: incomplete or damaged file: JPEG truncated before end marker", 1000).unwrap();
    }
    r.record_failure("A2", Original, "verification: incomplete or damaged file: PNG missing final IEND chunk", 1000).unwrap();
    r.record_failure("A3", Original, "verificación: archivo incompleto o dañado: JPEG sin marcador de fin", 1000).unwrap();
    r.record_failure("A4", Original, "the two downloads do not match", 1000).unwrap();
    list_all(&mut r, &a(), 200);
    let pend: Vec<_> = r.pending_parts(1000, None).unwrap().into_iter().map(|t| t.asset_id).collect();
    assert_eq!(pend, vec!["A1", "A2", "A3"], "mismatch failure keeps its backoff");
    assert_eq!(r.summary().unwrap().with_error, 0);
    assert_eq!(r.errors(10).unwrap(), vec!["IMG_A4 (original): the two downloads do not match"]);
}

#[test]
fn atypical_flag_saved_and_cleared_on_content_change() {
    let mut r = Registry::in_memory().unwrap();
    list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Original, 10)])], 100);
    r.record_pending_sha("A1", Original, "abc", true).unwrap();
    assert!(r.pending_parts(1000, None).unwrap()[0].atypical_structure);
    r.assign_path("A1", Original, "x").unwrap();
    r.mark_verified_with("A1", Original, "abc", true).unwrap();
    assert!(r.verified_parts().unwrap()[0].atypical_structure);
    assert_eq!(r.summary().unwrap().atypical_structure, 1);
    list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Original, 10)])], 200);
    assert!(r.verified_parts().unwrap()[0].atypical_structure, "relisting without changes preserves it");
    list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Original, 11)])], 300);
    assert!(!r.pending_parts(1000, None).unwrap()[0].atypical_structure);
    r.mark_verified("A1", Original, "def").unwrap();
    assert_eq!(r.summary().unwrap().atypical_structure, 0);
}

#[test]
fn update_links_does_not_change_mark_or_create_anything() {
    let mut r = Registry::in_memory().unwrap();
    let a = asset("A1", "PrimarySync", "2026-08-10T19:37:18-04:00", &[(Original, 10)]);
    list_all(&mut r, std::slice::from_ref(&a), 1000);
    r.record_failure("A1", Original, "download link expired (HTTP 410)", 1000).unwrap();
    let mut updated = a.clone();
    updated.parts[0].url = "http://x/new?e=99".into();
    // A new part or unknown asset is not registered here (full listing only).
    updated.parts.push(IcloudPart { kind: Live, size: 5, url: "u".into(), extension: "MOV".into(), checksum: "c".into() });
    r.update_links(&updated).unwrap();
    let mut other = asset("B1", "PrimarySync", "2026-08-10T19:37:18-04:00", &[(Original, 10)]);
    other.parts[0].url = "http://x/b".into();
    r.update_links(&other).unwrap();
    assert_eq!(r.last_listing_assets().unwrap(), Some(1), "mark remains the listing one");
    let p = r.pending_parts(1000, None).unwrap();
    assert_eq!(p.len(), 1, "expired-link failure is forgiven and no new parts appear");
    assert_eq!(p[0].url, "http://x/new?e=99");
    assert_eq!(r.jobs_for("A1").unwrap(), p);
    assert!(r.jobs_for("B1").unwrap().is_empty());
    let seen: i64 = r.con.query_row("SELECT visto_en_lista FROM assets WHERE id = 'A1'", [], |f| f.get(0)).unwrap();
    assert_eq!(seen, 1000);
}

#[test]
fn filter_by_month() {
    let mut r = Registry::in_memory().unwrap();
    list_all(&mut r, &[
        asset("A1", "PrimarySync", AUG, &[(Original, 10)]),
        asset("A2", "PrimarySync", "2026-09-02T10:00:00-04:00", &[(Original, 10)]),
    ], 100);
    let p = r.pending_parts(1000, Some("2026-08")).unwrap();
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].asset_id, "A1");
}

#[test]
fn path_taken_is_case_insensitive() {
    let mut r = Registry::in_memory().unwrap();
    list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Original, 10)])], 100);
    r.assign_path("A1", Original, r"2026\2026-08\IMG_A1.HEIC").unwrap();
    assert!(r.path_taken(r"2026\2026-08\img_a1.heic").unwrap());
    assert!(!r.path_taken(r"2026\2026-08\other.heic").unwrap());
}

#[test]
fn release_candidates_applies_rules() {
    let mut r = Registry::in_memory().unwrap();
    list_all(&mut r, &[asset("A5", "PrimarySync", OLD, &[(Original, 1)])], 100);
    mark_copied(&mut r, "A5", Original);
    list_all(&mut r, &[
        asset("A1", "PrimarySync", OLD, &[(Original, 1), (Live, 1)]),
        asset("A2", "SharedSync-1", OLD, &[(Original, 1)]),
        asset("A3", "PrimarySync", OLD, &[(Original, 1), (Live, 1)]),
        asset("A4", "PrimarySync", AUG, &[(Original, 1)]),
    ], 200);
    for (id, t) in [("A1", Original), ("A1", Live), ("A2", Original), ("A3", Original), ("A4", Original)] {
        mark_copied(&mut r, id, t);
    }
    let cutoff = chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z").unwrap().timestamp();
    let c = r.release_candidates(200, cutoff).unwrap();
    assert_eq!(c.candidates.iter().map(|c| c.asset_id.as_str()).collect::<Vec<_>>(), vec!["A1"]);
    assert_eq!(c.candidates[0].parts.len(), 2);
    assert_eq!(c.unverified, 1); // A3: missing Live
    assert_eq!(c.non_releasable, 0);
    r.mark_deleted("A1", "2026-11-07T10:00:00-05:00").unwrap();
    assert!(r.release_candidates(200, cutoff).unwrap().candidates.is_empty());
}

#[test]
fn candidates_by_years_and_inventory_match_selection() {
    use crate::criteria::{select, Criteria};
    let mut r = Registry::in_memory().unwrap();
    list_all(&mut r, &[
        asset("A1", "PrimarySync", "2023-05-01T10:00:00-04:00", &[(Original, 5)]),
        asset("A2", "PrimarySync", "2024-05-01T10:00:00-04:00", &[(Original, 7), (Live, 1)]),
        asset("A3", "PrimarySync", "2024-12-31T23:30:00-05:00", &[(Original, 2)]),
        asset("C1", "SharedSync-1", "2024-05-01T10:00:00-04:00", &[(Original, 1)]),
        asset("A4", "PrimarySync", "2024-06-01T10:00:00-04:00", &[(Original, 1)]),
    ], 100);
    for (id, t) in [("A1", Original), ("A2", Original), ("A2", Live), ("A3", Original), ("C1", Original)] {
        mark_copied(&mut r, id, t);
    }
    let now = chrono::DateTime::parse_from_rfc3339("2026-11-07T00:00:00Z").unwrap().timestamp();
    let c = Criteria::Years([2024].into_iter().collect());
    let cand = r.release_candidates_in(100, c.cutoff(now), c.years()).unwrap();
    assert_eq!(cand.candidates.iter().map(|c| c.asset_id.as_str()).collect::<Vec<_>>(), vec!["A2", "A3"], "local capture year");
    assert_eq!(cand.unverified, 1); // A4
    let inv = r.release_inventory().unwrap();
    assert_eq!(inv.len(), 5);
    let s = select(&inv, &c, now);
    assert_eq!((s.items, s.bytes, s.not_copied, s.shared), (2, 10, 1, 1));
    let all = Criteria::KeepDays(30);
    let cand = r.release_candidates_in(100, all.cutoff(now), all.years()).unwrap();
    assert_eq!(cand.candidates.len() as u64, select(&inv, &all, now).items);
    // Delete sessions: last one, its ids, and restore.
    r.mark_deleted_at("A1", "2026-11-01T10:00:00-05:00", Some("s1")).unwrap();
    r.mark_deleted_at("A2", "2026-11-02T10:00:00-05:00", Some("s2")).unwrap();
    r.mark_deleted_at("A3", "2026-11-02T10:00:01-05:00", Some("s2")).unwrap();
    assert_eq!(r.last_delete_session().unwrap().as_deref(), Some("s2"));
    assert_eq!(r.session_ids("s2").unwrap(), vec!["A2", "A3"]);
    r.mark_restored("A2").unwrap();
    assert_eq!(r.session_ids("s2").unwrap(), vec!["A3"]);
    assert_eq!(r.release_inventory().unwrap().len(), 3, "restored returns to inventory");
}

#[test]
fn non_releasable_are_never_candidates() {
    let mut r = Registry::in_memory().unwrap();
    let mut a = asset("A1", "PrimarySync", OLD, &[(Original, 1)]);
    a.releasable = false;
    let b = asset("A2", "PrimarySync", OLD, &[(Original, 1), (Alternative, 1)]);
    list_all(&mut r, &[a, b], 100);
    for (id, t) in [("A1", Original), ("A2", Original), ("A2", Alternative)] {
        mark_copied(&mut r, id, t);
    }
    let cutoff = chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z").unwrap().timestamp();
    let c = r.release_candidates(100, cutoff).unwrap();
    assert_eq!(c.candidates.iter().map(|c| c.asset_id.as_str()).collect::<Vec<_>>(), vec!["A2"]);
    assert_eq!(c.candidates[0].parts.len(), 2);
    assert_eq!((c.unverified, c.non_releasable), (0, 1));
}

#[test]
fn recently_added_is_kept_even_if_photo_is_old() {
    let mut r = Registry::in_memory().unwrap();
    let mut a = asset("A1", "PrimarySync", OLD, &[(Original, 1)]);
    a.added_date = Some("2026-10-01T10:00:00-04:00".into());
    let b = asset("A2", "PrimarySync", OLD, &[(Original, 1)]);
    let mut c = asset("A3", "PrimarySync", OLD, &[(Original, 1)]);
    c.added_date = Some("2024-01-01T10:00:00-05:00".into()); // before capture: capture wins
    list_all(&mut r, &[a, b, c], 100);
    for id in ["A1", "A2", "A3"] {
        mark_copied(&mut r, id, Original);
    }
    let cutoff = chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z").unwrap().timestamp();
    let c = r.release_candidates(100, cutoff).unwrap();
    assert_eq!(c.candidates.iter().map(|c| c.asset_id.as_str()).collect::<Vec<_>>(), vec!["A2", "A3"]);
}

#[test]
fn pending_parts_order() {
    let mut r = Registry::in_memory().unwrap();
    list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Edited, 1), (Alternative, 1), (Live, 1), (Original, 1)])], 100);
    let kinds: Vec<_> = r.pending_parts(1000, None).unwrap().iter().map(|t| t.kind).collect();
    assert_eq!(kinds, vec![Original, Live, Alternative, Edited]);
}

#[test]
fn migrates_legacy_db_without_pending_sha() {
    let con = Connection::open_in_memory().unwrap();
    let old = SCHEMA.replace("  sha_pendiente TEXT,\n  estructura_atipica INTEGER NOT NULL DEFAULT 0,\n", "")
        .replace("borrado_icloud TEXT,\n  liberable INTEGER NOT NULL DEFAULT 1,\n  agregado_unix INTEGER", "borrado_icloud TEXT");
    con.execute_batch(&old).unwrap();
    assert!(con.prepare("SELECT sha_pendiente FROM partes").is_err());
    assert!(con.prepare("SELECT liberable FROM assets").is_err());
    assert!(con.prepare("SELECT agregado_unix FROM assets").is_err());
    assert!(con.prepare("SELECT estructura_atipica FROM partes").is_err());
    con.execute_batch("INSERT INTO assets(id, biblioteca, nombre_base, fecha, fecha_unix, mes, visto_en_lista) VALUES('A1', 'PrimarySync', 'IMG', 'f', 0, 'm', 1);
       INSERT INTO partes(asset_id, tipo, extension, tamano, checksum_apple, url, ruta, estado, sha256) VALUES('A1', 'original', 'JPG', 1, 'c', 'u', 'r', 'verificado', 's');").unwrap();
    let r = Registry::with_schema(con).unwrap();
    assert!(r.con.prepare("SELECT sha_pendiente FROM partes").is_ok());
    assert!(r.con.prepare("SELECT liberable, agregado_unix FROM assets").is_ok());
    let p = r.verified_parts().unwrap();
    assert!(!p[0].atypical_structure, "already verified stays standard");
    assert_eq!(r.summary().unwrap().atypical_structure, 0);
    // Idempotent.
    let r = Registry::with_schema(r.con).unwrap();
    assert_eq!(r.verified_parts().unwrap().len(), 1);
}

#[test]
fn parts_registered_under_both_names_are_merged() {
    let part = |r: &Registry, kind: &str, state: &str, path: &str| {
        r.con.execute("INSERT INTO partes(asset_id, tipo, extension, tamano, checksum_apple, url, ruta, ruta_clave, estado, sha256)
            VALUES('A1', ?1, 'JPG', 10, 'c', 'u', ?2, ?2, ?3, 's')", params![kind, path, state]).unwrap();
    };
    for (old, new, stays) in [("verificado", "pendiente", "old"), ("verificado", "verificado", "new"), ("error", "pendiente", "new")] {
        let mut r = Registry::in_memory().unwrap();
        list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Original, 10)])], 100);
        for (o, n) in [("editada", "edited"), ("alternativa", "alternative")] {
            part(&r, o, old, &format!("{o}-old"));
            part(&r, n, new, &format!("{n}-new"));
        }
        r.con.execute_batch("PRAGMA user_version = 0").unwrap();
        let r = Registry::with_schema(r.con).unwrap();
        let mut st = r.con.prepare("SELECT tipo, ruta FROM partes WHERE tipo <> 'original' ORDER BY tipo").unwrap();
        let rows: Vec<(String, String)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect();
        assert_eq!(rows.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["alternative", "edited"]);
        assert!(rows.iter().all(|x| x.1.ends_with(stays)), "{old}/{new}: {rows:?}");
        let (p, s) = (r.progress().unwrap(), r.summary().unwrap());
        assert_eq!((p.parts, p.verified, p.verified_bytes), (s.parts, s.verified, s.verified_bytes));
    }
}

#[test]
fn pending_sha_cleared_on_verify() {
    let mut r = Registry::in_memory().unwrap();
    list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Original, 10)])], 100);
    r.record_pending_sha("A1", Original, "abc", false).unwrap();
    assert_eq!(r.pending_parts(1000, None).unwrap()[0].pending_sha.as_deref(), Some("abc"));
    mark_copied(&mut r, "A1", Original);
    r.mark_for_redownload("A1", Original, "x").unwrap();
    assert_eq!(r.pending_parts(1000, None).unwrap()[0].pending_sha, None);
}

#[test]
fn meta_save_read_delete() {
    let mut r = Registry::in_memory().unwrap();
    assert_eq!(r.read_meta("x").unwrap(), None);
    r.save_meta("x", "1").unwrap();
    r.save_meta("x", "2").unwrap();
    assert_eq!(r.read_meta("x").unwrap().as_deref(), Some("2"));
    r.delete_meta("x").unwrap();
    assert_eq!(r.read_meta("x").unwrap(), None);
}

#[test]
fn summary_and_errors() {
    let mut r = Registry::in_memory().unwrap();
    list_all(&mut r, &[asset("A1", "PrimarySync", AUG, &[(Original, 10), (Live, 5)])], 100);
    mark_copied(&mut r, "A1", Original);
    r.record_failure("A1", Live, "HTTP 503", 1000).unwrap();
    let s = r.summary().unwrap();
    assert_eq!((s.assets, s.parts, s.verified, s.pending), (1, 2, 1, 1));
    assert_eq!((s.total_bytes, s.verified_bytes), (15, 10));
    let p = r.progress().unwrap();
    assert_eq!((p.parts, p.verified, p.with_error, p.total_bytes, p.verified_bytes), (2, 1, 0, 15, 10));
    assert_eq!(p.last_listing, r.list_mark().unwrap());
    assert_eq!(Registry::in_memory().unwrap().last_listing_assets().unwrap(), None);
    assert_eq!(r.last_listing_assets().unwrap(), Some(1));
    assert_eq!(r.errors(10).unwrap(), vec!["IMG_A1 (live): HTTP 503".to_string()]);
}

#[test]
fn target_bytes_and_media_candidates_match_selection() {
    use crate::criteria::{select, Criteria, ReleaseMedia};
    let mut r = Registry::in_memory().unwrap();
    let mut mov = asset("V1", "PrimarySync", "2024-02-01T10:00:00-05:00", &[(Original, 800)]);
    mov.parts[0].extension = "MOV".into();
    let p_old = asset("P1", "PrimarySync", "2022-05-01T10:00:00-04:00", &[(Original, 100)]);
    let p_mid = asset("P2", "PrimarySync", "2025-03-01T10:00:00-05:00", &[(Original, 300)]);
    list_all(&mut r, &[mov, p_old, p_mid], 100);
    for id in ["V1", "P1", "P2"] {
        mark_copied(&mut r, id, Original);
    }
    let now = chrono::DateTime::parse_from_rfc3339("2026-11-07T00:00:00Z").unwrap().timestamp();
    let inv = r.release_inventory().unwrap();

    let c_largest = Criteria::TargetBytes { bytes: 750, largest_first: true, media: ReleaseMedia::All };
    let rc = r.release_candidates_for(100, &c_largest, now).unwrap();
    assert_eq!(rc.candidates.iter().map(|c| c.asset_id.as_str()).collect::<Vec<_>>(), vec!["V1"]);
    assert_eq!(rc.candidates.len() as u64, select(&inv, &c_largest, now).items);

    let c_oldest = Criteria::TargetBytes { bytes: 750, largest_first: false, media: ReleaseMedia::All };
    let rc = r.release_candidates_for(100, &c_oldest, now).unwrap();
    assert_eq!(rc.candidates.iter().map(|c| c.asset_id.as_str()).collect::<Vec<_>>(), vec!["P1", "V1"]);
    assert_eq!(rc.candidates.len() as u64, select(&inv, &c_oldest, now).items);

    let c_photos = Criteria::PhotosOnly(30);
    let rc = r.release_candidates_for(100, &c_photos, now).unwrap();
    assert_eq!(rc.candidates.iter().map(|c| c.asset_id.as_str()).collect::<Vec<_>>(), vec!["P1", "P2"]);
    assert_eq!(rc.candidates.len() as u64, select(&inv, &c_photos, now).items);
}

#[test]
fn progress_cache_stays_exact_across_transitions() {
    let mut r = Registry::in_memory().unwrap();
    let assert_matches_summary = |r: &Registry| {
        let p = r.progress().unwrap();
        let s = r.summary().unwrap();
        assert_eq!(
            (p.parts, p.verified, p.with_error, p.total_bytes, p.verified_bytes),
            (s.parts, s.verified, s.with_error, s.total_bytes, s.verified_bytes)
        );
    };
    assert_matches_summary(&r);
    r.upsert_asset(&asset("A1", "PrimarySync", AUG, &[(Original, 100), (Live, 50)]), 1).unwrap();
    r.upsert_asset(&asset("A2", "PrimarySync", AUG, &[(Original, 200)]), 1).unwrap();
    assert_matches_summary(&r);

    r.mark_verified("A1", Original, "sha1").unwrap();
    assert_matches_summary(&r);

    // Push A1/Live to 'error' state (10 consecutive failures).
    for i in 0..10 {
        r.record_failure("A1", Live, "HTTP 500", 1000 + i).unwrap();
    }
    assert_eq!(r.progress().unwrap().with_error, 1);
    assert_matches_summary(&r);

    // Size change on verified part resets it to pending and updates total_bytes & verified_bytes.
    r.upsert_asset(&asset("A1", "PrimarySync", AUG, &[(Original, 180), (Live, 50)]), 2).unwrap();
    assert_eq!(r.progress().unwrap().verified, 0);
    assert_eq!(r.progress().unwrap().total_bytes, 430);
    assert_matches_summary(&r);

    // Mark verified again, then delete a part to exercise AFTER DELETE trigger.
    r.mark_verified("A2", Original, "sha2").unwrap();
    assert_matches_summary(&r);
    r.con.execute("DELETE FROM partes WHERE asset_id = 'A2'", []).unwrap();
    assert_matches_summary(&r);
}
