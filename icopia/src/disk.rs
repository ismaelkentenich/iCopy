//! Free space on the destination disk.
use std::path::Path;

/// Margin always kept free: 1 GiB.
pub const MARGIN: u64 = 1 << 30;

#[cfg(windows)]
pub fn free_space(path: &Path) -> std::io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let mut path = path.as_os_str().to_owned();
    // Network shares (\\server\share) are only accepted with a final backslash.
    if !path.to_string_lossy().ends_with('\\') {
        path.push("\\");
    }
    let wide: Vec<u16> = path.encode_wide().chain(std::iter::once(0)).collect();
    let mut free: u64 = 0;
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(free)
}

#[cfg(unix)]
pub fn free_space(path: &Path) -> std::io::Result<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(std::io::Error::other)?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // Available blocks for non-privileged users * fragment size.
    #[allow(clippy::unnecessary_cast)]
    Ok(s.f_bavail as u64 * s.f_frsize as u64)
}

pub fn fits(path: &Path, bytes: u64) -> bool {
    free_space(path).map(|f| f >= bytes.saturating_add(MARGIN)).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    #[test]
    fn has_space_in_temp() {
        let t = std::env::temp_dir();
        assert!(super::free_space(&t).unwrap() > 0);
        assert!(super::fits(&t, 1));
        assert!(!super::fits(&t, u64::MAX / 2));
    }
}
