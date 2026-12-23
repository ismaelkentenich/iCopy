//! Pieces shared by the tabs: cards, buttons, switches, lists, and scrollbar.
use super::*;

/// Corner radius of cards.
pub(super) const CARD_R: i32 = 16;

/// Logical rectangle `(x, y, w, h)` at 96 dpi.
pub(super) type Area = (i32, i32, i32, i32);

/// Drawing helper in logical (96 dpi) coordinates: shared look for cards, buttons, bars, and text.
/// `dy` is the vertical scroll offset subtracted from every `y`.
pub(super) struct Pen<'a> {
    pub(super) l: &'a mut Canvas,
    pub(super) p: &'static Palette,
    pub(super) dark: bool,
    pub(super) s: f32,
    pub(super) dy: i32,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Look {
    Primary,
    Plain,
    /// Plain with a red label (destructive or sign-out).
    Danger,
    /// Plain with a dimmed label.
    Muted,
    /// Plain with an accent label.
    Accent,
    /// Second click pending: filled amber.
    Warn,
}

impl<'a> Pen<'a> {
    pub(super) fn new(l: &'a mut Canvas, dark: bool, s: f32) -> Pen<'a> {
        Pen { l, p: if dark { &DARK } else { &LIGHT }, dark, s, dy: 0 }
    }

    /// Canvas size in logical pixels.
    pub(super) fn size(&self) -> (i32, i32) {
        ((self.l.width as f32 / self.s).round() as i32, (self.l.height as f32 / self.s).round() as i32)
    }

    pub(super) fn px(&self, (x, y, w, h): Area) -> (f32, f32, f32, f32) {
        (x as f32 * self.s, (y - self.dy) as f32 * self.s, w as f32 * self.s, h as f32 * self.s)
    }

    pub(super) fn fill(&mut self, r: Area, radius: i32, c: Rgb, alpha: f32) {
        let (x, y, w, h) = self.px(r);
        self.l.box_fill(x, y, w, h, radius as f32 * self.s, c, alpha);
    }

    /// Filled rounded rectangle with a 1-pixel border.
    pub(super) fn frame(&mut self, r: Area, radius: i32, border: Rgb, bg: Rgb) {
        let (x, y, w, h) = self.px(r);
        self.l.box_frame((x, y, w, h), radius as f32 * self.s, border, bg);
    }

    /// Standard surface; `hot` = clickable and under the cursor.
    pub(super) fn card(&mut self, r: Area, hot: bool) {
        let (border, bg) = if hot { (self.p.accent, self.p.btn_hover) } else { (self.p.card_border, self.p.card) };
        self.frame(r, CARD_R, border, bg);
    }

    /// Hairline separator.
    pub(super) fn line(&mut self, x: i32, y: i32, w: i32) {
        let (x, y, w, _) = self.px((x, y, w, 0));
        self.l.box_fill(x, y, w, self.s.round().max(1.0), 0.0, self.p.line, 1.0);
    }

    /// Soft tinted square with an icon.
    pub(super) fn badge(&mut self, (x, y): (i32, i32), side: i32, glyph: &str, c: Rgb) {
        self.fill((x, y, side, side), side * 3 / 10, c, if self.dark { 0.14 } else { 0.10 });
        self.icon(side * 2 / 5 + 1, glyph, c, (x, y, side, side));
    }

    /// Progress bar; without a fraction, an animated segment.
    pub(super) fn bar(&mut self, (x, y, w, h): Area, fraction: Option<f64>, pulse: f32, c: Rgb) {
        let (bx, by, bw, bh) = self.px((x, y, w, h));
        self.l.box_fill(bx, by, bw, bh, bh / 2.0, self.p.track, 1.0);
        let (x0, x1) = match fraction {
            Some(f) if f > 0.0 => (bx, bx + (bw * f.min(1.0) as f32).max(bh)),
            Some(_) => return,
            None => {
                let seg = bw * 0.3;
                let x = bx - seg + (bw + seg) * pulse;
                (x.max(bx), (x + seg).min(bx + bw))
            }
        };
        self.l.box_fill(x0, by, x1 - x0, bh, bh / 2.0, c, 1.0);
    }

    pub(super) fn button(&mut self, r: Area, label: &str, look: Look, hover: bool) {
        let p = self.p;
        let (border, bg, color) = match look {
            Look::Primary if hover => (p.accent_btn_hover, p.accent_btn_hover, p.accent_text),
            Look::Primary => (p.accent_btn, p.accent_btn, p.accent_text),
            Look::Warn => (p.amber, p.amber, if self.dark { [20, 24, 29] } else { [255, 255, 255] }),
            _ => (
                p.btn_border,
                if hover { p.btn_hover } else { p.btn },
                match look {
                    Look::Danger => p.red,
                    Look::Muted => p.secondary,
                    Look::Accent => p.accent,
                    _ => p.text,
                },
            ),
        };
        self.frame(r, r.3 / 2, border, bg);
        let bold = matches!(look, Look::Primary | Look::Warn);
        let size = if r.3 < 30 || self.width(13, bold, label) > r.2 - 12 { 12 } else { 13 };
        self.text(size, bold, label, color, (r.0 + 6, r.1, r.2 - 12, r.3), Align::Center);
    }

    pub(super) fn text(&self, size: i32, bold: bool, s: &str, c: Rgb, r: Area, al: Align) {
        text(self.l.dc, &Font::new(size as f32 * self.s, bold), s, c, self.px(r), al);
    }

    pub(super) fn wrapped(&self, size: i32, s: &str, c: Rgb, r: Area) {
        wrapped_text(self.l.dc, &Font::new(size as f32 * self.s, false), s, c, self.px(r));
    }

    pub(super) fn icon(&self, size: i32, glyph: &str, c: Rgb, r: Area) {
        text(self.l.dc, &Font::family(size as f32 * self.s, false, "Segoe MDL2 Assets"), glyph, c, self.px(r), Align::Center);
    }

    pub(super) fn width(&self, size: i32, bold: bool, s: &str) -> i32 {
        (text_width(self.l.dc, &Font::new(size as f32 * self.s, bold), s) / self.s).ceil() as i32
    }

    /// Small heading above a card.
    pub(super) fn section(&self, label: &str, x: i32, card_y: i32, w: i32) {
        self.text(14, true, label, self.p.text, (x + 2, card_y - 28, w, 20), Align::Left);
    }

    /// Window background; the footer is painted later, over the scrolled content.
    pub(super) fn background(&mut self) {
        self.l.box_fill(0.0, 0.0, self.l.width as f32, self.l.height as f32, 0.0, self.p.bg, 1.0);
    }

    /// Footer area: same color as the page; in tabs that scroll, the content fades out above it.
    pub(super) fn footer_bar(&mut self, fade: bool) {
        let (w, h) = self.size();
        self.dy = 0;
        let y = h - FOOTER_HEIGHT;
        self.fill((SIDEBAR_W, y, w - SIDEBAR_W + 1, FOOTER_HEIGHT + 1), 0, self.p.bg, 1.0);
        if fade {
            self.fade(y - 12, false);
        }
    }

    /// 12-pixel strip of the page color, solid at the top (`down`) or at the bottom.
    pub(super) fn fade(&mut self, y: i32, down: bool) {
        let (w, _) = self.size();
        for i in 0..6 {
            let k = if down { 6 - i } else { i + 1 };
            self.fill((SIDEBAR_W, y + i * 2, w - SIDEBAR_W + 1, 2), 0, self.p.bg, k as f32 / 7.0);
        }
    }

    /// Highlight surface of each tab, for white text.
    pub(super) fn hero(&mut self, r: Area, tone: Hero) {
        let (from, to) = match tone {
            Hero::Good => ([8, 66, 42], [24, 128, 80]),
            Hero::Paused => ([38, 48, 44], [78, 94, 87]),
            Hero::Attention => ([110, 46, 6], [168, 82, 14]),
            Hero::Error => ([106, 22, 20], [176, 46, 38]),
        };
        let area = self.px(r);
        self.l.gradient(area, CARD_R as f32 * self.s, from, to, self.s);
    }

    /// White bar over a [`Pen::hero`].
    pub(super) fn hero_bar(&mut self, r @ (x, y, w, h): Area, fraction: Option<f64>, pulse: f32) {
        self.fill(r, h / 2, WHITE, 0.22);
        match fraction {
            Some(f) if f > 0.0 => self.fill((x, y, ((w as f64 * f.min(1.0)) as i32).max(h), h), h / 2, WHITE, 1.0),
            Some(_) => {}
            None => {
                let seg = w * 3 / 10;
                let from = x - seg + ((w + seg) as f32 * pulse) as i32;
                let (a, b) = (from.max(x), (from + seg).min(x + w));
                if b > a {
                    self.fill((a, y, b - a, h), h / 2, WHITE, 1.0);
                }
            }
        }
    }

    /// Text that drops to a smaller size before it would be cut.
    pub(super) fn text_fit(&self, sizes: [i32; 2], s: &str, c: Rgb, r: Area, al: Align) {
        let size = if self.width(sizes[0], true, s) <= r.2 { sizes[0] } else { sizes[1] };
        self.text(size, true, s, c, r, al);
    }
}

pub(super) const WHITE: Rgb = [255, 255, 255];

/// Secondary text over a hero surface.
pub(super) const HERO_SOFT: Rgb = [222, 236, 229];

#[derive(Clone, Copy)]
pub(super) enum Hero {
    Good,
    Paused,
    Attention,
    Error,
}

pub(super) fn tone_color(p: &Palette, tone: ReleaseTone) -> Rgb {
    match tone {
        ReleaseTone::Active => p.amber,
        ReleaseTone::Done => p.green,
        ReleaseTone::Problem => p.orange,
    }
}

/// "Freeing up space" card, shared by the Backup and Free up tabs. `reserve` keeps room for buttons.
pub(super) fn paint_release_card(pen: &mut Pen, r: Area, v: &crate::tray::panel::ReleaseView, pulse: f32, hot: bool, reserve: i32) {
    let (x, y, w, _) = r;
    let col = tone_color(pen.p, v.tone);
    pen.card(r, hot);
    let (ix, iw) = (x + 18, w - 36);
    pen.text(14, true, &v.title, pen.p.text, (ix, y + 12, iw - reserve, 20), Align::Left);
    let pct = v.fraction.map(|f| format!("{}%", (f.clamp(0.0, 1.0) * 100.0).round() as u32));
    pen.text(12, true, &v.subtitle, col, (ix, y + 35, iw - 56, 18), Align::Left);
    if let Some(pct) = &pct {
        pen.text(13, true, pct, col, (ix + iw - 52, y + 35, 52, 18), Align::Right);
    }
    pen.bar((ix, y + 59, iw, 6), v.fraction, pulse, col);
    pen.text(12, false, &v.line, pen.p.text, (ix, y + 71, iw, 17), Align::Left);
    pen.text(12, false, &v.line2, pen.p.secondary, (ix, y + 88, iw, 17), Align::Left);
}

/// Footer button `idx` of `n`: equal widths, capped so they stay buttons on wide windows.
pub(super) fn footer_button_rect(idx: i32, n: i32, canvas_w: i32, canvas_h: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let w = ((cw - 2 * P - 8 * (n - 1)) / n).min(196);
    (ox + P + idx * (w + 8), canvas_h - FOOTER_HEIGHT + (FOOTER_HEIGHT - 38) / 2, w, 38)
}

pub(super) const DROPDOWN_ITEM_H: i32 = 28;

pub(super) fn in_rect(x: f64, y: f64, (rx, ry, rw, rh): (i32, i32, i32, i32)) -> bool {
    x >= rx as f64 && x < (rx + rw) as f64 && y >= ry as f64 && y < (ry + rh) as f64
}

/// "Segoe MDL2 Assets" right chevron.
pub(super) const CHEVRON: &str = "\u{E76C}";

pub(super) fn paint_scrollbar(
    l: &mut Canvas,
    p: &Palette,
    scale: f32,
    (tx, ty, tw, th): (i32, i32, i32, i32),
    view_ratio: f32,
    pos_ratio: f32,
    active: bool,
) {
    let e = |x: i32| x as f32 * scale;
    let bar_w = if active { e(8) } else { e(6) };
    let bar_x = e(tx) + (e(tw) - bar_w) / 2.0;
    let track_y = e(ty);
    let track_h = e(th).max(e(24));
    let thumb_h = (track_h * view_ratio.clamp(0.08, 1.0))
        .max(e(28))
        .min(track_h);
    let thumb_y = track_y + (track_h - thumb_h) * pos_ratio.clamp(0.0, 1.0);
    l.box_fill(
        bar_x,
        track_y,
        bar_w,
        track_h,
        bar_w / 2.0,
        p.track,
        if active { 0.7 } else { 0.4 },
    );
    let thumb_col = if active { p.accent } else { p.gray };
    l.box_fill(
        bar_x,
        thumb_y,
        bar_w,
        thumb_h,
        bar_w / 2.0,
        thumb_col,
        if active { 0.95 } else { 0.8 },
    );
}

/// A clickable row inside a card: icon, title, explanation, and a chevron.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_action_row(pen: &mut Pen, r: Area, glyph: &str, title: &str, sub: &str, first: bool, enabled: bool, hot: bool, reserve: i32) {
    let p = pen.p;
    let (x, y, w, h) = r;
    if hot {
        pen.fill((x + 4, y + 2, w - 8, h - 4), 12, p.btn_hover, 1.0);
    } else if !first {
        pen.line(x + 62, y, w - 78);
    }
    pen.badge((x + 14, y + (h - 34) / 2), 34, glyph, if enabled { p.accent } else { p.gray });
    let tw = w - 62 - 40 - reserve;
    let ty = y + (h - 38) / 2;
    pen.text(13, true, title, if enabled { p.text } else { p.secondary }, (x + 62, ty, tw, 19), Align::Left);
    pen.text(12, false, sub, p.secondary, (x + 62, ty + 20, tw, 17), Align::Left);
    pen.icon(10, CHEVRON, if hot { p.accent } else { p.secondary }, (x + w - 30, y, 14, h));
}

