//! Renders a single "Copying…" panel with sample data (none real) to a PNG, for the README
//! social image. Usage:
//! `cargo run --example panel_social -- output.png [scale] [dark|light] [copying|deleting|released]`
//! (`deleting` and `released` add the "Free up iCloud space" section).

// Draws with GDI: Windows only.
#[cfg(windows)]
mod demo {
    use icopia::release_progress::{ReleasePhase, ReleaseProgress};
    use icopia::tray::panel::{release_view, view, Measurements};
    use icopia::tray::panel_gdi::{self, Canvas};
    use icopia::tray::state::{Detail, Phase, Round, UiState};

    pub fn main() {
        let mut args = std::env::args().skip(1);
        let output = args.next().expect("PNG path");
        let scale: f32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(2.0);
        let dark = args.next().map(|s| s != "light").unwrap_or(true);
        let mode = args.next().unwrap_or_else(|| "copying".into());
        let now = 1_000_000;
        // 285 GB round, 64% done, at 45 MB/s -> ~38 min remaining.
        let state = UiState {
            phase: Phase::Copying { done: 9_850, total: 15_390 },
            verified: 18_346,
            total: 24_224,
            detail: Detail {
                verified_bytes: 207_400_000_000,
                total_bytes: 310_000_000_000,
                with_error: 0,
                last_listing: Some(now - 4 * 60),
                current: Some("IMG_4821.HEIC (original)".into()),
                round: Some(Round { files: 15_390, bytes: 285_000_000_000, base_bytes: 25_000_000_000 }),
                next_round: None,
                refreshing_links: false,
                in_flight_bytes: 0,
                expected_listing: None,
            },
        };
        let measurements = Measurements { bytes_per_sec: Some(45_200_000.0), items_per_sec: None, last_round_avg: Some(41_800_000.0) };
        // Free up space: 11,029 items (74.7 GB); deleting at 21% or finished 5 min ago.
        let release = ReleaseProgress {
            phase: ReleasePhase::Deleting,
            done: 2_350,
            total: 11_029,
            bytes_done: 16_100_000_000,
            bytes_total: 74_700_000_000,
            started_unix: now - 9 * 60,
            updated_unix: now - 1,
            deleted: 2_350,
            failed: 0,
            days: 30,
            per_sec: Some((11_029 - 2_350) as f64 / (14.0 * 60.0)),
            ..ReleaseProgress::new(30, now)
        };
        let (state, release) = match mode.as_str() {
            // While deleting, backup is paused (and when done, up to date).
            "deleting" => (UiState { phase: Phase::Paused, verified: 24_224, total: 24_224, ..state }, Some(release)),
            "released" => (
                UiState { phase: Phase::Idle, verified: 24_224, total: 24_224, ..state },
                Some(ReleaseProgress { phase: ReleasePhase::Finished, done: 11_029, deleted: 11_029, bytes_done: 74_700_000_000, updated_unix: now - 5 * 60, per_sec: None, ..release }),
            ),
            _ => (state, None),
        };
        let state = if release.is_some() {
            UiState { detail: Detail { verified_bytes: 310_000_000_000, current: None, round: None, next_round: Some(now + 3 * 3600 + 55 * 60), ..state.detail }, ..state }
        } else {
            state
        };
        let mut v = view(&state, measurements, now);
        v.release = release.as_ref().and_then(|p| release_view(p, now));
        let (w, h) = ((panel_gdi::WIDTH as f32 * scale).round() as i32, (panel_gdi::height(&v) as f32 * scale).round() as i32);
        let (w, h) = if matches!(mode.as_str(), "summary" | "metrics") { ((1000.0 * scale) as i32, (680.0 * scale) as i32) } else { (w, h) };
        let mut l = Canvas::new(w, h);
        if matches!(mode.as_str(), "summary" | "metrics") {
            let logs = panel_gdi::LogsView {
                source: if mode == "metrics" { panel_gdi::LogSource::Metrics } else { panel_gdi::LogSource::Summary },
                lines: if mode == "metrics" { vec!["iCloud: 120 items".into(), "Saved on computer: 100   |   Deleted from iCloud by the app: 5".into(), String::new(), "Selected periods".into(), "80 items   |   75 saved   |   5 pending".into(), String::new(), "By month (* selected)".into(), "* 2026-01   80 items   |   75 saved   |   5 pending".into(), "  2025-12   40 items   |   20 saved   |   20 pending".into()] } else { vec!["Inventoried: 120".into(), "Downloaded: 8".into(), "Validated now: 9".into(), "IMG_0001 (original): link refresh unavailable; retry after the next inventory".into()] },
                ..Default::default()
            };
            panel_gdi::paint_window(&mut l, panel_gdi::Tab::Logs, &v, &Default::default(), &Default::default(), &Default::default(), &logs, &Default::default(), dark, scale, None, 0.0);
        } else {
            panel_gdi::paint(&mut l, &v, dark, scale, None, 0.25);
        }
        let px = l.pixels();
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for (d, s) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(px.as_chunks::<4>().0) {
            *d = [s[2], s[1], s[0], 255];
        }
        let file = std::fs::File::create(&output).unwrap();
        let mut enc = png::Encoder::new(file, w as u32, h as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&rgba).unwrap();
    }
}

fn main() {
    #[cfg(windows)]
    demo::main();
    #[cfg(not(windows))]
    eprintln!("This example draws with GDI: Windows only.");
}
