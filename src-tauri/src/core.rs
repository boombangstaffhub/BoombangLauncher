//! Estado del launcher y sus ventanas: launcher, juegos (una por perfil), BB Hub y bandeja del sistema.
use crate::{creds, net::RttTracker, store, wv};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

pub const GAME_URL: &str = "https://www.boombang.tv/es/game";
pub const FPS_CHOICES: [i64; 7] = [0, 15, 30, 60, 90, 120, 144];
pub const FPS_MINIMIZED: i64 = 5;

#[derive(Clone, Copy, Default)]
pub struct Session {
  pub started_at: Option<i64>,
  pub ready: bool,
}

pub struct Core {
  pub app: AppHandle,
  pub sessions: Mutex<HashMap<String, Session>>,
  pub ended: Mutex<HashSet<String>>,
  pub focused_users: Mutex<HashMap<String, String>>,
  pub pings: Mutex<HashMap<String, RttTracker>>,
  pub status: Mutex<HashMap<String, Value>>,
  pub quitting: AtomicBool,
  pub exec_pending: Mutex<HashMap<u64, tokio::sync::oneshot::Sender<Value>>>,
  pub exec_seq: AtomicU64,
  pub tray: Mutex<Option<TrayIcon>>,
  pub start_hidden: AtomicBool,
}

static CORE: OnceLock<Arc<Core>> = OnceLock::new();

pub fn init(app: AppHandle) {
  let _ = CORE.set(Arc::new(Core {
    app,
    sessions: Mutex::default(),
    ended: Mutex::default(),
    focused_users: Mutex::default(),
    pings: Mutex::default(),
    status: Mutex::default(),
    quitting: AtomicBool::new(false),
    exec_pending: Mutex::default(),
    exec_seq: AtomicU64::new(1),
    tray: Mutex::default(),
    start_hidden: AtomicBool::new(false),
  }));
}

pub fn core() -> &'static Core {
  CORE.get().expect("core").as_ref()
}

pub fn app() -> &'static AppHandle {
  &core().app
}

pub fn version() -> String {
  app().package_info().version.to_string()
}

// ------------------------------------------------------------------ juegos
pub fn game_label(id: &str) -> String {
  let clean: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
  format!("game-{clean}")
}

pub fn get_game(id: &str) -> Option<WebviewWindow> {
  if id.is_empty() {
    return None;
  }
  app().get_webview_window(&game_label(id))
}

/// (id del perfil, ventana) de cada juego abierto.
pub fn games() -> Vec<(String, WebviewWindow)> {
  let profiles = store::read_profiles();
  let mut out = vec![];
  for p in profiles {
    let id = store::s(p.get("id"));
    if let Some(w) = get_game(&id) {
      out.push((id, w));
    }
  }
  out
}

pub fn games_count() -> usize {
  app().webview_windows().keys().filter(|k| k.starts_with("game-")).count()
}

pub fn launcher() -> Option<WebviewWindow> {
  app().get_webview_window("launcher")
}

pub fn notify_launcher(channel: &str, payload: Value) {
  if let Some(w) = launcher() {
    wv::emit(&w, channel, &payload);
  }
}

/// Manda una orden a las páginas de un juego (el marco del juego la recibe a través del marco de arriba).
pub fn send_client_command(id: &str, command: Value) -> bool {
  match get_game(id) {
    Some(w) => {
      wv::emit(&w, "client-panel:command", &command);
      true
    }
    None => false,
  }
}

/// Pide al marco del juego (static.boombang.tv) una de sus operaciones con nombre (web/game-entry.js) y espera la respuesta.
pub async fn exec_in_game(id: &str, op: &str, arg: Value) -> Option<Value> {
  let w = get_game(id)?;
  let n = core().exec_seq.fetch_add(1, Ordering::Relaxed);
  let (tx, rx) = tokio::sync::oneshot::channel();
  core().exec_pending.lock().unwrap().insert(n, tx);
  wv::emit(&w, "__bb_exec", &json!({ "id": n, "op": op, "arg": arg }));
  let r = tokio::time::timeout(std::time::Duration::from_secs(8), rx).await;
  core().exec_pending.lock().unwrap().remove(&n);
  r.ok().and_then(|x| x.ok())
}

pub fn exec_result(id: u64, value: Value) {
  if let Some(tx) = core().exec_pending.lock().unwrap().remove(&id) {
    let _ = tx.send(value);
  }
}

