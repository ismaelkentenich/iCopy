//! End to end: opens the real program on dummy data and uses it as a screen reader would (UI Automation), plus
//! the keyboard. It needs a desktop session, but not the foreground, so it can run while the computer is in use.
//! Nothing here can reach iCloud: the bridge points to a program that does not exist.
#![cfg(windows)]
mod common;
use common::*;
use icopia::config::Config;
use icopia::i18n::{set_override, t, Idioma, T};
use icopia::model::PartKind;
use icopia::registry::Registry;
use icopia::tray::autostart;
use icopia::tray::panel_gdi::Tab;
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Win32::Foundation::{LPARAM, RECT, WPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, SendMessageW, SetWindowPos, MINMAXINFO, WM_GETMINMAXINFO, SystemParametersInfoW, SPI_GETWORKAREA, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_KEYDOWN, WM_KEYUP,
};

const LIMIT: Duration = Duration::from_secs(20);

/// The program; closed whatever happens.
struct App {
    child: Child,
    uia: IUIAutomation,
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl App {
    fn start(dir: &Path) -> App {
        let child = Command::new(env!("CARGO_BIN_EXE_icopia-bandeja"))
            .env("ICOPIA_DIR", dir)
            .env("ICOPIA_PUENTE", dir.join("no-bridge.exe"))
            .spawn()
            .unwrap();
        let uia = unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap()
        };
        App { child, uia }
    }

    /// Open window whose name starts like that.
    fn window(&self, name: &str) -> Option<Element<'_>> {
        unsafe {
            let mine = self.uia.CreatePropertyCondition(UIA_ProcessIdPropertyId, &VARIANT::from(self.child.id() as i32)).ok()?;
            let all = self.uia.GetRootElement().ok()?.FindAll(TreeScope_Children, &mine).ok()?;
            self.list(all).into_iter().find(|w| w.name().starts_with(name))
        }
    }

    fn list(&self, all: IUIAutomationElementArray) -> Vec<Element<'_>> {
        unsafe { (0..all.Length().unwrap_or(0)).filter_map(|i| Some(Element { app: self, node: all.GetElement(i).ok()? })).collect() }
    }
}

#[derive(Clone)]
struct Element<'a> {
    app: &'a App,
    node: IUIAutomationElement,
}

impl<'a> Element<'a> {
    fn name(&self) -> String {
        unsafe { self.node.CurrentName() }.map(|n| n.to_string()).unwrap_or_default()
    }

    fn all(&self) -> Vec<Element<'a>> {
        unsafe {
            let any = self.app.uia.CreateTrueCondition().unwrap();
            self.node.FindAll(TreeScope_Descendants, &any).map(|a| self.app.list(a)).unwrap_or_default()
        }
    }

    fn names(&self) -> Vec<String> {
        self.all().iter().map(Element::name).collect()
    }

    /// Waits for something that can be used (not a plain text) whose name starts like that.
    fn find(&self, name: &str) -> Element<'a> {
        let usable = |e: &Element| unsafe { e.node.CurrentControlType() }.is_ok_and(|k| k != UIA_TextControlTypeId);
        self.wait(name, || self.all().into_iter().find(|e| e.name().starts_with(name) && usable(e)))
    }

    fn wait<R>(&self, what: &str, mut ready: impl FnMut() -> Option<R>) -> R {
        let start = Instant::now();
        loop {
            if let Some(r) = ready() {
                return r;
            }
            assert!(start.elapsed() < LIMIT, "waited in vain for: {what}\nwindow {:?}: {:#?}", self.name(), self.names());
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn pattern<P: Interface>(&self, id: UIA_PATTERN_ID) -> P {
        unsafe { self.node.GetCurrentPatternAs(id) }.unwrap_or_else(|e| panic!("{:?} cannot do that: {e}", self.name()))
    }

    fn select(&self) {
        unsafe { self.pattern::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId).Select() }.unwrap();
    }

    fn selected(&self) -> bool {
        unsafe { self.pattern::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId).CurrentIsSelected() }.unwrap().as_bool()
    }

    fn invoke(&self) {
        unsafe { self.pattern::<IUIAutomationInvokePattern>(UIA_InvokePatternId).Invoke() }.unwrap();
    }

    fn toggle(&self) {
        unsafe { self.pattern::<IUIAutomationTogglePattern>(UIA_TogglePatternId).Toggle() }.unwrap();
    }

    fn on(&self) -> bool {
        unsafe { self.pattern::<IUIAutomationTogglePattern>(UIA_TogglePatternId).CurrentToggleState() }.unwrap() == ToggleState_On
    }

    fn write(&self, text: &str) {
        unsafe { self.pattern::<IUIAutomationValuePattern>(UIA_ValuePatternId).SetValue(&text.into()) }.unwrap();
    }

    fn focus(&self) {
        unsafe { self.node.SetFocus() }.unwrap();
    }

    /// Presses and releases a key in this window.
    fn key(&self, vk: usize, scan: isize) {
        unsafe {
            let hwnd = self.node.CurrentNativeWindowHandle().unwrap();
            PostMessageW(Some(hwnd), WM_KEYDOWN, WPARAM(vk), LPARAM(1 | scan << 16)).unwrap();
            PostMessageW(Some(hwnd), WM_KEYUP, WPARAM(vk), LPARAM(0xC000_0001 | scan << 16)).unwrap();
        }
    }

    fn area(&self) -> RECT {
        unsafe { self.node.CurrentBoundingRectangle() }.unwrap()
    }

    fn resize(&self, w: i32, h: i32) {
        unsafe { SetWindowPos(self.node.CurrentNativeWindowHandle().unwrap(), None, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE) }.unwrap();
    }

    /// Smallest size that the user can give to this window.
    fn smallest(&self) -> (i32, i32) {
        let mut m = MINMAXINFO::default();
        unsafe { SendMessageW(self.node.CurrentNativeWindowHandle().unwrap(), WM_GETMINMAXINFO, None, Some(LPARAM(&mut m as *mut _ as isize))) };
        (m.ptMinTrackSize.x, m.ptMinTrackSize.y)
    }

    fn wait_tab(&self, tab: Tab) {
        let title = format!("iCopy — {}", tab.label());
        self.wait(&title, || (self.name() == title).then_some(()));
    }
}

