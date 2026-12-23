//! Keyboard focus and the contents of the window for screen readers. Both come from what is painted and
//! what can be clicked, so a new button is reachable and has a name without anything else to keep up to date.
use super::*;
use crate::i18n::tf;
use crate::tray::access::{id_of, phrase, Item, Kind};
use accesskit::Toggled;

/// Everything the window is showing.
pub struct Scene<'a> {
    pub tab: Tab,
    pub view: &'a View,
    pub accounts: &'a AccountsView,
    pub free: &'a FreeSpaceView,
    pub settings: &'a SettingsView,
    pub logs: &'a LogsView,
    pub photos: &'a PhotosView,
    pub footer: Footer,
    /// Logical size.
    pub size: (i32, i32),
    pub dark: bool,
    pub scale: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Target {
    pub hit: Hit,
    /// On screen (may be outside the visible part when it `scrolls`).
    pub rect: Area,
    pub scrolls: bool,
}

#[derive(Default)]
pub struct Contents {
    /// In reading order.
    pub targets: Vec<Target>,
    pub items: Vec<Item>,
}

impl Contents {
    pub fn find(&self, hit: Hit) -> Option<&Target> {
        self.targets.iter().find(|t| t.hit == hit)
    }

    /// Next stop of the Tab key. The sidebar and the photos are one stop each: inside, the arrows move.
    pub fn next(&self, tab: Tab, focus: Option<Hit>, back: bool) -> Option<Hit> {
        let photo = match focus {
            Some(Hit::Photo(i)) if self.find(Hit::Photo(i)).is_some() => Some(Hit::Photo(i)),
            // The first one seen whole.
            _ => self.targets.iter().filter(|t| matches!(t.hit, Hit::Photo(_))).max_by_key(|t| (t.rect.1.min(TAB_BAR_H + 50), std::cmp::Reverse((t.rect.1, t.rect.0)))).map(|t| t.hit),
        };
        let stops: Vec<Hit> = self
            .targets
            .iter()
            .map(|t| t.hit)
            .filter(|&h| match h {
                Hit::Tab(t) => t == tab,
                Hit::Photo(_) => Some(h) == photo,
                _ => true,
            })
            .collect();
        let n = stops.len();
        let at = focus.and_then(|f| stops.iter().position(|&h| h == f));
        let i = match (at, back) {
            _ if n == 0 => return None,
            (None, false) => 0,
            (None, true) => n - 1,
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
        };
        Some(stops[i])
    }

    /// The element closest to where another one was.
    pub fn nearest(&self, (x, y, w, h): Area) -> Option<Hit> {
        let far = |t: &&Target| {
            let r = t.rect;
            (r.0 + r.2 / 2 - x - w / 2).abs() + (r.1 + r.3 / 2 - y - h / 2).abs()
        };
        self.targets.iter().filter(|t| !matches!(t.hit, Hit::Tab(_))).min_by_key(far).map(|t| t.hit)
    }
}

/// Scroll with which an element of the body is seen whole.
pub fn scroll_to_show(scroll: i32, (_, y, _, h): Area, canvas_h: i32) -> i32 {
    let (top, bottom) = (TAB_BAR_H + 12, canvas_h - FOOTER_HEIGHT - 12);
    // The top wins if it does not fit.
    let down = (y + h - bottom).max(0);
    scroll + if y - down < top { y - top } else { down }
}

/// Sidebar tab above or below (`down`), in the order they are drawn.
pub fn next_tab(tab: Tab, down: bool) -> Tab {
    let mut all = Tab::ALL;
    all.sort_by_key(|&t| tab_rect(t, 0).1);
    let i = all.iter().position(|&t| t == tab).unwrap_or(0);
    all[(i + if down { 1 } else { all.len() - 1 }) % all.len()]
}

/// How far `is` holds from `from`, in steps of `dir`.
fn reach(from: i32, dir: i32, is: impl Fn(i32) -> bool) -> i32 {
    let (mut ok, mut step) = (0, 1);
    while step < 8192 && is(from + dir * step) {
        ok = step;
        step *= 2;
    }
    while step - ok > 1 {
        let mid = (ok + step) / 2;
        if is(from + dir * mid) {
            ok = mid;
        } else {
            step = mid;
        }
    }
    from + dir * ok
}

