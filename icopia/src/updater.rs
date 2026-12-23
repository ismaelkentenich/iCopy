//! Updates from GitHub Releases. Each package carries its own ed25519 signature (`.sig`, base64)
//! verified against the public key compiled into the app: nothing is installed without a valid signature.
use anyhow::{anyhow, bail, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use reqwest::blocking::Client;
use reqwest::header::{ACCEPT, USER_AGENT};
use semver::Version;
use serde_json::Value;
use std::path::{Path, PathBuf};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const API_URL: &str = "https://api.github.com/repos/Z1Code/iCopy/releases/latest";
const PUBLIC_KEY: &str = include_str!("../recursos/clave_actualizaciones.pub");

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: Version,
    pub name: String,
    pub package_url: String,
    pub signature_url: String,
}

/// `ICOPIA_URL_ACTUALIZACIONES` allows testing against a local server.
pub fn api_url() -> String {
    std::env::var("ICOPIA_URL_ACTUALIZACIONES").unwrap_or_else(|_| API_URL.into())
}

/// Package name for this platform.
pub fn package_name(v: &Version) -> String {
    package_name_for(std::env::consts::OS, v)
}

/// Windows: the installer; macOS: the `iCopy.app` zip (Apple Silicon only).
pub fn package_name_for(os: &str, v: &Version) -> String {
    match os {
        "macos" => format!("iCopy-{v}-macos-arm64.zip"),
        _ => format!("iCopy-Setup-{v}.exe"),
    }
}

/// The release from `json` (`releases/latest` response) if stable, newer than `current`,
/// and includes this platform's package and signature.
pub fn select_release(json: &Value, current: &Version) -> Option<Release> {
    if json["draft"].as_bool() == Some(true) || json["prerelease"].as_bool() == Some(true) {
        return None;
    }
    let version = Version::parse(json["tag_name"].as_str()?.trim_start_matches('v')).ok()?;
    if !version.pre.is_empty() || version <= *current {
        return None;
    }
    let name = package_name(&version);
    let url = |n: &str| -> Option<String> {
        json["assets"].as_array()?.iter().find(|a| a["name"].as_str() == Some(n))?["browser_download_url"]
            .as_str()
            .map(String::from)
    };
    Some(Release { package_url: url(&name)?, signature_url: url(&format!("{name}.sig2"))?, name, version })
}

/// v2 signature (`.sig2`): also covers the package name, which carries version and OS. This prevents
/// serving an older authentic installer (or one for another OS) as if it were the new one.
/// v1 (`.sig`, bytes only) is still published so installed 0.2.0 builds can update.
const CONTEXT_V2: &[u8] = b"iCopy-paquete-v2\0";

fn message_v2(name: &str, data: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(CONTEXT_V2.len() + name.len() + 1 + data.len());
    m.extend_from_slice(CONTEXT_V2);
    m.extend_from_slice(name.as_bytes());
    m.push(0);
    m.extend_from_slice(data);
    m
}

pub fn sign_package(seed_b64: &str, name: &str, data: &[u8]) -> Result<String> {
    sign(seed_b64, &message_v2(name, data))
}

pub fn valid_package_signature(data: &[u8], name: &str, sig_b64: &str, public_key_b64: &str) -> bool {
    valid_signature(&message_v2(name, data), sig_b64, public_key_b64)
}

/// Public key for updates embedded in the app (base64).
pub fn public_key() -> &'static str {
    PUBLIC_KEY
}

fn signing_key(seed_b64: &str) -> Result<SigningKey> {
    let bytes: [u8; 32] = STANDARD
        .decode(seed_b64.trim())
        .context("private key: invalid base64")?
        .try_into()
        .map_err(|_| anyhow!("private key must be 32 bytes"))?;
    Ok(SigningKey::from_bytes(&bytes))
}

/// Signature (base64) of `data` with private key `seed_b64` (32 bytes base64).
pub fn sign(seed_b64: &str, data: &[u8]) -> Result<String> {
    Ok(STANDARD.encode(signing_key(seed_b64)?.sign(data).to_bytes()))
}

/// Public key (base64) corresponding to a private key.
pub fn public_key_of(seed_b64: &str) -> Result<String> {
    Ok(STANDARD.encode(signing_key(seed_b64)?.verifying_key().to_bytes()))
}

