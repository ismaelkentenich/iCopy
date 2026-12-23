//! Photos tab: everything saved on this PC, by month, with search and filters.
use super::{desktop_bounds, in_rect, paint_scrollbar, Align, Area, Canvas, Hit, Look, Pen, P, TAB_BAR_H, WHITE};
use crate::i18n::{self, miles, t, tf, T};
use crate::layout;
use crate::registry::{GalleryItem, GalleryQuery};
use crate::tray::thumbs::{Thumb, Thumbs};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PhotoFilter {
    #[default]
    All,
    Favorites,
    Videos,
    /// Hidden album of the iPhone: never mixed with the rest.
    Hidden,
}

#[derive(Debug, Clone, Default)]
pub struct PhotosView {
    /// Backup folder of the active account.
    pub root: PathBuf,
    /// Newest first.
    pub items: Arc<Vec<GalleryItem>>,
    pub search: String,
    pub focused: bool,
    pub filter: PhotoFilter,
    /// Only the photos about to be freed from iCloud (ids).
    pub review: Option<Arc<Vec<String>>>,
    /// There are hidden photos, so their filter is offered.
    pub has_hidden: bool,
    pub loading: bool,
    pub scroll: i32,
    pub thumbs: Thumbs,
}

const FILTERS: [(PhotoFilter, T); 4] = [
    (PhotoFilter::All, T::FotosTodas),
    (PhotoFilter::Favorites, T::FotosFavoritas),
    (PhotoFilter::Videos, T::AsFiltroVideos),
    (PhotoFilter::Hidden, T::FotosOcultas),
];
const HIDDEN_ICON: &str = "\u{ED1A}";
const BAR_H: i32 = 50;
const BANNER_H: i32 = 46;
const MONTH_H: i32 = 38;
const GAP: i32 = 6;
const CELL: i32 = 132;

struct Section {
    start: usize,
    end: usize,
    /// Top of its title, from the start of the content.
    y: i32,
}

struct Layout {
    x: i32,
    top: i32,
    cols: usize,
    cell: i32,
    sections: Vec<Section>,
    height: i32,
    view_h: i32,
}

impl PhotosView {
    /// What to ask the registry for.
    pub fn query(&self) -> GalleryQuery {
        let mut q = parse_search(&self.search);
        q.favorites = self.filter == PhotoFilter::Favorites;
        q.videos = self.filter == PhotoFilter::Videos;
        q.hidden = self.filter == PhotoFilter::Hidden;
        q.ids = self.review.as_ref().map(|ids| ids.to_vec());
        q
    }

    fn filters(&self) -> &'static [(PhotoFilter, T)] {
        &FILTERS[..if self.has_hidden { 4 } else { 3 }]
    }

    /// Forgets that hidden photos were being shown (the tab or the window was closed). `true` = they were.
    pub fn leave_hidden(&mut self) -> bool {
        let was = self.filter == PhotoFilter::Hidden;
        if was {
            self.filter = PhotoFilter::All;
            self.items = Arc::default();
            self.scroll = 0;
        }
        was
    }

    pub fn path(&self, index: usize) -> Option<PathBuf> {
        Some(layout::on_disk(&self.root, &self.items.get(index)?.path))
    }

    fn layout(&self, canvas_w: i32, canvas_h: i32) -> Layout {
        let (ox, cw) = desktop_bounds(canvas_w);
        let w = cw - 2 * P;
        let top = TAB_BAR_H + BAR_H + if self.review.is_some() { BANNER_H } else { 0 };
        let cols = ((w + GAP) / (CELL + GAP)).max(3);
        let cell = (w - GAP * (cols - 1)) / cols;
        let mut sections: Vec<Section> = Vec::new();
        let mut y = 0;
        let mut start = 0;
        while start < self.items.len() {
            let month = self.items[start].date.get(..7);
            // Sorted by instant, so a month can only be followed by an earlier one (barring time zones).
            let len = self.items[start..].iter().take_while(|i| i.date.get(..7) == month).count();
            sections.push(Section { start, end: start + len, y });
            y += MONTH_H + (len as i32 + cols - 1) / cols * (cell + GAP);
            start += len;
        }
        Layout { x: ox + P, top, cols: cols as usize, cell, sections, height: y + 16, view_h: canvas_h - top }
    }

    pub fn max_scroll(&self, canvas_w: i32, canvas_h: i32) -> i32 {
        self.layout(canvas_w, canvas_h).max_scroll()
    }

    /// Scroll that puts the previous (newer) or next (older) month at the top.
    pub fn jump(&self, older: bool, canvas_w: i32, canvas_h: i32) -> i32 {
        let l = self.layout(canvas_w, canvas_h);
        let y = if older {
            l.sections.iter().map(|s| s.y).find(|&y| y > self.scroll)
        } else {
            l.sections.iter().rev().map(|s| s.y).find(|&y| y < self.scroll)
        };
        y.unwrap_or(if older { i32::MAX } else { 0 }).clamp(0, l.max_scroll())
    }

    pub fn track(&self, canvas_w: i32, canvas_h: i32) -> Option<Area> {
        let l = self.layout(canvas_w, canvas_h);
        let (ox, cw) = desktop_bounds(canvas_w);
        (l.max_scroll() > 0).then_some((ox + cw - P + 2, l.top + 4, 12, (l.view_h - 16).max(24)))
    }
}

