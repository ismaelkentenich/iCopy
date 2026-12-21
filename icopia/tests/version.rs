#[test]
fn icopia_version_matches_cargo_toml() {
    for arg in ["--version", "-V"] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_icopia")).arg(arg).output().unwrap();
        assert!(output.status.success());
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), format!("iCopy {}", env!("CARGO_PKG_VERSION")));
    }
}
