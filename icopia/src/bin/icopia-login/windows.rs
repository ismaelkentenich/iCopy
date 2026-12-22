//! Small window to sign in to iCloud (same as `icopia login`, without a console).
//! Exits with code 0 if the session is signed in; 1 if closed or cancelled.
use icopia::bridge::Bridge;
use icopia::config::{self, Config};
use icopia::i18n::{t, tf, T};
use icopia::login::{check_session, normalize_code, LoginFlow, SessionState, Step};
use native_windows_gui as nwg;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi as gdi;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

enum Command {
    /// Checks the saved session for this Apple ID.
    Check(String),
    SignIn { apple_id: String, password: String },
    Code(String),
}

enum Reply {
    Session(SessionState),
    Step(Step),
    Close,
}

/// Performs blocking bridge calls off the window thread.
fn worker(rx: Receiver<Command>, tx: Sender<Reply>, notice: nwg::NoticeSender) {
    let mut flow: Option<LoginFlow<Bridge>> = None;
    let mut apple_id = String::new();
    for cmd in rx {
        let mut step = match cmd {
            Command::Check(id) => {
                let r = match Bridge::start(&id, &config::session_dir(), &config::bridge_log()) {
                    Ok(mut p) => check_session(&mut p),
                    Err(e) => SessionState::Unknown(format!("{e:#}")),
                };
                let _ = tx.send(Reply::Session(r));
                notice.notice();
                continue;
            }
            Command::SignIn { apple_id: id, password } => {
                flow = None; // close previous bridge: Apple ID may have changed
                apple_id = id;
                match Bridge::start(&apple_id, &config::session_dir(), &config::bridge_log()) {
                    Ok(p) => {
                        let mut f = LoginFlow::new(p);
                        let step = f.sign_in(&password);
                        flow = Some(f);
                        step
                    }
                    Err(e) => Step::Retry(format!("{e:#}")),
                }
            }
            Command::Code(c) => match flow.as_mut() {
                Some(f) => f.verify(&c),
                None => Step::Failed(t(T::LogEmpezar).into()),
            },
        };
        if step == Step::Done {
            let saved = Config::load().and_then(|mut cfg| {
                cfg.add_account(&apple_id);
                cfg.save()
            });
            if let Err(e) = saved {
                step = Step::Failed(tf(T::LogNoGuardada, &[("e", &format!("{e:#}"))]));
            }
        }
        if matches!(step, Step::Done | Step::Failed(_)) {
            flow = None;
        }
        let done = step == Step::Done;
        let _ = tx.send(Reply::Step(step));
        notice.notice();
        if done {
            std::thread::sleep(Duration::from_millis(1500));
            let _ = tx.send(Reply::Close);
            notice.notice();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Stage {
    /// Checking whether the saved session is still valid.
    Checking,
    /// Saved session is valid: no password needed.
    AlreadySignedIn,
    #[default]
    Credentials,
    Code,
}

impl Stage {
    /// Stages without input fields use a shorter window.
    fn compact(self) -> bool {
        matches!(self, Stage::Checking | Stage::AlreadySignedIn)
    }
}

/// Color of the status line.
#[derive(Clone, Copy, Default)]
enum Tone {
    #[default]
    Info,
    Error,
    Success,
}

// Measurements in pixels at 96 dpi (8 px grid); scaled by monitor DPI.
const WIDTH: i32 = 400;
const MARGIN: i32 = 24;
const ICON_SIZE: i32 = 40;
const BAR_Y: i32 = 288; // start of bottom button bar
const BAR_COMPACT_Y: i32 = 128;
const BAR_HEIGHT: i32 = 64;
const BUTTON: (i32, i32) = (112, 32);

const WHITE: u32 = rgb(255, 255, 255);
const BAR_GRAY: u32 = rgb(243, 243, 243);
const LINE: u32 = rgb(229, 229, 229);
const TEXT_COLOR: u32 = rgb(26, 26, 26);
const TEXT_MUTED: u32 = rgb(96, 96, 96);
const RED: u32 = rgb(196, 43, 28);
const GREEN: u32 = rgb(15, 123, 15);

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

fn hwnd(h: &nwg::ControlHandle) -> HWND {
    h.hwnd().expect("windowed control") as HWND
}

/// Win32 static text. Unlike `nwg::Label`, wraps long text across lines
/// and lets the parent window pick its colors (`WM_CTLCOLORSTATIC`).
struct StaticText(HWND);

impl Default for StaticText {
    fn default() -> Self {
        StaticText(std::ptr::null_mut())
    }
}

impl StaticText {
    fn new(parent: HWND, text: &str) -> StaticText {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
        const SS_NOPREFIX: u32 = 0x80;
        let h = unsafe {
            wm::CreateWindowExW(
                0,
                class.as_ptr(),
                text.as_ptr(),
                wm::WS_CHILD | wm::WS_VISIBLE | SS_NOPREFIX,
                0,
                0,
                0,
                0,
                parent,
                std::ptr::null_mut(),
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            )
        };
        StaticText(h)
    }

    fn set_text(&self, text: &str) {
        let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
        unsafe { wm::SetWindowTextW(self.0, text.as_ptr()) };
    }

    fn set_visible(&self, yes: bool) {
        unsafe { wm::ShowWindow(self.0, if yes { wm::SW_SHOW } else { wm::SW_HIDE }) };
    }

    fn set_font(&self, font: &nwg::Font) {
        unsafe { wm::SendMessageW(self.0, wm::WM_SETFONT, font.handle as usize, 1) };
    }
}

#[derive(Default)]
struct Ui {
    window: nwg::Window,
    title: StaticText,
    subtitle: StaticText,
    l_id: StaticText,
    t_id: nwg::TextInput,
    l_pw: StaticText,
    t_pw: nwg::TextInput,
    l_code: StaticText,
    t_code: nwg::TextInput,
    status: StaticText,
    b_cancel: nwg::Button,
    b_sign_in: nwg::Button,
    b_verify: nwg::Button,
    b_switch: nwg::Button,
    b_close: nwg::Button,
    notice: nwg::Notice,
    // Visual state
    stage: Cell<Stage>,
    dpi: Cell<u32>,
    tone: Cell<Tone>,
    fonts: RefCell<Option<(nwg::Font, nwg::Font)>>,
    icon: Cell<isize>, // header HICON
}

impl Ui {
    fn show_stage(&self, e: Stage) {
        let height_changed = e.compact() != self.stage.get().compact();
        let (cred, code) = (e == Stage::Credentials, e == Stage::Code);
        let (title, subtitle) = match e {
            Stage::Checking => (t(T::LogComprobando).to_string(), tf(T::LogComprobandoSub, &[("id", &self.t_id.text().trim())])),
            Stage::AlreadySignedIn => (t(T::LogYa).to_string(), tf(T::LogYaSub, &[("id", &self.t_id.text().trim())])),
            Stage::Credentials => (t(T::LogTitulo).to_string(), t(T::LogSubCred).to_string()),
            Stage::Code => (t(T::LogTitulo).to_string(), t(T::LogSubCodigo).to_string()),
        };
        self.title.set_text(&title);
        self.subtitle.set_text(&subtitle);
        for c in [&self.l_id, &self.l_pw] {
            c.set_visible(cred);
        }
        for c in [&self.t_id, &self.t_pw] {
            c.set_visible(cred);
        }
        self.b_sign_in.set_visible(cred);
        self.l_code.set_visible(code);
        self.t_code.set_visible(code);
        self.b_verify.set_visible(code);
        self.b_cancel.set_visible(e != Stage::AlreadySignedIn);
        self.b_switch.set_visible(e == Stage::AlreadySignedIn);
        self.b_close.set_visible(e == Stage::AlreadySignedIn);
        self.status.set_visible(!e.compact());
        self.stage.set(e);
        self.place(self.status.0, self.status_rect());
        self.place(self.subtitle.0, self.subtitle_rect());
        self.place_buttons();
        if height_changed {
            self.size_and_center();
        }
        unsafe { gdi::InvalidateRect(hwnd(&self.window.handle), std::ptr::null(), 1) };
    }

    fn bar_y(&self) -> i32 {
        if self.stage.get().compact() {
            BAR_COMPACT_Y
        } else {
            BAR_Y
        }
    }

    /// Bottom bar buttons: primary on the right, secondary to its left.
    fn place_buttons(&self) {
        let (bw, bh) = BUTTON;
        let by = self.bar_y() + (BAR_HEIGHT - bh) / 2;
        let primary_x = WIDTH - MARGIN - bw;
        let switch_w = 144;
        for (b, rect) in [
            (&self.b_cancel, (primary_x - 8 - bw, by, bw, bh)),
            (&self.b_sign_in, (primary_x, by, bw, bh)),
            (&self.b_verify, (primary_x, by, bw, bh)),
            (&self.b_close, (primary_x, by, bw, bh)),
            (&self.b_switch, (primary_x - 8 - switch_w, by, switch_w, bh)),
        ] {
            self.place(hwnd(&b.handle), rect);
        }
    }

    fn set_enabled(&self, yes: bool) {
        for t in [&self.t_id, &self.t_pw, &self.t_code] {
            t.set_enabled(yes);
        }
        self.b_sign_in.set_enabled(yes);
        self.b_verify.set_enabled(yes);
    }

    fn notify(&self, tone: Tone, text: &str) {
        self.tone.set(tone);
        self.status.set_text(text);
    }

    fn scale(&self, v: i32) -> i32 {
        (v * self.dpi.get() as i32 + 48) / 96
    }

    /// Subtitle allows three lines in stages without fields (Apple ID can be long).
    fn subtitle_rect(&self) -> (i32, i32, i32, i32) {
        let x = MARGIN + ICON_SIZE + 16;
        (x, 52, WIDTH - MARGIN - x, if self.stage.get().compact() { 56 } else { 36 })
    }

    /// Status line sits right below the last input field of the stage.
    fn status_rect(&self) -> (i32, i32, i32, i32) {
        let y = if self.stage.get() == Stage::Credentials { 226 } else { 168 };
        (MARGIN, y, WIDTH - 2 * MARGIN, 52)
    }

    /// Moves a control to a position given in 96 dpi pixels.
    fn place(&self, h: HWND, (x, y, w, height): (i32, i32, i32, i32)) {
        let (x, y, w, height) = (self.scale(x), self.scale(y), self.scale(w), self.scale(height));
        unsafe { wm::SetWindowPos(h, std::ptr::null_mut(), x, y, w, height, wm::SWP_NOZORDER | wm::SWP_NOACTIVATE) };
    }

    /// Lays out controls, fonts, and icons for the current DPI.
    fn layout(&self, dpi: u32) {
        self.dpi.set(dpi);
        let normal_px = self.scale(13) as u32;
        let title_px = self.scale(20) as u32;
        let mut normal = nwg::Font::default();
        let mut title = nwg::Font::default();
        let _ = nwg::Font::builder().family(icopia::ui_font::family()).size_absolute(normal_px).build(&mut normal);
        let _ = nwg::Font::builder().family(icopia::ui_font::family()).size_absolute(title_px).weight(600).build(&mut title);
        self.title.set_font(&title);
        for l in [&self.subtitle, &self.l_id, &self.l_pw, &self.l_code, &self.status] {
            l.set_font(&normal);
        }
        for t in [&self.t_id, &self.t_pw, &self.t_code] {
            t.set_font(Some(&normal));
        }
        for b in [&self.b_cancel, &self.b_sign_in, &self.b_verify, &self.b_switch, &self.b_close] {
            b.set_font(Some(&normal));
        }
        *self.fonts.borrow_mut() = Some((normal, title));

        let text_x = MARGIN + ICON_SIZE + 16;
        let field_w = WIDTH - 2 * MARGIN;
        let rects: [(HWND, (i32, i32, i32, i32)); 9] = [
            (self.title.0, (text_x, 22, WIDTH - MARGIN - text_x, 28)),
            (self.subtitle.0, self.subtitle_rect()),
            (self.l_id.0, (MARGIN, 104, field_w, 20)),
            (hwnd(&self.t_id.handle), (MARGIN, 126, field_w, 28)),
            (self.l_pw.0, (MARGIN, 164, field_w, 20)),
            (hwnd(&self.t_pw.handle), (MARGIN, 186, field_w, 28)),
            (self.l_code.0, (MARGIN, 104, field_w, 20)),
            (hwnd(&self.t_code.handle), (MARGIN, 126, 160, 28)),
            (self.status.0, self.status_rect()),
        ];
        for (h, rect) in rects {
            self.place(h, rect);
        }
        self.place_buttons();
        // A bit of breathing room on the sides of text inputs.
        let m = self.scale(4) as isize;
        for t in [&self.t_id, &self.t_pw, &self.t_code] {
            unsafe { wm::SendMessageW(hwnd(&t.handle), 0x00D3 /* EM_SETMARGINS */, 3, (m | m << 16) as _) };
        }

        // Title bar, Alt-Tab, and header icons at the exact size for this DPI.
        let v = hwnd(&self.window.handle);
        let load = |side: i32| unsafe {
            wm::LoadImageW(GetModuleHandleW(std::ptr::null()), 1 as _, wm::IMAGE_ICON, side, side, 0)
        };
        unsafe {
            for (kind, metric) in [(wm::ICON_SMALL, wm::SM_CXSMICON), (wm::ICON_BIG, wm::SM_CXICON)] {
                let new_icon = load(GetSystemMetricsForDpi(metric, dpi));
                let old = wm::SendMessageW(v, wm::WM_SETICON, kind as usize, new_icon as isize);
                if old != 0 {
                    wm::DestroyIcon(old as _);
                }
            }
            let old = self.icon.replace(load(self.scale(ICON_SIZE)) as isize);
            if old != 0 {
                wm::DestroyIcon(old as _);
            }
            gdi::InvalidateRect(v, std::ptr::null(), 1);
        }
    }

    /// Sets the client area size for the current DPI and centers the window on its monitor.
    fn size_and_center(&self) {
        let v = hwnd(&self.window.handle);
        unsafe {
            let style = wm::GetWindowLongW(v, wm::GWL_STYLE) as u32;
            let ex_style = wm::GetWindowLongW(v, wm::GWL_EXSTYLE) as u32;
            let mut r = RECT { left: 0, top: 0, right: self.scale(WIDTH), bottom: self.scale(self.bar_y() + BAR_HEIGHT) };
            AdjustWindowRectExForDpi(&mut r, style, 0, ex_style, self.dpi.get());
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            let mut info: gdi::MONITORINFO = std::mem::zeroed();
            info.cbSize = std::mem::size_of::<gdi::MONITORINFO>() as u32;
            gdi::GetMonitorInfoW(gdi::MonitorFromWindow(v, gdi::MONITOR_DEFAULTTOPRIMARY), &mut info);
            let t = info.rcWork;
            let x = t.left + (t.right - t.left - w) / 2;
            let y = t.top + (t.bottom - t.top - h) / 2;
            wm::SetWindowPos(v, std::ptr::null_mut(), x, y, w, h, wm::SWP_NOZORDER | wm::SWP_NOACTIVATE);
        }
    }

    /// White background, gray bottom bar with its divider line, and the header icon.
    fn paint_bg(&self, dc: gdi::HDC) {
        let v = hwnd(&self.window.handle);
        unsafe {
            let mut r: RECT = std::mem::zeroed();
            wm::GetClientRect(v, &mut r);
            let bar = self.scale(self.bar_y());
            let fill = |rect: RECT, color: u32| {
                let brush = gdi::CreateSolidBrush(color);
                gdi::FillRect(dc, &rect, brush);
                gdi::DeleteObject(brush);
            };
            fill(RECT { bottom: bar, ..r }, WHITE);
            fill(RECT { top: bar, ..r }, BAR_GRAY);
            fill(RECT { top: bar, bottom: bar + self.scale(1).max(1), ..r }, LINE);
            let side = self.scale(ICON_SIZE);
            let p = self.scale(MARGIN);
            wm::DrawIconEx(dc, p, p, self.icon.get() as _, side, side, 0, std::ptr::null_mut(), wm::DI_NORMAL);
        }
    }

    /// Text colors for labels (all on white background).
    fn label_color(&self, label: HWND) -> Option<u32> {
        let is = |l: &StaticText| l.0 == label;
        if is(&self.status) {
            Some(match self.tone.get() {
                Tone::Info => TEXT_MUTED,
                Tone::Error => RED,
                Tone::Success => GREEN,
            })
        } else if is(&self.subtitle) {
            Some(TEXT_MUTED)
        } else if is(&self.title) || is(&self.l_id) || is(&self.l_pw) || is(&self.l_code) {
            Some(TEXT_COLOR)
        } else {
            None
        }
    }
}

fn build(ui: &mut Ui, apple_id: &str) -> Result<(), nwg::NwgError> {
    nwg::Window::builder()
        .flags(nwg::WindowFlags::WINDOW)
        .size((WIDTH, BAR_Y + BAR_HEIGHT))
        .title(t(T::LogVentana))
        .build(&mut ui.window)?;
    let v = &ui.window;
    let parent = hwnd(&v.handle);
    ui.title = StaticText::new(parent, t(T::LogTitulo));
    ui.subtitle = StaticText::new(parent, t(T::LogSubCred));
    ui.l_id = StaticText::new(parent, t(T::LogAppleId));
    nwg::TextInput::builder().text(apple_id).parent(v).build(&mut ui.t_id)?;
    ui.l_pw = StaticText::new(parent, t(T::LogContrasena));
    nwg::TextInput::builder().password(Some('●')).parent(v).build(&mut ui.t_pw)?;
    ui.l_code = StaticText::new(parent, t(T::LogCodigo));
    nwg::TextInput::builder().limit(7).parent(v).build(&mut ui.t_code)?;
    ui.status = StaticText::new(parent, "");
    nwg::Button::builder().text(t(T::LogCancelar)).parent(v).build(&mut ui.b_cancel)?;
    nwg::Button::builder().text(t(T::LogEntrar)).parent(v).build(&mut ui.b_sign_in)?;
    nwg::Button::builder().text(t(T::LogVerificar)).parent(v).build(&mut ui.b_verify)?;
    nwg::Button::builder().text(t(T::LogCambiar)).parent(v).build(&mut ui.b_switch)?;
    nwg::Button::builder().text(t(T::LogCerrar)).parent(v).build(&mut ui.b_close)?;
    nwg::Notice::builder().parent(v).build(&mut ui.notice)?;
    // Action buttons are styled as the default push button (Enter).
    for b in [&ui.b_sign_in, &ui.b_verify, &ui.b_close] {
        unsafe { wm::SendMessageW(hwnd(&b.handle), wm::BM_SETSTYLE, wm::BS_DEFPUSHBUTTON as usize, 1) };
    }
    Ok(())
}

/// Only one sign-in window at a time: if one already exists, bring it to front.
fn single_instance() -> bool {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let suffix = std::env::var("ICOPIA_DIR").map(|d| format!("-{:x}", d.bytes().fold(0u64, |h, b| h.wrapping_mul(131).wrapping_add(b as u64)))).unwrap_or_default();
    let name: Vec<u16> = format!("Local\\icopia-login{suffix}\0").encode_utf16().collect();
    unsafe {
        let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if !h.is_null() && GetLastError() != ERROR_ALREADY_EXISTS {
            return true;
        }
        let title: Vec<u16> = t(T::LogVentana).encode_utf16().chain([0]).collect();
        let other = wm::FindWindowW(std::ptr::null(), title.as_ptr());
        if !other.is_null() {
            wm::ShowWindow(other, wm::SW_RESTORE);
            wm::SetForegroundWindow(other);
        }
        false
    }
}

pub fn main() {
    if !single_instance() {
        std::process::exit(1);
    }
    let force_new = std::env::args().any(|a| a == "--new");
    let apple_id = if force_new { String::new() } else { Config::load().ok().and_then(|c| c.apple_id).unwrap_or_default() };
    nwg::init().expect("failed to init UI");
    let mut ui = Ui::default();
    build(&mut ui, &apple_id).expect("failed to create window");
    let ui = Rc::new(ui);

    // Custom painting, label colors, and DPI changes (when moving window across monitors).
    let ui_raw = ui.clone();
    let raw = nwg::bind_raw_event_handler(&ui.window.handle, 0x1_0000, move |_h, msg, w, l| unsafe {
        match msg {
            wm::WM_ERASEBKGND => {
                ui_raw.paint_bg(w as gdi::HDC);
                Some(1)
            }
            wm::WM_CTLCOLORSTATIC => {
                let color = ui_raw.label_color(l as HWND)?;
                gdi::SetTextColor(w as gdi::HDC, color);
                gdi::SetBkColor(w as gdi::HDC, WHITE);
                Some(gdi::GetStockObject(gdi::WHITE_BRUSH) as isize)
            }
            wm::WM_DPICHANGED => {
                ui_raw.layout((w & 0xFFFF) as u32);
                let r = &*(l as *const RECT);
                wm::SetWindowPos(
                    hwnd(&ui_raw.window.handle),
                    std::ptr::null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    wm::SWP_NOZORDER | wm::SWP_NOACTIVATE,
                );
                Some(0)
            }
            _ => None,
        }
    })
    .expect("window handler");

    let (tx_cmd, rx_cmd) = mpsc::channel::<Command>();
    let (tx_reply, rx_reply) = mpsc::channel::<Reply>();
    let notice = ui.notice.sender();
    std::thread::spawn(move || worker(rx_cmd, tx_reply, notice));

    // With a saved Apple ID, first check if the session is still valid.
    let initial = if apple_id.is_empty() { Stage::Credentials } else { Stage::Checking };
    ui.stage.set(initial);
    ui.layout(unsafe { GetDpiForWindow(hwnd(&ui.window.handle)) });
    ui.size_and_center();
    ui.show_stage(initial);
    ui.window.set_visible(true);
    if initial == Stage::Checking {
        ui.b_cancel.set_focus();
        let _ = tx_cmd.send(Command::Check(apple_id.clone()));
    } else {
        ui.t_id.set_focus();
    }

    let success = Rc::new(Cell::new(false));
    let busy = Rc::new(Cell::new(initial == Stage::Checking));

    let submit = {
        let (ui, busy) = (ui.clone(), busy.clone());
        move || {
            if busy.get() {
                return;
            }
            let cmd = match ui.stage.get() {
                Stage::Checking | Stage::AlreadySignedIn => return,
                Stage::Credentials => {
                    let apple_id = ui.t_id.text().trim().to_string();
                    let password = ui.t_pw.text();
                    if apple_id.is_empty() {
                        ui.notify(Tone::Error, t(T::LogFaltaId));
                        ui.t_id.set_focus();
                        return;
                    }
                    if password.is_empty() {
                        ui.notify(Tone::Error, t(T::LogFaltaPw));
                        ui.t_pw.set_focus();
                        return;
                    }
                    ui.notify(Tone::Info, t(T::LogConectando));
                    Command::SignIn { apple_id, password }
                }
                Stage::Code => {
                    let Some(c) = normalize_code(&ui.t_code.text()) else {
                        ui.notify(Tone::Error, t(T::LogSeisDigitos));
                        ui.t_code.set_focus();
                        return;
                    };
                    ui.notify(Tone::Info, t(T::LogVerificando));
                    Command::Code(c)
                }
            };
            busy.set(true);
            ui.set_enabled(false);
            let _ = tx_cmd.send(cmd);
        }
    };

    let receive = {
        let (ui, busy, success) = (ui.clone(), busy.clone(), success.clone());
        move || {
            while let Ok(r) = rx_reply.try_recv() {
                let step = match r {
                    Reply::Close => {
                        nwg::stop_thread_dispatch();
                        return;
                    }
                    Reply::Session(s) => {
                        if ui.stage.get() != Stage::Checking {
                            continue; // user already chose something else
                        }
                        busy.set(false);
                        match s {
                            SessionState::Valid => {
                                success.set(true);
                                ui.show_stage(Stage::AlreadySignedIn);
                                ui.b_close.set_focus();
                            }
                            SessionState::Expired => {
                                ui.show_stage(Stage::Credentials);
                                ui.notify(Tone::Info, t(T::LogCaducada));
                                ui.t_pw.set_focus();
                            }
                            SessionState::Unknown(m) => {
                                ui.show_stage(Stage::Credentials);
                                ui.notify(Tone::Error, &tf(T::LogNoComprobada, &[("m", &m)]));
                                ui.t_pw.set_focus();
                            }
                        }
                        continue;
                    }
                    Reply::Step(p) => p,
                };
                busy.set(false);
                let mut stage = ui.stage.get();
                match step {
                    Step::Done => {
                        success.set(true);
                        busy.set(true); // no more commands accepted
                        ui.notify(Tone::Success, t(T::LogHecho));
                        continue;
                    }
                    Step::AskCode => {
                        stage = Stage::Code;
                        ui.t_pw.set_text("");
                        ui.t_code.set_text("");
                        ui.notify(Tone::Info, t(T::LogCodigoEnviado));
                    }
                    Step::Retry(m) => {
                        ui.notify(Tone::Error, &m);
                        match stage {
                            Stage::Code => ui.t_code.set_text(""),
                            _ => ui.t_pw.set_text(""),
                        }
                    }
                    Step::Failed(m) => {
                        stage = Stage::Credentials;
                        ui.t_pw.set_text("");
                        ui.t_code.set_text("");
                        ui.notify(Tone::Error, &m);
                    }
                }
                ui.show_stage(stage);
                ui.set_enabled(true);
                match stage {
                    Stage::Code => ui.t_code.set_focus(),
                    _ if ui.t_id.text().trim().is_empty() => ui.t_id.set_focus(),
                    _ => ui.t_pw.set_focus(),
                }
            }
        }
    };

    let switch_account = {
        let (ui, success) = (ui.clone(), success.clone());
        move || {
            success.set(false);
            ui.show_stage(Stage::Credentials);
            ui.notify(Tone::Info, "");
            ui.t_id.set_focus();
            unsafe { wm::SendMessageW(hwnd(&ui.t_id.handle), 0x00B1 /* EM_SETSEL */, 0, -1) };
        }
    };

    let ui_ev = ui.clone();
    let handler = nwg::full_bind_event_handler(&ui.window.handle, move |event, _data, handle| {
        use nwg::Event as E;
        let already = ui_ev.stage.get() == Stage::AlreadySignedIn;
        match event {
            E::OnWindowClose if handle == ui_ev.window.handle => nwg::stop_thread_dispatch(),
            E::OnKeyEsc => nwg::stop_thread_dispatch(),
            E::OnKeyEnter if handle == ui_ev.b_cancel.handle || already && handle != ui_ev.b_switch.handle => nwg::stop_thread_dispatch(),
            E::OnKeyEnter if handle == ui_ev.b_switch.handle => switch_account(),
            E::OnKeyEnter => submit(),
            E::OnButtonClick if handle == ui_ev.b_cancel.handle || handle == ui_ev.b_close.handle => nwg::stop_thread_dispatch(),
            E::OnButtonClick if handle == ui_ev.b_switch.handle => switch_account(),
            E::OnButtonClick if handle == ui_ev.b_sign_in.handle || handle == ui_ev.b_verify.handle => submit(),
            E::OnNotice if handle == ui_ev.notice.handle => receive(),
            _ => {}
        }
    });

    nwg::dispatch_thread_events();
    nwg::unbind_event_handler(&handler);
    let _ = nwg::unbind_raw_event_handler(&raw);
    std::process::exit(if success.get() { 0 } else { 1 });
}