impl PhotosView {
    /// Clickable elements in view.
    pub(super) fn targets(&self, w: i32, h: i32) -> Vec<(Hit, Area)> {
        let mut v = Vec::new();
        if !self.search.is_empty() {
            v.push((Hit::PhotosClear, clear_rect(self.has_hidden, w)));
        }
        v.push((Hit::PhotosSearch, search_rect(self.has_hidden, w)));
        v.extend(self.filters().iter().enumerate().map(|(i, &(f, _))| (Hit::PhotosFilter(f), filter_rect(i, self.has_hidden, w))));
        v.extend([false, true].map(|older| (Hit::PhotosJump(older), arrow_rect(older, w))));
        if self.review.is_some() {
            v.push((Hit::PhotosShowAll, show_all_rect(w)));
        }
        let l = self.layout(w, h);
        let scroll = self.scroll.clamp(0, l.max_scroll());
        for s in &l.sections {
            let first = l.cell_rect(s, s.start).1 - scroll;
            if first >= h {
                break;
            }
            // Only the rows in view.
            let row = |y: i32| ((y - first).max(0) / (l.cell + GAP)) as usize * l.cols;
            for i in (s.start + row(l.top)).min(s.end)..(s.start + row(h) + l.cols).min(s.end) {
                let (x, y, cw, ch) = l.cell_rect(s, i);
                let y = y - scroll;
                if y + ch > l.top && y < h {
                    v.push((Hit::Photo(i), (x, y, cw, ch)));
                }
            }
        }
        v
    }

    /// Photo next to `i` in that direction.
    pub fn neighbor(&self, i: usize, dx: i32, dy: i32, w: i32, h: i32) -> usize {
        let last = self.items.len().saturating_sub(1);
        if dy == 0 {
            return i.saturating_add_signed(dx as isize).min(last);
        }
        let l = self.layout(w, h);
        let at = l.sections.partition_point(|s| s.start <= i).saturating_sub(1);
        let Some(s) = l.sections.get(at) else { return i.min(last) };
        let (row, col, rows) = ((i - s.start) / l.cols, (i - s.start) % l.cols, (s.end - s.start).div_ceil(l.cols));
        let pick = |s: &Section, row: usize| (s.start + row * l.cols + col).min(s.end - 1);
        match (dy > 0, row) {
            (true, r) if r + 1 < rows => pick(s, r + 1),
            (true, _) => l.sections.get(at + 1).map_or(i, |s| pick(s, 0)),
            (false, r) if r > 0 => pick(s, r - 1),
            (false, _) if at > 0 => pick(&l.sections[at - 1], (l.sections[at - 1].end - l.sections[at - 1].start - 1) / l.cols),
            _ => i,
        }
    }

