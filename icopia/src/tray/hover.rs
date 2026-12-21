//! Open the panel when hovering over the tray icon (pure logic, with times in seconds
//! for testability).
//!
//! - After `OPEN_DELAY` seconds with the mouse over the icon, the panel opens (without stealing focus).
//! - When opened this way (unpinned), it closes `CLOSE_DELAY` seconds after the mouse leaves the
//!   panel. Being over the icon only keeps it open if the icon reported activity recently (less than
//!   `RECENT_ICON`): in Windows 11's hidden icons flyout its position and leave events are
//!   unreliable, so when in doubt it closes.
//! - Safety: when unpinned, it closes if the mouse has not passed over the panel for `SAFETY_TIMEOUT`
//!   seconds, no matter what.
//! - A click (on the icon or inside) pins it: then it only closes on an outside click, losing focus,
//!   pressing Esc, or clicking the icon again.

pub const OPEN_DELAY: f64 = 0.4;
pub const CLOSE_DELAY: f64 = 0.6;
pub const RECENT_ICON: f64 = 0.3;
pub const SAFETY_TIMEOUT: f64 = 1.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Open without activating the window.
    Open,
    Close,
}

/// Where the cursor is right now (measured by the tray on each tick, ~50 ms).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cursor {
    /// Inside the panel rectangle.
    pub on_panel: bool,
    /// Inside the icon rectangle, and that rectangle appears valid (non-empty, on screen).
    pub on_icon: bool,
}

#[derive(Debug, Default)]
pub struct Hover {
    open: bool,
    pinned: bool,
    /// Since when the mouse has been over the icon while the panel is closed.
    entered: Option<f64>,
    /// Last notice from the icon (enter/move).
    icon_notice: Option<f64>,
    /// Since when the mouse has been outside (while the panel is open and unpinned).
    left: Option<f64>,
    /// Last time the mouse was over the panel (or when it opened).
    seen_on_panel: f64,
}

impl Hover {
    /// The icon reports that the mouse entered or moved over it.
    pub fn icon_notice(&mut self, t: f64) {
        self.icon_notice = Some(t);
        if !self.open && self.entered.is_none() {
            self.entered = Some(t);
        }
    }

    /// The icon reports that the mouse left (does not always arrive).
    pub fn icon_left(&mut self) {
        self.entered = None;
        self.icon_notice = None;
    }

    /// The panel was opened or pinned with a click (or gained focus).
    pub fn pin(&mut self) {
        self.open = true;
        self.pinned = true;
        self.entered = None;
        self.left = None;
    }

    /// The panel was closed for any reason (focus, Esc, click, action).
    pub fn closed(&mut self) {
        self.open = false;
        self.pinned = false;
        self.entered = None;
        self.left = None;
    }

    pub fn is_pinned(&self) -> bool {
        self.pinned
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Called frequently (every ~50 ms while needed); returns whether to open or close.
    pub fn tick(&mut self, t: f64, c: Cursor) -> Option<Action> {
        if !self.open {
            if !c.on_icon {
                // Without the cursor over a valid icon it does not open (and entry is forgotten).
                self.entered = None;
                return None;
            }
            if self.entered.is_some_and(|e| t - e >= OPEN_DELAY) {
                self.open = true;
                self.entered = None;
                self.left = None;
                self.seen_on_panel = t;
                return Some(Action::Open);
            }
            return None;
        }
        if self.pinned {
            return None;
        }
        if c.on_panel {
            self.seen_on_panel = t;
        }
        let reliable_icon = c.on_icon && self.icon_notice.is_some_and(|a| t - a <= RECENT_ICON);
        if c.on_panel || reliable_icon {
            self.left = None;
        } else if self.left.is_none() {
            self.left = Some(t);
        }
        if self.left.is_some_and(|s| t - s >= CLOSE_DELAY) || t - self.seen_on_panel >= SAFETY_TIMEOUT {
            self.closed();
            return Some(Action::Close);
        }
        None
    }

    /// Should the cursor be polled frequently?
    pub fn is_pending(&self) -> bool {
        self.entered.is_some() || self.open && !self.pinned
    }
}

/// Rectangle in screen pixels (x1/y1 excluded).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Rect {
    pub fn contains(&self, (x, y): (i32, i32)) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }
}

/// Does a click at `point` close the panel? Outside the panel yes; on the icon no (that click toggles).
pub fn click_outside(point: (i32, i32), panel: Rect, icon: Option<Rect>) -> bool {
    !panel.contains(point) && !icon.is_some_and(|r| r.contains(point))
}

/// Detects a click outside the panel (to close it even if it never had focus).
/// Clicks on the tray icon do not count: those are handled by the icon itself (toggle).
#[derive(Debug, Default)]
pub struct ClickWatcher {
    pressed: bool,
}

impl ClickWatcher {
    /// When opening the panel: a button that was already held down does not count as a new click.
    pub fn reset(&mut self, pressed: bool) {
        self.pressed = pressed;
    }

