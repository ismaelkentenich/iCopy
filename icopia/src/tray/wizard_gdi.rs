//! Drawing of the "Free up iCloud space" wizard in the same style as the panel:
//! hand-painted anti-aliased shapes and GDI text. Used by the window and `examples/wizard_demo`.
use crate::criteria::{self, Selection, DAY_PRESETS, TARGET_GB_PRESETS};
use crate::i18n::{decimal1, idioma, mes_anio, miles, t, tf, Idioma, T};
use crate::tray::panel::{bytes_dec, release_view, ReleaseTone, ReleaseView};
use crate::tray::access::{id_of, phrase, Item, Kind};
use accesskit::Toggled;
use crate::tray::panel_gdi::{read_texts, Painted, text, text_width, wrapped_text, Align, Canvas, Font, Palette, Rgb, DARK, LIGHT};
use crate::tray::wizard::{
    preset_text, Control, HoldButton, Mode, PeriodAction, Rect, RestoreState, ReviewState, Step, Wizard, CONTENT_Y,
};

/// Glyphs from "Segoe MDL2 Assets".
const CHECK: &str = "\u{E73E}";
const WARN: &str = "\u{E7BA}";

/// Red for the free-up button (readable with white text in both themes).
const RED_BTN: Rgb = [196, 43, 28];
const RED_FILL: Rgb = [140, 24, 12];

struct Fonts {
    title: Font,
    large: Font,
    h: Font,
    semi: Font,
    semi_sm: Font,
    norm: Font,
    sm: Font,
    icon: Font,
    icon_sm: Font,
}

