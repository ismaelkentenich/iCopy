//! Home tab: state of the backup, figures, folders, and the library by year.
use super::*;

/// Second copy of the active account, as shown on Home and in Settings.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SecondView {
    /// `None` = not configured.
    pub folder: Option<String>,
    pub connected: bool,
    pub files: u64,
    pub total: u64,
    pub no_space: bool,
    pub same_drive: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tone {
    Good,
    Warn,
    Plain,
}

impl SecondView {
    pub(super) fn status(&self) -> (String, Tone) {
        use crate::i18n::{miles, tf};
        if self.folder.is_none() {
            (t(T::SegundaNo).into(), Tone::Warn)
        } else if !self.connected {
            (t(T::SegundaFuera).into(), Tone::Warn)
        } else if self.no_space {
            (t(T::SegundaLlena).into(), Tone::Warn)
        } else if self.files < self.total {
            (tf(T::SegundaParcial, &[("n", &miles(self.files)), ("t", &miles(self.total))]), Tone::Plain)
        } else if self.same_drive {
            (t(T::SegundaMismoDisco).into(), Tone::Warn)
        } else {
            (tf(T::SegundaOk, &[("n", &miles(self.files))]), Tone::Good)
        }
    }
}

/// Footer button rectangle inside the desktop main pane (to the right of the sidebar).
pub fn desktop_button_rect_in(
    b: Button,
    footer: Footer,
    canvas_w: i32,
    canvas_h: i32,
) -> (i32, i32, i32, i32) {
    let buttons = footer.buttons();
    let i = buttons.iter().position(|&x| x == b).unwrap_or(0) as i32;
    footer_button_rect(i, buttons.len() as i32, canvas_w, canvas_h.max(footer.height))
}

/// Desktop Backup footer button under `(x, y)` at 96 dpi.
pub fn desktop_button_at_in(
    x: f64,
    y: f64,
    footer: Footer,
    canvas_w: i32,
    canvas_h: i32,
) -> Option<Button> {
    footer.buttons().into_iter().find(|&b| {
        let (bx, by, bw, bh) = desktop_button_rect_in(b, footer, canvas_w, canvas_h);
        x >= bx as f64 && x < (bx + bw) as f64 && y >= by as f64 && y < (by + bh) as f64
    })
}

/// Main status card of the Backup tab.
pub fn backup_status_rect(canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (ox + P, TAB_BAR_H + 4, (cw - 2 * P - 12) * 63 / 100, 160)
}

/// Library gauge, to the right of the status card.
pub(super) fn backup_gauge_rect(canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let (x, y, w, h) = backup_status_rect(canvas_w);
    let gx = x + w + 12;
    (gx, y, ox + cw - P - gx, h)
}

/// Photos-by-year chart: only when the window is tall enough and no release card is shown.
pub(super) fn backup_chart_rect(footer: Footer, canvas_w: i32, canvas_h: i32) -> Option<(i32, i32, i32, i32)> {
    let (ox, cw) = desktop_bounds(canvas_w);
    let y = TAB_BAR_H + 344;
    let h = (canvas_h - FOOTER_HEIGHT - 2 - y).min(260);
    (footer.height <= HEIGHT && h >= 150).then_some((ox + P, y, cw - 2 * P, h))
}

/// Index of the clickable "ready to free up" figure.
pub const KPI_FREE: i32 = 3;

/// One of the four figures under the status card.
pub fn backup_kpi_rect(idx: i32, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let (usable, gap) = (cw - 2 * P, 12);
    let w = (usable - 3 * gap) / 4;
    let x = ox + P + idx * (w + gap);
    let final_w = if idx == KPI_FREE { usable - 3 * (w + gap) } else { w };
    (x, TAB_BAR_H + 176, final_w, 88)
}

pub fn backup_release_card_rect(
    footer: Footer,
    canvas_w: i32,
    _canvas_h: i32,
) -> Option<(i32, i32, i32, i32)> {
    if footer.height <= HEIGHT {
        return None;
    }
    let (ox, cw) = desktop_bounds(canvas_w);
    Some((ox + P, TAB_BAR_H + 344, cw - 2 * P, RELEASE_HEIGHT))
}

pub fn backup_dest_card_rect(
    _footer: Footer,
    canvas_w: i32,
    _canvas_h: i32,
) -> Option<(i32, i32, i32, i32)> {
    let (x, _, w, _) = backup_status_rect(canvas_w);
    Some((x, TAB_BAR_H + 276, w, 56))
}

