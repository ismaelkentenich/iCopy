//! Activity tab: logs and metrics.
use super::*;
use crate::logger;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LogSource {
    #[default]
    Metrics,
    Summary,
    App,
    Bridge,
}

#[derive(Debug, Clone, Default)]
pub struct LogsView {
    pub source: LogSource,
    pub path: Option<String>,
    pub lines: Vec<String>,
    /// Scroll offset in lines from the bottom (0 = pinned to latest).
    pub scroll: usize,
    /// Brief "Copied!" feedback flag after clicking Copy or pressing Ctrl+C.
    pub copied: bool,
    /// Brief "Exported!" feedback flag after exporting diagnostic `.zip`.
    pub exported: bool,
    /// Only warnings and errors.
    pub only_problems: bool,
    /// Being read for the first time.
    pub loading: bool,
}

impl LogsView {
    pub fn is_log(&self) -> bool {
        matches!(self.source, LogSource::App | LogSource::Bridge)
    }
}

pub(super) const LOGS_CARD_TOP: i32 = TAB_BAR_H + 76;
pub(super) const LOGS_LINE_H: i32 = 17;

/// Number of log lines that fit vertically in the Logs card at 96 dpi.
pub fn logs_visible_lines(canvas_h: i32) -> usize {
    let card_h = (canvas_h - FOOTER_HEIGHT - 12 - LOGS_CARD_TOP).max(40);
    ((card_h - 20) / LOGS_LINE_H).max(1) as usize
}

/// Rectangle `(x, y, w, h)` of a log source pill (`App` / `iCloud`) at 96 dpi.
pub fn logs_source_rect(source: LogSource, canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, cw) = desktop_bounds(canvas_w);
    let (pill_w, gap) = (((cw - 2 * P - 110) / 4).min(92), 2);
    let start_x = ox + P + 3;
    let i = match source {
        LogSource::Metrics => 0,
        LogSource::Summary => 3,
        LogSource::App => 1,
        LogSource::Bridge => 2,
    };
    (start_x + i * (pill_w + gap), TAB_BAR_H + 7, pill_w, 28)
}

/// Rectangle `(x, y, w, h)` of a footer button in the Logs tab (5 buttons) at 96 dpi.
pub fn logs_footer_rect(idx: i32, canvas_w: i32, canvas_h: i32) -> (i32, i32, i32, i32) {
    footer_button_rect(idx, 5, canvas_w, canvas_h)
}

/// What the selected source of the Activity tab shows.
pub(super) fn logs_purpose(source: LogSource) -> T {
    match source {
        LogSource::Metrics => T::MetricsDescription,
        LogSource::Summary => T::SummaryDescription,
        LogSource::App => T::LogsSubApp,
        LogSource::Bridge => T::LogsSubPuente,
    }
}

pub(super) fn log_line_color(line: &str, p: &Palette) -> Rgb {
    use logger::Level::*;
    match logger::level(line) {
        Some(Error) => p.red,
        Some(Warning) => p.orange,
        Some(Ok) => p.secondary,
        None if line.starts_with(logger::DAY_MARK) => p.secondary,
        _ => p.text,
    }
}

/// "Only problems": for the logs, not for metrics or the summary.
pub(super) fn logs_problems_rect(canvas_w: i32) -> (i32, i32, i32, i32) {
    let (ox, w) = desktop_bounds(canvas_w);
    (ox + w - P - 130, LOGS_CARD_TOP - 32, 130, 26)
}