pub fn contents(s: &Scene) -> Contents {
    let (w, h) = s.size;
    // Laid out as if the window were tall enough to need no scrolling, and with the lists closed.
    let free = FreeSpaceView { scroll: 0, order_dropdown_open: false, ..s.free.clone() };
    let settings = SettingsView { scroll: 0, open_dropdown: None, ..s.settings.clone() };
    let (extra, scroll) = match s.tab {
        Tab::Settings => (settings_max_scroll(settings.use_periods, h), s.settings.scroll),
        Tab::FreeSpace => (free_max_scroll_for(&free, h), s.free.scroll),
        _ => (0, 0),
    };
    let scroll = scroll.clamp(0, extra);
    let tall = h + extra;
    let px = |v: i32| (v as f32 * s.scale).round() as i32;
    let painted = read_texts(px(w), px(tall), |l| {
        paint_window(l, s.tab, s.view, s.accounts, &free, &settings, s.logs, s.photos, s.dark, s.scale, None, 0.0)
    });
    let photos = if s.tab == Tab::Photos { s.photos.targets(w, h) } else { vec![] };
    let active = s.accounts.active.is_some();
    let hit = |x: i32, y: i32| {
        let (x, y) = (x as f64, y as f64);
        hit_at(x, y, s.tab, s.footer, s.accounts.accounts.len(), active, &free, &settings, s.logs, w, tall)
            .filter(|&h| h != Hit::Scrollbar)
            .or_else(|| photos.iter().find(|(_, r)| in_rect(x, y, *r)).map(|(h, _)| *h))
    };

    let mut targets: Vec<(Hit, Area)> = photos.clone();
    let mut texts: Vec<(Option<Hit>, Area, &Painted)> = Vec::new();
    for p in &painted {
        let r = p.rect;
        let un = |v: f32| (v / s.scale).round() as i32;
        let (x, y) = (un(p.center().0), un(p.center().1));
        let found = hit(x, y);
        texts.push((found, (un(r.0), un(r.1), un(r.2), un(r.3)), p));
        let Some(f) = found.filter(|f| !photos.iter().any(|(h, _)| h == f)) else { continue };
        if targets.iter().any(|(h, r)| *h == f && in_rect(x as f64, y as f64, *r)) {
            continue;
        }
        // Up and down from the text, then sideways along both edges, where there is nothing else inside.
        let (top, bottom) = (reach(y, -1, |y| hit(x, y) == Some(f)), reach(y, 1, |y| hit(x, y) == Some(f)));
        let side = |dir, y| reach(x, dir, |x| hit(x, y) == Some(f));
        let (left, right) = (side(-1, top).min(side(-1, bottom)), side(1, top).max(side(1, bottom)));
        match targets.iter_mut().find(|(h, _)| *h == f) {
            Some((_, r)) => {
                let (x1, y1) = ((r.0 + r.2).max(right + 1), (r.1 + r.3).max(bottom + 1));
                *r = (r.0.min(left), r.1.min(top), x1 - r.0.min(left), y1 - r.1.min(top));
            }
            None => targets.push((f, (left, top, right + 1 - left, bottom + 1 - top))),
        }
    }
    texts.sort_by_key(|(_, r, _)| (r.1, r.0));

    // Sidebar, header, and body, each from top to bottom.
    let order = |r: Area| (if r.0 < SIDEBAR_W { 0 } else if r.1 < TAB_BAR_H { 1 } else { 2 }, r.1, r.0);
    let body = |r: Area| r.0 >= SIDEBAR_W && r.1 >= TAB_BAR_H && r.1 < tall - FOOTER_HEIGHT;
    let place = |r: Area| {
        let up = if body(r) {
            scroll
        } else if r.1 >= TAB_BAR_H && (r.0 >= SIDEBAR_W || r.1 > tab_rect(Tab::Help, w).1 + 40) {
            extra
        } else {
            0
        };
        (r.0, r.1 - up, r.2, r.3)
    };
    let mut all: Vec<((i32, i32, i32), Item)> = Vec::new();
    for &(h, r) in &targets {
        let own: Vec<&str> = texts.iter().filter(|(f, _, p)| *f == Some(h) && !p.is_icon()).map(|(.., p)| p.text.as_str()).collect();
        let mut item = describe(h, s, &own);
        if let Hit::FreeRestore(_) = h {
            // Which deletion: what its row says.
            let row = texts.iter().filter(|(f, t, _)| f.is_none() && (r.1..r.1 + r.3).contains(&(t.1 + t.3 / 2))).map(|(.., p)| p.text.as_str());
            item.name = phrase(std::iter::once(item.name.as_str()).chain(row));
        }
        item.id = id_of(format!("{h:?}"));
        item.rect = place(r);
        all.push((order(r), item));
    }
    for (_, r, p) in texts.iter().filter(|(f, _, p)| f.is_none() && !p.is_icon() && p.text.chars().any(char::is_alphanumeric)) {
        let heading = p.bold && p.size >= px(14);
        all.push((
            order(*r),
            Item {
                id: id_of((r.0, r.1)),
                kind: if heading { Kind::Heading } else { Kind::Label },
                name: p.text.clone(),
                // State of the backup and errors when saving.
                live: !heading && r.0 >= SIDEBAR_W && r.1 < TAB_BAR_H,
                rect: place(*r),
                ..Default::default()
            },
        ));
    }
    all.sort_by_key(|(o, _)| *o);
    targets.sort_by_key(|(_, r)| order(*r));
    Contents {
        targets: targets.into_iter().map(|(hit, r)| Target { hit, rect: place(r), scrolls: extra > 0 && body(r) }).collect(),
        items: all.into_iter().map(|(_, i)| i).collect(),
    }
}

