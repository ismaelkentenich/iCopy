//! The in-memory bitmap: colors, anti-aliased shapes, and text (Inter) with GDI.
use super::*;

/// Does Windows use dark theme for apps?
pub fn dark_theme() -> bool {
    winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize")
        .and_then(|k| k.get_value::<u32, _>("AppsUseLightTheme"))
        .map(|v| v == 0)
        .unwrap_or(false)
}

pub(crate) type Rgb = [u8; 3];

pub(crate) struct Palette {
    pub(crate) bg: Rgb,
    pub(crate) footer: Rgb,
    pub(crate) line: Rgb,
    pub(crate) card: Rgb,
    pub(crate) card_border: Rgb,
    pub(crate) text: Rgb,
    pub(crate) secondary: Rgb,
    pub(crate) track: Rgb,
    pub(crate) accent: Rgb,
    pub(crate) accent_text: Rgb,
    /// Primary button fill: deep blue so white text has sufficient contrast (>= 4.5:1).
    pub(crate) accent_btn: Rgb,
    pub(crate) accent_btn_hover: Rgb,
    pub(crate) btn: Rgb,
    pub(crate) btn_hover: Rgb,
    pub(crate) btn_border: Rgb,
    pub(crate) green: Rgb,
    pub(crate) gray: Rgb,
    pub(crate) orange: Rgb,
    pub(crate) red: Rgb,
    /// "Free up space" accent (deleting in iCloud): amber.
    pub(crate) amber: Rgb,
}

pub(crate) const LIGHT: Palette = Palette {
    bg: [243, 245, 244],
    footer: [255, 255, 255],
    line: [236, 239, 238],
    card: [255, 255, 255],
    card_border: [231, 235, 233],
    text: [16, 22, 19],
    secondary: [92, 102, 97],
    track: [230, 235, 233],
    accent: [18, 112, 68],
    accent_text: [255, 255, 255],
    accent_btn: [20, 108, 67],
    accent_btn_hover: [14, 88, 54],
    btn: [255, 255, 255],
    btn_hover: [243, 246, 245],
    btn_border: [213, 220, 217],
    green: [18, 112, 68],
    gray: [142, 152, 147],
    orange: [172, 78, 0],
    red: [194, 40, 28],
    amber: [156, 84, 0],
};

pub(crate) const DARK: Palette = Palette {
    bg: [13, 16, 15],
    footer: [21, 25, 23],
    line: [35, 41, 38],
    card: [21, 25, 23],
    card_border: [33, 39, 36],
    text: [240, 244, 242],
    secondary: [152, 164, 158],
    track: [42, 50, 46],
    accent: [74, 214, 146],
    accent_text: [255, 255, 255],
    accent_btn: [20, 116, 72],
    accent_btn_hover: [22, 132, 82],
    btn: [28, 34, 31],
    btn_hover: [37, 44, 40],
    btn_border: [50, 59, 54],
    green: [74, 214, 146],
    gray: [116, 128, 122],
    orange: [251, 146, 60],
    red: [248, 113, 113],
    amber: [251, 191, 36],
};

pub(super) fn colorref(c: Rgb) -> u32 {
    c[0] as u32 | (c[1] as u32) << 8 | (c[2] as u32) << 16
}

/// In-memory bitmap (BGRA, top-down) with its DC.
pub struct Canvas {
    pub(super) dc: gdi::HDC,
    pub(super) bmp: gdi::HBITMAP,
    pub(super) old: gdi::HGDIOBJ,
    pub(super) bits: *mut u8,
    pub width: i32,
    pub height: i32,
    /// Paints nothing: only notes the texts (see `read_texts`).
    dry: bool,
}

/// A text of the window and where it goes (physical pixels).
pub(crate) struct Painted {
    pub(crate) text: String,
    pub(crate) rect: (f32, f32, f32, f32),
    pub(crate) size: i32,
    pub(crate) bold: bool,
}

impl Painted {
    pub(crate) fn center(&self) -> (f32, f32) {
        let (x, y, w, h) = self.rect;
        (x + w / 2.0, y + h / 2.0)
    }

    /// Symbols of the icon font.
    pub(crate) fn is_icon(&self) -> bool {
        self.text.chars().all(|c| ('\u{E000}'..='\u{F8FF}').contains(&c))
    }
}

thread_local! {
    static PAINTED: std::cell::RefCell<Option<Vec<Painted>>> = const { std::cell::RefCell::new(None) };
}

