//! Window to sign in to iCloud. Exits with code 0 if the session is signed in; 1 if
//! closed or cancelled. Windows: native controls; macOS: webview.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

fn main() {
    #[cfg(windows)]
    windows::main();
    #[cfg(target_os = "macos")]
    macos::main();
}