pub fn valid_signature(data: &[u8], sig_b64: &str, public_key_b64: &str) -> bool {
    let key = STANDARD.decode(public_key_b64.trim()).ok().and_then(|b| <[u8; 32]>::try_from(b).ok());
    let sig = STANDARD.decode(sig_b64.trim()).ok().and_then(|b| <[u8; 64]>::try_from(b).ok());
    let (Some(key), Some(sig)) = (key, sig) else { return false };
    let Ok(key) = VerifyingKey::from_bytes(&key) else { return false };
    key.verify_strict(data, &Signature::from_bytes(&sig)).is_ok()
}

/// Is there a newer published version?
pub fn check(http: &Client) -> Result<Option<Release>> {
    let text = http
        .get(api_url())
        .header(ACCEPT, "application/vnd.github+json")
        .header(USER_AGENT, format!("iCopy/{VERSION}"))
        .send()?
        .error_for_status()?
        .text()?;
    let json: Value = serde_json::from_str(&text).context("invalid GitHub response")?;
    Ok(select_release(&json, &Version::parse(VERSION)?))
}

/// Downloads package and signature into `dir`. The package is only written to disk (under its final
/// name) if the signature is valid; otherwise errors with nothing to install. Clears prior downloads in `dir`.
pub fn download(http: &Client, p: &Release, dir: &Path) -> Result<PathBuf> {
    download_with(http, p, dir, PUBLIC_KEY, MAX_PACKAGE_BYTES)
}

/// Maximum package size (installer is ~25 MB): a hostile server cannot exhaust memory.
pub const MAX_PACKAGE_BYTES: u64 = 300 * 1024 * 1024;

pub fn download_with_key(http: &Client, p: &Release, dir: &Path, public_key_b64: &str) -> Result<PathBuf> {
    download_with(http, p, dir, public_key_b64, MAX_PACKAGE_BYTES)
}

pub fn download_with(http: &Client, p: &Release, dir: &Path, public_key_b64: &str, max_bytes: u64) -> Result<PathBuf> {
    use std::io::Read;
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir)?;
    let fetch = |url: &str| http.get(url).header(USER_AGENT, format!("iCopy/{VERSION}")).send()?.error_for_status();
    let sig = fetch(&p.signature_url)?.text()?;
    let response = fetch(&p.package_url)?;
    if response.content_length().is_some_and(|n| n > max_bytes) {
        bail!("{} is too large: skipping download", p.name);
    }
    let mut data = Vec::new();
    response.take(max_bytes + 1).read_to_end(&mut data)?;
    if data.len() as u64 > max_bytes {
        bail!("{} is too large: not installing", p.name);
    }
    if !valid_package_signature(&data, &p.name, &sig, public_key_b64) {
        bail!("signature of {} is invalid: not installing", p.name);
    }
    let dest = dir.join(&p.name);
    let partial = dir.join(format!("{}.part", p.name));
    std::fs::write(&partial, &data)?;
    std::fs::rename(&partial, &dest)?;
    Ok(dest)
}

/// Can we install now without interrupting anything important?
#[derive(Debug, Clone, Copy, Default)]
pub struct Moment {
    pub copying: bool,
    pub paused: bool,
    pub releasing: bool,
    pub window_open: bool,
}

pub fn quiet_moment(m: Moment) -> bool {
    !m.copying && !m.paused && !m.releasing && !m.window_open
}

/// Launches the installer silently (with its log next to the package) and returns its child process.
/// The caller MUST NOT exit itself: the installer closes iCopy, replaces files, and relaunches it.
/// If the installer exits with an error, the app stays alive and can notify the user.
#[cfg(windows)]
pub fn apply(package: &Path) -> Result<std::process::Child> {
    let log = package.with_file_name("install.log");
    std::process::Command::new(package)
        .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-"])
        .arg(format!("/LOG={}", log.display()))
        .spawn()
        .with_context(|| format!("could not launch {}", package.display()))
}

/// Update on macOS: no installer; the app replaces its own bundle with the one in the zip (already
/// verified with v2 signature), checks Apple code signing with our Team ID, and relaunches on exit.
pub mod macos {
    use anyhow::{bail, Context, Result};
    use std::path::{Path, PathBuf};

    /// iCopy Apple Developer Team (Team ID is public: embedded in any signed app).
    pub const APPLE_TEAM: &str = "YYNWA2QYGF";
    const OLD_APP: &str = ".iCopy-vieja.app";

    /// The `*.app` folder containing `exe` (e.g. `/Applications/iCopy.app`), if any.
    pub fn bundle_of(exe: &Path) -> Option<PathBuf> {
        exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")).map(Path::to_path_buf)
    }