/// Texts that `paint` leaves visible on a canvas of this size, without drawing: what a screen reader
/// is told is always what the window says.
pub(crate) fn read_texts(width: i32, height: i32, paint: impl FnOnce(&mut Canvas)) -> Vec<Painted> {
    let mut l = Canvas::new(1, 1);
    (l.dry, l.width, l.height) = (true, width, height);
    PAINTED.set(Some(Vec::new()));
    paint(&mut l);
    PAINTED.take().unwrap_or_default()
}

/// Notes a text instead of drawing it, when only reading.
fn note(f: &Font, s: &str, rect: (f32, f32, f32, f32)) -> bool {
    PAINTED.with_borrow_mut(|p| {
        let Some(p) = p else { return false };
        p.push(Painted { text: s.to_string(), rect, size: f.size, bold: f.semibold });
        true
    })
}

fn reading() -> bool {
    PAINTED.with_borrow(Option::is_some)
}

impl Canvas {
    pub fn new(width: i32, height: i32) -> Canvas {
        unsafe {
            let dc = gdi::CreateCompatibleDC(std::ptr::null_mut());
            let mut info: gdi::BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = std::mem::size_of::<gdi::BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = width;
            info.bmiHeader.biHeight = -height;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            let mut bits = std::ptr::null_mut();
            let bmp = gdi::CreateDIBSection(
                dc,
                &info,
                gdi::DIB_RGB_COLORS,
                &mut bits,
                std::ptr::null_mut(),
                0,
            );
            let old = gdi::SelectObject(dc, bmp);
            Canvas {
                dc,
                bmp,
                old,
                bits: bits as *mut u8,
                width,
                height,
                dry: false,
            }
        }
    }

    pub fn dc(&self) -> gdi::HDC {
        self.dc
    }

    /// BGRA pixels.
    pub fn pixels(&self) -> &[u8] {
        unsafe {
            gdi::GdiFlush();
            std::slice::from_raw_parts(self.bits, (self.width * self.height * 4) as usize)
        }
    }

