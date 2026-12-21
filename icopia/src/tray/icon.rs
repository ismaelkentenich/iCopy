//! Drawing of the icopia icon: rounded square with gradient and a white cloud with a
//! download arrow (and, at larger sizes, the drive where the backup lands).
//! Used for the tray (tinted by status) and to generate `assets/icopia.ico`
//! (`cargo run --example generar_icono`).
use crate::tray::state::Color;

/// Background gradient: from top-left to bottom-right.
#[derive(Clone, Copy)]
pub struct Palette {
    pub light: [u8; 3],
    pub dark: [u8; 3],
}

pub const APP: Palette = Palette { light: [64, 176, 255], dark: [36, 92, 232] };

pub fn palette(color: Color) -> Palette {
    match color {
        Color::Gray => Palette { light: [158, 165, 176], dark: [104, 112, 126] },
        Color::Blue => APP,
        Color::Orange => Palette { light: [255, 186, 72], dark: [240, 118, 0] },
        Color::Red => Palette { light: [255, 112, 104], dark: [206, 36, 36] },
    }
}

/// Tray icon of `n`x`n` pixels in the status color.
pub fn rgba(color: Color, n: u32) -> (Vec<u8>, u32, u32) {
    (paint(n, palette(color)), n, n)
}

/// macOS menu bar "template" icon: only the glyph (arrow and tray) in black on
/// transparent; the OS tints it according to the theme. Extracted from the white glyph of the normal icon.
pub fn template(n: u32) -> Vec<u8> {
    let (rgba, _, _) = rgba(Color::Blue, n);
    rgba.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| {
            // The white (glyph) has all three channels high; the colored background does not.
            let white = p[0].min(p[1]).min(p[2]) as f32 / 255.0;
            let strength = ((white - 0.55) / 0.45).clamp(0.0, 1.0);
            [0, 0, 0, (p[3] as f32 * strength).round() as u8]
        })
        .collect()
}

/// Rectangle with rounded corners (coordinates in the 32-unit grid).
struct RoundedBox {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    r: f32,
}

impl RoundedBox {
    fn contains(&self, x: f32, y: f32) -> bool {
        if x < self.x0 || x > self.x1 || y < self.y0 || y > self.y1 {
            return false;
        }
        let r = self.r.min((self.x1 - self.x0) / 2.0).min((self.y1 - self.y0) / 2.0);
        let cx = x.clamp(self.x0 + r, self.x1 - r);
        let cy = y.clamp(self.y0 + r, self.y1 - r);
        (x - cx).powi(2) + (y - cy).powi(2) <= r * r
    }
}

fn circle(x: f32, y: f32, cx: f32, cy: f32, r: f32) -> bool {
    (x - cx).powi(2) + (y - cy).powi(2) <= r * r
}

/// Design on a 32x32 unit grid. Below 32 px a simplified version is drawn
/// (larger cloud, no drive) with straight edges aligned to pixels.
struct Design {
    background: RoundedBox,
    cloud_base: RoundedBox,
    cloud_large: (f32, f32, f32),
    cloud_small: (f32, f32, f32),
    /// Arrow cut out of the cloud: (x0, x1, y0) of shaft, (base y, half-width, tip y) of head.
    shaft: (f32, f32, f32),
    head: (f32, f32, f32),
    drive: Option<RoundedBox>,
    led: Option<(f32, f32, f32)>,
}

impl Design {
    fn for_size(n: u32) -> Self {
        // Snap a coordinate to the nearest pixel edge.
        let k = n as f32 / 32.0;
        let snap = |v: f32| (v * k).round() / k;
        if n < 32 {
            Design {
                background: RoundedBox { x0: 0.0, y0: 0.0, x1: 32.0, y1: 32.0, r: 7.0 },
                cloud_base: RoundedBox { x0: snap(4.0), y0: snap(15.0), x1: snap(28.0), y1: snap(26.0), r: 5.5 },
                cloud_large: (18.5, 14.0, 7.5),
                cloud_small: (10.5, 16.5, 5.5),
                shaft: (snap(14.0), snap(18.0), 9.0),
                head: (16.0, 6.5, 22.5),
                drive: None,
                led: None,
            }
        } else {
            Design {
                background: RoundedBox { x0: 1.0, y0: 1.0, x1: 31.0, y1: 31.0, r: 7.0 },
                cloud_base: RoundedBox { x0: 6.5, y0: 12.0, x1: 25.5, y1: 20.5, r: 4.25 },
                cloud_large: (18.0, 11.0, 6.25),
                cloud_small: (11.5, 13.5, 4.25),
                shaft: (14.75, 17.25, 8.0),
                head: (14.0, 4.5, 18.5),
                drive: Some(RoundedBox { x0: 8.0, y0: 22.5, x1: 24.0, y1: 27.0, r: 2.25 }),
                led: Some((20.75, 24.75, 1.0)),
            }
        }
    }

