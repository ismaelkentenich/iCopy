//! Drawing of the Settings tab.
use super::*;

pub(in crate::tray::panel_gdi) fn paint_settings_body(
    l: &mut Canvas,
    s: &SettingsView,
    dark: bool,
    scale: f32,
    hover: Option<Hit>,
) {
    let p = if dark { &DARK } else { &LIGHT };
    let e = |x: i32| x as f32 * scale;
    let (w, h) = (l.width as f32, l.height as f32);
    let canvas_w = (w / scale).round() as i32;
    let canvas_h = (h / scale).round() as i32;
    let (ox, cw) = desktop_bounds(canvas_w);
    let left_x = e(ox + P);
    let usable_w = e(cw - 2 * P);
    let footer_y = canvas_h - FOOTER_HEIGHT;
    let max_sc = settings_max_scroll(s.use_periods, canvas_h);
    let sc = s.scroll.clamp(0, max_sc);
    let sy = |y: i32| e(y - sc);

    l.box_fill(0.0, 0.0, w, h, 0.0, p.bg, 1.0);

    // Card 1: Sync & Automation (4 select dropdown rows).
    let c1_y = sy(SET_SYNC_Y);
    let c1_h = e(SET_ROW_H * 4 + 4);
    l.box_fill(left_x, c1_y, usable_w, c1_h, e(CARD_R), p.card_border, 1.0);
    l.box_fill(
        left_x + 1.0,
        c1_y + 1.0,
        usable_w - 2.0,
        c1_h - 2.0,
        e(CARD_R - 1),
        p.card,
        1.0,
    );
    for (row, sel) in [
        (0, SettingSelect::AutoCheck),
        (1, SettingSelect::Interval),
        (2, SettingSelect::AutoSave),
        (3, SettingSelect::Concurrency),
    ] {
        let (rx, ry, rw, rh) = settings_sync_row_rect(row, canvas_w);
        let is_hover = hover == Some(sel.to_hit());
        let is_open = s.open_dropdown == Some(sel);
        if is_hover || is_open {
            l.box_fill(
                e(rx) + 2.0,
                sy(ry),
                e(rw) - 4.0,
                e(rh),
                e(11),
                p.btn_hover,
                0.55,
            );
        }
        if row > 0 {
            l.box_fill(
                left_x + e(12),
                sy(ry),
                usable_w - e(24),
                scale.round().max(1.0),
                0.0,
                p.line,
                0.8,
            );
        }
        let (bx, by, bw, bh) = sel.box_rect(s.use_periods, canvas_w);
        paint_select_box(
            l,
            p,
            scale,
            (e(bx), sy(by), e(bw), e(bh)),
            is_open,
            is_hover,
        );
    }

    // Card 2: Local backup scope (2 side-by-side selectable Mode Cards: Save all vs Specific periods).
    let c2_y = sy(SET_SCOPE_Y);
    let c2_h = e(settings_scope_card_h(s.use_periods));
    l.box_fill(left_x, c2_y, usable_w, c2_h, e(CARD_R), p.card_border, 1.0);
    l.box_fill(
        left_x + 1.0,
        c2_y + 1.0,
        usable_w - 2.0,
        c2_h - 2.0,
        e(CARD_R - 1),
        p.card,
        1.0,
    );
    for (is_periods, hit) in [(false, Hit::SetScopeAll), (true, Hit::SetScopePeriods)] {
        let (px, py, pw, ph) = settings_scope_pill_rect(is_periods, canvas_w);
        let active = s.use_periods == is_periods;
        let is_hover = hover == Some(hit);
        let border = if active || is_hover {
            p.accent
        } else {
            p.btn_border
        };
        let inset = if active { 1.5 * scale.max(1.0) } else { 1.0 };
        l.box_fill(e(px), sy(py), e(pw), e(ph), e(12), border, 1.0);
        if active {
            l.box_fill(
                e(px) + inset,
                sy(py) + inset,
                e(pw) - 2.0 * inset,
                e(ph) - 2.0 * inset,
                e(11),
                p.card,
                1.0,
            );
            l.box_fill(
                e(px) + inset,
                sy(py) + inset,
                e(pw) - 2.0 * inset,
                e(ph) - 2.0 * inset,
                e(11),
                p.accent_btn,
                if dark { 0.20 } else { 0.08 },
            );
        } else {
            let bg = if is_hover { p.btn_hover } else { p.btn };
            l.box_fill(
                e(px) + inset,
                sy(py) + inset,
                e(pw) - 2.0 * inset,
                e(ph) - 2.0 * inset,
                e(11),
                bg,
                1.0,
            );
        }
        // Radio indicator dot on the left of each mode card.
        let (rcx, rcy, rd) = (e(px + 10), sy(py + 10), e(16));
        l.box_fill(
            rcx,
            rcy,
            rd,
            rd,
            rd / 2.0,
            if active { p.accent_btn } else { p.secondary },
            1.0,
        );
        l.box_fill(
            rcx + e(2),
            rcy + e(2),
            rd - e(4),
            rd - e(4),
            rd / 2.0 - e(2),
            p.card,
            1.0,
        );
        if active {
            l.box_fill(
                rcx + e(4),
                rcy + e(4),
                rd - e(8),
                rd - e(8),
                rd / 2.0 - e(4),
                p.accent_btn,
                1.0,
            );
        }
    }
    let parsed_sel = crate::criteria::parse_periods(&s.periods_input).unwrap_or_default();
    let has_avail = !s.available_periods.is_empty();
    let avail_years = s.available_years();
    if s.use_periods {
        let (ix, iy, iw, ih) = settings_periods_input_rect(canvas_w);
        let border = if s.periods_focused {
            p.accent
        } else {
            p.btn_border
        };
        l.box_fill(e(ix), sy(iy), e(iw), e(ih), e(9), border, 1.0);
        let inset = if s.periods_focused { 2.0 } else { 1.0 };
        l.box_fill(
            e(ix) + inset,
            sy(iy) + inset,
            e(iw) - 2.0 * inset,
            e(ih) - 2.0 * inset,
            e(8),
            p.bg,
            1.0,
        );
        if !has_avail {
            let (cx, cy, cw, ch) = settings_check_now_rect(false, canvas_w);
            let is_hover = hover == Some(Hit::SetCheckNow);
            let bg = if is_hover {
                p.accent_btn_hover
            } else {
                p.accent_btn
            };
            l.box_fill(e(cx), sy(cy), e(cw), e(ch), e(12), p.accent_btn, 1.0);
            l.box_fill(
                e(cx) + 1.0,
                sy(cy) + 1.0,
                e(cw) - 2.0,
                e(ch) - 2.0,
                e(11),
                bg,
                1.0,
            );
            for i in 0..4 {
                let (qx, qy, qw, qh) = settings_period_quick_rect(i, canvas_w);
                let is_hover = hover == Some(Hit::SetPeriodQuick(i));
                let bg = if is_hover { p.btn_hover } else { p.btn };
                l.box_fill(e(qx), sy(qy), e(qw), e(qh), e(12), p.btn_border, 1.0);
                l.box_fill(
                    e(qx) + 1.0,
                    sy(qy) + 1.0,
                    e(qw) - 2.0,
                    e(qh) - 2.0,
                    e(11),
                    bg,
                    1.0,
                );
            }
        } else {
            let (cx, cy, cw, ch) = settings_check_now_rect(true, canvas_w);
            let is_hover = hover == Some(Hit::SetCheckNow);
            let bg = if is_hover { p.btn_hover } else { p.btn };
            l.box_fill(e(cx), sy(cy), e(cw), e(ch), e(12), p.btn_border, 1.0);
            l.box_fill(
                e(cx) + 1.0,
                sy(cy) + 1.0,
                e(cw) - 2.0,
                e(ch) - 2.0,
                e(11),
                bg,
                1.0,
            );
            if let Some(ey) = s.expanded_year {
                let (bx, by, bw, bh) = settings_back_years_rect(canvas_w);
                let is_hover = hover == Some(Hit::SetBackToYears);
                let bg = if is_hover { p.btn_hover } else { p.btn };
                l.box_fill(e(bx), sy(by), e(bw), e(bh), e(12), p.btn_border, 1.0);
                l.box_fill(
                    e(bx) + 1.0,
                    sy(by) + 1.0,
                    e(bw) - 2.0,
                    e(bh) - 2.0,
                    e(11),
                    bg,
                    1.0,
                );
                for (idx, (m, _, _)) in s.available_months_in(ey).into_iter().take(12).enumerate() {
                    let (mx, my, mw, mh) = settings_month_chip_rect(idx, canvas_w);
                    let chosen = parsed_sel.contains(&(ey, m));
                    let is_hover = hover == Some(Hit::SetToggleMonth(ey, m));
                    let (bg, border) = if chosen {
                        (p.accent_btn, p.accent_btn)
                    } else {
                        (if is_hover { p.btn_hover } else { p.btn }, p.btn_border)
                    };
                    l.box_fill(e(mx), sy(my), e(mw), e(mh), e(12), border, 1.0);
                    l.box_fill(
                        e(mx) + 1.0,
                        sy(my) + 1.0,
                        e(mw) - 2.0,
                        e(mh) - 2.0,
                        e(11),
                        bg,
                        1.0,
                    );
                }
            } else {
                for (idx, &(yr, _, _)) in avail_years.iter().enumerate() {
                    let (yx, yy, yw, yh) = settings_year_chip_rect(idx, canvas_w);
                    let avail_m = s.available_months_in(yr);
                    let sel_m = if avail_m.is_empty() {
                        (1..=12)
                            .filter(|m| parsed_sel.contains(&(yr, *m)))
                            .count()
                    } else {
                        avail_m
                            .iter()
                            .filter(|(m, _, _)| parsed_sel.contains(&(yr, *m)))
                            .count()
                    };
                    let all_sel = if avail_m.is_empty() {
                        sel_m == 12
                    } else {
                        sel_m == avail_m.len()
                    };
                    let partial = sel_m > 0 && !all_sel;
                    let is_hover = hover == Some(Hit::SetToggleYear(yr))
                        || hover == Some(Hit::SetExpandYear(yr));
                    let (bg, border) = if all_sel {
                        (p.accent_btn, p.accent_btn)
                    } else if partial {
                        (if is_hover { p.btn_hover } else { p.btn }, p.accent)
                    } else {
                        (if is_hover { p.btn_hover } else { p.btn }, p.btn_border)
                    };
                    l.box_fill(e(yx), sy(yy), e(yw), e(yh), e(12), border, 1.0);
                    l.box_fill(
                        e(yx) + 1.0,
                        sy(yy) + 1.0,
                        e(yw) - 2.0,
                        e(yh) - 2.0,
                        e(11),
                        bg,
                        1.0,
                    );
                    l.box_fill(
                        e(yx + yw - 20),
                        sy(yy + 4),
                        scale.round().max(1.0),
                        e(yh - 8),
                        0.0,
                        if all_sel { p.accent_text } else { p.line },
                        0.6,
                    );
                }
            }
        }
    }

    // Card 3: Filters, Storage & Integrity (5 select dropdown rows).
    let c3_y = sy(settings_storage_card_y(s.use_periods));
    let c3_h = e(SET_ROW_H * 5 + 4);
    l.box_fill(left_x, c3_y, usable_w, c3_h, e(CARD_R), p.card_border, 1.0);
    l.box_fill(
        left_x + 1.0,
        c3_y + 1.0,
        usable_w - 2.0,
        c3_h - 2.0,
        e(CARD_R - 1),
        p.card,
        1.0,
    );
    for (row, sel) in [
        (0, SettingSelect::MediaFilter),
        (1, SettingSelect::MinFreeGb),
        (2, SettingSelect::QuietHours),
        (3, SettingSelect::VerifyDays),
        (4, SettingSelect::FreeAlertGb),
    ] {
        let (rx, ry, rw, rh) = settings_storage_row_rect(row, s.use_periods, canvas_w);
        let is_hover = hover == Some(sel.to_hit());
        let is_open = s.open_dropdown == Some(sel);
        if is_hover || is_open {
            l.box_fill(
                e(rx) + 2.0,
                sy(ry),
                e(rw) - 4.0,
                e(rh),
                e(11),
                p.btn_hover,
                0.55,
            );
        }
        if row > 0 {
            l.box_fill(
                left_x + e(12),
                sy(ry),
                usable_w - e(24),
                scale.round().max(1.0),
                0.0,
                p.line,
                0.8,
            );
        }
        let (bx, by, bw, bh) = sel.box_rect(s.use_periods, canvas_w);
        paint_select_box(
            l,
            p,
            scale,
            (e(bx), sy(by), e(bw), e(bh)),
            is_open,
            is_hover,
        );
    }

    // Card 4: App, Notifications & Language (3 select dropdown rows + 2 toggle switches).
    let c4_y = sy(settings_app_card_y(s.use_periods));
    let c4_h = e(SET_ROW_H * 5 + 4);
    l.box_fill(left_x, c4_y, usable_w, c4_h, e(CARD_R), p.card_border, 1.0);
    l.box_fill(
        left_x + 1.0,
        c4_y + 1.0,
        usable_w - 2.0,
        c4_h - 2.0,
        e(CARD_R - 1),
        p.card,
        1.0,
    );
    for (row, sel) in [
        (0, SettingSelect::NotifyMode),
        (1, SettingSelect::Domain),
        (2, SettingSelect::Language),
    ] {
        let (rx, ry, rw, rh) = settings_app_row_rect(row, s.use_periods, canvas_w);
        let is_hover = hover == Some(sel.to_hit());
        let is_open = s.open_dropdown == Some(sel);
        if is_hover || is_open {
            l.box_fill(
                e(rx) + 2.0,
                sy(ry),
                e(rw) - 4.0,
                e(rh),
                e(11),
                p.btn_hover,
                0.55,
            );
        }
        if row > 0 {
            l.box_fill(
                left_x + e(12),
                sy(ry),
                usable_w - e(24),
                scale.round().max(1.0),
                0.0,
                p.line,
                0.8,
            );
        }
        let (bx, by, bw, bh) = sel.box_rect(s.use_periods, canvas_w);
        paint_select_box(
            l,
            p,
            scale,
            (e(bx), sy(by), e(bw), e(bh)),
            is_open,
            is_hover,
        );
    }
    for (row, hit, on) in [
        (3, Hit::SetAutostart, s.autostart),
        (4, Hit::SetAutoUpdate, s.auto_update),
    ] {
        let (rx, ry, rw, rh) = settings_app_row_rect(row, s.use_periods, canvas_w);
        let is_hover = hover == Some(hit);
        if is_hover {
            l.box_fill(
                e(rx) + 2.0,
                sy(ry),
                e(rw) - 4.0,
                e(rh),
                e(11),
                p.btn_hover,
                0.55,
            );
        }
        l.box_fill(
            left_x + e(12),
            sy(ry),
            usable_w - e(24),
            scale.round().max(1.0),
            0.0,
            p.line,
            0.8,
        );
        paint_toggle_switch(
            l,
            p,
            scale,
            e(rx + rw - 50),
            sy(ry + (rh - 20) / 2),
            on,
            is_hover,
        );
    }

    // Card: second copy.
    {
        let mut pen = Pen::new(l, dark, scale);
        pen.dy = sc;
        let (x, y, w, _) = settings_second_row_rect(0, s.use_periods, canvas_w);
        pen.section(t(T::SegundaTit), x, y - 2, w);
        pen.card((x, y - 2, w, SET_ROW_H * 2 + 4), false);
        let rows = [
            (Hit::SetMirrorFolder, t(T::SegundaCarpeta), s.mirror.as_deref().unwrap_or_else(|| t(T::SegundaCarpetaSub))),
            (Hit::SetRequireSecond, t(T::SegundaExigir), t(T::SegundaExigirSub)),
        ];
        for (i, (hit, title, sub)) in rows.into_iter().enumerate() {
            let (x, y, w, h) = settings_second_row_rect(i as i32, s.use_periods, canvas_w);
            if hover == Some(hit) {
                pen.fill((x + 2, y, w - 4, h), 11, p.btn_hover, 0.55);
            }
            if i > 0 {
                pen.line(x + 12, y, w - 24);
            }
            let tw = w - 14 - if i == 0 { 156 } else { 120 };
            pen.text(13, true, title, p.text, (x + 16, y + 7, tw, 19), Align::Left);
            pen.text(11, false, sub, p.secondary, (x + 16, y + 26, tw, 17), Align::Left);
        }
        let on = s.mirror.is_some();
        let hot = hover == Some(if on { Hit::SetMirrorOff } else { Hit::SetMirrorFolder });
        let (label, look) = if on { (T::SegundaQuitar, Look::Plain) } else { (T::SegundaElegir, Look::Primary) };
        pen.button(settings_second_button_rect(s.use_periods, canvas_w), t(label), look, hot);
        let r = settings_second_row_rect(1, s.use_periods, canvas_w);
        let (tx, ty, ..) = pen.px((r.0 + r.2 - 50, r.1 + (r.3 - 20) / 2, 0, 0));
        let state = if s.require_second_copy { T::AjustesSi } else { T::AjustesNo };
        pen.text(12, false, t(state), p.secondary, (r.0 + r.2 - 134, r.1, 76, r.3), Align::Right);
        paint_toggle_switch(pen.l, p, scale, tx, ty, s.require_second_copy, hover == Some(Hit::SetRequireSecond));
    }

    // Card: hidden photos.
    {
        let mut pen = Pen::new(l, dark, scale);
        pen.dy = sc;
        let (x, y, w, _) = settings_hidden_row_rect(0, s.use_periods, canvas_w);
        pen.section(t(T::OcultasTit), x, y - 2, w);
        pen.card((x, y - 2, w, SET_ROW_H * 2 + 4), false);
        let rows = [
            (Hit::SetBackupHidden, T::OcultasCopiar, T::OcultasCopiarSub, s.backup_hidden),
            (Hit::SetFreeHidden, T::OcultasLiberar, T::OcultasLiberarSub, s.free_hidden),
        ];
        for (i, (hit, title, sub, on)) in rows.into_iter().enumerate() {
            let (x, y, w, h) = settings_hidden_row_rect(i as i32, s.use_periods, canvas_w);
            if hover == Some(hit) {
                pen.fill((x + 2, y, w - 4, h), 11, p.btn_hover, 0.55);
            }
            if i > 0 {
                pen.line(x + 12, y, w - 24);
            }
            pen.text(13, true, t(title), p.text, (x + 16, y + 7, w - 152, 19), Align::Left);
            pen.text(11, false, t(sub), p.secondary, (x + 16, y + 26, w - 152, 17), Align::Left);
            pen.text(12, false, t(if on { T::AjustesSi } else { T::AjustesNo }), p.secondary, (x + w - 134, y, 76, h), Align::Right);
            let (tx, ty, ..) = pen.px((x + w - 50, y + (h - 20) / 2, 0, 0));
            paint_toggle_switch(pen.l, p, scale, tx, ty, on, hover == Some(hit));
        }
    }

    let f_xs = Font::new(e(11), false);
    let f_sm = Font::new(e(12), false);
    let f_norm = Font::new(e(13), false);
    let f_bold = Font::new(e(13), true);
    let f_sec = Font::new(e(14), true);
    let f_mono = Font::family(e(12), false, "Consolas");
    let dc = l.dc;
    unsafe { gdi::GdiFlush() };

    // Section headers above each of the 4 cards.
    text(
        dc,
        &f_sec,
        t(T::AjustesSecSync),
        p.text,
        (left_x + e(2), sy(SET_SYNC_Y - 28), usable_w, e(20)),
        Align::Left,
    );
    text(
        dc,
        &f_sec,
        t(T::AjustesSecAlcance),
        p.text,
        (left_x + e(2), sy(SET_SCOPE_Y - 28), usable_w, e(20)),
        Align::Left,
    );
    text(
        dc,
        &f_sec,
        t(T::AjustesSecAlmacen),
        p.text,
        (
            left_x + e(2),
            sy(settings_storage_card_y(s.use_periods) - 28),
            usable_w,
            e(20),
        ),
        Align::Left,
    );
    text(
        dc,
        &f_sec,
        t(T::AjustesSecApp),
        p.text,
        (
            left_x + e(2),
            sy(settings_app_card_y(s.use_periods) - 28),
            usable_w,
            e(20),
        ),
        Align::Left,
    );

    let interval_str = format!("{} h", s.interval_hours);
    let conc_str = format!("{}", s.concurrency);
    let interval_desc = if s.auto_check {
        t(T::AjustesDescIntervalo)
    } else {
        t(T::AjustesDescIntervaloOff)
    };
    let sync_rows = [
        (
            0,
            SettingSelect::AutoCheck,
            t(T::AjustesAutoCheck),
            t(T::AjustesDescAutoCheck),
            if s.auto_check {
                t(T::AjustesAuto)
            } else {
                t(T::AjustesManual)
            },
            p.text,
            false,
        ),
        (
            1,
            SettingSelect::Interval,
            t(T::AjustesIntervalo),
            interval_desc,
            interval_str.as_str(),
            if s.auto_check { p.text } else { p.secondary },
            !s.auto_check,
        ),
        (
            2,
            SettingSelect::AutoSave,
            t(T::AjustesAutoSave),
            t(T::AjustesDescAutoSave),
            if s.auto_save {
                t(T::AjustesAutoSaveOn)
            } else {
                t(T::AjustesAutoSaveOff)
            },
            p.text,
            false,
        ),
        (
            3,
            SettingSelect::Concurrency,
            t(T::AjustesConcurrencia),
            t(T::AjustesDescConcurrencia),
            conc_str.as_str(),
            p.text,
            false,
        ),
    ];
    for (row, sel, label, desc, val, val_color, dimmed) in sync_rows {
        let (rx, ry, rw, _) = settings_sync_row_rect(row, canvas_w);
        let (bx, by, bw, bh) = sel.box_rect(s.use_periods, canvas_w);
        let lbl_col = if dimmed { p.secondary } else { p.text };
        text(
            dc,
            &f_bold,
            label,
            lbl_col,
            (e(rx + 16), sy(ry + 9), e(rw - 200), e(18)),
            Align::Left,
        );
        text(
            dc,
            &f_xs,
            desc,
            p.secondary,
            (e(rx + 16), sy(ry + 28), e(rw - 200), e(15)),
            Align::Left,
        );
        text(
            dc,
            &f_norm,
            val,
            val_color,
            (e(bx + 10), sy(by), e(bw - 34), e(bh)),
            Align::Left,
        );
    }

    for (is_periods, label, sub) in [
        (false, t(T::AjustesTodo), t(T::AjustesTodoSub)),
        (true, t(T::AjustesPeriodos), t(T::AjustesPeriodosSub)),
    ] {
        let (px, py, pw, _) = settings_scope_pill_rect(is_periods, canvas_w);
        let active = s.use_periods == is_periods;
        let title_col = if active { p.accent } else { p.text };
        text(
            dc,
            &f_bold,
            label,
            title_col,
            (e(px + 32), sy(py + 7), e(pw - 40), e(18)),
            Align::Left,
        );
        text(
            dc,
            &f_xs,
            sub,
            p.secondary,
            (e(px + 32), sy(py + 26), e(pw - 40), e(16)),
            Align::Left,
        );
    }
    if s.use_periods {
        let (ix, iy, iw, ih) = settings_periods_input_rect(canvas_w);
        if s.periods_input.is_empty() && !s.periods_focused {
            text(
                dc,
                &f_sm,
                t(T::AjustesPeriodosPlaceholder),
                p.secondary,
                (e(ix + 8), sy(iy), e(iw - 16), e(ih)),
                Align::Left,
            );
        } else {
            let shown = if s.periods_focused {
                format!("{}|", s.periods_input)
            } else {
                s.periods_input.clone()
            };
            text(
                dc,
                &f_mono,
                &shown,
                p.text,
                (e(ix + 8), sy(iy), e(iw - 16), e(ih)),
                Align::Left,
            );
        }
        let (val_msg, val_col) = if s.periods_input.trim().is_empty() {
            (t(T::AjustesPeriodosPlaceholder).to_string(), p.secondary)
        } else {
            match crate::criteria::parse_periods(&s.periods_input) {
                Ok(set) => (
                    crate::i18n::tf(T::AjustesPeriodosOk, &[("n", &set.len())]),
                    p.green,
                ),
                Err(err) => (err, p.red),
            }
        };
        text(
            dc,
            &f_sm,
            &val_msg,
            val_col,
            (e(ix), sy(iy + 30), e(iw), e(16)),
            Align::Left,
        );
        if !has_avail {
            let (cx, cy, cw, ch) = settings_check_now_rect(false, canvas_w);
            wrapped_text(
                dc,
                &f_sm,
                t(T::AjustesPeriodosSinCheck),
                p.secondary,
                (e(ix), sy(SET_SCOPE_Y + 118), e(iw - cw - 12), e(34)),
            );
            text(
                dc,
                &f_bold,
                t(T::AjustesBotComprobar),
                p.accent_text,
                (e(cx), sy(cy), e(cw), e(ch)),
                Align::Center,
            );
            let quick = [
                T::AjustesRapidoEsteAnio,
                T::AjustesRapidoAnioAnt,
                T::AjustesRapido3Meses,
                T::AjustesRapidoLimpiar,
            ];
            for (i, key) in quick.iter().enumerate() {
                let (qx, qy, qw, qh) = settings_period_quick_rect(i, canvas_w);
                text(
                    dc,
                    &f_sm,
                    t(*key),
                    p.text,
                    (e(qx), sy(qy), e(qw), e(qh)),
                    Align::Center,
                );
            }
        } else {
            let (cx, cy, cw, ch) = settings_check_now_rect(true, canvas_w);
            text(
                dc,
                &f_sm,
                t(T::AjustesBotComprobar),
                p.text,
                (e(cx), sy(cy), e(cw), e(ch)),
                Align::Center,
            );
            if let Some(ey) = s.expanded_year {
                let (bx, by, bw, bh) = settings_back_years_rect(canvas_w);
                text(
                    dc,
                    &f_sm,
                    t(T::AsTodosAnios),
                    p.text,
                    (e(bx), sy(by), e(bw), e(bh)),
                    Align::Center,
                );
                let title = crate::i18n::tf(T::AjustesPeriodosMesesDe, &[("y", &ey)]);
                text(
                    dc,
                    &f_sm,
                    &title,
                    p.secondary,
                    (e(bx + bw + 8), sy(by), e(iw - bw - cw - 16), e(bh)),
                    Align::Left,
                );
                const EN_M: [&str; 12] = [
                    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov",
                    "Dec",
                ];
                const ES_M: [&str; 12] = [
                    "Ene", "Feb", "Mar", "Abr", "May", "Jun", "Jul", "Ago", "Sep", "Oct", "Nov",
                    "Dic",
                ];
                const PT_M: [&str; 12] = [
                    "Jan", "Fev", "Mar", "Abr", "Mai", "Jun", "Jul", "Ago", "Set", "Out", "Nov",
                    "Dez",
                ];
                let names = match crate::i18n::idioma() {
                    crate::i18n::Idioma::Es => &ES_M,
                    crate::i18n::Idioma::Pt => &PT_M,
                    crate::i18n::Idioma::En => &EN_M,
                };
                for (idx, (m, total, _)) in
                    s.available_months_in(ey).into_iter().take(12).enumerate()
                {
                    let (mx, my, mw, mh) = settings_month_chip_rect(idx, canvas_w);
                    let chosen = parsed_sel.contains(&(ey, m));
                    let color = if chosen { p.accent_text } else { p.text };
                    let label = format!("{} ({})", names[(m - 1) as usize], crate::i18n::miles(total));
                    text(
                        dc,
                        &f_sm,
                        &label,
                        color,
                        (e(mx + 2), sy(my), e(mw - 4), e(mh)),
                        Align::Center,
                    );
                }
            } else {
                text(
                    dc,
                    &f_sm,
                    t(T::AjustesPeriodosDisponibles),
                    p.secondary,
                    (e(ix), sy(SET_SCOPE_Y + 116), e(iw - cw - 8), e(20)),
                    Align::Left,
                );
                for (idx, &(yr, total, _)) in avail_years.iter().enumerate() {
                    let (yx, yy, yw, yh) = settings_year_chip_rect(idx, canvas_w);
                    let avail_m = s.available_months_in(yr);
                    let sel_m = if avail_m.is_empty() {
                        (1..=12)
                            .filter(|m| parsed_sel.contains(&(yr, *m)))
                            .count()
                    } else {
                        avail_m
                            .iter()
                            .filter(|(m, _, _)| parsed_sel.contains(&(yr, *m)))
                            .count()
                    };
                    let all_sel = if avail_m.is_empty() {
                        sel_m == 12
                    } else {
                        sel_m == avail_m.len()
                    };
                    let color = if all_sel { p.accent_text } else { p.text };
                    let label = if sel_m > 0 && !all_sel {
                        let count = if avail_m.is_empty() { 12 } else { avail_m.len() };
                        format!("{yr} ({sel_m}/{count})")
                    } else {
                        format!("{yr} ({})", crate::i18n::miles(total))
                    };
                    text(
                        dc,
                        &f_sm,
                        &label,
                        color,
                        (e(yx + 4), sy(yy), e(yw - 24), e(yh)),
                        Align::Center,
                    );
                    text(
                        dc,
                        &f_bold,
                        "›",
                        color,
                        (e(yx + yw - 20), sy(yy), e(20), e(yh)),
                        Align::Center,
                    );
                }
            }
        }
    }

    let media_label = match s.media_filter {
        crate::config::MediaFilter::All => t(T::AjustesMediaTodos),
        crate::config::MediaFilter::PhotosOnly => t(T::AjustesMediaFotos),
        crate::config::MediaFilter::VideosOnly => t(T::AjustesMediaVideos),
        crate::config::MediaFilter::SkipLiveMov => t(T::AjustesMediaSinLive),
    };
    let reserve_str = if s.min_free_gb == 0 {
        t(T::AjustesNo).to_string()
    } else {
        format!("{} GB", s.min_free_gb)
    };
    let quiet_str = s
        .quiet_hours
        .as_deref()
        .filter(|q| !q.is_empty())
        .unwrap_or_else(|| t(T::AjustesNo));
    let verify_str = if s.verify_interval_days == 0 {
        t(T::AjustesNo).to_string()
    } else {
        format!("{} d", s.verify_interval_days)
    };
    let alert_str = if s.free_alert_gb == 0 {
        t(T::AjustesNo).to_string()
    } else {
        format!("> {} GB", s.free_alert_gb)
    };
    let storage_rows = [
        (
            0,
            SettingSelect::MediaFilter,
            t(T::AjustesFiltroMedia),
            t(T::AjustesDescFiltroMedia),
            media_label,
            p.text,
        ),
        (
            1,
            SettingSelect::MinFreeGb,
            t(T::AjustesReservaDisco),
            t(T::AjustesDescReservaDisco),
            reserve_str.as_str(),
            if s.min_free_gb > 0 {
                p.text
            } else {
                p.secondary
            },
        ),
        (
            2,
            SettingSelect::QuietHours,
            t(T::AjustesHorasSilencio),
            t(T::AjustesDescHorasSilencio),
            quiet_str,
            if s.quiet_hours.is_some() {
                p.text
            } else {
                p.secondary
            },
        ),
        (
            3,
            SettingSelect::VerifyDays,
            t(T::AjustesVerifPeriodica),
            t(T::AjustesDescVerifPeriodica),
            verify_str.as_str(),
            if s.verify_interval_days > 0 {
                p.text
            } else {
                p.secondary
            },
        ),
        (
            4,
            SettingSelect::FreeAlertGb,
            t(T::AjustesAlertaLiberar),
            t(T::AjustesDescAlertaLiberar),
            alert_str.as_str(),
            if s.free_alert_gb > 0 {
                p.text
            } else {
                p.secondary
            },
        ),
    ];
    for (row, sel, label, desc, val, val_color) in storage_rows {
        let (rx, ry, rw, _) = settings_storage_row_rect(row, s.use_periods, canvas_w);
        let (bx, by, bw, bh) = sel.box_rect(s.use_periods, canvas_w);
        text(
            dc,
            &f_bold,
            label,
            p.text,
            (e(rx + 16), sy(ry + 9), e(rw - 200), e(18)),
            Align::Left,
        );
        text(
            dc,
            &f_xs,
            desc,
            p.secondary,
            (e(rx + 16), sy(ry + 28), e(rw - 200), e(15)),
            Align::Left,
        );
        text(
            dc,
            &f_norm,
            val,
            val_color,
            (e(bx + 10), sy(by), e(bw - 34), e(bh)),
            Align::Left,
        );
    }

    let notif_label = match s.notify_mode {
        crate::config::NotifyMode::All => t(T::AjustesNotifTodas),
        crate::config::NotifyMode::ErrorsOnly => t(T::AjustesNotifErrores),
        crate::config::NotifyMode::Off => t(T::AjustesNotifNo),
    };
    let domain_label = match s.domain {
        crate::config::Domain::Com => "icloud.com",
        crate::config::Domain::Cn => "icloud.com.cn",
    };
    let lang_label = match s.language.as_deref() {
        Some("en") => "English",
        Some("es") => "Español",
        Some("pt") => "Português",
        _ => t(T::AjustesIdiomaAuto),
    };
    for (row, sel, label, desc, val) in [
        (
            0,
            SettingSelect::NotifyMode,
            t(T::AjustesNotificaciones),
            t(T::AjustesDescNotif),
            notif_label,
        ),
        (
            1,
            SettingSelect::Domain,
            t(T::AjustesServidor),
            t(T::AjustesDescServidor),
            domain_label,
        ),
        (
            2,
            SettingSelect::Language,
            t(T::AjustesIdioma),
            t(T::AjustesDescIdioma),
            lang_label,
        ),
    ] {
        let (rx, ry, rw, _) = settings_app_row_rect(row, s.use_periods, canvas_w);
        let (bx, by, bw, bh) = sel.box_rect(s.use_periods, canvas_w);
        text(
            dc,
            &f_bold,
            label,
            p.text,
            (e(rx + 16), sy(ry + 9), e(rw - 200), e(18)),
            Align::Left,
        );
        text(
            dc,
            &f_xs,
            desc,
            p.secondary,
            (e(rx + 16), sy(ry + 28), e(rw - 200), e(15)),
            Align::Left,
        );
        text(
            dc,
            &f_norm,
            val,
            p.text,
            (e(bx + 10), sy(by), e(bw - 34), e(bh)),
            Align::Left,
        );
    }
    for (row, label, desc, on) in [
        (
            3,
            t(T::AjustesInicioWin),
            t(T::AjustesDescInicioWin),
            s.autostart,
        ),
        (
            4,
            t(T::AjustesActAuto),
            t(T::AjustesDescActAuto),
            s.auto_update,
        ),
    ] {
        let (rx, ry, rw, rh) = settings_app_row_rect(row, s.use_periods, canvas_w);
        text(
            dc,
            &f_bold,
            label,
            p.text,
            (e(rx + 16), sy(ry + 9), e(rw - 164), e(18)),
            Align::Left,
        );
        text(
            dc,
            &f_xs,
            desc,
            p.secondary,
            (e(rx + 16), sy(ry + 28), e(rw - 164), e(15)),
            Align::Left,
        );
        let st_lbl = if on { t(T::AjustesSi) } else { t(T::AjustesNo) };
        let st_col = p.secondary;
        text(
            dc,
            &f_sm,
            st_lbl,
            st_col,
            (e(rx + rw - 146), sy(ry), e(88), e(rh)),
            Align::Right,
        );
    }

    // Scrollbar indicator when Settings overflows vertically.
    if max_sc > 0 {
        let track = (
            ox + cw - P + 2,
            TAB_BAR_H + 8,
            12,
            (footer_y - TAB_BAR_H - 16).max(24),
        );
        let view_h = (footer_y - TAB_BAR_H) as f32;
        let total_h = (settings_content_bottom(s.use_periods) - TAB_BAR_H) as f32;
        paint_scrollbar(
            l,
            p,
            scale,
            track,
            view_h / total_h,
            sc as f32 / max_sc as f32,
            hover == Some(Hit::Scrollbar),
        );
    }

    // Footer last, over the scrolled content (the header is painted after us).
    let mut pen = Pen::new(l, dark, scale);
    pen.footer_bar(true);
    let save = t(if s.saved_flash { T::BotAjustesGuardados } else { T::BotGuardarAjustes });
    pen.button(settings_footer_rect(0, canvas_w, canvas_h), save, Look::Primary, hover == Some(Hit::SettingsSave));
    let r @ (bx, by, bw, bh) = settings_footer_rect(1, canvas_w, canvas_h);
    pen.button(r, t(T::BotRestablecer), Look::Plain, hover == Some(Hit::SettingsReset));
    if s.dirty && !s.saved_flash {
        let x = bx + bw + 16;
        pen.fill((x, by + bh / 2 - 4, 8, 8), 4, p.orange, 1.0);
        pen.text(12, true, t(T::AjustesSinGuardar), p.orange, (x + 15, by, ox + cw - P - x - 15, bh), Align::Left);
    }

    if let Some(sel) = s.open_dropdown {
        let opts = sel.options();
        let sel_idx = sel.selected_index(s);
        let hov_idx = match hover {
            Some(Hit::SetDropdownOption(h_sel, i)) if h_sel == sel => Some(i),
            _ => None,
        };
        paint_dropdown_popup(
            l,
            p,
            dark,
            scale,
            settings_dropdown_menu_rect(sel, s, canvas_w, canvas_h),
            &opts,
            sel_idx,
            hov_idx,
        );
    }
}
