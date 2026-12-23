//! Free up space tab: what can be freed, recent deletions, and tools.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FreePreset {
    AllDownloaded,
    VideosOnly,
    DownloadedPeriods,
    Keep6Months,
    Keep1Year,
    CustomPeriods,
    TargetGb { gb: u64, largest_first: bool },
}

pub const FREE_QUICK_GBS: [u64; 3] = [5, 15, 50];
pub const MAX_FREE_HISTORY: usize = 5;

#[derive(Debug, Clone, Default)]
pub struct FreeSpaceView {
    /// `None` = not read yet.
    pub second: Option<SecondView>,
    pub active_account: Option<String>,
    pub all_items: u64,
    pub all_bytes: u64,
    pub photos_count: u64,
    pub photos_bytes: u64,
    pub videos_count: u64,
    pub videos_bytes: u64,
    pub protected_items: u64,
    pub protected_bytes: u64,
    pub periods_spec: Option<String>,
    pub periods_items: u64,
    pub periods_bytes: u64,
    pub keep_6m_items: u64,
    pub keep_6m_bytes: u64,
    pub keep_1y_items: u64,
    pub keep_1y_bytes: u64,
    pub quick_largest_first: bool,
    pub has_deleted_csv: bool,
    pub recent_deletions: Vec<crate::registry::DeleteSession>,
    /// Index of session waiting for second click to confirm restore.
    pub confirm_restore: Option<usize>,
    /// Inline local verification progress `(done, total)` when active.
    pub verifying: Option<(usize, usize)>,
    /// Live or recent release status shown directly on the Free up tab.
    pub active_release: Option<crate::tray::panel::ReleaseView>,
    pub release_can_pause: bool,
    pub release_paused: bool,
    /// True when the quick-goal sort order dropdown (`Largest` / `Oldest`) is open.
    pub order_dropdown_open: bool,
    /// Vertical scroll offset in 96-dpi pixels for the Free up body.
    pub scroll: i32,
}

impl FreeSpaceView {
    pub fn presets(&self) -> Vec<FreePreset> {
        let mut v = vec![FreePreset::AllDownloaded, FreePreset::VideosOnly];
        if self.periods_spec.is_some() {
            v.push(FreePreset::DownloadedPeriods);
        }
        v.push(FreePreset::Keep6Months);
        v.push(FreePreset::Keep1Year);
        v.push(FreePreset::CustomPeriods);
        v
    }
}

pub(super) const FREE_BASE_Y: i32 = TAB_BAR_H + 38;
pub(super) const FREE_ACTIVE_H: i32 = RELEASE_HEIGHT;

pub(super) const FREE_SUM_H: i32 = 140;
pub(super) const FREE_GOAL_H: i32 = 62;

pub(super) const FREE_ROW_H: i32 = 58;

pub(super) fn free_active_offset(has_active_release: bool) -> i32 {
    if has_active_release {
        FREE_ACTIVE_H + 12
    } else {
        0
    }
}

pub(super) fn free_goal_y(has_active_release: bool) -> i32 {
    FREE_BASE_Y + free_active_offset(has_active_release) + FREE_SUM_H + 46
}

pub(super) fn free_list_y(has_active_release: bool) -> i32 {
    free_goal_y(has_active_release) + FREE_GOAL_H + 10
}

pub(super) fn free_hist_card_y(has_active_release: bool, presets_len: usize) -> i32 {
    free_list_y(has_active_release) + presets_len as i32 * FREE_ROW_H + 4 + 46
}

/// Occasional tools of the Free up tab: action, icon, title, and explanation.
pub(super) const FREE_TOOLS: [(Hit, &str, T, T); 4] = [
    (Hit::FreeRecover, "\u{E777}", T::HerrRecuperar, T::HerrRecuperarSub),
    (Hit::FreeVerifyFolder, "\u{E8B7}", T::LibTabVerificarOtra, T::LibHerrCarpetaSub),
    (Hit::FreeResetAndVerify, "\u{E72C}", T::FreeBtnResetVerify, T::LibHerrResetSub),
    (Hit::FreeViewDeleted, "\u{E8A5}", T::LibTabBorrados, T::LibHerrBorradosSub),
];

