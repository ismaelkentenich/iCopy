//! "Free up iCloud space" wizard window: standard (with title bar), centered,
//! light or dark theme, mouse and keyboard support, adapts to its size. Work runs on the engine thread.
use crate::i18n::{t, T};
use crate::tray::access::{id_of, Access, Ask};
use crate::tray::panel_gdi::{self, Canvas};
use crate::tray::panel_window::bring_to_front;
use crate::tray::taskbar_progress::{self, TaskbarState};
use crate::tray::wizard::{Action, Control, ReviewState, Step, Wizard, HEIGHT, WIDTH};
use crate::tray::window_fit;
use crate::tray::wizard_gdi;
use std::time::{Duration, Instant};
use tao::dpi::{LogicalSize, PhysicalSize};
use tao::event::{ElementState, MouseButton, WindowEvent};
use tao::event_loop::EventLoopWindowTarget;
use tao::keyboard::KeyCode;
use tao::platform::windows::WindowExtWindows;
use tao::window::{Window, WindowBuilder, WindowId};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi as gdi;

pub struct WizardWindow {
    /// Before the window, so that it is closed first.
    access: Access,
    window: Window,
    canvas: Option<Canvas>,
    scale: f32,
    dark: bool,
    pub model: Wizard,
    /// Already placed on the screen once: from then on it keeps the size chosen by the user.
    placed: bool,
    t0: Instant,
    cursor: (f64, f64),
    shift: bool,
    /// Key (Space or Enter) holding down the free-up button.
    hold_key: Option<KeyCode>,
}

fn hwnd(v: &Window) -> HWND {
    v.hwnd() as HWND
}

/// Title bar and Alt+Tab/taskbar icons from the .exe resource, at the exact
/// window DPI size (otherwise Windows uses a generic icon).
fn set_icons(v: HWND) {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    unsafe {
        let dpi = GetDpiForWindow(v).max(96);
        for (kind, metric) in [(wm::ICON_SMALL, wm::SM_CXSMICON), (wm::ICON_BIG, wm::SM_CXICON)] {
            let side = GetSystemMetricsForDpi(metric, dpi);
            let icon = wm::LoadImageW(GetModuleHandleW(std::ptr::null()), 1 as _, wm::IMAGE_ICON, side, side, 0);
            if !icon.is_null() {
                let old = wm::SendMessageW(v, wm::WM_SETICON, kind as usize, icon as isize);
                if old != 0 {
                    wm::DestroyIcon(old as _);
                }
            }
        }
    }
}

impl WizardWindow {
    pub fn new<E>(target: &EventLoopWindowTarget<E>, model: Wizard) -> WizardWindow {
        let window = WindowBuilder::new()
            .with_title(t(T::AsVentana))
                        .with_visible(false)
            .with_inner_size(LogicalSize::new(WIDTH as f64, HEIGHT as f64))
            .build(target)
            .expect("wizard window");
        set_icons(hwnd(&window));
        WizardWindow { access: Access::new(window.hwnd()), window, canvas: None, scale: 1.0, dark: false, model, placed: false, t0: Instant::now(), cursor: (-1.0, -1.0), shift: false, hold_key: None }
    }

    pub fn id(&self) -> WindowId {
        self.window.id()
    }