pub fn fps_for(w: &WebviewWindow) -> i64 {
  let st = store::read_settings();
  let hidden = w.is_minimized().unwrap_or(false) || !w.is_visible().unwrap_or(true);
  if hidden {
    return FPS_MINIMIZED;
  }
  let pick = |v: Option<&Value>, d: i64| store::num(v).map(|f| f as i64).filter(|x| FPS_CHOICES.contains(x)).unwrap_or(d);
  let fg = pick(st.get("fpsLimit"), 60);
  let bg = pick(st.get("fpsBackground"), 30);
  let focused = w.is_focused().unwrap_or(true);
  if focused || bg == 0 {
    return fg;
  }
  if fg != 0 { fg.min(bg) } else { bg }
}

pub fn push_fps(id: &str) {
  if let Some(w) = get_game(id) {
    let fps = fps_for(&w);
    send_client_command(id, json!({ "type": "fps", "fps": fps }));
  }
}

fn webview_root() -> PathBuf {
  store::data_root().join("WebView2")
}

pub fn profile_data_dir(id: &str) -> PathBuf {
  let clean: String = id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
  webview_root().join(format!("perfil-{clean}"))
}

/// Opciones de Chromium para el juego: que no se frene detrás de otras ventanas (igual que en la 1.x).
pub const GAME_BROWSER_ARGS: &str = "--disable-background-timer-throttling --disable-renderer-backgrounding --disable-backgrounding-occluded-windows --disable-features=CalculateNativeWinOcclusion,msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required";

fn game_init_script(id: &str, name: &str) -> String {
  let argv = json!([format!("--bb-profile={id}"), format!("--bb-profile-name={}", urlencode(name))]);
  format!(
    "(function(){{try{{if(!/(^|\\.)boombang\\.tv$/i.test(location.hostname))return;}}catch(e){{return;}}\nwindow.__BB_ARGV__={argv};\n{}\n{}\n}})();",
    include_str!("../../dist-web/bridge.js"),
    include_str!("../../dist-web/game-inject.js")
  )
}

pub fn urlencode(s: &str) -> String {
  url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>().replace('+', "%20")
}

pub fn create_game(profile: &Value) -> Result<(), String> {
  let id = store::s(profile.get("id"));
  let name = store::s(profile.get("name"));
  if let Some(w) = get_game(&id) {
    let _ = w.unminimize();
    let _ = w.show();
    let _ = w.set_focus();
    return Ok(());
  }
  // última vez que se jugó
  let mut list = store::read_profiles();
  if let Some(p) = list.iter_mut().find(|p| store::s(p.get("id")) == id) {
    p["lastPlayedAt"] = json!(store::iso_now());
    let _ = store::write_profiles(&list);
  }
  let settings = store::read_settings();
  let dir = profile_data_dir(&id);
  let _ = std::fs::create_dir_all(&dir);
  let url = GAME_URL.parse().map_err(|_| "URL no válida".to_string())?;
  let label = game_label(&id);
  let w = WebviewWindowBuilder::new(app(), &label, WebviewUrl::External(url))
    .title(format!("BoomBang — {name}"))
    .inner_size(1280.0, 800.0)
    .min_inner_size(1012.0, 640.0)
    .maximized(true)
    .background_color(tauri::window::Color(0, 0, 0, 255))
    .data_directory(dir)
    .additional_browser_args(GAME_BROWSER_ARGS)
    .initialization_script_for_all_frames(game_init_script(&id, &name))
    .on_new_window(|url, _features| {
      wv::open_external(url.as_str());
      NewWindowResponse::Deny
    })
    .on_page_load(|w, payload| {
      if matches!(payload.event(), PageLoadEvent::Finished) {
        let force = store::truthy(&store::read_settings()["forceAnimations"]);
        if force {
          let w = w.clone();
          tauri::async_runtime::spawn(async move { wv::set_force_animations(&w, true).await });
        }
      }
    })
    .build()
    .map_err(|e| e.to_string())?;
  if let Some(icon) = app().default_window_icon() {
    let _ = w.set_icon(icon.clone());
  }
  core().ended.lock().unwrap().remove(&id);
  core().sessions.lock().unwrap().insert(id.clone(), Session::default());
  let cs = store::get_client_settings(&id);
  if store::truthy(&cs["muted"]) {
    wv::set_muted(&w, true);
  }
  if store::truthy(&cs["alwaysOnTop"]) {
    let _ = w.set_always_on_top(true);
  }
  let pid = id.clone();
  w.on_window_event(move |ev| match ev {
    WindowEvent::Focused(_) | WindowEvent::Resized(_) => push_fps(&pid),
    WindowEvent::Destroyed => game_closed(&pid),
    _ => {}
  });
  notify_launcher("games:count", json!(games_count()));
  crate::autoclick::sync();
  if store::truthy(&settings["hideLauncherOnGameLaunch"]) {
    if let Some(l) = launcher() {
      let _ = l.hide();
      launcher_background(&l, true);
    }
  }
  Ok(())
}