/// Paints the entire wizard. `t_sec` (seconds) animates the hold button and indeterminate bar.
pub fn paint(l: &mut Canvas, a: &Wizard, dark: bool, scale: f32, t_sec: f64, now_unix: i64) {
    let p = if dark { &DARK } else { &LIGHT };
    let e = |x: i32| x as f32 * scale;
    let er = |r: Rect| (e(r.x), e(r.y), e(r.w), e(r.h));
    let (w, h) = (l.width as f32, l.height as f32);
    let f = Fonts {
        title: Font::new(e(20), true),
        large: Font::new(e(22), true),
        h: Font::new(e(16), true),
        semi: Font::new(e(13), true),
        semi_sm: Font::new(e(12), true),
        norm: Font::new(e(13), false),
        sm: Font::new(e(12), false),
        icon: Font::family(e(14), false, "Segoe MDL2 Assets"),
        icon_sm: Font::family(e(11), false, "Segoe MDL2 Assets"),
    };
    let usable_w = a.inner() as f32 * scale;
    let x0 = e(a.left());

    // Background and header divider under steps.
    l.box_fill(0.0, 0.0, w, h, 0.0, p.bg, 1.0);
    l.box_fill(0.0, e(98), w, scale.round().max(1.0), 0.0, p.line, 1.0);

    // Top 5-step progress indicator with connecting lines and clickable hover pill.
    let step_font = |step: Step| if step == a.step { &f.semi_sm } else { &f.sm };
    let widths: Vec<f32> = Step::ALL
        .iter()
        .map(|&step| e(28) + text_width(l.dc(), step_font(step), step.name()))
        .collect();
    let gap = ((usable_w - widths.iter().sum::<f32>()) / 4.0).max(e(8));
    let xs: Vec<f32> = widths
        .iter()
        .scan(x0, |x, w_item| {
            let cur = *x;
            *x += w_item + gap;
            Some(cur)
        })
        .collect();
    for i in 0..(Step::ALL.len() - 1) {
        let line_x0 = xs[i] + widths[i] + e(6);
        let line_x1 = xs[i + 1] - e(8);
        if line_x1 > line_x0 + e(4) {
            let line_col = if Step::ALL[i] < a.step { p.green } else { p.line };
            l.box_fill(line_x0, e(72), line_x1 - line_x0, e(2).max(1.5), e(1), line_col, 0.9);
        }
    }
    for (i, step) in Step::ALL.iter().enumerate() {
        let cx = xs[i];
        let step_hov = a.hover_step == Some(*step);
        if step_hov && *step < a.step {
            l.box_fill(cx - e(6), e(59), widths[i] + e(12), e(28), e(14), p.btn_hover, 0.95);
        }
        let (bg, border) = if *step < a.step {
            (if step_hov { p.accent_btn } else { p.green }, if step_hov { p.accent } else { p.green })
        } else if *step == a.step {
            (p.accent_btn, p.accent_btn)
        } else {
            (p.card, p.btn_border)
        };
        l.box_fill(cx, e(62), e(22), e(22), e(11), border, 1.0);
        l.box_fill(cx + scale, e(62) + scale, e(22) - 2.0 * scale, e(22) - 2.0 * scale, e(11) - scale, bg, 1.0);
    }

    // Shapes for each step (before text).
    let buttons = a.controls();
    let keep_mode = a.mode == Mode::Years && a.period_action == PeriodAction::Keep;

    // Keyboard focus ring: rounded like the control, drawn behind it.
    if let Some((c, r)) = buttons.iter().find(|(c, _)| a.focus == Some(*c)) {
        let (x, y, ww, hh) = er(*r);
        let radius = match c {
            Control::Preset(_) | Control::TargetPreset(_) | Control::MediaFilter(_) => hh / 2.0,
            Control::Hold | Control::Understood => e(12),
            Control::Primary
            | Control::Secondary
            | Control::ViewPhotos
            | Control::ViewList
            | Control::OpenFolder
            | Control::HideToTray
            | Control::ViewDeleted
            | Control::Restore
            | Control::OpenIcloudPhotos => hh / 2.0,
            _ => e(6),
        };
        let (g, s) = (e(2).round().max(2.0), e(2).round().max(2.0));
        l.box_fill(x - g - s, y - g - s, ww + 2.0 * (g + s), hh + 2.0 * (g + s), radius + g + s, p.text, 1.0);
        l.box_fill(x - s, y - s, ww + 2.0 * s, hh + 2.0 * s, radius + s, p.bg, 1.0);
    }

    let card = |l: &mut Canvas, y: i32, height: i32| {
        l.box_fill(x0, e(y), usable_w, e(height), e(14), p.card_border, 1.0);
        l.box_fill(x0 + 1.0, e(y) + 1.0, usable_w - 2.0, e(height) - 2.0, e(13), p.card, 1.0);
    };
    let card_striped = |l: &mut Canvas, y: i32, height: i32, stripe: Rgb| {
        card(l, y, height);
        l.box_fill(x0 + 1.0, e(y + 16), e(4), e(height - 32), e(2), stripe, 1.0);
    };
    let bar_in = |l: &mut Canvas, bx: f32, bw: f32, y: i32, fraction: Option<f64>, color: Rgb| {
        let height = e(8);
        l.box_fill(bx, e(y), bw, height, e(4), p.track, 1.0);
        match fraction {
            Some(fr) if fr > 0.0 => l.box_fill(bx, e(y), (bw * fr as f32).max(height), height, e(4), color, 1.0),
            Some(_) => {}
            None => {
                let seg = bw * 0.3;
                let x = bx - seg + (bw + seg) * (t_sec / 1.6).fract() as f32;
                let (a0, a1) = (x.max(bx), (x + seg).min(bx + bw));
                if a1 > a0 {
                    l.box_fill(a0, e(y), a1 - a0, height, e(4), color, 1.0);
                }
            }
        }
    };

    let progress_view = a.progress.as_ref().and_then(|pr| release_view(pr, now_unix));
    let tone_color = |tone: ReleaseTone| match tone {
        ReleaseTone::Active => p.amber,
        ReleaseTone::Done => p.green,
        ReleaseTone::Problem => p.orange,
    };
    let summary_rows = plan_rows(a);

    match a.step {
        Step::Choose => {
            // Segmented pill rail around MediaFilter (All | Videos | Photos).
            let mf0 = a.media_filter_rect(crate::criteria::ReleaseMedia::All);
            let mf2 = a.media_filter_rect(crate::criteria::ReleaseMedia::Photos);
            let rail_x = e(mf0.x - 3);
            let rail_w = e(mf2.x + mf2.w - mf0.x + 6);
            l.box_fill(rail_x, e(mf0.y - 3), rail_w, e(mf0.h + 6), e((mf0.h + 6) / 2), p.card_border, 0.9);
            l.box_fill(
                rail_x + 1.0,
                e(mf0.y - 3) + 1.0,
                rail_w - 2.0,
                e(mf0.h + 6) - 2.0,
                e((mf0.h + 6) / 2) - 1.0,
                p.card,
                1.0,
            );

            // Visual mode cards grouping each option and its plain-language explanation cleanly.
            let mode_card = |l: &mut Canvas, y_top: i32, h_card: i32, active: bool, stripe_col: Rgb, hovered: bool| {
                let border = if active {
                    stripe_col
                } else if hovered {
                    p.accent
                } else {
                    p.card_border
                };
                let inset = if active { 1.5 * scale.max(1.0) } else { 1.0 };
                let bg = if !active && hovered { p.btn_hover } else { p.card };
                l.box_fill(x0 - e(8), e(y_top), usable_w + e(16), e(h_card), e(14), border, if active { 1.0 } else { 0.85 });
                l.box_fill(
                    x0 - e(8) + inset,
                    e(y_top) + inset,
                    usable_w + e(16) - 2.0 * inset,
                    e(h_card) - 2.0 * inset,
                    e(13),
                    bg,
                    if active { 1.0 } else { 0.82 },
                );
                if active {
                    l.box_fill(x0 - e(8) + 1.0, e(y_top + 14), e(4), e(h_card - 28), e(2), stripe_col, 1.0);
                }
            };
            mode_card(
                l,
                156,
                if a.mode == Mode::Days { 84 } else { 46 },
                a.mode == Mode::Days,
                p.accent,
                a.hover == Some(Control::DaysMode),
            );
            let tm_card_y = if a.mode == Mode::Days { 248 } else { 210 };
            mode_card(
                l,
                tm_card_y,
                if a.mode == Mode::Target { 84 } else { 46 },
                a.mode == Mode::Target,
                p.accent,
                a.hover == Some(Control::TargetMode),
            );
            let ym_card_y = match a.mode {
                Mode::Days | Mode::Target => 302,
                Mode::Years => 264,
            };
            let yh = if a.mode == Mode::Years { 234 } else { 46 };
            let ym_stripe = if keep_mode { p.green } else { p.accent };
            mode_card(
                l,
                ym_card_y,
                yh,
                a.mode == Mode::Years,
                ym_stripe,
                a.hover == Some(Control::YearsMode),
            );

            // Result preview summary card with status left stripe.
            let stripe_col = if a.selection().items > 0 { p.green } else { p.gray };
            card_striped(l, 506, 112, stripe_col);
        }
        Step::Review => match &a.review {
            ReviewState::InProgress => {
                card_striped(l, 122, 186, p.amber);
                bar_in(
                    l,
                    x0 + e(16),
                    usable_w - e(32),
                    228,
                    progress_view.as_ref().and_then(|v| v.fraction),
                    p.amber,
                );
            }
            ReviewState::Ready(r) => {
                let hero_stripe = if r.items > 0 { p.green } else { p.gray };
                card_striped(l, 122, 92, hero_stripe);
                if !summary_rows.is_empty() {
                    card(l, 226, 20 + 26 * summary_rows.len() as i32);
                }
            }
            ReviewState::Expired | ReviewState::Error(_) => {
                card_striped(l, 122, 148, p.orange);
            }
        },
        Step::Confirm => {
            // 3-point safety guarantee card with green left stripe.
            card_striped(l, 212, 96, p.green);

            // Interactive confirmation checkbox card around Control::Understood.
            let u_hov = a.hover == Some(Control::Understood);
            let u_border = if a.understood {
                p.green
            } else if u_hov {
                p.accent
            } else {
                p.card_border
            };
            let u_bg = if u_hov && !a.understood { p.btn_hover } else { p.card };
            l.box_fill(x0, e(322), usable_w, e(54), e(12), u_border, 1.0);
            l.box_fill(x0 + 1.5, e(322) + 1.5, usable_w - 3.0, e(54) - 3.0, e(11), u_bg, 1.0);
            if a.understood {
                l.box_fill(x0 + 1.5, e(330), e(4), e(38), e(2), p.green, 1.0);
            }

            let r = a.hold_rect();
            let active = a.enabled(Control::Hold);
            let (x, y, ww, hh) = er(r);
            if active {
                l.box_fill(x, y, ww, hh, e(12), RED_BTN, 1.0);
                let prog = a.hold.progress(t_sec) as f32;
                if prog > 0.0 {
                    let width = (ww * prog).max(e(12));
                    l.box_fill(x, y, width.min(e(24)), hh, e(12), RED_FILL, 1.0);
                    if width > e(12) {
                        let end = if prog >= 1.0 { ww - e(12) } else { width - e(12) };
                        l.box_fill(x + e(12), y, end, hh, if prog >= 1.0 { e(12) } else { 0.0 }, RED_FILL, 1.0);
                    }
                }
            } else {
                l.box_fill(x, y, ww, hh, e(12), p.btn_border, 1.0);
                l.box_fill(x + 1.0, y + 1.0, ww - 2.0, hh - 2.0, e(11), p.btn, 1.0);
            }
        }
        Step::Running => {
            // Hero progress card.
            card_striped(l, 192, 114, p.amber);
            bar_in(
                l,
                x0 + e(16),
                usable_w - e(32),
                234,
                progress_view
                    .as_ref()
                    .and_then(|v| v.fraction)
                    .or(Some(0.0))
                    .filter(|_| progress_view.is_some()),
                p.amber,
            );
            // Live stats card (Batch, Speed, Time left, Freed so far).
            card(l, 320, 140);
            for i in 1..4 {
                l.box_fill(x0 + e(14), e(322 + i * 34), usable_w - e(28), scale.round().max(1.0), 0.0, p.line, 0.8);
            }
            // Apple rate-limit banner when waiting for Apple.
            if a.progress.as_ref().and_then(|pr| pr.wait_until).is_some() {
                card_striped(l, 474, 62, p.amber);
            }
        }
        Step::Result => {
            let res_stripe = match &a.result {
                Some(r) if r.deleted > 0 && !r.cancelled => p.green,
                Some(r) if r.cancelled => p.amber,
                _ => p.gray,
            };
            card_striped(l, 122, 96, res_stripe);
            card_striped(l, 232, 86, p.amber);
        }
    }

    // Shaped controls: chips, checkboxes, buttons.
    for (c, r) in &buttons {
        let (x, y, ww, hh) = er(*r);
        let hover = a.hover == Some(*c);
        let active = a.enabled(*c);
        match c {
            Control::Preset(i) => {
                let chosen = a.preset == *i;
                let (bg, border) = if chosen {
                    (p.accent_btn, p.accent_btn)
                } else {
                    (if hover { p.btn_hover } else { p.btn }, p.btn_border)
                };
                l.box_fill(x, y, ww, hh, hh / 2.0, border, 1.0);
                l.box_fill(x + 1.0, y + 1.0, ww - 2.0, hh - 2.0, hh / 2.0 - 1.0, bg, 1.0);
            }
            Control::TargetPreset(i) => {
                let chosen = a.target_custom_gb.is_none() && a.target_preset == *i;
                let (bg, border) = if chosen {
                    (p.accent_btn, p.accent_btn)
                } else {
                    (if hover { p.btn_hover } else { p.btn }, p.btn_border)
                };
                l.box_fill(x, y, ww, hh, hh / 2.0, border, 1.0);
                l.box_fill(x + 1.0, y + 1.0, ww - 2.0, hh - 2.0, hh / 2.0 - 1.0, bg, 1.0);
            }
            Control::MediaFilter(m) => {
                let chosen = a.media == *m;
                if chosen {
                    l.box_fill(x, y, ww, hh, hh / 2.0, p.accent_btn, 1.0);
                } else if hover {
                    l.box_fill(x, y, ww, hh, hh / 2.0, p.btn_hover, 0.9);
                }
            }
            Control::DaysMode | Control::TargetMode | Control::YearsMode => {
                let chosen = matches!(
                    (c, a.mode),
                    (Control::DaysMode, Mode::Days)
                        | (Control::TargetMode, Mode::Target)
                        | (Control::YearsMode, Mode::Years)
                );
                let dot_col = if chosen && *c == Control::YearsMode && keep_mode {
                    p.green
                } else if chosen {
                    p.accent_btn
                } else {
                    p.secondary
                };
                let (cx, cy, d) = (x + e(2), y + e(4), e(18));
                l.box_fill(cx, cy, d, d, d / 2.0, dot_col, 1.0);
                l.box_fill(cx + e(2), cy + e(2), d - e(4), d - e(4), d / 2.0 - e(2), p.card, 1.0);
                if chosen {
                    l.box_fill(cx + e(5), cy + e(5), d - e(10), d - e(10), d / 2.0 - e(5), dot_col, 1.0);
                }
            }
            Control::TargetOrderOldest | Control::TargetOrderLargest => {
                let chosen = (*c == Control::TargetOrderLargest) == a.target_largest_first;
                let (bg, border) = if chosen {
                    (p.accent_btn, p.accent_btn)
                } else {
                    (if hover { p.btn_hover } else { p.btn }, p.btn_border)
                };
                l.box_fill(x, y, ww, hh, e(6), border, 1.0);
                l.box_fill(x + 1.0, y + 1.0, ww - 2.0, hh - 2.0, e(5), bg, 1.0);
            }
            Control::PeriodActionDelete | Control::PeriodActionKeep => {
                let is_keep_btn = *c == Control::PeriodActionKeep;
                let chosen = is_keep_btn == (a.period_action == PeriodAction::Keep);
                let active_fill = if is_keep_btn { [15, 123, 15] } else { p.accent_btn };
                let (bg, border) = if chosen {
                    (active_fill, active_fill)
                } else {
                    (if hover { p.btn_hover } else { p.btn }, p.btn_border)
                };
                l.box_fill(x, y, ww, hh, e(6), border, 1.0);
                l.box_fill(x + 1.0, y + 1.0, ww - 2.0, hh - 2.0, e(5), bg, 1.0);
            }
            Control::SelectAllPeriods | Control::ClearPeriods => {
                let bg = if hover && active { p.btn_hover } else { p.btn };
                l.box_fill(x, y, ww, hh, e(6), p.btn_border, if active { 1.0 } else { 0.5 });
                l.box_fill(x + 1.0, y + 1.0, ww - 2.0, hh - 2.0, e(5), bg, if active { 1.0 } else { 0.5 });
            }
            Control::Year(year) => {
                let sel_count = a.selected_months_in_year(*year);
                let chosen = sel_count > 0;
                let sel_col = if keep_mode { p.green } else { p.accent_btn };
                let check_fill = if keep_mode { [15, 123, 15] } else { p.accent_btn };
                let bg = if hover && active { p.btn_hover } else { p.card };
                l.box_fill(x, y, ww + e(22), hh, e(6), if chosen { sel_col } else { p.card_border }, 1.0);
                l.box_fill(x + 1.0, y + 1.0, ww + e(22) - 2.0, hh - 2.0, e(5), bg, 1.0);
                checkbox_tri(
                    l,
                    p,
                    x + e(7),
                    y + (hh - e(16)) / 2.0,
                    e(16),
                    sel_count == 12,
                    sel_count > 0 && sel_count < 12,
                    active,
                    check_fill,
                );
            }
            Control::ExpandYear(_) => {
                if hover && active {
                    l.box_fill(x, y + 1.0, ww - 1.0, hh - 2.0, e(5), p.btn_hover, 1.0);
                }
                l.box_fill(x, y + e(6), scale.round().max(1.0), hh - e(12), 0.0, p.line, 0.9);
            }
            Control::Month(y_num, m_num) => {
                let chosen = a.chosen_months.contains(&(*y_num, *m_num));
                let sel_col = if keep_mode { p.green } else { p.accent_btn };
                let check_fill = if keep_mode { [15, 123, 15] } else { p.accent_btn };
                let bg = if hover && active { p.btn_hover } else { p.card };
                l.box_fill(x, y, ww, hh, e(6), if chosen { sel_col } else { p.card_border }, 1.0);
                l.box_fill(x + 1.0, y + 1.0, ww - 2.0, hh - 2.0, e(5), bg, 1.0);
                checkbox_colored(l, p, x + e(8), y + (hh - e(16)) / 2.0, e(16), chosen, active, check_fill);
            }
            Control::BackToYears | Control::ToggleWholeYear(_) => {
                let bg = if hover && active { p.btn_hover } else { p.btn };
                l.box_fill(x, y, ww, hh, e(5), p.btn_border, 1.0);
                l.box_fill(x + 1.0, y + 1.0, ww - 2.0, hh - 2.0, e(4), bg, 1.0);
            }
            Control::Understood => {
                checkbox_colored(l, p, x + e(14), y + (hh - e(20)) / 2.0, e(20), a.understood, true, [15, 123, 15]);
            }
            Control::Hold => {}
            Control::Primary
            | Control::Secondary
            | Control::ViewPhotos
            | Control::ViewList
            | Control::OpenFolder
            | Control::HideToTray
            | Control::ViewDeleted
            | Control::Restore
            | Control::OpenIcloudPhotos => {
                let is_confirm_restore = *c == Control::Restore && a.restore == RestoreState::Confirm;
                let accent = *c == Control::Primary && matches!(a.step, Step::Choose | Step::Result)
                    || *c == Control::Primary
                        && a.step == Step::Review
                        && matches!(&a.review, ReviewState::Ready(r) if r.items > 0);
                let (bg, border) = if is_confirm_restore {
                    (p.amber, p.amber)
                } else if accent && active {
                    (if hover { p.accent_btn_hover } else { p.accent_btn }, p.accent_btn)
                } else {
                    (if hover && active { p.btn_hover } else { p.btn }, p.btn_border)
                };
                l.box_fill(x, y, ww, hh, hh / 2.0, border, 1.0);
                l.box_fill(x + 1.0, y + 1.0, ww - 2.0, hh - 2.0, hh / 2.0 - 1.0, bg, 1.0);
            }
        }
    }

    // ---- Text ----
    let dc = l.dc();
    unsafe { windows_sys::Win32::Graphics::Gdi::GdiFlush() };
    text(dc, &f.title, t(T::AsVentana), p.text, (x0, e(18), usable_w, e(32)), Align::Left);
    for (i, step) in Step::ALL.iter().enumerate() {
        let cx = xs[i];
        let (mark, font, mark_color) = if *step < a.step {
            (CHECK.to_string(), &f.icon_sm, [255, 255, 255])
        } else {
            (
                (i + 1).to_string(),
                &f.semi_sm,
                if *step == a.step { [255, 255, 255] } else { p.secondary },
            )
        };
        text(dc, font, &mark, mark_color, (cx, e(62), e(22), e(22)), Align::Center);
        let color = if *step == a.step {
            p.text
        } else if *step < a.step && a.hover_step == Some(*step) {
            p.accent
        } else {
            p.secondary
        };
        text(dc, step_font(*step), step.name(), color, (cx + e(28), e(62), widths[i], e(22)), Align::Left);
    }

    let s = a.selection();
    match a.step {
        Step::Choose => {
            wrapped_text(dc, &f.sm, t(T::AsElegirSub), p.secondary, (x0, e(CONTENT_Y), usable_w - e(274), e(36)));
            let mf0 = a.media_filter_rect(crate::criteria::ReleaseMedia::All);
            text(
                dc,
                &f.semi_sm,
                t(T::AsFiltroEtq),
                p.secondary,
                (e(mf0.x - 66), e(mf0.y), e(58), e(mf0.h)),
                Align::Right,
            );

            // Mode 1: Days + plain-language subtitle.
            let dm_r = a.days_mode_rect();
            text(dc, &f.semi, t(T::AsModoDias), p.text, (x0 + e(26), e(dm_r.y + 1), usable_w - e(32), e(20)), Align::Left);
            text(dc, &f.sm, t(T::AsModoDiasSub), p.secondary, (x0 + e(26), e(dm_r.y + 20), usable_w - e(32), e(17)), Align::Left);

            // Mode 2: Target GB + plain-language subtitle.
            let tm_r = a.target_mode_rect();
            let tm_lbl = if let Some(custom) = a.target_custom_gb.filter(|_| a.mode == Mode::Target) {
                format!("{} ({custom} GB)", t(T::AsModoMeta))
            } else {
                t(T::AsModoMeta).to_string()
            };
            text(dc, &f.semi, &tm_lbl, p.text, (x0 + e(26), e(tm_r.y + 1), e(tm_r.w - 28), e(20)), Align::Left);
            text(dc, &f.sm, t(T::AsModoMetaSub), p.secondary, (x0 + e(26), e(tm_r.y + 20), e(tm_r.w - 28), e(17)), Align::Left);

            // Mode 3: Years & months + action hint / plain-language subtitle.
            let ym_r = a.years_mode_rect();
            text(dc, &f.semi, t(T::AsModoAnios), p.text, (x0 + e(26), e(ym_r.y + 1), e(ym_r.w - 28), e(20)), Align::Left);
            if a.mode == Mode::Years {
                let (hint, hint_col) = if keep_mode {
                    (t(T::AsHintConservar), p.green)
                } else {
                    (t(T::AsHintBorrar), p.secondary)
                };
                text(dc, &f.sm, hint, hint_col, (x0 + e(22), e(296), usable_w - e(26), e(16)), Align::Left);
            } else {
                text(dc, &f.sm, t(T::AsModoAniosSub), p.secondary, (x0 + e(26), e(ym_r.y + 20), e(ym_r.w - 28), e(17)), Align::Left);
            }

            if let Some(y) = a.expanded_year {
                text(dc, &f.h, &y.to_string(), p.text, (x0 + e(144), e(316), usable_w - e(272), e(28)), Align::Center);
            }
            if a.mode == Mode::Years && a.years.is_empty() || a.inventory.is_empty() {
                // Inside the open card, or else below the three of them.
                let y = if a.mode == Mode::Years { 320 } else { 362 };
                wrapped_text(dc, &f.norm, t(T::AsSinInventario), p.secondary, (x0 + e(22), e(y), usable_w - e(28), e(44)));
            }

            // Bottom preview summary card.
            let (tx, tw) = (x0 + e(16), usable_w - e(32));
            let (line1, color1) = if s.items > 0 {
                (tf(T::AsSeLiberaran, &[("n", &miles(s.items)), ("b", &bytes_dec(s.bytes))]), p.green)
            } else {
                (t(T::AsNadaSeleccionado).to_string(), p.secondary)
            };
            text(dc, &f.h, &line1, color1, (tx, e(514), tw, e(24)), Align::Left);
            let mut line2 = if s.items > 0 && (s.photos > 0 || s.videos > 0) {
                tf(
                    T::LibTabDesglose,
                    &[
                        ("p", &miles(s.photos)),
                        ("pb", &bytes_dec(s.photo_bytes)),
                        ("v", &miles(s.videos)),
                        ("vb", &bytes_dec(s.video_bytes)),
                    ],
                )
            } else {
                match (s.from, s.to) {
                    (Some(d), Some(h)) => tf(T::AsRango, &[("desde", &mes_anio(d)), ("hasta", &mes_anio(h))]),
                    _ => String::new(),
                }
            };
            if s.atypical > 0 {
                if !line2.is_empty() {
                    line2.push_str(" · ");
                }
                line2.push_str(&tf(T::AsAtipicos, &[("n", &miles(s.atypical))]));
            }
            text(dc, &f.sm, &line2, p.secondary, (tx, e(540), tw, e(18)), Align::Left);
            let excl = exclusions(s);
            if excl.is_empty() && s.items > 0 {
                text(dc, &f.icon_sm, CHECK, p.green, (tx, e(566), e(16), e(18)), Align::Left);
                text(dc, &f.sm, t(T::AsTodoCopiado), p.secondary, (tx + e(20), e(565), tw - e(20), e(18)), Align::Left);
            }
            if !excl.is_empty() {
                let label = t(T::AsNoSeTocan);
                let label_w = text_width(dc, &f.sm, label) + e(8);
                text(dc, &f.sm, label, p.secondary, (tx, e(564), label_w, e(18)), Align::Left);
                let col = (tw - label_w) / 2.0;
                for (i, x) in excl.iter().enumerate() {
                    let (row, column) = (i / 2, i % 2);
                    text(
                        dc,
                        &f.sm,
                        &format!("• {x}"),
                        p.text,
                        (tx + label_w + col * column as f32, e(564 + 19 * row as i32), col - e(6), e(18)),
                        Align::Left,
                    );
                }
            }
        }
        Step::Review => match &a.review {
            ReviewState::InProgress => {
                let cx = x0 + e(16);
                let cw = usable_w - e(32);
                text(dc, &f.h, t(T::AsRevisandoTit), p.text, (cx, e(134), cw, e(24)), Align::Left);
                wrapped_text(dc, &f.norm, t(T::AsRevisandoSub), p.secondary, (cx, e(162), cw, e(40)));
                progress_in_card(dc, &f, p, progress_view.as_ref(), cx, cw, 202, 246, e, tone_color, None);
            }
            ReviewState::Ready(r) => {
                let cx = x0 + e(16);
                let cw = usable_w - e(32);
                let (title, color) = if r.items > 0 {
                    (t(T::AsListoTit), p.green)
                } else {
                    (t(T::AsNadaQueLiberar), p.text)
                };
                text(dc, &f.semi, title, color, (cx, e(132), cw - e(180), e(20)), Align::Left);
                if r.items > 0 {
                    text(
                        dc,
                        &f.large,
                        &tf(T::AsListoLinea, &[("n", &miles(r.items)), ("b", &bytes_dec(r.bytes))]),
                        p.text,
                        (cx, e(154), cw, e(32)),
                        Align::Left,
                    );
                    if let (Some(d), Some(h)) = (r.from, r.to) {
                        text(
                            dc,
                            &f.sm,
                            &tf(T::AsRango, &[("desde", &mes_anio(d)), ("hasta", &mes_anio(h))]),
                            p.secondary,
                            (cx, e(188), cw, e(18)),
                            Align::Left,
                        );
                    }
                } else {
                    text(dc, &f.norm, t(T::AsNadaSeleccionado), p.secondary, (cx, e(160), cw, e(24)), Align::Left);
                }
                for (i, (icon, row_text, tone)) in summary_rows.iter().enumerate() {
                    let y = e(236 + 26 * i as i32);
                    let color = match tone {
                        Tone::Good => p.green,
                        Tone::Warn => p.orange,
                        Tone::Normal => p.secondary,
                    };
                    if let Some(ic) = icon {
                        text(dc, &f.icon, ic, color, (x0 + e(16), y, e(20), e(26)), Align::Left);
                    }
                    let c = if *tone == Tone::Normal { p.text } else { color };
                    text(dc, &f.norm, row_text, c, (x0 + e(42), y, usable_w - e(58), e(26)), Align::Left);
                }
            }
            ReviewState::Expired => {
                let cx = x0 + e(16);
                let cw = usable_w - e(32);
                text(dc, &f.h, t(T::AsPlanVencido), p.orange, (cx, e(134), cw, e(24)), Align::Left);
                wrapped_text(dc, &f.norm, t(T::AsPlanVencidoTexto), p.text, (cx, e(164), cw, e(96)));
            }
            ReviewState::Error(m) => {
                let cx = x0 + e(16);
                let cw = usable_w - e(32);
                text(
                    dc,
                    &f.h,
                    tf(T::AsRevisionFallo, &[("e", &"")]).trim_end_matches([':', ' ']),
                    p.orange,
                    (cx, e(134), cw, e(24)),
                    Align::Left,
                );
                wrapped_text(dc, &f.norm, m, p.text, (cx, e(164), cw, e(96)));
            }
        },
        Step::Confirm => {
            let n = match &a.review {
                ReviewState::Ready(r) => r.items,
                _ => 0,
            };
            let b = bytes_dec(a.plan_bytes());
            text(dc, &f.title, &tf(T::AsConfirmarTit, &[("b", &b)]), p.text, (x0, e(118), usable_w, e(30)), Align::Left);
            wrapped_text(dc, &f.norm, &tf(T::AsConfirmarTexto, &[("n", &miles(n))]), p.secondary, (x0, e(154), usable_w, e(48)));
            for (idx, seg_key) in [T::AsSeg1, T::AsSeg2, T::AsSeg3].iter().enumerate() {
                let sy = e(222 + idx as i32 * 27);
                text(dc, &f.icon_sm, CHECK, p.green, (x0 + e(16), sy + e(2), e(16), e(20)), Align::Left);
                text(dc, &f.sm, t(*seg_key), p.text, (x0 + e(38), sy, usable_w - e(50), e(22)), Align::Left);
            }
            // One line is centered on the checkbox; two lines fill the card.
            let understood = (x0 + e(44), usable_w - e(58));
            if text_width(dc, &f.norm, t(T::AsEntiendo)) <= understood.1 {
                text(dc, &f.norm, t(T::AsEntiendo), p.text, (understood.0, e(322), understood.1, e(54)), Align::Left);
            } else {
                wrapped_text(dc, &f.norm, t(T::AsEntiendo), p.text, (understood.0, e(331), understood.1, e(40)));
            }
            let r = a.hold_rect();
            let active = a.enabled(Control::Hold);
            let color = if active { [255, 255, 255] } else { p.secondary };
            let hold_lbl = if a.hold.is_pressed() {
                let rem = ((1.0 - a.hold.progress(t_sec)) * HoldButton::DURATION).max(0.1);
                tf(T::AsManteniendo, &[("s", &decimal1(rem))])
            } else {
                tf(T::AsMantener, &[("b", &b)])
            };
            text(dc, &f.h, &hold_lbl, color, er(r), Align::Center);
            let help = if active { t(T::AsMantenerAyuda) } else { t(T::AsMantenerMarca) };
            text(dc, &f.sm, help, p.secondary, (x0, e(r.y + r.h + 10), usable_w, e(18)), Align::Center);
        }
        Step::Running => {
            text(dc, &f.h, t(T::AsEnMarchaTit), p.text, (x0, e(118), usable_w, e(24)), Align::Left);
            wrapped_text(dc, &f.norm, t(T::AsEnMarchaSub), p.secondary, (x0, e(146), usable_w, e(38)));
            let notice = a.cancelling.then(|| t(T::AsCancelando));
            progress_in_card(
                dc,
                &f,
                p,
                progress_view.as_ref(),
                x0 + e(16),
                usable_w - e(32),
                204,
                250,
                e,
                tone_color,
                notice,
            );
            // Live stats card rows: Batch, Speed, Time left, Freed so far.
            let (batch_str, speed_str, eta_str, freed_str, wait_secs) = if let Some(pr) = &a.progress {
                let bs = crate::release::BATCH_SIZE as u64;
                let tot_batches = pr.total.div_ceil(bs).max(1);
                let cur_batch = (pr.done / bs + 1).min(tot_batches);
                let batch = tf(T::AsLoteVal, &[("cur", &cur_batch), ("tot", &tot_batches)]);
                let speed = pr
                    .per_sec
                    .filter(|&r| r > 0.0)
                    .map(crate::tray::panel::rate)
                    .unwrap_or_else(|| t(T::Midiendo).to_string());
                let eta = pr
                    .remaining_secs()
                    .filter(|_| !pr.paused && pr.wait_until.is_none())
                    .map(crate::tray::panel::duration)
                    .unwrap_or_else(|| "—".into());
                let freed = crate::tray::panel::bytes_pair_dec(pr.bytes_done, pr.bytes_total);
                let wait = pr.wait_until.map(|u| (u - now_unix).max(0));
                (batch, speed, eta, freed, wait)
            } else {
                ("—".into(), t(T::Midiendo).to_string(), "—".into(), "—".into(), None)
            };
            let rows = [
                (t(T::AsLote), batch_str),
                (t(T::AsVelocidad), speed_str),
                (t(T::AsRestante), eta_str),
                (t(T::AsLiberadoHastaAhora), freed_str),
            ];
            for (i, (lbl, val)) in rows.iter().enumerate() {
                let ry = e(322 + i as i32 * 34);
                text(dc, &f.norm, lbl, p.secondary, (x0 + e(16), ry, usable_w - e(32), e(34)), Align::Left);
                text(dc, &f.semi, val, p.text, (x0 + e(16), ry, usable_w - e(32), e(34)), Align::Right);
            }
            if let Some(secs) = wait_secs {
                let d_str = format!("{:02}:{:02}", secs / 60, secs % 60);
                let msg = tf(T::AsApplePausaBanner, &[("d", &d_str)]);
                text(dc, &f.icon, WARN, p.amber, (x0 + e(16), e(488), e(20), e(24)), Align::Left);
                wrapped_text(dc, &f.sm, &msg, p.text, (x0 + e(42), e(483), usable_w - e(56), e(46)));
            }
        }
        Step::Result => {
            if let Some(r) = &a.result {
                let cx = x0 + e(16);
                let cw = usable_w - e(32);
                let b = bytes_dec(r.bytes);
                let (title, color) = match (r.deleted, r.cancelled) {
                    (0, _) => (t(T::AsResultadoNada).to_string(), p.text),
                    (_, true) => (tf(T::AsResultadoCancelado, &[("b", &b)]), p.amber),
                    _ => (tf(T::AsResultadoTit, &[("b", &b)]), p.green),
                };
                text(dc, &f.large, &title, color, (cx, e(132), cw, e(32)), Align::Left);
                text(
                    dc,
                    &f.norm,
                    &tf(T::AsResultadoElementos, &[("n", &miles(r.deleted))]),
                    p.text,
                    (cx, e(166), cw, e(20)),
                    Align::Left,
                );
                if r.failed > 0 {
                    text(
                        dc,
                        &f.sm,
                        &tf(T::AsResultadoFallidos, &[("n", &miles(r.failed))]),
                        p.orange,
                        (cx, e(190), cw, e(18)),
                        Align::Left,
                    );
                }
                text(dc, &f.icon, WARN, p.amber, (cx, e(248), e(20), e(22)), Align::Left);
                wrapped_text(dc, &f.norm, t(T::AsResultadoVaciar), p.text, (x0 + e(44), e(246), usable_w - e(60), e(62)));
                let (state_txt, color) = match &a.restore {
                    RestoreState::InProgress => (t(T::AsRestaurando).to_string(), p.secondary),
                    RestoreState::Done { restored, failed: 0 } => (tf(T::AsRestaurados, &[("n", &miles(*restored))]), p.green),
                    RestoreState::Done { restored, failed } => (
                        tf(T::AsRestauradosFallos, &[("n", &miles(*restored)), ("f", &miles(*failed))]),
                        p.orange,
                    ),
                    RestoreState::Error(m) => (tf(T::AsRestaurarFallo, &[("e", m)]), p.orange),
                    _ => (String::new(), p.text),
                };
                text(dc, &f.semi, &state_txt, color, (x0, e(382), usable_w, e(22)), Align::Left);
            }
        }
    }

    // Control labels.
    for (c, r) in &buttons {
        let (x, y, ww, hh) = er(*r);
        let active = a.enabled(*c);
        match c {
            Control::Preset(i) => {
                let chosen = a.preset == *i;
                let color = if chosen { [255, 255, 255] } else { p.text };
                text(dc, if chosen { &f.semi } else { &f.norm }, preset_text(*i), color, (x, y, ww, hh), Align::Center);
            }
            Control::TargetPreset(i) => {
                let chosen = a.target_custom_gb.is_none() && a.target_preset == *i;
                let color = if chosen { [255, 255, 255] } else { p.text };
                text(dc, if chosen { &f.semi } else { &f.norm }, &a.name(*c), color, (x, y, ww, hh), Align::Center);
            }
            Control::MediaFilter(m) => {
                let chosen = a.media == *m;
                let color = if chosen { [255, 255, 255] } else { p.text };
                text(dc, if chosen { &f.semi_sm } else { &f.sm }, &a.name(*c), color, (x, y, ww, hh), Align::Center);
            }
            Control::TargetOrderOldest | Control::TargetOrderLargest => {
                let chosen = (*c == Control::TargetOrderLargest) == a.target_largest_first;
                let color = if chosen { p.accent_text } else { p.text };
                text(dc, if chosen { &f.semi_sm } else { &f.sm }, &a.name(*c), color, (x, y, ww, hh), Align::Center);
            }
            Control::PeriodActionDelete | Control::PeriodActionKeep => {
                let chosen = (*c == Control::PeriodActionKeep) == (a.period_action == PeriodAction::Keep);
                let color = if chosen { [255, 255, 255] } else { p.text };
                text(dc, if chosen { &f.semi_sm } else { &f.sm }, &a.name(*c), color, (x, y, ww, hh), Align::Center);
            }
            Control::SelectAllPeriods | Control::ClearPeriods => {
                let color = if active { p.text } else { p.secondary };
                text(dc, &f.sm, &a.name(*c), color, (x, y, ww, hh), Align::Center);
            }
            Control::Year(year) => {
                let data = a.years.iter().find(|x| x.year == *year);
                let sel_count = a.selected_months_in_year(*year);
                let color = if active { p.text } else { p.secondary };
                text(dc, &f.semi, &year.to_string(), color, (x + e(28), y + e(2), (ww - e(30)).max(e(24)), e(17)), Align::Left);
                let sub = if sel_count > 0 && sel_count < 12 {
                    tf(T::AsParcial, &[("n", &sel_count)])
                } else if let Some(d) = data {
                    let count = if keep_mode { d.in_icloud } else { d.items };
                    tf(T::AsAnioCifras, &[("n", &miles(count)), ("b", &bytes_dec(d.bytes))])
                } else {
                    String::new()
                };
                let sub_color = if sel_count > 0 && sel_count < 12 {
                    if keep_mode { p.green } else { p.accent }
                } else {
                    p.secondary
                };
                text(dc, &f.sm, &sub, sub_color, (x + e(28), y + e(17), (ww - e(30)).max(e(24)), e(15)), Align::Left);
            }
            Control::ExpandYear(_) => {
                let color = if active { p.secondary } else { p.btn_border };
                text(dc, &f.semi, "›", color, (x, y, ww, hh), Align::Center);
            }
            Control::BackToYears | Control::ToggleWholeYear(_) => {
                text(dc, &f.sm, &a.name(*c), p.text, (x, y, ww, hh), Align::Center);
            }
            Control::Month(y_num, m_num) => {
                let months = criteria::by_months_for_year(&a.inventory, *y_num, a.now);
                let slot = &months[(*m_num - 1) as usize];
                let color = if active { p.text } else { p.secondary };
                text(dc, &f.semi_sm, month_short(*m_num), color, (x + e(30), y + e(4), ww - e(34), e(17)), Align::Left);
                let count = if keep_mode { slot.in_icloud } else { slot.items };
                let figures = if count > 0 {
                    tf(T::AsAnioCifras, &[("n", &miles(count)), ("b", &bytes_dec(slot.bytes))])
                } else {
                    "0".into()
                };
                text(dc, &f.sm, &figures, p.secondary, (x + e(30), y + e(21), ww - e(34), e(16)), Align::Left);
            }
            Control::Primary
            | Control::Secondary
            | Control::ViewPhotos
            | Control::ViewList
            | Control::OpenFolder
            | Control::HideToTray
            | Control::ViewDeleted
            | Control::Restore
            | Control::OpenIcloudPhotos => {
                let is_confirm_restore = *c == Control::Restore && a.restore == RestoreState::Confirm;
                let label = if is_confirm_restore {
                    t(T::AsRestaurarSeguro).to_string()
                } else {
                    a.name(*c)
                };
                let accent = *c == Control::Primary && matches!(a.step, Step::Choose | Step::Result)
                    || *c == Control::Primary
                        && a.step == Step::Review
                        && matches!(&a.review, ReviewState::Ready(r) if r.items > 0);
                let color = if !active {
                    p.secondary
                } else if is_confirm_restore {
                    [255, 255, 255]
                } else if accent {
                    p.accent_text
                } else {
                    p.text
                };
                text(dc, if accent || is_confirm_restore { &f.semi } else { &f.norm }, &label, color, (x, y, ww, hh), Align::Center);
            }
            _ => {}
        }
    }
    let _ = (DAY_PRESETS, TARGET_GB_PRESETS);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tone {
    Good,
    Warn,
    Normal,
}

/// Summary rows for the review step: `(icon, text, tone)`.
/// Contents of the wizard for screen readers: its controls, with what is painted on them, and the other texts.
pub fn items(a: &Wizard, scale: f32, now_unix: i64) -> Vec<Item> {
    let (w, h) = size(a, scale);
    let un = |v: f32| v / scale;
    let texts: Vec<_> = read_texts(w, h, |l| paint(l, a, false, scale, 0.0, now_unix)).into_iter().filter(|p| !p.is_icon()).collect();
    let owner = |p: &Painted| a.control_at(un(p.center().0) as f64, un(p.center().1) as f64);
    let area = |r: (f32, f32, f32, f32)| (un(r.0).round() as i32, un(r.1).round() as i32, un(r.2).round() as i32, un(r.3).round() as i32);
    let mut all: Vec<Item> = a
        .controls()
        .into_iter()
        .map(|(c, r)| {
            let own = phrase(texts.iter().filter(|p| owner(p) == Some(c)).map(|p| p.text.as_str()));
            let name = a.name(c);
            let some_of = |n: usize| if n == 0 { Toggled::False } else if n == 12 { Toggled::True } else { Toggled::Mixed };
            let (kind, on) = match c {
                Control::DaysMode => (Kind::Radio, Some((a.mode == Mode::Days).into())),
                Control::TargetMode => (Kind::Radio, Some((a.mode == Mode::Target).into())),
                Control::YearsMode => (Kind::Radio, Some((a.mode == Mode::Years).into())),
                Control::Preset(i) => (Kind::Radio, Some((a.preset == i).into())),
                Control::TargetPreset(i) => (Kind::Radio, Some((a.target_custom_gb.is_none() && a.target_preset == i).into())),
                Control::TargetOrderOldest => (Kind::Radio, Some((!a.target_largest_first).into())),
                Control::TargetOrderLargest => (Kind::Radio, Some(a.target_largest_first.into())),
                Control::PeriodActionDelete => (Kind::Radio, Some((a.period_action == PeriodAction::Delete).into())),
                Control::PeriodActionKeep => (Kind::Radio, Some((a.period_action == PeriodAction::Keep).into())),
                Control::MediaFilter(m) => (Kind::Radio, Some((a.media == m).into())),
                Control::Year(y) => (Kind::Check, Some(some_of(a.selected_months_in_year(y)))),
                Control::Month(y, m) => (Kind::Check, Some(a.chosen_months.contains(&(y, m)).into())),
                Control::Understood => (Kind::Check, Some(a.understood.into())),
                _ => (Kind::Button, None),
            };
            Item {
                id: id_of(format!("{c:?}")),
                kind,
                on,
                name: match c {
                    Control::ExpandYear(y) => tf(T::AccVerMeses, &[("y", &y)]),
                    _ if own.contains(&name) => own,
                    _ if name.contains(&own) => name,
                    _ => phrase([name.as_str(), own.as_str()]),
                },
                hint: (c == Control::Hold).then(|| t(T::AccMantener).into()),
                disabled: !a.enabled(c),
                press: c != Control::Hold,
                rect: (r.x, r.y, r.w, r.h),
                ..Default::default()
            }
        })
        .collect();
    let big = (15.0 * scale).round() as i32;
    all.extend(texts.iter().filter(|p| owner(p).is_none() && p.text.chars().any(char::is_alphabetic)).map(|p| {
        let r = area(p.rect);
        let heading = p.bold && p.size >= big;
        Item {
            id: id_of((r.0, r.1)),
            kind: if heading { Kind::Heading } else { Kind::Label },
            name: p.text.clone(),
            // What the wizard is doing and how it ended; not the figures that keep changing.
            live: heading && !p.text.starts_with(|c: char| c.is_ascii_digit()),
            rect: r,
            ..Default::default()
        }
    }));
    all.sort_by_key(|i| (i.rect.1, i.rect.0));
    all
}

fn plan_rows(a: &Wizard) -> Vec<(Option<&'static str>, String, Tone)> {
    let ReviewState::Ready(r) = &a.review else { return vec![] };
    let mut v = Vec::new();
    if r.items > 0 {
        v.push((Some(CHECK), tf(T::AsReverificados, &[("n", &miles(r.items))]), Tone::Good));
        if r.photos > 0 || r.videos > 0 {
            v.push((
                None,
                tf(
                    T::LibTabDesglose,
                    &[
                        ("p", &miles(r.photos)),
                        ("pb", &bytes_dec(r.photo_bytes)),
                        ("v", &miles(r.videos)),
                        ("vb", &bytes_dec(r.video_bytes)),
                    ],
                ),
                Tone::Normal,
            ));
        }
    }
    if !r.top_years.is_empty() {
        let parts: Vec<String> = r.top_years.iter().map(|(y, _, b)| format!("{y} ({})", bytes_dec(*b))).collect();
        v.push((None, tf(T::AsTopPeriodos, &[("s", &parts.join(" · "))]), Tone::Normal));
    }
    if r.items > 0 {
        v.push(if r.second_copy { (Some(CHECK), t(T::AsDosCopias).to_string(), Tone::Good) } else { (Some(WARN), t(T::AsUnaCopia).to_string(), Tone::Warn) });
    }
    if r.kept_hidden > 0 {
        v.push((Some(CHECK), tf(T::AsOcultasQuedan, &[("n", &miles(r.kept_hidden))]), Tone::Normal));
    }
    if r.no_second_copy > 0 {
        v.push((Some(WARN), tf(T::AsFaltaSegunda, &[("n", &miles(r.no_second_copy))]), Tone::Warn));
    }
    if r.excluded_reverification > 0 {
        v.push((Some(WARN), tf(T::AsExcluidosReverif, &[("n", &miles(r.excluded_reverification))]), Tone::Warn));
    }
    let s = Selection { not_copied: r.unverified, non_releasable: r.non_releasable, ..a.selection().clone() };
    let excl = exclusions(&s);
    if !excl.is_empty() {
        v.push((None, t(T::AsNoSeTocan).to_string(), Tone::Normal));
        v.extend(excl.into_iter().map(|x| (None, format!("   • {x}"), Tone::Normal)));
    }
    if r.atypical > 0 {
        v.push((None, tf(T::AsAtipicos, &[("n", &miles(r.atypical))]), Tone::Normal));
    }
    v
}

fn exclusions(s: &Selection) -> Vec<String> {
    [
        (s.not_copied, T::AsExclNoCopiados),
        (s.shared, T::AsExclCompartida),
        (s.non_releasable, T::AsExclNoLiberables),
        (s.recent, T::AsExclRecientes),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, c)| tf(c, &[("n", &miles(n))]))
    .collect()
}