    /// Valid Apple signature from our team.
    pub fn verify_apple_signature(app: &Path) -> Result<()> {
        let ok = std::process::Command::new("codesign").args(["--verify", "--deep", "--strict"]).arg(app).status()?;
        if !ok.success() {
            bail!("Apple signature of the new version is invalid");
        }
        let info = std::process::Command::new("codesign").arg("-dv").arg(app).output()?;
        let text = String::from_utf8_lossy(&info.stderr);
        if !text.lines().any(|l| l.trim() == format!("TeamIdentifier={APPLE_TEAM}")) {
            bail!("the new version is not signed by the iCopy team");
        }
        Ok(())
    }

    /// Replaces `current` (an `iCopy.app`) with the one in `zip`. The old one stays at
    /// `.iCopy-vieja.app` (deleted on next launch); if anything fails, `current` remains untouched.
    pub fn replace_bundle(current: &Path, zip: &Path, verify: &dyn Fn(&Path) -> Result<()>) -> Result<()> {
        let parent = current.parent().context("bundle has no parent folder")?;
        let tmp = parent.join(format!(".iCopy-new-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).with_context(|| format!("cannot write to {}", parent.display()))?;
        let r = (|| -> Result<()> {
            let ok = std::process::Command::new("ditto").args(["-x", "-k"]).arg(zip).arg(&tmp).status()?;
            if !ok.success() {
                bail!("could not extract the new version");
            }
            let new_app = tmp.join("iCopy.app");
            if !new_app.is_dir() {
                bail!("the package does not contain iCopy.app");
            }
            verify(&new_app)?;
            let old = parent.join(OLD_APP);
            let _ = std::fs::remove_dir_all(&old);
            std::fs::rename(current, &old).context("could not move aside current version")?;
            if let Err(e) = std::fs::rename(&new_app, current) {
                let _ = std::fs::rename(&old, current); // rollback: current returns to its place
                return Err(e).context("could not place the new version");
            }
            Ok(())
        })();
        let _ = std::fs::remove_dir_all(&tmp);
        r
    }

    /// On startup: removes the previous version left by an update.
    pub fn cleanup_old(bundle: &Path) {
        if let Some(parent) = bundle.parent() {
            let _ = std::fs::remove_dir_all(parent.join(OLD_APP));
        }
    }

    /// Spawns a process that waits for this one to exit and reopens `bundle`.
    pub fn relaunch_on_exit(bundle: &Path) -> Result<()> {
        std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg("while kill -0 \"$1\" 2>/dev/null; do sleep 0.5; done; open \"$2\"")
            .arg("sh")
            .arg(std::process::id().to_string())
            .arg(bundle)
            .spawn()
            .context("could not schedule restart")?;
        Ok(())
    }

    /// All together: replaces the running bundle and schedules restart. If successful,
    /// the caller should exit promptly.
    pub fn apply(zip: &Path) -> Result<()> {
        let bundle = bundle_of(&std::env::current_exe()?).context("iCopy is not running from iCopy.app")?;
        replace_bundle(&bundle, zip, &verify_apple_signature)?;
        relaunch_on_exit(&bundle)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn bundle_from_executable() {
            let exe = Path::new("/Applications/iCopy.app/Contents/MacOS/icopia-bandeja");
            assert_eq!(bundle_of(exe).as_deref(), Some(Path::new("/Applications/iCopy.app")));
            assert_eq!(bundle_of(Path::new("/x/target/release/icopia-bandeja")), None);
        }

        #[cfg(target_os = "macos")]
        fn fake_bundle(dir: &Path, version: &str) -> PathBuf {
            let app = dir.join("iCopy.app");
            std::fs::create_dir_all(app.join("Contents")).unwrap();
            std::fs::write(app.join("Contents").join("version.txt"), version).unwrap();
            app
        }

        #[cfg(target_os = "macos")]
        fn zip_of(app: &Path, zip: &Path) {
            let ok = std::process::Command::new("ditto").args(["-c", "-k", "--keepParent"]).arg(app).arg(zip).status().unwrap();
            assert!(ok.success());
        }

        #[cfg(target_os = "macos")]
        fn version(app: &Path) -> String {
            std::fs::read_to_string(app.join("Contents").join("version.txt")).unwrap()
        }

        #[cfg(target_os = "macos")]
        #[test]
        fn replaces_and_keeps_old() {
            let d = tempfile::tempdir().unwrap();
            let new_dir = d.path().join("new");
            let zip = d.path().join("new.zip");
            zip_of(&fake_bundle(&new_dir, "2"), &zip);
            let installed = d.path().join("apps");
            let current = fake_bundle(&installed, "1");
            replace_bundle(&current, &zip, &|_| Ok(())).unwrap();
            assert_eq!(version(&current), "2");
            assert_eq!(version(&installed.join(OLD_APP)), "1");
            assert_eq!(std::fs::read_dir(&installed).unwrap().count(), 2, "no stray temp files");
            cleanup_old(&current);
            assert!(!installed.join(OLD_APP).exists());
        }

        #[cfg(target_os = "macos")]
        #[test]
        fn failed_verification_touches_nothing() {
            let d = tempfile::tempdir().unwrap();
            let zip = d.path().join("new.zip");
            zip_of(&fake_bundle(&d.path().join("new"), "2"), &zip);
            let installed = d.path().join("apps");
            let current = fake_bundle(&installed, "1");
            assert!(replace_bundle(&current, &zip, &|_| bail!("bad signature")).is_err());
            assert_eq!(version(&current), "1");
            assert_eq!(std::fs::read_dir(&installed).unwrap().count(), 1);
        }

        #[cfg(target_os = "macos")]
        #[test]
        fn app_without_our_team_signature_is_rejected() {
            let d = tempfile::tempdir().unwrap();
            let app = fake_bundle(d.path(), "1");
            assert!(verify_apple_signature(&app).is_err());
        }

        #[cfg(target_os = "macos")]
        #[test]
        fn zip_without_icopy_app_is_rejected() {
            let d = tempfile::tempdir().unwrap();
            let other = d.path().join("Other.app");
            std::fs::create_dir_all(&other).unwrap();
            let zip = d.path().join("x.zip");
            zip_of(&other, &zip);
            let installed = d.path().join("apps");
            let current = fake_bundle(&installed, "1");
            assert!(replace_bundle(&current, &zip, &|_| Ok(())).is_err());
            assert_eq!(version(&current), "1");
        }
    }
}

/// Dev builds (debug or run from `target\`) do not auto-update,
/// unless pointed to a test server with `ICOPIA_URL_ACTUALIZACIONES`.
pub fn allowed() -> bool {
    if std::env::var_os("ICOPIA_URL_ACTUALIZACIONES").is_some() {
        return true;
    }
    let from_target = std::env::current_exe()
        .map(|e| e.components().any(|c| c.as_os_str().eq_ignore_ascii_case("target")))
        .unwrap_or(true);
    !cfg!(debug_assertions) && !from_target
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    /// Tests write Windows names (`iCopy-Setup-X.exe[.sig...]`); here they are adapted to
    /// the current OS so they also pass on macOS.
    fn for_this_os(n: &str) -> String {
        let Some(rest) = n.strip_prefix("iCopy-Setup-") else { return n.to_string() };
        let Some(end) = rest.find(".exe") else { return n.to_string() };
        format!("{}{}", package_name(&v(&rest[..end])), &rest[end + 4..])
    }

    fn release(tag: &str, assets: &[&str]) -> Value {
        json!({
            "tag_name": tag, "draft": false, "prerelease": false,
            "assets": assets.iter().map(|n| {
                let n = for_this_os(n);
                json!({"name": n, "browser_download_url": format!("https://x/{n}")})
            }).collect::<Vec<_>>()
        })
    }

    #[test]
    fn package_names_by_os() {
        assert_eq!(package_name_for("windows", &v("0.3.0")), "iCopy-Setup-0.3.0.exe");
        assert_eq!(package_name_for("macos", &v("0.3.0")), "iCopy-0.3.0-macos-arm64.zip");
    }

    #[test]
    fn selects_only_if_newer_with_package_and_signature() {
        let r = release("v0.3.0", &["iCopy-Setup-0.3.0.exe", "iCopy-Setup-0.3.0.exe.sig2"]);
        let p = select_release(&r, &v("0.2.0")).unwrap();
        assert_eq!(p.version, v("0.3.0"));
        assert_eq!(p.package_url, format!("https://x/{}", package_name(&v("0.3.0"))));
        assert_eq!(p.signature_url, format!("https://x/{}.sig2", package_name(&v("0.3.0"))));
        assert!(select_release(&r, &v("0.3.0")).is_none(), "same version");
        assert!(select_release(&r, &v("0.4.0")).is_none(), "never downgrades");
    }

    #[test]
    fn missing_signature_or_package_means_no_update() {
        assert!(select_release(&release("v0.3.0", &["iCopy-Setup-0.3.0.exe"]), &v("0.2.0")).is_none());
        assert!(select_release(&release("v0.3.0", &["iCopy-Setup-0.3.0.exe.sig"]), &v("0.2.0")).is_none());
    }

    #[test]
    fn ignores_prereleases_drafts_and_odd_tags() {
        let mut r = release("v0.3.0", &["iCopy-Setup-0.3.0.exe", "iCopy-Setup-0.3.0.exe.sig"]);
        r["prerelease"] = json!(true);
        assert!(select_release(&r, &v("0.2.0")).is_none());
        r["prerelease"] = json!(false);
        r["draft"] = json!(true);
        assert!(select_release(&r, &v("0.2.0")).is_none());
        let rc = release("v0.3.0-rc.1", &["iCopy-Setup-0.3.0-rc.1.exe", "iCopy-Setup-0.3.0-rc.1.exe.sig"]);
        assert!(select_release(&rc, &v("0.2.0")).is_none());
        assert!(select_release(&release("latest", &[]), &v("0.2.0")).is_none());
    }

    fn test_key() -> String {
        let mut s = [0u8; 32];
        getrandom::getrandom(&mut s).unwrap();
        STANDARD.encode(s)
    }

    /// RFC 8032, 7.1, test 1: signatures are the standard ones whatever the version of the library, so
    /// installed apps accept what newer code signs and the other way round.
    #[test]
    fn signatures_follow_the_standard() {
        let b64 = |h: &str| STANDARD.encode(hex::decode(h).unwrap());
        let seed = b64("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60");
        let public = b64("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
        let sig = b64("e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b");
        assert_eq!(public_key_of(&seed).unwrap(), public);
        assert_eq!(sign(&seed, b"").unwrap(), sig);
        assert!(valid_signature(b"", &sig, &public));
        assert!(!valid_signature(b"x", &sig, &public));
    }

    #[test]
    fn v2_signature_binds_name() {
        let priv_key = test_key();
        let pub_key = public_key_of(&priv_key).unwrap();
        let sig = sign_package(&priv_key, "iCopy-Setup-0.3.0.exe", b"x").unwrap();
        assert!(valid_package_signature(b"x", "iCopy-Setup-0.3.0.exe", &sig, &pub_key));
        assert!(!valid_package_signature(b"x", "iCopy-Setup-0.2.0.exe", &sig, &pub_key), "different name");
        assert!(!valid_package_signature(b"y", "iCopy-Setup-0.3.0.exe", &sig, &pub_key), "different bytes");
    }

    #[test]
    fn v1_signature_not_valid_as_v2() {
        let priv_key = test_key();
        let pub_key = public_key_of(&priv_key).unwrap();
        let v1 = sign(&priv_key, b"x").unwrap();
        assert!(!valid_package_signature(b"x", "iCopy-Setup-0.3.0.exe", &v1, &pub_key));
    }

    #[test]
    fn select_requires_sig2() {
        let without = release("v0.3.0", &["iCopy-Setup-0.3.0.exe", "iCopy-Setup-0.3.0.exe.sig"]);
        assert!(select_release(&without, &v("0.2.0")).is_none());
        let with = release("v0.3.0", &["iCopy-Setup-0.3.0.exe", "iCopy-Setup-0.3.0.exe.sig", "iCopy-Setup-0.3.0.exe.sig2"]);
        assert!(select_release(&with, &v("0.2.0")).unwrap().signature_url.ends_with(".sig2"));
    }

    #[test]
    fn signing_and_verification() {
        let priv_key = test_key();
        let pub_key = public_key_of(&priv_key).unwrap();
        let sig = sign(&priv_key, b"installer").unwrap();
        assert!(valid_signature(b"installer", &sig, &pub_key));
        assert!(!valid_signature(b"tampered installer", &sig, &pub_key));
        assert!(!valid_signature(b"installer", &sig, &public_key_of(&test_key()).unwrap()), "different key");
        assert!(!valid_signature(b"installer", "garbage", &pub_key));
        assert!(!valid_signature(b"installer", &sig, "PROVISIONAL"));
    }

    #[test]
    fn quiet_moment_only_when_nothing_running() {
        assert!(quiet_moment(Moment::default()));
        for m in [
            Moment { copying: true, ..Default::default() },
            Moment { paused: true, ..Default::default() },
            Moment { releasing: true, ..Default::default() },
            Moment { window_open: true, ..Default::default() },
        ] {
            assert!(!quiet_moment(m));
        }
    }
}
