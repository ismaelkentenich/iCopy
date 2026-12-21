mod common;
use common::*;
use icopia::download::{self, DownloadError};
use std::sync::atomic::AtomicBool;

const ID: &str = "id-1";

fn fetch(url: &str, part: &std::path::Path, size: u64) -> Result<(), DownloadError> {
    fetch_as(url, part, size, ID)
}

fn fetch_as(url: &str, part: &std::path::Path, size: u64, identity: &str) -> Result<(), DownloadError> {
    download::download(&download::client(), url, part, size, identity, &AtomicBool::new(false))
}

#[test]
fn complete_download() {
    let data = pattern(300_000);
    let s = server(vec![("/a", Behavior::Serve(data.clone()))]);
    let d = tempfile::tempdir().unwrap();
    let part = d.path().join("a.part");
    fetch(&s.url("/a"), &part, data.len() as u64).unwrap();
    assert_eq!(std::fs::read(&part).unwrap(), data);
}

#[test]
fn resumes_after_cut() {
    let data = pattern(3_000_000);
    let s = server(vec![("/a", Behavior::CutFirstTime { data: data.clone(), after: 1_000_000 })]);
    let d = tempfile::tempdir().unwrap();
    let part = d.path().join("a.part");
    assert!(matches!(fetch(&s.url("/a"), &part, data.len() as u64), Err(DownloadError::Transient(_))));
    let partial = std::fs::metadata(&part).unwrap().len();
    assert!(partial > 0 && partial < data.len() as u64, "partial = {partial}");
    fetch(&s.url("/a"), &part, data.len() as u64).unwrap();
    assert_eq!(std::fs::read(&part).unwrap(), data);
    assert_eq!(s.requests_to("/a")[1].range.as_deref(), Some(format!("bytes={partial}-").as_str()));
}

#[test]
fn expired_url() {
    let s = server(vec![("/a", Behavior::Status(403))]);
    let d = tempfile::tempdir().unwrap();
    assert_eq!(fetch(&s.url("/a"), &d.path().join("a.part"), 10), Err(DownloadError::UrlExpired(403)));
}

#[test]
fn server_error_is_transient() {
    let s = server(vec![("/a", Behavior::Status(503))]);
    let d = tempfile::tempdir().unwrap();
    assert!(matches!(fetch(&s.url("/a"), &d.path().join("a.part"), 10), Err(DownloadError::Transient(_))));
}

#[test]
fn oversized_part_is_discarded() {
    let data = pattern(1000);
    let s = server(vec![("/a", Behavior::Serve(data.clone()))]);
    let d = tempfile::tempdir().unwrap();
    let part = d.path().join("a.part");
    std::fs::write(&part, pattern(1500)).unwrap();
    fetch(&s.url("/a"), &part, 1000).unwrap();
    assert_eq!(std::fs::read(&part).unwrap(), data);
    assert_eq!(s.requests_to("/a")[0].range, None);
}

#[test]
fn already_complete_makes_no_requests() {
    let s = server(vec![]);
    let d = tempfile::tempdir().unwrap();
    let part = d.path().join("a.part");
    std::fs::write(&part, pattern(10)).unwrap();
    std::fs::write(download::meta_path(&part), format!("{ID}\n10\n")).unwrap();
    fetch(&s.url("/a"), &part, 10).unwrap();
    assert_eq!(s.total_requests(), 0);
}

#[test]
fn cancelled() {
    let data = pattern(1000);
    let s = server(vec![("/a", Behavior::Serve(data))]);
    let d = tempfile::tempdir().unwrap();
    let r = download::download(&download::client(), &s.url("/a"), &d.path().join("a.part"), 1000, ID, &AtomicBool::new(true));
    assert_eq!(r, Err(DownloadError::Cancelled));
}

#[test]
fn part_path_appends_suffix() {
    let p = download::part_path(std::path::Path::new(r"C:\x\IMG_1.HEIC"));
    assert_eq!(p, std::path::PathBuf::from(r"C:\x\IMG_1.HEIC.part"));
}

#[test]
fn part_with_different_content_is_discarded() {
    let data = pattern(3_000_000);
    let s = server(vec![("/a", Behavior::CutFirstTime { data: data.clone(), after: 1_000_000 })]);
    let d = tempfile::tempdir().unwrap();
    let part = d.path().join("a.part");
    assert!(fetch_as(&s.url("/a"), &part, data.len() as u64, "old").is_err());
    assert!(std::fs::metadata(&part).unwrap().len() > 0);
    fetch_as(&s.url("/a"), &part, data.len() as u64, "new").unwrap();
    assert_eq!(std::fs::read(&part).unwrap(), data);
    assert_eq!(s.requests_to("/a")[1].range, None, "do not resume a .part from different content");
    assert_eq!(std::fs::read_to_string(download::meta_path(&part)).unwrap().lines().next(), Some("new"));
}

#[test]
fn part_without_meta_is_discarded() {
    let data = pattern(1000);
    let s = server(vec![("/a", Behavior::Serve(data.clone()))]);
    let d = tempfile::tempdir().unwrap();
    let part = d.path().join("a.part");
    std::fs::write(&part, pattern(500)).unwrap();
    fetch(&s.url("/a"), &part, 1000).unwrap();
    assert_eq!(std::fs::read(&part).unwrap(), data);
    assert_eq!(s.requests_to("/a")[0].range, None);
}

#[test]
fn after_power_loss_only_synced_bytes_are_kept() {
    let data = pattern(1000);
    let s = server(vec![("/a", Behavior::Serve(data.clone()))]);
    let d = tempfile::tempdir().unwrap();
    let part = d.path().join("a.part");
    let mut with_zeros = data[..600].to_vec();
    with_zeros.extend(vec![0u8; 400]); // unsynced tail left as zeros after power cut
    std::fs::write(&part, &with_zeros).unwrap();
    std::fs::write(download::meta_path(&part), format!("{ID}\n600\n")).unwrap();
    fetch(&s.url("/a"), &part, 1000).unwrap();
    assert_eq!(s.requests_to("/a")[0].range.as_deref(), Some("bytes=600-"));
    assert_eq!(std::fs::read(&part).unwrap(), data);
}

#[test]
fn meta_without_synced_length_starts_from_zero() {
    let data = pattern(1000);
    let s = server(vec![("/a", Behavior::Serve(data.clone()))]);
    let d = tempfile::tempdir().unwrap();
    let part = d.path().join("a.part");
    std::fs::write(&part, vec![0u8; 700]).unwrap();
    std::fs::write(download::meta_path(&part), format!("{ID}\n")).unwrap();
    fetch(&s.url("/a"), &part, 1000).unwrap();
    assert_eq!(s.requests_to("/a")[0].range, None);
    assert_eq!(std::fs::read(&part).unwrap(), data);
}
