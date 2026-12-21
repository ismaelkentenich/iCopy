//! System notifications (never fail).
//! Windows: WinRT toast with the iCopy icon. macOS: Notification Center under bundle
//! `com.z1code.icopy` (carries app icon; without bundle, e.g. in dev, may not be visible).

#[cfg(windows)]
pub fn show(title: &str, text: &str) {
    use tauri_winrt_notification::{IconCrop, Toast};
    let mut toast = Toast::new(Toast::POWERSHELL_APP_ID).title(title).text1(text);
    if let Some(path) = icon() {
        toast = toast.icon(&path, IconCrop::Square, "icopia");
    }
    let _ = toast.show();
}

/// icopia icon for notifications (toast images must be files on disk).
#[cfg(windows)]
fn icon() -> Option<std::path::PathBuf> {
    const PNG: &[u8] = include_bytes!("../../assets/icopia-aviso.png");
    let path = std::env::temp_dir().join("icopia-aviso.png");
    let up_to_date = std::fs::metadata(&path).map(|m| m.len() == PNG.len() as u64).unwrap_or(false);
    if up_to_date || std::fs::write(&path, PNG).is_ok() {
        Some(path)
    } else {
        None
    }
}

#[cfg(target_os = "macos")]
pub fn show(title: &str, text: &str) {
    static APP: std::sync::Once = std::sync::Once::new();
    APP.call_once(|| {
        let _ = notify_rust::set_application("com.z1code.icopy");
    });
    let _ = notify_rust::Notification::new().summary(title).body(text).show();
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn show(title: &str, text: &str) {
    eprintln!("{title}: {text}");
}