const TAB: (usize, isize) = (0x09, 0x0F);
const SPACE: (usize, isize) = (0x20, 0x39);
const DOWN: (usize, isize) = (0x28, 0x150);
const UP: (usize, isize) = (0x26, 0x148);

/// Three saved photos (one of them hidden), and a configuration that does nothing on its own.
fn dummy_data(dir: &Path) {
    let photos = dir.join("photos");
    std::fs::create_dir_all(&photos).unwrap();
    let cfg = Config {
        dest: Some(photos),
        apple_id: Some("test@example.com".into()),
        language: Some("en".into()),
        auto_check: false,
        auto_save: false,
        auto_update: false,
        ..Config::default()
    };
    std::fs::write(dir.join("config.json"), serde_json::to_vec(&cfg).unwrap()).unwrap();
    let dest = cfg.account_dest().unwrap();
    let mut reg = Registry::open(&dest.join(".icopia").join("registro.db")).unwrap();
    for (id, name, hidden) in [("A", "BEACH", false), ("B", "SNOW", false), ("C", "SECRET", true)] {
        let data = jpeg(3000);
        let mut a = asset(id, name, "2020-05-10T12:00:00-03:00", "PrimarySync", vec![part(PartKind::Original, &data, "http://127.0.0.1:1/x".into(), "JPG")]);
        a.hidden = hidden;
        let path = format!("2020/2020-05/{name}.JPG");
        std::fs::create_dir_all(dest.join("2020/2020-05")).unwrap();
        std::fs::write(dest.join(&path), &data).unwrap();
        reg.upsert_asset(&a, 1).unwrap();
        reg.assign_path(id, PartKind::Original, &path).unwrap();
        reg.mark_verified(id, PartKind::Original, "00").unwrap();
    }
    reg.save_list_mark(1).unwrap();
}

/// One program for all the steps: each one would leave another icon in the notification area.
#[test]
fn the_real_windows_work_with_a_screen_reader_and_the_keyboard() {
    set_override(Some(Idioma::En));
    let dir = tempfile::tempdir().unwrap();
    dummy_data(dir.path());
    let starts_with_windows = autostart::is_enabled();
    let app = App::start(dir.path());
    let start = Instant::now();
    let main = loop {
        if let Some(w) = app.window("iCopy") {
            break w;
        }
        assert!(start.elapsed() < LIMIT, "the window did not open");
        std::thread::sleep(Duration::from_millis(50));
    };

    opens_inside_the_screen(&main);
    every_tab_opens(&main);
    everything_stays_in_sight_at_any_size(&main, &[Tab::Photos.label(), t(T::BotGuardarAjustes)]);
    requests_made_together_are_all_served(&main);
    keys_move_the_focus_and_press(&main);
    settings_are_saved(&main, dir.path());
    photos_are_searched_and_hidden_ones_not_named(&main);
    the_wizard_opens_and_closes(&app, &main);

    assert!(!dir.path().join("fallos.log").exists(), "the program recorded a crash");
    assert_eq!(autostart::is_enabled(), starts_with_windows, "a test configuration must not touch how the user's one starts");
}

