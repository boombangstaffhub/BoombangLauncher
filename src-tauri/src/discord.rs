//! Burbujas de chat de Discord (solo mensajes directos). La web normal de Discord queda abierta escondida, con su
//! propia sesión: se inicia sesión una vez dentro y la sesión la guarda la web, no el launcher. De ahí se leen los
//! chats privados (nombre, foto, sin leer). Al pulsar una burbuja se abre solo esa conversación, pequeña.
//! Los scripts que se ejecutan dentro de la página son los mismos de la 1.x (discord.js → discord-snippets.json).
use crate::{core, store, wv};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::webview::NewWindowResponse;
use tauri::{LogicalPosition, LogicalSize, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

const LABEL: &str = "discord";

fn snippets() -> &'static Value {
  static S: OnceLock<Value> = OnceLock::new();
  S.get_or_init(|| serde_json::from_str(include_str!("../../dist-web/discord-snippets.json")).unwrap_or(json!({})))
}
fn snip(k: &str) -> String {
  store::s(snippets().get(k))
}
fn home() -> String {
  snip("home")
}

#[derive(Default)]
struct St {
  mode: String,
  state: Value,
  last_sig: String,
  parent_game: Option<String>,
  avatars: HashMap<String, String>,
}

fn st() -> &'static Mutex<St> {
  static S: OnceLock<Mutex<St>> = OnceLock::new();
  S.get_or_init(|| Mutex::new(St { mode: "list".into(), state: json!({ "loggedIn": false, "chats": [] }), ..Default::default() }))
}
static POLLING: AtomicBool = AtomicBool::new(false);
static QUITTING: AtomicBool = AtomicBool::new(false);

fn win() -> Option<WebviewWindow> {
  core::app().get_webview_window(LABEL)
}

fn is_discord(u: &url::Url) -> bool {
  u.host_str().map(|h| h == "discord.com" || h.ends_with(".discord.com")).unwrap_or(false)
}
fn is_blocked_path(path: &str) -> bool {
  static RE: OnceLock<regex::Regex> = OnceLock::new();
  RE.get_or_init(|| regex::Regex::new(r"(?i)^/(channels/\d+(/|$)|guild-discovery|discovery|servers|store|shop|quest-home|nitro)").unwrap()).is_match(path)
}

/// Lo que se mete en la página de Discord al cargar: estilos (sin servidores; en modo chat solo la conversación)
/// y la respuesta «seguir en el navegador» cuando ofrece abrir la app instalada.
fn init_script() -> String {
  format!(
    "(function(){{try{{if(window.top!==window||!/(^|\\.)discord\\.com$/.test(location.hostname))return;}}catch(e){{return;}}\
     const add=()=>{{if(document.getElementById('__bb_dc_css'))return;const s=document.createElement('style');s.id='__bb_dc_css';s.textContent={css};(document.head||document.documentElement).appendChild(s);}};\
     if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',()=>{{add();{stay}}},{{once:true}});else{{add();{stay}}}}})();",
    css = json!(snip("pageCss")),
    stay = snip("stayInBrowser")
  )
}

