//! Renders every tab of the main window with sample data (none real), for reviewing the UI
//! without the tray, and prints how long each one takes to paint. Usage:
//! `cargo run --example window_demo -- output_dir [scale] [dark|light] [es|en|pt] [width] [height] [names]`
//! with names = comma-separated tabs to render (e.g. `backup_copying,photos`); all of them by default.

// Draws with GDI: Windows only.
#[cfg(windows)]
mod demo {
    use icopia::i18n::{con_idioma, Idioma};
    use icopia::registry::{DeleteSession, PeriodAvailability};
    use icopia::release_progress::{ReleasePhase, ReleaseProgress};
    use icopia::tray::panel::{release_view, view, Measurements};
    use icopia::tray::panel_gdi::{
        self, AccountsView, Canvas, FreePreset, FreeSpaceView, Hit, LogSource, LogsView, PhotosView, SecondView, SettingsView, Tab,
    };
    use icopia::tray::state::{Detail, Phase, Round, UiState};
    use std::time::Instant;

    fn save(l: &Canvas, path: &std::path::Path) {
        let mut rgba = l.pixels().to_vec();
        for px in rgba.as_chunks_mut::<4>().0 {
            *px = [px[2], px[1], px[0], 255];
        }
        let mut enc = png::Encoder::new(std::fs::File::create(path).unwrap(), l.width as u32, l.height as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&rgba).unwrap();
    }

    /// Made-up pictures (a colored sky and a sun), one of them unreadable.
    fn photos(dir: &std::path::Path) -> PhotosView {
        use icopia::registry::GalleryItem;
        const NAMES: usize = 24;
        for n in 0..NAMES {
            let (w, h) = if n % 3 == 0 { (240usize, 320usize) } else { (320, 240) };
            let base = [(n * 67 % 200 + 40) as f32, (n * 41 % 160 + 60) as f32, (n * 29 % 140 + 90) as f32];
            let mut px = Vec::with_capacity(w * h * 3);
            for y in 0..h {
                for x in 0..w {
                    let f = 0.55 + 0.6 * y as f32 / h as f32;
                    let sun = ((x as f32 - w as f32 * 0.6).powi(2) + (y as f32 - h as f32 * 0.4).powi(2)).sqrt() < 34.0;
                    px.extend(base.map(|c| if sun { 250 } else { (c * f).min(255.0) as u8 }));
                }
            }
            let mut enc = png::Encoder::new(std::fs::File::create(dir.join(format!("{n}.png"))).unwrap(), w as u32, h as u32);
            enc.set_color(png::ColorType::Rgb);
            enc.write_header().unwrap().write_image_data(&px).unwrap();
        }
        std::fs::write(dir.join("raw.heic"), b"x").unwrap();
        let items = ["2026-08", "2026-07", "2026-05"].iter().enumerate().flat_map(|(m, month)| {
            (0..[9, 17, 400][m]).map(move |i| GalleryItem {
                asset_id: format!("{month}{i}"),
                name: format!("IMG_{:04}", 4900 - m * 500 - i),
                date: format!("{month}-10T10:00:00+00:00"),
                path: if i == 6 { "raw.heic".into() } else { format!("{}.png", (m * 9 + i) % NAMES) },
                video: i % 7 == 3,
                favorite: i % 5 == 1,
                local_only: i % 8 == 4,
                hidden: i % 9 == 5,
            })
        });
        PhotosView { root: dir.into(), items: std::sync::Arc::new(items.collect()), has_hidden: true, ..Default::default() }
    }

