mod common;

use base64::{engine::general_purpose::STANDARD, Engine};
use common::{pattern, server, Behavior};
use icopia::updater::{check, download_with, download_with_key, public_key_of, sign, sign_package, Release};
use semver::Version;

const NAME: &str = "iCopy-Setup-9.9.9.exe";

fn key() -> String {
    let mut s = [0u8; 32];
    getrandom::getrandom(&mut s).unwrap();
    STANDARD.encode(s)
}

fn release(base: &common::Server) -> Release {
    Release {
        version: Version::parse("9.9.9").unwrap(),
        name: NAME.into(),
        package_url: base.url("/p.exe"),
        signature_url: base.url("/p.exe.sig2"),
    }
}

fn serve(data: Vec<u8>, sig: String) -> common::Server {
    server(vec![("/p.exe", Behavior::Serve(data)), ("/p.exe.sig2", Behavior::Serve(sig.into_bytes()))])
}

fn empty(dir: &std::path::Path) -> bool {
    std::fs::read_dir(dir).unwrap().count() == 0
}

#[test]
fn downloads_and_keeps_package_if_signature_is_valid() {
    let private = key();
    let data = pattern(5000);
    let srv = serve(data.clone(), sign_package(&private, NAME, &data).unwrap());
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("upd");
    let path = download_with_key(&reqwest::blocking::Client::new(), &release(&srv), &folder, &public_key_of(&private).unwrap()).unwrap();
    assert_eq!(path, folder.join(NAME));
    assert_eq!(std::fs::read(&path).unwrap(), data);
    assert!(std::fs::read_dir(&folder).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".part")));
}

#[test]
fn bad_signature_leaves_nothing() {
    let private = key();
    let srv = serve(pattern(5000), sign_package(&private, NAME, b"something else").unwrap());
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("upd");
    let r = download_with_key(&reqwest::blocking::Client::new(), &release(&srv), &folder, &public_key_of(&private).unwrap());
    assert!(r.is_err());
    assert!(empty(&folder), "no installable file left behind");
}

#[test]
fn v2_signature_for_another_name_leaves_nothing() {
    // An authentic older installer served as 9.9.9: its signature is for a different filename.
    let private = key();
    let data = pattern(5000);
    let srv = serve(data.clone(), sign_package(&private, "iCopy-Setup-0.2.0.exe", &data).unwrap());
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("upd");
    let r = download_with_key(&reqwest::blocking::Client::new(), &release(&srv), &folder, &public_key_of(&private).unwrap());
    assert!(r.is_err());
    assert!(empty(&folder));
}

#[test]
fn v1_signature_is_not_enough() {
    let private = key();
    let data = pattern(5000);
    let srv = serve(data.clone(), sign(&private, &data).unwrap());
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("upd");
    let r = download_with_key(&reqwest::blocking::Client::new(), &release(&srv), &folder, &public_key_of(&private).unwrap());
    assert!(r.is_err());
    assert!(empty(&folder));
}

#[test]
fn oversized_package_is_rejected() {
    let private = key();
    let data = pattern(5000);
    let srv = serve(data.clone(), sign_package(&private, NAME, &data).unwrap());
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("upd");
    let r = download_with(&reqwest::blocking::Client::new(), &release(&srv), &folder, &public_key_of(&private).unwrap(), 1000);
    assert!(r.is_err());
    assert!(empty(&folder));
}

#[test]
fn failing_package_leaves_nothing() {
    let private = key();
    let sig = sign_package(&private, NAME, &pattern(10)).unwrap();
    let srv = server(vec![("/p.exe", Behavior::Status(500)), ("/p.exe.sig2", Behavior::Serve(sig.into_bytes()))]);
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("upd");
    let r = download_with_key(&reqwest::blocking::Client::new(), &release(&srv), &folder, &public_key_of(&private).unwrap());
    assert!(r.is_err());
    assert!(empty(&folder));
}

#[test]
fn check_reads_api() {
    // Package for this OS (installer on Windows, zip on macOS).
    let package = icopia::updater::package_name(&Version::parse("9.9.9").unwrap());
    let json = serde_json::json!({
        "tag_name": "v9.9.9", "draft": false, "prerelease": false,
        "assets": [
            {"name": package, "browser_download_url": "http://x/p.exe"},
            {"name": format!("{package}.sig2"), "browser_download_url": "http://x/p.exe.sig2"}
        ]
    });
    let srv = server(vec![("/latest", Behavior::Serve(json.to_string().into_bytes()))]);
    // Only this test touches the env var: others do not query the API.
    std::env::set_var("ICOPIA_URL_ACTUALIZACIONES", srv.url("/latest"));
    let p = check(&reqwest::blocking::Client::new()).unwrap().expect("newer version available");
    assert_eq!(p.version, Version::parse("9.9.9").unwrap());
    assert_eq!(p.package_url, "http://x/p.exe");
}

/// Against real GitHub (including redirects to objects.githubusercontent.com). Manual:
/// `cargo test --test updater -- --ignored real_github`
#[test]
#[ignore]
fn real_github_downloads_and_verifies_v0_2_0() {
    use icopia::updater::{public_key, valid_signature};
    let http = reqwest::blocking::Client::builder().user_agent("iCopy-tests").build().unwrap();
    let text = http
        .get("https://api.github.com/repos/Z1Code/iCopy/releases/tags/v0.2.0")
        .send()
        .unwrap()
        .error_for_status()
        .unwrap()
        .text()
        .unwrap();
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    let url = |n: &str| {
        json["assets"].as_array().unwrap().iter().find(|a| a["name"] == n).unwrap()["browser_download_url"].as_str().unwrap().to_string()
    };
    // 0.2.0 only has the v1 signature (`.sig`).
    let data = http.get(url("iCopy-Setup-0.2.0.exe")).send().unwrap().error_for_status().unwrap().bytes().unwrap();
    let sig = http.get(url("iCopy-Setup-0.2.0.exe.sig")).send().unwrap().error_for_status().unwrap().text().unwrap();
    assert!(data.len() > 1_000_000);
    assert!(valid_signature(&data, &sig, public_key()));
}