fn game_closed(id: &str) {
  core().pings.lock().unwrap().remove(id);
  core().focused_users.lock().unwrap().remove(id);
  core().status.lock().unwrap().remove(id);
  let _ = end_client_session(id, "closed");
  crate::discord::game_closed(id);
  if let Some(h) = app().get_webview_window(&hub_label(id)) {
    let _ = h.close();
  }
  let me = game_label(id);
  let count = app().webview_windows().keys().filter(|k| k.starts_with("game-") && **k != me).count();
  notify_launcher("games:count", json!(count));
  // Sin launcher ni juegos abiertos: se cierra todo (como en la 1.x).
  if count == 0 && launcher().is_none() && !core().quitting.load(Ordering::Relaxed) {
    quit();
  }
}

pub fn close_game(id: &str) {
  if let Some(w) = get_game(id) {
    let _ = w.close();
  }
}

// ------------------------------------------------------------------ sesiones de juego (estadísticas del Hub)
pub fn mark_session_ready(id: &str) -> bool {
  let mut map = core().sessions.lock().unwrap();
  let s = map.entry(id.to_string()).or_default();
  if !s.ready {
    s.ready = true;
    s.started_at = Some(store::now_ms());
  }
  true
}

pub fn end_client_session(id: &str, reason: &str) -> Value {
  if core().ended.lock().unwrap().contains(id) {
    return store::get_hub_data(id);
  }
  let session = core().sessions.lock().unwrap().remove(id);
  let Some(Session { started_at: Some(started), ready: true }) = session else {
    return store::get_hub_data(id);
  };
  core().ended.lock().unwrap().insert(id.to_string());
  let now = store::now_ms();
  let seconds = ((now - started) as f64 / 1000.0).round().max(0.0) as i64;
  let data = store::get_hub_data(id);
  let day = chrono::Local::now().format("%Y-%m-%d").to_string();
  let prev = store::s(data["stats"].get("lastPlayedDate"));
  let mut streak = store::num(data["stats"].get("currentStreak")).unwrap_or(0.0) as i64;
  if prev.is_empty() {
    streak = 1;
  } else if prev == day {
    streak = streak.max(1);
  } else {
    let p = chrono::NaiveDate::parse_from_str(&prev, "%Y-%m-%d");
    let c = chrono::NaiveDate::parse_from_str(&day, "%Y-%m-%d");
    let diff = match (p, c) {
      (Ok(p), Ok(c)) => (c - p).num_days(),
      _ => 0,
    };
    streak = if diff == 1 { streak.max(1) + 1 } else { 1 };
  }
  let to_iso = |ms: i64| chrono::DateTime::from_timestamp_millis(ms).map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)).unwrap_or_default();
  let entry = json!({ "startedAt": to_iso(started), "endedAt": to_iso(now), "seconds": seconds, "reason": reason });
  let mut history = vec![entry];
  history.extend(data["history"].as_array().cloned().unwrap_or_default());
  history.truncate(100);
  let total = store::num(data["stats"].get("totalSeconds")).unwrap_or(0.0) as i64 + seconds;
  let sessions = store::num(data["stats"].get("sessions")).unwrap_or(0.0) as i64 + 1;
  let stats = store::merge(&data["stats"], &json!({ "totalSeconds": total, "sessions": sessions, "lastPlayedDate": day, "currentStreak": streak }));
  store::write_hub_data(id, &json!({ "stats": stats, "history": history }))
}