pub(super) fn free_tools_y(has_active_release: bool, presets_len: usize, hist_count: usize) -> i32 {
    let hist = hist_count.min(MAX_FREE_HISTORY) as i32;
    let y = free_hist_card_y(has_active_release, presets_len);
    if hist > 0 {
        y + 44 + hist * 38 + 46
    } else {
        y
    }
}

pub(super) fn free_tool_rect(has_active: bool, presets_len: usize, hist_count: usize, idx: usize, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let y = free_tools_y(has_active, presets_len, hist_count) + 2 + idx as i32 * FREE_ROW_H;
    (ox + P, y, cw - 2 * P, FREE_ROW_H)
}

pub fn free_content_bottom_with(
    has_active_release: bool,
    presets_len: usize,
    hist_count: usize,
) -> i32 {
    free_tools_y(has_active_release, presets_len, hist_count) + FREE_TOOLS.len() as i32 * FREE_ROW_H + 18 + 34 + 16
}

pub fn free_content_bottom(presets_len: usize, hist_count: usize) -> i32 {
    free_content_bottom_with(false, presets_len, hist_count)
}

pub fn free_max_scroll_for(fr: &FreeSpaceView, canvas_h: i32) -> i32 {
    let view_bottom = canvas_h - FOOTER_HEIGHT;
    let bottom = free_content_bottom_with(
        fr.active_release.is_some(),
        fr.presets().len(),
        fr.recent_deletions.len(),
    );
    (bottom - view_bottom).max(0)
}

pub fn free_max_scroll(presets_len: usize, hist_count: usize, canvas_h: i32) -> i32 {
    let view_bottom = canvas_h - FOOTER_HEIGHT;
    (free_content_bottom(presets_len, hist_count) - view_bottom).max(0)
}

pub fn free_active_open_rect(canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (ox + cw - P - 142, FREE_BASE_Y + 7, 128, 28)
}

pub fn free_active_pause_rect(canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (ox + cw - P - 236, FREE_BASE_Y + 7, 86, 28)
}

pub fn free_quick_goal_rect(has_active: bool, idx: usize, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let gy = free_goal_y(has_active);
    let x0 = ox + cw - P - 316;
    (x0 + idx as i32 * 66, gy + 16, 60, 30)
}

pub fn free_quick_order_rect(has_active: bool, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let gy = free_goal_y(has_active);
    (ox + cw - P - 114, gy + 16, 100, 30)
}

/// Screen-space `(x, y, w, h)` of an open dropdown popup in the Free up tab (`Largest` / `Oldest`).
pub fn free_order_menu_rect(
    fr: &FreeSpaceView,
    canvas_w: i32,
    canvas_h: i32,
) -> (i32, i32, i32, i32) {
    let (bx, by, bw, bh) = free_quick_order_rect(fr.active_release.is_some(), canvas_w);
    let sc = fr.scroll.clamp(0, free_max_scroll_for(fr, canvas_h));
    let by_s = by - sc;
    let menu_w = bw.max(124);
    let menu_h = 2 * DROPDOWN_ITEM_H + 8;
    let menu_x = bx + bw - menu_w;
    let footer_y = canvas_h - FOOTER_HEIGHT;
    let menu_y = if by_s + bh + 4 + menu_h <= footer_y - 4 {
        (by_s + bh + 4).max(TAB_BAR_H + 4)
    } else {
        (by_s - menu_h - 4).max(TAB_BAR_H + 4)
    };
    (menu_x, menu_y, menu_w, menu_h)
}

