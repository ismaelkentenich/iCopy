//! macOS sign-in window: the `recursos/web/login.html` page in a webview (WKWebView).
//! Same behavior as Windows: checks the saved session, asks for Apple ID and password,
//! then the 6-digit code, saves the Apple ID, and exits with 0 if signed in (1 otherwise).
//! The password only passes through memory on its way to the bridge: it is never logged or saved.
use base64::{engine::general_purpose::STANDARD, Engine};
use icopia::bridge::Bridge;
use icopia::config::{self, Config};
use icopia::i18n::{t, tf, T};
use icopia::login::{check_session, LoginFlow, SessionState, Step};
use icopia::platform;
use serde_json::{json, Value};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;
use tao::dpi::LogicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
use tao::window::WindowBuilder;
use wry::WebViewBuilder;

const HTML: &str = include_str!("../../../recursos/web/login.html");
const ICON: &[u8] = include_bytes!("../../../assets/icopia-aviso.png");

enum Command {
    Check(String),
    SignIn { apple_id: String, password: String },
    Code(String),
}

enum Reply {
    Session(SessionState),
    Step(Step),
    Close,
}

enum Ev {
    Reply(Reply),
    Page(Value),
}

/// Performs blocking bridge calls off the window thread. Same as on Windows.
fn worker(rx: Receiver<Command>, proxy: EventLoopProxy<Ev>) {
    let send = |r| {
        let _ = proxy.send_event(Ev::Reply(r));
    };
    let mut flow: Option<LoginFlow<Bridge>> = None;
    let mut apple_id = String::new();
    for cmd in rx {
        let mut step = match cmd {
            Command::Check(id) => {
                let r = match Bridge::start(&id, &config::session_dir(), &config::bridge_log()) {
                    Ok(mut p) => check_session(&mut p),
                    Err(e) => SessionState::Unknown(format!("{e:#}")),
                };
                send(Reply::Session(r));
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
        send(Reply::Step(step));
        if done {
            std::thread::sleep(Duration::from_millis(1500));
            send(Reply::Close);
        }
    }
}

/// What is sent to the page: step and already-translated strings.
/// Note: JSON field names match `recursos/web/login.html`.
#[derive(Default)]
struct Screen {
    paso: &'static str,
    titulo: String,
    sub: String,
    info: String,
    error: String,
    apple_id: Option<String>,
    ocupado: bool,
}

impl Screen {
    fn checking(id: &str) -> Screen {
        Screen { paso: "comprobando", titulo: t(T::LogTitulo).into(), info: tf(T::LogComprobandoSub, &[("id", &id)]), ..Default::default() }
    }
    fn credentials(id: &str) -> Screen {
        Screen { paso: "credenciales", titulo: t(T::LogTitulo).into(), sub: t(T::LogSubCred).into(), apple_id: Some(id.into()), ..Default::default() }
    }
    fn code() -> Screen {
        Screen { paso: "codigo", titulo: t(T::LogCodigo).into(), sub: t(T::LogSubCodigo).into(), ..Default::default() }
    }
    fn already(id: &str) -> Screen {
        Screen { paso: "ya", titulo: t(T::LogYa).into(), info: tf(T::LogYaSub, &[("id", &id)]), ..Default::default() }
    }
    fn ready() -> Screen {
        Screen { paso: "listo", titulo: t(T::LogYa).into(), info: t(T::LogHecho).into(), ..Default::default() }
    }
    fn json(&self) -> String {
        json!({
            "paso": self.paso, "titulo": self.titulo, "sub": self.sub, "info": self.info,
            "error": self.error, "apple_id": self.apple_id, "ocupado": self.ocupado,
        })
        .to_string()
    }
}

/// Label/button strings and icon, injected before the page loads.
fn init_script() -> String {
    let texts: serde_json::Map<String, Value> = [
        ("LogAppleId", T::LogAppleId),
        ("LogContrasena", T::LogContrasena),
        ("LogCodigo", T::LogCodigo),
        ("LogCancelar", T::LogCancelar),
        ("LogEntrar", T::LogEntrar),
        ("LogVerificar", T::LogVerificar),
        ("LogCambiar", T::LogCambiar),
        ("LogCerrar", T::LogCerrar),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), Value::String(t(v).to_string())))
    .collect();
    format!(
        "window.icopy = {{ textos: {}, icono: \"data:image/png;base64,{}\" }};",
        Value::Object(texts),
        STANDARD.encode(ICON)
    )
}

