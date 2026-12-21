//! Generates `assets/icopia.ico` (16-256 px) and `assets/icopia-aviso.png` (notification icon)
//! from `tray::icon` rendering.
//! Usage: `cargo run --example generate_icon [preview.png]`
use icopia::tray::icon::{self, APP};
use icopia::tray::state::Color;
use std::path::Path;

const SIZES: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];

fn png(rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Best);
    enc.write_header().unwrap().write_image_data(rgba).unwrap();
    out
}

/// ICO entry in 32-bit DIB format (bottom-up BGRA + AND mask).
fn dib(rgba: &[u8], n: u32) -> Vec<u8> {
    let mask_row = n.div_ceil(32) * 4;
    let mut out = Vec::new();
    for v in [40u32, n, n * 2] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(n * n * 4 + mask_row * n).to_le_bytes());
    out.extend_from_slice(&[0; 16]);
    for y in (0..n).rev() {
        for x in 0..n {
            let i = ((y * n + x) * 4) as usize;
            out.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }
    for y in (0..n).rev() {
        let mut row = vec![0u8; mask_row as usize];
        for x in 0..n {
            if rgba[((y * n + x) * 4 + 3) as usize] < 128 {
                row[(x / 8) as usize] |= 0x80 >> (x % 8);
            }
        }
        out.extend_from_slice(&row);
    }
    out
}

fn ico() -> Vec<u8> {
    let images: Vec<(u32, Vec<u8>)> = SIZES
        .iter()
        .map(|&n| {
            let px = icon::paint(n, APP);
            (n, if n >= 256 { png(&px, n, n) } else { dib(&px, n) })
        })
        .collect();
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (n, data) in &images {
        let side = if *n >= 256 { 0 } else { *n as u8 };
        out.extend_from_slice(&[side, side, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in &images {
        out.extend_from_slice(data);
    }
    out
}

/// Sheet with all sizes (at 1x and 4x zoom) on light and dark backgrounds,
/// plus the tray colors.
fn preview(path: &Path) {
    let (width, height) = (1400u32, 760u32);
    let mut canvas = vec![0u8; (width * height * 4) as usize];
    let put = |x: u32, y: u32, c: [u8; 4], canvas: &mut Vec<u8>| {
        let i = ((y * width + x) * 4) as usize;
        let a = c[3] as f32 / 255.0;
        for k in 0..3 {
            canvas[i + k] = (c[k] as f32 * a + canvas[i + k] as f32 * (1.0 - a)).round() as u8;
        }
        canvas[i + 3] = 255;
    };
    for y in 0..height {
        let gray = if y < height / 2 { 243 } else { 32 };
        for x in 0..width {
            put(x, y, [gray, gray, gray, 255], &mut canvas);
        }
    }
    let draw = |px: &[u8], n: u32, ox: u32, oy: u32, zoom: u32, canvas: &mut Vec<u8>| {
        for y in 0..n * zoom {
            for x in 0..n * zoom {
                let i = (((y / zoom) * n + x / zoom) * 4) as usize;
                put(ox + x, oy + y, [px[i], px[i + 1], px[i + 2], px[i + 3]], canvas);
            }
        }
    };
    for oy in [12u32, height / 2 + 12] {
        let mut x = 12;
        for &n in &SIZES[..7] {
            let px = icon::paint(n, APP);
            draw(&px, n, x, oy, 1, &mut canvas);
            draw(&px, n, x, oy + 80, 4, &mut canvas);
            x += n * 4 + 12;
        }
        let px = icon::paint(256, APP);
        draw(&px, 256, width - 268, oy + 80, 1, &mut canvas);
        let mut x = 12;
        for c in [Color::Gray, Color::Blue, Color::Orange, Color::Red] {
            for &n in &[16u32, 20, 24, 32] {
                let (px, _, _) = icon::rgba(c, n);
                draw(&px, n, x, oy + 340 - n, 1, &mut canvas);
                x += n + 6;
            }
            x += 18;
        }
    }
    std::fs::write(path, png(&canvas, width, height)).unwrap();
}

fn main() {
    // `--png <n> <file>`: single n x n px PNG only (for macOS .icns, up to 1024).
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [opt, n, file] = args.as_slice() {
        if opt == "--png" {
            let n: u32 = n.parse().expect("size in pixels");
            std::fs::write(file, png(&icon::paint(n, APP), n, n)).unwrap();
            return;
        }
    }
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    std::fs::create_dir_all(&assets).unwrap();
    std::fs::write(assets.join("icopia.ico"), ico()).unwrap();
    std::fs::write(assets.join("icopia-aviso.png"), png(&icon::paint(96, APP), 96, 96)).unwrap();
    if let Some(path) = std::env::args().nth(1) {
        preview(Path::new(&path));
    }
    println!("icon generated in {}", assets.display());
}
