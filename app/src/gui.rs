//! The app: the card that slides out of the corner beside the taskbar, the tray icon, the shortcut, the pipe the hooks
//! talk to, and noticing when you come back from a break.

use crate::platform;
use perchwin_core::away::{self, AwayTracker};
use perchwin_core::desktop;
use perchwin_core::ask::AskKind;
use perchwin_core::hub::{self, AnswerError, Hub, Mode, OpenTarget};
use perchwin_core::install;
use perchwin_core::now_ms;
use perchwin_core::place;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use serde::{Deserialize, Serialize};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, PhysicalSize, State, WebviewWindow};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

struct AppState {
    hub: Arc<Mutex<Hub>>,
    away: Arc<Mutex<AwayTracker>>,
    /// While you type on the card: the window that had the keyboard before (a raw HWND, 0 for none).
    keyboard: Mutex<Option<isize>>,
}

/// What you set from the tray, kept in `%LOCALAPPDATA%\PerchWin\settings.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Prefs {
    /// How long a break is before the welcome card greets you; 0 turns it off.
    welcome_minutes: u32,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs { welcome_minutes: 10 }
    }
}

fn prefs_path() -> Option<std::path::PathBuf> {
    log_path().and_then(|p| p.parent().map(|d| d.join("settings.json")))
}