/// Role, name, and state of a clickable element; `texts` are the ones painted on it.
fn describe(h: Hit, s: &Scene, texts: &[&str]) -> Item {
    let st = s.settings;
    let flag = |b: bool| Some(Toggled::from(b));
    let some_of = |chosen: usize, all: usize| {
        Some(match chosen {
            0 => Toggled::False,
            n if n >= all => Toggled::True,
            _ => Toggled::Mixed,
        })
    };
    let months = || crate::criteria::parse_periods(&st.periods_input).unwrap_or_default();
    let (kind, on) = match h {
        Hit::Tab(tab) => (Kind::Tab, flag(tab == s.tab)),
        Hit::LogsSource(l) => (Kind::Radio, flag(l == s.logs.source)),
        Hit::PhotosFilter(f) => (Kind::Radio, flag(f == s.photos.filter)),
        Hit::SetScopeAll => (Kind::Radio, flag(!st.use_periods)),
        Hit::SetScopePeriods => (Kind::Radio, flag(st.use_periods)),
        Hit::AccountRow(i) => {
            let own = s.accounts.accounts.get(i).zip(s.accounts.active.as_ref());
            (Kind::Radio, flag(own.is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))))
        }
        Hit::SetRequireSecond => (Kind::Switch, flag(st.require_second_copy)),
        Hit::SetBackupHidden => (Kind::Switch, flag(st.backup_hidden)),
        Hit::SetFreeHidden => (Kind::Switch, flag(st.free_hidden)),
        Hit::SetAutostart => (Kind::Switch, flag(st.autostart)),
        Hit::SetAutoUpdate => (Kind::Switch, flag(st.auto_update)),
        Hit::AccountsSyncAll => (Kind::Switch, flag(s.accounts.sync_all)),
        Hit::LogsOnlyProblems => (Kind::Switch, flag(s.logs.only_problems)),
        Hit::SetToggleYear(y) => {
            let chosen = months();
            let there: Vec<u8> = st.available_months_in(y).iter().map(|m| m.0).collect();
            let there = if there.is_empty() { (1..=12).collect() } else { there };
            (Kind::Check, some_of(there.iter().filter(|&&m| chosen.contains(&(y, m))).count(), there.len()))
        }
        Hit::SetToggleMonth(y, m) => (Kind::Check, flag(months().contains(&(y, m)))),
        Hit::PhotosSearch | Hit::SetPeriodsInput => (Kind::Input, None),
        Hit::FreeQuickOrder => (Kind::Combo, None),
        h if SettingSelect::from_hit(h).is_some() => (Kind::Combo, None),
        _ => (Kind::Button, None),
    };
    let mut item = Item { kind, on, press: true, ..Default::default() };
    if kind == Kind::Switch {
        // "On" and "Off" are already its state.
        item.name = phrase(texts.iter().copied().filter(|x| ![t(T::AjustesSi), t(T::AjustesNo)].contains(x)));
    } else if let Some(sel) = SettingSelect::from_hit(h) {
        let value = sel.options().into_iter().nth(sel.selected_index(st)).unwrap_or_default();
        item.name = phrase(texts.iter().copied().filter(|x| *x != value));
        item.value = Some(value);
        item.open = Some(st.open_dropdown == Some(sel));
    } else {
        item.name = match h {
            Hit::Photo(i) => s.photos.describe(i),
            Hit::PhotosSearch => t(T::FotosBuscar).into(),
            Hit::PhotosClear => t(T::AccBorrarBusqueda).into(),
            Hit::PhotosJump(older) => t(if older { T::AccMesAnterior } else { T::AccMesSiguiente }).into(),
            Hit::PhotosFilter(PhotoFilter::Hidden) => t(T::FotosOcultas).into(),
            Hit::SetPeriodsInput => t(T::AjustesPeriodos).into(),
            Hit::SetExpandYear(y) => tf(T::AccVerMeses, &[("y", &y)]),
            Hit::FreeQuickOrder => t(T::AccOrden).into(),
            _ => phrase(texts.iter().copied()),
        };
    }
    match h {
        Hit::PhotosSearch => item.value = Some(s.photos.search.clone()),
        Hit::SetPeriodsInput => {
            item.value = Some(st.periods_input.clone());
            item.hint = Some(t(T::AjustesPeriodosPlaceholder).into());
        }
        Hit::FreeQuickOrder => {
            item.value = Some(t(if s.free.quick_largest_first { T::LibTabMetaMayor } else { T::LibTabMetaAntiguo }).into());
            item.open = Some(s.free.order_dropdown_open);
        }
        _ => {}
    }
    item
}