    pub(super) fn pixels_mut(&mut self) -> &mut [u8] {
        unsafe {
            gdi::GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.width * self.height * 4) as usize)
        }
    }

    /// Anti-aliased rounded rectangle (coordinates in physical pixels).
    /// Uses fast zero-sqrt interior fills for straight edges and rounded-rect bodies,
    /// reserving SDF corner math strictly for the 4 small corner arcs.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn box_fill(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgb, alpha: f32) {
        self.box_shape((x, y, w, h), r, c, alpha, false);
    }

    /// Filled rounded rectangle with a 1-pixel border.
    pub(crate) fn box_frame(&mut self, (x, y, w, h): (f32, f32, f32, f32), r: f32, border: Rgb, bg: Rgb) {
        self.box_shape((x, y, w, h), r, border, 1.0, true);
        self.box_shape((x + 1.0, y + 1.0, w - 2.0, h - 2.0), r - 1.0, bg, 1.0, false);
    }

    /// `hollow` leaves out the inside of the rows without corners (all but 2 pixels per side), for a
    /// border whose surface is about to be painted over.
    pub(super) fn box_shape(&mut self, (x, y, w, h): (f32, f32, f32, f32), r: f32, c: Rgb, alpha: f32, hollow: bool) {
        if w <= 0.0 || h <= 0.0 || alpha <= 0.0 {
            return;
        }
        if self.dry {
            if alpha >= 1.0 && !hollow {
                // Whatever is under an opaque surface is no longer seen.
                PAINTED.with_borrow_mut(|p| {
                    p.iter_mut().for_each(|p| {
                        p.retain(|t| {
                            let (cx, cy) = t.center();
                            !(x..x + w).contains(&cx) || !(y..y + h).contains(&cy)
                        })
                    })
                });
            }
            return;
        }
        let (width, height) = (self.width, self.height);
        let px = self.pixels_mut();
        let r = r.max(0.0).min(w / 2.0).min(h / 2.0);
        let x0 = (x.floor() as i32).max(0);
        let x1 = ((x + w).ceil() as i32).min(width);
        let y0 = (y.floor() as i32).max(0);
        let y1 = ((y + h).ceil() as i32).min(height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }

        let fill_span = |px: &mut [u8], py: i32, sx0: i32, sx1: i32| {
            if sx0 >= sx1 {
                return;
            }
            let row_start = (py * width + sx0) as usize * 4;
            let row_end = (py * width + sx1) as usize * 4;
            if alpha >= 1.0 {
                // As 32-bit words: about 20x faster than writing 4-byte groups.
                let (a, words, b) = unsafe { px[row_start..row_end].align_to_mut::<u32>() };
                debug_assert!(a.is_empty() && b.is_empty(), "bitmap rows are 4-byte aligned");
                words.fill(u32::from_le_bytes([c[2], c[1], c[0], 255]));
            } else {
                let a_u = (alpha * 256.0).round() as u32;
                let inv_u = 256 - a_u;
                let (cb, cg, cr) = (c[2] as u32 * a_u, c[1] as u32 * a_u, c[0] as u32 * a_u);
                for chunk in px[row_start..row_end].as_chunks_mut::<4>().0 {
                    chunk[0] = ((chunk[0] as u32 * inv_u + cb) >> 8) as u8;
                    chunk[1] = ((chunk[1] as u32 * inv_u + cg) >> 8) as u8;
                    chunk[2] = ((chunk[2] as u32 * inv_u + cr) >> 8) as u8;
                    chunk[3] = 255;
                }
            }
        };

        let ix0 = (x.ceil() as i32).clamp(x0, x1);
        let ix1 = ((x + w).floor() as i32).clamp(ix0, x1);
        let iy0 = (y.ceil() as i32).clamp(y0, y1);
        let iy1 = ((y + h).floor() as i32).clamp(iy0, y1);

        // Fast path 1: straight rectangle (r == 0). Zero sqrt, SIMD-friendly interior fill.
        if r <= 0.001 {
            for py in y0..y1 {
                if py >= iy0 && py < iy1 {
                    if x0 < ix0 {
                        let cov =
                            ((x0 as f32 + 1.0).min(x + w) - (x0 as f32).max(x)).clamp(0.0, 1.0);
                        let a = cov * alpha;
                        if a > 0.0 {
                            let i = ((py * width + x0) * 4) as usize;
                            for (k, ch) in [2usize, 1, 0].into_iter().enumerate() {
                                px[i + k] =
                                    (px[i + k] as f32 * (1.0 - a) + c[ch] as f32 * a + 0.5) as u8;
                            }
                            px[i + 3] = 255;
                        }
                    }
                    fill_span(px, py, ix0, ix1);
                    if ix1 < x1 {
                        let pxl = ix1;
                        let cov =
                            ((pxl as f32 + 1.0).min(x + w) - (pxl as f32).max(x)).clamp(0.0, 1.0);
                        let a = cov * alpha;
                        if a > 0.0 {
                            let i = ((py * width + pxl) * 4) as usize;
                            for (k, ch) in [2usize, 1, 0].into_iter().enumerate() {
                                px[i + k] =
                                    (px[i + k] as f32 * (1.0 - a) + c[ch] as f32 * a + 0.5) as u8;
                            }
                            px[i + 3] = 255;
                        }
                    }
                } else {
                    let ycov = ((py as f32 + 1.0).min(y + h) - (py as f32).max(y)).clamp(0.0, 1.0);
                    for pxl in x0..x1 {
                        let xcov =
                            ((pxl as f32 + 1.0).min(x + w) - (pxl as f32).max(x)).clamp(0.0, 1.0);
                        let a = xcov * ycov * alpha;
                        if a > 0.0 {
                            let i = ((py * width + pxl) * 4) as usize;
                            for (k, ch) in [2usize, 1, 0].into_iter().enumerate() {
                                px[i + k] =
                                    (px[i + k] as f32 * (1.0 - a) + c[ch] as f32 * a + 0.5) as u8;
                            }
                            px[i + 3] = 255;
                        }
                    }
                }
            }
            return;
        }

        // Fast path 2: rounded rectangle — fast-fill flat interior spans, SDF only on the 4 corner boxes.
        let (cx, cy, hx, hy) = (x + w / 2.0, y + h / 2.0, w / 2.0 - r, h / 2.0 - r);
        let rx0 = ((x + r).ceil() as i32).clamp(ix0, ix1);
        let rx1 = ((x + w - r).floor() as i32).clamp(rx0, ix1);
        let ry0 = ((y + r).ceil() as i32).clamp(iy0, iy1);
        let ry1 = ((y + h - r).floor() as i32).clamp(ry0, iy1);

        let sdf_pixel = |px: &mut [u8], py: i32, pxl: i32| {
            let qx = (pxl as f32 + 0.5 - cx).abs() - hx;
            let qy = (py as f32 + 0.5 - cy).abs() - hy;
            let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
            let d = outside + qx.max(qy).min(0.0) - r;
            let cov = (0.5 - d).clamp(0.0, 1.0)
                * ((pxl as f32 + 1.0).min(x + w) - (pxl as f32).max(x)).clamp(0.0, 1.0)
                * ((py as f32 + 1.0).min(y + h) - (py as f32).max(y)).clamp(0.0, 1.0);
            let a = cov * alpha;
            if a > 0.0 {
                let i = ((py * width + pxl) * 4) as usize;
                for (k, ch) in [2usize, 1, 0].into_iter().enumerate() {
                    px[i + k] = (px[i + k] as f32 * (1.0 - a) + c[ch] as f32 * a + 0.5) as u8;
                }
                px[i + 3] = 255;
            }
        };

        for py in y0..y1 {
            if py >= ry0 && py < ry1 {
                for pxl in x0..ix0 {
                    sdf_pixel(px, py, pxl);
                }
                if hollow && ix1 - ix0 > 4 {
                    fill_span(px, py, ix0, ix0 + 2);
                    fill_span(px, py, ix1 - 2, ix1);
                } else {
                    fill_span(px, py, ix0, ix1);
                }
                for pxl in ix1..x1 {
                    sdf_pixel(px, py, pxl);
                }
            } else if py >= iy0 && py < iy1 {
                for pxl in x0..rx0 {
                    sdf_pixel(px, py, pxl);
                }
                fill_span(px, py, rx0, rx1);
                for pxl in rx1..x1 {
                    sdf_pixel(px, py, pxl);
                }
            } else {
                for pxl in x0..x1 {
                    sdf_pixel(px, py, pxl);
                }
            }
        }
    }

    /// Mixes `c` into every pixel of a rounded rectangle; `f(x, y)` (pixels from its corner) gives color and opacity.
    pub(super) fn shade(&mut self, (x, y, w, h): (f32, f32, f32, f32), r: f32, f: impl Fn(f32, f32) -> (Rgb, f32)) {
        if self.dry {
            return;
        }
        let (width, height) = (self.width, self.height);
        let r = r.min(w / 2.0).min(h / 2.0);
        let (cx, cy, hx, hy) = (x + w / 2.0, y + h / 2.0, w / 2.0 - r, h / 2.0 - r);
        let (x0, x1) = ((x.floor() as i32).max(0), ((x + w).ceil() as i32).min(width));
        let (y0, y1) = ((y.floor() as i32).max(0), ((y + h).ceil() as i32).min(height));
        let px = self.pixels_mut();
        for py in y0..y1 {
            let fy = py as f32 + 0.5;
            let qy = (fy - cy).abs() - hy;
            for pxl in x0..x1 {
                let fx = pxl as f32 + 0.5;
                let qx = (fx - cx).abs() - hx;
                let d = if qx > 0.0 && qy > 0.0 { (qx * qx + qy * qy).sqrt() - r } else { qx.max(qy) - r };
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                let (c, alpha) = f(fx - x, fy - y);
                let a = cov * alpha;
                if a <= 0.0 {
                    continue;
                }
                let i = ((py * width + pxl) * 4) as usize;
                for (k, ch) in [2usize, 1, 0].into_iter().enumerate() {
                    px[i + k] = (px[i + k] as f32 * (1.0 - a) + c[ch] as f32 * a + 0.5) as u8;
                }
                px[i + 3] = 255;
            }
        }
    }

    /// Diagonal gradient with faint concentric rings coming from the bottom-right corner. Computing it is
    /// the most expensive part of a frame, so the finished surface is kept and copied.
    pub(super) fn gradient(&mut self, (x, y, w, h): (f32, f32, f32, f32), r: f32, from: Rgb, to: Rgb, scale: f32) {
        if self.dry {
            return;
        }
        let (x, y, w, h) = (x.round() as i32, y.round() as i32, w.round() as i32, h.round() as i32);
        if w <= 0 || h <= 0 {
            return;
        }
        let key = (w, h, r.to_bits(), scale.to_bits(), from, to);
        GRADIENTS.with_borrow_mut(|cache| {
            if !cache.iter().any(|(k, _)| *k == key) {
                if cache.len() >= 4 {
                    cache.remove(0);
                }
                cache.push((key, gradient_colors(w, h, from, to, scale)));
            }
            let Some((_, colors)) = cache.iter().find(|(k, _)| *k == key) else { return };
            let (width, height) = (self.width, self.height);
            let px = self.pixels_mut();
            let corner = r.ceil() as i32;
            for row in 0.max(-y)..h.min(height - y) {
                // Straight part of the row: plain copy. Corners: anti-aliased.
                let inset = if row < corner || row >= h - corner { corner.min(w / 2) } else { 0 };
                let (a, b) = ((x + inset).max(0), (x + w - inset).min(width));
                if a < b {
                    let src = ((row * w + a - x) * 4) as usize;
                    let dst = ((((y + row) * width) + a) * 4) as usize;
                    let len = ((b - a) * 4) as usize;
                    px[dst..dst + len].copy_from_slice(&colors[src..src + len]);
                }
                let dy = (corner as f32 - row as f32 - 0.5).max(row as f32 + 0.5 - (h - corner) as f32);
                for col in (0..inset).chain(w - inset..w) {
                    let pxl = x + col;
                    if pxl < 0 || pxl >= width {
                        continue;
                    }
                    let dx = (corner as f32 - col as f32 - 0.5).max(col as f32 + 0.5 - (w - corner) as f32);
                    let cov = (corner as f32 + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
                    let (s, d) = (((row * w + col) * 4) as usize, ((((y + row) * width) + pxl) * 4) as usize);
                    for k in 0..3 {
                        px[d + k] = (px[d + k] as f32 * (1.0 - cov) + colors[s + k] as f32 * cov + 0.5) as u8;
                    }
                    px[d + 3] = 255;
                }
            }
        });
    }

    /// Rounded bar filled with diagonal stripes.
    pub(super) fn hatch(&mut self, area: (f32, f32, f32, f32), r: f32, c: Rgb, scale: f32) {
        let period = 6.0 * scale;
        // The stripes depend only on `x + y`: one entry per diagonal.
        let start = (0.5 - area.0.rem_euclid(1.0)).rem_euclid(1.0) + (0.5 - area.1.rem_euclid(1.0)).rem_euclid(1.0);
        let stripes: Vec<f32> = (0..(area.2 + area.3).max(0.0) as usize + 3)
            .map(|k| {
                let d = (((k as f32 + start) / period).fract() - 0.5).abs() * period * std::f32::consts::FRAC_1_SQRT_2;
                (d - 0.9 * scale + 0.5).clamp(0.0, 1.0) * 0.75
            })
            .collect();
        self.shade(area, r, |x, y| {
            let k = ((x + y - start).max(0.0) + 0.5) as usize;
            (c, stripes.get(k).copied().unwrap_or(0.0))
        });
    }

    /// Half-circle gauge: `(cx, cy)` is the center of its flat side.
    pub(super) fn gauge(&mut self, (cx, cy): (f32, f32), radius: f32, thick: f32, fraction: f32, track: Rgb, c: Rgb) {
        use std::f32::consts::PI;
        let mid = radius - thick / 2.0;
        let end = fraction.clamp(0.0, 1.0) * PI;
        let half = thick / 2.0;
        let (inner, outer) = ((mid - half - 0.5).max(0.0), mid + half + 0.5);
        let area = (cx - radius - 1.0, cy - radius - 1.0, radius * 2.0 + 2.0, radius + 1.0);
        for (color, limit) in [(track, PI), (c, end)] {
            // Nothing to fill, or a track that the full gauge would cover.
            if limit <= 0.0 || (color == track && end >= PI) {
                continue;
            }
            self.shade(area, 0.0, |x, y| {
                let (dx, dy) = (x - radius - 1.0, radius + 1.0 - y);
                let d2 = dx * dx + dy * dy;
                if d2 < inner * inner || d2 > outer * outer {
                    return (color, 0.0);
                }
                let ring = half - (d2.sqrt() - mid).abs() + 0.5;
                if ring <= 0.0 {
                    return (color, 0.0);
                }
                let angle = PI - dy.atan2(dx);
                (color, ring.min(1.0) * ((limit - angle) * mid + 0.5).clamp(0.0, 1.0))
            });
            for a in [0.0, limit] {
                let (px, py) = (cx - mid * a.cos(), cy - mid * a.sin());
                self.box_fill(px - half, py - half, thick, thick, half, color, 1.0);
            }
        }
    }

    /// Saves the pixels of an area `(x0, y0, x1, y1)` into `saved`, or puts them back.
    pub(super) fn copy_area(&mut self, (x0, y0, x1, y1): (i32, i32, i32, i32), saved: &mut Vec<u8>, save: bool) {
        if self.dry {
            return;
        }
        let (x0, x1, width) = (x0.clamp(0, self.width), x1.clamp(0, self.width), self.width);
        let (y0, y1) = (y0.clamp(0, self.height), y1.clamp(0, self.height));
        let len = ((x1 - x0).max(0) * 4) as usize;
        if len == 0 {
            return;
        }
        let px = self.pixels_mut();
        if save {
            saved.clear();
            for row in y0..y1 {
                let at = ((row * width + x0) * 4) as usize;
                saved.extend_from_slice(&px[at..at + len]);
            }
        } else {
            for (row, line) in (y0..y1).zip(saved.chunks_exact(len)) {
                let at = ((row * width + x0) * 4) as usize;
                px[at..at + len].copy_from_slice(line);
            }
        }
    }

    /// Unpremultiplied RGBA image.
    pub(crate) fn image(&mut self, rgba: &[u8], n: i32, x: i32, y: i32) {
        if self.dry {
            return;
        }
        let width = self.width;
        let px = self.pixels_mut();
        for j in 0..n {
            for i in 0..n {
                let s = ((j * n + i) * 4) as usize;
                let a = rgba[s + 3] as f32 / 255.0;
                let d = (((y + j) * width + x + i) * 4) as usize;
                for (k, channel) in [2usize, 1, 0].into_iter().enumerate() {
                    px[d + k] =
                        (px[d + k] as f32 * (1.0 - a) + rgba[s + channel] as f32 * a).round() as u8;
                }
            }
        }
    }
}

