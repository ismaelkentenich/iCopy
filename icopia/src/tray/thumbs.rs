//! Square thumbnails for the gallery, made by Windows (the same ones Explorer shows, including HEIC and
//! video when the system can read them) on background threads.
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use windows_sys::Win32::Foundation::SIZE;
use windows_sys::Win32::Graphics::Gdi as gdi;

/// How many thumbnails stay in memory (a few screens).
const KEEP: usize = 400;
const WORKERS: usize = 2;

#[derive(Clone)]
pub enum Thumb {
    /// BGRA, `side` x `side` pixels.
    Ready(Arc<Vec<u8>>),
    /// Windows has no thumbnail for this file.
    Unavailable,
}

#[derive(Default)]
struct State {
    /// (side, thumbnail, last use)
    done: HashMap<PathBuf, (i32, Thumb, u64)>,
    queue: VecDeque<(PathBuf, i32)>,
    working: HashSet<PathBuf>,
    clock: u64,
    started: bool,
    closed: bool,
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

struct Owner(Arc<Shared>);

impl Drop for Owner {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().closed = true;
        self.0.wake.notify_all();
    }
}

/// Handle to the thumbnail cache (cheap to clone; the threads end with the last one).
#[derive(Clone)]
pub struct Thumbs(Arc<Owner>);

impl Default for Thumbs {
    fn default() -> Self {
        Thumbs(Arc::new(Owner(Arc::new(Shared { state: Mutex::default(), wake: Condvar::new() }))))
    }
}

impl std::fmt::Debug for Thumbs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Thumbs")
    }
}

impl Thumbs {
    pub fn get(&self, path: &Path, side: i32) -> Option<Thumb> {
        let mut s = self.0 .0.state.lock().unwrap();
        s.clock += 1;
        let now = s.clock;
        let (made_for, thumb, used) = s.done.get_mut(path)?;
        if *made_for != side {
            return None;
        }
        *used = now;
        Some(thumb.clone())
    }

    /// What is on screen and still missing; replaces the previous request, so scrolling fast skips the rest.
    pub fn request(&self, paths: Vec<PathBuf>, side: i32) {
        let shared = &self.0 .0;
        let mut s = shared.state.lock().unwrap();
        s.queue = paths.into_iter().filter(|p| !s.working.contains(p)).map(|p| (p, side)).collect();
        if s.queue.is_empty() {
            return;
        }
        if !std::mem::replace(&mut s.started, true) {
            for _ in 0..WORKERS {
                let shared = shared.clone();
                std::thread::spawn(move || work(&shared));
            }
        }
        shared.wake.notify_all();
    }

    pub fn pending(&self) -> bool {
        let s = self.0 .0.state.lock().unwrap();
        !s.queue.is_empty() || !s.working.is_empty()
    }
}

fn work(shared: &Shared) {
    unsafe { CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED) };
    let mut s = shared.state.lock().unwrap();
    while !s.closed {
        let Some((path, side)) = s.queue.pop_front() else {
            s = shared.wake.wait(s).unwrap();
            continue;
        };
        s.working.insert(path.clone());
        drop(s);
        let thumb = load(&path, side).map_or(Thumb::Unavailable, |v| Thumb::Ready(Arc::new(v)));
        s = shared.state.lock().unwrap();
        s.working.remove(&path);
        let now = s.clock;
        s.done.insert(path, (side, thumb, now));
        if s.done.len() > KEEP {
            let mut uses: Vec<u64> = s.done.values().map(|v| v.2).collect();
            uses.sort_unstable();
            let limit = uses[KEEP / 4];
            s.done.retain(|_, v| v.2 > limit);
        }
    }
    drop(s);
    unsafe { CoUninitialize() };
}

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

const IID_ISHELL_ITEM_IMAGE_FACTORY: Guid = Guid(0xbcc1_8b79, 0xba16, 0x442f, [0x80, 0xc4, 0x8a, 0x59, 0xc3, 0x0c, 0x46, 0x3b]);
const COINIT_APARTMENTTHREADED: u32 = 2;
/// `SIIGBF_THUMBNAILONLY`: fail instead of returning the icon of the program that opens the file.
const THUMBNAIL_ONLY: i32 = 8;

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, coinit: u32) -> i32;
    fn CoUninitialize();
}