fn create() -> Option<WebviewWindow> {
  if QUITTING.load(Ordering::Relaxed) {
    return None;
  }
  let url: url::Url = home().parse().ok()?;
  let dir = store::data_root().join("WebView2").join("discord");
  let _ = std::fs::create_dir_all(&dir);
  let w = WebviewWindowBuilder::new(core::app(), LABEL, WebviewUrl::External(url))
    .title("Discord")
    .inner_size(900.0, 1000.0)
    .min_inner_size(300.0, 360.0)
    .maximizable(false)
    .visible(false)
    .background_color(tauri::window::Color(49, 51, 56, 255))
    .data_directory(dir)
    .additional_browser_args("--disable-features=CalculateNativeWinOcclusion,msWebOOUI,msPdfOOUI --disable-background-timer-throttling --disable-renderer-backgrounding --disable-backgrounding-occluded-windows")
    .initialization_script_for_all_frames(init_script())
    .on_navigation(|u| {
      // discord://… abriría la app instalada: nunca. Los enlaces de fuera, en el navegador normal.
      if u.scheme() != "http" && u.scheme() != "https" && u.scheme() != "about" {
        return false;
      }
      if u.scheme() == "about" || is_discord(u) || u.as_str().contains("hcaptcha") || u.as_str().contains("recaptcha") {
        if is_discord(u) && is_blocked_path(u.path()) {
          if let Some(w) = win() {
            let h = home();
            let _ = w.eval(&format!("location.replace({})", json!(h)));
          }
          return false;
        }
        return true;
      }
      wv::open_external(u.as_str());
      false
    })
    .on_new_window(|u, _| {
      if (u.scheme() == "https" || u.scheme() == "http") && !is_discord(&u) {
        wv::open_external(u.as_str());
      }
      NewWindowResponse::Deny
    })
    .build()
    .ok()?;
  if let Some(icon) = core::app().default_window_icon() {
    let _ = w.set_icon(icon.clone());
  }
  wv::restrict_permissions(&w, &["notifications"]);
  let w2 = w.clone();
  w.on_window_event(move |ev| match ev {
    WindowEvent::CloseRequested { api, .. } => {
      if !QUITTING.load(Ordering::Relaxed) {
        api.prevent_close();
        hide();
      }
    }
    WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
      let chat = st().lock().unwrap().mode == "chat";
      if chat && w2.is_visible().unwrap_or(false) && !w2.is_minimized().unwrap_or(false) {
        if let (Ok(p), Ok(s), Ok(f)) = (w2.outer_position(), w2.inner_size(), w2.scale_factor()) {
          let (p, s) = (p.to_logical::<f64>(f), s.to_logical::<f64>(f));
          if p.x > -10000.0 {
            let mut set = store::read_settings();
            set["discordBounds"] = json!({ "x": p.x.round(), "y": p.y.round(), "width": s.width.round(), "height": s.height.round() });
            let _ = store::write_settings(&set);
          }
        }
      }
    }
    WindowEvent::Destroyed => {
      POLLING.store(false, Ordering::Relaxed);
    }
    _ => {}
  });
  if !POLLING.swap(true, Ordering::Relaxed) {
    tauri::async_runtime::spawn(async {
      while POLLING.load(Ordering::Relaxed) {
        tokio::time::sleep(Duration::from_secs(3)).await;
        read_chats().await;
      }
    });
  }
  Some(w)
}

fn ensure_win() -> Option<WebviewWindow> {
  win().or_else(create)
}

pub fn ensure() -> Value {
  ensure_win();
  st().lock().unwrap().state.clone()
}

fn set_mode(m: &str) {
  st().lock().unwrap().mode = m.to_string();
  if let Some(w) = win() {
    let _ = w.eval(&format!("try{{document.documentElement.setAttribute('data-bb-mode',{})}}catch(e){{}}", json!(m)));
  }
}

async fn avatar_data(url: &str) -> String {
  if !url.starts_with("https:") {
    return String::new();
  }
  static RE: OnceLock<regex::Regex> = OnceLock::new();
  let small = RE.get_or_init(|| regex::Regex::new(r"([?&])size=\d+").unwrap()).replace(url, "${1}size=64").to_string();
  if let Some(d) = st().lock().unwrap().avatars.get(&small) {
    return d.clone();
  }
  let mut data = String::new();
  if let Ok(r) = crate::net::client().get(&small).timeout(Duration::from_secs(8)).send().await {
    if r.status().is_success() {
      let ct = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("image/png").to_string();
      if let Ok(b) = r.bytes().await {
        use base64::Engine;
        data = format!("data:{ct};base64,{}", base64::engine::general_purpose::STANDARD.encode(&b));
      }
    }
  }
  let mut s = st().lock().unwrap();
  if s.avatars.len() > 200 {
    s.avatars.clear();
  }
  s.avatars.insert(small, data.clone());
  data
}

