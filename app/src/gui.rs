//! The app: the panel at the top of the screen, the tray icon, the shortcut, and the pipe the hooks talk to.

use crate::platform;
use perchwin_core::desktop;
use perchwin_core::hub::{AnswerError, Hub, Mode, OpenTarget};
use perchwin_core::install;
use perchwin_core::now_ms;
use perchwin_core::place;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, PhysicalSize, State, WebviewWindow};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

/// The panel's width. Its height follows the card (the page reports it).
const WIDTH: f64 = 400.0;
/// Space between the card and the taskbar and screen edge, as Windows leaves around its notifications.
const MARGIN: f64 = 12.0;

struct AppState {
    hub: Arc<Mutex<Hub>>,
}

type Changed = Arc<dyn Fn() + Send + Sync>;

pub fn install_hooks() -> Result<(), String> {
    let settings = install::claude_settings().ok_or("no home folder")?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    install::install(&settings, &exe).map_err(|e| e.to_string())
}

pub fn uninstall_hooks() -> Result<(), String> {
    let settings = install::claude_settings().ok_or("no home folder")?;
    install::uninstall(&settings).map_err(|e| e.to_string())
}

/// Where PerchWin notes every hook it hears: `%LOCALAPPDATA%\PerchWin\perchwin.log`.
fn log_path() -> Option<std::path::PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|l| std::path::PathBuf::from(l).join("PerchWin"))
        .or_else(|| desktop::home_dir().map(|h| h.join(".config").join("perchwin")))
        .map(|d| d.join("perchwin.log"))
}

fn hooks_installed() -> bool {
    install::claude_settings().map(|s| install::is_installed(&s)).unwrap_or(false)
}

fn panel(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window("panel")
}

/// Sends the page what to draw, and shows or hides the panel to match.
fn push(app: &AppHandle) {
    let snap = app.state::<AppState>().hub.lock().unwrap().snapshot(now_ms());
    let Some(w) = panel(app) else { return };
    let _ = w.emit("snapshot", &snap);
    if snap.mode == Mode::Hidden {
        let _ = w.hide();
    } else {
        place(&w, None);
        platform::show_quietly(&w);
    }
}

/// Beside the taskbar's right end on the main display, where Windows shows notifications. `size` is the panel's
/// size when it has just been asked to change (the window may not report it yet).
fn place(w: &WebviewWindow, size: Option<PhysicalSize<u32>>) {
    let Ok(Some(m)) = w.primary_monitor() else { return };
    let Some(size) = size.or_else(|| w.outer_size().ok()) else { return };
    let rect = |x: i32, y: i32, wd: u32, ht: u32| place::Rect { x, y, w: wd as i32, h: ht as i32 };
    let screen = rect(m.position().x, m.position().y, m.size().width, m.size().height);
    let wa = m.work_area();
    let work = rect(wa.position.x, wa.position.y, wa.size.width, wa.size.height);
    let margin = (MARGIN * m.scale_factor()).round() as i32;
    let (x, y) = place::corner(screen, work, size.width as i32, size.height as i32, margin);
    let _ = w.set_position(PhysicalPosition::new(x, y));
}

fn toggle_list(app: &AppHandle) {
    {
        let state = app.state::<AppState>();
        let mut hub = state.hub.lock().unwrap();
        hub.list_open = !hub.list_open;
    }
    push(app);
}

// What the page can ask for.

#[tauri::command]
fn ready(app: AppHandle) {
    push(&app);
}

#[tauri::command]
fn answer(app: AppHandle, state: State<AppState>, ask_id: String, choice: String) -> Result<(), String> {
    let r = state.hub.lock().unwrap().answer(&ask_id, &choice, now_ms());
    push(&app);
    r.map_err(|e| match e {
        AnswerError::TooLate => "Already answered in Claude".into(),
        AnswerError::Unknown => "That request is no longer open".into(),
        AnswerError::BadChoice => "Not a choice for this request".into(),
    })
}

#[tauri::command]
fn open_session(app: AppHandle, state: State<AppState>, session_id: String) -> Result<(), String> {
    let target = {
        let mut hub = state.hub.lock().unwrap();
        hub.dismiss(&session_id);
        hub.list_open = false;
        hub.open_target(&session_id)
    };
    push(&app);
    match target {
        Some(OpenTarget::Link(url)) => tauri_plugin_opener::open_url(url, None::<&str>).map_err(|e| e.to_string()),
        Some(OpenTarget::Folder(f)) => platform::open_in_vscode(&f).then_some(()).ok_or_else(|| "VS Code's `code` command was not found".into()),
        None => Err("PerchWin does not know where this session runs".into()),
    }
}

#[tauri::command]
fn dismiss(app: AppHandle, state: State<AppState>, session_id: String) {
    state.hub.lock().unwrap().dismiss(&session_id);
    push(&app);
}

#[tauri::command]
fn close_list(app: AppHandle, state: State<AppState>) {
    state.hub.lock().unwrap().list_open = false;
    push(&app);
}

