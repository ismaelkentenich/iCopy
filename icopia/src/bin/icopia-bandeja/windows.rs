use anyhow::Context;
use icopia::bridge::Bridge;
use icopia::config::{self, Config};
use icopia::i18n::{t, tf, T};
use icopia::logger;
use icopia::platform;
use icopia::registry::Registry;
use icopia::release::DeleteControl;
use icopia::release_progress::{self, ReleaseProgress};
use icopia::source::IcloudSource;
use icopia::tray::engine_thread::{self, Command};
use icopia::tray::hover::Rect;
use icopia::tray::panel::PrimaryAction;
use icopia::tray::panel_gdi::FreePreset;
use icopia::tray::panel_window::{bring_to_front, Action, Panel};
use icopia::tray::state::{Color, Phase, UiEvent, UiState};
use icopia::tray::update_thread::{self, UpdateEvent};
use icopia::tray::wizard::{Action as WizardAction, Mode as WizardMode, ReviewState, Step, Wizard};
use icopia::tray::wizard_window::WizardWindow;
use icopia::tray::{autostart, icon, notifications};
use icopia::updater::{self, quiet_moment, Moment};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

/// Main loop events.
enum Ev {
    Ui(UiEvent),
    Tray(TrayIconEvent),
    /// Fresh registry read: totals (only when panel is open) and "free up space" progress.
    Read {
        progress: Option<icopia::registry::Progress>,
        release: Option<ReleaseProgress>,
    },
    /// Background-loaded inventory for opening the "Free up space" wizard without blocking the UI thread.
    WizardInventory {
        inventory: Vec<icopia::criteria::InventoryRow>,
        now: i64,
        preset: Option<FreePreset>,
    },
    Update(UpdateEvent),
    /// Installer finished (exit code). If successful, it will normally have closed us already.
    InstallerFinished(Option<i32>),
}

/// Child processes with their own window currently open (sign-in): an automatic update
/// must not close them on the user.
static OPEN_CHILDREN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Icon context menu. To close when clicking outside, its owner window must be
/// brought to the foreground before TrackPopupMenu, and WM_NULL must be sent afterwards
/// (https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-trackpopupmenu).
fn show_menu(menu: &Menu, owner: isize) {
    use tray_icon::menu::ContextMenu;
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, PostMessageW, TrackPopupMenu, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
        TPM_RIGHTBUTTON, WM_NULL,
    };
    let hwnd = owner as windows_sys::Win32::Foundation::HWND;
    unsafe {
        let mut p = POINT { x: 0, y: 0 };
        GetCursorPos(&mut p);
        bring_to_front(hwnd);
        TrackPopupMenu(
            menu.hpopupmenu() as _,
            TPM_BOTTOMALIGN | TPM_LEFTALIGN | TPM_RIGHTBUTTON,
            p.x,
            p.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
    }
}

fn center_of(r: &tray_icon::Rect) -> (i32, i32) {
    (
        r.position.x as i32 + r.size.width as i32 / 2,
        r.position.y as i32 + r.size.height as i32 / 2,
    )
}

/// Polls the registry (read-only, on its own thread): every second while the panel is open,
/// so totals are never stale; every 5 s while closed, only "free up space" progress
/// (written by another process) for the tooltip.
fn poll_registry(open: Arc<AtomicBool>, proxy: tao::event_loop::EventLoopProxy<Ev>) {
    std::thread::spawn(move || {
        let mut opened: Option<(std::path::PathBuf, Registry)> = None;
        let mut last_sent: Option<(Option<icopia::registry::Progress>, Option<ReleaseProgress>)> =
            None;
        let mut tick = 0u64;
        loop {
            std::thread::sleep(Duration::from_secs(1));
            tick += 1;
            // Panel or wizard open: full read every second.
            let panel = open.load(Ordering::Relaxed);
            if !panel && !tick.is_multiple_of(5) {
                continue;
            }
            let Some(path) = Config::load()
                .ok()
                .and_then(|c| c.account_dest())
                .map(|d| d.join(".icopia").join("registro.db"))
            else {
                continue;
            };
            if opened.as_ref().is_none_or(|(r, _)| *r != path) {
                opened = path
                    .exists()
                    .then(|| Registry::open_readonly(&path).ok().map(|reg| (path, reg)))
                    .flatten();
                last_sent = None;
            }
            let Some((_, reg)) = opened.as_ref() else {
                continue;
            };
            let progress = if panel { reg.progress().ok() } else { None };
            let release = release_progress::read(reg);
            if last_sent
                .as_ref()
                .is_some_and(|(lp, lr)| *lp == progress && *lr == release)
            {
                continue;
            }
            last_sent = Some((progress.clone(), release.clone()));
            if proxy.send_event(Ev::Read { progress, release }).is_err() {
                return;
            }
        }
    });
}

/// Icon tooltip: while freeing space, that progress; otherwise, the backup state.
fn tooltip_text(state: &UiState, release: Option<&ReleaseProgress>) -> String {
    let now = chrono::Utc::now().timestamp();
    match release.and_then(|p| icopia::tray::panel::release_tray_text(p, now)) {
        Some(t) => format!("icopia — {t}"),
        None => format!("icopia — {}", state.text()),
    }
}

fn icon_for(color: Color) -> Icon {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};
    // Small system icon size (16 px at 100%, 24 at 150%…): looks crisp.
    let side = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64) as u32;
    let (rgba, w, h) = icon::rgba(color, side);
    Icon::from_rgba(rgba, w, h).expect("valid icon")
}

