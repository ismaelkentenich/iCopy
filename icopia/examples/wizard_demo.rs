//! Renders the "Free up iCloud space" wizard with sample data (none real) to a PNG,
//! for reviewing without the tray. Usage:
//! `cargo run --example wizard_demo -- output.png [scale] [dark|light] [step] [es|en]`
//! with step = choose | years | reviewing | reviewed | confirm | holding | running | waiting | result.

// Draws with GDI: Windows only.
#[cfg(windows)]
mod demo {
    use icopia::criteria::InventoryRow;
    use icopia::i18n::{con_idioma, Idioma};
    use icopia::release_progress::{ReleasePhase, ReleaseProgress};
    use icopia::tray::panel_gdi::Canvas;
    use icopia::tray::wizard::{Action, Control, FinalSummary, PlanSummary, ReleaseEvent, Step, Wizard};
    use icopia::tray::wizard_gdi;

    fn inventory(now: i64) -> Vec<InventoryRow> {
        // About 12 years of photos, more each year; some shared, uncopied, or recent.
        let mut v = Vec::new();
        let mut seed = 7u64;
        let mut rand = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as f64 / (1u64 << 31) as f64
        };
        for year in 2015..=2026 {
            let n = 300 + (year - 2015) * 160;
            for i in 0..n {
                let date = chrono::NaiveDate::from_ymd_opt(year, 1, 1).unwrap().and_hms_opt(12, 0, 0).unwrap().and_utc().timestamp() + (i as i64 * 365 * 86_400) / n as i64;
                if date > now - 86_400 {
                    continue;
                }
                let r = rand();
                let month = (((i * 12) / n) + 1).min(12) as u8;
                v.push(InventoryRow {
                    year,
                    month,
                    date_unix: date,
                    added_unix: (r < 0.004).then_some(now - 5 * 86_400),
                    personal: r > 0.03,
                    releasable: !(0.03..0.035).contains(&r),
                    complete: !(0.035..0.05).contains(&r) || year < 2020,
                    bytes: (2_500_000.0 + rand() * 9_000_000.0) as u64,
                    atypical: (0.05..0.051).contains(&r),
                    is_video: r > 0.85,
                });
            }
        }
        v
    }

    pub fn main() {
        let mut args = std::env::args().skip(1);
        let output = args.next().expect("PNG path");
        let scale: f32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(1.5);
        let dark = args.next().map(|s| s != "light").unwrap_or(true);
        let step = args.next().unwrap_or_else(|| "choose".into());
        let lang = args.next().and_then(|s| Idioma::desde_codigo(&s)).unwrap_or(Idioma::Es);
        let now = chrono::NaiveDate::from_ymd_opt(2026, 11, 7).unwrap().and_hms_opt(18, 0, 0).unwrap().and_utc().timestamp();
        con_idioma(lang, || {
            let mut a = Wizard::new(inventory(now), now);
            let plan = PlanSummary {
                items: 11_029,
                bytes: 74_700_000_000,
                photos: 9_820,
                photo_bytes: 31_200_000_000,
                videos: 1_209,
                video_bytes: 43_500_000_000,
                from: Some(now - 11 * 365 * 86_400),
                to: Some(now - 32 * 86_400),
                reverified: 11_031,
                excluded_reverification: 2,
                unverified: 214,
                non_releasable: 31,
                atypical: 12,
                no_second_copy: 37,
                kept_hidden: 37,
                second_copy: true,
                list: Some("plan_liberar.csv".into()),
                top_years: vec![(2024, 1800, 18_400_000_000), (2023, 1200, 11_200_000_000)],
            };
            let progress = |phase, done, total, bytes_done, bytes_total| ReleaseProgress {
                phase,
                done,
                total,
                bytes_done,
                bytes_total,
                updated_unix: now - 1,
                deleted: if phase == ReleasePhase::Deleting { done } else { 0 },
                per_sec: Some((total - done) as f64 / (14.0 * 60.0)),
                ..ReleaseProgress::new(30, now - 600)
            };
            let mut t = 0.0;
            match step.as_str() {
                "choose" => {
                    a.activate(Control::Preset(3));
                    a.focus = None;
                }
                "years" => {
                    a.activate(Control::YearsMode);
                    for year in [2015, 2016, 2017, 2018] {
                        a.activate(Control::Year(year));
                    }
                    a.hover = Some(Control::Year(2019));
                    a.focus = None;
                }
                "reviewing" => {
                    a.activate(Control::Primary);
                    a.progress = Some(progress(ReleasePhase::Reverifying, 4_120, 11_031, 27_900_000_000, 74_710_000_000));
                    a.focus = None;
                }
                "reviewed" | "confirm" | "holding" | "running" | "waiting" | "result" => {
                    a.activate(Control::Primary);
                    a.event(ReleaseEvent::Plan(plan));
                    a.focus = None;
                    if step != "reviewed" {
                        a.activate(Control::Primary);
                        a.focus = None;
                    }
                    if step != "reviewed" && step != "confirm" {
                        a.activate(Control::Understood);
                        a.press_hold(0.0);
                        t = 1.2;
                        a.focus = Some(Control::Hold);
                    }
                    if step == "running" || step == "waiting" || step == "result" {
                        assert_eq!(a.tick(2.0), Some(Action::Execute));
                        a.progress = Some(progress(ReleasePhase::Deleting, 2_350, 11_029, 16_100_000_000, 74_700_000_000));
                        a.focus = None;
                    }
                    if step == "waiting" {
                        // Apple throttled deletions: waits and resumes automatically.
                        let mut p = progress(ReleasePhase::Deleting, 9_800, 11_029, 66_300_000_000, 74_700_000_000);
                        p.wait_until = Some(now + 4 * 60);
                        p.per_sec = None;
                        a.progress = Some(p);
                    }
                    if step == "result" {
                        a.event(ReleaseEvent::Finished(FinalSummary {
                            deleted: 11_027,
                            bytes: 74_690_000_000,
                            failed: 2,
                            cancelled: false,
                            session: "20261107-180000".into(),
                            csv: Some("borrados.csv".into()),
                        }));
                        a.focus = None;
                        a.hover = Some(Control::Restore);
                    }
                }
                other => panic!("unknown step: {other}"),
            }
            assert!(Step::ALL.contains(&a.step));
            // Optional size of the window: WIZARD_SIZE=860x700
            if let Some((w, h)) = std::env::var("WIZARD_SIZE").ok().and_then(|s| s.split_once('x').map(|(w, h)| (w.parse().unwrap(), h.parse().unwrap()))) {
                a.size = (w, h);
            }
            let (w, h) = wizard_gdi::size(&a, scale);
            let mut l = Canvas::new(w, h);
            wizard_gdi::paint(&mut l, &a, dark, scale, t, now);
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
        });
    }
}

fn main() {
    #[cfg(windows)]
    demo::main();
    #[cfg(not(windows))]
    eprintln!("This example draws with GDI: Windows only.");
}