    pub fn main() {
        let mut args = std::env::args().skip(1);
        let dir = std::path::PathBuf::from(args.next().expect("output directory"));
        let scale: f32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(1.0);
        let dark = args.next().is_none_or(|s| s != "light");
        let lang = args.next().and_then(|s| Idioma::desde_codigo(&s)).unwrap_or(Idioma::En);
        let width: i32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(panel_gdi::DEFAULT_WIDTH);
        let height: i32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(panel_gdi::DEFAULT_HEIGHT);
        let only: Option<Vec<String>> = args.next().map(|s| s.split(',').map(str::to_string).collect());
        std::fs::create_dir_all(&dir).unwrap();
        con_idioma(lang, || {
            let now = 1_000_000;
            let detail = Detail {
                verified_bytes: 207_400_000_000,
                total_bytes: 310_000_000_000,
                with_error: 0,
                last_listing: Some(now - 4 * 60),
                current: Some("IMG_4821.HEIC (original)".into()),
                round: Some(Round { files: 15_390, bytes: 285_000_000_000, base_bytes: 25_000_000_000 }),
                next_round: Some(now + 3 * 3600 + 55 * 60),
                refreshing_links: false,
                in_flight_bytes: 0,
                expected_listing: None,
            };
            let m = |speed| Measurements { bytes_per_sec: speed, items_per_sec: None, last_round_avg: Some(41_800_000.0) };
            let copying = UiState { phase: Phase::Copying { done: 9_850, total: 15_390 }, verified: 18_346, total: 24_224, detail: detail.clone() };
            let idle = UiState {
                phase: Phase::Idle,
                verified: 24_224,
                total: 24_224,
                detail: Detail { verified_bytes: 310_000_000_000, current: None, round: None, ..detail },
            };
            let deleting = ReleaseProgress {
                phase: ReleasePhase::Deleting,
                done: 2_350,
                total: 11_029,
                bytes_done: 16_100_000_000,
                bytes_total: 74_700_000_000,
                deleted: 2_350,
                per_sec: Some(10.3),
                ..ReleaseProgress::new(30, now)
            };
            let accounts = AccountsView {
                active: Some("me@example.com".into()),
                accounts: vec!["me@example.com".into(), "family@example.com".into()],
                base_dest: Some("D:\\Photos\\iCloud".into()),
                sync_all: true,
                save_error: None,
            };
            let free = FreeSpaceView {
                active_account: Some("me@example.com".into()),
                all_items: 3_460,
                all_bytes: 152_000_000_000,
                photos_count: 2_871,
                photos_bytes: 12_400_000_000,
                videos_count: 589,
                videos_bytes: 139_600_000_000,
                protected_items: 38_946,
                protected_bytes: 1_300_000_000_000,
                periods_spec: Some("2021".into()),
                periods_items: 3_460,
                periods_bytes: 152_000_000_000,
                keep_6m_items: 3_460,
                keep_6m_bytes: 152_000_000_000,
                keep_1y_items: 3_100,
                keep_1y_bytes: 140_000_000_000,
                quick_largest_first: true,
                has_deleted_csv: true,
                second: Some(SecondView {
                    folder: Some("E:\\Backup iCloud".into()),
                    connected: true,
                    files: 24_224,
                    total: 24_224,
                    ..Default::default()
                }),
                ..Default::default()
            };
            // While copying, the second copy has what is already saved.
            let mid_round = FreeSpaceView {
                second: free.second.clone().map(|s| SecondView { files: 18_346, total: 18_346, ..s }),
                ..free.clone()
            };
            let with_history = FreeSpaceView {
                recent_deletions: vec![DeleteSession {
                    session: "s1".into(),
                    items: 1_204,
                    bytes: 48_000_000_000,
                    deleted_at: chrono::Utc::now().to_rfc3339(),
                }],
                ..free.clone()
            };
            let releasing = FreeSpaceView {
                active_release: release_view(&deleting, now),
                release_can_pause: true,
                ..with_history.clone()
            };
            let settings = SettingsView {
                auto_check: true,
                interval_hours: 24,
                auto_save: true,
                concurrency: 5,
                use_periods: true,
                periods_input: "2021".into(),
                available_periods: (2019..=2026)
                    .rev()
                    .flat_map(|year| (1..=12).map(move |month| PeriodAvailability { year, month, total: 60 + (year as u64 * 37 + month as u64 * 11) % 260 + (year as u64 - 2019) * 18, pending: if year == 2021 { 0 } else { (year as u64 - 2018) * 13 } }))
                    .collect(),
                min_free_gb: 5,
                verify_interval_days: 30,
                free_alert_gb: 10,
                autostart: true,
                auto_update: true,
                mirror: Some("E:\\Backup iCloud".into()),
                require_second_copy: true,
                backup_hidden: false,
                free_hidden: false,
                ..Default::default()
            };
            let logs = LogsView {
                source: LogSource::App,
                path: Some("D:\\Photos\\iCloud\\me@example.com\\.icopia\\logs\\icopia.log".into()),
                lines: (0..60)
                    .map(|i| match i % 9 {
                        8 => format!("10:{i:02}:12 FAIL IMG_{i:04} original: network error"),
                        5 => format!("10:{i:02}:12 INFO round started"),
                        _ => format!("10:{i:02}:12 OK verified IMG_{i:04} (original, 1.10 MB)"),
                    })
                    .collect(),
                ..Default::default()
            };
            let metrics = LogsView {
                source: LogSource::Metrics,
                lines: vec!["iCloud: 24.224".into(), "2026-01   80 / 75 / 5".into(), "2025-12   40 / 20 / 20".into()],
                ..Default::default()
            };
            let busy = {
                let mut v = view(&copying, m(Some(45_200_000.0)), now);
                v.release = None;
                v
            };
            let calm = view(&idle, m(None), now);
            let with_release = {
                let mut v = view(&UiState { phase: Phase::Paused, ..idle.clone() }, m(None), now);
                v.release = release_view(&deleting, now);
                v
            };
            let empty = FreeSpaceView { second: Some(SecondView::default()), quick_largest_first: true, ..Default::default() };
            let no_periods = SettingsView { mirror: None, scroll: panel_gdi::settings_second_scroll(false, height), use_periods: false, periods_input: String::new(), ..settings.clone() };
            let scrolled = |f: &FreeSpaceView| FreeSpaceView { scroll: 10_000, ..f.clone() };
            let set_scrolled = SettingsView { scroll: 10_000, dirty: true, ..settings.clone() };
            #[allow(clippy::type_complexity)]
            let shots: Vec<(&str, Tab, _, &FreeSpaceView, &SettingsView, &LogsView, Option<Hit>)> = vec![
                ("backup_copying", Tab::Backup, &busy, &mid_round, &no_periods, &logs, None),
                ("backup_idle", Tab::Backup, &calm, &free, &no_periods, &logs, None),
                ("backup_releasing", Tab::Backup, &with_release, &releasing, &settings, &logs, None),
                ("free", Tab::FreeSpace, &calm, &free, &settings, &logs, Some(Hit::FreePresetRow(FreePreset::VideosOnly))),
                ("free_releasing", Tab::FreeSpace, &calm, &releasing, &settings, &logs, None),
                ("free_empty", Tab::FreeSpace, &calm, &empty, &settings, &logs, None),
                ("accounts", Tab::Accounts, &calm, &free, &settings, &logs, None),
                ("settings", Tab::Settings, &calm, &free, &settings, &logs, None),
                ("settings_bottom", Tab::Settings, &calm, &free, &set_scrolled, &logs, None),
                ("logs", Tab::Logs, &calm, &free, &settings, &logs, None),
                ("metrics", Tab::Logs, &calm, &free, &settings, &metrics, None),
                ("help", Tab::Help, &calm, &free, &settings, &logs, None),
            ];
            let bottom = scrolled(&with_history);
            let mut shots = shots;
            shots.push(("settings_second", Tab::Settings, &calm, &free, &no_periods, &logs, None));
            shots.push(("backup_single", Tab::Backup, &calm, &empty, &no_periods, &logs, None));
            for (name, hover) in [("photos", Some(Hit::Photo(1))), ("photos_scrolled", None), ("photos_review", None), ("photos_empty", None), ("photos_hidden", None)] {
                shots.push((name, Tab::Photos, &calm, &free, &settings, &logs, hover));
            }
            let pictures = tempfile::tempdir().unwrap();
            let every = photos(pictures.path());
            let only_hidden = |yes: bool| std::sync::Arc::new(every.items.iter().filter(|i| i.hidden == yes).cloned().collect::<Vec<_>>());
            let gallery = PhotosView { items: only_hidden(false), ..every.clone() };
            shots.push(("free_bottom", Tab::FreeSpace, &calm, &bottom, &settings, &logs, None));
            let (w, h) = ((width as f32 * scale).round() as i32, (height as f32 * scale).round() as i32);
            let mut l = Canvas::new(w, h);
            for (name, tab, v, fr, set, lg, hover) in shots {
                if only.as_ref().is_some_and(|o| !o.iter().any(|n| n == name)) {
                    continue;
                }
                let shown = match name {
                    "photos_scrolled" => PhotosView { scroll: 700, search: "2026".into(), focused: true, ..gallery.clone() },
                    "photos_review" => PhotosView { review: Some(std::sync::Arc::new(vec![String::new(); 426])), ..every.clone() },
                    "photos_hidden" => PhotosView { items: only_hidden(true), filter: panel_gdi::PhotoFilter::Hidden, ..every.clone() },
                    "photos_empty" => PhotosView { items: Default::default(), search: "abc".into(), ..gallery.clone() },
                    _ => gallery.clone(),
                };
                if tab == Tab::Photos {
                    panel_gdi::paint_window(&mut l, tab, v, &accounts, fr, set, lg, &shown, dark, scale, hover, 0.3);
                    while shown.thumbs.pending() {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                }
                let mut times: Vec<f64> = (0..40)
                    .map(|_| {
                        let t0 = Instant::now();
                        panel_gdi::paint_window(&mut l, tab, v, &accounts, fr, set, lg, &shown, dark, scale, hover, 0.3);
                        let _ = l.pixels();
                        t0.elapsed().as_secs_f64() * 1000.0
                    })
                    .collect();
                times.sort_by(f64::total_cmp);
                println!("{name:18} {:6.2} ms (median of {})", times[times.len() / 2], times.len());
                save(&l, &dir.join(format!("{name}.png")));
            }
        });
    }
}

fn main() {
    #[cfg(windows)]
    demo::main();
    #[cfg(not(windows))]
    eprintln!("This example draws with GDI: Windows only.");
}