/// Runs `cmd` on another thread, pausing backup while it runs and resuming when done.
fn launch_pausing(
    mut cmd: std::process::Command,
    tx: &mpsc::Sender<Command>,
    cancel: &AtomicBool,
    already_paused: bool,
) {
    if !already_paused {
        // Command first, then `cancel`: so the engine thread cannot miss the pause.
        let _ = tx.send(Command::Pause);
        cancel.store(true, Ordering::SeqCst);
    }
    let tx = tx.clone();
    OPEN_CHILDREN.fetch_add(1, Ordering::SeqCst);
    std::thread::spawn(move || {
        let _ = cmd.status();
        OPEN_CHILDREN.fetch_sub(1, Ordering::SeqCst);
        if !already_paused {
            let _ = tx.send(Command::Resume);
        }
    });
}

/// Opens the sign-in window (`icopia-login.exe`), pausing backup in the meantime.
/// When `new_account` is true, starts with an empty Apple ID field to add another account.
fn launch_login(
    tx: &mpsc::Sender<Command>,
    cancel: &AtomicBool,
    already_paused: bool,
    new_account: bool,
) {
    let mut cmd = std::process::Command::new(platform::sibling_exe("icopia-login"));
    if new_account {
        cmd.arg("--new");
    }
    launch_pausing(cmd, tx, cancel, already_paused);
}

/// Queue the next round before requesting cancellation, so the engine cannot clear the flag
/// between the request and its command. The next round reloads the newly saved account/destination.
/// "View photos" in the review: the gallery with only the photos of the plan.
fn show_plan_photos(act: &WizardAction, panel: Option<&mut Panel>, state: &UiState) {
    if let (WizardAction::ShowPhotos(csv), Some(p)) = (act, panel) {
        match icopia::release::read_plan_ids(csv) {
            Ok(ids) => p.show_review(ids, state),
            Err(_) => platform::open(csv),
        }
    }
}

/// Asks for the folder of the second copy, checks it, and saves it. `true` = changed.
fn choose_mirror() -> bool {
    use icopia::mirror::{self, BadMirror};
    let Some(dir) = rfd::FileDialog::new().set_title(t(T::DlgSegunda)).pick_folder() else { return false };
    let mut cfg = match Config::load() {
        Ok(c) => c,
        Err(e) => {
            notifications::show("iCopy", &tf(T::LogNoGuardada, &[("e", &e)]));
            return false;
        }
    };
    let warn = |text: String, buttons| rfd::MessageDialog::new().set_level(rfd::MessageLevel::Warning).set_title(t(T::SegundaTit)).set_description(text).set_buttons(buttons).show();
    match mirror::check_folder(&dir, &cfg.all_dests()) {
        Ok(()) => {}
        Err(BadMirror::Overlaps) => {
            warn(t(T::DlgSegundaDentro).into(), rfd::MessageButtons::Ok);
            return false;
        }
        Err(BadMirror::NotFound) => {
            warn(tf(T::AvSegundaFalta, &[("d", &dir.display())]), rfd::MessageButtons::Ok);
            return false;
        }
    }
    let same = cfg.account_dest().or(cfg.dest.clone()).is_some_and(|d| mirror::same_drive(&d, &dir));
    if same && warn(t(T::DlgSegundaMismo).into(), rfd::MessageButtons::YesNo) != rfd::MessageDialogResult::Yes {
        return false;
    }
    cfg.mirror = Some(dir);
    save_or_notify(&cfg)
}

fn save_or_notify(cfg: &Config) -> bool {
    cfg.save().map_err(|e| notifications::show("iCopy", &tf(T::LogNoGuardada, &[("e", &e)]))).is_ok()
}

fn restart_after_config_change(tx: &mpsc::Sender<Command>, cancel: &AtomicBool) {
    cancel.store(true, Ordering::SeqCst);
    let _ = tx.send(Command::Reconfigure);
}

fn settings_dialog(level: rfd::MessageLevel, text: &str) {
    rfd::MessageDialog::new().set_level(level).set_title("iCopy").set_description(text).set_buttons(rfd::MessageButtons::Ok).show();
}