pub async fn read_chats() {
  let Some(w) = win() else { return };
  let expr = format!("(() => {{ const r = {}; return {{ href: location.href, r }}; }})()", snip("list"));
  let Ok(v) = wv::eval_value(&w, &expr).await else { return };
  // Un servidor abierto desde dentro (sin recargar la página): de vuelta a los mensajes directos.
  if let Ok(u) = url::Url::parse(&store::s(v.get("href"))) {
    if is_discord(&u) && is_blocked_path(u.path()) {
      let _ = w.eval(&format!("location.replace({})", json!(home())));
    }
  }
  let r = v.get("r").cloned().unwrap_or(Value::Null);
  if r.is_null() {
    return;
  }
  let mut chats = vec![];
  for c in r["chats"].as_array().cloned().unwrap_or_default().into_iter().take(60) {
    let name: String = store::s(c.get("name")).chars().take(40).collect();
    let avatar = avatar_data(&store::s(c.get("avatar"))).await;
    chats.push(json!({ "id": store::s(c.get("id")), "name": name, "unread": store::num(c.get("unread")).unwrap_or(0.0) as i64, "avatar": avatar }));
  }
  let logged = store::truthy(&r["loggedIn"]);
  let sig = json!([logged, chats.iter().map(|c| json!([c["id"], c["name"], c["unread"], store::s(c.get("avatar")).len()])).collect::<Vec<_>>()]).to_string();
  let state = json!({ "loggedIn": logged, "chats": chats });
  let changed = {
    let mut s = st().lock().unwrap();
    s.state = state.clone();
    if s.last_sig != sig {
      s.last_sig = sig;
      true
    } else {
      false
    }
  };
  if changed {
    for (id, _) in core::games() {
      core::send_client_command(&id, json!({ "type": "discord-state", "state": state }));
    }
  }
}

/// La ventanita delante del juego (ventana «hija» del juego, sin estar encima de todas las demás apps).
fn attach(w: &WebviewWindow, game: Option<&WebviewWindow>) {
  #[cfg(windows)]
  {
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowLongPtrW, GWLP_HWNDPARENT};
    if let (Ok(h), Some(g)) = (w.hwnd(), game.and_then(|g| g.hwnd().ok())) {
      unsafe { SetWindowLongPtrW(windows::Win32::Foundation::HWND(h.0), GWLP_HWNDPARENT, g.0 as isize) };
    }
  }
  #[cfg(not(windows))]
  let _ = (w, game);
}

fn detach(w: &WebviewWindow) {
  #[cfg(windows)]
  {
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowLongPtrW, GWLP_HWNDPARENT};
    if let Ok(h) = w.hwnd() {
      unsafe { SetWindowLongPtrW(windows::Win32::Foundation::HWND(h.0), GWLP_HWNDPARENT, 0) };
    }
  }
  #[cfg(not(windows))]
  let _ = w;
}

fn game_logical_bounds(g: &WebviewWindow) -> Option<(f64, f64, f64, f64)> {
  let f = g.scale_factor().ok()?;
  let p = g.outer_position().ok()?.to_logical::<f64>(f);
  let s = g.outer_size().ok()?.to_logical::<f64>(f);
  Some((p.x, p.y, s.width, s.height))
}

pub fn open_chat(chat_id: &str, profile_id: &str, name: &str) {
  let Some(w) = ensure_win() else { return };
  set_mode("chat");
  let digits: String = chat_id.chars().filter(|c| c.is_ascii_digit()).collect();
  let path = format!("/channels/@me/{digits}");
  let url = format!("{}/{digits}", home());
  let _ = w.eval(&snip("closePopouts"));
  let _ = w.eval(&format!(
    "(function(){{ if (!document.querySelector('a[href*=\"/channels/@me\"]')) {{ location.href = {u}; return; }} history.pushState(null, '', {p}); dispatchEvent(new PopStateEvent('popstate')); }})()",
    u = json!(url),
    p = json!(path)
  ));
  let game = core::get_game(profile_id);
  attach(&w, game.as_ref());
  st().lock().unwrap().parent_game = game.as_ref().map(|_| profile_id.to_string());
  let saved = store::read_settings()["discordBounds"].clone();
  if saved.get("width").and_then(|v| v.as_f64()).unwrap_or(0.0) > 0.0 {
    let _ = w.set_size(LogicalSize::new(store::num(saved.get("width")).unwrap_or(370.0), store::num(saved.get("height")).unwrap_or(560.0)));
    let _ = w.set_position(LogicalPosition::new(store::num(saved.get("x")).unwrap_or(0.0), store::num(saved.get("y")).unwrap_or(0.0)));
  } else if let Some((gx, gy, gw, gh)) = game.as_ref().and_then(game_logical_bounds) {
    let _ = w.set_size(LogicalSize::new(370.0, (gh - 140.0).min(560.0)));
    let _ = w.set_position(LogicalPosition::new(gx + gw - 400.0, gy + 90.0));
  } else {
    let _ = w.set_size(LogicalSize::new(370.0, 560.0));
  }
  let _ = w.set_title(&if name.is_empty() { "Discord".to_string() } else { format!("{name} · Discord") });
  let _ = w.show();
  let _ = w.set_focus();
}

