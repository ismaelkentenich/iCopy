//! Mouse input.
use crate::tray::panel_gdi::{self, Hit, Tab};
use crate::tray::state::UiState;
use super::{Action, Panel};
use tao::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};

impl Panel {
    pub(super) fn hit(&self) -> Option<Hit> {
        panel_gdi::hit_at(
            self.cursor.0,
            self.cursor.1,
            self.tab,
            self.footer,
            self.accounts.accounts.len(),
            self.accounts.active.is_some(),
            &self.free,
            &self.settings,
            &self.logs,
            self.logical_w,
            self.logical_h,
        )
        .or_else(|| {
            let (x, y) = self.cursor;
            (self.tab == Tab::Photos).then(|| panel_gdi::photos::hit_at(x, y, &self.photos, self.logical_w, self.logical_h))?
        })
    }

    /// The pointer moved, or a button or the wheel was used.
    pub(super) fn mouse(&mut self, e: &WindowEvent, state: &UiState) -> Option<Action> {
        match e {
            WindowEvent::MouseWheel { delta, .. } if self.tab == Tab::Photos => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y as f64 * 90.0,
                    MouseScrollDelta::PixelDelta(pos) => pos.y,
                    _ => 0.0,
                };
                self.scroll_photos(self.photos.scroll - dy.round() as i32, state);
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (
                    position.x / self.scale as f64,
                    position.y / self.scale as f64,
                );
                if self.dragging_scroll {
                    self.hover = Some(Hit::Scrollbar);
                    if self.scroll_to_y(self.cursor.1) {
                        self.paint(state);
                        self.blit();
                    }
                    return None;
                }
                let h = self.hit();
                if h != self.hover {
                    self.hover = h;
                    self.paint(state);
                    self.blit();
                }
            }
            WindowEvent::CursorLeft { .. } => {
                if !self.dragging_scroll && self.hover.take().is_some() {
                    self.paint(state);
                    self.blit();
                }
            }
            WindowEvent::MouseWheel { delta, .. } if self.tab == Tab::Settings => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y as f64 * 48.0,
                    MouseScrollDelta::PixelDelta(pos) => pos.y,
                    _ => 0.0,
                };
                if dy != 0.0 {
                    let closed = self.settings.open_dropdown.take().is_some();
                    let max_sc =
                        panel_gdi::settings_max_scroll(self.settings.use_periods, self.logical_h);
                    let next = (self.settings.scroll - dy.round() as i32).clamp(0, max_sc);
                    if next != self.settings.scroll || closed {
                        self.settings.scroll = next;
                        self.hover = self.hit();
                        self.paint(state);
                        self.blit();
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } if self.tab == Tab::FreeSpace => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y as f64 * 48.0,
                    MouseScrollDelta::PixelDelta(pos) => pos.y,
                    _ => 0.0,
                };
                if dy != 0.0 {
                    let closed = std::mem::replace(&mut self.free.order_dropdown_open, false);
                    let max_sc = panel_gdi::free_max_scroll_for(&self.free, self.logical_h);
                    let next = (self.free.scroll - dy.round() as i32).clamp(0, max_sc);
                    if next != self.free.scroll || closed {
                        self.free.scroll = next;
                        self.hover = self.hit();
                        self.paint(state);
                        self.blit();
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } if self.tab == Tab::Logs => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y as f64 * 3.0,
                    MouseScrollDelta::PixelDelta(pos) => pos.y / 17.0,
                    _ => 0.0,
                };
                if dy != 0.0 {
                    let visible = panel_gdi::logs_visible_lines(self.logical_h);
                    let max_scroll = self.logs.lines.len().saturating_sub(visible);
                    let step = dy.abs().round().max(1.0) as usize;
                    let next = if dy > 0.0 {
                        self.logs.scroll.saturating_add(step).min(max_scroll)
                    } else {
                        self.logs.scroll.saturating_sub(step)
                    };
                    if next != self.logs.scroll {
                        self.logs.scroll = next;
                        self.paint(state);
                        self.blit();
                    }
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                let h = self.hit();
                if h == Some(Hit::Scrollbar) {
                    self.dragging_scroll = true;
                    self.hover = Some(Hit::Scrollbar);
                    self.pressed = None;
                    if self.scroll_to_y(self.cursor.1) {
                        self.paint(state);
                        self.blit();
                    }
                } else {
                    self.pressed = h;
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => {
                if self.dragging_scroll {
                    self.dragging_scroll = false;
                    self.hover = self.hit();
                    self.paint(state);
                    self.blit();
                    return None;
                }
                let released = self.hit();
                if self.tab == Tab::Settings
                    && released != Some(Hit::SetPeriodsInput)
                    && self.settings.periods_focused
                {
                    self.settings.periods_focused = false;
                }
                if self.photos.focused && released != Some(Hit::PhotosSearch) {
                    self.photos.focused = false;
                    self.paint(state);
                    self.blit();
                }
                let clicked = self.pressed.take().filter(|&h| Some(h) == released)?;
                self.focus = Some(clicked);
                self.focus_shown = false;
                return self.click(clicked, state);
            }
            _ => {}
        }
        None
    }
}