/// Second-copy card, next to the folder and aligned with the library gauge.
pub fn backup_second_card_rect(canvas_w: i32) -> (i32, i32, i32, i32) {
    let (x, _, w, _) = backup_gauge_rect(canvas_w);
    (x, TAB_BAR_H + 276, w, 56)
}

/// Backup tab: status and library gauge, four figures, destination, and the release in progress
/// (or, if there is none and it fits, the photos-by-year chart).
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_dashboard(
    l: &mut Canvas,
    v: &View,
    dark: bool,
    scale: f32,
    hover: Option<Hit>,
    pulse: f32,
    accounts: &AccountsView,
    free: &FreeSpaceView,
    settings: &SettingsView,
) {
    use crate::i18n::{miles, tf};
    let mut pen = Pen::new(l, dark, scale);
    let p = pen.p;
    let (cw, ch) = pen.size();
    let disp = footer(v);
    pen.background();

    // Status. While working: percentage and bar of the round. At rest: how many files are safe.
    let r @ (x, y, w, h) = backup_status_rect(cw);
    pen.hero(r, match v.indicator {
        Indicator::Live | Indicator::UpToDate => Hero::Good,
        Indicator::Waiting | Indicator::Paused => Hero::Paused,
        Indicator::SignIn | Indicator::Attention => Hero::Attention,
        Indicator::Error => Hero::Error,
    });
    let (ix, iw) = (x + 22, w - 44);
    pen.text_fit([20, 16], &v.title, WHITE, (ix, y + 16, iw, 28), Align::Left);
    let size = if pen.width(13, false, &v.line) <= iw { 13 } else { 12 };
    pen.text(size, false, &v.line, HERO_SOFT, (ix, y + 45, iw, 20), Align::Left);
    let working = v.fraction != Some(v.library);
    let figure = match v.fraction {
        Some(f) if working => format!("{}%", (f * 100.0).floor() as u32),
        Some(_) if v.verified > 0 => miles(v.verified),
        _ => String::new(),
    };
    let fw = pen.width(34, true, &figure) + 12;
    pen.text(34, true, &figure, WHITE, (ix, y + 72, fw, 42), Align::Left);
    if working {
        pen.hero_bar((ix, y + 120, iw, 8), v.fraction, pulse);
        pen.text(12, false, &v.now, HERO_SOFT, (ix, y + h - 27, iw, 18), Align::Left);
    } else {
        if v.verified > 0 {
            pen.text(13, false, t(T::DashProtegidos), HERO_SOFT, (ix + fw, y + 87, iw - fw, 20), Align::Left);
        }
        pen.text(13, false, &v.now, HERO_SOFT, (ix, y + h - 34, iw, 20), Align::Left);
    }

    // Library: how much of it is already on this PC.
    let r @ (x, y, w, h) = backup_gauge_rect(cw);
    pen.card(r, false);
    pen.text(13, true, t(T::DashBiblioteca), p.text, (x + 16, y + 11, w - 32, 20), Align::Left);
    let radius = 58;
    let (gx, gy, gr, _) = pen.px((x + w / 2, y + 98, radius, 0));
    pen.l.gauge((gx, gy), gr, 15.0 * scale, v.library as f32, p.track, p.accent);
    let pct = format!("{}%", (v.library * 100.0).floor() as u32);
    pen.text(22, true, &pct, p.text, (x + w / 2 - 44, y + 71, 88, 28), Align::Center);
    let detail = v.total_line.split_once(": ").map_or(v.total_line.as_str(), |(_, d)| d);
    let (files, size) = detail.split_once(" · ").unwrap_or((detail, ""));
    pen.text(12, false, files, p.text, (x + 8, y + h - 45, w - 16, 17), Align::Center);
    pen.text(12, false, size, p.secondary, (x + 8, y + h - 28, w - 16, 17), Align::Center);

    // Figures. The speed may carry a note in parentheses ("41.8 MB/s (last round)"): shown smaller.
    let (speed, note) = match v.speed.split_once(" (") {
        Some((a, b)) => (a, b.trim_end_matches(')')),
        None => (v.speed.as_str(), ""),
    };
    let free_value = crate::tray::panel::bytes_dec(free.all_bytes);
    let free_note = tf(T::LibItems, &[("n", &miles(free.all_items))]);
    let errors_color = if v.errors == "0" { p.text } else { p.red };
    for (i, (label, value, note, c)) in [
        (v.speed_label, speed, note, p.text),
        (t(T::DashKpiListado), v.listing.as_str(), "", p.text),
        (t(T::FilaErrores), v.errors.as_str(), "", errors_color),
        (t(T::DashKpiLiberar), free_value.as_str(), free_note.as_str(), if free.all_bytes > 0 { p.accent } else { p.secondary }),
    ]
    .into_iter()
    .enumerate()
    {
        let r @ (x, y, w, _) = backup_kpi_rect(i as i32, cw);
        let clickable = i as i32 == KPI_FREE;
        let hot = clickable && hover == Some(Hit::BackupFreeKpi);
        pen.card(r, hot);
        pen.text(12, false, label, p.secondary, (x + 16, y + 12, w - if clickable { 48 } else { 24 }, 18), Align::Left);
        pen.text_fit([20, 14], value, c, (x + 16, y + 33, w - 24, 27), Align::Left);
        pen.text(11, false, note, p.secondary, (x + 16, y + 62, w - 24, 16), Align::Left);
        if clickable {
            let b = (x + w - 34, y + 9, 24, 24);
            pen.fill(b, 12, p.accent_btn, if hot { 1.0 } else if dark { 0.35 } else { 0.10 });
            pen.icon(9, CHEVRON, if hot { WHITE } else { p.accent }, b);
        }
    }

    if let Some(r @ (x, y, w, h)) = backup_dest_card_rect(disp, cw, ch) {
        pen.card(r, hover == Some(Hit::BackupDestChip));
        pen.badge((x + 14, y + 11), 34, "\u{E8B7}", p.accent);
        let dest = accounts.base_dest.as_deref().unwrap_or_else(|| t(T::CuentasSinDestino));
        pen.text(12, false, t(T::CopiaCarpeta), p.secondary, (x + 60, y + 9, w - 170, 18), Align::Left);
        pen.text(13, true, dest, p.text, (x + 60, y + 27, w - 170, 20), Align::Left);
        pen.text(12, true, t(T::CopiaAbrir), p.accent, (x + w - 106, y, 90, h), Align::Right);
    }
    {
        let r @ (x, y, w, h) = backup_second_card_rect(cw);
        pen.card(r, hover == Some(Hit::BackupSecondCard));
        let (status, tone) = free.second.as_ref().map_or_else(|| (t(T::SegundaCargando).to_string(), Tone::Plain), SecondView::status);
        let c = match tone {
            Tone::Good => p.green,
            Tone::Warn => p.orange,
            Tone::Plain => p.text,
        };
        pen.badge((x + 14, y + 11), 34, "\u{E8C8}", if tone == Tone::Warn { p.orange } else { p.accent });
        pen.text(12, false, t(T::SegundaTit), p.secondary, (x + 60, y + 9, w - 86, 18), Align::Left);
        // On a narrow window only the state fits, without the count.
        let short = status.split(':').next().unwrap_or_default();
        let shown = if pen.width(13, true, &status) <= w - 84 { &status } else { short };
        pen.text(13, true, shown, c, (x + 60, y + 27, w - 84, 20), Align::Left);
        pen.icon(9, CHEVRON, p.secondary, (x + w - 22, y, 14, h));
    }
    if let (Some(lv), Some(r)) = (&v.release, backup_release_card_rect(disp, cw, ch)) {
        paint_release_card(&mut pen, r, lv, pulse, hover == Some(Hit::BackupReleaseCard), 0);
    }
    if let Some(r) = backup_chart_rect(disp, cw, ch) {
        paint_year_chart(&mut pen, r, settings);
    }

    pen.footer_bar(false);
    for b in disp.buttons() {
        let (label, look) = match b {
            Button::Pause => (v.primary.text(), Look::Primary),
            Button::Release => (t(T::BotLiberar), Look::Plain),
            Button::Folder => (t(T::BotCarpeta), Look::Plain),
        };
        pen.button(desktop_button_rect_in(b, disp, cw, ch), label, look, hover == Some(Hit::BackupButton(b)));
    }
}