fn within(a: RECT, b: RECT) -> bool {
    a.left >= b.left && a.top >= b.top && a.right <= b.right && a.bottom <= b.bottom && a.right > a.left && a.bottom > a.top
}

fn opens_inside_the_screen(window: &Element) {
    let mut usable = RECT::default();
    unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut usable as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }.unwrap();
    // The mouse may be on another monitor: then only the size can be compared.
    let (w, mut a) = (window.area(), usable);
    if w.left >= usable.right || w.right <= usable.left || w.top >= usable.bottom || w.bottom <= usable.top {
        a = RECT { left: w.left, top: w.top, right: w.left + usable.right - usable.left, bottom: w.top + usable.bottom - usable.top };
    }
    assert!(within(w, a), "{:?} opened at {w:?}, outside {a:?}", window.name());
}

/// From the smallest size allowed to a wide one, and back to the initial one.
fn everything_stays_in_sight_at_any_size(window: &Element, names: &[&str]) {
    let first = window.area();
    let smallest = window.smallest();
    assert!(smallest.0 > 300 && smallest.1 > 300, "{smallest:?}");
    for (w, h) in [smallest, (1300, 600), (700, 560), (first.right - first.left, first.bottom - first.top)] {
        window.resize(w, h);
        for name in names {
            window.wait(&format!("{name} in sight at {w}x{h}"), || within(window.find(name).area(), window.area()).then_some(()));
        }
    }
}

fn every_tab_opens(main: &Element) {
    for tab in [Tab::Photos, Tab::FreeSpace, Tab::Accounts, Tab::Logs, Tab::Help, Tab::Backup, Tab::Settings] {
        main.find(tab.label()).select();
        main.wait_tab(tab);
        assert!(main.find(tab.label()).selected());
    }
}

fn requests_made_together_are_all_served(main: &Element) {
    let switches = [T::SegundaExigir, T::OcultasCopiar, T::OcultasLiberar].map(|n| main.find(t(n)));
    assert!(switches.iter().all(Element::on));
    // Without waiting in between: they pile up while the window is painting.
    switches.iter().for_each(Element::toggle);
    main.wait("the three switches off", || switches.iter().all(|s| !s.on()).then_some(()));
}

fn keys_move_the_focus_and_press(main: &Element) {
    let press = |k: (usize, isize)| main.key(k.0, k.1);
    let [copy, free] = [T::OcultasCopiar, T::OcultasLiberar].map(|n| main.find(t(n)));
    copy.focus();
    press(SPACE);
    main.wait("Space to turn it on", || copy.on().then_some(()));
    press(TAB);
    press(SPACE);
    main.wait("Tab and Space to turn on the next one", || free.on().then_some(()));

    main.find(Tab::Settings.label()).focus();
    press(DOWN);
    main.wait_tab(Tab::Logs);
    press(UP);
    main.wait_tab(Tab::Settings);
}

fn settings_are_saved(main: &Element, dir: &Path) {
    main.find(t(T::BotGuardarAjustes)).invoke();
    main.wait("the configuration to be saved", || {
        let c: Config = serde_json::from_slice(&std::fs::read(dir.join("config.json")).ok()?).ok()?;
        (!c.require_second_copy && c.backup_hidden && c.free_hidden).then_some(())
    });
}

fn photos_are_searched_and_hidden_ones_not_named(main: &Element) {
    main.find(Tab::Photos.label()).select();
    main.find("BEACH");
    main.find("SNOW");
    assert!(!main.names().iter().any(|n| n.contains("SECRET")));
    main.find(t(T::FotosBuscar)).write("beach");
    main.wait("only what was searched", || {
        let names = main.names();
        (names.iter().any(|n| n.starts_with("BEACH")) && !names.iter().any(|n| n.starts_with("SNOW"))).then_some(())
    });
}

fn the_wizard_opens_and_closes(app: &App, main: &Element) {
    main.find(Tab::FreeSpace.label()).select();
    main.wait_tab(Tab::FreeSpace);
    main.find(t(T::LibTabAbrirAsistente)).invoke();
    let wizard = main.wait("the wizard", || app.window(t(T::AsVentana)));
    opens_inside_the_screen(&wizard);
    everything_stays_in_sight_at_any_size(&wizard, &[t(T::AsFiltroFotos), t(T::AsCancelar), t(T::AsRevisarBtn)]);
    let videos = wizard.find(t(T::AsFiltroVideos));
    assert!(!videos.selected());
    videos.select();
    wizard.wait("only videos", || videos.selected().then_some(()));
    wizard.find(t(T::AsCancelar)).invoke();
    main.wait("the wizard to close", || app.window(t(T::AsVentana)).is_none().then_some(()));
    main.find(Tab::Backup.label()).select();
    main.wait_tab(Tab::Backup);
}