/// Outline of the element with the keyboard focus.
pub fn paint_focus(l: &mut Canvas, (x, y, w, h): Area, dark: bool, scale: f32) {
    let c = if dark { DARK.text } else { LIGHT.text };
    // Rows and cards fill their surface: the outline goes inside. Buttons and chips have it around.
    let gap = if h > 44 { -2 } else { 3 };
    let f = |v: i32| v as f32 * scale;
    let (x, y, w, h) = (f(x - gap), f(y - gap), f(w + 2 * gap), f(h + 2 * gap));
    let r = (h / 2.0).min(f(if gap > 0 { 20 } else { 12 }));
    let thick = (2.0 * scale).round().max(2.0);
    l.shade((x, y, w, h), 0.0, |px, py| {
        let (qx, qy) = ((px - w / 2.0).abs() - w / 2.0 + r, (py - h / 2.0).abs() - h / 2.0 + r);
        let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
        (c, (thick / 2.0 + 0.5 - (d + thick / 2.0).abs()).clamp(0.0, 1.0))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{con_idioma, Idioma};
    use crate::registry::{DeleteSession, GalleryItem, PeriodAvailability};
    use crate::tray::panel::{view, Measurements, ReleaseView};
    use crate::tray::state::{Phase, UiState};
    use std::collections::HashSet;

    struct Window {
        view: View,
        accounts: AccountsView,
        free: FreeSpaceView,
        settings: SettingsView,
        logs: LogsView,
        photos: PhotosView,
        size: (i32, i32),
        scale: f32,
    }

    fn window() -> Window {
        let release = ReleaseView { title: "Deleting".into(), subtitle: String::new(), line: "50 %".into(), line2: String::new(), fraction: Some(0.5), tone: ReleaseTone::Active };
        let photo = |i: usize| GalleryItem {
            asset_id: i.to_string(),
            name: format!("IMG_{i}"),
            date: format!("{}-10T10:00:00-03:00", if i < 10 { "2024-02" } else { "2024-01" }),
            path: format!("2024\\IMG_{i}.JPG"),
            video: i == 1,
            favorite: i == 1,
            local_only: false,
            hidden: i == 2,
        };
        let mut v = view(&UiState::no_data(Phase::Idle), Measurements::default(), 0);
        v.release = Some(release.clone());
        Window {
            view: v,
            accounts: AccountsView { active: Some("me@example.com".into()), accounts: vec!["me@example.com".into(), "other@example.com".into()], ..Default::default() },
            free: FreeSpaceView {
                all_items: 10,
                all_bytes: 20_000_000_000,
                periods_spec: Some("2021".into()),
                has_deleted_csv: true,
                release_can_pause: true,
                active_release: Some(release),
                recent_deletions: vec![DeleteSession { session: "s1".into(), items: 7, bytes: 1, deleted_at: "2026-01-01T00:00:00Z".into() }],
                ..Default::default()
            },
            settings: SettingsView {
                use_periods: true,
                periods_input: "2021-01".into(),
                available_periods: [1, 2].map(|month| PeriodAvailability { year: 2021, month, total: 1, pending: 0 }).to_vec(),
                mirror: Some("E:\\Photos".into()),
                backup_hidden: true,
                interval_hours: 6,
                ..Default::default()
            },
            logs: LogsView { source: LogSource::App, lines: (0..80).map(|i| format!("10:00:00 OK line {i}")).collect(), ..Default::default() },
            photos: PhotosView { items: (0..60).map(photo).collect::<Vec<_>>().into(), search: "IMG".into(), has_hidden: true, ..Default::default() },
            size: (1016, 720),
            scale: 1.0,
        }
    }

    impl Window {
        fn contents(&self, tab: Tab) -> Contents {
            contents(&Scene {
                tab,
                view: &self.view,
                accounts: &self.accounts,
                free: &self.free,
                settings: &self.settings,
                logs: &self.logs,
                photos: &self.photos,
                footer: footer(&self.view),
                size: self.size,
                dark: false,
                scale: self.scale,
            })
        }
        fn hit(&self, tab: Tab, x: i32, y: i32) -> Option<Hit> {
            let (w, h) = self.size;
            let (x, y) = (x as f64, y as f64);
            hit_at(x, y, tab, footer(&self.view), 2, true, &self.free, &self.settings, &self.logs, w, h).or_else(|| (tab == Tab::Photos).then(|| photos::hit_at(x, y, &self.photos, w, h))?)
        }
        fn item(&self, tab: Tab, hit: Hit) -> Item {
            let id = id_of(format!("{hit:?}"));
            self.contents(tab).items.into_iter().find(|i| i.id == id).unwrap_or_else(|| panic!("no {hit:?}"))
        }
    }

    /// Whatever can be clicked can be reached with the keyboard and has a name, at any size, scale, and scroll.
    #[test]
    fn everything_clickable_is_reachable_and_named() {
        for (size, scale) in [((760, 604), 1.0), ((1016, 720), 1.5), ((1920, 1040), 1.25)] {
            for tab in Tab::ALL {
                for year in if tab == Tab::Settings { vec![None, Some(2021)] } else { vec![None] } {
                    let mut w = Window { size, scale, ..window() };
                    w.settings.expanded_year = year;
                    let mut clickable: Vec<Hit> = Vec::new();
                    for scroll in (0..=1800).step_by(300) {
                        (w.free.scroll, w.settings.scroll) = (scroll, scroll);
                        for y in (0..size.1).step_by(9) {
                            for x in (0..size.0).step_by(12) {
                                if let Some(h) = w.hit(tab, x, y).filter(|h| *h != Hit::Scrollbar && !clickable.contains(h)) {
                                    clickable.push(h);
                                }
                            }
                        }
                        if !matches!(tab, Tab::FreeSpace | Tab::Settings) {
                            break;
                        }
                    }
                    (w.free.scroll, w.settings.scroll) = (0, 0);
                    let c = w.contents(tab);
                    let missing: Vec<_> = clickable.iter().filter(|h| c.find(**h).is_none()).collect();
                    assert!(missing.is_empty(), "{tab:?} {size:?}: no way to {missing:?}");
                    assert_eq!(c.targets.iter().filter(|t| !clickable.contains(&t.hit) && !matches!(t.hit, Hit::Photo(_))).count(), 0, "{tab:?}");
                    let mut ids = HashSet::new();
                    for i in &c.items {
                        assert!(!i.name.trim().is_empty(), "{tab:?} {size:?}: unnamed {i:?}");
                        assert!(ids.insert(i.id) || matches!(i.kind, Kind::Label | Kind::Heading), "{tab:?}: repeated {i:?}");
                    }
                    // Once scrolled to it, the outline is on the element itself and inside the window.
                    for t in &c.targets {
                        if t.scrolls {
                            let to = scroll_to_show(0, t.rect, size.1);
                            (w.free.scroll, w.settings.scroll) = (to.max(0), to.max(0));
                        }
                        let (x, y, rw, rh) = if t.scrolls { w.contents(tab).find(t.hit).unwrap().rect } else { t.rect };
                        if !matches!(t.hit, Hit::Photo(_)) {
                            assert!(x >= 0 && y >= 0 && x + rw <= size.0 && y + rh <= size.1, "{:?} {:?}", t.hit, (x, y, rw, rh));
                            for (px, py) in [(x, y), (x + rw - 1, y), (x, y + rh - 1), (x + rw - 1, y + rh - 1)] {
                                let at = w.hit(tab, px, py);
                                // The button that clears the search is inside its field.
                                assert!(at == Some(t.hit) || at == Some(Hit::PhotosClear) && t.hit == Hit::PhotosSearch, "{at:?} {tab:?} {size:?} corner of {:?}", (x, y, rw, rh));
                            }
                        }
                        (w.free.scroll, w.settings.scroll) = (0, 0);
                    }
                }
            }
        }
    }

    #[test]
    fn tab_key_goes_around_and_the_sidebar_is_a_single_stop() {
        let w = window();
        for tab in Tab::ALL {
            let c = w.contents(tab);
            let mut seen = vec![c.next(tab, None, false).unwrap()];
            assert_eq!(seen[0], Hit::Tab(tab));
            loop {
                let next = c.next(tab, seen.last().copied(), false).unwrap();
                assert_eq!(c.next(tab, Some(next), true), seen.last().copied(), "Shift+Tab goes back");
                if next == seen[0] {
                    break;
                }
                assert!(!seen.contains(&next));
                seen.push(next);
            }
            assert_eq!(seen.iter().filter(|h| matches!(h, Hit::Tab(_))).count(), 1);
            assert_eq!(seen.iter().filter(|h| matches!(h, Hit::Photo(_))).count(), usize::from(tab == Tab::Photos));
        }
        assert_eq!((next_tab(Tab::Backup, false), next_tab(Tab::Photos, true)), (Tab::Help, Tab::FreeSpace), "as drawn");
    }

    #[test]
    fn states_are_told_and_not_repeated_in_the_name() {
        con_idioma(Idioma::En, || {
            let mut w = window();
            let hidden = w.item(Tab::Settings, Hit::SetBackupHidden);
            assert_eq!((hidden.kind, hidden.on), (Kind::Switch, Some(Toggled::True)));
            assert!(hidden.name.starts_with("Back up hidden photos, ") && !hidden.name.contains(", On"), "{}", hidden.name);
            let every = w.item(Tab::Settings, Hit::SetInterval);
            assert_eq!((every.kind, every.value.as_deref(), every.open), (Kind::Combo, Some("6 h"), Some(false)));
            assert!(!every.name.contains("6 h"), "{}", every.name);
            w.settings.open_dropdown = Some(SettingSelect::Interval);
            assert_eq!(w.item(Tab::Settings, Hit::SetInterval).open, Some(true));
            assert_eq!(w.item(Tab::Settings, Hit::SetToggleYear(2021)).on, Some(Toggled::Mixed));
            assert_eq!(w.item(Tab::Accounts, Hit::AccountRow(1)).on, Some(Toggled::False));
            assert_eq!(w.item(Tab::Photos, Hit::PhotosSearch).value.as_deref(), Some("IMG"));
            assert_eq!(w.item(Tab::Photos, Hit::Photo(1)).name, "IMG_1, 10, February 2024, video, favorite");
            assert_eq!(w.item(Tab::Photos, Hit::Photo(2)).name, "Hidden", "without revealing it");
            assert!(w.item(Tab::FreeSpace, Hit::FreeRestore(0)).name.contains('7'), "says which deletion");
        });
    }

    #[test]
    fn arrows_walk_the_photos_across_months() {
        let w = window();
        let (cw, ch) = w.size;
        let go = |i, dx, dy| w.photos.neighbor(i, dx, dy, cw, ch);
        let cols = go(0, 0, 1);
        assert!((3..=6).contains(&cols));
        assert_eq!((go(0, -1, 0), go(0, 1, 0), go(59, 1, 0)), (0, 1, 59));
        assert_eq!(go(9, 0, 1), 10 + 9 % cols, "same column of the next month");
        assert_eq!(go(10, 0, -1), 9 / cols * cols, "and back");
        assert_eq!((go(1, 0, -1), go(59, 0, 1)), (1, 59));
        let mut p = w.photos.clone();
        for i in [59, 30, 0] {
            p.scroll = p.scroll_to(i, cw, ch);
            let (_, r) = p.targets(cw, ch).into_iter().find(|(h, _)| *h == Hit::Photo(i)).unwrap();
            assert!(r.1 >= TAB_BAR_H + 50 && r.1 + r.3 <= ch, "{i}: {r:?}");
        }
    }
}