pub fn open_login(profile_id: &str) {
  let Some(w) = ensure_win() else { return };
  set_mode("list");
  let game = core::get_game(profile_id);
  attach(&w, game.as_ref());
  st().lock().unwrap().parent_game = game.as_ref().map(|_| profile_id.to_string());
  if let Some((gx, gy, gw, gh)) = game.as_ref().and_then(game_logical_bounds) {
    let _ = w.set_size(LogicalSize::new(900.0, (gh - 100.0).min(720.0)));
    let _ = w.set_position(LogicalPosition::new(gx + (gw / 2.0).round() - 450.0, gy + 60.0));
  }
  let _ = w.set_title("Discord · inicia sesión");
  let _ = w.show();
  let _ = w.set_focus();
}

pub fn is_open() -> bool {
  win().map(|w| w.is_visible().unwrap_or(false)).unwrap_or(false)
}

pub fn hide() {
  if let Some(w) = win() {
    let _ = w.hide();
    set_mode("list");
    let _ = w.set_size(LogicalSize::new(900.0, 1000.0));
  }
  tauri::async_runtime::spawn(async {
    tokio::time::sleep(Duration::from_millis(500)).await;
    read_chats().await;
  });
}

/// El juego al que estaba enganchada la ventanita se ha cerrado.
pub fn game_closed(profile_id: &str) {
  let was = st().lock().unwrap().parent_game.clone();
  if was.as_deref() == Some(profile_id) {
    if let Some(w) = win() {
      detach(&w);
    }
    st().lock().unwrap().parent_game = None;
    hide();
  }
  // Sin juegos abiertos, Discord se cierra del todo (como en la 1.x).
  let me = core::game_label(profile_id);
  let others = core::app().webview_windows().keys().filter(|k| k.starts_with("game-") && **k != me).count();
  if others == 0 {
    close_window();
  }
}

fn close_window() {
  POLLING.store(false, Ordering::Relaxed);
  if let Some(w) = win() {
    let _ = w.destroy();
  }
}

pub fn quit() {
  QUITTING.store(true, Ordering::Relaxed);
  close_window();
}

pub async fn logout() -> Value {
  if let Some(w) = ensure_win() {
    wv::clear_all_data(&w).await;
    {
      let mut s = st().lock().unwrap();
      s.avatars.clear();
      s.state = json!({ "loggedIn": false, "chats": [] });
      s.last_sig.clear();
    }
    let state = json!({ "loggedIn": false, "chats": [] });
    for (id, _) in core::games() {
      core::send_client_command(&id, json!({ "type": "discord-state", "state": state }));
    }
    let _ = w.eval(&format!("location.replace({})", json!(home())));
  }
  json!(true)
}