/// Paints a rounded select dropdown trigger box (`[ Value   ▾ ]`) with an anti-aliased chevron.
pub(super) fn paint_select_box(
    l: &mut Canvas,
    p: &Palette,
    scale: f32,
    (x, y, w, h): (f32, f32, f32, f32),
    is_open: bool,
    is_hover: bool,
) {
    let e = |v: i32| v as f32 * scale;
    let border = if is_open || is_hover {
        p.accent
    } else {
        p.btn_border
    };
    let bg = if is_open || is_hover {
        p.btn_hover
    } else {
        p.btn
    };
    let inset = if is_open { 1.5 * scale.max(1.0) } else { 1.0 };
    l.box_fill(x, y, w, h, e(9), border, 1.0);
    l.box_fill(
        x + inset,
        y + inset,
        w - 2.0 * inset,
        h - 2.0 * inset,
        e(8),
        bg,
        1.0,
    );
    // Subtle separator before chevron + crisp anti-aliased chevron.
    let sep_x = x + w - e(22);
    l.box_fill(
        sep_x,
        y + e(5),
        scale.round().max(1.0),
        h - e(10),
        0.0,
        p.line,
        0.7,
    );
    let chev_color = if is_open || is_hover {
        p.accent
    } else {
        p.secondary
    };
    paint_chevron(
        l,
        x + w - e(11),
        y + h / 2.0,
        3.6 * scale,
        is_open,
        chev_color,
        scale,
    );
}