#[tauri::command]
fn resize(app: AppHandle, height: f64) {
    let Some(w) = panel(&app) else { return };
    let logical = LogicalSize::new(WIDTH, height.clamp(40.0, 600.0));
    let _ = w.set_size(logical);
    let scale = w.scale_factor().unwrap_or(1.0);
    place(&w, Some(logical.to_physical(scale)));
}

// The pipe.

#[cfg(windows)]
async fn listen(hub: Arc<Mutex<Hub>>, changed: Changed) {
    use tokio::net::windows::named_pipe::ServerOptions;
    let name = perchwin_core::wire::pipe_name(&crate::client::user());
    let create = |first: bool| ServerOptions::new().first_pipe_instance(first).reject_remote_clients(true).create(&name);
    let mut server = match create(true) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("PerchWin: cannot open {name}: {e}");
            return;
        }
    };
    loop {
        if server.connect().await.is_ok() {
            let conn = server;
            // A new instance first, so the next hook finds the pipe there.
            server = loop {
                match create(false) {
                    Ok(s) => break s,
                    Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
                }
            };
            tokio::spawn(perchwin_core::server::serve(conn, hub.clone(), changed.clone()));
        } else {
            server = match create(false) {
                Ok(s) => s,
                Err(_) => {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    continue;
                }
            };
        }
    }
}

#[cfg(unix)]
pub fn socket_path() -> std::path::PathBuf {
    desktop::home_dir().unwrap_or_default().join(".config/perchwin/perchwin.sock")
}

#[cfg(unix)]
async fn listen(hub: Arc<Mutex<Hub>>, changed: Changed) {
    let path = socket_path();
    let _ = std::fs::create_dir_all(path.parent().unwrap());
    let _ = std::fs::remove_file(&path);
    let Ok(listener) = tokio::net::UnixListener::bind(&path) else { return };
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    while let Ok((conn, _)) = listener.accept().await {
        tokio::spawn(perchwin_core::server::serve(conn, hub.clone(), changed.clone()));
    }
}

// The tray.

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "Show sessions\tCtrl+Alt+P", true, None::<&str>)?;
    let live = CheckMenuItem::with_id(app, "live", "Live status for Claude Code", true, hooks_installed(), None::<&str>)?;
    let log = MenuItem::with_id(app, "log", "Open log", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit PerchWin", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &live, &PredefinedMenuItem::separator(app)?, &log, &quit])?;
    let live_item = live.clone();
    let mut tray = TrayIconBuilder::with_id("main").tooltip("PerchWin").menu(&menu).on_menu_event(move |app, e| match e.id().as_ref() {
        "show" => toggle_list(app),
        "live" => {
            let r = if hooks_installed() { uninstall_hooks() } else { install_hooks() };
            if let Err(err) = r {
                eprintln!("PerchWin: {err}");
            }
            let _ = live_item.set_checked(hooks_installed());
        }
        "log" => {
            if let Some(p) = log_path() {
                let _ = tauri_plugin_opener::open_path(p, None::<&str>);
            }
        }
        "quit" => app.exit(0),
        _ => {}
    });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

pub fn run() {
    let mut first = Hub::new(desktop::default_roots());
    first.log = log_path();
    first.note(&format!(
        "PerchWin {} started. Live status {}. The Claude app's session lists:\n{}",
        env!("CARGO_PKG_VERSION"),
        if hooks_installed() { "on" } else { "off" },
        first.describe_roots()
    ));
    let hub = Arc::new(Mutex::new(first));
    let shortcut = Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyP);
    tauri::Builder::default()
        // A second launch (say, from the Start menu) opens the list in the one already running.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| toggle_list(app)))
        .plugin(tauri_plugin_opener::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |app, s, e| {
                    if s == &shortcut && e.state() == ShortcutState::Pressed {
                        toggle_list(app);
                    }
                })
                .build(),
        )
        .manage(AppState { hub: hub.clone() })
        .invoke_handler(tauri::generate_handler![ready, answer, open_session, dismiss, close_list, resize])
        .setup(move |app| {
            let handle = app.handle().clone();
            if let Some(w) = panel(&handle) {
                platform::make_panel(&w);
            }
            build_tray(&handle)?;
            if let Err(e) = handle.global_shortcut().register(shortcut) {
                eprintln!("PerchWin: Ctrl+Alt+P is taken: {e}");
            }
            // Hooks written by an earlier copy may point at an old path: write them again for this one.
            if hooks_installed() {
                let _ = install_hooks();
            }
            let changed: Changed = {
                let h = handle.clone();
                Arc::new(move || {
                    // Hooks arrive off the main thread; the window is handled on it.
                    let h2 = h.clone();
                    let _ = h.run_on_main_thread(move || push(&h2));
                })
            };
            tauri::async_runtime::spawn(listen(hub.clone(), changed.clone()));
            // A finished session shows for a few seconds, then goes.
            let ticking = hub.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    if ticking.lock().unwrap().expire(now_ms()) {
                        changed();
                    }
                }
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("PerchWin failed to start");
}