/// Hace `run` con la página dibujada: una ventana escondida no se dibuja y los menús de Discord solo funcionan
/// dibujados. Se enseña un momento fuera de la pantalla y se vuelve a esconder.
async fn with_page<F, Fut>(run: F) -> Value
where
  F: FnOnce(WebviewWindow) -> Fut,
  Fut: std::future::Future<Output = Value>,
{
  let Some(w) = ensure_win() else { return json!({ "ok": false, "message": "no se pudo abrir Discord." }) };
  for _ in 0..40 {
    if store::truthy(&st().lock().unwrap().state["loggedIn"]) {
      break;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    read_chats().await;
  }
  if !store::truthy(&st().lock().unwrap().state["loggedIn"]) {
    return json!({ "ok": false, "message": "inicia sesión primero (burbuja de arriba)." });
  }
  let prev_mode = st().lock().unwrap().mode.clone();
  let prev_path = wv::eval_value(&w, "location.pathname").await.ok().map(|v| store::s(Some(&v))).unwrap_or_default();
  let was_visible = w.is_visible().unwrap_or(false);
  let mut old_pos = None;
  if !was_visible {
    old_pos = w.outer_position().ok();
    let _ = w.set_skip_taskbar(true);
    let _ = w.set_position(tauri::PhysicalPosition::new(-32000, -32000));
    let _ = w.show();
    tokio::time::sleep(Duration::from_millis(450)).await;
  }
  set_mode("list");
  let r = run(w.clone()).await;
  let _ = wv::eval_value(&w, &snip("closePopouts")).await;
  let chat_re = regex::Regex::new(r"^/channels/@me/\d+").unwrap();
  if was_visible && chat_re.is_match(&prev_path) {
    let _ = w.eval(&format!("history.pushState(null,'',{});dispatchEvent(new PopStateEvent('popstate'))", json!(prev_path)));
  }
  if !was_visible {
    tokio::time::sleep(Duration::from_millis(300)).await;
    let _ = w.hide();
    if let Some(p) = old_pos {
      let _ = w.set_position(p);
    }
    let _ = w.set_skip_taskbar(false);
  }
  set_mode(if was_visible { &prev_mode } else { "list" });
  r
}

fn dlog(line: &str) {
  if !cfg!(debug_assertions) {
    return;
  }
  use std::io::Write;
  if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(store::file("discord-log.txt")) {
    let _ = writeln!(f, "{}  {line}", chrono::Local::now().format("%H:%M:%S"));
  }
}

/// ":discord online | afk | offline"
pub async fn set_status(want: &str) -> Value {
  if !["online", "idle", "dnd", "invisible"].contains(&want) {
    return json!({ "ok": false, "message": "estado no válido." });
  }
  let code = snip("status").replace("\"__WANT__\"", &json!(want).to_string());
  let r = with_page(move |w| async move {
    let mut res = Value::Null;
    for attempt in 0..2 {
      res = wv::eval_value(&w, &code).await.unwrap_or_else(|_| json!({ "ok": false, "message": "no se pudo cambiar el estado." }));
      dlog(&format!("estado intento {}: {res}", attempt + 1));
      if store::truthy(&res["ok"]) {
        break;
      }
      if !store::s(res.get("seen")).is_empty() {
        res["message"] = json!("Discord no ha cambiado el estado (sigue igual). Prueba otra vez.");
      }
      tokio::time::sleep(Duration::from_millis(500)).await;
    }
    res
  })
  .await;
  if r.is_null() { json!({ "ok": false, "message": "no se pudo cambiar el estado." }) } else { r }
}

/// ":add usuario": solicitud de amistad.
pub async fn add_friend(user: &str) -> Value {
  let user = user.trim().trim_start_matches('@').to_string();
  let ok = regex::Regex::new(r"^[\w.]{2,32}(#\d{4})?$").unwrap().is_match(&user);
  if !ok {
    return json!({ "ok": false, "message": format!("«{user}» no parece un usuario de Discord.") });
  }
  let code = snip("addFriend").replace("\"__USER__\"", &json!(user).to_string());
  let r = with_page(move |w| async move {
    let res = wv::eval_value(&w, &code).await.unwrap_or(Value::Null);
    dlog(&format!("añadir: {res}"));
    res
  })
  .await;
  if store::truthy(&r["captcha"]) {
    open_login("");
  }
  if r.is_null() { json!({ "ok": false, "message": "no se pudo enviar la solicitud." }) } else { r }
}