impl Canvas {
    /// Opaque BGRA square of `n` pixels with rounded corners, clipped to the canvas.
    pub(super) fn thumb(&mut self, bgra: &[u8], n: i32, (x, y): (i32, i32), r: f32) {
        if self.dry {
            return;
        }
        let (width, height) = (self.width, self.height);
        let px = self.pixels_mut();
        let corner = r.ceil() as i32;
        for j in (-y).max(0)..n.min(height - y) {
            let near = j < corner || j >= n - corner;
            for i in (-x).max(0)..n.min(width - x) {
                let s = ((j * n + i) * 4) as usize;
                let d = (((y + j) * width + x + i) * 4) as usize;
                if near && (i < corner || i >= n - corner) {
                    let dx = (r - (i.min(n - 1 - i) as f32 + 0.5)).max(0.0);
                    let dy = (r - (j.min(n - 1 - j) as f32 + 0.5)).max(0.0);
                    let a = (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
                    for k in 0..3 {
                        px[d + k] = (px[d + k] as f32 * (1.0 - a) + bgra[s + k] as f32 * a).round() as u8;
                    }
                } else {
                    px[d..d + 4].copy_from_slice(&bgra[s..s + 4]);
                }
            }
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            gdi::SelectObject(self.dc, self.old);
            gdi::DeleteObject(self.bmp);
            gdi::DeleteDC(self.dc);
        }
    }
}

pub(super) type GradientKey = (i32, i32, u32, u32, Rgb, Rgb);

thread_local! {
    /// Last few gradient surfaces (BGRA), by size, radius, scale, and colors.
    static GRADIENTS: std::cell::RefCell<Vec<(GradientKey, Vec<u8>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub(super) fn gradient_colors(w: i32, h: i32, from: Rgb, to: Rgb, scale: f32) -> Vec<u8> {
    let (wf, hf) = (w as f32, h as f32);
    let (ox, oy, step) = (wf * 0.98, hf * 1.15, 30.0 * scale);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for row in 0..h {
        for col in 0..w {
            let (x, y) = (col as f32 + 0.5, row as f32 + 0.5);
            let k = (x / wf * 0.65 + y / hf * 0.35).clamp(0.0, 1.0);
            let dist = ((x - ox).powi(2) + (y - oy).powi(2)).sqrt();
            let ring = (1.0 - ((dist / step).fract() - 0.5).abs() * step / scale).clamp(0.0, 1.0);
            let glow = if dist < step * 6.5 { ring * 0.10 } else { 0.0 };
            for i in [2, 1, 0] {
                let v = from[i] as f32 + (to[i] as f32 - from[i] as f32) * k;
                out.push((v + (255.0 - v) * glow) as u8);
            }
            out.push(255);
        }
    }
    out
}

/// Handle to a font owned by the per-thread cache (creating fonts on every frame is slow).
#[derive(Clone, Copy)]
pub(crate) struct Font {
    pub(super) h: gdi::HFONT,
    pub(super) size: i32,
    pub(super) semibold: bool,
    pub(super) family: &'static str,
}

thread_local! {
    /// Fonts by (pixel size, semibold, family). Never freed: there are about 15 per display scale.
    static FONTS: std::cell::RefCell<std::collections::HashMap<(i32, bool, &'static str), gdi::HFONT>> =
        std::cell::RefCell::default();
}

impl Font {
    pub(crate) fn new(em: f32, semibold: bool) -> Font {
        Self::family(em, semibold, crate::ui_font::family())
    }

    /// Another font family (e.g. "Segoe MDL2 Assets" for icons).
    pub(crate) fn family(em: f32, semibold: bool, family: &'static str) -> Font {
        let size = em.round() as i32;
        let h = FONTS.with_borrow_mut(|fonts| {
            *fonts.entry((size, semibold, family)).or_insert_with(|| {
                let name: Vec<u16> = family.encode_utf16().chain([0]).collect();
                let weight = if semibold { 600 } else { 400 };
                unsafe {
                    gdi::CreateFontW(
                        -size,
                        0,
                        0,
                        0,
                        weight,
                        0,
                        0,
                        0,
                        1,
                        0,
                        0,
                        // ClearType does not smooth vertically and tints thin strokes: large text and icons use grayscale.
                        if size >= 26 || family.starts_with("Segoe MDL2") { gdi::ANTIALIASED_QUALITY } else { gdi::CLEARTYPE_QUALITY } as u32,
                        0,
                        name.as_ptr(),
                    )
                }
            })
        });
        Font { h, size, semibold, family }
    }

    /// Font handle able to draw `s`: names in other scripts need the system font.
    pub(super) fn handle_for(&self, s: &str) -> gdi::HFONT {
        if self.family == crate::ui_font::family() && !crate::ui_font::covers(s) {
            Self::family(self.size as f32, self.semibold, crate::ui_font::FALLBACK).h
        } else {
            self.h
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Align {
    Left,
    Right,
    Center,
}

pub(crate) fn text(dc: gdi::HDC, f: &Font, s: &str, c: Rgb, r: (f32, f32, f32, f32), al: Align) {
    if s.is_empty() {
        return; // DrawTextW with a dangling empty string pointer fails
    }
    if reading() {
        let w = text_width(dc, f, s).min(r.2);
        let x = r.0 + match al {
            Align::Left => 0.0,
            Align::Center => (r.2 - w) / 2.0,
            Align::Right => r.2 - w,
        };
        note(f, s, (x, r.1, w, r.3));
        return;
    }
    let w: Vec<u16> = s.encode_utf16().collect();
    let mut rc = RECT {
        left: r.0.round() as i32,
        top: r.1.round() as i32,
        right: (r.0 + r.2).round() as i32,
        bottom: (r.1 + r.3).round() as i32,
    };
    unsafe {
        let old = gdi::SelectObject(dc, f.handle_for(s));
        gdi::SetTextColor(dc, colorref(c));
        gdi::SetBkMode(dc, gdi::TRANSPARENT as i32);
        // Text that fits is drawn directly (half the cost of DrawTextW, which is only needed to
        // shorten with an ellipsis).
        let mut size = std::mem::zeroed();
        if gdi::GetTextExtentPoint32W(dc, w.as_ptr(), w.len() as i32, &mut size) != 0
            && size.cx <= rc.right - rc.left
        {
            let room = rc.right - rc.left - size.cx;
            let x = rc.left
                + match al {
                    Align::Left => 0,
                    Align::Center => room / 2,
                    Align::Right => room,
                };
            let y = rc.top + (rc.bottom - rc.top - size.cy) / 2;
            // Icon strokes are hairlines: a second pass gives them the weight of the text next to them.
            for _ in 0..if f.family.starts_with("Segoe MDL2") { 2 } else { 1 } {
                gdi::ExtTextOutW(dc, x, y, 0, std::ptr::null(), w.as_ptr(), w.len() as u32, std::ptr::null());
            }
            gdi::SelectObject(dc, old);
            return;
        }
        let al = match al {
            Align::Left => gdi::DT_LEFT,
            Align::Right => gdi::DT_RIGHT,
            Align::Center => gdi::DT_CENTER,
        };
        gdi::DrawTextW(
            dc,
            w.as_ptr(),
            w.len() as i32,
            &mut rc,
            al | gdi::DT_SINGLELINE | gdi::DT_VCENTER | gdi::DT_END_ELLIPSIS | gdi::DT_NOPREFIX,
        );
        gdi::SelectObject(dc, old);
    }
}

pub(crate) fn text_width(dc: gdi::HDC, f: &Font, s: &str) -> f32 {
    let w: Vec<u16> = s.encode_utf16().collect();
    unsafe {
        let old = gdi::SelectObject(dc, f.handle_for(s));
        let mut size = std::mem::zeroed();
        gdi::GetTextExtentPoint32W(dc, w.as_ptr(), w.len() as i32, &mut size);
        gdi::SelectObject(dc, old);
        size.cx as f32
    }
}

/// Multi-line text (word-wrapped), aligned top-left.
pub(crate) fn wrapped_text(dc: gdi::HDC, f: &Font, s: &str, c: Rgb, r: (f32, f32, f32, f32)) {
    if s.is_empty() || note(f, s, r) {
        return;
    }
    let w: Vec<u16> = s.encode_utf16().collect();
    let mut rc = RECT {
        left: r.0.round() as i32,
        top: r.1.round() as i32,
        right: (r.0 + r.2).round() as i32,
        bottom: (r.1 + r.3).round() as i32,
    };
    unsafe {
        let old = gdi::SelectObject(dc, f.handle_for(s));
        gdi::SetTextColor(dc, colorref(c));
        gdi::SetBkMode(dc, gdi::TRANSPARENT as i32);
        if let Some((lines, line_h)) = wrap_lines(dc, &w, rc.right - rc.left, rc.bottom - rc.top) {
            for (n, line) in lines.into_iter().enumerate() {
                let y = rc.top + n as i32 * line_h;
                let line = &w[line];
                gdi::ExtTextOutW(dc, rc.left, y, 0, std::ptr::null(), line.as_ptr(), line.len() as u32, std::ptr::null());
            }
            gdi::SelectObject(dc, old);
            return;
        }
        gdi::DrawTextW(
            dc,
            w.as_ptr(),
            w.len() as i32,
            &mut rc,
            gdi::DT_LEFT | gdi::DT_WORDBREAK | gdi::DT_END_ELLIPSIS | gdi::DT_NOPREFIX,
        );
        gdi::SelectObject(dc, old);
    }
}

/// Splits text at spaces so that each line fits in `width`; also returns the line height. It measures once,
/// several times cheaper than `DrawTextW`. `None` if a word or the whole text does not fit, or has no Latin
/// word breaks: `DrawTextW` handles those.
pub(super) fn wrap_lines(dc: gdi::HDC, w: &[u16], width: i32, height: i32) -> Option<(Vec<std::ops::Range<usize>>, i32)> {
    const SPACE: u16 = b' ' as u16;
    const NEWLINE: u16 = b'\n' as u16;
    if w.iter().any(|&c| (c < SPACE && c != NEWLINE) || c >= 0x2e80) {
        return None;
    }
    // `ends[i]`: width of the text up to and including character `i`.
    let mut ends = vec![0i32; w.len()];
    let mut size = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        gdi::GetTextExtentExPointW(dc, w.as_ptr(), w.len() as i32, 0, std::ptr::null_mut(), ends.as_mut_ptr(), &mut size)
    };
    if ok == 0 || size.cy <= 0 {
        return None;
    }
    let (mut lines, mut start, mut space) = (Vec::new(), 0, None);
    for (i, &c) in w.iter().enumerate() {
        if c == NEWLINE {
            lines.push(start..i);
            (start, space) = (i + 1, None);
            continue;
        }
        if c == SPACE {
            space = Some(i);
            continue;
        }
        let before = if start == 0 { 0 } else { ends[start - 1] };
        if ends[i] - before > width {
            let at = space?;
            lines.push(start..at);
            (start, space) = (at + 1, None);
            if ends[i] - ends[at] > width {
                return None;
            }
        }
    }
    lines.push(start..w.len());
    (lines.len() as i32 * size.cy <= height).then_some((lines, size.cy))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: Rgb) -> f64 {
        let lin = |v: u8| {
            let v = v as f64 / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
    }

    fn contrast(a: Rgb, b: Rgb) -> f64 {
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn primary_button_text_is_readable_in_both_themes() {
        for p in [&LIGHT, &DARK] {
            assert!(contrast(p.accent_text, p.accent_btn) >= 4.5);
            assert!(contrast(p.accent_text, p.accent_btn_hover) >= 4.5);
            assert!(contrast(p.text, p.btn) >= 4.5);
        }
    }

    #[test]
    fn release_phase_is_readable_on_card() {
        for p in [&LIGHT, &DARK] {
            assert!(
                contrast(p.amber, p.card) >= 4.5,
                "{:.2}",
                contrast(p.amber, p.card)
            );
        }
    }

    #[test]
    fn body_and_status_text_is_readable_in_both_themes() {
        for (name, p) in [("light", &LIGHT), ("dark", &DARK)] {
            for (role, c) in [
                ("text", p.text),
                ("secondary", p.secondary),
                ("accent", p.accent),
                ("green", p.green),
                ("orange", p.orange),
                ("red", p.red),
            ] {
                for (surface, bg) in [("card", p.card), ("bg", p.bg)] {
                    let ratio = contrast(c, bg);
                    assert!(ratio >= 4.5, "{name}: {role} on {surface} = {ratio:.2}");
                }
            }
        }
    }
}