    /// Scroll with which photo `i` is seen whole.
    pub fn scroll_to(&self, i: usize, w: i32, h: i32) -> i32 {
        let l = self.layout(w, h);
        let now = self.scroll.clamp(0, l.max_scroll());
        let Some(s) = l.sections.iter().find(|s| (s.start..s.end).contains(&i)) else { return now };
        let (_, y, _, ch) = l.cell_rect(s, i);
        // The first row brings its month along.
        let above = if i < s.start + l.cols { MONTH_H } else { GAP };
        now.min(y - above - l.top).max(y + ch + GAP - h).clamp(0, l.max_scroll())
    }

    /// What a screen reader says about a photo. A hidden one is not revealed.
    pub(super) fn describe(&self, i: usize) -> String {
        let Some(item) = self.items.get(i) else { return String::new() };
        if item.hidden && self.filter != PhotoFilter::Hidden {
            return t(T::FotoOculta).into();
        }
        let day = item.date.get(8..10).and_then(|d| d.parse::<u32>().ok()).map_or(String::new(), |d| format!("{d}, "));
        let mut out = format!("{}, {day}{}", item.name, i18n::mes_largo(item.date.get(..7).unwrap_or_default()));
        for (on, what) in [(item.video, T::AccVideo), (item.favorite, T::AccFavorita)] {
            if on {
                out.push_str(", ");
                out.push_str(t(what));
            }
        }
        out
    }
}

impl Layout {
    fn max_scroll(&self) -> i32 {
        (self.height - self.view_h).max(0)
    }

    fn cell_rect(&self, s: &Section, i: usize) -> Area {
        let n = i - s.start;
        let (row, col) = ((n / self.cols) as i32, (n % self.cols) as i32);
        (self.x + col * (self.cell + GAP), self.top + s.y + MONTH_H + row * (self.cell + GAP), self.cell, self.cell)
    }
}

/// Dates (`2024`, `2024-07`, `07/2024`, `15/07/2024`, `july 2024`) or part of a file or album name.
pub fn parse_search(text: &str) -> GalleryQuery {
    let text = text.trim();
    match date_prefix(text) {
        Some(d) => GalleryQuery { date: Some(d), ..Default::default() },
        None => GalleryQuery { text: (!text.is_empty()).then(|| text.to_string()), ..Default::default() },
    }
}

fn date_prefix(text: &str) -> Option<String> {
    let year = |s: &str| (s.len() == 4).then(|| s.parse::<u32>().ok())?.filter(|y| (1900..=2100).contains(y));
    let month = |s: &str| (s.len() <= 2).then(|| s.parse::<u32>().ok())?.filter(|m| (1..=12).contains(m));
    let day = |s: &str| (s.len() <= 2).then(|| s.parse::<u32>().ok())?.filter(|d| (1..=31).contains(d));
    let parts: Vec<&str> = text.split(['-', '/', '.']).map(str::trim).collect();
    let (y, m, d) = match parts[..] {
        [y] if year(y).is_some() => (year(y)?, None, None),
        [a, b] if year(a).is_some() => (year(a)?, Some(month(b)?), None),
        [a, b] if year(b).is_some() => (year(b)?, Some(month(a)?), None),
        [a, b, c] if year(a).is_some() => (year(a)?, Some(month(b)?), Some(day(c)?)),
        [a, b, c] if year(c).is_some() => {
            let (d, m) = if i18n::idioma() == i18n::Idioma::En { (b, a) } else { (a, b) };
            (year(c)?, Some(month(m)?), Some(day(d)?))
        }
        _ => {
            let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).filter(|w| w != "de").collect();
            let [name, y] = &words[..] else { return None };
            let m = (1..=12).find(|&m| name.chars().count() >= 3 && i18n::mes_nombre(m).to_lowercase().starts_with(name.as_str()))?;
            (year(y)?, Some(m), None)
        }
    };
    let mut out = format!("{y:04}");
    for v in [m, d].into_iter().flatten() {
        out.push_str(&format!("-{v:02}"));
    }
    Some(out)
}

fn arrow_rect(older: bool, canvas_w: i32) -> Area {
    let (ox, cw) = desktop_bounds(canvas_w);
    (ox + cw - P - if older { 34 } else { 74 }, TAB_BAR_H + 6, 34, 34)
}