pub fn free_order_option_rect(
    idx: usize,
    fr: &FreeSpaceView,
    canvas_w: i32,
    canvas_h: i32,
) -> (i32, i32, i32, i32) {
    let (mx, my, mw, _) = free_order_menu_rect(fr, canvas_w, canvas_h);
    (
        mx + 4,
        my + 4 + idx as i32 * DROPDOWN_ITEM_H,
        mw - 8,
        DROPDOWN_ITEM_H,
    )
}

pub fn free_row_rect_with(has_active: bool, idx: usize, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (
        ox + P,
        free_list_y(has_active) + 2 + idx as i32 * FREE_ROW_H,
        cw - 2 * P,
        FREE_ROW_H,
    )
}

pub fn free_row_rect(idx: usize, canvas_w: i32) -> (i32, i32, i32, i32) {
    free_row_rect_with(false, idx, canvas_w)
}

pub fn free_icloud_btn_rect(
    has_active: bool,
    presets_len: usize,
    canvas_w: i32,
) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let card_y = free_hist_card_y(has_active, presets_len);
    (ox + cw - P - 142, card_y + 8, 128, 28)
}

pub fn free_restore_btn_rect_with(
    has_active: bool,
    presets_len: usize,
    idx: usize,
    canvas_w: i32,
) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let card_y = free_hist_card_y(has_active, presets_len);
    let row_y = card_y + 44 + idx as i32 * 38;
    (ox + cw - P - 110, row_y + 5, 96, 28)
}

pub fn free_restore_btn_rect(
    presets_len: usize,
    idx: usize,
    canvas_w: i32,
) -> (i32, i32, i32, i32) {
    free_restore_btn_rect_with(false, presets_len, idx, canvas_w)
}

pub fn free_footer_rect(idx: i32, canvas_w: i32, canvas_h: i32) -> (i32, i32, i32, i32) {
    footer_button_rect(idx, 2, canvas_w, canvas_h)
}

