//! "Free up iCloud space" wizard window: standard (with title bar), centered,
//! light or dark theme, mouse and keyboard support. Work runs on the engine thread.
use crate::i18n::{t, T};
use crate::tray::panel_gdi::{self, Canvas};
use crate::tray::panel_window::bring_to_front;
use crate::tray::taskbar_progress::{self, TaskbarState};
use crate::tray::wizard::{Action, Control, ReviewState, Step, Wizard, HEIGHT, WIDTH};
use crate::tray::wizard_gdi;
use std::time::{Duration, Instant};
use tao::dpi::LogicalSize;
use tao::event::{ElementState, MouseButton, WindowEvent};
use tao::event_loop::EventLoopWindowTarget;
use tao::keyboard::KeyCode;
use tao::platform::windows::WindowExtWindows;
use tao::window::{Window, WindowBuilder, WindowId};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi as gdi;

pub struct WizardWindow {
    window: Window,
    canvas: Option<Canvas>,
    scale: f32,
    dark: bool,
    pub model: Wizard,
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
            .with_resizable(false)
            .with_maximizable(false)
            .with_visible(false)
            .with_inner_size(LogicalSize::new(WIDTH as f64, HEIGHT as f64))
            .build(target)
            .expect("wizard window");
        set_icons(hwnd(&window));
        WizardWindow { window, canvas: None, scale: 1.0, dark: false, model, t0: Instant::now(), cursor: (-1.0, -1.0), shift: false, hold_key: None }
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

    /// Shows the window centered on the monitor where the mouse is, with focus.
    pub fn show(&mut self) {
        self.apply_theme();
        self.update_title();
        unsafe {
            use windows_sys::Win32::Foundation::{POINT, RECT};
            use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForMonitor, MDT_EFFECTIVE_DPI};
            use windows_sys::Win32::UI::WindowsAndMessaging as wm;
            let v = hwnd(&self.window);
            if !self.is_visible() {
                let mut p = POINT { x: 0, y: 0 };
                wm::GetCursorPos(&mut p);
                let monitor = gdi::MonitorFromPoint(p, gdi::MONITOR_DEFAULTTOPRIMARY);
                let mut info: gdi::MONITORINFO = std::mem::zeroed();
                info.cbSize = std::mem::size_of::<gdi::MONITORINFO>() as u32;
                gdi::GetMonitorInfoW(monitor, &mut info);
                let (mut dx, mut dy) = (96u32, 96u32);
                GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
                let scale = dx as f32 / 96.0;
                let mut r = RECT { left: 0, top: 0, right: (WIDTH as f32 * scale).round() as i32, bottom: (HEIGHT as f32 * scale).round() as i32 };
                let style = wm::GetWindowLongW(v, wm::GWL_STYLE) as u32;
                let ex_style = wm::GetWindowLongW(v, wm::GWL_EXSTYLE) as u32;
                AdjustWindowRectExForDpi(&mut r, style, 0, ex_style, dx);
                let (w, h) = (r.right - r.left, r.bottom - r.top);
                let tr = info.rcWork;
                let x = tr.left + (tr.right - tr.left - w) / 2;
                let y = tr.top + (tr.bottom - tr.top - h) / 2;
                wm::SetWindowPos(v, std::ptr::null_mut(), x, y, w, h, wm::SWP_NOZORDER);
            }
            wm::ShowWindow(v, wm::SW_SHOWNORMAL);
            bring_to_front(v);
        }
        self.refresh();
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
            self.scale = windows_sys::Win32::UI::HiDpi::GetDpiForWindow(v).max(96) as f32 / 96.0;
            (r.right, r.bottom)
        };
        if w <= 0 || h <= 0 {
            return;
        }
        if self.canvas.as_ref().is_none_or(|l| l.width != w || l.height != h) {
            self.canvas = Some(Canvas::new(w, h));
        }
        let l = self.canvas.as_mut().expect("canvas");
        wizard_gdi::paint(l, &self.model, self.dark, self.scale, self.t0.elapsed().as_secs_f64(), chrono::Utc::now().timestamp());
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

    /// Handles a window event. Returns what to request from the tray.
    pub fn event(&mut self, e: &WindowEvent) -> Option<Action> {
        let action = match e {
            WindowEvent::CloseRequested => Some(Action::Close),
            WindowEvent::ScaleFactorChanged { .. } => {
                set_icons(hwnd(&self.window));
                None
            }
            WindowEvent::Focused(false) => {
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