    pub fn is_visible(&self) -> bool {
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd(&self.window)) != 0 }
    }

    fn seconds(&self) -> f64 {
        self.t0.elapsed().as_secs_f64()
    }

    /// Dark title bar if Windows uses dark theme.
    fn apply_theme(&mut self) {
        self.dark = panel_gdi::dark_theme();
        unsafe {
            use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
            const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
            let yes: i32 = self.dark as i32;
            DwmSetWindowAttribute(hwnd(&self.window), DWMWA_USE_IMMERSIVE_DARK_MODE, &yes as *const _ as _, 4);
        }
    }

    /// Shows the window with focus, centered on the monitor where the mouse is and inside its usable area.
    pub fn show(&mut self) {
        self.apply_theme();
        self.update_title();
        unsafe {
            use windows_sys::Win32::UI::WindowsAndMessaging as wm;
            let v = hwnd(&self.window);
            if !self.is_visible() && wm::IsZoomed(v) == 0 && wm::IsIconic(v) == 0 {
                self.update_min_size();
                window_fit::place(v, if self.placed { self.inner_size() } else { (WIDTH, HEIGHT) });
                self.placed = true;
            }
            wm::ShowWindow(v, if wm::IsIconic(v) != 0 { wm::SW_RESTORE } else { wm::SW_SHOW });
            bring_to_front(v);
        }
        self.refresh();
    }

    /// Inside of the window in 96 dpi pixels.
    fn inner_size(&self) -> (i32, i32) {
        let (s, scale) = (self.window.inner_size(), window_fit::screen_scale(hwnd(&self.window)));
        ((s.width as f32 / scale).round() as i32, (s.height as f32 / scale).round() as i32)
    }

    fn update_min_size(&self) {
        let (w, h) = window_fit::min_size(window_fit::screen_scale(hwnd(&self.window)), (WIDTH, HEIGHT));
        self.window.set_min_inner_size(Some(PhysicalSize::new(w, h)));
    }

    pub fn hide(&mut self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
        unsafe { ShowWindow(hwnd(&self.window), SW_HIDE) };
        taskbar_progress::set_progress(hwnd(&self.window), TaskbarState::None, 0, 0);
        self.model.release_hold();
        self.hold_key = None;
    }

    /// Title includes the step (read by screen readers when changing steps).
    fn update_title(&self) {
        self.window.set_title(&format!("{} — {}", t(T::AsVentana), self.model.step.name()));
    }

    /// How often to repaint: fast while something is animating.
    pub fn interval(&self) -> Duration {
        let animating = self.model.hold.is_pressed()
            || self.model.step == Step::Review && self.model.review == ReviewState::InProgress
            || self.model.step == Step::Running;
        if animating {
            Duration::from_millis(33)
        } else {
            Duration::from_millis(500)
        }
    }

    /// Advances time (the hold button). Returns an action when completed.
    pub fn tick(&mut self) -> Option<Action> {
        let step = self.model.step;
        let r = self.model.tick(self.seconds());
        if self.model.step != step {
            self.update_title();
        }
        r
    }

    pub fn refresh(&mut self) {
        if !self.is_visible() {
            return;
        }
        let v = hwnd(&self.window);
        let (w, h) = unsafe {
            let mut r = std::mem::zeroed();
            windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect(v, &mut r);
            (r.right, r.bottom)
        };
        if w <= 0 || h <= 0 {
            return;
        }
        self.scale = window_fit::content_scale(window_fit::screen_scale(v), (w, h), (WIDTH, HEIGHT));
        self.model.size = ((w as f32 / self.scale).round() as i32, (h as f32 / self.scale).round() as i32);
        if self.canvas.as_ref().is_none_or(|l| l.width != w || l.height != h) {
            self.canvas = Some(Canvas::new(w, h));
        }
        let l = self.canvas.as_mut().expect("canvas");
        wizard_gdi::paint(l, &self.model, self.dark, self.scale, self.t0.elapsed().as_secs_f64(), chrono::Utc::now().timestamp());
        if self.access.active() {
            let items = wizard_gdi::items(&self.model, self.scale, chrono::Utc::now().timestamp());
            let title = format!("{} — {}", t(T::AsVentana), self.model.step.name());
            self.access.update(&title, &items, self.model.focus.map(|c| id_of(format!("{c:?}"))), self.scale);
        }
        // Update Windows taskbar button progress overlay.
        match self.model.step {
            Step::Review if self.model.review == ReviewState::InProgress => {
                if let Some(pr) = &self.model.progress {
                    if pr.total > 0 {
                        taskbar_progress::set_progress(v, TaskbarState::Normal, pr.done, pr.total);
                    } else {
                        taskbar_progress::set_progress(v, TaskbarState::Indeterminate, 0, 0);
                    }
                } else {
                    taskbar_progress::set_progress(v, TaskbarState::Indeterminate, 0, 0);
                }
            }
            Step::Running => {
                if let Some(pr) = &self.model.progress {
                    let st = if pr.paused || pr.wait_until.is_some() { TaskbarState::Paused } else { TaskbarState::Normal };
                    if pr.total > 0 {
                        taskbar_progress::set_progress(v, st, pr.done, pr.total);
                    } else {
                        taskbar_progress::set_progress(v, TaskbarState::Indeterminate, 0, 0);
                    }
                } else {
                    taskbar_progress::set_progress(v, TaskbarState::Indeterminate, 0, 0);
                }
            }
            _ => taskbar_progress::set_progress(v, TaskbarState::None, 0, 0),
        }
        unsafe {
            let dc = gdi::GetDC(v);
            gdi::BitBlt(dc, 0, 0, l.width, l.height, l.dc(), 0, 0, gdi::SRCCOPY);
            gdi::ReleaseDC(v, dc);
        }
    }

    fn activate(&mut self, c: Control) -> Option<Action> {
        let step = self.model.step;
        let r = self.model.activate(c);
        if self.model.step != step {
            self.update_title();
        }
        r
    }

    /// Does what a screen reader asked for, if anything. It cannot press the button that frees up space:
    /// that one is always held down by a person.
    pub fn answer(&mut self) -> Option<Action> {
        let (id, ask) = self.access.next()?;
        let c = self.model.controls().into_iter().map(|(c, _)| c).find(|c| id_of(format!("{c:?}")) == id)?;
        if !self.model.enabled(c) {
            return None;
        }
        self.model.focus = Some(c);
        (ask == Ask::Press && c != Control::Hold).then(|| self.activate(c))?
    }

    /// Handles a window event. Returns what to request from the tray.
    pub fn event(&mut self, e: &WindowEvent) -> Option<Action> {
        let action = match e {
            WindowEvent::CloseRequested => Some(Action::Close),
            WindowEvent::ScaleFactorChanged { .. } => {
                set_icons(hwnd(&self.window));
                self.update_min_size();
                None
            }
            // Nor does the hold go on if what is being pressed moves.
            WindowEvent::Focused(false) | WindowEvent::Resized(_) => {
                self.model.release_hold();
                self.hold_key = None;
                None
            }
            WindowEvent::ModifiersChanged(m) => {
                self.shift = m.shift_key();
                None
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x / self.scale as f64, position.y / self.scale as f64);
                let h = self.model.control_at(self.cursor.0, self.cursor.1).filter(|&c| self.model.enabled(c));
                if h != self.model.hover {
                    self.model.hover = h;
                }
                self.model.hover_step = self.model.step_nav_at(self.cursor.0, self.cursor.1);
                None
            }
            WindowEvent::CursorLeft { .. } => {
                self.model.hover = None;
                self.model.hover_step = None;
                if self.hold_key.is_none() {
                    self.model.release_hold();
                }
                None
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                let c = self.model.control_at(self.cursor.0, self.cursor.1);
                self.model.pressed = c;
                if c == Some(Control::Hold) {
                    self.model.focus = c;
                    let t = self.seconds();
                    self.model.press_hold(t);
                }
                None
            }
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } => {
                let released = self.model.control_at(self.cursor.0, self.cursor.1);
                match self.model.pressed.take() {
                    Some(Control::Hold) => {
                        self.model.release_hold();
                        None
                    }
                    Some(c) if Some(c) == released => self.activate(c),
                    None => {
                        if let Some(target_step) = self.model.step_nav_at(self.cursor.0, self.cursor.1) {
                            let prev = self.model.step;
                            let act = self.model.navigate_back_to(target_step);
                            if self.model.step != prev {
                                self.update_title();
                            }
                            act
                        } else {
                            None
                        }
                    }
                    _ => None,
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                // By logical key: an arrow without the "extended" flag (e.g. sent by
                // another program) arrives as a numpad key.
                use tao::keyboard::Key;
                let key = event.physical_key;
                let pressed = event.state == ElementState::Pressed;
                let activate = matches!(event.logical_key, Key::Space | Key::Enter);
                match &event.logical_key {
                    _ if !pressed => {
                        if Some(key) == self.hold_key {
                            self.hold_key = None;
                            self.model.release_hold();
                        }
                        None
                    }
                    Key::Tab => {
                        self.model.move_focus(self.shift);
                        None
                    }
                    Key::ArrowLeft => {
                        self.model.arrow(-1, 0);
                        None
                    }
                    Key::ArrowRight => {
                        self.model.arrow(1, 0);
                        None
                    }
                    Key::ArrowUp => {
                        self.model.arrow(0, -1);
                        None
                    }
                    Key::ArrowDown => {
                        self.model.arrow(0, 1);
                        None
                    }
                    Key::Escape if !event.repeat => Some(Action::Close),
                    _ if activate && self.model.focus == Some(Control::Hold) => {
                        if !event.repeat {
                            self.hold_key = Some(key);
                            let t = self.seconds();
                            self.model.press_hold(t);
                        }
                        None
                    }
                    _ if activate && !event.repeat => {
                        // Enter without focus: the footer's primary button.
                        let enter = event.logical_key == Key::Enter;
                        let c = self.model.focus.or(enter.then_some(Control::Primary));
                        c.and_then(|c| self.activate(c))
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        self.refresh();
        action
    }
}