pub(super) fn paint_free_body(l: &mut Canvas, fr: &FreeSpaceView, dark: bool, scale: f32, hover: Option<Hit>, pulse: f32) {
    use crate::i18n::{miles, tf};
    use crate::tray::panel::bytes_dec;
    let mut pen = Pen::new(l, dark, scale);
    let p = pen.p;
    let (cw, ch) = pen.size();
    let (ox, pane_w) = desktop_bounds(cw);
    let (x, w) = (ox + P, pane_w - 2 * P);
    let active = fr.active_release.is_some();
    let presets = fr.presets();
    let hist = fr.recent_deletions.len().min(MAX_FREE_HISTORY);
    let max_scroll = free_max_scroll_for(fr, ch);
    let scroll = fr.scroll.clamp(0, max_scroll);
    pen.background();
    pen.dy = scroll;

    // The three steps: nothing is deleted on the first click.
    let mut sx = x;
    for (i, key) in [T::LibPaso1, T::LibPaso2, T::LibPaso3].into_iter().enumerate() {
        let y = TAB_BAR_H + 4;
        if i > 0 {
            pen.icon(8, CHEVRON, p.gray, (sx, y, 12, 20));
            sx += 22;
        }
        pen.fill((sx, y, 20, 20), 10, p.accent, if dark { 0.16 } else { 0.12 });
        pen.text(11, true, &(i + 1).to_string(), p.accent, (sx, y, 20, 20), Align::Center);
        let tw = pen.width(12, false, t(key)) + 4;
        pen.text(12, false, t(key), p.text, (sx + 27, y, tw, 20), Align::Left);
        sx += 27 + tw + 10;
    }

    if let Some(lv) = &fr.active_release {
        let reserve = if fr.release_can_pause { 232 } else { 142 };
        paint_release_card(&mut pen, (x, FREE_BASE_Y, w, FREE_ACTIVE_H), lv, pulse, false, reserve);
        pen.button(free_active_open_rect(cw), t(T::LibTabVerProgreso), Look::Primary, hover == Some(Hit::FreeActiveOpen));
        if fr.release_can_pause {
            let label = t(if fr.release_paused { T::AsReanudar } else { T::AsPausar });
            pen.button(free_active_pause_rect(cw), label, Look::Plain, hover == Some(Hit::FreeActivePause));
        }
    }

    // How much can be freed now.
    let y = FREE_BASE_Y + free_active_offset(active);
    pen.hero((x, y, w, FREE_SUM_H), if fr.all_items > 0 || fr.verifying.is_some() { Hero::Good } else { Hero::Paused });
    let (ix, iw) = (x + 22, w - 44);
    pen.text(13, false, t(T::LibTabListo), HERO_SOFT, (ix, y + 16, iw, 18), Align::Left);
    if let Some((done, total)) = fr.verifying {
        let f = if total > 0 { done as f64 / total as f64 } else { 0.0 };
        let line = tf(T::LibTabVerifInline, &[("p", &(f * 100.0).round()), ("d", &miles(done as u64)), ("t", &miles(total as u64))]);
        pen.text_fit([18, 14], &line, WHITE, (ix, y + 42, iw, 28), Align::Left);
        pen.hero_bar((ix, y + 88, iw, 8), Some(f), pulse);
    } else {
        if fr.all_items > 0 {
            let size = bytes_dec(fr.all_bytes);
            let sw = pen.width(34, true, &size) + 14;
            pen.text(34, true, &size, WHITE, (ix, y + 34, sw, 44), Align::Left);
            let verified = tf(T::LibVerificadosPill, &[("n", &miles(fr.all_items))]);
            pen.icon(12, "\u{E73E}", WHITE, (ix + sw, y + 50, 16, 18));
            pen.text(13, false, &verified, HERO_SOFT, (ix + sw + 22, y + 49, iw - sw - 22, 20), Align::Left);
        } else {
            pen.wrapped(14, t(T::LibTabNada), WHITE, (ix, y + 40, iw, 40));
        }
        if fr.all_items > 0 || fr.protected_items > 0 {
            // Stacked bar: photos, videos, and what stays protected.
            const PHOTOS: Rgb = [255, 255, 255];
            const VIDEOS: Rgb = [128, 226, 172];
            const REST: Rgb = [86, 146, 116];
            let total = (fr.photos_bytes + fr.videos_bytes + fr.protected_bytes).max(1) as f64;
            let bar_y = y + 88;
            pen.fill((ix, bar_y, iw, 8), 4, REST, 1.0);
            let part = |b: u64| if b == 0 { 0 } else { ((iw as f64 * b as f64 / total).round() as i32).max(8) };
            let (pw, vw) = (part(fr.photos_bytes), part(fr.videos_bytes));
            if vw > 0 {
                pen.fill((ix, bar_y, (pw + vw).min(iw), 8), 4, VIDEOS, 1.0);
            }
            if pw > 0 {
                pen.fill((ix, bar_y, pw.min(iw), 8), 4, PHOTOS, 1.0);
            }
            let col = iw / 3;
            let group = |label: &str, n: u64, b: u64| format!("{label}: {} ({})", miles(n), bytes_dec(b));
            let mut legend = vec![
                (PHOTOS, group(t(T::AsFiltroFotos), fr.photos_count, fr.photos_bytes)),
                (VIDEOS, group(t(T::AsFiltroVideos), fr.videos_count, fr.videos_bytes)),
            ];
            if fr.protected_items > 0 {
                legend.push((REST, tf(T::LibTabProtegidos, &[("n", &miles(fr.protected_items)), ("b", &bytes_dec(fr.protected_bytes))])));
            }
            for (i, (c, label)) in legend.iter().enumerate() {
                let lx = ix + i as i32 * col;
                pen.fill((lx, y + 113, 8, 8), 4, *c, 1.0);
                pen.text(12, false, label, HERO_SOFT, (lx + 14, y + 108, col - 16, 18), Align::Left);
            }
        }
    }

    // Quick goal.
    let y = free_goal_y(active);
    pen.section(t(T::LibSecModos), x, y, w);
    pen.card((x, y, w, FREE_GOAL_H), false);
    let tw = w - 18 - 328;
    pen.text(13, true, t(T::LibMetaTit), p.text, (x + 18, y + 13, tw, 19), Align::Left);
    pen.text(12, false, t(T::LibMetaSub), p.secondary, (x + 18, y + 33, tw, 17), Align::Left);
    for (i, &gb) in FREE_QUICK_GBS.iter().enumerate() {
        let on = fr.all_bytes > 0;
        let look = if on { Look::Plain } else { Look::Muted };
        pen.button(free_quick_goal_rect(active, i, cw), &format!("+{gb} GB"), look, on && hover == Some(Hit::FreeQuickGoal(gb)));
    }
    let r @ (bx, by, bw, bh) = free_quick_order_rect(active, cw);
    let area = pen.px(r);
    paint_select_box(pen.l, p, scale, area, fr.order_dropdown_open, hover == Some(Hit::FreeQuickOrder));
    let order = t(if fr.quick_largest_first { T::LibTabMetaMayor } else { T::LibTabMetaAntiguo });
    pen.text(12, false, order, p.text, (bx + 10, by, bw - 32, bh), Align::Left);

    // Presets.
    pen.card((x, free_list_y(active), w, presets.len() as i32 * FREE_ROW_H + 4), false);
    for (i, &preset) in presets.iter().enumerate() {
        let (glyph, title, sub, figures) = match preset {
            FreePreset::AllDownloaded => ("\u{E73E}", T::LibTabOptDescargado, t(T::LibTabOptDescargadoSub).to_string(), Some((fr.all_items, fr.all_bytes))),
            FreePreset::VideosOnly => ("\u{E714}", T::LibTabOptVideos, t(T::LibTabOptVideosSub).to_string(), Some((fr.videos_count, fr.videos_bytes))),
            FreePreset::DownloadedPeriods => (
                "\u{E787}",
                T::LibTabOptPeriodos,
                tf(T::LibTabOptPeriodosSub, &[("p", &fr.periods_spec.as_deref().unwrap_or(""))]),
                Some((fr.periods_items, fr.periods_bytes)),
            ),
            FreePreset::Keep6Months => ("\u{E823}", T::LibTabOpt6Meses, t(T::LibTabOpt6MesesSub).to_string(), Some((fr.keep_6m_items, fr.keep_6m_bytes))),
            FreePreset::Keep1Year => ("\u{E81C}", T::LibTabOpt1Anio, t(T::LibTabOpt1AnioSub).to_string(), Some((fr.keep_1y_items, fr.keep_1y_bytes))),
            FreePreset::CustomPeriods | FreePreset::TargetGb { .. } => ("\u{E71C}", T::LibTabOptPersonal, t(T::LibTabOptPersonalSub).to_string(), None),
        };
        let enabled = figures.is_none_or(|(n, _)| n > 0);
        let r @ (rx, ry, rw, rh) = free_row_rect_with(active, i, cw);
        paint_action_row(&mut pen, r, glyph, t(title), &sub, i == 0, enabled, hover == Some(Hit::FreePresetRow(preset)), 100);
        let fx = rx + rw - 40 - 96;
        match figures {
            Some((n, b)) if n > 0 => {
                pen.text(14, true, &bytes_dec(b), p.text, (fx, ry + 10, 96, 19), Align::Right);
                pen.text(11, false, &tf(T::LibItems, &[("n", &miles(n))]), p.secondary, (fx, ry + 30, 96, 17), Align::Right);
            }
            Some(_) => pen.text(12, false, t(T::LibTabSinElegibles), p.secondary, (fx, ry, 96, rh), Align::Right),
            None => {}
        }
    }

    // Recent deletions, restorable for 30 days.
    if hist > 0 {
        let y = free_hist_card_y(active, presets.len());
        pen.section(t(T::LibSecHistorial), x, y, w);
        pen.card((x, y, w, 44 + hist as i32 * 38), false);
        pen.text(13, true, t(T::LibTabHistorial), p.text, (x + 18, y + 11, w - 170, 22), Align::Left);
        pen.button(free_icloud_btn_rect(active, presets.len(), cw), t(T::LibTabAbrirIcloud), Look::Accent, hover == Some(Hit::FreeOpenIcloud));
        let today = chrono::Utc::now().date_naive();
        for (i, sess) in fr.recent_deletions.iter().take(hist).enumerate() {
            let r @ (_, by, _, bh) = free_restore_btn_rect_with(active, presets.len(), i, cw);
            pen.line(x + 18, by - 5, w - 36);
            let date = sess.deleted_at.get(..10).unwrap_or(&sess.deleted_at);
            let left = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok().map(|d| (30 - (today - d).num_days()).clamp(0, 30));
            let mut line = format!("{date}  ·  {}  ·  {}", bytes_dec(sess.bytes), tf(T::LibItems, &[("n", &miles(sess.items))]));
            if let Some(d) = left {
                line.push_str("  ·  ");
                line.push_str(&tf(T::LibTabDiasRestantes, &[("d", &d)]));
            }
            let urgent = left.is_some_and(|d| d <= 7);
            pen.text(12, false, &line, if urgent { p.orange } else { p.secondary }, (x + 18, by, w - 140, bh), Align::Left);
            let confirm = fr.confirm_restore == Some(i);
            let label = t(if confirm { T::LibTabRestaurarConf } else { T::LibTabRestaurar });
            pen.button(r, label, if confirm { Look::Warn } else { Look::Plain }, hover == Some(Hit::FreeRestore(i)));
        }
    }

    // Occasional tools, each with its explanation.
    let y = free_tools_y(active, presets.len(), hist);
    pen.section(t(T::LibSecHerramientas), x, y, w);
    pen.card((x, y, w, FREE_TOOLS.len() as i32 * FREE_ROW_H + 4), false);
    for (i, (hit, glyph, title, sub)) in FREE_TOOLS.into_iter().enumerate() {
        let enabled = hit != Hit::FreeViewDeleted || fr.has_deleted_csv;
        let r = free_tool_rect(active, presets.len(), hist, i, cw);
        paint_action_row(&mut pen, r, glyph, t(title), t(sub), i == 0, enabled, hover == Some(hit), 0);
    }

    let y = y + FREE_TOOLS.len() as i32 * FREE_ROW_H + 18;
    pen.icon(13, "\u{E72E}", p.green, (x + 2, y, 16, 18));
    pen.wrapped(12, t(T::LibTabSeguridad), p.secondary, (x + 26, y, w - 30, 34));

    if max_scroll > 0 {
        let view_h = ch - FOOTER_HEIGHT - TAB_BAR_H;
        let total = free_content_bottom_with(active, presets.len(), hist) - TAB_BAR_H;
        let track = (ox + pane_w - P + 2, TAB_BAR_H + 8, 12, (view_h - 16).max(24));
        paint_scrollbar(pen.l, p, scale, track, view_h as f32 / total as f32, scroll as f32 / max_scroll as f32, hover == Some(Hit::Scrollbar));
    }

    pen.footer_bar(true);
    pen.button(free_footer_rect(0, cw, ch), t(T::LibTabAbrirAsistente), Look::Primary, hover == Some(Hit::FreeOpenWizard));
    pen.button(free_footer_rect(1, cw, ch), t(T::LibTabVerificar), Look::Plain, hover == Some(Hit::FreeVerifyAll));

    if fr.order_dropdown_open {
        let opts = [t(T::LibTabMetaMayor).to_string(), t(T::LibTabMetaAntiguo).to_string()];
        let hovered = match hover {
            Some(Hit::FreeOrderOption(i)) => Some(i),
            _ => None,
        };
        paint_dropdown_popup(pen.l, p, dark, scale, free_order_menu_rect(fr, cw, ch), &opts, usize::from(!fr.quick_largest_first), hovered);
    }
}