/// The hidden filter comes last; on a narrow window it is just its icon.
fn filter_rect(i: usize, has_hidden: bool, canvas_w: i32) -> Area {
    let (ox, cw) = desktop_bounds(canvas_w);
    let (w, hidden_w) = if cw < 640 { (78, 34) } else { (96, 96) };
    let right = ox + cw - P - 86;
    if i == 3 {
        return (right - hidden_w - 6, TAB_BAR_H + 6, hidden_w, 34);
    }
    let right = right - if has_hidden { hidden_w + 6 } else { 0 };
    (right - (3 - i as i32) * (w + 6), TAB_BAR_H + 6, w, 34)
}

fn search_rect(has_hidden: bool, canvas_w: i32) -> Area {
    let (ox, _) = desktop_bounds(canvas_w);
    (ox + P, TAB_BAR_H + 6, (filter_rect(0, has_hidden, canvas_w).0 - 12 - ox - P).min(340), 34)
}

fn clear_rect(has_hidden: bool, canvas_w: i32) -> Area {
    let (x, y, w, h) = search_rect(has_hidden, canvas_w);
    (x + w - 32, y, 32, h)
}

fn show_all_rect(canvas_w: i32) -> Area {
    let (ox, cw) = desktop_bounds(canvas_w);
    (ox + cw - P - 122, TAB_BAR_H + BAR_H + 5, 112, 28)
}

/// Clickable element of the tab body at (x, y) in 96 dpi pixels.
pub fn hit_at(x: f64, y: f64, v: &PhotosView, canvas_w: i32, canvas_h: i32) -> Option<Hit> {
    if !v.search.is_empty() && in_rect(x, y, clear_rect(v.has_hidden, canvas_w)) {
        return Some(Hit::PhotosClear);
    }
    if in_rect(x, y, search_rect(v.has_hidden, canvas_w)) {
        return Some(Hit::PhotosSearch);
    }
    for (i, &(f, _)) in v.filters().iter().enumerate() {
        if in_rect(x, y, filter_rect(i, v.has_hidden, canvas_w)) {
            return Some(Hit::PhotosFilter(f));
        }
    }
    for older in [false, true] {
        if in_rect(x, y, arrow_rect(older, canvas_w)) {
            return Some(Hit::PhotosJump(older));
        }
    }
    if v.review.is_some() && in_rect(x, y, show_all_rect(canvas_w)) {
        return Some(Hit::PhotosShowAll);
    }
    if v.track(canvas_w, canvas_h).is_some_and(|r| in_rect(x, y, r)) {
        return Some(Hit::Scrollbar);
    }
    let l = v.layout(canvas_w, canvas_h);
    if y < l.top as f64 {
        return None;
    }
    let y = y + v.scroll.clamp(0, l.max_scroll()) as f64;
    let rel = y as i32 - l.top;
    let s = &l.sections[l.sections.partition_point(|s| s.y <= rel).checked_sub(1)?];
    // Only the rows around the cursor.
    let row = (rel - s.y - MONTH_H).max(0) as usize / (l.cell + GAP) as usize;
    (s.start + row * l.cols..(s.start + (row + 1) * l.cols).min(s.end)).find(|&i| in_rect(x, y, l.cell_rect(s, i))).map(Hit::Photo)
}