#[allow(clippy::too_many_arguments)]
fn progress_in_card(
    dc: windows_sys::Win32::Graphics::Gdi::HDC,
    f: &Fonts,
    p: &Palette,
    v: Option<&ReleaseView>,
    x0: f32,
    width: f32,
    top_y: i32,
    below_y: i32,
    e: impl Fn(i32) -> f32,
    tone_color: impl Fn(ReleaseTone) -> Rgb,
    notice: Option<&str>,
) {
    let Some(v) = v else {
        text(dc, &f.semi, notice.unwrap_or_else(|| t(T::LibConsultando)), p.amber, (x0, e(top_y), width - e(64), e(22)), Align::Left);
        text(dc, &f.semi, "0%", p.secondary, (x0 + width - e(60), e(top_y), e(60), e(22)), Align::Right);
        return;
    };
    let color = tone_color(v.tone);
    let pct_str = v.fraction.map(|fr| format!("{}%", (fr.clamp(0.0, 1.0) * 100.0).round() as u32));
    let sub_w = if pct_str.is_some() { width - e(64) } else { width };
    text(dc, &f.semi, notice.unwrap_or(&v.subtitle), color, (x0, e(top_y), sub_w, e(22)), Align::Left);
    if let Some(pct) = &pct_str {
        text(dc, &f.semi, pct, color, (x0 + width - e(60), e(top_y), e(60), e(22)), Align::Right);
    }
    text(dc, &f.norm, &v.line, p.text, (x0, e(below_y), width, e(22)), Align::Left);
    text(dc, &f.sm, &v.line2, p.secondary, (x0, e(below_y + 24), width, e(20)), Align::Left);
}

