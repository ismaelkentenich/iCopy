//! Help tab.
use super::*;

pub(super) const HELP_ROW_H: i32 = 68;
pub const HELP_TABS: [(Tab, T); 4] = [
    (Tab::Accounts, T::AyudaPaso1),
    (Tab::Backup, T::AyudaPaso2),
    (Tab::Settings, T::AyudaPaso3),
    (Tab::FreeSpace, T::AyudaPaso4),
];

pub fn help_step_row_rect(index: usize, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (
        ox + P,
        TAB_BAR_H + 36 + index as i32 * HELP_ROW_H,
        cw - 2 * P,
        HELP_ROW_H,
    )
}

/// Rectangle `(x, y, w, h)` of the footer button in the Help tab at 96 dpi.
pub fn help_footer_rect(canvas_w: i32, canvas_h: i32) -> (i32, i32, i32, i32) {
    footer_button_rect(0, 1, canvas_w, canvas_h)
}

pub(super) fn paint_help_body(l: &mut Canvas, dark: bool, scale: f32, hover: Option<Hit>) {
    let mut pen = Pen::new(l, dark, scale);
    let p = pen.p;
    let (cw, ch) = pen.size();
    let (ox, pane_w) = desktop_bounds(cw);
    let (x, w) = (ox + P, pane_w - 2 * P);
    pen.background();
    let (_, first_y, ..) = help_step_row_rect(0, cw);
    pen.section(t(T::AyudaComoTitulo), x, first_y - 2, w);
    pen.card((x, first_y - 2, w, HELP_TABS.len() as i32 * HELP_ROW_H + 4), false);
    for (i, &(tab, action)) in HELP_TABS.iter().enumerate() {
        let (rx, ry, rw, rh) = help_step_row_rect(i, cw);
        let hot = hover == Some(Hit::HelpJumpTab(tab));
        if hot {
            pen.fill((rx + 4, ry + 2, rw - 8, rh - 4), 12, p.btn_hover, 1.0);
        } else if i > 0 {
            pen.line(rx + 62, ry, rw - 78);
        }
        let glyph = match tab {
            Tab::Accounts => "\u{E77B}",
            Tab::Backup => "\u{E753}",
            Tab::Settings => "\u{E713}",
            _ => "\u{E74D}",
        };
        pen.badge((rx + 14, ry + (rh - 34) / 2), 34, glyph, p.accent);
        // Centered in the row, whether the explanation takes one line or two.
        let ty = ry + if pen.width(12, false, t(action)) <= rw - 110 { 14 } else { 7 };
        pen.text(13, true, tab.label(), p.text, (rx + 62, ty, rw - 110, 19), Align::Left);
        pen.wrapped(12, t(action), p.secondary, (rx + 62, ty + 20, rw - 110, 34));
        pen.icon(10, CHEVRON, if hot { p.accent } else { p.secondary }, (rx + rw - 30, ry, 14, rh));
    }
    let y = first_y + HELP_TABS.len() as i32 * HELP_ROW_H + 16;
    pen.icon(13, "\u{E946}", p.accent, (x + 2, y, 16, 18));
    pen.wrapped(12, t(T::AyudaAdp), p.secondary, (x + 26, y, w - 30, 34));

    pen.footer_bar(false);
    pen.button(help_footer_rect(cw, ch), t(T::BotCarpeta), Look::Primary, hover == Some(Hit::HelpOpenFolder));
}

/// Clickable element of the Help body.
pub(super) fn help_hit(x: f64, y: f64, canvas_w: i32, canvas_h: i32) -> Option<Hit> {
    if in_rect(x, y, help_footer_rect(canvas_w, canvas_h)) {
        return Some(Hit::HelpOpenFolder);
    }
    for (idx, (target_tab, _)) in HELP_TABS.iter().enumerate() {
        if in_rect(x, y, help_step_row_rect(idx, canvas_w)) {
            return Some(Hit::HelpJumpTab(*target_tab));
        }
    }
    None
}
