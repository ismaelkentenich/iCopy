//! Renders the tray progress panel in several states (light and dark) to a PNG,
//! for reviewing without opening the tray. Usage: `cargo run --example panel_demo -- output.png [scale]`

// Draws with GDI: Windows only.
#[cfg(windows)]
mod demo {
    use icopia::tray::panel::{view, Measurements};
    use icopia::tray::panel_gdi::{self, Button, Canvas};
    use icopia::tray::state::{Detail, Phase, Round, UiState};

    pub fn main() {
        let mut args = std::env::args().skip(1);
        let output = args.next().expect("PNG path");
        let scale: f32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(1.5);
        let detail = Detail {
            verified_bytes: 108_400_000_000,
            total_bytes: 210_000_000_000,
            with_error: 0,
            last_listing: Some(1_000_000 - 5 * 60),
            current: Some("IMG_4821.HEIC (original)".into()),
            round: Some(Round { files: 9_400, bytes: 102_000_000_000, base_bytes: 54_000_000_000 }),
            next_round: Some(1_000_000 + 3 * 3600 + 55 * 60),
            refreshing_links: false,
            in_flight_bytes: 0,
            expected_listing: None,
        };
        let states = [
            (UiState { phase: Phase::Copying { done: 812, total: 9_400 }, verified: 18_200, total: 35_000, detail: detail.clone() }, Some(29_300_000.0), None, 0.3),
            (UiState { phase: Phase::Idle, verified: 35_000, total: 35_000, detail: Detail { verified_bytes: 210_000_000_000, current: None, ..detail.clone() } }, None, Some(Button::Folder), 0.0),
            (UiState { phase: Phase::Paused, verified: 18_200, total: 35_000, detail: Detail { with_error: 3, current: None, ..detail.clone() } }, None, Some(Button::Pause), 0.0),
            (UiState { phase: Phase::Listing { seen: 3_225 }, verified: 18_200, total: 35_000, detail: Detail { expected_listing: Some(19_570), current: None, round: None, ..detail.clone() } }, None, None, 0.7),
        ];
        let (w, h) = ((panel_gdi::WIDTH as f32 * scale).round() as i32, (panel_gdi::HEIGHT as f32 * scale).round() as i32);
        let gap = 24;
        let (width, height) = ((w + gap) * states.len() as i32 + gap, (h + gap) * 2 + gap);
        let mut sheet = vec![128u8; (width * height * 4) as usize];
        for (row, dark) in [false, true].into_iter().enumerate() {
            for (col, (e, speed, hover, pulse)) in states.iter().enumerate() {
                let mut l = Canvas::new(w, h);
                panel_gdi::paint(&mut l, &view(e, Measurements { bytes_per_sec: *speed, items_per_sec: Some(1250.0 / 60.0), last_round_avg: Some(24_600_000.0) }, 1_000_000), dark, scale, *hover, *pulse);
                let px = l.pixels();
                let (ox, oy) = (gap + col as i32 * (w + gap), gap + row as i32 * (h + gap));
                for y in 0..h {
                    for x in 0..w {
                        let s = ((y * w + x) * 4) as usize;
                        let d = (((oy + y) * width + ox + x) * 4) as usize;
                        sheet[d..d + 4].copy_from_slice(&[px[s + 2], px[s + 1], px[s], 255]);
                    }
                }
            }
        }
        let file = std::fs::File::create(&output).unwrap();
        let mut enc = png::Encoder::new(file, width as u32, height as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&sheet).unwrap();
    }
}

fn main() {
    #[cfg(windows)]
    demo::main();
    #[cfg(not(windows))]
    eprintln!("This example draws with GDI: Windows only.");
}