pub(super) fn paint_chevron(l: &mut Canvas, cx: f32, cy: f32, half_w: f32, up: bool, color: Rgb, scale: f32) {
    let g = (1.6 * scale).max(1.4);
    let steps = 8;
    for i in 0..=steps {
        let k = i as f32 / steps as f32;
        let dy = if up {
            half_w * 0.5 - k * half_w
        } else {
            -half_w * 0.5 + k * half_w
        };
        let lx = cx - half_w + k * half_w;
        let rx = cx + half_w - k * half_w;
        let py = cy + dy;
        l.box_fill(lx - g / 2.0, py - g / 2.0, g, g, g / 2.0, color, 1.0);
        l.box_fill(rx - g / 2.0, py - g / 2.0, g, g, g / 2.0, color, 1.0);
    }
}

pub(super) fn paint_checkmark_small(l: &mut Canvas, x: f32, y: f32, side: f32, color: Rgb) {
    let g = (side / 7.5).max(1.5);
    let steps = 10;
    for i in 0..=steps {
        let k = i as f32 / steps as f32;
        let (ax, ay) = (x + side * (0.15 + 0.22 * k), y + side * (0.52 + 0.22 * k));
        l.box_fill(ax - g / 2.0, ay - g / 2.0, g, g, g / 2.0, color, 1.0);
        let (bx, by) = (x + side * (0.37 + 0.45 * k), y + side * (0.74 - 0.50 * k));
        l.box_fill(bx - g / 2.0, by - g / 2.0, g, g, g / 2.0, color, 1.0);
    }
}