    fn in_background(&self, x: f32, y: f32) -> bool {
        self.background.contains(x, y)
    }

    fn in_glyph(&self, x: f32, y: f32) -> bool {
        let (gx, gy, gr) = self.cloud_large;
        let (cx, cy, cr) = self.cloud_small;
        let cloud = self.cloud_base.contains(x, y) || circle(x, y, gx, gy, gr) || circle(x, y, cx, cy, cr);
        if cloud {
            let (p0, p1, py) = self.shaft;
            let (hy, hw, tip) = self.head;
            let in_shaft = x >= p0 && x <= p1 && y >= py && y <= hy + 0.5;
            let center = (p0 + p1) / 2.0;
            let in_head = y >= hy && y <= tip && (x - center).abs() <= hw * (tip - y) / (tip - hy);
            return !(in_shaft || in_head);
        }
        match (&self.drive, self.led) {
            (Some(d), Some((lx, ly, lr))) => d.contains(x, y) && !circle(x, y, lx, ly, lr),
            _ => false,
        }
    }
}

/// Paints the icon at `n`x`n` pixels (unpremultiplied RGBA) with supersampling.
pub fn paint(n: u32, p: Palette) -> Vec<u8> {
    let d = Design::for_size(n);
    let ss: u32 = if n <= 64 { 8 } else { 4 };
    let total = (ss * ss) as f32;
    let scale = 32.0 / n as f32;
    let mut v = Vec::with_capacity((n * n * 4) as usize);
    for py in 0..n {
        for px in 0..n {
            let (mut bg, mut glyph) = (0u32, 0u32);
            for sy in 0..ss {
                for sx in 0..ss {
                    let x = (px as f32 + (sx as f32 + 0.5) / ss as f32) * scale;
                    let y = (py as f32 + (sy as f32 + 0.5) / ss as f32) * scale;
                    if d.in_background(x, y) {
                        bg += 1;
                        if d.in_glyph(x, y) {
                            glyph += 1;
                        }
                    }
                }
            }
            if bg == 0 {
                v.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            let cx = (px as f32 + 0.5) * scale;
            let cy = (py as f32 + 0.5) * scale;
            let t = ((cy + cx * 0.4) / (32.0 * 1.4)).clamp(0.0, 1.0);
            let white = glyph as f32 / bg as f32;
            let mut rgb = [0u8; 3];
            for (i, channel) in rgb.iter_mut().enumerate() {
                let base = p.light[i] as f32 + (p.dark[i] as f32 - p.light[i] as f32) * t;
                *channel = (base + (255.0 - base) * white).round() as u8;
            }
            let alpha = (bg as f32 / total * 255.0).round() as u8;
            v.extend_from_slice(&[rgb[0], rgb[1], rgb[2], alpha]);
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(v: &[u8], n: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * n + x) * 4) as usize;
        [v[i], v[i + 1], v[i + 2], v[i + 3]]
    }

    #[test]
    fn template_only_black_glyph() {
        let n = 44;
        let v = template(n);
        assert_eq!(v.len(), (n * n * 4) as usize);
        assert!(v.as_chunks::<4>().0.iter().all(|p| p[..3] == [0, 0, 0]), "all black");
        let opaque = v.as_chunks::<4>().0.iter().filter(|p| p[3] > 200).count();
        let transparent = v.as_chunks::<4>().0.iter().filter(|p| p[3] == 0).count();
        assert!(opaque > 30, "has glyph ({opaque})");
        assert!(transparent > opaque, "colored background disappears");
        assert_eq!(pixel(&v, n, n / 2, 2)[3], 0, "colored square border is gone");
    }

    #[test]
    fn size_and_pixels() {
        for n in [16, 20, 24, 32] {
            let (v, w, h) = rgba(Color::Blue, n);
            assert_eq!((w, h, v.len()), (n, n, (n * n * 4) as usize));
            assert_eq!(pixel(&v, n, 0, 0)[3], 0, "transparent corner");
        }
        let (v, _, _) = rgba(Color::Orange, 32);
        assert_eq!(pixel(&v, 32, 10, 15), [255, 255, 255, 255], "white cloud");
        let bg = pixel(&v, 32, 16, 2);
        assert_eq!(bg[3], 255);
        assert!(bg[0] > 200 && bg[2] < 100, "orange background: {bg:?}");
        let arrow = pixel(&v, 32, 16, 12);
        assert!(arrow[2] < 100, "arrow is cut out of the cloud: {arrow:?}");
    }
}