    /// `pressed`: some mouse button is down right now. Returns `true` if the panel should close.
    pub fn update(&mut self, pressed: bool, cursor: (i32, i32), panel: Rect, icon: Option<Rect>) -> bool {
        let new_click = pressed && !self.pressed;
        self.pressed = pressed;
        new_click && click_outside(cursor, panel, icon)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUTSIDE: Cursor = Cursor { on_panel: false, on_icon: false };
    const ICON: Cursor = Cursor { on_panel: false, on_icon: true };
    const PANEL: Cursor = Cursor { on_panel: true, on_icon: false };

    #[test]
    fn opens_after_delay_on_icon_and_not_if_just_passing() {
        let mut h = Hover::default();
        h.icon_notice(0.0);
        assert_eq!(h.tick(0.2, ICON), None);
        assert_eq!(h.tick(0.3, OUTSIDE), None, "left too early");
        assert_eq!(h.tick(1.0, ICON), None, "without new icon notice it does not count");
        h.icon_notice(2.0);
        assert_eq!(h.tick(2.3, ICON), None);
        assert_eq!(h.tick(2.41, ICON), Some(Action::Open));
        assert!(h.is_open());
    }

    #[test]
    fn does_not_open_if_icon_rect_is_invalid() {
        // Icon notice arrived but cursor is not in a valid rectangle (e.g. hidden icons flyout
        // already closed): does not open.
        let mut h = Hover::default();
        h.icon_notice(0.0);
        assert_eq!(h.tick(0.5, OUTSIDE), None);
        assert_eq!(h.tick(1.0, OUTSIDE), None);
        assert!(!h.is_open());
    }

    fn opened_at(t: f64) -> Hover {
        let mut h = Hover::default();
        h.icon_notice(t - 0.5);
        assert_eq!(h.tick(t, ICON), Some(Action::Open));
        h
    }

    #[test]
    fn closes_when_leaving_panel() {
        let mut h = opened_at(1.0);
        h.icon_notice(1.1);
        assert_eq!(h.tick(1.2, ICON), None);
        assert_eq!(h.tick(1.4, PANEL), None);
        assert_eq!(h.tick(3.0, PANEL), None, "stays open while cursor is over it");
        assert_eq!(h.tick(3.1, OUTSIDE), None);
        assert_eq!(h.tick(3.5, OUTSIDE), None);
        assert_eq!(h.tick(3.71, OUTSIDE), Some(Action::Close));
        assert!(!h.is_open());
    }

    #[test]
    fn stale_icon_rect_does_not_keep_it_open() {
        // Cursor "is" inside icon rect, but icon has not reported recently
        // (hidden icons flyout closed, stale rect): closes anyway.
        let mut h = opened_at(1.0);
        h.icon_notice(1.0);
        assert_eq!(h.tick(1.2, PANEL), None);
        assert_eq!(h.tick(1.5, ICON), None);
        assert_eq!(h.tick(2.0, ICON), None);
        assert_eq!(h.tick(2.11, ICON), Some(Action::Close));
    }

    #[test]
    fn safety_timeout_closes_even_if_icon_keeps_reporting() {
        let mut h = opened_at(1.0);
        let mut t = 1.0;
        let mut action = None;
        while action.is_none() && t < 5.0 {
            t += 0.05;
            h.icon_notice(t);
            action = h.tick(t, ICON);
        }
        assert_eq!(action, Some(Action::Close));
        assert!((t - (1.0 + SAFETY_TIMEOUT)).abs() < 0.06, "closed at {t}");
    }

    #[test]
    fn pinned_does_not_auto_close_and_reopens_with_delay() {
        let mut h = opened_at(1.0);
        h.pin();
        assert_eq!(h.tick(10.0, OUTSIDE), None);
        assert!(h.is_open() && !h.is_pending());
        h.closed();
        h.icon_notice(20.0);
        assert_eq!(h.tick(20.1, ICON), None);
        assert_eq!(h.tick(20.5, ICON), Some(Action::Open));
    }

    #[test]
    fn click_outside_closes_and_inside_or_on_icon_does_not() {
        let panel = Rect { x0: 100, y0: 100, x1: 400, y1: 500 };
        let icon = Some(Rect { x0: 450, y0: 520, x1: 480, y1: 550 });
        let mut v = ClickWatcher::default();
        // Button released: nothing.
        assert!(!v.update(false, (10, 10), panel, icon));
        // Pressing inside panel does not close; holding and dragging outside does not either (not a new click).
        assert!(!v.update(true, (200, 200), panel, icon));
        assert!(!v.update(true, (10, 10), panel, icon));
        assert!(!v.update(false, (10, 10), panel, icon));
        // Click on icon: handled by the icon (toggles), not this.
        assert!(!v.update(true, (460, 530), panel, icon));
        assert!(!v.update(false, (460, 530), panel, icon));
        // Click outside both: closes, once per press.
        assert!(v.update(true, (10, 10), panel, icon));
        assert!(!v.update(true, (10, 10), panel, icon));
        // Edge: x1/y1 are outside.
        assert!(!v.update(false, (400, 200), panel, icon));
        assert!(v.update(true, (400, 200), panel, icon));
    }

    #[test]
    fn hook_click_outside_inside_and_on_icon() {
        let panel = Rect { x0: 100, y0: 100, x1: 400, y1: 500 };
        let icon = Some(Rect { x0: 450, y0: 520, x1: 480, y1: 550 });
        assert!(click_outside((10, 10), panel, icon));
        assert!(!click_outside((150, 150), panel, icon));
        assert!(!click_outside((460, 530), panel, icon));
        assert!(click_outside((460, 530), panel, None), "without valid icon, anything outside closes");
    }

    #[test]
    fn button_already_pressed_on_open_does_not_count() {
        let panel = Rect { x0: 0, y0: 0, x1: 10, y1: 10 };
        let mut v = ClickWatcher::default();
        v.reset(true);
        assert!(!v.update(true, (50, 50), panel, None));
        assert!(!v.update(false, (50, 50), panel, None));
        assert!(v.update(true, (50, 50), panel, None));
    }
}
