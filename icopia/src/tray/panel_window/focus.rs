//! Keyboard focus, and what screen readers ask for.
use crate::tray::access::{id_of, Ask};
use crate::tray::panel_gdi::{nav, Hit, Tab};
use crate::tray::state::UiState;
use super::{Action, Panel};

impl Panel {
    /// What the window shows, for the keyboard and for screen readers.
    pub(super) fn contents(&self, state: &UiState) -> nav::Contents {
        nav::contents(&nav::Scene {
            tab: self.tab,
            view: &self.current_view(state),
            accounts: &self.accounts,
            free: &self.free,
            settings: &self.settings,
            logs: &self.logs,
            photos: &self.photos,
            footer: self.footer,
            size: (self.logical_w, self.logical_h),
            dark: self.dark,
            scale: self.scale,
        })
    }

    pub(super) fn typing(&self) -> bool {
        self.tab == Tab::Photos && self.photos.focused || self.tab == Tab::Settings && self.settings.periods_focused
    }

    /// Moves the keyboard focus; a text field starts to be written in.
    pub(super) fn set_focus(&mut self, to: Hit, state: &UiState) {
        self.focus = Some(to);
        self.focus_shown = true;
        self.photos.focused = to == Hit::PhotosSearch;
        self.settings.periods_focused = to == Hit::SetPeriodsInput;
        self.bring_into_view(to, state);
        self.hover = self.hit();
        self.paint(state);
        self.blit();
    }

    fn bring_into_view(&mut self, to: Hit, state: &UiState) {
        if let Hit::Photo(i) = to {
            self.photos.scroll = self.photos.scroll_to(i, self.logical_w, self.logical_h);
            return;
        }
        let contents = self.contents(state);
        let Some(t) = contents.find(to).filter(|t| t.scrolls) else { return };
        let scroll = if self.tab == Tab::Settings { &mut self.settings.scroll } else { &mut self.free.scroll };
        *scroll = nav::scroll_to_show(*scroll, t.rect, self.logical_h);
        self.clamp_scrolls();
    }

    /// Does the same as a click, with the keyboard or from a screen reader.
    pub(super) fn press(&mut self, hit: Hit, state: &UiState) -> Option<Action> {
        let (tab, was) = (self.tab, self.contents(state).find(hit).map(|t| t.rect));
        let action = self.click(hit, state);
        let to = if self.tab != tab {
            Hit::Tab(self.tab)
        } else {
            // Pressing it may have replaced it (for example, a year by its months).
            let now = self.contents(state);
            let gone = now.find(hit).is_none();
            was.filter(|_| gone).and_then(|r| now.nearest(r)).unwrap_or(hit)
        };
        if self.settings.open_dropdown.is_none() && !self.free.order_dropdown_open {
            self.set_focus(to, state);
        } else {
            self.focus = Some(to);
            self.focus_shown = true;
        }
        action
    }

    /// A screen reader asked for something: `answer` must be called.
    pub fn asked(&self) -> bool {
        self.access.pending()
    }

    /// Does what the screen reader asked for.
    pub fn answer(&mut self, state: &UiState) -> Option<Action> {
        let (id, ask) = self.access.next()?;
        let hit = self.contents(state).targets.iter().map(|t| t.hit).find(|h| id_of(format!("{h:?}")) == id)?;
        match ask {
            Ask::Press => return self.press(hit, state),
            Ask::Focus => self.set_focus(hit, state),
            Ask::Show => {
                self.bring_into_view(hit, state);
                self.paint(state);
                self.blit();
            }
            Ask::Write(text) => {
                let text = text.chars().filter(|c| !c.is_control());
                if hit == Hit::PhotosSearch {
                    self.photos.search = text.take(60).collect();
                    self.photos_changed(state);
                } else if hit == Hit::SetPeriodsInput {
                    self.settings.periods_input = text.filter(|c| c.is_ascii_digit() || "-,. ".contains(*c)).take(120).collect();
                    self.settings.dirty = true;
                    self.paint(state);
                    self.blit();
                }
            }
        }
        None
    }
}
