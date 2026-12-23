//! iCopy in the macOS menu bar. Backup status is shown in the menu itself (without the Windows
//! floating panel). "Free up iCloud space" arrives in the next version.
use icopia::bridge::Bridge;
use icopia::config::{self, Config};
use icopia::i18n::{t, tf, T};
use icopia::logger;
use icopia::platform;
use icopia::registry::Registry;
use icopia::release::DeleteControl;
use icopia::release_progress;
use icopia::source::IcloudSource;
use icopia::tray::engine_thread::{self, Command};
use icopia::tray::state::{Phase, UiEvent, UiState};
use icopia::tray::update_thread::{self, UpdateEvent};
use icopia::tray::{autostart, icon, notifications};
use icopia::updater::{self, quiet_moment, Moment};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use tao::event::{Event, StartCause};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

enum Ev {
    Ui(UiEvent),
    /// The sign-in window closed (whether successfully or not).
    LoginClosed,
    Update(UpdateEvent),
}

/// Open sign-in windows: an automatic update must not close them on anyone.
static OPEN_LOGINS: AtomicUsize = AtomicUsize::new(0);

/// Is a "free up space" operation alive (e.g. `icopia liberar` in a Terminal)? Read from registry.
fn releasing_now() -> bool {
    let Some(path) = Config::load().ok().and_then(|c| c.account_dest()).map(|d| d.join(".icopia").join("registro.db")) else {
        return false;
    };
    let progress = path
        .exists()
        .then(|| Registry::open_readonly(&path).ok())
        .flatten()
        .and_then(|r| release_progress::read(&r));
    update_thread::is_releasing(progress.as_ref(), chrono::Utc::now().timestamp())
}

/// Template icon (black on transparent) at 2x the menu bar size (22 pt).
fn bar_icon() -> Icon {
    let n = 44;
    Icon::from_rgba(icon::template(n), n, n).expect("valid icon")
}

/// Opens the sign-in window, pausing backup while it is open.
fn launch_login(tx: &mpsc::Sender<Command>, cancel: &AtomicBool, already_paused: bool, new_account: bool, proxy: tao::event_loop::EventLoopProxy<Ev>) {
    if !already_paused {
        // Command first, then `cancel`: so the engine thread cannot miss the pause.
        let _ = tx.send(Command::Pause);
        cancel.store(true, Ordering::SeqCst);
    }
    let tx = tx.clone();
    OPEN_LOGINS.fetch_add(1, Ordering::SeqCst);
    std::thread::spawn(move || {
        let mut cmd = std::process::Command::new(platform::sibling_exe("icopia-login"));
        if new_account {
            cmd.arg("--new");
        }
        let _ = cmd.status();
        OPEN_LOGINS.fetch_sub(1, Ordering::SeqCst);
        if !already_paused {
            let _ = tx.send(Command::Resume);
        }
        let _ = proxy.send_event(Ev::LoginClosed);
    });
}

/// Second menu line while copying: "64 % · 182 of 285 GB".
fn detail(e: &UiState) -> Option<String> {
    let copying = matches!(e.phase, Phase::Listing { .. } | Phase::Copying { .. } | Phase::Verifying { .. } | Phase::Mirroring { .. });
    let p = e.percent()?;
    copying.then(|| {
        let gb = |b: u64| b as f64 / 1e9;
        if e.detail.total_bytes > 0 {
            format!("{p} % · {:.0} of {:.0} GB", gb(e.detail.verified_bytes), gb(e.detail.total_bytes))
        } else {
            format!("{p} %")
        }
    })
}

