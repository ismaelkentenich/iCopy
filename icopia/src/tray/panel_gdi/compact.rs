//! The small panel that opens over the tray icon.
use super::*;

/// Minimum panel size in pixels at 96 dpi (without the free-up-space section).
pub const WIDTH: i32 = 360;
pub const HEIGHT: i32 = 372;

/// Maximum content column width when the window is wide or maximized (divisible cleanly for 2 & 3 buttons).
pub(super) const MAX_CONTENT_WIDTH: i32 = 762;

/// Free-up-space card: where it starts, its height, and how much the panel grows with it.
pub(super) const RELEASE_Y: i32 = 300;
pub(super) const RELEASE_HEIGHT: i32 = 116;

pub(super) const EXTRA_RELEASE: i32 = RELEASE_HEIGHT + 8;

/// Panel height (96 dpi) for this view: grows if the free-up-space section is present.
pub fn height(v: &View) -> i32 {
    if v.release.is_some() {
        HEIGHT + EXTRA_RELEASE
    } else {
        HEIGHT
    }
}

/// Horizontal content bounds `(offset_x, content_width)` at 96 dpi (classic single-view panel).
/// Centers the content cleanly when the window is wider than `MAX_CONTENT_WIDTH`.
pub fn content_bounds(canvas_w: i32) -> (i32, i32) {
    let cw = canvas_w.clamp(WIDTH, MAX_CONTENT_WIDTH);
    let ox = ((canvas_w - cw) / 2).max(0);
    (ox, cw)
}

/// Rectangle `(x, y, width, height)` of a button, in pixels at 96 dpi for the default `WIDTH`.
pub fn button_rect(b: Button, footer: Footer) -> (i32, i32, i32, i32) {
    button_rect_in(b, footer, WIDTH, footer.height)
}

/// Rectangle `(x, y, width, height)` of a button inside a window of `(canvas_w, canvas_h)` at 96 dpi.
pub fn button_rect_in(
    b: Button,
    footer: Footer,
    canvas_w: i32,
    canvas_h: i32,
) -> (i32, i32, i32, i32) {
    let buttons = footer.buttons();
    let n = buttons.len() as i32;
    let (ox, cw) = content_bounds(canvas_w);
    let w = (cw - 2 * P - 8 * (n - 1)) / n;
    let h = canvas_h.max(footer.height);
    let y = h - FOOTER_HEIGHT + (FOOTER_HEIGHT - 32) / 2;
    let i = buttons.iter().position(|&x| x == b).unwrap_or(0) as i32;
    (ox + P + i * (w + 8), y, w, 32)
}

/// Button under a point in pixels at 96 dpi (default `WIDTH`).
pub fn button_at(x: f64, y: f64, footer: Footer) -> Option<Button> {
    button_at_in(x, y, footer, WIDTH, footer.height)
}

/// Button under a point in pixels at 96 dpi inside a window of `(canvas_w, canvas_h)`.
pub fn button_at_in(
    x: f64,
    y: f64,
    footer: Footer,
    canvas_w: i32,
    canvas_h: i32,
) -> Option<Button> {
    footer.buttons().into_iter().find(|&b| {
        let (bx, by, bw, bh) = button_rect_in(b, footer, canvas_w, canvas_h);
        x >= bx as f64 && x < (bx + bw) as f64 && y >= by as f64 && y < (by + bh) as f64
    })
}

/// Paints the full panel (classic single-view layout, used by examples and tests).
pub fn paint(l: &mut Canvas, v: &View, dark: bool, scale: f32, hover: Option<Button>, pulse: f32) {
    paint_compact_panel(l, v, dark, scale, hover.map(Hit::BackupButton), pulse);
}

