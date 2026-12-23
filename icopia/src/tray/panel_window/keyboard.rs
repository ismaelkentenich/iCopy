//! Keyboard input.
use crate::platform;
use crate::tray::panel_gdi::{nav, Hit, Tab};
use crate::tray::state::UiState;
use super::{Action, Panel};
use tao::keyboard::Key;

impl Panel {
    /// A key was pressed. What moves the focus goes first; then whatever is being written in or is open; then scrolling.
    pub(super) fn key(&mut self, key: &Key, repeat: bool, state: &UiState) -> Option<Action> {
        if let Some(action) = self.navigation_key(key, repeat, state) {
            return action;
        }
        let (ctrl, alt) = (self.modifiers.control_key(), self.modifiers.alt_key());
        match self.tab {
            Tab::Photos if self.photos.focused => self.search_key(key, state),
            Tab::Photos if matches!(key, Key::ArrowUp | Key::ArrowDown | Key::PageUp | Key::PageDown | Key::Home | Key::End) => {
                self.gallery_key(key, state);
            }
            _ if *key == Key::Escape => self.escape(state),
            Tab::Settings if self.settings.open_dropdown.is_some() => self.setting_list_key(key, state),
            Tab::FreeSpace if self.free.order_dropdown_open => self.order_list_key(key, state),
            Tab::Settings if self.settings.periods_focused => return self.periods_key(key, state),
            Tab::Logs if ctrl && matches!(key, Key::Character(c) if c.eq_ignore_ascii_case("c")) => {
                self.copy_logs();
                self.paint(state);
                self.blit();
            }
            _ => {
                if !ctrl && !alt && self.scroll_by_key(key) {
                    self.paint(state);
                    self.blit();
                }
            }
        }
        None
    }

    /// Keys that move the focus or press what has it. `None`: the key means something else.
    fn navigation_key(&mut self, key: &Key, repeat: bool, state: &UiState) -> Option<Option<Action>> {
        let menu = self.settings.open_dropdown.is_some() || self.free.order_dropdown_open;
        if *key == Key::Tab && !self.modifiers.alt_key() {
            self.settings.open_dropdown = None;
            self.free.order_dropdown_open = false;
            let back = self.modifiers.shift_key();
            if self.modifiers.control_key() {
                self.switch_to_tab(nav::next_tab(self.tab, !back), state);
                self.set_focus(Hit::Tab(self.tab), state);
            } else if let Some(to) = self.contents(state).next(self.tab, self.focus, back) {
                self.set_focus(to, state);
            }
            return Some(None);
        }
        if menu || self.typing() || !self.focus_shown || self.modifiers.control_key() || self.modifiers.alt_key() {
            return None;
        }
        let focus = self.focus?;
        let (dx, dy) = match key {
            Key::Enter | Key::Space if repeat => return Some(None),
            Key::Enter | Key::Space => return Some(self.press(focus, state)),
            Key::ArrowLeft => (-1, 0),
            Key::ArrowRight => (1, 0),
            Key::ArrowUp => (0, -1),
            Key::ArrowDown => (0, 1),
            _ => return None,
        };
        let to = match focus {
            Hit::Tab(_) if dy != 0 => {
                self.switch_to_tab(nav::next_tab(self.tab, dy > 0), state);
                Hit::Tab(self.tab)
            }
            Hit::Photo(i) => Hit::Photo(self.photos.neighbor(i, dx, dy, self.logical_w, self.logical_h)),
            _ => return None,
        };
        self.set_focus(to, state);
        Some(None)
    }

    /// Writing in the search of Photos.
    fn search_key(&mut self, key: &Key, state: &UiState) {
        match key {
            Key::Escape | Key::Enter => {
                self.photos.focused = false;
                self.paint(state);
                self.blit();
            }
            Key::Backspace if self.photos.search.pop().is_some() => self.photos_changed(state),
            key => {
                let typed = match key {
                    Key::Space => Some(" ".to_string()),
                    Key::Character(c) if self.modifiers.control_key() && c.eq_ignore_ascii_case("v") => platform::read_clipboard(),
                    Key::Character(c) if !self.modifiers.control_key() => Some(c.to_string()),
                    _ => None,
                };
                if let Some(text) = typed {
                    let room = 60usize.saturating_sub(self.photos.search.chars().count());
                    self.photos.search.extend(text.chars().filter(|c| !c.is_control()).take(room));
                    self.photos_changed(state);
                }
            }
        }
    }