/// With the order menu open: its options; anything else closes it.
pub(super) fn free_menu_hit(x: f64, y: f64, free: &FreeSpaceView, canvas_w: i32, canvas_h: i32) -> Option<Hit> {
    for idx in 0..2 {
        if in_rect(x, y, free_order_option_rect(idx, free, canvas_w, canvas_h)) {
            return Some(Hit::FreeOrderOption(idx));
        }
    }
    if in_rect(x, y, free_order_menu_rect(free, canvas_w, canvas_h)) {
        return None;
    }
    let max_sc = free_max_scroll_for(free, canvas_h);
    let fy = y + free.scroll.clamp(0, max_sc) as f64;
    if y >= TAB_BAR_H as f64
        && y < (canvas_h - FOOTER_HEIGHT) as f64
        && in_rect(
            x,
            fy,
            free_quick_order_rect(free.active_release.is_some(), canvas_w),
        )
    {
        return Some(Hit::FreeQuickOrder);
    }
    Some(Hit::DismissDropdown)
}

/// Clickable element of the Free up space body.
pub(super) fn free_hit(x: f64, y: f64, free: &FreeSpaceView, canvas_w: i32, canvas_h: i32) -> Option<Hit> {
    if in_rect(x, y, free_footer_rect(0, canvas_w, canvas_h)) {
        return Some(Hit::FreeOpenWizard);
    }
    if in_rect(x, y, free_footer_rect(1, canvas_w, canvas_h)) {
        return Some(Hit::FreeVerifyAll);
    }
    if y < TAB_BAR_H as f64 || y >= (canvas_h - FOOTER_HEIGHT) as f64 {
        return None;
    }
    let has_act = free.active_release.is_some();
    let presets = free.presets();
    let max_sc = free_max_scroll_for(free, canvas_h);
    let fy = y + free.scroll.clamp(0, max_sc) as f64;
    if has_act {
        if in_rect(x, fy, free_active_open_rect(canvas_w)) {
            return Some(Hit::FreeActiveOpen);
        }
        if free.release_can_pause && in_rect(x, fy, free_active_pause_rect(canvas_w)) {
            return Some(Hit::FreeActivePause);
        }
    }
    if free.all_bytes > 0 {
        for (i, &gb) in FREE_QUICK_GBS.iter().enumerate() {
            if in_rect(x, fy, free_quick_goal_rect(has_act, i, canvas_w)) {
                return Some(Hit::FreeQuickGoal(gb));
            }
        }
    }
    if in_rect(x, fy, free_quick_order_rect(has_act, canvas_w)) {
        return Some(Hit::FreeQuickOrder);
    }
    for (idx, preset) in presets.iter().enumerate() {
        if in_rect(x, fy, free_row_rect_with(has_act, idx, canvas_w)) {
            return Some(Hit::FreePresetRow(*preset));
        }
    }
    let hist_count = free.recent_deletions.len().min(MAX_FREE_HISTORY);
    if hist_count > 0
        && in_rect(
            x,
            fy,
            free_icloud_btn_rect(has_act, presets.len(), canvas_w),
        )
    {
        return Some(Hit::FreeOpenIcloud);
    }
    for idx in 0..hist_count {
        if in_rect(
            x,
            fy,
            free_restore_btn_rect_with(has_act, presets.len(), idx, canvas_w),
        ) {
            return Some(Hit::FreeRestore(idx));
        }
    }
    for (i, (hit, ..)) in FREE_TOOLS.into_iter().enumerate() {
        if in_rect(x, fy, free_tool_rect(has_act, presets.len(), hist_count, i, canvas_w)) {
            return Some(hit);
        }
    }
    None
}