// ------------------------------------------------------------------ launcher
pub fn create_launcher() -> Result<WebviewWindow, String> {
  let st = store::read_settings();
  let w = store::num(st.get("windowWidth")).filter(|v| *v >= 1000.0).unwrap_or(1180.0);
  let h = store::num(st.get("windowHeight")).filter(|v| *v >= 680.0).unwrap_or(780.0);
  let win = WebviewWindowBuilder::new(app(), "launcher", WebviewUrl::App("index.html".into()))
    .title("BoomBang Launcher")
    .inner_size(w, h)
    .min_inner_size(1000.0, 680.0)
    .background_color(tauri::window::Color(7, 20, 38, 255))
    .visible(!core().start_hidden.swap(false, Ordering::Relaxed))
    .on_new_window(|url, _| {
      wv::open_external(url.as_str());
      NewWindowResponse::Deny
    })
    .build()
    .map_err(|e| e.to_string())?;
  if !win.is_visible().unwrap_or(true) {
    launcher_background(&win, true);
  }
  let w2 = win.clone();
  win.on_window_event(move |ev| match ev {
    WindowEvent::CloseRequested { api, .. } => {
      let st = store::read_settings();
      if !core().quitting.load(Ordering::Relaxed) && store::truthy(&st["minimizeToTray"]) && core().tray.lock().unwrap().is_some() {
        api.prevent_close();
        let _ = w2.hide();
        launcher_background(&w2, true);
      }
    }
    WindowEvent::Resized(_) => {
      let minimized = w2.is_minimized().unwrap_or(false);
      launcher_background(&w2, minimized || !w2.is_visible().unwrap_or(true));
      if !minimized && !w2.is_maximized().unwrap_or(false) && store::truthy(&store::read_settings()["rememberWindowSize"]) {
        if let (Ok(size), Ok(scale)) = (w2.inner_size(), w2.scale_factor()) {
          let l = size.to_logical::<f64>(scale);
          if l.width >= 1000.0 && l.height >= 680.0 {
            save_launcher_size(l.width.round(), l.height.round());
          }
        }
      }
    }
    WindowEvent::Destroyed => {
      if games_count() == 0 && !core().quitting.load(Ordering::Relaxed) {
        quit();
      }
    }
    _ => {}
  });
  Ok(win)
}

/// Launcher escondido o minimizado: fondo animado parado y WebView2 en reposo (solo cuando cambia).
static LAUNCHER_BG: AtomicBool = AtomicBool::new(false);
pub fn launcher_background(w: &WebviewWindow, bg: bool) {
  if LAUNCHER_BG.swap(bg, Ordering::Relaxed) != bg {
    wv::set_background(w, bg);
  }
}

/// Al arrastrar el borde llegan decenas de tamaños por segundo: se guarda solo el último, medio segundo después.
static SIZE_GEN: AtomicU64 = AtomicU64::new(0);
fn save_launcher_size(width: f64, height: f64) {
  let generation = SIZE_GEN.fetch_add(1, Ordering::Relaxed) + 1;
  tauri::async_runtime::spawn(async move {
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    if SIZE_GEN.load(Ordering::Relaxed) == generation {
      let mut st = store::read_settings();
      st["windowWidth"] = json!(width);
      st["windowHeight"] = json!(height);
      let _ = store::write_settings(&st);
    }
  });
}

pub fn show_launcher() {
  match launcher() {
    Some(w) => {
      let _ = w.unminimize();
      let _ = w.show();
      launcher_background(&w, false);
      let _ = w.set_focus();
    }
    None => {
      let _ = create_launcher();
    }
  }
}

pub fn quit() {
  core().quitting.store(true, Ordering::Relaxed);
  crate::subir::stop("saliendo");
  crate::autoclick::stop();
  crate::discord::quit();
  if let Some(t) = core().tray.lock().unwrap().take() {
    drop(t);
  }
  app().exit(0);
}

// ------------------------------------------------------------------ BB Hub en ventana aparte
pub fn hub_label(id: &str) -> String {
  format!("hub-{}", game_label(id).trim_start_matches("game-"))
}

pub fn open_hub_window(id: &str, mode: &str, tab: &str) -> bool {
  if get_game(id).is_none() {
    return false;
  }
  if let Some(h) = app().get_webview_window(&hub_label(id)) {
    let _ = h.set_always_on_top(mode == "window-top");
    let _ = h.unminimize();
    let _ = h.show();
    let _ = h.set_focus();
    wv::emit(&h, "hub:open-tab", &json!(tab));
    return true;
  }
  let name = store::profile_name(id).unwrap_or_else(|| "BoomBang".into());
  let path = format!("hub.html?profileId={}&profileName={}&tab={}", urlencode(id), urlencode(&name), urlencode(if tab.is_empty() { "home" } else { tab }));
  let r = WebviewWindowBuilder::new(app(), hub_label(id), WebviewUrl::App(path.into()))
    .title(format!("BB Hub — {name}"))
    .inner_size(930.0, 720.0)
    .min_inner_size(760.0, 560.0)
    .background_color(tauri::window::Color(6, 16, 27, 255))
    .always_on_top(mode == "window-top")
    .build();
  r.is_ok()
}