    /// Scrolling the photos.
    fn gallery_key(&mut self, key: &Key, state: &UiState) {
        let page = (self.logical_h - 180).max(160);
        let now = self.photos.scroll;
        self.scroll_photos(
            match *key {
                Key::ArrowUp => now - 60,
                Key::ArrowDown => now + 60,
                Key::PageUp => now - page,
                Key::PageDown => now + page,
                Key::Home => 0,
                _ => i32::MAX,
            },
            state,
        );
    }

    /// Closes the open list, or else the window.
    fn escape(&mut self, state: &UiState) {
        if self.settings.open_dropdown.take().is_some()
            || std::mem::replace(&mut self.free.order_dropdown_open, false)
        {
            self.hover = self.hit();
            self.paint(state);
            self.blit();
        } else {
            self.hide();
        }
    }

    /// A list of options of Settings is open.
    fn setting_list_key(&mut self, key: &Key, state: &UiState) {
        if let Some(sel) = self.settings.open_dropdown {
            let count = sel.options().len();
            let cur = sel.selected_index(&self.settings);
            match key {
                Key::ArrowUp if count > 0 => {
                    sel.apply((cur + count - 1) % count, &mut self.settings);
                    self.settings.dirty = true;
                    self.paint(state);
                    self.blit();
                }
                Key::ArrowDown if count > 0 => {
                    sel.apply((cur + 1) % count, &mut self.settings);
                    self.settings.dirty = true;
                    self.paint(state);
                    self.blit();
                }
                Key::Enter | Key::Space => {
                    self.settings.open_dropdown = None;
                    self.hover = self.hit();
                    self.paint(state);
                    self.blit();
                }
                _ => {}
            }
        }
    }

    /// The list of "Free up space" is open.
    fn order_list_key(&mut self, key: &Key, state: &UiState) {
        match key {
            Key::ArrowUp | Key::ArrowDown => {
                self.free.quick_largest_first = !self.free.quick_largest_first;
                self.paint(state);
                self.blit();
            }
            Key::Enter | Key::Space => {
                self.free.order_dropdown_open = false;
                self.hover = self.hit();
                self.paint(state);
                self.blit();
            }
            _ => {}
        }
    }

    /// Writing the periods to save.
    fn periods_key(&mut self, key: &Key, state: &UiState) -> Option<Action> {
        match key {
            Key::Backspace => {
                self.settings.periods_input.pop();
                self.settings.dirty = true;
                self.paint(state);
                self.blit();
            }
            Key::Enter => {
                self.settings.periods_focused = false;
                if self.save_settings() {
                    self.paint(state);
                    self.blit();
                    return Some(Action::SettingsChanged);
                }
                self.paint(state);
                self.blit();
            }
            Key::Character(c)
                if self.modifiers.control_key() && c.eq_ignore_ascii_case("v") =>
            {
                if let Some(clip) = platform::read_clipboard() {
                    for ch in clip.chars() {
                        if self.settings.periods_input.len() < 120
                            && (ch.is_ascii_digit() || matches!(ch, '-' | ',' | '.' | ' '))
                        {
                            self.settings.periods_input.push(ch);
                        }
                    }
                    self.settings.dirty = true;
                    self.paint(state);
                    self.blit();
                }
            }
            Key::Character(s)
                if !self.modifiers.control_key() && !self.modifiers.alt_key() =>
            {
                for ch in s.chars() {
                    if self.settings.periods_input.len() < 120
                        && (ch.is_ascii_digit() || matches!(ch, '-' | ',' | '.' | ' '))
                    {
                        self.settings.periods_input.push(ch);
                    }
                }
                self.settings.dirty = true;
                self.paint(state);
                self.blit();
            }
            _ => {}
        }
        None
    }
}