pub(super) fn paint_compact_panel(
    l: &mut Canvas,
    v: &View,
    dark: bool,
    scale: f32,
    hover: Option<Hit>,
    pulse: f32,
) {
    let p = if dark { &DARK } else { &LIGHT };
    let e = |x: i32| x as f32 * scale;
    let (w, h) = (l.width as f32, l.height as f32);
    let canvas_w = (w / scale).round() as i32;
    let canvas_h = (h / scale).round() as i32;
    let disp = footer(v);
    let min_h = disp.height;
    let eff_h = canvas_h.max(min_h);
    let footer_y = eff_h - FOOTER_HEIGHT;
    let (ox, cw) = content_bounds(canvas_w);
    let btn_hover = match hover {
        Some(Hit::BackupButton(b)) => Some(b),
        _ => None,
    };
    let release_card_hover = hover == Some(Hit::BackupReleaseCard);

    // Background, footer, and its separator line.
    l.box_fill(0.0, 0.0, w, h, 0.0, p.bg, 1.0);
    l.box_fill(0.0, e(footer_y), w, h - e(footer_y), 0.0, p.footer, 1.0);
    l.box_fill(
        0.0,
        e(footer_y),
        w,
        scale.round().max(1.0),
        0.0,
        p.line,
        1.0,
    );

    let left_x = e(ox + P);
    let right_x = e(ox + cw - P);
    let usable_w = e(cw - 2 * P);
    let ind_color = match v.indicator {
        Indicator::Live => p.green,
        Indicator::UpToDate | Indicator::Waiting => p.gray,
        Indicator::Paused | Indicator::SignIn | Indicator::Attention => p.orange,
        Indicator::Error => p.red,
    };
    let f_title = Font::new(e(19), true);
    let f_name = Font::new(e(14), true);
    let f_btn = Font::new(e(13), true);
    let f_norm = Font::new(e(13), false);
    let f_sm = Font::new(e(12), false);
    let f_sm_b = Font::new(e(12), true);

    let release_color = v.release.as_ref().map(|lv| match lv.tone {
        ReleaseTone::Active => p.amber,
        ReleaseTone::Done => p.green,
        ReleaseTone::Problem => p.orange,
    });
    let pad = e(14);
    let pct_str = v
        .fraction
        .map(|fr| format!("{}%", (fr.clamp(0.0, 1.0) * 100.0).round() as u32));


    let extra_v = (eff_h - min_h).max(0);
    let oy = (extra_v / 3).min(72);
    let side = e(20).round() as i32;
    let glyph = cached_app_icon(side as u32);
    l.image(
        &glyph,
        side,
        left_x.round() as i32,
        e(oy + 18).round() as i32,
    );

    let label = v.indicator.text();
    let label_w = text_width(l.dc, &f_sm_b, label);
    let dot_x = right_x - label_w - e(14);
    let dot_y = e(oy + 26);
    if v.indicator.pulses() {
        let radius = e(4) + e(6) * pulse;
        l.box_fill(
            dot_x + e(4) - radius,
            dot_y - radius,
            radius * 2.0,
            radius * 2.0,
            radius,
            ind_color,
            0.35 * (1.0 - pulse),
        );
    }
    l.box_fill(dot_x, dot_y - e(4), e(8), e(8), e(4), ind_color, 1.0);

    let (bar_x, bar_y, bar_w, bar_h) = (left_x, e(oy + 92), usable_w, e(4));
    l.box_fill(bar_x, bar_y, bar_w, bar_h, bar_h / 2.0, p.track, 1.0);
    match v.fraction {
        Some(f) if f > 0.0 => l.box_fill(
            bar_x,
            bar_y,
            (bar_w * f as f32).max(bar_h),
            bar_h,
            bar_h / 2.0,
            p.accent,
            1.0,
        ),
        Some(_) => {}
        None => {
            let seg = bar_w * 0.3;
            let x = bar_x - seg + (bar_w + seg) * pulse;
            let (x0, x1) = (x.max(bar_x), (x + seg).min(bar_x + bar_w));
            if x1 > x0 {
                l.box_fill(x0, bar_y, x1 - x0, bar_h, bar_h / 2.0, p.accent, 1.0);
            }
        }
    }

    let card_y = e(oy + 154);
    let row_h = e(34);
    l.box_fill(
        left_x,
        card_y,
        usable_w,
        row_h * 4.0 + e(4),
        e(8),
        p.card_border,
        1.0,
    );
    l.box_fill(
        left_x + 1.0,
        card_y + 1.0,
        usable_w - 2.0,
        row_h * 4.0 + e(4) - 2.0,
        e(7),
        p.card,
        1.0,
    );
    for i in 1..4 {
        l.box_fill(
            left_x + e(12),
            card_y + e(2) + row_h * i as f32,
            usable_w - e(24),
            scale.round().max(1.0),
            0.0,
            p.line,
            0.8,
        );
    }

    let release_y = e(oy + RELEASE_Y);
    if let (Some(lv), Some(color)) = (&v.release, release_color) {
        let border = if release_card_hover {
            p.accent
        } else {
            p.card_border
        };
        let bg = if release_card_hover {
            p.btn_hover
        } else {
            p.card
        };
        l.box_fill(
            left_x,
            release_y,
            usable_w,
            e(RELEASE_HEIGHT),
            e(8),
            border,
            1.0,
        );
        l.box_fill(
            left_x + 1.0,
            release_y + 1.0,
            usable_w - 2.0,
            e(RELEASE_HEIGHT) - 2.0,
            e(7),
            bg,
            1.0,
        );
        let (bx, by, bw) = (left_x + pad, release_y + e(56), usable_w - 2.0 * pad);
        l.box_fill(bx, by, bw, e(4), e(2), p.track, 1.0);
        match lv.fraction {
            Some(f) if f > 0.0 => {
                l.box_fill(bx, by, (bw * f as f32).max(e(4)), e(4), e(2), color, 1.0)
            }
            Some(_) => {}
            None => {
                let seg = bw * 0.3;
                let x = bx - seg + (bw + seg) * pulse;
                let (x0, x1) = (x.max(bx), (x + seg).min(bx + bw));
                if x1 > x0 {
                    l.box_fill(x0, by, x1 - x0, e(4), e(2), color, 1.0);
                }
            }
        }
    }

    for b in disp.buttons() {
        let (bx, by, bw, bh) = button_rect_in(b, disp, canvas_w, eff_h);
        let (bg, border) = match b {
            Button::Pause => (
                if btn_hover == Some(b) {
                    p.accent_btn_hover
                } else {
                    p.accent_btn
                },
                p.accent_btn,
            ),
            Button::Release | Button::Folder => (
                if btn_hover == Some(b) {
                    p.btn_hover
                } else {
                    p.btn
                },
                p.btn_border,
            ),
        };
        l.box_fill(e(bx), e(by), e(bw), e(bh), e(5), border, 1.0);
        l.box_fill(
            e(bx) + 1.0,
            e(by) + 1.0,
            e(bw) - 2.0,
            e(bh) - 2.0,
            e(4),
            bg,
            1.0,
        );
    }

    let dc = l.dc;
    unsafe { gdi::GdiFlush() };
    text(
        dc,
        &f_name,
        "iCopy",
        p.text,
        (
            left_x + e(28),
            e(oy + 16),
            (usable_w - label_w - e(48)).max(e(80)),
            e(24),
        ),
        Align::Left,
    );
    text(
        dc,
        &f_sm_b,
        label,
        p.secondary,
        (right_x - label_w - e(2), e(oy + 14), label_w + e(2), e(24)),
        Align::Right,
    );

    let title_w = if pct_str.is_some() {
        usable_w - e(64)
    } else {
        usable_w
    };
    text(
        dc,
        &f_title,
        &v.title,
        p.text,
        (left_x, e(oy + 54), title_w, e(30)),
        Align::Left,
    );
    if let Some(pct) = &pct_str {
        let pct_color = if v.indicator.pulses() {
            p.accent
        } else {
            p.secondary
        };
        text(
            dc,
            &f_name,
            pct,
            pct_color,
            (left_x + usable_w - e(60), e(oy + 56), e(60), e(26)),
            Align::Right,
        );
    }
    text(
        dc,
        &f_sm,
        &v.line,
        p.text,
        (left_x, e(oy + 102), usable_w, e(18)),
        Align::Left,
    );
    text(
        dc,
        &f_sm,
        &v.total_line,
        p.secondary,
        (left_x, e(oy + 121), usable_w, e(18)),
        Align::Left,
    );

    let rows = [
        (t(T::FilaAhora), &v.now),
        (v.speed_label, &v.speed),
        (t(T::FilaListado), &v.listing),
        (t(T::FilaErrores), &v.errors),
    ];
    for (i, (name, val)) in rows.iter().enumerate() {
        let y = card_y + e(2) + row_h * i as f32;
        let x = left_x + e(12);
        let width = usable_w - e(24);
        text(
            dc,
            &f_norm,
            name,
            p.secondary,
            (x, y, width, row_h),
            Align::Left,
        );
        let name_w = text_width(dc, &f_norm, name) + e(16);
        text(
            dc,
            &f_norm,
            val,
            p.text,
            (x + name_w, y, width - name_w, row_h),
            Align::Right,
        );
    }
    if let (Some(lv), Some(color)) = (&v.release, release_color) {
        let (x, width) = (left_x + pad, usable_w - 2.0 * pad);
        text(
            dc,
            &f_name,
            &lv.title,
            p.text,
            (x, release_y + e(10), width, e(20)),
            Align::Left,
        );
        let r_pct = lv
            .fraction
            .map(|fr| format!("{}%", (fr.clamp(0.0, 1.0) * 100.0).round() as u32));
        let sub_w = if r_pct.is_some() {
            width - e(52)
        } else {
            width
        };
        text(
            dc,
            &f_sm,
            &lv.subtitle,
            color,
            (x, release_y + e(30), sub_w, e(18)),
            Align::Left,
        );
        if let Some(pct) = &r_pct {
            text(
                dc,
                &f_btn,
                pct,
                color,
                (x + width - e(48), release_y + e(29), e(48), e(18)),
                Align::Right,
            );
        }
        text(
            dc,
            &f_sm,
            &lv.line,
            p.text,
            (x, release_y + e(66), width, e(18)),
            Align::Left,
        );
        text(
            dc,
            &f_sm,
            &lv.line2,
            p.secondary,
            (x, release_y + e(84), width, e(18)),
            Align::Left,
        );
    }
    for b in disp.buttons() {
        let (bx, by, bw, bh) = button_rect_in(b, disp, canvas_w, eff_h);
        let (label, color) = match b {
            Button::Pause => (v.primary.text(), p.accent_text),
            Button::Release => (t(T::BotLiberar), p.text),
            Button::Folder => (t(T::BotCarpeta), p.text),
        };
        let font = if b == Button::Pause { &f_btn } else { &f_norm };
        text(
            dc,
            font,
            label,
            color,
            (e(bx), e(by), e(bw), e(bh)),
            Align::Center,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_grows_with_release_section_and_buttons_move_down() {
        use crate::tray::panel::{view, Measurements, ReleaseTone, ReleaseView};
        use crate::tray::state::{Phase, UiState};
        let mut v = view(&UiState::no_data(Phase::Idle), Measurements::default(), 0);
        assert_eq!(height(&v), HEIGHT);
        let (_, y, _, _) = button_rect(Button::Pause, footer(&v));
        assert_eq!(
            button_at(20.0, y as f64 + 1.0, footer(&v)),
            Some(Button::Pause)
        );
        v.release = Some(ReleaseView {
            title: String::new(),
            subtitle: String::new(),
            fraction: None,
            line: String::new(),
            line2: String::new(),
            tone: ReleaseTone::Active,
        });
        let h = height(&v);
        assert_eq!(h, HEIGHT + EXTRA_RELEASE);
        let (_, y2, _, h2) = button_rect(Button::Folder, footer(&v));
        assert_eq!(y2, y + EXTRA_RELEASE);
        assert!(
            y2 + h2 <= h && y2 >= RELEASE_Y + RELEASE_HEIGHT,
            "buttons stay in the footer, below the card"
        );
        assert_eq!(button_at(20.0, y as f64 + 1.0, footer(&v)), None);
    }

    #[test]
    fn release_button_appears_when_backup_is_up_to_date() {
        use crate::registry::Progress;
        use crate::tray::panel::{view, Measurements};
        use crate::tray::state::{Phase, UiState};
        let up_to_date = Progress {
            parts: 2,
            verified: 2,
            total_bytes: 2,
            verified_bytes: 2,
            ..Progress::default()
        };
        let v = view(
            &UiState::with_progress(Phase::Idle, &up_to_date),
            Measurements::default(),
            0,
        );
        let d = footer(&v);
        assert_eq!(
            d.buttons(),
            vec![Button::Pause, Button::Release, Button::Folder]
        );
        let (x0, _, w0, _) = button_rect(Button::Pause, d);
        let (x2, y2, w2, _) = button_rect(Button::Folder, d);
        assert_eq!((x0, x2 + w2), (P, WIDTH - P), "span full width");
        assert_eq!(w0, w2);
        let (x1, _, _, _) = button_rect(Button::Release, d);
        assert_eq!(
            button_at(x1 as f64 + 2.0, y2 as f64 + 2.0, d),
            Some(Button::Release)
        );
        let pending = Progress {
            parts: 2,
            verified: 1,
            ..up_to_date
        };
        let v = view(
            &UiState::with_progress(Phase::Idle, &pending),
            Measurements::default(),
            0,
        );
        assert!(!footer(&v).release, "only when everything is copied");
    }

    #[test]
    fn maximized_window_centers_buttons_and_pins_footer_to_bottom() {
        let f = Footer {
            height: HEIGHT,
            release: true,
        };
        let (x0, y0, _w0, h0) = button_rect_in(Button::Pause, f, 1920, 1080);
        let (x2, y2, w2, _) = button_rect_in(Button::Folder, f, 1920, 1080);
        let (ox, cw) = content_bounds(1920);
        assert_eq!(cw, MAX_CONTENT_WIDTH);
        assert_eq!(ox, (1920 - MAX_CONTENT_WIDTH) / 2);
        assert_eq!(x0, ox + P);
        assert_eq!(x2 + w2, ox + cw - P);
        assert_eq!(y0, y2);
        assert!(y0 + h0 <= 1080 && y0 >= 1080 - FOOTER_HEIGHT);
        assert_eq!(
            button_at_in(x0 as f64 + 4.0, y0 as f64 + 4.0, f, 1920, 1080),
            Some(Button::Pause)
        );
        assert_eq!(
            button_at_in(10.0, y0 as f64 + 4.0, f, 1920, 1080),
            None,
            "outside centered column"
        );
    }
}