fn load_prefs() -> Prefs {
    prefs_path().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save_prefs(p: &Prefs) {
    let Some(path) = prefs_path() else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(p) {
        let _ = std::fs::write(path, text);
    }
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

/// Sends the page what to draw and shows the panel when there is something. When there is nothing, the page first
/// tucks the card back into the corner, then asks for `hide`.
fn push(app: &AppHandle) {
    let snap = app.state::<AppState>().hub.lock().unwrap().snapshot(now_ms());
    let Some(w) = panel(app) else { return };
    // Typing an answer, and its question is gone (answered in the app, or the session ended): hand the keyboard back.
    let open_question = snap.items.iter().any(|i| i.ask.as_ref().is_some_and(|a| a.answerable && a.kind == AskKind::Question));
    if !open_question {
        release_keyboard(app);
    }
    if snap.mode != Mode::Hidden {
        // Which corner the card comes out of: the top one when the taskbar is at the top, else the bottom one.
        let from_top = place(&w, None);
        let _ = w.emit("edge", if from_top { "top" } else { "bottom" });
    }
    let _ = w.emit("snapshot", &snap);
    if snap.mode != Mode::Hidden {
        platform::show_quietly(&w);
    }
}

/// Flush against the corner beside the taskbar's right end on the main display, where Windows shows notifications.
/// The page keeps the gap around the card itself, so the panel's edges are the taskbar's edge and the screen's, and
/// the card slides out of the seam between them. `size` is the panel's size when it has just been asked to change
/// (the window may not report it yet). True when the taskbar is at the top.
fn place(w: &WebviewWindow, size: Option<PhysicalSize<u32>>) -> bool {
    let Ok(Some(m)) = w.primary_monitor() else { return true };
    let Some(size) = size.or_else(|| w.outer_size().ok()) else { return true };
    let rect = |x: i32, y: i32, wd: u32, ht: u32| place::Rect { x, y, w: wd as i32, h: ht as i32 };
    let screen = rect(m.position().x, m.position().y, m.size().width, m.size().height);
    let wa = m.work_area();
    let work = rect(wa.position.x, wa.position.y, wa.size.width, wa.size.height);
    let (x, y) = place::corner(screen, work, size.width as i32, size.height as i32, 0);
    let _ = w.set_position(PhysicalPosition::new(x, y));
    place::taskbar(screen, work) == place::Taskbar::Top
}

fn toggle_list(app: &AppHandle) {
    {
        let state = app.state::<AppState>();
        let mut hub = state.hub.lock().unwrap();
        if hub.welcome_open() {
            hub.close_welcome(now_ms());
        } else {
            hub.list_open = !hub.list_open;
        }
    }
    push(app);
}

fn where_was_i(app: &AppHandle) {
    app.state::<AppState>().hub.lock().unwrap().open_welcome();
    push(app);
}

// What the page can ask for.

#[tauri::command]
fn ready(app: AppHandle) {
    push(&app);
}

fn answer_error(e: AnswerError) -> String {
    match e {
        AnswerError::TooLate => "Already answered in Claude".into(),
        AnswerError::Unknown => "That request is no longer open".into(),
        AnswerError::BadChoice => "Not a choice for this request".into(),
        AnswerError::Empty => "Type an answer first".into(),
        AnswerError::TooLong => format!("Keep it under {} characters", hub::MAX_TYPED),
    }
}

#[tauri::command]
fn answer(app: AppHandle, state: State<AppState>, ask_id: String, choice: String) -> Result<(), String> {
    let r = state.hub.lock().unwrap().answer(&ask_id, &choice, now_ms());
    push(&app);
    r.map_err(answer_error)
}

/// Your own answer to a question, typed on the card.
#[tauri::command]
fn answer_text(app: AppHandle, state: State<AppState>, ask_id: String, text: String) -> Result<(), String> {
    let r = state.hub.lock().unwrap().answer_text(&ask_id, &text, now_ms());
    if !matches!(r, Err(AnswerError::Empty) | Err(AnswerError::TooLong)) {
        // Sent, or there is nothing left to answer: either way the box is done with the keyboard.
        release_keyboard(&app);
    }
    push(&app);
    r.map_err(answer_error)
}

/// You clicked into the card's text box: the panel takes the keyboard until you send, cancel or click away. False when
/// Windows kept it elsewhere (a click on the box then takes it, as the panel can now be activated).
#[tauri::command]
fn take_keyboard(app: AppHandle, state: State<AppState>) -> bool {
    let Some(w) = panel(&app) else { return false };
    // No lock held while Windows moves focus: activation sends messages that could land back in `push`.
    let (prev, got) = platform::take_keyboard(&w);
    {
        // A second call (a click back into the box) keeps the window to return to from the first.
        let mut held = state.keyboard.lock().unwrap();
        if held.is_none() {
            *held = Some(prev);
        }
    }
    if !got {
        state.hub.lock().unwrap().note("the card's text box asked for the keyboard; Windows kept it elsewhere");
    }
    got
}

#[tauri::command]
fn give_back_keyboard(app: AppHandle) {
    release_keyboard(&app);
}

/// The panel goes back to never taking the keyboard, and the window that had it gets it back.
fn release_keyboard(app: &AppHandle) {
    let taken = app.state::<AppState>().keyboard.lock().unwrap().take();
    let Some(prev) = taken else { return };
    if let Some(w) = panel(app) {
        platform::give_back_keyboard(&w, prev);
    }
}

#[tauri::command]
fn open_session(app: AppHandle, state: State<AppState>, session_id: String) -> Result<(), String> {
    let target = {
        let mut hub = state.hub.lock().unwrap();
        hub.dismiss(&session_id);
        hub.list_open = false;
        hub.close_welcome(now_ms());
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
    let mut hub = state.hub.lock().unwrap();
    hub.list_open = false;
    hub.close_welcome(now_ms());
    drop(hub);
    push(&app);
}

/// The page's size for the card and the gap around it, in CSS pixels.
#[tauri::command]
fn resize(app: AppHandle, width: f64, height: f64) {
    let Some(w) = panel(&app) else { return };
    // The page keeps itself within the screen (a spread-out stack takes up to half of it); this only stops nonsense.
    let logical = LogicalSize::new(width.clamp(200.0, 640.0), height.clamp(40.0, 2000.0));
    let _ = w.set_size(logical);
    let scale = w.scale_factor().unwrap_or(1.0);
    place(&w, Some(logical.to_physical(scale)));
}

/// The card is back in its corner: take the panel off the screen, unless something came up meanwhile.
#[tauri::command]
fn hide(app: AppHandle, state: State<AppState>) {
    if state.hub.lock().unwrap().snapshot(now_ms()).mode != Mode::Hidden {
        return;
    }
    if let Some(w) = panel(&app) {
        platform::hide(&w);
    }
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
    let where_ = MenuItem::with_id(app, "where", "Where was I", true, None::<&str>)?;
    let minutes = load_prefs().welcome_minutes;
    let label = |m: u32| match m {
        0 => "Off".to_string(),
        60 => "1 hour".to_string(),
        m => format!("{m} min"),
    };
    let choices: Vec<CheckMenuItem<tauri::Wry>> = away::WELCOME_CHOICES
        .iter()
        .map(|m| CheckMenuItem::with_id(app, format!("welcome-{m}"), label(*m), true, *m == minutes, None::<&str>))
        .collect::<tauri::Result<_>>()?;
    let welcome = {
        let refs: Vec<&dyn tauri::menu::IsMenuItem<tauri::Wry>> =
            choices.iter().map(|c| c as &dyn tauri::menu::IsMenuItem<tauri::Wry>).collect();
        Submenu::with_items(app, "Welcome back after", true, &refs)?
    };
    let log = MenuItem::with_id(app, "log", "Open log", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit PerchWin", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[&show, &where_, &PredefinedMenuItem::separator(app)?, &live, &welcome, &PredefinedMenuItem::separator(app)?, &log, &quit],
    )?;
    let live_item = live.clone();
    let mut tray = TrayIconBuilder::with_id("main").tooltip("PerchWin").menu(&menu).on_menu_event(move |app, e| match e.id().as_ref() {
        "show" => toggle_list(app),
        "where" => where_was_i(app),
        id if id.starts_with("welcome-") => {
            let Ok(m) = id["welcome-".len()..].parse::<u32>() else { return };
            for (c, choice) in choices.iter().zip(away::WELCOME_CHOICES) {
                let _ = c.set_checked(choice == m);
            }
            app.state::<AppState>().away.lock().unwrap().threshold = away::minutes(m);
            save_prefs(&Prefs { welcome_minutes: m });
        }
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
    let tracker = Arc::new(Mutex::new(AwayTracker::new(away::minutes(load_prefs().welcome_minutes))));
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
        .manage(AppState { hub: hub.clone(), away: tracker.clone(), keyboard: Mutex::new(None) })
        .invoke_handler(tauri::generate_handler![ready, answer, open_session, dismiss, close_list, resize, hide, answer_text, take_keyboard, give_back_keyboard])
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
            // Coming back from a break: a look at the idle counter every two seconds. The card waits while you present
            // or play full screen, and greets you once that is over.
            let (hub_a, tracker_a, changed_a) = (hub.clone(), tracker.clone(), changed.clone());
            tauri::async_runtime::spawn(async move {
                let mut pending: Option<Option<u64>> = None;
                loop {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    let now = now_ms();
                    let (back, away_now) = {
                        let mut t = tracker_a.lock().unwrap();
                        (t.tick(now, platform::idle_ms()), t.is_away())
                    };
                    hub_a.lock().unwrap().set_away(away_now);
                    if let Some(left) = back {
                        pending = Some(Some(left));
                    }
                    if pending.is_some() && !away_now && !platform::quiet() {
                        let left = pending.take().flatten();
                        let opened = {
                            let mut h = hub_a.lock().unwrap();
                            let opened = h.came_back(left, now);
                            h.note(&format!("back from a break that began {} ago; welcome card {}", away::span(left.unwrap_or(now), now), if opened { "opened" } else { "not needed" }));
                            opened
                        };
                        if opened {
                            changed_a();
                        }
                    }
                }
            });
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