pub fn main() {
    let Some(_instance) = platform::single_instance("login") else {
        std::process::exit(1);
    };
    let force_new = std::env::args().any(|a| a == "--new");
    let saved_apple_id = if force_new { String::new() } else { Config::load().ok().and_then(|c| c.apple_id).unwrap_or_default() };

    let mut event_loop = EventLoopBuilder::<Ev>::with_user_event().build();
    // Launched by a menu bar app: appear in front and in the Dock while open.
    event_loop.set_activation_policy(ActivationPolicy::Regular);
    let window = WindowBuilder::new()
        .with_title(t(T::LogVentana))
        .with_inner_size(LogicalSize::new(440.0, 560.0))
        .with_resizable(false)
        .build(&event_loop)
        .expect("sign-in window");

    let proxy_page = event_loop.create_proxy();
    let webview = WebViewBuilder::new()
        .with_html(HTML)
        .with_initialization_script(init_script())
        .with_devtools(cfg!(debug_assertions))
        // Only our own page: no navigating to other sites.
        .with_navigation_handler(|url| url.starts_with("about:") || url.starts_with("data:"))
        .with_ipc_handler(move |req| {
            // Never log the payload: it contains the password.
            if let Ok(v) = serde_json::from_str::<Value>(req.body()) {
                let _ = proxy_page.send_event(Ev::Page(v));
            }
        })
        .build(&window)
        .expect("sign-in webview");

    let (tx, rx) = mpsc::channel::<Command>();
    let proxy = event_loop.create_proxy();
    std::thread::spawn(move || worker(rx, proxy));

    let show = move |p: &Screen| {
        let _ = webview.evaluate_script(&format!("window.icopy && window.icopy.estado({})", p.json()));
    };
    let mut screen =
        if saved_apple_id.is_empty() { Screen::credentials("") } else { Screen::checking(&saved_apple_id) };
    let mut apple_id = saved_apple_id.clone();
    let mut success = false;
    let send: Sender<Command> = tx;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::NewEvents(StartCause::Init) => {
                window.set_focus();
                if !apple_id.is_empty() {
                    let _ = send.send(Command::Check(apple_id.clone()));
                }
            }
            // The page has finished loading when it requests something; the first state is sent on load.
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                std::process::exit(if success { 0 } else { 1 });
            }
            Event::UserEvent(Ev::Page(v)) => match v["accion"].as_str() {
                Some("lista") => show(&screen),
                Some("cerrar") => std::process::exit(if success { 0 } else { 1 }),
                Some("otra_cuenta") => {
                    success = false;
                    screen = Screen::credentials("");
                    show(&screen);
                }
                Some("entrar") if !screen.ocupado => {
                    let id = v["apple_id"].as_str().unwrap_or("").trim().to_string();
                    let password = v["password"].as_str().unwrap_or("").to_string();
                    let missing = if id.is_empty() {
                        Some(T::LogFaltaId)
                    } else if password.is_empty() {
                        Some(T::LogFaltaPw)
                    } else {
                        None
                    };
                    screen = Screen::credentials(&id);
                    match missing {
                        Some(f) => screen.error = t(f).into(),
                        None => {
                            apple_id = id.clone();
                            screen.ocupado = true;
                            screen.info = t(T::LogConectando).into();
                            let _ = send.send(Command::SignIn { apple_id: id, password });
                        }
                    }
                    show(&screen);
                }
                Some("codigo") if !screen.ocupado => {
                    screen = Screen::code();
                    screen.ocupado = true;
                    screen.info = t(T::LogVerificando).into();
                    let _ = send.send(Command::Code(v["codigo"].as_str().unwrap_or("").to_string()));
                    show(&screen);
                }
                _ => {}
            },
            Event::UserEvent(Ev::Reply(r)) => {
                match r {
                    Reply::Close => std::process::exit(0),
                    Reply::Session(s) => {
                        if screen.paso != "comprobando" {
                            return; // user already chose something else
                        }
                        screen = match s {
                            SessionState::Valid => {
                                success = true;
                                Screen::already(&apple_id)
                            }
                            SessionState::Expired => {
                                let mut p = Screen::credentials(&apple_id);
                                p.info = t(T::LogCaducada).into();
                                p
                            }
                            SessionState::Unknown(m) => {
                                let mut p = Screen::credentials(&apple_id);
                                p.error = tf(T::LogNoComprobada, &[("m", &m)]);
                                p
                            }
                        };
                    }
                    Reply::Step(p) => {
                        let in_code = screen.paso == "codigo";
                        screen = match p {
                            Step::Done => {
                                success = true;
                                Screen::ready()
                            }
                            Step::AskCode => {
                                let mut p = Screen::code();
                                p.info = t(T::LogCodigoEnviado).into();
                                p
                            }
                            Step::Retry(m) => {
                                let mut p = if in_code { Screen::code() } else { Screen::credentials(&apple_id) };
                                p.error = m;
                                p
                            }
                            Step::Failed(m) => {
                                let mut p = Screen::credentials(&apple_id);
                                p.error = m;
                                p
                            }
                        };
                    }
                }
                show(&screen);
            }
            _ => {}
        }
    });
}
