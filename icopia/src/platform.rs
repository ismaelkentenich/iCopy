//! What differs between Windows and macOS outside the UI: executable names, opening folders
//! in the system file manager, and single-instance enforcement for app windows.
use std::path::{Path, PathBuf};

/// `name.exe` on Windows; `name` elsewhere.
pub fn exe_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

/// Another iCopy executable next to the current one (on macOS, inside `iCopy.app/Contents/MacOS`).
pub fn sibling_exe(name: &str) -> PathBuf {
    std::env::current_exe().expect("executable path").with_file_name(exe_name(name))
}

/// Opens a folder or file in the system file manager (Windows Explorer or Finder).
pub fn open(path: &Path) {
    let program = if cfg!(windows) { "explorer" } else { "open" };
    let _ = std::process::Command::new(program).arg(path).spawn();
}

/// Copies UTF-8 text to the system clipboard. Returns `true` on success.
#[cfg(windows)]
pub fn copy_to_clipboard(text: &str) -> bool {
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    const CF_UNICODETEXT: u32 = 13;

    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let bytes = wide.len() * std::mem::size_of::<u16>();
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return false;
        }
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if hmem.is_null() {
            CloseClipboard();
            return false;
        }
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            GlobalFree(hmem);
            CloseClipboard();
            return false;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        GlobalUnlock(hmem);
        EmptyClipboard();
        let ok = !SetClipboardData(CF_UNICODETEXT, hmem).is_null();
        if !ok {
            GlobalFree(hmem);
        }
        CloseClipboard();
        ok
    }
}

/// Reads UTF-8 text from the system clipboard, if available.
#[cfg(windows)]
pub fn read_clipboard() -> Option<String> {
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let h = GetClipboardData(CF_UNICODETEXT);
        let out = if !h.is_null() {
            let ptr = GlobalLock(h) as *const u16;
            if !ptr.is_null() {
                let mut len = 0usize;
                while *ptr.add(len) != 0 && len < 4096 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                let s = String::from_utf16_lossy(slice);
                GlobalUnlock(h);
                Some(s)
            } else {
                None
            }
        } else {
            None
        };
        CloseClipboard();
        out
    }
}

#[cfg(not(windows))]
pub fn read_clipboard() -> Option<String> {
    let out = std::process::Command::new("pbpaste").output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(not(windows))]
pub fn copy_to_clipboard(text: &str) -> bool {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let Ok(mut child) = Command::new("pbcopy").stdin(Stdio::piped()).spawn() else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
    }
    child.wait().is_ok_and(|s| s.success())
}

/// With `ICOPIA_DIR` (tests, alternate config) one instance per folder is allowed.
fn suffix() -> String {
    std::env::var("ICOPIA_DIR")
        .map(|d| format!("-{:x}", d.bytes().fold(0u64, |h, b| h.wrapping_mul(131).wrapping_add(b as u64))))
        .unwrap_or_default()
}

/// While alive, no other instance with the same name can start. Keep it alive for the whole process.
pub struct SingleInstance {
    #[cfg(windows)]
    _mutex: isize,
    #[cfg(not(windows))]
    _file: std::fs::File,
}

/// `None` if another instance of `name` is already running (e.g. "tray", "login").
#[cfg(windows)]
pub fn single_instance(name: &str) -> Option<SingleInstance> {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let wide: Vec<u16> = format!("Local\\icopia-{name}{}\0", suffix()).encode_utf16().collect();
    unsafe {
        let h = CreateMutexW(std::ptr::null(), 0, wide.as_ptr());
        (!h.is_null() && GetLastError() != ERROR_ALREADY_EXISTS).then_some(SingleInstance { _mutex: h as isize })
    }
}

/// `None` if another instance of `name` is running: file lock in the app directory.
#[cfg(not(windows))]
pub fn single_instance(name: &str) -> Option<SingleInstance> {
    let dir = crate::config::app_dir();
    std::fs::create_dir_all(&dir).ok()?;
    let f = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(dir.join(format!("{name}{}.lock", suffix())))
        .ok()?;
    f.try_lock().ok()?;
    Some(SingleInstance { _file: f })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executable_names() {
        assert_eq!(exe_name("icopia-login"), if cfg!(windows) { "icopia-login.exe" } else { "icopia-login" });
    }

    #[test]
    fn second_instance_does_not_start() {
        let name = format!("test-{}", std::process::id());
        let _first = single_instance(&name).expect("first starts");
        assert!(single_instance(&name).is_none(), "while first is alive, second cannot start");
    }
}