#[link(name = "shell32")]
extern "system" {
    fn SHCreateItemFromParsingName(path: *const u16, context: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32;
}

/// Thumbnail cropped to the center square, or `None` if Windows cannot make one.
fn load(path: &Path, side: i32) -> Option<Vec<u8>> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    unsafe {
        let mut item: *mut c_void = std::ptr::null_mut();
        if SHCreateItemFromParsingName(wide.as_ptr(), std::ptr::null_mut(), &IID_ISHELL_ITEM_IMAGE_FACTORY, &mut item) < 0 || item.is_null() {
            return None;
        }
        let vtable = *(item as *const *const *const c_void);
        let get_image: extern "system" fn(*mut c_void, SIZE, i32, *mut gdi::HBITMAP) -> i32 = std::mem::transmute(*vtable.add(3));
        let release: extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vtable.add(2));
        // The image keeps its proportions inside this box; larger than the square because it is cropped.
        let bounds = side * 9 / 5;
        let mut bmp: gdi::HBITMAP = std::ptr::null_mut();
        let hr = get_image(item, SIZE { cx: bounds, cy: bounds }, THUMBNAIL_ONLY, &mut bmp);
        release(item);
        if hr < 0 || bmp.is_null() {
            return None;
        }
        let image = read_bitmap(bmp);
        gdi::DeleteObject(bmp);
        let (px, w, h) = image?;
        Some(crop_square(&px, w, h, side))
    }
}

unsafe fn read_bitmap(bmp: gdi::HBITMAP) -> Option<(Vec<u8>, i32, i32)> {
    let mut info: gdi::BITMAP = std::mem::zeroed();
    let size = std::mem::size_of::<gdi::BITMAP>() as i32;
    if gdi::GetObjectW(bmp, size, std::ptr::addr_of_mut!(info).cast()) == 0 {
        return None;
    }
    let (w, h) = (info.bmWidth, info.bmHeight.abs());
    if !(1..=8192).contains(&w) || !(1..=8192).contains(&h) {
        return None;
    }
    let mut header: gdi::BITMAPINFO = std::mem::zeroed();
    header.bmiHeader.biSize = std::mem::size_of::<gdi::BITMAPINFOHEADER>() as u32;
    header.bmiHeader.biWidth = w;
    header.bmiHeader.biHeight = -h;
    header.bmiHeader.biPlanes = 1;
    header.bmiHeader.biBitCount = 32;
    let mut px = vec![0u8; (w * h * 4) as usize];
    let dc = gdi::CreateCompatibleDC(std::ptr::null_mut());
    let lines = gdi::GetDIBits(dc, bmp, 0, h as u32, px.as_mut_ptr().cast(), &mut header, gdi::DIB_RGB_COLORS);
    gdi::DeleteDC(dc);
    (lines == h).then_some((px, w, h))
}

/// Scales so that the short side fills the square and cuts what is left over equally.
fn crop_square(px: &[u8], w: i32, h: i32, side: i32) -> Vec<u8> {
    let short = w.min(h) as f32;
    let step = short / side as f32;
    let (ox, oy) = ((w as f32 - short) / 2.0, (h as f32 - short) / 2.0);
    let mut out = Vec::with_capacity((side * side * 4) as usize);
    let split = |v: f32, max: i32| {
        let v = v.clamp(0.0, (max - 1) as f32);
        (v as i32, (v as i32 + 1).min(max - 1), v.fract())
    };
    for j in 0..side {
        let (y0, y1, fy) = split(oy + (j as f32 + 0.5) * step - 0.5, h);
        for i in 0..side {
            let (x0, x1, fx) = split(ox + (i as f32 + 0.5) * step - 0.5, w);
            for c in 0..3 {
                let at = |x: i32, y: i32| px[((y * w + x) * 4) as usize + c] as f32;
                let top = at(x0, y0) * (1.0 - fx) + at(x1, y0) * fx;
                let bottom = at(x0, y1) * (1.0 - fx) + at(x1, y1) * fx;
                out.push((top * (1.0 - fy) + bottom * fy).round() as u8);
            }
            out.push(255);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn crop_keeps_the_center() {
        // 4x2: black, white, white, black columns.
        let row = [0u8, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 255];
        let px = [row, row].concat();
        assert!(crop_square(&px, 4, 2, 2).iter().all(|&b| b == 255));
        assert_eq!(crop_square(&px, 4, 2, 5).len(), 100);
    }

    #[test]
    fn makes_thumbnails_in_the_background_and_reports_failures() {
        let d = tempfile::tempdir().unwrap();
        let (good, bad) = (d.path().join("a.png"), d.path().join("b.png"));
        let mut enc = png::Encoder::new(std::fs::File::create(&good).unwrap(), 64, 32);
        enc.set_color(png::ColorType::Rgb);
        enc.write_header().unwrap().write_image_data(&[200, 30, 10].repeat(64 * 32)).unwrap();
        std::fs::write(&bad, b"not an image").unwrap();
        let t = Thumbs::default();
        t.request(vec![good.clone(), bad.clone()], 20);
        let start = Instant::now();
        while t.pending() && start.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let Some(Thumb::Ready(px)) = t.get(&good, 20) else { panic!("no thumbnail") };
        assert_eq!(px.len(), 1600);
        assert!(px[2] > 150 && px[0] < 60, "BGRA: {:?}", &px[..4]);
        assert!(matches!(t.get(&bad, 20), Some(Thumb::Unavailable)));
        assert!(t.get(&good, 40).is_none(), "another size is another thumbnail");
    }
}
