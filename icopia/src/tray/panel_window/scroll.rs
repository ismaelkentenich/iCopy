//! Scrolling of each tab.
use crate::tray::panel_gdi::{self, Hit, Tab};
use crate::tray::state::UiState;
use super::Panel;
use tao::keyboard::Key;

impl Panel {
    pub(super) fn scroll_photos(&mut self, to: i32, state: &UiState) {
        let to = to.clamp(0, self.photos.max_scroll(self.logical_w, self.logical_h));
        if to != self.photos.scroll {
            self.photos.scroll = to;
            self.hover = if self.dragging_scroll { Some(Hit::Scrollbar) } else { self.hit() };
            self.paint(state);
            self.blit();
        }
    }

    pub(super) fn clamp_scrolls(&mut self) {
        let max_s = panel_gdi::settings_max_scroll(self.settings.use_periods, self.logical_h);
        self.settings.scroll = self.settings.scroll.clamp(0, max_s);
        let max_f = panel_gdi::free_max_scroll_for(&self.free, self.logical_h);
        self.free.scroll = self.free.scroll.clamp(0, max_f);
        let max_l = self
            .logs
            .lines
            .len()
            .saturating_sub(panel_gdi::logs_visible_lines(self.logical_h));
        self.logs.scroll = self.logs.scroll.min(max_l);
        self.photos.scroll = self.photos.scroll.clamp(0, self.photos.max_scroll(self.logical_w, self.logical_h));
    }

    pub(super) fn scroll_to_y(&mut self, y: f64) -> bool {
        if self.tab == Tab::Photos {
            let Some((_, top, _, h)) = self.photos.track(self.logical_w, self.logical_h) else { return false };
            let ratio = ((y - top as f64) / h.max(1) as f64).clamp(0.0, 1.0);
            let next = (ratio * self.photos.max_scroll(self.logical_w, self.logical_h) as f64).round() as i32;
            return std::mem::replace(&mut self.photos.scroll, next) != next;
        }
        let Some((_, top, _, bottom)) = panel_gdi::scrollbar_track_rect(
            self.tab,
            &self.free,
            &self.settings,
            &self.logs,
            self.logical_w,
            self.logical_h,
        ) else {
            return false;
        };
        let span = (bottom - top).max(1) as f64;
        let ratio = ((y - top as f64) / span).clamp(0.0, 1.0);
        match self.tab {
            Tab::Settings => {
                self.settings.open_dropdown = None;
                let max_sc =
                    panel_gdi::settings_max_scroll(self.settings.use_periods, self.logical_h);
                let next = (ratio * max_sc as f64).round() as i32;
                let changed = next != self.settings.scroll;
                self.settings.scroll = next;
                changed
            }
            Tab::FreeSpace => {
                self.free.order_dropdown_open = false;
                let max_sc = panel_gdi::free_max_scroll_for(&self.free, self.logical_h);
                let next = (ratio * max_sc as f64).round() as i32;
                let changed = next != self.free.scroll;
                self.free.scroll = next;
                changed
            }
            Tab::Logs => {
                let visible = panel_gdi::logs_visible_lines(self.logical_h);
                let max_sc = self.logs.lines.len().saturating_sub(visible);
                let next = ((1.0 - ratio) * max_sc as f64).round() as usize;
                let changed = next != self.logs.scroll;
                self.logs.scroll = next;
                changed
            }
            _ => false,
        }
    }

    pub(super) fn scroll_by_key(&mut self, key: &Key) -> bool {
        match self.tab {
            Tab::Settings if !self.settings.periods_focused => {
                let max_sc =
                    panel_gdi::settings_max_scroll(self.settings.use_periods, self.logical_h);
                if max_sc <= 0 {
                    return false;
                }
                let page = (self.logical_h - panel_gdi::TAB_BAR_H - 120).max(160);
                let next = match key {
                    Key::ArrowUp => (self.settings.scroll - 48).clamp(0, max_sc),
                    Key::ArrowDown => (self.settings.scroll + 48).clamp(0, max_sc),
                    Key::PageUp => (self.settings.scroll - page).clamp(0, max_sc),
                    Key::PageDown => (self.settings.scroll + page).clamp(0, max_sc),
                    Key::Home => 0,
                    Key::End => max_sc,
                    _ => return false,
                };
                let changed = next != self.settings.scroll;
                self.settings.scroll = next;
                changed
            }
            Tab::FreeSpace => {
                let max_sc = panel_gdi::free_max_scroll_for(&self.free, self.logical_h);
                if max_sc <= 0 {
                    return false;
                }
                let page = (self.logical_h - panel_gdi::TAB_BAR_H - 120).max(160);
                let next = match key {
                    Key::ArrowUp => (self.free.scroll - 48).clamp(0, max_sc),
                    Key::ArrowDown => (self.free.scroll + 48).clamp(0, max_sc),
                    Key::PageUp => (self.free.scroll - page).clamp(0, max_sc),
                    Key::PageDown => (self.free.scroll + page).clamp(0, max_sc),
                    Key::Home => 0,
                    Key::End => max_sc,
                    _ => return false,
                };
                let changed = next != self.free.scroll;
                self.free.scroll = next;
                changed
            }
            Tab::Logs => {
                let visible = panel_gdi::logs_visible_lines(self.logical_h);
                let max_sc = self.logs.lines.len().saturating_sub(visible);
                if max_sc == 0 {
                    return false;
                }
                let page = visible.saturating_sub(2).max(1);
                let next = match key {
                    Key::ArrowUp => self.logs.scroll.saturating_add(3).min(max_sc),
                    Key::ArrowDown => self.logs.scroll.saturating_sub(3),
                    Key::PageUp => self.logs.scroll.saturating_add(page).min(max_sc),
                    Key::PageDown => self.logs.scroll.saturating_sub(page),
                    Key::Home => max_sc,
                    Key::End => 0,
                    _ => return false,
                };
                let changed = next != self.logs.scroll;
                self.logs.scroll = next;
                changed
            }
            _ => false,
        }
    }
}
