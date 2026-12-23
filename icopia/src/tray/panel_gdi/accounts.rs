//! Accounts tab.
use super::*;

#[derive(Debug, Clone, Default)]
pub struct AccountsView {
    pub active: Option<String>,
    pub accounts: Vec<String>,
    pub base_dest: Option<String>,
    pub sync_all: bool,
    pub save_error: Option<String>,
}

pub fn accounts_open_dest_rect(canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (ox + cw - P - 106, TAB_BAR_H + 19, 92, 30)
}

pub fn accounts_sync_all_rect(canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (ox + P, TAB_BAR_H + 76, cw - 2 * P, 60)
}

pub(super) const MAX_ACCOUNT_ROWS: usize = 6;
pub(super) const ACCOUNT_ROW_H: i32 = 54;

pub(super) const ACCOUNTS_LIST_Y: i32 = TAB_BAR_H + 182;

/// Rectangle `(x, y, w, h)` of an account row in the Accounts tab at 96 dpi.
pub fn account_row_rect(index: usize, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    (
        ox + P,
        ACCOUNTS_LIST_Y + 2 + index as i32 * ACCOUNT_ROW_H,
        cw - 2 * P,
        ACCOUNT_ROW_H,
    )
}

/// Rectangle `(x, y, w, h)` of a footer button in the Accounts tab at 96 dpi.
pub fn accounts_footer_rect(idx: i32, canvas_w: i32, canvas_h: i32) -> (i32, i32, i32, i32) {
    footer_button_rect(idx, 3, canvas_w, canvas_h)
}

pub(super) fn paint_accounts_body(l: &mut Canvas, accounts: &AccountsView, dark: bool, scale: f32, hover: Option<Hit>) {
    let mut pen = Pen::new(l, dark, scale);
    let p = pen.p;
    let (cw, ch) = pen.size();
    let (ox, pane_w) = desktop_bounds(cw);
    let (x, w) = (ox + P, pane_w - 2 * P);
    pen.background();
    let shown = accounts.accounts.len().min(MAX_ACCOUNT_ROWS);
    pen.section(t(T::CuentasSecLista), x, ACCOUNTS_LIST_Y, w);
    pen.card((x, ACCOUNTS_LIST_Y, w, shown.max(1) as i32 * ACCOUNT_ROW_H + 4), false);
    if shown == 0 {
        pen.text(13, false, t(T::CuentasVacio), p.secondary, (x + 18, ACCOUNTS_LIST_Y + 2, w - 36, ACCOUNT_ROW_H), Align::Left);
    }
    for (i, account) in accounts.accounts.iter().take(shown).enumerate() {
        let (rx, ry, rw, rh) = account_row_rect(i, cw);
        let active = accounts.active.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(account));
        let hot = !active && hover == Some(Hit::AccountRow(i));
        if hot {
            pen.fill((rx + 4, ry + 2, rw - 8, rh - 4), 12, p.btn_hover, 1.0);
        } else if i > 0 {
            pen.line(rx + 58, ry, rw - 74);
        }
        let initial: String = account.chars().next().unwrap_or('i').to_uppercase().collect();
        let av = (rx + 14, ry + (rh - 34) / 2, 34, 34);
        pen.fill(av, 17, if active { p.accent_btn } else { p.track }, 1.0);
        pen.text(13, true, &initial, if active { [255, 255, 255] } else { p.text }, av, Align::Center);
        pen.text(13, active, account, p.text, (rx + 58, ry, rw - 176, rh), Align::Left);
        let pill = (rx + rw - 104, ry + (rh - 26) / 2, 90, 26);
        if active {
            pen.fill(pill, 13, p.green, if dark { 0.14 } else { 0.10 });
            pen.text(12, true, t(T::CuentasActiva), p.green, pill, Align::Center);
        } else {
            pen.button(pill, t(T::CuentasUsar), Look::Accent, hot);
        }
    }

    let y = accounts_open_dest_rect(cw).1 - 15;
    pen.card((x, y, w, 60), false);
    pen.badge((x + 14, y + 13), 34, "\u{E8B7}", p.accent);
    pen.text(12, false, t(T::CuentasDestino), p.secondary, (x + 60, y + 11, w - 180, 18), Align::Left);
    let dest = accounts.base_dest.as_deref().unwrap_or_else(|| t(T::CuentasSinDestino));
    pen.text(13, true, dest, p.text, (x + 60, y + 29, w - 180, 20), Align::Left);
    pen.button(accounts_open_dest_rect(cw), t(T::CopiaAbrir), Look::Accent, hover == Some(Hit::AccountsOpenDest));

    let r @ (x, y, w, _) = accounts_sync_all_rect(cw);
    let hot = hover == Some(Hit::AccountsSyncAll);
    pen.card(r, hot);
    pen.badge((x + 14, y + 13), 34, "\u{E895}", p.accent);
    pen.text(13, true, t(T::CuentasSyncTodas), p.text, (x + 60, y + 11, w - 130, 19), Align::Left);
    pen.text(12, false, t(T::CuentasSyncTodasDesc), p.secondary, (x + 60, y + 31, w - 130, 17), Align::Left);
    let (tx, ty, ..) = pen.px((x + w - 56, y + 20, 0, 0));
    paint_toggle_switch(pen.l, p, scale, tx, ty, accounts.sync_all, hot);

    pen.footer_bar(false);
    let (mid, label, look) = if accounts.active.is_some() {
        (Hit::LogoutActive, T::BotCerrarSesion, Look::Danger)
    } else {
        (Hit::SignInActive, T::BotIniciarSesion, Look::Plain)
    };
    for (i, (hit, label, look)) in [
        (Hit::AddAccount, T::BotAnadirCuenta, Look::Primary),
        (mid, label, look),
        (Hit::ChangeDest, T::BotCambiarDestino, Look::Plain),
    ]
    .into_iter()
    .enumerate()
    {
        pen.button(accounts_footer_rect(i as i32, cw, ch), t(label), look, hover == Some(hit));
    }
}

/// Clickable element of the Accounts body.
pub(super) fn accounts_hit(x: f64, y: f64, accounts_count: usize, has_active: bool, canvas_w: i32, canvas_h: i32) -> Option<Hit> {
    if in_rect(x, y, accounts_open_dest_rect(canvas_w)) {
        return Some(Hit::AccountsOpenDest);
    }
    if in_rect(x, y, accounts_sync_all_rect(canvas_w)) {
        return Some(Hit::AccountsSyncAll);
    }
    if in_rect(x, y, accounts_footer_rect(0, canvas_w, canvas_h)) {
        return Some(Hit::AddAccount);
    }
    if in_rect(x, y, accounts_footer_rect(1, canvas_w, canvas_h)) {
        return Some(if has_active {
            Hit::LogoutActive
        } else {
            Hit::SignInActive
        });
    }
    if in_rect(x, y, accounts_footer_rect(2, canvas_w, canvas_h)) {
        return Some(Hit::ChangeDest);
    }
    for i in 0..accounts_count.min(MAX_ACCOUNT_ROWS) {
        if in_rect(x, y, account_row_rect(i, canvas_w)) {
            return Some(Hit::AccountRow(i));
        }
    }
    None
}
