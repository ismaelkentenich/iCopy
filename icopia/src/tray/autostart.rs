//! Launch iCopy on sign-in.
//! Windows: `icopia` value in HKCU\...\Run. macOS: LaunchAgent `com.z1code.icopy` in
//! `~/Library/LaunchAgents` (without KeepAlive: if the user quits the app, it does not reopen).

#[cfg(windows)]
mod imp {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    const PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "icopia";

    pub fn is_enabled() -> bool {
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(PATH)
            .and_then(|k| k.get_value::<String, _>(NAME))
            .is_ok()
    }

    pub fn set_enabled(enable: bool) -> std::io::Result<()> {
        // Alternate configuration (tests): it must not replace the user's own entry.
        if std::env::var_os("ICOPIA_DIR").is_some() {
            return Ok(());
        }
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(PATH)?;
        if enable {
            let exe = std::env::current_exe()?;
            key.set_value(NAME, &format!("\"{}\"", exe.display()))
        } else {
            match key.delete_value(NAME) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                r => r,
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::{Path, PathBuf};

    pub const LABEL: &str = "com.z1code.icopy";

    fn path() -> Option<PathBuf> {
        dirs::home_dir().map(|h| h.join("Library").join("LaunchAgents").join(format!("{LABEL}.plist")))
    }

    fn escape(s: &str) -> String {
        s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
    }

    /// LaunchAgent plist content that opens `exe` on sign-in.
    pub fn plist(exe: &Path) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{LABEL}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>ProcessType</key>
    <string>Interactive</string>
</dict>
</plist>
"#,
            escape(&exe.display().to_string())
        )
    }

    pub fn is_enabled() -> bool {
        path().is_some_and(|r| r.exists())
    }

    pub fn set_enabled(enable: bool) -> std::io::Result<()> {
        let r = path().ok_or_else(|| std::io::Error::other("no home directory"))?;
        if enable {
            if let Some(p) = r.parent() {
                std::fs::create_dir_all(p)?;
            }
            std::fs::write(&r, plist(&std::env::current_exe()?))
        } else {
            match std::fs::remove_file(&r) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                other => other,
            }
        }
    }
}

pub use imp::{is_enabled, set_enabled};

#[cfg(all(test, target_os = "macos"))]
mod tests {
    #[test]
    fn valid_plist_with_path() {
        let exe = std::path::Path::new("/Applications/iCopy & Co.app/Contents/MacOS/icopia-bandeja");
        let text = super::imp::plist(exe);
        assert!(text.contains("/Applications/iCopy &amp; Co.app/Contents/MacOS/icopia-bandeja"));
        assert!(text.contains("<string>com.z1code.icopy</string>"));
        assert!(text.contains("<key>RunAtLoad</key>"));
    }
}
