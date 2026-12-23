//! Windows that adapt to the screen: they open inside the usable area of the monitor, and below the size their
//! content was designed for, everything shrinks together instead of being cut off.
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi as gdi;
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

/// Scale of the screen where the window is (1.0 = 96 dpi).
// `hwnd` is a window handle validated by Windows: an invalid one only makes the calls fail.
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub fn screen_scale(hwnd: HWND) -> f32 {
    unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0
}

/// Smallest scale at which the content is still readable. On dense screens it may shrink further.
fn smallest(screen: f32) -> f32 {
    (screen * 0.55).max(0.7)
}

/// Scale to draw at so that content designed for `design` (96 dpi pixels) fits in a window of `size` pixels.
/// Never larger than that of the screen: a larger window shows more, not bigger.
pub fn content_scale(screen: f32, size: (i32, i32), design: (i32, i32)) -> f32 {
    screen.min(size.0 as f32 / design.0 as f32).min(size.1 as f32 / design.1 as f32).max(smallest(screen))
}

/// Smallest inner size, in pixels, of a window whose content was designed for `design`.
pub fn min_size(screen: f32, design: (i32, i32)) -> (u32, u32) {
    let px = |v: i32| (v as f32 * smallest(screen)).ceil() as u32;
    (px(design.0), px(design.1))
}

/// Position and size of a window of `size` centered in the usable `area` (left, top, right, bottom), never outside.
fn centered(area: (i32, i32, i32, i32), size: (i32, i32)) -> (i32, i32, i32, i32) {
    let (aw, ah) = (area.2 - area.0, area.3 - area.1);
    let (w, h) = (size.0.min(aw), size.1.min(ah));
    (area.0 + (aw - w) / 2, area.1 + (ah - h) / 2, w, h)
}

/// Centers the window on the monitor where the mouse is, with `inner` (96 dpi pixels) of content if it fits.
// Same as above.
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub fn place(hwnd: HWND, inner: (i32, i32)) {
    unsafe {
        let mut p = POINT { x: 0, y: 0 };
        wm::GetCursorPos(&mut p);
        let monitor = gdi::MonitorFromPoint(p, gdi::MONITOR_DEFAULTTOPRIMARY);
        let mut info: gdi::MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<gdi::MONITORINFO>() as u32;
        if gdi::GetMonitorInfoW(monitor, &mut info) == 0 {
            return;
        }
        let (mut dpi, mut dpi_y) = (96u32, 96u32);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
        let px = |v: i32| (v as f32 * dpi as f32 / 96.0).round() as i32;
        let mut r = RECT { left: 0, top: 0, right: px(inner.0), bottom: px(inner.1) };
        let style = wm::GetWindowLongW(hwnd, wm::GWL_STYLE) as u32;
        let ex_style = wm::GetWindowLongW(hwnd, wm::GWL_EXSTYLE) as u32;
        AdjustWindowRectExForDpi(&mut r, style, 0, ex_style, dpi);
        let a = info.rcWork;
        let (x, y, w, h) = centered((a.left, a.top, a.right, a.bottom), (r.right - r.left, r.bottom - r.top));
        wm::SetWindowPos(hwnd, std::ptr::null_mut(), x, y, w, h, wm::SWP_NOZORDER | wm::SWP_NOACTIVATE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_open_inside_the_usable_area() {
        // 1366x768 laptop with the taskbar at the bottom, and a second monitor to the left.
        assert_eq!(centered((0, 0, 1366, 720), (636, 739)), (365, 0, 636, 720));
        assert_eq!(centered((-1920, 0, 0, 1040), (1032, 759)), (-1476, 140, 1032, 759));
    }

    #[test]
    fn content_shrinks_to_fit_but_never_grows_or_becomes_unreadable() {
        let design = (620, 700);
        assert_eq!(content_scale(1.0, (620, 700), design), 1.0);
        assert_eq!(content_scale(1.5, (1920, 1050), design), 1.5);
        for screen in [1.0, 1.25, 1.5, 2.0, 3.0] {
            let (w, h) = min_size(screen, design);
            let s = content_scale(screen, (w as i32, h as i32), design);
            assert!(s >= 0.7 && s <= screen);
            assert!(design.0 as f32 * s <= w as f32 + 1.0 && design.1 as f32 * s <= h as f32 + 1.0, "{screen}: fits at the smallest size");
        }
    }
}