pub fn main() {
    let Some(_instance) = platform::single_instance("bandeja") else {
        return;
    };
    logger::log_panics(config::crash_log());
    let mut cfg = match Config::start() {
        Ok((c, lost)) => {
            c.apply_language();
            if let Some(kept) = lost {
                settings_dialog(rfd::MessageLevel::Warning, &tf(T::DlgConfigPerdida, &[("f", &kept.display())]));
            }
            c
        }
        Err(e) => {
            settings_dialog(rfd::MessageLevel::Error, &tf(T::DlgConfigIlegible, &[("e", &format!("{e:#}"))]));
            return;
        }
    };
    if cfg.dest.is_none() {
        if let Some(p) = rfd::FileDialog::new()
            .set_title(t(T::DlgDestino))
            .pick_folder()
        {
            cfg.dest = Some(p);
            let _ = cfg.save();
        }
    }

    let event_loop = EventLoopBuilder::<Ev>::with_user_event().build();
    let proxy = Mutex::new(event_loop.create_proxy());
    let proxy_tray = Mutex::new(event_loop.create_proxy());
    let panel_open = Arc::new(AtomicBool::new(false));
    poll_registry(panel_open.clone(), event_loop.create_proxy());
    TrayIconEvent::set_event_handler(Some(move |e| {
        let _ = proxy_tray.lock().unwrap().send_event(Ev::Tray(e));
    }));
    let (tx, rx) = mpsc::channel::<Command>();
    let cancel = Arc::new(AtomicBool::new(false));
    // Pause or cancel an active deletion (engine is busy: bypasses the queue).
    let control = Arc::new(DeleteControl::default());
    engine_thread::spawn_with(
        rx,
        cancel.clone(),
        control.clone(),
        Box::new(Config::current),
        Box::new(|cfg: &Config| {
            let id = cfg.apple_id.as_deref().context("no Apple ID")?;
            Ok(Box::new(Bridge::start(
                id,
                &config::session_dir(),
                &config::bridge_log(),
            )?) as Box<dyn IcloudSource>)
        }),
        Box::new(move |e| {
            let _ = proxy.lock().unwrap().send_event(Ev::Ui(e));
        }),
    );
    // Updates: a thread checks and downloads (verifying signature); the loop decides when to install.
    let (tx_check, rx_check) = mpsc::channel::<()>();
    let updates_allowed = updater::allowed();
    if updates_allowed {
        let proxy_upd = Mutex::new(event_loop.create_proxy());
        update_thread::spawn(
            rx_check,
            config::app_dir().join("actualizaciones"),
            move |e| {
                let _ = proxy_upd.lock().unwrap().send_event(Ev::Update(e));
            },
        );
    }
    // Without an Apple ID, prompt sign-in right away. With one, the first engine round (on its thread)
    // checks the session and, if expired, the loop opens the window (once per expiration).
    let mut login_open = cfg.apple_id.is_none();
    if login_open {
        launch_login(&tx, &cancel, false, false);
    }

    let i_version = MenuItem::new(format!("iCopy {}", env!("CARGO_PKG_VERSION")), false, None);
    let i_show = MenuItem::new(t(T::MenuAbrirApp), true, None);
    let i_state = MenuItem::new(t(T::MenuIniciando), false, None);
    let i_copy = MenuItem::new(t(T::MenuCopiar), true, None);
    let i_pause = MenuItem::new(t(T::MenuPausar), true, None);
    let i_verify = MenuItem::new(t(T::MenuVerificar), true, None);
    let i_verify_dir = MenuItem::new(t(T::MenuVerificarCarpeta), true, None);
    let i_release = MenuItem::new(t(T::MenuLiberar), true, None);
    let i_open = MenuItem::new(t(T::MenuAbrir), true, None);
    let i_dest = MenuItem::new(t(T::MenuDestino), true, None);
    let i_login = MenuItem::new(t(T::MenuSesion), true, None);
    let i_add_account = MenuItem::new(t(T::MenuAnadirCuenta), true, None);
    let i_logout = MenuItem::new(t(T::MenuCerrarSesion), true, None);
    let i_auto = CheckMenuItem::new(t(T::MenuAuto), true, autostart::is_enabled(), None);
    let i_upd_auto = CheckMenuItem::new(t(T::MenuActAuto), updates_allowed, cfg.auto_update, None);
    let i_check = MenuItem::new(t(T::MenuBuscarAct), updates_allowed, None);
    let i_quit = MenuItem::new(t(T::MenuSalir), true, None);
    let menu = Menu::new();
    menu.append_items(&[
        &i_version,
        &PredefinedMenuItem::separator(),
        &i_show,
        &i_state,
        &PredefinedMenuItem::separator(),
        &i_copy,
        &i_pause,
        &i_verify,
        &i_verify_dir,
        &i_release,
        &PredefinedMenuItem::separator(),
        &i_open,
        &i_dest,
        &i_login,
        &i_add_account,
        &i_logout,
        &i_auto,
        &i_upd_auto,
        &i_check,
        &PredefinedMenuItem::separator(),
        &i_quit,
    ])
    .expect("menu");

    // We show the menu ourselves (not tray-icon) so it closes cleanly when clicking outside.
    let mut menu_owner: Option<tao::window::Window> = None;
    let mut tray: Option<TrayIcon> = None;
    let mut panel: Option<Panel> = None;
    let mut state = UiState::no_data(Phase::Idle);
    let mut paused = false;
    let mut last_refresh = Instant::now();
    let mut tooltip = String::from("icopia");
    let mut release: Option<ReleaseProgress> = None;
    let mut wizard: Option<WizardWindow> = None;
    let mut last_wizard = Instant::now();
    // Update ready to install (version, package), last notified version, and retry control.
    let mut pending: Option<(String, std::path::PathBuf)> = None;
    let mut notified: Option<String> = None;
    let mut install_now: Option<std::path::PathBuf> = None;
    let mut install_failed = false;
    // Installer running: `Some(was_paused)` to restore backup state if it fails.
    let mut installing: Option<bool> = None;
    let mut quit_after_install = false;
    let proxy_installer = event_loop.create_proxy();
    let proxy_wizard = event_loop.create_proxy();
    let wizard_loading = Arc::new(AtomicBool::new(false));
    let mut last_upd_check = Instant::now();
    // Requests opening the free-up-space wizard: brings an already active/visible wizard to front
    // immediately, or loads the SQLite inventory on a background thread so the UI never freezes.
    let request_open_wizard = move |wizard: &mut Option<WizardWindow>,
                                    release: &Option<ReleaseProgress>,
                                    preset: Option<FreePreset>| {
        if let Some(a) = wizard.as_mut() {
            let active = a.model.busy()
                || a.model.step == Step::Review && a.model.review == ReviewState::InProgress;
            if a.is_visible() || active {
                a.model.progress = release.clone();
                a.show();
                return;
            }
        }
        if wizard_loading.swap(true, Ordering::SeqCst) {
            return;
        }
        let proxy_w = proxy_wizard.clone();
        let loading_flag = wizard_loading.clone();
        std::thread::spawn(move || {
            let cfg = Config::current();
            let inventory = cfg
                .account_dest()
                .map(|d| d.join(".icopia").join("registro.db"))
                .filter(|r| r.exists())
                .and_then(|r| Registry::open_readonly(&r).ok())
                .and_then(|r| r.release_inventory_for(&cfg).ok())
                .unwrap_or_default();
            let now = chrono::Utc::now().timestamp();
            loading_flag.store(false, Ordering::SeqCst);
            let _ = proxy_w.send_event(Ev::WizardInventory {
                inventory,
                now,
                preset,
            });
        });
    };
    let (tx_wiz, cancel_wiz, control_wiz) = (tx.clone(), cancel.clone(), control.clone());
    let open_folder_wiz = open_folder_fn;
    // Handle wizard requests.
    let handle_wizard = move |act: WizardAction, a: &mut WizardWindow| match act {
        WizardAction::Review(c) => {
            // Stop the current round first (if any); the engine resets it to false.
            cancel_wiz.store(true, Ordering::SeqCst);
            let _ = tx_wiz.send(Command::ReleaseReview(c));
        }
        WizardAction::CancelReview => cancel_wiz.store(true, Ordering::SeqCst),
        WizardAction::Discard => {
            let _ = tx_wiz.send(Command::ReleaseDiscard);
        }
        WizardAction::Execute => {
            control_wiz.pause.store(false, Ordering::SeqCst);
            control_wiz.cancel.store(false, Ordering::SeqCst);
            let _ = tx_wiz.send(Command::ReleaseExecute);
        }
        WizardAction::Pause(yes) => control_wiz.pause.store(yes, Ordering::SeqCst),
        WizardAction::CancelDelete => control_wiz.cancel.store(true, Ordering::SeqCst),
        WizardAction::OpenFile(path) => {
            platform::open(&path);
        }
        // Needs the main window: handled by `show_plan_photos`.
        WizardAction::ShowPhotos(_) => {}
        WizardAction::OpenUrl(url) => {
            let _ = std::process::Command::new("explorer").arg(&url).spawn();
        }
        WizardAction::HideToTray => {
            a.hide();
        }
        WizardAction::OpenFolder => open_folder_wiz(),
        WizardAction::Restore(session) => {
            let _ = tx_wiz.send(Command::ReleaseRestore(session));
        }
        WizardAction::Close => {
            // Nothing deleted yet: cancel review or discard plan.
            match (&a.model.step, &a.model.review) {
                (Step::Review, ReviewState::InProgress) => cancel_wiz.store(true, Ordering::SeqCst),
                (Step::Review | Step::Confirm, ReviewState::Ready(_)) => {
                    let _ = tx_wiz.send(Command::ReleaseDiscard);
                }
                _ => {}
            }
            if !a.model.busy() {
                a.model.step = Step::Choose;
            }
            a.hide();
        }
    };
    let mut set_tooltip: Option<String> = Some(tooltip.clone());

    let (tx_pause, cancel_pause) = (tx.clone(), cancel.clone());
    let toggle_pause = move |paused: &mut bool, i_pause: &MenuItem| {
        if *paused {
            *paused = false;
            i_pause.set_text(t(T::MenuPausar));
            let _ = tx_pause.send(Command::Resume);
        } else {
            *paused = true;
            i_pause.set_text(t(T::MenuReanudar));
            let _ = tx_pause.send(Command::Pause);
            cancel_pause.store(true, Ordering::SeqCst);
        }
    };
    fn open_folder_fn() {
        if let Ok(c) = Config::load() {
            if let Some(d) = c.account_dest().filter(|d| d.is_dir()).or(c.dest) {
                platform::open(&d);
            }
        }
    }
    let open_folder = open_folder_fn;

    event_loop.run(move |event, ev_target, control_flow| {
        let mut wait = Duration::from_millis(200);
        match event {
            Event::NewEvents(StartCause::Init) => {
                tray = Some(
                    TrayIconBuilder::new()
                        .with_menu_on_left_click(false)
                        .with_tooltip("icopia")
                        .with_icon(icon_for(Color::Gray))
                        .build()
                        .expect("tray icon"),
                );
                let start_minimized =
                    std::env::args().any(|a| a == "--minimized" || a == "--oculto");
                let mut main_panel = Panel::new(ev_target);
                if !start_minimized {
                    main_panel.show_window(&state);
                }
                panel = Some(main_panel);
                let owner = tao::window::WindowBuilder::new()
                    .with_visible(false)
                    .with_decorations(false)
                    .with_title("icopia-menu")
                    .build(ev_target)
                    .expect("menu window");
                {
                    use tao::platform::windows::WindowExtWindows;
                    use tray_icon::menu::ContextMenu;
                    // Menu WM_COMMAND messages arrive at this window and muda converts them to MenuEvent.
                    unsafe { menu.attach_menu_subclass_for_hwnd(owner.hwnd()) };
                }
                menu_owner = Some(owner);
            }
            Event::UserEvent(Ev::Ui(UiEvent::State(e))) => {
                // Ignore stale in-flight progress updates arriving right after the user clicked Pause.
                if paused && e.working() {
                    return;
                }
                let txt = e.text();
                i_state.set_text(&txt);
                if let Some(tr) = &tray {
                    if e.color() != state.color() || state.phase == Phase::Idle && state.total == 0
                    {
                        let _ = tr.set_icon(Some(icon_for(e.color())));
                    }
                }
                match e.phase {
                    Phase::SessionExpired if !login_open => {
                        login_open = true;
                        launch_login(&tx, &cancel, paused, false);
                    }
                    // Only listing or copying proves the session is valid again.
                    Phase::Listing { .. } | Phase::Copying { .. } => login_open = false,
                    _ => {}
                }
                if let Some(p) = panel.as_mut() {
                    p.state_changed(&state, &e);
                }
                state = e;
                tooltip = tooltip_text(&state, release.as_ref());
            }
            Event::UserEvent(Ev::Read {
                progress,
                release: l,
            }) => {
                let mut changed = false;
                if let Some(p) = progress {
                    let prev = state.clone();
                    state.update_progress(&p);
                    if state != prev {
                        changed = true;
                    }
                }
                if release != l {
                    release = l;
                    changed = true;
                    if let Some(a) = wizard.as_mut() {
                        a.model.progress = release.clone();
                    }
                    if let Some(p) = panel.as_mut() {
                        p.set_release(release.clone());
                    }
                }
                if changed {
                    tooltip = tooltip_text(&state, release.as_ref());
                }
            }
            Event::UserEvent(Ev::WizardInventory {
                inventory,
                now,
                preset,
            }) => {
                match wizard.as_mut() {
                    Some(a) => {
                        let active = a.model.busy()
                            || a.model.step == Step::Review
                                && a.model.review == ReviewState::InProgress;
                        if !a.is_visible() && !active {
                            a.model.reset(inventory, now);
                        }
                    }
                    None => {
                        wizard = Some(WizardWindow::new(ev_target, Wizard::new(inventory, now)))
                    }
                }
                if let Some(a) = wizard.as_mut() {
                    a.model.progress = release.clone();
                    if let Some(pr) = preset {
                        use icopia::criteria::ReleaseMedia;
                        match pr {
                            FreePreset::AllDownloaded => {
                                a.model
                                    .apply_preset(WizardMode::Days, 0, None, ReleaseMedia::All)
                            }
                            FreePreset::VideosOnly => a.model.apply_preset(
                                WizardMode::Days,
                                0,
                                None,
                                ReleaseMedia::Videos,
                            ),
                            FreePreset::DownloadedPeriods => {
                                let periods = Config::load()
                                    .ok()
                                    .and_then(|c| c.parsed_backup_periods().ok())
                                    .flatten();
                                a.model.apply_preset(
                                    WizardMode::Years,
                                    0,
                                    periods,
                                    ReleaseMedia::All,
                                );
                            }
                            FreePreset::Keep6Months => {
                                a.model
                                    .apply_preset(WizardMode::Days, 2, None, ReleaseMedia::All)
                            }
                            FreePreset::Keep1Year => {
                                a.model
                                    .apply_preset(WizardMode::Days, 3, None, ReleaseMedia::All)
                            }
                            FreePreset::CustomPeriods => {
                                a.model
                                    .apply_preset(WizardMode::Years, 0, None, ReleaseMedia::All)
                            }
                            FreePreset::TargetGb { gb, largest_first } => {
                                a.model.apply_target_gb(gb, largest_first)
                            }
                        }
                    }
                    a.show();
                    a.refresh();
                }
            }
            Event::UserEvent(Ev::Update(ev)) => match ev {
                UpdateEvent::Ready { version, package } => {
                    i_check.set_text(tf(T::MenuActualizarA, &[("v", &version)]));
                    pending = Some((version.clone(), package));
                    install_failed = false;
                    // One notification per version, even if checked again.
                    if notified.as_deref() != Some(version.as_str()) {
                        let auto = Config::load().map(|c| c.auto_update).unwrap_or(true);
                        let text = tf(
                            if auto {
                                T::AvActLista
                            } else {
                                T::AvActListaManual
                            },
                            &[("v", &version)],
                        );
                        notifications::show(t(T::AvActTitulo), &text);
                        notified = Some(version);
                    }
                }
                UpdateEvent::UpToDate if installing.is_some() => {}
                UpdateEvent::UpToDate => notifications::show(
                    t(T::AvActTitulo),
                    &tf(T::AvActAlDia, &[("v", &updater::VERSION)]),
                ),
                UpdateEvent::Error(e) => {
                    notifications::show(t(T::AvActTitulo), &tf(T::AvActError, &[("e", &e)]))
                }
            },
            Event::UserEvent(Ev::InstallerFinished(code)) => {
                let was_paused = installing.take().unwrap_or(false);
                if code == Some(0) {
                    // Succeeded, yet we are still alive (should not happen: installer closes us): quit.
                    quit_after_install = true;
                } else {
                    if !was_paused {
                        let _ = tx.send(Command::Resume);
                    }
                    install_failed = true;
                    let v = pending.as_ref().map(|p| p.0.clone()).unwrap_or_default();
                    notifications::show(
                        t(T::AvActTitulo),
                        &tf(T::AvActFalloInstalar, &[("v", &v)]),
                    );
                }
            }
            Event::UserEvent(Ev::Ui(UiEvent::Notice { title, text })) => {
                notifications::show(&title, &text)
            }
            Event::UserEvent(Ev::Ui(UiEvent::Release(e))) => {
                if let Some(a) = wizard.as_mut() {
                    a.model.event(e);
                    a.refresh();
                }
            }
            Event::UserEvent(Ev::Tray(
                TrayIconEvent::Enter { rect, .. } | TrayIconEvent::Move { rect, .. },
            )) => {
                if let Some(p) = panel.as_mut() {
                    p.icon_notice(center_of(&rect));
                }
            }
            Event::UserEvent(Ev::Tray(TrayIconEvent::Leave { .. })) => {
                if let Some(p) = panel.as_mut() {
                    p.icon_left();
                }
            }
            Event::UserEvent(Ev::Tray(TrayIconEvent::Click {
                button: MouseButton::Right,
                button_state: MouseButtonState::Up,
                ..
            })) => {
                if let Some(d) = &menu_owner {
                    use tao::platform::windows::WindowExtWindows;
                    show_menu(&menu, d.hwnd());
                }
            }
            Event::UserEvent(Ev::Tray(TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                rect,
                ..
            })) => {
                if let Some(p) = panel.as_mut() {
                    p.toggle(center_of(&rect), &state);
                }
            }
            // The second kind: a screen reader asked for something.
            ev @ (Event::WindowEvent { .. } | Event::RedrawRequested(_))
                if panel.as_ref().is_some_and(|p| match &ev {
                    Event::WindowEvent { window_id, .. } => p.id() == *window_id,
                    Event::RedrawRequested(id) => p.id() == *id && p.asked(),
                    _ => false,
                }) =>
            {
                let p = panel.as_mut().expect("panel");
                let action = match &ev {
                    Event::WindowEvent { event, .. } => p.event(event, &state),
                    _ => p.answer(&state),
                };
                match action {
                    Some(Action::Primary(PrimaryAction::Pause)) => {
                        paused = true;
                        i_pause.set_text(t(T::MenuReanudar));
                        cancel.store(true, Ordering::SeqCst);
                        let _ = tx.send(Command::Pause);
                        // Immediate visual feedback so the UI does not appear stuck while active I/O winds down.
                        state.phase = Phase::Paused;
                        i_state.set_text(state.text());
                        if let Some(tr) = &tray {
                            let _ = tr.set_icon(Some(icon_for(state.color())));
                        }
                        tooltip = tooltip_text(&state, release.as_ref());
                        p.refresh(&state);
                    }
                    Some(Action::Primary(PrimaryAction::Resume)) => {
                        paused = false;
                        i_pause.set_text(t(T::MenuPausar));
                        cancel.store(false, Ordering::SeqCst);
                        let _ = tx.send(Command::Resume);
                        p.refresh(&state);
                    }
                    Some(Action::Primary(PrimaryAction::CheckNow)) => {
                        paused = false;
                        i_pause.set_text(t(T::MenuPausar));
                        let _ = tx.send(Command::CopyNow);
                    }
                    Some(Action::Primary(PrimaryAction::SignIn)) => {
                        launch_login(&tx, &cancel, paused, false);
                    }
                    Some(Action::AddAccount) => {
                        launch_login(&tx, &cancel, paused, true);
                    }
                    Some(Action::SwitchAccount(email)) => {
                        match Config::load().and_then(|mut c| {
                            c.add_account(&email);
                            c.save()
                        }) {
                            Ok(()) => {
                                login_open = false;
                                paused = false;
                                i_pause.set_text(t(T::MenuPausar));
                                restart_after_config_change(&tx, &cancel);
                            }
                            Err(e) => {
                                notifications::show("iCopy", &tf(T::LogNoGuardada, &[("e", &e)]))
                            }
                        }
                        p.reload_accounts();
                        p.refresh(&state);
                    }
                    Some(Action::Logout) => {
                        match Config::load() {
                            Ok(mut c) => {
                                if let Some(id) = c.apple_id.clone() {
                                    c.remove_account(&id);
                                    match c.save() {
                                        Ok(()) => {
                                            config::clear_session_for(&id);
                                            cancel.store(true, Ordering::SeqCst);
                                            login_open = c.apple_id.is_none();
                                            let _ = tx.send(Command::CopyNow);
                                        }
                                        Err(e) => notifications::show(
                                            "iCopy",
                                            &tf(T::LogNoGuardada, &[("e", &e)]),
                                        ),
                                    }
                                }
                            }
                            Err(e) => {
                                notifications::show("iCopy", &tf(T::LogNoGuardada, &[("e", &e)]))
                            }
                        }
                        p.reload_accounts();
                        p.refresh(&state);
                    }
                    Some(Action::ChangeDest) => {
                        if let Some(dir) = rfd::FileDialog::new()
                            .set_title(t(T::DlgNuevoDestino))
                            .pick_folder()
                        {
                            match Config::load().and_then(|mut c| {
                                c.dest = Some(dir);
                                c.save()
                            }) {
                                Ok(()) => {
                                    restart_after_config_change(&tx, &cancel);
                                }
                                Err(e) => notifications::show(
                                    "iCopy",
                                    &tf(T::LogNoGuardada, &[("e", &e)]),
                                ),
                            }
                            p.reload_accounts();
                            p.refresh(&state);
                        }
                    }
                    Some(Action::SettingsChanged) => {
                        let c = Config::current();
                        i_auto.set_checked(autostart::is_enabled());
                        i_upd_auto.set_checked(c.auto_update);
                        // Hidden photos stop being copied right away, also in a round started by hand.
                        let working = matches!(state.phase, Phase::Listing { .. } | Phase::Copying { .. });
                        if (c.auto_check || working && !c.backup_hidden) && !paused {
                            restart_after_config_change(&tx, &cancel);
                        }
                    }
                    Some(Action::ScanAccount) => {
                        let choice = rfd::MessageDialog::new().set_description(t(T::InventoryScope))
                            .set_buttons(rfd::MessageButtons::YesNoCancelCustom(t(T::VerifyGlobal).into(), t(T::VerifySelected).into(), t(T::VerifyCancel).into())).show();
                        let command = if choice == rfd::MessageDialogResult::Custom(t(T::VerifyGlobal).into()) {
                            Command::ScanAll
                        } else if choice == rfd::MessageDialogResult::Custom(t(T::VerifySelected).into()) {
                            Command::ScanOnly
                        } else { return; };
                        paused = false;
                        i_pause.set_text(t(T::MenuPausar));
                        cancel.store(true, Ordering::SeqCst);
                        let _ = tx.send(command);
                    }
                    Some(Action::OpenFolder) => {
                        open_folder();
                    }
                    Some(Action::OpenFile(path)) => platform::open(&path),
                    Some(Action::ChooseMirror) => {
                        if choose_mirror() {
                            let _ = tx.send(Command::Mirror);
                            p.mirror_changed();
                            p.refresh(&state);
                        }
                    }
                    Some(Action::StopMirror) => {
                        if Config::load().is_ok_and(|mut c| {
                            c.mirror = None;
                            save_or_notify(&c)
                        }) {
                            p.mirror_changed();
                            p.refresh(&state);
                        }
                    }
                    Some(Action::Recover) => {
                        let choice = rfd::MessageDialog::new()
                            .set_title(t(T::HerrRecuperar))
                            .set_description(t(T::DlgRecuperar))
                            .set_buttons(rfd::MessageButtons::OkCancel)
                            .show();
                        if choice == rfd::MessageDialogResult::Ok {
                            paused = false;
                            i_pause.set_text(t(T::MenuPausar));
                            cancel.store(true, Ordering::SeqCst);
                            let _ = tx.send(Command::Recover);
                        }
                    }
                    Some(Action::Release) => {
                        request_open_wizard(&mut wizard, &release, None);
                    }
                    Some(Action::ReleaseTogglePause) => {
                        let next = !control.pause.load(Ordering::SeqCst);
                        control.pause.store(next, Ordering::SeqCst);
                        if let Some(a) = wizard.as_mut() {
                            a.model.paused = next;
                            a.refresh();
                        }
                        if let Some(r) = release.as_mut() {
                            r.paused = next;
                            p.set_release(Some(r.clone()));
                        }
                        p.refresh(&state);
                    }
                    Some(Action::ReleasePreset(preset)) => {
                        request_open_wizard(&mut wizard, &release, Some(preset));
                    }
                    Some(Action::VerifyAll) => {
                        let choice = rfd::MessageDialog::new()
                            .set_title(t(T::LibTabVerificar))
                            .set_description(t(T::VerifyScope))
                            .set_buttons(rfd::MessageButtons::YesNoCancelCustom(
                                t(T::VerifyGlobal).into(), t(T::VerifySelected).into(), t(T::VerifyCancel).into(),
                            )).show();
                        if choice == rfd::MessageDialogResult::Custom(t(T::VerifyGlobal).into()) {
                            let _ = tx.send(Command::Verify);
                        } else if choice == rfd::MessageDialogResult::Custom(t(T::VerifySelected).into()) {
                            let _ = tx.send(Command::VerifyPeriods);
                        }
                    }
                    Some(Action::ResetAndVerify) => {
                        let _ = tx.send(Command::ResetAndVerify);
                    }
                    Some(Action::VerifyFolder) => {
                        if let Some(dir) = rfd::FileDialog::new()
                            .set_title(t(T::DlgVerificarCarpeta))
                            .pick_folder()
                        {
                            let _ = tx.send(Command::VerifyIn(dir));
                        }
                    }
                    Some(Action::RestoreSession(session)) => {
                        let _ = tx.send(Command::ReleaseRestore(session));
                    }
                    None => {}
                }
                if matches!(
                    ev,
                    Event::WindowEvent { event: WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }, .. }
                ) {
                    p.refresh(&state);
                }
            }
            Event::WindowEvent {
                window_id, event, ..
            } if wizard.as_ref().is_some_and(|a| a.id() == window_id) => {
                let a = wizard.as_mut().expect("wizard");
                if let Some(act) = a.event(&event) {
                    show_plan_photos(&act, panel.as_mut(), &state);
                    handle_wizard(act, a);
                }
            }
            Event::RedrawRequested(id) if wizard.as_ref().is_some_and(|a| a.id() == id) => {
                if let Some(a) = wizard.as_mut() {
                    if let Some(act) = a.answer() {
                        show_plan_photos(&act, panel.as_mut(), &state);
                        handle_wizard(act, a);
                    }
                    a.refresh();
                }
            }
            Event::RedrawRequested(id) if panel.as_ref().is_some_and(|p| p.id() == id) => {
                if let Some(p) = panel.as_mut() {
                    p.refresh(&state);
                }
            }
            _ => {}
        }
        if let Some(p) = panel.as_mut() {
            p.poll_mouse(
                &state,
                tray.as_ref().and_then(|t| t.rect()).map(|r| Rect {
                    x0: r.position.x as i32,
                    y0: r.position.y as i32,
                    x1: r.position.x as i32 + r.size.width as i32,
                    y1: r.position.y as i32 + r.size.height as i32,
                }),
            );
            if p.mouse_pending() {
                wait = wait.min(Duration::from_millis(50));
            }
            let want = Some(tooltip.clone());
            if want != set_tooltip {
                if let Some(tr) = &tray {
                    let _ = tr.set_tooltip(want.as_deref());
                }
                set_tooltip = want;
            }
            panel_open.store(
                p.is_visible() || wizard.as_ref().is_some_and(|a| a.is_visible()),
                Ordering::Relaxed,
            );
            p.sample();
            if p.is_visible() {
                let every = p.interval(&state);
                if last_refresh.elapsed() >= every {
                    last_refresh = Instant::now();
                    p.refresh(&state);
                }
                wait = wait.min(every);
            }
        }
        if let Some(a) = wizard.as_mut().filter(|a| a.is_visible()) {
            if let Some(act) = a.tick() {
                show_plan_photos(&act, panel.as_mut(), &state);
                handle_wizard(act, a);
            }
            let every = a.interval();
            if last_wizard.elapsed() >= every {
                last_wizard = Instant::now();
                a.refresh();
            }
            wait = wait.min(every);
        }
        *control_flow = ControlFlow::WaitUntil(Instant::now() + wait);
        while let Ok(ev) = MenuEvent::receiver().try_recv() {
            let id = ev.id;
            if id == *i_show.id() {
                if let Some(p) = panel.as_mut() {
                    p.show_window(&state);
                }
            } else if id == *i_copy.id() {
                paused = false;
                i_pause.set_text(t(T::MenuPausar));
                let _ = tx.send(Command::CopyNow);
            } else if id == *i_pause.id() {
                toggle_pause(&mut paused, &i_pause);
                if paused {
                    state.phase = Phase::Paused;
                    i_state.set_text(state.text());
                    if let Some(tr) = &tray {
                        let _ = tr.set_icon(Some(icon_for(state.color())));
                    }
                    tooltip = tooltip_text(&state, release.as_ref());
                } else {
                    cancel.store(false, Ordering::SeqCst);
                }
                if let Some(p) = panel.as_mut() {
                    p.refresh(&state);
                }
            } else if id == *i_verify.id() {
                let _ = tx.send(Command::Verify);
            } else if id == *i_verify_dir.id() {
                if let Some(dir) = rfd::FileDialog::new()
                    .set_title(t(T::DlgVerificarCarpeta))
                    .pick_folder()
                {
                    let _ = tx.send(Command::VerifyIn(dir));
                }
            } else if id == *i_release.id() {
                if let Some(p) = panel.as_mut() {
                    p.hide();
                }
                request_open_wizard(&mut wizard, &release, None);
            } else if id == *i_login.id() {
                launch_login(&tx, &cancel, paused, false);
            } else if id == *i_add_account.id() {
                launch_login(&tx, &cancel, paused, true);
            } else if id == *i_logout.id() {
                match Config::load() {
                    Ok(mut c) => {
                        if let Some(acc) = c.apple_id.clone() {
                            c.remove_account(&acc);
                            match c.save() {
                                Ok(()) => {
                                    config::clear_session_for(&acc);
                                    cancel.store(true, Ordering::SeqCst);
                                    login_open = c.apple_id.is_none();
                                    let _ = tx.send(Command::CopyNow);
                                }
                                Err(e) => notifications::show(
                                    "iCopy",
                                    &tf(T::LogNoGuardada, &[("e", &e)]),
                                ),
                            }
                        }
                    }
                    Err(e) => notifications::show("iCopy", &tf(T::LogNoGuardada, &[("e", &e)])),
                }
                if let Some(p) = panel.as_mut() {
                    p.reload_accounts();
                    p.refresh(&state);
                }
            } else if id == *i_open.id() {
                open_folder();
            } else if id == *i_dest.id() {
                if let Some(dir) = rfd::FileDialog::new()
                    .set_title(t(T::DlgNuevoDestino))
                    .pick_folder()
                {
                    match Config::load().and_then(|mut c| {
                        c.dest = Some(dir);
                        c.save()
                    }) {
                        Ok(()) => {
                            cancel.store(true, Ordering::SeqCst);
                            let _ = tx.send(Command::CopyNow);
                        }
                        Err(e) => notifications::show("iCopy", &tf(T::LogNoGuardada, &[("e", &e)])),
                    }
                }
            } else if id == *i_auto.id() {
                if let Err(e) = autostart::set_enabled(i_auto.is_checked()) {
                    i_auto.set_checked(autostart::is_enabled());
                    notifications::show("iCopy", &tf(T::LogNoGuardada, &[("e", &e)]));
                }
            } else if id == *i_upd_auto.id() {
                let desired = i_upd_auto.is_checked();
                if let Err(e) = Config::load().and_then(|mut c| {
                    c.auto_update = desired;
                    c.save()
                }) {
                    i_upd_auto.set_checked(!desired);
                    notifications::show("iCopy", &tf(T::LogNoGuardada, &[("e", &e)]));
                }
            } else if id == *i_check.id() {
                match &pending {
                    // Already downloaded and verified: install (backup, if any, resumes on its own afterwards)...
                    Some(_) if installing.is_some() => {}
                    Some((_, package)) => {
                        if update_thread::is_releasing(
                            release.as_ref(),
                            chrono::Utc::now().timestamp(),
                        ) {
                            // ...except while deleting in iCloud.
                            notifications::show(t(T::AvActTitulo), t(T::AvActLiberando));
                        } else {
                            install_now = Some(package.clone());
                        }
                    }
                    None => {
                        let _ = tx_check.send(());
                    }
                }
            } else if id == *i_quit.id() {
                cancel.store(true, Ordering::SeqCst);
                let _ = tx.send(Command::Quit);
                tray.take();
                *control_flow = ControlFlow::Exit;
            }
        }
        // Automatic install: only when nothing is running and no windows are open.
        if install_now.is_none()
            && installing.is_none()
            && !install_failed
            && last_upd_check.elapsed() >= Duration::from_secs(5)
        {
            last_upd_check = Instant::now();
            if let Some((_, package)) = &pending {
                if Config::load().map(|c| c.auto_update).unwrap_or(true) {
                    let moment = Moment {
                        copying: matches!(
                            state.phase,
                            Phase::Listing { .. } | Phase::Copying { .. } | Phase::Verifying { .. } | Phase::Mirroring { .. }
                        ),
                        paused,
                        releasing: update_thread::is_releasing(
                            release.as_ref(),
                            chrono::Utc::now().timestamp(),
                        ),
                        window_open: OPEN_CHILDREN.load(Ordering::SeqCst) > 0
                            || wizard
                                .as_ref()
                                .is_some_and(|a| a.is_visible() || a.model.busy()),
                    };
                    if quiet_moment(moment) {
                        install_now = Some(package.clone());
                    }
                }
            }
        }
        if let Some(package) = install_now.take() {
            // Backup is paused (just like when opening login) and the app does NOT exit: the installer
            // closes it, replaces the files, and relaunches it. If it fails, we stay alive, resume, and notify.
            if !paused {
                let _ = tx.send(Command::Pause);
                cancel.store(true, Ordering::SeqCst);
            }
            match updater::apply(&package) {
                Ok(mut child) => {
                    installing = Some(paused);
                    let proxy = proxy_installer.clone();
                    std::thread::spawn(move || {
                        let code = child.wait().ok().and_then(|s| s.code());
                        let _ = proxy.send_event(Ev::InstallerFinished(code));
                    });
                }
                Err(e) => {
                    if !paused {
                        let _ = tx.send(Command::Resume);
                    }
                    install_failed = true;
                    notifications::show(
                        t(T::AvActTitulo),
                        &tf(T::AvActError, &[("e", &format!("{e:#}"))]),
                    );
                }
            }
        }
        if quit_after_install {
            cancel.store(true, Ordering::SeqCst);
            let _ = tx.send(Command::Quit);
            tray.take();
            *control_flow = ControlFlow::Exit;
        }
    });
}