pub(super) fn paint_toggle_switch(
    l: &mut Canvas,
    p: &Palette,
    scale: f32,
    x: f32,
    y: f32,
    on: bool,
    is_hover: bool,
) {
    let e = |v: i32| v as f32 * scale;
    let (w, h) = (e(38), e(20));
    let (track_bg, border) = if on {
        (
            if is_hover {
                p.accent_btn_hover
            } else {
                p.accent_btn
            },
            p.accent_btn,
        )
    } else {
        (if is_hover { p.btn_hover } else { p.track }, p.btn_border)
    };
    l.box_fill(x, y, w, h, h / 2.0, border, 1.0);
    l.box_fill(
        x + 1.0,
        y + 1.0,
        w - 2.0,
        h - 2.0,
        h / 2.0 - 1.0,
        track_bg,
        1.0,
    );
    let knob = e(14);
    let kx = if on { x + w - knob - e(3) } else { x + e(3) };
    let ky = y + (h - knob) / 2.0;
    let knob_col = if on { [255, 255, 255] } else { p.card };
    l.box_fill(kx, ky, knob, knob, knob / 2.0, knob_col, 1.0);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_dropdown_popup(
    l: &mut Canvas,
    p: &Palette,
    dark: bool,
    scale: f32,
    (mx, my, mw, mh): (i32, i32, i32, i32),
    options: &[String],
    selected_idx: usize,
    hovered_idx: Option<usize>,
) {
    let e = |v: i32| v as f32 * scale;
    // Layered drop shadow for clear visual elevation over underlying cards.
    l.box_fill(
        e(mx + 1),
        e(my + 4),
        e(mw),
        e(mh),
        e(12),
        [0, 0, 0],
        if dark { 0.45 } else { 0.18 },
    );
    l.box_fill(
        e(mx),
        e(my + 2),
        e(mw),
        e(mh),
        e(12),
        [0, 0, 0],
        if dark { 0.28 } else { 0.10 },
    );
    let surface = if dark { [48, 56, 66] } else { [255, 255, 255] };
    l.box_fill(e(mx), e(my), e(mw), e(mh), e(12), p.accent, 0.9);
    l.box_fill(
        e(mx) + 1.0,
        e(my) + 1.0,
        e(mw) - 2.0,
        e(mh) - 2.0,
        e(11),
        surface,
        1.0,
    );

    for idx in 0..options.len() {
        let oy = my + 4 + idx as i32 * DROPDOWN_ITEM_H;
        let is_sel = idx == selected_idx;
        let is_hov = hovered_idx == Some(idx);
        if is_hov {
            l.box_fill(
                e(mx + 4),
                e(oy),
                e(mw - 8),
                e(DROPDOWN_ITEM_H),
                e(9),
                p.btn_hover,
                1.0,
            );
        } else if is_sel {
            l.box_fill(
                e(mx + 4),
                e(oy),
                e(mw - 8),
                e(DROPDOWN_ITEM_H),
                e(9),
                p.accent_btn,
                if dark { 0.24 } else { 0.12 },
            );
        }
        if is_sel {
            paint_checkmark_small(l, e(mx + 10), e(oy + 7), e(14), p.accent);
        }
    }

    let f_norm = Font::new(e(13), false);
    let f_bold = Font::new(e(13), true);
    let dc = l.dc;
    unsafe { gdi::GdiFlush() };
    for (idx, opt) in options.iter().enumerate() {
        let oy = my + 4 + idx as i32 * DROPDOWN_ITEM_H;
        let is_sel = idx == selected_idx;
        let col = if is_sel { p.accent } else { p.text };
        text(
            dc,
            if is_sel { &f_bold } else { &f_norm },
            opt,
            col,
            (e(mx + 28), e(oy), e(mw - 36), e(DROPDOWN_ITEM_H)),
            Align::Left,
        );
    }
}