/// Everything the year chart depends on: area, theme, scale, language (its title), and data.
pub(super) type ChartKey = (Area, bool, u32, &'static str, Vec<(i32, u64, u64)>);

thread_local! {
    /// Last year chart painted: it stays the same while the rest of the tab is animated.
    static CHART: std::cell::RefCell<Option<(ChartKey, Vec<u8>)>> = const { std::cell::RefCell::new(None) };
}

/// Items per capture year: solid = saved on this PC, striped = only in iCloud.
pub(super) fn paint_year_chart(pen: &mut Pen, r: Area, settings: &SettingsView) {
    let mut years = settings.available_years();
    years.retain(|&(_, total, _)| total > 0);
    years.sort_unstable();
    let (x, y, w, h) = pen.px(r);
    let area = (x.floor() as i32, y.floor() as i32, (x + w).ceil() as i32, (y + h).ceil() as i32);
    let key = (r, pen.dark, pen.s.to_bits(), t(T::DashChartTit), years);
    CHART.with_borrow_mut(|chart| match chart {
        Some((k, saved)) if *k == key => pen.l.copy_area(area, saved, false),
        _ => {
            draw_year_chart(pen, r, &key.4);
            let mut saved = Vec::new();
            pen.l.copy_area(area, &mut saved, true);
            *chart = Some((key, saved));
        }
    });
}

pub(super) fn draw_year_chart(pen: &mut Pen, r: Area, years: &[(i32, u64, u64)]) {
    let Some(max) = years.iter().map(|y| y.1).max() else { return };
    let p = pen.p;
    let (x, y, w, h) = r;
    pen.card(r, false);
    pen.text(13, true, t(T::DashChartTit), p.text, (x + 18, y + 12, w / 2, 20), Align::Left);
    let mut lx = x + w - 18;
    for (key, solid) in [(T::DashChartFaltan, false), (T::DashChartSalvos, true)] {
        let tw = pen.width(11, false, t(key)) + 2;
        lx -= tw;
        pen.text(11, false, t(key), p.secondary, (lx, y + 13, tw, 18), Align::Left);
        lx -= 17;
        let mark = (lx, y + 17, 11, 11);
        if solid {
            pen.fill(mark, 6, p.accent_btn, 1.0);
        } else {
            let area = pen.px(mark);
            pen.l.hatch(area, 6.0 * pen.s, p.gray, pen.s * 0.8);
        }
        lx -= 16;
    }
    let (top, base) = (y + 58, y + h - 32);
    let slot = (w - 36) / years.len() as i32;
    let bw = (slot - 12).clamp(14, 56);
    for (i, &(year, total, pending)) in years.iter().enumerate() {
        let sx = x + 18 + i as i32 * slot;
        let height = |n: u64| ((base - top) as f64 * n as f64 / max as f64).round() as i32;
        let full = height(total).max(8);
        let bx = sx + (slot - bw) / 2;
        let radius = (bw / 2).min(14);
        let saved = total.saturating_sub(pending);
        let sh = match saved {
            0 => 0,
            _ if pending == 0 => full,
            _ => height(saved).clamp(6, full),
        };
        if pending > 0 {
            // Only what the solid part leaves visible, plus its rounded corners.
            let part = (bx, base - full, bw, if sh > 0 { (full - sh + radius * 2).min(full) } else { full });
            pen.fill(part, radius, p.track, 0.6);
            let area = pen.px(part);
            pen.l.hatch(area, radius as f32 * pen.s, p.gray, pen.s);
        }
        if sh > 0 {
            pen.fill((bx, base - sh, bw, sh), radius, p.accent_btn, 1.0);
        }
        pen.text(11, true, &crate::i18n::miles(total), p.text, (sx, base - full - 18, slot, 16), Align::Center);
        pen.text(11, false, &year.to_string(), p.secondary, (sx, base + 7, slot, 16), Align::Center);
    }
}

/// Clickable element of the Home body.
pub(super) fn home_hit(x: f64, y: f64, footer: Footer, canvas_w: i32, canvas_h: i32) -> Option<Hit> {
    if let Some(b) = desktop_button_at_in(x, y, footer, canvas_w, canvas_h) {
        return Some(Hit::BackupButton(b));
    }
    if in_rect(x, y, backup_kpi_rect(KPI_FREE, canvas_w)) {
        return Some(Hit::BackupFreeKpi);
    }
    if let Some(rc) = backup_release_card_rect(footer, canvas_w, canvas_h) {
        if in_rect(x, y, rc) {
            return Some(Hit::BackupReleaseCard);
        }
    }
    if let Some(dc) = backup_dest_card_rect(footer, canvas_w, canvas_h) {
        if in_rect(x, y, dc) {
            return Some(Hit::BackupDestChip);
        }
    }
    if in_rect(x, y, backup_second_card_rect(canvas_w)) {
        return Some(Hit::BackupSecondCard);
    }
    None
}