fn month_short(m: u8) -> &'static str {
    const ES: [&str; 12] = ["Ene", "Feb", "Mar", "Abr", "May", "Jun", "Jul", "Ago", "Sep", "Oct", "Nov", "Dic"];
    const EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    const PT: [&str; 12] = ["Jan", "Fev", "Mar", "Abr", "Mai", "Jun", "Jul", "Ago", "Set", "Out", "Nov", "Dez"];
    let idx = (m.saturating_sub(1) as usize).min(11);
    match idioma() {
        Idioma::Es => ES[idx],
        Idioma::Pt => PT[idx],
        Idioma::En => EN[idx],
    }
}

#[allow(clippy::too_many_arguments)]
fn checkbox_tri(
    l: &mut Canvas,
    p: &Palette,
    x: f32,
    y: f32,
    side: f32,
    checked: bool,
    partial: bool,
    active: bool,
    fill: Rgb,
) {
    if partial {
        let r = side * 0.22;
        l.box_fill(x, y, side, side, r, fill, 1.0);
        let h = (side / 7.0).max(2.0);
        l.box_fill(x + side * 0.22, y + (side - h) / 2.0, side * 0.56, h, h / 2.0, [255, 255, 255], 1.0);
    } else {
        checkbox_colored(l, p, x, y, side, checked, active, fill);
    }
}

