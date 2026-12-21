use icopia::bridge::Bridge;
use icopia::source::{IcloudSource, SourceError};
use std::process::Command;

fn fake(args: &[&str]) -> Bridge {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/datos/fake_bridge.py");
    let python = std::env::var("ICOPIA_PYTHON").unwrap_or_else(|_| if cfg!(windows) { "python" } else { "python3" }.into());
    let mut cmd = Command::new(python);
    cmd.arg(script);
    for a in args {
        cmd.arg(a);
    }
    let base = std::env::temp_dir().join(format!("icopia-bridge-{}", std::process::id()));
    Bridge::start_with(cmd, "me@example.com", &base.join("session"), &base.join("bridge.log")).unwrap()
}

#[test]
fn lists_assets_and_ignores_warnings() {
    let mut p = fake(&[]);
    let mut seen = vec![];
    let n = p.list(&mut |a| { seen.push(a.id); true }).unwrap();
    assert_eq!(n, 2);
    assert_eq!(seen, vec!["A1", "A2"]);
}

#[test]
fn cancel_listing() {
    let mut p = fake(&[]);
    assert_eq!(p.list(&mut |_| false), Err(SourceError::Cancelled));
}

#[test]
fn delete_reports_failures() {
    let mut p = fake(&[]);
    let r = p.delete(&["A1".into(), "BAD".into()]).unwrap();
    assert_eq!(r.deleted, vec!["A1"]);
    assert_eq!(r.failed, vec![("BAD".to_string(), "retry".to_string())]);
}

#[test]
fn restore_reports_restored_and_failures() {
    let mut p = fake(&[]);
    let r = p.restore(&["A1".into(), "LOST".into()]).unwrap();
    assert_eq!(r.deleted, vec!["A1"]);
    assert_eq!(r.failed, vec![("LOST".to_string(), "not_in_recently_deleted".to_string())]);
}

#[test]
fn refresh_emits_assets_and_missing() {
    let mut p = fake(&[]);
    let mut seen = vec![];
    let missing = p.refresh(&["A1".into(), "DELETED".into()], &mut |a| { seen.push(a.id); true }).unwrap();
    assert_eq!(seen, vec!["A1"]);
    assert_eq!(missing, vec!["DELETED"]);
    // The bridge keeps serving afterwards.
    assert_eq!(p.list(&mut |_| true), Ok(2));
}

#[test]
fn refresh_with_expired_session() {
    let mut p = fake(&["--expired"]);
    assert_eq!(p.refresh(&["A1".into()], &mut |_| true), Err(SourceError::SessionExpired));
}

#[test]
fn expired_session() {
    let mut p = fake(&["--expired"]);
    assert_eq!(p.session(), Err(SourceError::SessionExpired));
    assert_eq!(p.list(&mut |_| true), Err(SourceError::SessionExpired));
}

#[test]
fn login_with_2fa() {
    let mut p = fake(&[]);
    assert_eq!(p.login("x"), Ok(true));
    assert!(matches!(p.code_2fa("000000"), Err(SourceError::Credentials(_))));
    assert_eq!(p.code_2fa("123456"), Ok(()));
}