pub fn paint(canvas: &mut Canvas, v: &PhotosView, dark: bool, scale: f32, hover: Option<Hit>) {
    let mut pen = Pen::new(canvas, dark, scale);
    let p = pen.p;
    let (cw, ch) = pen.size();
    let (ox, pane_w) = desktop_bounds(cw);
    let (x, w) = (ox + P, pane_w - 2 * P);
    let l = v.layout(cw, ch);
    let max_scroll = l.max_scroll();
    let scroll = v.scroll.clamp(0, max_scroll);
    let side = (l.cell as f32 * scale).round() as i32;
    pen.background();
    pen.dy = scroll;

    let mut missing = Vec::new();
    for s in &l.sections {
        let rows = ((s.end - s.start).div_ceil(l.cols)) as i32;
        let title_y = l.top + s.y;
        if title_y - scroll > ch {
            break;
        }
        if title_y + MONTH_H + rows * (l.cell + GAP) - scroll < l.top {
            continue;
        }
        let title = i18n::mes_largo(v.items[s.start].date.get(..7).unwrap_or_default());
        let tw = pen.width(15, true, &title) + 10;
        pen.text(15, true, &title, p.text, (x + 2, title_y + 9, w, 22), Align::Left);
        pen.text(12, false, &tf(T::LibItems, &[("n", &miles((s.end - s.start) as u64))]), p.secondary, (x + 2 + tw, title_y + 10, w - tw, 22), Align::Left);
        // Only the visible rows.
        let from = ((l.top + scroll - title_y - MONTH_H) / (l.cell + GAP)).max(0) as usize;
        let to = ((ch + scroll - title_y - MONTH_H) / (l.cell + GAP) + 1).max(0) as usize;
        for i in (s.start + from * l.cols)..(s.start + to * l.cols).min(s.end) {
            let r @ (rx, ry, rw, rh) = l.cell_rect(s, i);
            let item = &v.items[i];
            let path = layout::on_disk(&v.root, &item.path);
            let hot = hover == Some(Hit::Photo(i));
            // Only the Hidden filter shows them; in a review they count, but without revealing them.
            let covered = item.hidden && v.filter != PhotoFilter::Hidden;
            let thumb = if covered { None } else { v.thumbs.get(&path, side) };
            match thumb {
                Some(Thumb::Ready(px)) => {
                    let (bx, by, ..) = pen.px(r);
                    pen.l.thumb(&px, side, (bx.round() as i32, by.round() as i32), 8.0 * scale);
                }
                other => {
                    pen.fill(r, 8, p.track, 0.55);
                    if covered {
                        pen.icon(22, HIDDEN_ICON, p.secondary, (rx, ry + rh / 2 - 34, rw, 30));
                        pen.text(11, false, t(T::FotoOculta), p.secondary, (rx + 8, ry + rh / 2 + 2, rw - 16, 18), Align::Center);
                    } else if other.is_none() {
                        missing.push(path);
                    } else {
                        // Windows cannot draw it (usually HEIC without its codec): the file is still fine.
                        pen.icon(22, if item.video { "\u{E714}" } else { "\u{EB9F}" }, p.secondary, (rx, ry + rh / 2 - 34, rw, 30));
                        let ext = item.path.rsplit_once('.').map_or("", |(_, e)| e);
                        pen.text(11, false, &format!("{}.{ext}", item.name), p.secondary, (rx + 8, ry + rh / 2 + 2, rw - 16, 18), Align::Center);
                    }
                }
            }
            let mut mark = |glyph: &str, (mx, my): (i32, i32)| {
                pen.fill((mx, my, 22, 22), 11, [0, 0, 0], 0.55);
                pen.icon(10, glyph, WHITE, (mx, my, 22, 22));
            };
            if item.video {
                mark("\u{E768}", (rx + 6, ry + rh - 28));
            }
            if item.favorite {
                mark("\u{EB52}", (rx + rw - 28, ry + 6));
            }
            if item.local_only {
                mark("\u{E7F4}", (rx + rw - 28, ry + rh - 28));
            }
            if hot {
                pen.fill(r, 8, p.accent, 0.28);
                pen.fill((rx, ry + rh - 24, rw, 24), 8, [0, 0, 0], 0.65);
                let name = if covered { t(T::FotoOculta) } else { &item.name };
                pen.text(11, true, name, WHITE, (rx + 6, ry + rh - 24, rw - 12, 24), Align::Center);
            }
        }
    }
    v.thumbs.request(missing, side);
    pen.dy = 0;

    if v.items.is_empty() {
        let filtered = !v.search.is_empty() || v.filter != PhotoFilter::All || v.review.is_some();
        let (title, sub) = match (v.loading, filtered) {
            (true, _) => (T::FotosCargando, None),
            (false, true) => (T::FotosNada, Some(T::FotosNadaSub)),
            (false, false) => (T::FotosVacio, Some(T::FotosVacioSub)),
        };
        let y = l.top + 90;
        pen.badge((x + w / 2 - 26, y), 52, "\u{EB9F}", p.accent);
        pen.text(16, true, t(title), p.text, (x, y + 66, w, 24), Align::Center);
        if let Some(sub) = sub {
            pen.text(13, false, t(sub), p.secondary, (x, y + 92, w, 20), Align::Center);
        }
    }

    // Toolbar: over the photos that scroll under it.
    pen.fill((x - P, 0, pane_w, l.top), 0, p.bg, 1.0);
    if scroll > 0 {
        pen.fade(l.top, true);
    }
    let r @ (sx, sy, sw, sh) = search_rect(v.has_hidden, cw);
    let border = if v.focused { p.accent } else { p.btn_border };
    pen.frame(r, sh / 2, border, if hover == Some(Hit::PhotosSearch) { p.btn_hover } else { p.card });
    pen.icon(12, "\u{E721}", p.secondary, (sx + 8, sy, 24, sh));
    let area = (sx + 36, sy, sw - 36 - if v.search.is_empty() { 12 } else { 34 }, sh);
    if v.search.is_empty() && !v.focused {
        let hint = if pen.width(12, false, t(T::FotosBuscar)) <= area.2 { T::FotosBuscar } else { T::FotosBuscarCorto };
        pen.text(12, false, t(hint), p.secondary, area, Align::Left);
    } else {
        pen.text(13, false, &format!("{}{}", v.search, if v.focused { "|" } else { "" }), p.text, area, Align::Left);
    }
    if !v.search.is_empty() {
        pen.icon(9, "\u{E711}", if hover == Some(Hit::PhotosClear) { p.text } else { p.secondary }, clear_rect(v.has_hidden, cw));
    }
    for (i, &(f, label)) in v.filters().iter().enumerate() {
        let look = if v.filter == f { Look::Primary } else { Look::Plain };
        let r = filter_rect(i, v.has_hidden, cw);
        let icon_only = r.2 < 40;
        pen.button(r, if icon_only { "" } else { t(label) }, look, hover == Some(Hit::PhotosFilter(f)));
        if icon_only {
            pen.icon(13, HIDDEN_ICON, if v.filter == f { WHITE } else { p.text }, r);
        }
    }
    for (older, glyph) in [(false, "\u{E70E}"), (true, "\u{E70D}")] {
        let r = arrow_rect(older, cw);
        let hot = hover == Some(Hit::PhotosJump(older));
        pen.frame(r, 17, p.btn_border, if hot { p.btn_hover } else { p.btn });
        pen.icon(10, glyph, p.text, r);
    }
    if let Some(ids) = &v.review {
        let y = TAB_BAR_H + BAR_H;
        pen.fill((x, y, w, 38), 12, p.amber, if dark { 0.16 } else { 0.10 });
        pen.icon(13, "\u{E7B3}", p.amber, (x + 12, y, 20, 38));
        pen.text(13, true, &tf(T::FotosRevision, &[("n", &miles(ids.len() as u64))]), p.text, (x + 40, y, w - 172, 38), Align::Left);
        pen.button(show_all_rect(cw), t(T::FotosVerTodas), Look::Plain, hover == Some(Hit::PhotosShowAll));
    }
    if let Some(track) = v.track(cw, ch) {
        let ratio = l.view_h as f32 / l.height as f32;
        paint_scrollbar(pen.l, p, scale, track, ratio, scroll as f32 / max_scroll as f32, hover == Some(Hit::Scrollbar));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{con_idioma, Idioma};

    fn items(months: &[(&str, usize)]) -> Arc<Vec<GalleryItem>> {
        Arc::new(
            months
                .iter()
                .flat_map(|&(m, n)| {
                    (0..n).map(move |i| GalleryItem {
                        asset_id: format!("{m}-{i}"),
                        name: format!("IMG_{i}"),
                        date: format!("{m}-10T10:00:00-03:00"),
                        path: format!("2024\\{m}\\IMG_{i}.JPG"),
                        video: false,
                        favorite: false,
                        local_only: false,
                        hidden: false,
                    })
                })
                .collect(),
        )
    }

    #[test]
    fn search_understands_dates_and_names() {
        let date = |s: &str| parse_search(s).date;
        con_idioma(Idioma::Pt, || {
            for (text, expected) in [
                ("2024", "2024"), ("2024-07", "2024-07"), ("2024/7", "2024-07"), ("07/2024", "2024-07"),
                ("15/07/2024", "2024-07-15"), ("2024-07-15", "2024-07-15"), ("julho 2024", "2024-07"), ("Jul de 2024", "2024-07"),
            ] {
                assert_eq!(date(text).as_deref(), Some(expected), "{text}");
            }
            for text in ["", "4821", "IMG_2024", "família", "2024-13", "31/2024", "ju 2024"] {
                assert_eq!(date(text), None, "{text}");
            }
        });
        con_idioma(Idioma::En, || assert_eq!(date("07/15/2024").as_deref(), Some("2024-07-15")));
        assert_eq!(parse_search("  family ").text.as_deref(), Some("family"));
        assert_eq!(parse_search(" "), GalleryQuery::default());
    }

    #[test]
    fn hidden_photos_are_only_drawn_in_their_filter() {
        let d = tempfile::tempdir().unwrap();
        let mut enc = png::Encoder::new(std::fs::File::create(d.path().join("a.png")).unwrap(), 8, 8);
        enc.set_color(png::ColorType::Rgb);
        enc.write_header().unwrap().write_image_data(&[255, 0, 0].repeat(64)).unwrap();
        let mut one = items(&[("2024-07", 1)])[0].clone();
        (one.path, one.hidden) = ("a.png".into(), true);
        let mut v = PhotosView { root: d.path().into(), items: Arc::new(vec![one]), has_hidden: true, ..Default::default() };
        let red = |v: &PhotosView| {
            let mut c = Canvas::new(760, 604);
            paint(&mut c, v, false, 1.0, None);
            let start = std::time::Instant::now();
            while v.thumbs.pending() && start.elapsed().as_secs() < 20 {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            paint(&mut c, v, false, 1.0, None);
            c.pixels().chunks(4).filter(|p| p[2] > 240 && p[1] < 20 && p[0] < 20).count()
        };
        assert_eq!(red(&v), 0);
        v.filter = PhotoFilter::Hidden;
        assert!(red(&v) > 1000);
        assert!(v.leave_hidden() && v.items.is_empty() && v.filter == PhotoFilter::All);
        assert!(!v.leave_hidden());
    }

    #[test]
    fn photos_and_controls_are_clickable_and_months_reachable() {
        for (w, h) in [(760, 604), (1016, 720), (1920, 1040)] {
            let mut v = PhotosView { items: items(&[("2024-07", 40), ("2024-05", 3), ("2024-01", 90)]), search: "x".into(), review: Some(Arc::new(vec![])), has_hidden: true, ..Default::default() };
            let mut seen = std::collections::HashSet::new();
            let max = v.max_scroll(w, h);
            assert!(max > 0);
            for scroll in (0..=max).step_by(120).chain([max]) {
                v.scroll = scroll;
                for y in (0..h).step_by(12) {
                    for x in (0..w).step_by(14) {
                        if let Some(hit) = hit_at(x as f64, y as f64, &v, w, h) {
                            seen.insert(format!("{hit:?}"));
                        }
                    }
                }
            }
            let mut expected: Vec<Hit> = (0..133).map(Hit::Photo).collect();
            expected.extend([Hit::PhotosSearch, Hit::PhotosClear, Hit::PhotosShowAll, Hit::Scrollbar, Hit::PhotosJump(true), Hit::PhotosJump(false)]);
            expected.extend(FILTERS.map(|(f, _)| Hit::PhotosFilter(f)));
            for e in expected {
                assert!(seen.contains(&format!("{e:?}")), "{w}x{h}: {e:?}");
            }
            v.has_hidden = false;
            let bar = (0..w).filter_map(|x| hit_at(x as f64, (TAB_BAR_H + 20) as f64, &v, w, h));
            assert!(!bar.collect::<Vec<_>>().contains(&Hit::PhotosFilter(PhotoFilter::Hidden)), "only offered when there are any");
            v.scroll = 0;
            let second = v.jump(true, w, h);
            v.scroll = second;
            assert!(second > 0);
            assert!(v.jump(true, w, h) > second);
            assert_eq!(v.jump(false, w, h), 0);
        }
    }
}