#[allow(clippy::too_many_arguments)]
fn checkbox_colored(l: &mut Canvas, p: &Palette, x: f32, y: f32, side: f32, checked: bool, active: bool, fill: Rgb) {
    let r = side * 0.22;
    if checked {
        l.box_fill(x, y, side, side, r, fill, 1.0);
        // Checkmark: two hand-drawn strokes (no dependency on symbol fonts).
        let g = (side / 9.0).max(1.5);
        let steps = 12;
        for i in 0..=steps {
            let k = i as f32 / steps as f32;
            let (ax, ay) = (x + side * (0.22 + 0.18 * k), y + side * (0.52 + 0.18 * k));
            l.box_fill(ax - g / 2.0, ay - g / 2.0, g, g, g / 2.0, [255, 255, 255], 1.0);
            let (bx, by) = (x + side * (0.40 + 0.38 * k), y + side * (0.70 - 0.42 * k));
            l.box_fill(bx - g / 2.0, by - g / 2.0, g, g, g / 2.0, [255, 255, 255], 1.0);
        }
    } else {
        l.box_fill(x, y, side, side, r, if active { p.secondary } else { p.btn_border }, 1.0);
        l.box_fill(x + 1.5, y + 1.5, side - 3.0, side - 3.0, r - 1.0, p.card, 1.0);
    }
}

/// Canvas size in pixels for a given scale.
pub fn size(a: &Wizard, scale: f32) -> (i32, i32) {
    ((a.size.0 as f32 * scale).round() as i32, (a.size.1 as f32 * scale).round() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_reader_knows_every_control_but_cannot_free_up_space_by_itself() {
        let mut a = Wizard::new(vec![], 1_790_000_000);
        for (step, mode) in [(Step::Choose, Mode::Days), (Step::Choose, Mode::Target), (Step::Choose, Mode::Years), (Step::Confirm, Mode::Days)] {
            (a.step, a.mode) = (step, mode);
            let all = items(&a, 1.5, 1_790_000_000);
            for (c, _) in a.controls() {
                let i = all.iter().find(|i| i.id == id_of(format!("{c:?}"))).unwrap();
                assert!(!i.name.is_empty(), "{c:?}");
                assert_eq!(i.press, c != Control::Hold);
                assert_eq!(i.disabled, !a.enabled(c));
            }
            assert!(all.iter().any(|i| i.kind == Kind::Heading));
        }
        let hold = items(&a, 1.0, 0).into_iter().find(|i| i.id == id_of("Hold")).unwrap();
        assert!(hold.hint.is_some(), "says how to do it with the keyboard");
    }
}