/// Changes a setting and saves it; if it cannot, says so. `true` = saved.
fn save(change: impl FnOnce(&mut Config)) -> bool {
    Config::update(change).map_err(|e| notifications::show("iCopy", &tf(T::LogNoGuardada, &[("e", &format!("{e:#}"))]))).is_ok()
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
        if let Some(p) = rfd::FileDialog::new().set_title(t(T::DlgDestino)).pick_folder() {
            cfg.dest = Some(p);
            let _ = cfg.save();
        }
    }

    let mut event_loop = EventLoopBuilder::<Ev>::with_user_event().build();
    // Menu bar app: no Dock icon and no application menu.
    event_loop.set_activation_policy(ActivationPolicy::Accessory);
    let proxy = Mutex::new(event_loop.create_proxy());
    let proxy_login = event_loop.create_proxy();

    let (tx, rx) = mpsc::channel::<Command>();
    let cancel = Arc::new(AtomicBool::new(false));
    engine_thread::spawn_with(
        rx,
        cancel.clone(),
        Arc::new(DeleteControl::default()),
        Box::new(Config::current),
        Box::new(|cfg: &Config| {
            let id = cfg.apple_id.as_deref().ok_or_else(|| anyhow::anyhow!("no Apple ID"))?;
            Ok(Box::new(Bridge::start(id, &config::session_dir(), &config::bridge_log())?) as Box<dyn IcloudSource>)
        }),
        Box::new(move |e| {
            let _ = proxy.lock().unwrap().send_event(Ev::Ui(e));
        }),
    );

    let i_version = MenuItem::new(format!("iCopy {}", env!("CARGO_PKG_VERSION")), false, None);
    let i_state = MenuItem::new(t(T::MenuIniciando), false, None);
    let i_detail = MenuItem::new("", false, None);
    let i_copy = MenuItem::new(t(T::MenuCopiar), true, None);
    let i_pause = MenuItem::new(t(T::MenuPausar), true, None);
    let i_verify = MenuItem::new(t(T::MenuVerificar), true, None);
    let i_verify_dir = MenuItem::new(t(T::MenuVerificarCarpeta), true, None);
    let i_open = MenuItem::new(t(T::MenuAbrir), true, None);
    let i_dest = MenuItem::new(t(T::MenuDestino), true, None);
    let i_login = MenuItem::new(t(T::MenuSesion), true, None);
    let i_add_account = MenuItem::new(t(T::MenuAnadirCuenta), true, None);
    let i_logout = MenuItem::new(t(T::MenuCerrarSesion), true, None);
    let i_sync_all = CheckMenuItem::new(t(T::CuentasSyncTodas), true, cfg.sync_all_accounts, None);
    let i_auto_check = CheckMenuItem::new(t(T::AjustesAutoCheck), true, cfg.auto_check, None);
    let i_hidden = CheckMenuItem::new(t(T::OcultasCopiar), true, cfg.backup_hidden, None);
    let i_auto_save = CheckMenuItem::new(t(T::AjustesAutoSave), true, cfg.auto_save, None);
    let i_diag = MenuItem::new(t(T::BotExportarDiag), true, None);
    let i_auto = CheckMenuItem::new(t(T::MenuAutoMac), true, autostart::is_enabled(), None);
    // Updates: only from iCopy.app and in release (or with ICOPIA_URL_ACTUALIZACIONES).
    let (tx_check, rx_check) = mpsc::channel::<()>();
    let allowed = updater::allowed();
    if allowed {
        let proxy_upd = Mutex::new(event_loop.create_proxy());
        update_thread::spawn(rx_check, config::app_dir().join("actualizaciones"), move |e| {
            let _ = proxy_upd.lock().unwrap().send_event(Ev::Update(e));
        });
    }
    let i_upd_auto = CheckMenuItem::new(t(T::MenuActAuto), allowed, cfg.auto_update, None);
    let i_check = MenuItem::new(t(T::MenuBuscarAct), allowed, None);
    let i_quit = MenuItem::new(t(T::MenuSalir), true, None);
    let menu = Menu::new();
    menu.append_items(&[
        &i_version,
        &PredefinedMenuItem::separator(),
        &i_state,
        &i_detail,
        &PredefinedMenuItem::separator(),
        &i_copy,
        &i_pause,
        &i_verify,
        &i_verify_dir,
        &PredefinedMenuItem::separator(),
        &i_open,
        &i_dest,
        &i_login,
        &i_add_account,
        &i_logout,
        &i_sync_all,
        &PredefinedMenuItem::separator(),
        &i_auto_check,
        &i_auto_save,
        &i_hidden,
        &i_diag,
        &i_auto,
        &i_upd_auto,
        &i_check,
        &PredefinedMenuItem::separator(),
        &i_quit,
    ])
    .expect("menu");

    let mut tray: Option<TrayIcon> = None;
    let mut paused = false;
    // Without an Apple ID, prompt sign-in right away; with one, if the session expired the engine reports it.
    let mut login_open = cfg.apple_id.is_none();
    if login_open {
        launch_login(&tx, &cancel, false, false, proxy_login.clone());
    }
    let mut last_tooltip = Instant::now();
    // Update ready (version, already verified zip), last notified version, and retry control.
    let mut pending: Option<(String, std::path::PathBuf)> = None;
    let mut notified: Option<String> = None;
    let mut install_now = false;
    let mut install_failed = false;
    let mut last_upd_check = Instant::now();
    let mut copying = false;
    // The previous version left behind by an update is no longer needed.
    if let Some(b) = std::env::current_exe().ok().and_then(|e| updater::macos::bundle_of(&e)) {
        updater::macos::cleanup_old(&b);
    }

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(200));
        match event {
            Event::NewEvents(StartCause::Init) => {
                // On macOS the icon is created once the loop is running.
                tray = Some(
                    TrayIconBuilder::new()
                        .with_menu(Box::new(menu.clone()))
                        .with_menu_on_left_click(true)
                        .with_icon(bar_icon())
                        .with_icon_as_template(true)
                        .with_tooltip("iCopy")
                        .build()
                        .expect("menu bar icon"),
                );
            }
            Event::UserEvent(Ev::Ui(UiEvent::State(e))) => {
                i_state.set_text(e.text());
                let d = detail(&e);
                i_detail.set_text(d.clone().unwrap_or_default());
                i_detail.set_enabled(false);
                match e.phase {
                    Phase::SessionExpired if !login_open => {
                        login_open = true;
                        launch_login(&tx, &cancel, paused, false, proxy_login.clone());
                    }
                    // Only listing or copying proves the session is valid again.
                    Phase::Listing { .. } | Phase::Copying { .. } => login_open = false,
                    _ => {}
                }
                copying = matches!(e.phase, Phase::Listing { .. } | Phase::Copying { .. } | Phase::Verifying { .. } | Phase::Mirroring { .. });

                if last_tooltip.elapsed() >= Duration::from_secs(1) {
                    last_tooltip = Instant::now();
                    if let Some(tr) = &tray {
                        let _ = tr.set_tooltip(Some(format!("iCopy — {}", e.text())));
                    }
                }
            }
            Event::UserEvent(Ev::Ui(UiEvent::Notice { title, text })) => notifications::show(&title, &text),
            Event::UserEvent(Ev::LoginClosed) => {
                // If the session is still expired, the next round will report it; do not reopen in a loop.
            }
            Event::UserEvent(Ev::Update(ev)) => match ev {
                UpdateEvent::Ready { version, package } => {
                    i_check.set_text(tf(T::MenuActualizarA, &[("v", &version)]));
                    pending = Some((version.clone(), package));
                    install_failed = false;
                    if notified.as_deref() != Some(version.as_str()) {
                        let auto = Config::load().map(|c| c.auto_update).unwrap_or(true);
                        let text = tf(if auto { T::AvActLista } else { T::AvActListaManual }, &[("v", &version)]);
                        notifications::show(t(T::AvActTitulo), &text);
                        notified = Some(version);
                    }
                }
                UpdateEvent::UpToDate => notifications::show(t(T::AvActTitulo), &tf(T::AvActAlDia, &[("v", &updater::VERSION)])),
                UpdateEvent::Error(e) => notifications::show(t(T::AvActTitulo), &tf(T::AvActError, &[("e", &e)])),
            },
            _ => {}
        }
        while let Ok(ev) = MenuEvent::receiver().try_recv() {
            let id = ev.id;
            if id == *i_copy.id() {
                paused = false;
                i_pause.set_text(t(T::MenuPausar));
                let _ = tx.send(Command::CopyNow);
            } else if id == *i_pause.id() {
                paused = !paused;
                if paused {
                    i_pause.set_text(t(T::MenuReanudar));
                    let _ = tx.send(Command::Pause);
                    cancel.store(true, Ordering::SeqCst);
                } else {
                    i_pause.set_text(t(T::MenuPausar));
                    let _ = tx.send(Command::Resume);
                }
            } else if id == *i_verify.id() {
                let _ = tx.send(Command::Verify);
            } else if id == *i_verify_dir.id() {
                if let Some(dir) = rfd::FileDialog::new().set_title(t(T::DlgVerificarCarpeta)).pick_folder() {
                    let _ = tx.send(Command::VerifyIn(dir));
                }
            } else if id == *i_open.id() {
                if let Ok(c) = Config::load() {
                    if let Some(d) = c.account_dest().filter(|d| d.is_dir()).or(c.dest) {
                        platform::open(&d);
                    }
                }
            } else if id == *i_dest.id() {
                if let Some(p) = rfd::FileDialog::new().set_title(t(T::DlgNuevoDestino)).pick_folder() {
                    if save(|c| c.dest = Some(p)) {
                        cancel.store(true, Ordering::SeqCst);
                        let _ = tx.send(Command::CopyNow);
                    }
                }
            } else if id == *i_login.id() {
                launch_login(&tx, &cancel, paused, false, proxy_login.clone());
            } else if id == *i_add_account.id() {
                launch_login(&tx, &cancel, paused, true, proxy_login.clone());
            } else if id == *i_logout.id() {
                let mut out = None;
                let saved = save(|c| {
                    out = c.apple_id.clone();
                    if let Some(acc) = &out {
                        c.remove_account(acc);
                    }
                });
                if saved {
                    login_open = Config::current().apple_id.is_none();
                    if let Some(acc) = out {
                        config::clear_session_for(&acc);
                    }
                    cancel.store(true, Ordering::SeqCst);
                    let _ = tx.send(Command::CopyNow);
                }
            } else if id == *i_sync_all.id() {
                if !save(|c| c.sync_all_accounts = i_sync_all.is_checked()) {
                    i_sync_all.set_checked(!i_sync_all.is_checked());
                }
            } else if id == *i_auto_check.id() {
                if !save(|c| c.auto_check = i_auto_check.is_checked()) {
                    i_auto_check.set_checked(!i_auto_check.is_checked());
                }
            } else if id == *i_auto_save.id() {
                if !save(|c| c.auto_save = i_auto_save.is_checked()) {
                    i_auto_save.set_checked(!i_auto_save.is_checked());
                }
            } else if id == *i_hidden.id() {
                if !save(|c| c.backup_hidden = i_hidden.is_checked()) {
                    i_hidden.set_checked(!i_hidden.is_checked());
                } else if !paused && (copying || Config::current().auto_check) {
                    cancel.store(true, Ordering::SeqCst);
                    let _ = tx.send(Command::Reconfigure);
                }
            } else if id == *i_diag.id() {
                if icopia::diag::export_bundle(&config::app_dir()).is_ok() {
                    platform::open(&config::app_dir());
                }
            } else if id == *i_auto.id() {
                let _ = autostart::set_enabled(i_auto.is_checked());
            } else if id == *i_upd_auto.id() {
                if !save(|c| c.auto_update = i_upd_auto.is_checked()) {
                    i_upd_auto.set_checked(!i_upd_auto.is_checked());
                }
            } else if id == *i_check.id() {
                if pending.is_some() {
                    if releasing_now() {
                        notifications::show(t(T::AvActTitulo), t(T::AvActLiberando));
                    } else {
                        install_now = true;
                    }
                } else {
                    let _ = tx_check.send(());
                }
            } else if id == *i_quit.id() {
                cancel.store(true, Ordering::SeqCst);
                let _ = tx.send(Command::Quit);
                tray.take();
                *control_flow = ControlFlow::Exit;
            }
        }
        // Automatic install: only when everything is quiet (no copy, pause, deletion, or open login).
        if pending.is_some() && !install_now && !install_failed && last_upd_check.elapsed() >= Duration::from_secs(5) {
            last_upd_check = Instant::now();
            if Config::load().map(|c| c.auto_update).unwrap_or(true) {
                let moment = Moment {
                    copying,
                    paused,
                    releasing: releasing_now(),
                    window_open: OPEN_LOGINS.load(Ordering::SeqCst) > 0,
                };
                install_now = quiet_moment(moment);
            }
        }
        if std::mem::take(&mut install_now) {
            if let Some((v, zip)) = pending.clone() {
                // Stop the engine before replacing the app files.
                cancel.store(true, Ordering::SeqCst);
                let _ = tx.send(Command::Pause);
                match updater::macos::apply(&zip) {
                    Ok(()) => {
                        let _ = tx.send(Command::Quit);
                        tray.take();
                        *control_flow = ControlFlow::Exit;
                    }
                    Err(e) => {
                        if !paused {
                            let _ = tx.send(Command::Resume);
                        }
                        install_failed = true;
                        notifications::show(t(T::AvActTitulo), &format!("{} ({e:#})", tf(T::AvActFalloInstalar, &[("v", &v)])));
                    }
                }
            }
        }
    });
}