pub(super) fn paint_logs_body(l: &mut Canvas, logs: &LogsView, dark: bool, scale: f32, hover: Option<Hit>) {
    let mut pen = Pen::new(l, dark, scale);
    let p = pen.p;
    let (cw, ch) = pen.size();
    let (ox, pane_w) = desktop_bounds(cw);
    let (x, w) = (ox + P, pane_w - 2 * P);
    pen.background();

    // Segmented source selector.
    let (rx, ry, ..) = logs_source_rect(LogSource::Metrics, cw);
    let (lx, _, lw, lh) = logs_source_rect(LogSource::Summary, cw);
    pen.frame((rx - 3, ry - 3, lx + lw - rx + 6, lh + 6), (lh + 6) / 2, p.card_border, p.card);
    for (src, label) in [
        (LogSource::Metrics, T::MetricsLabel),
        (LogSource::App, T::LogsFuenteApp),
        (LogSource::Bridge, T::LogsFuentePuente),
        (LogSource::Summary, T::SummaryLabel),
    ] {
        let r = logs_source_rect(src, cw);
        let active = logs.source == src;
        if active {
            pen.fill(r, r.3 / 2, p.accent_btn, 1.0);
        } else if hover == Some(Hit::LogsSource(src)) {
            pen.fill(r, r.3 / 2, p.btn_hover, 1.0);
        }
        pen.text(12, active, t(label), if active { p.accent_text } else { p.text }, r, Align::Center);
    }
    let total = logs.lines.len();
    let count = crate::i18n::tf(T::LogsLineas, &[("n", &total)]);
    pen.text(12, false, &count, p.secondary, (x + w - 100, ry, 100, lh), Align::Right);
    let path = match logs.source {
        LogSource::Metrics | LogSource::Summary => "",
        _ => logs.path.as_deref().unwrap_or_else(|| t(T::LogsSinArchivo)),
    };
    pen.text(12, false, path, p.secondary, (x + 2, LOGS_CARD_TOP - 27, w - if logs.is_log() { 144 } else { 4 }, 18), Align::Left);
    if logs.is_log() {
        let look = if logs.only_problems { Look::Primary } else { Look::Plain };
        pen.button(logs_problems_rect(cw), t(T::LogsSoloProblemas), look, hover == Some(Hit::LogsOnlyProblems));
    }

    // Lines.
    let card_h = (ch - FOOTER_HEIGHT - 12 - LOGS_CARD_TOP).max(40);
    pen.card((x, LOGS_CARD_TOP, w, card_h), false);
    let visible = logs_visible_lines(ch);
    let max_scroll = total.saturating_sub(visible);
    let scroll = logs.scroll.min(max_scroll);
    if total > visible {
        let track = (ox + pane_w - P - 14, LOGS_CARD_TOP + 8, 12, (card_h - 16).max(24));
        let pos = 1.0 - scroll as f32 / max_scroll as f32;
        paint_scrollbar(pen.l, p, scale, track, visible as f32 / total as f32, pos, hover == Some(Hit::Scrollbar));
    }
    if total == 0 {
        let label = if logs.loading {
            T::ActividadCargando
        } else if logs.is_log() && logs.only_problems {
            T::LogsSinProblemas
        } else {
            T::LogsVacio
        };
        pen.text(13, false, t(label), p.secondary, (x + 16, LOGS_CARD_TOP + 12, w - 32, 24), Align::Left);
    }
    let end = total - scroll;
    let mono = Font::family(12.0 * scale, false, "Consolas");
    for (row, line) in logs.lines[end.saturating_sub(visible)..end].iter().enumerate() {
        let r = pen.px((x + 14, LOGS_CARD_TOP + 10 + row as i32 * LOGS_LINE_H, w - 34, LOGS_LINE_H));
        // Far more than fits: measuring an endless line (a server's answer) is what takes time.
        let line = line.char_indices().nth(400).map_or(line.as_str(), |(i, _)| &line[..i]);
        text(pen.l.dc, &mono, line, log_line_color(line, p), r, Align::Left);
    }

    pen.footer_bar(false);
    let empty = logs.lines.is_empty();
    let done = |flag: bool| if flag { Look::Accent } else { Look::Plain };
    for (i, (hit, label, look)) in [
        (Hit::LogsRefresh, T::BotActualizar, Look::Primary),
        (Hit::LogsCopy, if logs.copied { T::BotLogsCopiados } else { T::BotCopiarLogs }, if empty { Look::Muted } else { done(logs.copied) }),
        (Hit::LogsExportZip, if logs.exported { T::BotDiagExportado } else { T::BotExportarDiag }, done(logs.exported)),
        (Hit::LogsOpenFolder, T::AsAbrirCarpetas, Look::Plain),
        (Hit::LogsClear, T::BotLimpiarLogs, if empty { Look::Muted } else { Look::Danger }),
    ]
    .into_iter()
    .enumerate()
    {
        pen.button(logs_footer_rect(i as i32, cw, ch), t(label), look, hover == Some(hit));
    }
}

/// Clickable element of the Activity body.
pub(super) fn logs_hit(x: f64, y: f64, logs: &LogsView, canvas_w: i32, canvas_h: i32) -> Option<Hit> {
    if logs.is_log() && in_rect(x, y, logs_problems_rect(canvas_w)) {
        return Some(Hit::LogsOnlyProblems);
    }
    if in_rect(x, y, logs_source_rect(LogSource::Metrics, canvas_w)) { return Some(Hit::LogsSource(LogSource::Metrics)); }
    if in_rect(x, y, logs_source_rect(LogSource::Summary, canvas_w)) {
        return Some(Hit::LogsSource(LogSource::Summary));
    }
    if in_rect(x, y, logs_source_rect(LogSource::App, canvas_w)) {
        return Some(Hit::LogsSource(LogSource::App));
    }
    if in_rect(x, y, logs_source_rect(LogSource::Bridge, canvas_w)) {
        return Some(Hit::LogsSource(LogSource::Bridge));
    }
    if in_rect(x, y, logs_footer_rect(0, canvas_w, canvas_h)) {
        return Some(Hit::LogsRefresh);
    }
    if in_rect(x, y, logs_footer_rect(1, canvas_w, canvas_h)) {
        return Some(Hit::LogsCopy);
    }
    if in_rect(x, y, logs_footer_rect(2, canvas_w, canvas_h)) {
        return Some(Hit::LogsExportZip);
    }
    if in_rect(x, y, logs_footer_rect(3, canvas_w, canvas_h)) {
        return Some(Hit::LogsOpenFolder);
    }
    if in_rect(x, y, logs_footer_rect(4, canvas_w, canvas_h)) {
        return Some(Hit::LogsClear);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_problems_is_offered_for_logs_and_overlaps_nothing() {
        for (w, h) in [(760, 604), (1000, 720), (1600, 900)] {
            let r = logs_problems_rect(w);
            let (x, y) = ((r.0 + r.2 / 2) as f64, (r.1 + r.3 / 2) as f64);
            let hit = |source| logs_hit(x, y, &LogsView { source, ..Default::default() }, w, h);
            assert_eq!(hit(LogSource::App), Some(Hit::LogsOnlyProblems));
            assert_eq!(hit(LogSource::Bridge), Some(Hit::LogsOnlyProblems));
            assert_eq!((hit(LogSource::Metrics), hit(LogSource::Summary)), (None, None));
            let pill = logs_source_rect(LogSource::Summary, w);
            assert!(r.1 >= pill.1 + pill.3 + 3 && r.1 + r.3 <= LOGS_CARD_TOP);
        }
    }
}