pub fn open_hub_for_profile(id: &str, tab: &str) -> bool {
  if get_game(id).is_none() {
    return false;
  }
  let mode = store::s(store::get_hub_data(id).get("openMode"));
  if mode == "overlay" {
    send_client_command(id, json!({ "type": "hub", "action": "open", "tab": tab }));
    return true;
  }
  open_hub_window(id, if mode.is_empty() { "window" } else { &mode }, tab)
}

// ------------------------------------------------------------------ bandeja del sistema
pub fn create_tray() {
  let Some(icon) = app().default_window_icon().cloned() else { return };
  let menu = match tray_menu() {
    Ok(m) => m,
    Err(_) => return,
  };
  let tray = TrayIconBuilder::with_id("bb-tray")
    .icon(icon)
    .tooltip("BoomBang Launcher")
    .menu(&menu)
    .show_menu_on_left_click(false)
    .on_menu_event(|app, event| {
      let id = event.id().as_ref().to_string();
      match id.as_str() {
        "open" => show_launcher(),
        "web" => wv::open_external("https://www.boombang.tv/es/"),
        "quit" => quit(),
        other => {
          if let Some(pid) = other.strip_prefix("play:") {
            if let Some(p) = store::read_profiles().into_iter().find(|p| store::s(p.get("id")) == pid) {
              let _ = create_game(&p);
            }
          }
        }
      }
      let _ = app;
    })
    .on_tray_icon_event(|_tray, event| {
      if let TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } | TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
        show_launcher();
      }
    })
    .build(app());
  if let Ok(t) = tray {
    *core().tray.lock().unwrap() = Some(t);
  }
}

fn tray_menu() -> tauri::Result<Menu<tauri::Wry>> {
  let a = app();
  let menu = Menu::new(a)?;
  menu.append(&MenuItem::with_id(a, "open", "Abrir BoomBang Launcher", true, None::<&str>)?)?;
  let profiles = store::read_profiles();
  if !profiles.is_empty() {
    menu.append(&PredefinedMenuItem::separator(a)?)?;
    for p in profiles.iter().take(20) {
      let id = store::s(p.get("id"));
      menu.append(&MenuItem::with_id(a, format!("play:{id}"), format!("Jugar · {}", store::s(p.get("name"))), true, None::<&str>)?)?;
    }
  }
  menu.append(&PredefinedMenuItem::separator(a)?)?;
  menu.append(&MenuItem::with_id(a, "web", "Abrir web oficial", true, None::<&str>)?)?;
  menu.append(&PredefinedMenuItem::separator(a)?)?;
  menu.append(&MenuItem::with_id(a, "quit", "Salir", true, None::<&str>)?)?;
  Ok(menu)
}

pub fn refresh_tray() {
  if let Some(t) = core().tray.lock().unwrap().as_ref() {
    if let Ok(m) = tray_menu() {
      let _ = t.set_menu(Some(m));
    }
  }
}

// ------------------------------------------------------------------ inicio con Windows
pub fn apply_startup(settings: &Value) {
  #[cfg(windows)]
  {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegDeleteKeyValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    let key = HSTRING::from("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    let name = HSTRING::from("BoomBang Launcher");
    unsafe {
      if store::truthy(&settings["startWithWindows"]) {
        if let Ok(exe) = std::env::current_exe() {
          let hidden = if store::truthy(&settings["minimizeToTray"]) { " --hidden" } else { "" };
          let cmd = format!("\"{}\"{hidden}", exe.display());
          let wide: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
          let _ = RegSetKeyValueW(HKEY_CURRENT_USER, &key, &name, REG_SZ.0, Some(wide.as_ptr() as _), (wide.len() * 2) as u32);
        }
      } else {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &name);
      }
    }
  }
  #[cfg(not(windows))]
  let _ = settings;
}

pub fn credentials_json(id: &str) -> Value {
  match creds::get(id) {
    Some((u, p)) => json!({ "username": u, "password": p }),
    None => Value::Null,
  }
}
