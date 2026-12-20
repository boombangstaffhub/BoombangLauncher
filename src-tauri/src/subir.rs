//! Subir datos: dos perfiles del launcher en segundo plano, uno envía y otro acepta.
//!   EMISOR   → baldosa BLANCA, envía Beso / Cóctel / Flor
//!   RECEPTOR → baldosa ROJA, acepta con el tick verde
//! Cada cuenta tiene su propio WebView2 (con la sesión de su perfil) en una ventana fuera de la pantalla, sin icono en
//! la barra de tareas y sin foco: no se ve nada. Chromium no la frena (sin cálculo de ventanas tapadas) y con
//! --disable-gpu-vsync sigue dibujando aunque se apaguen las pantallas. Los clics son reales (DevTools del WebView2).
//! Si sale un CAPTCHA no se salta: la ventana se trae al centro para que lo resuelva la persona y luego vuelve a irse.
//! Es la misma lógica que la 1.9.x (subir-datos.js), pasada a Rust para que no la frene el launcher en segundo plano.
use crate::{core, creds, store, wv};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde_json::{json, Map, Value};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const GAME_URL: &str = "https://static.boombang.tv/betahtml5/index.html?lang=es";
const MIN_ESPERA: i64 = 3100; // por debajo el juego cuelga los envíos
const FILE: &str = "subir-datos.json";
/// Las mismas opciones que el juego, más dibujar sin esperar al monitor (pantallas apagadas).
const BOT_ARGS_EXTRA: &str = " --disable-gpu-vsync";
/// Fuera de la pantalla, cada una en su sitio (sin taparse) y lejos de -32000, que es donde Windows deja las minimizadas.
fn far(role: &str) -> (i32, i32) {
  if role == "emisor" { (-24000, -24000) } else { (-21000, -24000) }
}

/// (nombre, imagen del botón en la ficha, contador del juego, espera por defecto en ms: lo que aguanta sin colgarse)
const GIFTS: [(&str, &str, &str, i64); 3] = [
  ("Beso", r"/\/ficha\/beso\.png/i", "receivedKisses", 3100),
  ("Cóctel", r"/\/ficha\/cocktail\.png/i", "receivedCocktails", 8800),
  ("Flor", r"/\/ficha\/rosa\.png/i", "receivedRoses", 4900),
];
fn gift(name: &str) -> (&'static str, &'static str, &'static str, i64) {
  GIFTS.iter().copied().find(|g| g.0 == name).unwrap_or(GIFTS[0])
}

/// Código que se ejecuta DENTRO del juego para leerlo.
const PAGE_HELPERS: &str = r#"
  const __vis = el => { if (!el) return false; const r = el.getBoundingClientRect(); const s = getComputedStyle(el);
    return r.width > 0 && r.height > 0 && s.display !== 'none' && s.visibility !== 'hidden' && Number(s.opacity) > 0.05; };
  const __center = el => { const r = el.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; };
  const __byText = (t, root = document) => [...root.querySelectorAll('button,[role="button"],a,div,span,li,p')]
    .filter(el => __vis(el) && String(el.innerText || el.textContent || '').replace(/\s+/g, ' ').trim().toLowerCase() === String(t).toLowerCase())
    .sort((a, b) => { const ar = a.getBoundingClientRect(), br = b.getBoundingClientRect(); return ar.width * ar.height - br.width * br.height; })[0] || null;
  const __byImg = re => [...document.querySelectorAll('img')].find(i => __vis(i) && re.test(i.src)) || null;
"#;

/// En segundo plano el juego no necesita más de ~12 imágenes por segundo: gasta mucho menos.
const RAF_CAP: &str = r#"(()=>{try{if(window.__bbRafCap)return;window.__bbRafCap=1;const raf=window.requestAnimationFrame.bind(window);
let q=[],id=0,last=0,armed=false,gen=0;const MIN=1000/12;window.__bbFrames=0;
function pump(g){if(g!==gen||!armed)return;armed=false;const t=performance.now();last=t;window.__bbFrames++;const cbs=q;q=[];for(const c of cbs){try{c.f(t)}catch(e){}}}
function arm(){if(armed)return;armed=true;const g=++gen;const wait=Math.max(0,MIN-(performance.now()-last));
setTimeout(()=>{raf(()=>pump(g));setTimeout(()=>pump(g),120);},wait);}
window.requestAnimationFrame=function(f){const i=++id;q.push({i,f});arm();return i;};
window.cancelAnimationFrame=function(i){q=q.filter(x=>x.i!==i);};}catch(e){}})();"#;

const STATE_READ: &str = r#"
  const out = {};
  out.login = [...document.querySelectorAll('input[type="password"]')].some(__vis);
  out.captcha = [...document.querySelectorAll('iframe')].some(f => /challenges\.cloudflare\.com|turnstile|recaptcha|hcaptcha/i.test(f.src || '') && __vis(f)) ||
    /verifique que es un ser humano|no pudimos verificar que no eres un bot/i.test(document.body?.innerText || '');
  let r = null; try { r = window.BoomBang && BoomBang.smr(); } catch (_) {}
  out.game = !!r;
  out.avatars = [];
  if (r && r.avatars) for (const a of r.avatars.values()) {
    const i = a.avatarInfo || {};
    out.avatars.push({ name: String(i.username || ''), x: a.position?.x, y: a.position?.y, sx: a.screenPos?.x, sy: a.screenPos?.y,
      stats: { receivedKisses: i.receivedKisses, receivedCocktails: i.receivedCocktails, receivedRoses: i.receivedRoses } });
  }
  const cv = document.getElementById('BoomBangCanvas') || document.querySelector('canvas');
  if (cv) { const cr = cv.getBoundingClientRect(); const lw = parseFloat(cv.style.width) || cr.width; out.cv = { x: cr.x, y: cr.y, w: cr.width, h: cr.height, k: cr.width / lw }; }
  const chat = [...document.querySelectorAll('input, textarea')].some(e => __vis(e) && /chatear/i.test(e.placeholder || ''));
  out.inRoom = !!(r && r.avatars && r.avatars.size > 0 && (r.spaceModel || chat));
  out.vw = window.innerWidth;
  return out;
"#;

fn page(code: &str) -> String {
  format!("(() => {{ {PAGE_HELPERS} {code} }})()")
}
fn jstr(s: &str) -> String {
  json!(s).to_string()
}
async fn sleep(ms: u64) {
  tokio::time::sleep(Duration::from_millis(ms)).await;
}
fn now_ms() -> i64 {
  chrono::Utc::now().timestamp_millis()
}

// ------------------------------------------------------------------ ajustes
fn clamp(v: Option<&Value>, d: f64, lo: f64, hi: f64) -> f64 {
  store::num(v).filter(|n| n.is_finite()).map(|n| n.clamp(lo, hi)).unwrap_or(d)
}

/// Igual que normalize() de la 1.x: valores por defecto, límites y la espera de cada dato.
pub fn normalize(cfg: &Value) -> Value {
  let g = |k: &str| cfg.get(k);
  let dato = store::s(g("dato"));
  let dato = if GIFTS.iter().any(|x| x.0 == dato) { dato } else { "Beso".to_string() };
  let text = |k: &str| store::s(g(k)).trim().chars().take(40).collect::<String>();
  // esperas (lo que espera ahora) y esperasBase (a lo que vuelve cuando todo va bien)
  let src = match g("esperas") {
    Some(v) if v.is_object() => v.clone(),
    _ => match g("espera") {
      Some(v) if !v.is_null() => json!({ "Beso": v }),
      _ => json!({}),
    },
  };
  let base_src = g("esperasBase").filter(|v| v.is_object()).cloned().unwrap_or(json!({}));
  let mut esperas = Map::new();
  let mut bases = Map::new();
  for (name, _, _, def) in GIFTS {
    esperas.insert(name.into(), json!(clamp(src.get(name), def as f64, MIN_ESPERA as f64, 60000.0).round() as i64));
    bases.insert(name.into(), json!(clamp(base_src.get(name), def as f64, MIN_ESPERA as f64, 60000.0).round() as i64));
  }
  if let Some(man) = g("esperaManual").filter(|v| v.is_object()) {
    let d = store::s(man.get("dato"));
    if let Some(def) = GIFTS.iter().find(|x| x.0 == d).map(|x| x.3) {
      if let Some(v) = store::num(man.get("value")).filter(|n| n.is_finite()) {
        let v = v.clamp(MIN_ESPERA as f64, 60000.0).round() as i64;
        let _ = def;
        esperas.insert(d.clone(), json!(v));
        bases.insert(d, json!(v));
      }
    }
  }
  let tile = |k: &str, dx: i64, dy: i64| {
    let t = g(k);
    json!({ "x": clamp(t.and_then(|t| t.get("x")), dx as f64, 0.0, 200.0).round() as i64, "y": clamp(t.and_then(|t| t.get("y")), dy as f64, 0.0, 200.0).round() as i64 })
  };
  json!({
    "emisorId": store::s(g("emisorId")), "receptorId": store::s(g("receptorId")),
    "isla": text("isla"), "zona": text("zona"), "dato": dato,
    "esperas": esperas, "esperasBase": bases,
    "clicE": clamp(g("clicE"), 70.0, 10.0, 2000.0), "clicR": clamp(g("clicR"), 70.0, 10.0, 2000.0),
    "atascoE": clamp(g("atascoE"), 5.0, 2.0, 600.0), "atascoR": clamp(g("atascoR"), 120.0, 5.0, 3600.0),
    "baldosasAuto": g("baldosasAuto") != Some(&Value::Bool(false)),
    "baldosaE": tile("baldosaE", 14, 11), "baldosaR": tile("baldosaR", 13, 10),
    "baldosasCache": g("baldosasCache").filter(|v| v.is_object()).cloned().unwrap_or(json!({}))
  })
}

fn read_store() -> Value {
  store::read_json(&store::file(FILE), json!({}))
}
pub fn read_config() -> Value {
  normalize(&read_store().get("cfg").cloned().unwrap_or(json!({})))
}
fn read_zona_pass() -> String {
  read_store().get("zonaPassEnc").and_then(|v| v.as_str()).and_then(creds::decrypt_string).unwrap_or_default()
}
fn has_zona_pass() -> bool {
  !read_zona_pass().is_empty()
}
/// zona_pass: None = no tocar · Some("") = borrar · Some(texto) = guardar cifrada.
pub fn write_config(cfg: &Value, zona_pass: Option<&str>) -> Value {
  let mut st = store::obj(&read_store());
  let c = normalize(cfg);
  st.insert("cfg".into(), c.clone());
  match zona_pass {
    Some("") => {
      st.remove("zonaPassEnc");
    }
    Some(p) => {
      if let Some(enc) = creds::encrypt_string(p) {
        st.insert("zonaPassEnc".into(), json!(enc));
      }
    }
    None => {}
  }
  let _ = store::write_json(&store::file(FILE), &Value::Object(st));
  c
}

// ------------------------------------------------------------------ estado general
struct Mgr {
  run: AtomicU64, // 0 = parado; si no, número de la vuelta actual
  next_run: AtomicU64,
  cfg: Mutex<Value>,
  zona_pass: Mutex<String>,
  count: AtomicU64,
  cancels: AtomicU64,
  started: Mutex<i64>,
  log: Mutex<VecDeque<Value>>,
  bots: Mutex<Option<(Arc<Bot>, Arc<Bot>)>>,
  tiles_found: AtomicBool,
  paused: AtomicBool,
  awake: Mutex<Option<Arc<AtomicBool>>>,
}

fn mgr() -> &'static Mgr {
  static M: OnceLock<Mgr> = OnceLock::new();
  M.get_or_init(|| Mgr {
    run: AtomicU64::new(0),
    next_run: AtomicU64::new(1),
    cfg: Mutex::new(read_config()),
    zona_pass: Mutex::new(String::new()),
    count: AtomicU64::new(0),
    cancels: AtomicU64::new(0),
    started: Mutex::new(0),
    log: Mutex::new(VecDeque::new()),
    bots: Mutex::new(None),
    tiles_found: AtomicBool::new(false),
    paused: AtomicBool::new(false),
    awake: Mutex::new(None),
  })
}

/// Última vez (ms) que la cuenta que recibe vio el cartel de aceptar.
static LAST_CARTEL: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

fn cfg() -> Value {
  mgr().cfg.lock().unwrap().clone()
}
fn alive(run: u64) -> bool {
  run != 0 && mgr().run.load(Ordering::Relaxed) == run
}
pub fn running() -> bool {
  mgr().run.load(Ordering::Relaxed) != 0
}

fn log(kind: &str, msg: &str, tag: &str) {
  let line = json!({ "t": now_ms(), "kind": kind, "tag": tag, "msg": msg });
  {
    let mut l = mgr().log.lock().unwrap();
    l.push_back(line.clone());
    while l.len() > 300 {
      l.pop_front();
    }
  }
  core::notify_launcher("subir:log", line);
}

pub fn status() -> Value {
  let m = mgr();
  let run = running();
  let started = *m.started.lock().unwrap();
  let count = m.count.load(Ordering::Relaxed);
  let mins = if started > 0 { (now_ms() - started) as f64 / 60000.0 } else { 0.0 };
  let bots = m.bots.lock().unwrap().clone();
  let who = |b: &Option<Arc<Bot>>| b.as_ref().map(|b| json!({ "name": b.profile_name, "state": b.state() })).unwrap_or(Value::Null);
  let (e, r) = match &bots {
    Some((e, r)) if run => (Some(e.clone()), Some(r.clone())),
    _ => (None, None),
  };
  json!({
    "running": run,
    "emisor": who(&e), "receptor": who(&r),
    "count": count, "cancels": m.cancels.load(Ordering::Relaxed),
    "perMin": if mins > 0.05 { ((count as f64 / mins) * 10.0).round() / 10.0 } else { 0.0 },
    "startedAt": started,
    "baldosas": e.as_ref().map(|e| json!({ "blanca": e.tile_json(), "roja": r.as_ref().map(|r| r.tile_json()) })).unwrap_or(Value::Null),
    "cfg": cfg()
  })
}
fn push_status() {
  core::notify_launcher("subir:status", status());
}

pub fn log_lines() -> Vec<Value> {
  mgr().log.lock().unwrap().iter().cloned().collect()
}

pub fn uses_profile(id: &str) -> bool {
  running() && mgr().bots.lock().unwrap().as_ref().map(|(e, r)| e.profile_id == id || r.profile_id == id).unwrap_or(false)
}

// ------------------------------------------------------------------ una cuenta
#[derive(Default, Clone)]
struct Av {
  name: String,
  x: i64,
  y: i64,
  sx: f64,
  sy: f64,
  stats: Value,
}
#[derive(Default, Clone)]
struct Cv {
  x: f64,
  y: f64,
  w: f64,
  h: f64,
  k: f64,
}
#[derive(Default, Clone)]
struct St {
  login: bool,
  captcha: bool,
  game: bool,
  in_room: bool,
  avatars: Vec<Av>,
  cv: Option<Cv>,
  vw: f64,
}
fn parse_state(v: &Value) -> St {
  let f = |v: Option<&Value>| store::num(v).unwrap_or(0.0);
  St {
    login: v["login"] == true,
    captcha: v["captcha"] == true,
    game: v["game"] == true,
    in_room: v["inRoom"] == true,
    vw: f(v.get("vw")),
    cv: v.get("cv").filter(|c| c.is_object()).map(|c| Cv { x: f(c.get("x")), y: f(c.get("y")), w: f(c.get("w")), h: f(c.get("h")), k: f(c.get("k")).max(0.01) }),
    avatars: v["avatars"]
      .as_array()
      .map(|a| {
        a.iter()
          .map(|x| Av { name: store::s(x.get("name")), x: f(x.get("x")) as i64, y: f(x.get("y")) as i64, sx: f(x.get("sx")), sy: f(x.get("sy")), stats: x["stats"].clone() })
          .collect()
      })
      .unwrap_or_default(),
  }
}

struct Bot {
  role: &'static str,
  label: String,
  profile_id: String,
  profile_name: String,
  user: String,
  pass: String,
  tile: Mutex<(i64, i64)>,
  state: Mutex<(String, Instant)>,
  in_zone: AtomicBool,
  visible: AtomicBool,
  last_login: Mutex<Option<Instant>>,
  login_tries: AtomicU64,
  fav_active: AtomicBool,
  fav_waits: AtomicU64,
  backoff_ms: AtomicU64,
}

impl Bot {
  fn new(role: &'static str, profile: &Value, user: String, pass: String, tile: (i64, i64)) -> Bot {
    Bot {
      role,
      label: format!("subir-{role}"),
      profile_id: store::s(profile.get("id")),
      profile_name: store::s(profile.get("name")),
      user,
      pass,
      tile: Mutex::new(tile),
      state: Mutex::new(("INICIO".into(), Instant::now())),
      in_zone: AtomicBool::new(false),
      visible: AtomicBool::new(false),
      last_login: Mutex::new(None),
      login_tries: AtomicU64::new(0),
      fav_active: AtomicBool::new(false),
      fav_waits: AtomicU64::new(0),
      backoff_ms: AtomicU64::new(30000),
    }
  }
  fn log(&self, kind: &str, msg: &str) {
    log(kind, msg, self.role);
  }
  fn state(&self) -> String {
    self.state.lock().unwrap().0.clone()
  }
  fn state_age(&self) -> Duration {
    self.state.lock().unwrap().1.elapsed()
  }
  fn set_state(&self, s: &str) {
    let changed = {
      let mut st = self.state.lock().unwrap();
      if st.0 != s {
        *st = (s.to_string(), Instant::now());
        true
      } else {
        false
      }
    };
    if changed {
      push_status();
    }
  }
  fn tile(&self) -> (i64, i64) {
    *self.tile.lock().unwrap()
  }
  fn tile_json(&self) -> Value {
    let (x, y) = self.tile();
    json!({ "x": x, "y": y })
  }
  fn win(&self) -> Option<WebviewWindow> {
    core::app().get_webview_window(&self.label)
  }

  /// Abre su WebView2 con la sesión del perfil, fuera de la pantalla (o visible, para un CAPTCHA).
  fn open(&self, visible: bool) -> Result<(), String> {
    // Ya abierta: no se crea otra (daba «already exists» al abrir dos veces la misma cuenta).
    if self.win().is_some() {
      return Ok(());
    }
    self.visible.store(visible, Ordering::Relaxed);
    let dir = core::profile_data_dir(&self.profile_id);
    let _ = std::fs::create_dir_all(&dir);
    let url = GAME_URL.parse().map_err(|_| "URL no válida".to_string())?;
    let mut b = WebviewWindowBuilder::new(core::app(), &self.label, WebviewUrl::External(url))
      .title(format!("BoomBang — {} (Subir datos)", self.profile_name))
      .inner_size(1280.0, 800.0)
      .background_color(tauri::window::Color(0, 0, 0, 255))
      .data_directory(dir)
      .additional_browser_args(&format!("{}{}", core::GAME_BROWSER_ARGS, BOT_ARGS_EXTRA))
      .initialization_script(RAF_CAP)
      .skip_taskbar(!visible)
      .focused(visible)
      .on_new_window(|url, _| {
        wv::open_external(url.as_str());
        tauri::webview::NewWindowResponse::Deny
      });
    b = if visible { b.center() } else { b.position(far(self.role).0 as f64, far(self.role).1 as f64) };
    let w = b.build().map_err(|e| e.to_string())?;
    if let Some(icon) = core::app().default_window_icon() {
      let _ = w.set_icon(icon.clone());
    }
    wv::set_muted(&w, true);
    if !visible {
      let _ = w.set_position(tauri::PhysicalPosition::new(far(self.role).0, far(self.role).1));
    }
    Ok(())
  }

  /// true = escondida fuera de la pantalla · false = delante para que resuelvas un CAPTCHA.
  fn ghost(&self, on: bool) {
    self.visible.store(!on, Ordering::Relaxed);
    if let Some(w) = self.win() {
      let _ = w.unminimize();
      let _ = w.set_skip_taskbar(on);
      if on {
        let _ = w.set_position(tauri::PhysicalPosition::new(far(self.role).0, far(self.role).1));
      } else {
        let _ = w.center();
        let _ = w.set_focus();
      }
    }
  }

  async fn reload(&self, reason: &str) {
    let Some(w) = self.win() else { return };
    self.in_zone.store(false, Ordering::Relaxed);
    self.login_tries.store(0, Ordering::Relaxed);
    self.set_state("RECARGANDO");
    self.log("info", &format!("Recargando el juego{}...", if reason.is_empty() { String::new() } else { format!(" ({reason})") }));
    if let Ok(u) = GAME_URL.parse() {
      let _ = w.navigate(u);
    }
  }

  /// El juego se cree con foco y activo aunque la ventana esté escondida (si no, Windows puede dormirlo).
  async fn wake(&self) {
    if let Some(w) = self.win() {
      let _ = wv::cdp(&w, "Emulation.setFocusEmulationEnabled", json!({ "enabled": true })).await;
      let _ = wv::cdp(&w, "Page.setWebLifecycleState", json!({ "state": "active" })).await;
    }
  }

  /// Qué ve esta cuenta ahora mismo (para el registro cuando algo no llega).
  async fn diag(&self) -> String {
    let Some(w) = self.win() else { return "sin ventana".into() };
    let code = format!(
      "(async () => {{ {PAGE_HELPERS} const f0 = window.__bbFrames || 0; await new Promise(r => setTimeout(r, 1000));
        const imgs = [...document.querySelectorAll('img')].filter(i => /action\\//i.test(i.src)).map(i => i.src.split('/').pop() + (__vis(i) ? '' : ' (oculta)'));
        const seen = [...new Set([...document.querySelectorAll('img')].filter(__vis).map(i => (i.src.split('?')[0].split('/').slice(-2).join('/'))))].slice(0, 12);
        return 'página ' + document.visibilityState + (document.hasFocus() ? ' con foco' : ' sin foco') + ', ' + ((window.__bbFrames || 0) - f0) + ' fps, botones: ' + (imgs.join(', ') || 'ninguno') + ' · se ve: ' + (seen.join(', ') || 'nada'); }})()"
    );
    match tokio::time::timeout(Duration::from_secs(8), wv::eval_value(&w, &code)).await {
      Ok(Ok(v)) => v.as_str().unwrap_or("?").to_string(),
      _ => "no responde".into(),
    }
  }

  /// Guarda lo que se ve en esta cuenta en la carpeta de datos del launcher.
  async fn snapshot(&self, name: &str) -> Option<String> {
    let w = self.win()?;
    let shot = wv::cdp(&w, "Page.captureScreenshot", json!({ "format": "png", "fromSurface": true })).await.ok()?;
    let bytes = B64.decode(store::s(shot.get("data"))).ok()?;
    let path = store::file(name);
    std::fs::write(&path, bytes).ok()?;
    Some(path.display().to_string())
  }

  async fn js(&self, code: &str) -> Option<Value> {
    let w = self.win()?;
    match tokio::time::timeout(Duration::from_secs(12), wv::eval_value(&w, &page(code))).await {
      Ok(Ok(v)) => Some(v),
      _ => None,
    }
  }
  async fn read(&self) -> Option<St> {
    let v = self.js(STATE_READ).await?;
    if !v.is_object() {
      return None;
    }
    Some(parse_state(&v))
  }

  // ---- entrada «de verdad» (el juego ignora los clics simulados por código)
  async fn click(&self, x: f64, y: f64) {
    if let Some(w) = self.win() {
      let _ = wv::click(&w, x, y, 1).await;
    }
  }
  async fn key_enter(&self) {
    if let Some(w) = self.win() {
      for t in ["keyDown", "keyUp"] {
        let _ = wv::cdp(&w, "Input.dispatchKeyEvent", json!({ "type": t, "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13, "text": if t == "keyDown" { "\r" } else { "" } })).await;
      }
    }
  }
  async fn key_escape(&self) {
    if let Some(w) = self.win() {
      for t in ["keyDown", "keyUp"] {
        let _ = wv::cdp(&w, "Input.dispatchKeyEvent", json!({ "type": t, "key": "Escape", "code": "Escape", "windowsVirtualKeyCode": 27 })).await;
      }
    }
  }
  /// ¿Tiene abierta su propia ficha (el panel de arriba a la derecha con su nombre)?
  async fn own_ficha_open(&self) -> bool {
    let names = json!([self.user, self.profile_name]).to_string();
    self
      .js(&format!(
        "const names = {names}.map(n => String(n).toLowerCase());
         return [...document.querySelectorAll('div,span,b,p,h1,h2,h3')].some(el => {{
           if (!__vis(el) || el.children.length) return false;
           const t = String(el.textContent || '').trim().toLowerCase();
           if (!names.includes(t)) return false;
           const r = el.getBoundingClientRect();
           return r.x > innerWidth * 0.55 && r.y < innerHeight * 0.3;
         }});"
      ))
      .await
      == Some(Value::Bool(true))
  }
  /// Cierra su ficha: Escape; si no, un clic en el cielo (fuera de las baldosas, no camina); si no, en su Keko.
  async fn close_own_ficha(&self) {
    self.key_escape().await;
    sleep(300).await;
    if !self.own_ficha_open().await {
      return;
    }
    let Some(st) = self.read().await else { return };
    if let Some(cv) = st.cv.clone() {
      self.click(cv.x + cv.w * 0.3, cv.y + 45.0 * cv.k).await;
      sleep(300).await;
      if !self.own_ficha_open().await {
        return;
      }
    }
    if let Some(m) = self.me(&st) {
      if let Some(p) = Self::game_to_win(&st, (m.sx, m.sy)) {
        self.click(p.0, p.1).await;
        sleep(300).await;
      }
    }
    if self.own_ficha_open().await {
      self.log("warn", "No consigo cerrar su ficha.");
    }
  }
  async fn type_into(&self, pt: (f64, f64), text: &str) {
    self.click(pt.0, pt.1).await;
    sleep(150).await;
    let _ = self
      .js("const a = document.activeElement; if (a && 'value' in a) { const d = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(a), 'value'); d && d.set ? d.set.call(a, '') : (a.value = ''); a.dispatchEvent(new Event('input', { bubbles: true })); } return true;")
      .await;
    if let Some(w) = self.win() {
      let _ = wv::cdp(&w, "Input.insertText", json!({ "text": text })).await;
    }
    sleep(120).await;
  }
  async fn point(&self, code: &str) -> Option<(f64, f64)> {
    let v = self.js(code).await?;
    Some((store::num(v.get("x"))?, store::num(v.get("y"))?))
  }
  async fn click_text(&self, t: &str) -> bool {
    match self.point(&format!("const el = __byText({}); return el ? __center(el) : null;", jstr(t))).await {
      Some((x, y)) => {
        self.click(x, y).await;
        true
      }
      None => false,
    }
  }
  async fn click_img(&self, re: &str) -> bool {
    match self.point(&format!("const el = __byImg({re}); return el ? __center(el) : null;")).await {
      Some((x, y)) => {
        self.click(x, y).await;
        true
      }
      None => false,
    }
  }
  async fn has_text(&self, t: &str) -> bool {
    self.js(&format!("return !!__byText({});", jstr(t))).await == Some(Value::Bool(true))
  }
  async fn has_img(&self, re: &str) -> bool {
    self.js(&format!("return !!__byImg({re});")).await == Some(Value::Bool(true))
  }
  async fn zone_pass_box(&self) -> Option<(f64, f64)> {
    self.point("const i = [...document.querySelectorAll('input')].find(e => __vis(e) && /contrase/i.test(e.placeholder || '') && e.type !== 'password'); return i ? __center(i) : null;").await
  }

  fn me(&self, st: &St) -> Option<Av> {
    let u = self.user.to_lowercase();
    let n = self.profile_name.to_lowercase();
    st.avatars.iter().find(|a| a.name.to_lowercase() == u).or_else(|| st.avatars.iter().find(|a| a.name.to_lowercase() == n)).cloned()
  }
  fn find(st: &St, name: &str) -> Option<Av> {
    let n = name.to_lowercase();
    st.avatars.iter().find(|a| a.name.to_lowercase() == n).cloned()
  }
  // Rejilla isométrica de BoomBang: +40 px en X por (x+y) y +20 px en Y por (y-x), con mi Keko de referencia.
  fn tile_to_game(&self, st: &St, t: (i64, i64)) -> Option<(f64, f64)> {
    let m = self.me(st)?;
    Some((m.sx + (((t.0 + t.1) - (m.x + m.y)) as f64) * 40.0, m.sy + (((t.1 - t.0) - (m.y - m.x)) as f64) * 20.0))
  }
  fn game_to_win(st: &St, p: (f64, f64)) -> Option<(f64, f64)> {
    let c = st.cv.as_ref()?;
    Some((c.x + p.0 * c.k, c.y + p.1 * c.k))
  }
  fn tile_point(&self, st: &St, t: (i64, i64)) -> Option<(f64, f64)> {
    Self::game_to_win(st, self.tile_to_game(st, t)?)
  }

  /// Busca en pantalla la baldosa ROJA y, pegada a ella, la BLANCA.
  async fn detect_tiles(&self) -> Option<((i64, i64), (i64, i64))> {
    let st = self.read().await?;
    self.me(&st)?;
    let cv = st.cv.clone()?;
    let w = self.win()?;
    let shot = wv::cdp(&w, "Page.captureScreenshot", json!({ "format": "png", "fromSurface": true })).await.ok()?;
    let bytes = B64.decode(store::s(shot.get("data"))).ok()?;
    let img = Img::decode(&bytes)?;
    // Con la escala de Windows al 125 % o más la imagen tiene más píxeles que la página.
    let s = if st.vw > 0.0 { img.w as f64 / st.vw } else { 1.0 };
    let pts: [(f64, f64); 8] = [(-26.0, 0.0), (26.0, 0.0), (-13.0, -7.0), (13.0, -7.0), (-13.0, 7.0), (13.0, 7.0), (0.0, -11.0), (0.0, 11.0)];
    let score = |t: (i64, i64), test: fn([u8; 3]) -> bool| -> usize {
      let Some(g) = self.tile_to_game(&st, t) else { return 0 };
      pts.iter().filter(|(dx, dy)| img.px((cv.x + (g.0 + dx) * cv.k) * s, (cv.y + (g.1 + dy) * cv.k) * s).map(test).unwrap_or(false)).count()
    };
    let (mut red, mut best) = (None, 0);
    for x in 0..=60 {
      for y in 0..=60 {
        let Some(p) = self.tile_point(&st, (x, y)) else { continue };
        if p.0 < cv.x || p.1 < cv.y || p.0 > cv.x + cv.w || p.1 > cv.y + cv.h {
          continue;
        }
        let sc = score((x, y), is_red);
        if sc > best {
          best = sc;
          red = Some((x, y));
        }
      }
    }
    let red = red.filter(|_| best >= 6)?;
    let (mut white, mut bw) = (None, 0);
    for (dx, dy) in [(1, 1), (-1, -1), (1, -1), (-1, 1), (1, 0), (-1, 0), (0, 1), (0, -1)] {
      let t = (red.0 + dx, red.1 + dy);
      let sc = score(t, is_white);
      if sc > bw {
        bw = sc;
        white = Some(t);
      }
    }
    Some((red, white.filter(|_| bw >= 6)?))
  }

  async fn login(&self) {
    *self.last_login.lock().unwrap() = Some(Instant::now());
    let n = self.login_tries.fetch_add(1, Ordering::Relaxed) + 1;
    let f = self
      .js(
        "const pass = [...document.querySelectorAll('input[type=\"password\"]')].find(__vis);
         const user = [...document.querySelectorAll('input:not([type=\"password\"]):not([type=\"hidden\"]):not([type=\"checkbox\"])')].find(__vis);
         const btn = __byText('Jugar');
         return pass && user && btn ? { user: __center(user), pass: __center(pass), btn: __center(btn) } : null;",
      )
      .await;
    let Some(f) = f.filter(|v| v.is_object()) else { return };
    let p = |k: &str| (store::num(f[k].get("x")).unwrap_or(0.0), store::num(f[k].get("y")).unwrap_or(0.0));
    self.log("info", &format!("Iniciando sesión (intento {n})..."));
    self.type_into(p("user"), &self.user).await;
    self.type_into(p("pass"), &self.pass).await;
    sleep(300).await;
    let b = p("btn");
    self.click(b.0, b.1).await;
  }

  /// Un paso de navegación según lo que se vea: sala → brújula → isla → área, o menú → Islas → Favoritas → isla → área.
  async fn nav_step(&self, st: &St) -> &'static str {
    let c = cfg();
    let isla = store::s(c.get("isla"));
    let zona = store::s(c.get("zona"));
    if let Some(pt) = self.zone_pass_box().await {
      let zp = mgr().zona_pass.lock().unwrap().clone();
      if zp.is_empty() {
        self.log("fail", &format!("El área «{zona}» pide contraseña. Ponla en Subir datos o dale permisos a esta cuenta en la isla."));
        return "nopass";
      }
      self.log("info", &format!("Escribiendo la contraseña de «{zona}»..."));
      self.type_into(pt, &zp).await;
      self.key_enter().await;
      return "zone";
    }
    if self.has_text(&isla).await && self.has_text(&zona).await && self.has_text("Localizaciones").await {
      self.log("info", &format!("Isla {isla} → entrando en {zona}..."));
      self.click_text(&zona).await;
      return "zone";
    }
    // Pestaña Islas: SIEMPRE el filtro Favoritas (en «Todos» puede salir otra isla o no salir).
    if self.has_text("Favoritas").await {
      if !self.fav_active.load(Ordering::Relaxed) {
        self.log("info", "Islas → Favoritas...");
        self.click_text("Favoritas").await;
        self.fav_active.store(true, Ordering::Relaxed);
        self.fav_waits.store(0, Ordering::Relaxed);
        return "step";
      }
      if self.has_text(&isla).await {
        self.log("info", &format!("Favoritas → {isla}..."));
        self.click_text(&isla).await;
        self.fav_active.store(false, Ordering::Relaxed);
        return "step";
      }
      if self.fav_waits.fetch_add(1, Ordering::Relaxed) + 1 >= 4 {
        self.log("warn", &format!("No veo «{isla}» en Favoritas. Añádela a favoritas en la cuenta {}.", self.profile_name));
        self.fav_active.store(false, Ordering::Relaxed);
      }
      return "wait";
    }
    if self.has_text("Islas").await {
      self.fav_active.store(false, Ordering::Relaxed);
      self.click_text("Islas").await;
      return "step";
    }
    if st.in_room || st.game {
      self.click_img(r"/brujula\./i").await;
      return "step";
    }
    "wait"
  }

  async fn walk_to_tile(&self, run: u64) -> bool {
    let t = self.tile();
    for _ in 0..4 {
      if !alive(run) {
        return false;
      }
      let Some(st) = self.read().await else { return false };
      let Some(m) = self.me(&st) else { return false };
      if (m.x, m.y) == t {
        return true;
      }
      let Some(p) = self.tile_point(&st, t) else { return false };
      self.click(p.0, p.1).await;
      for _ in 0..30 {
        if !alive(run) {
          return false;
        }
        sleep(200).await;
        if let Some(st2) = self.read().await {
          if let Some(m2) = self.me(&st2) {
            if (m2.x, m2.y) == t {
              self.log("ok", &format!("En la baldosa {} ({},{}).", if self.role == "emisor" { "blanca" } else { "roja" }, t.0, t.1));
              return true;
            }
          }
        }
      }
    }
    false
  }

  /// Deja la cuenta conectada, dentro del área y en su baldosa. Gestiona login, CAPTCHA, mantenimiento y caídas.
  async fn ensure_ready(&self, run: u64) -> bool {
    let mut nav_fails = 0u32;
    while alive(run) {
      if self.win().is_none() {
        // Si alguien la cierra (por ejemplo la del CAPTCHA), se vuelve a abrir.
        let vis = self.visible.load(Ordering::Relaxed);
        let _ = self.open(vis);
        self.in_zone.store(false, Ordering::Relaxed);
        sleep(3000).await;
        continue;
      }
      let Some(st) = self.read().await else {
        self.set_state("SIN JUEGO");
        if self.state_age() > Duration::from_secs(45) {
          self.reload("no responde").await;
          let b = self.backoff_ms.load(Ordering::Relaxed);
          sleep(b).await;
          self.backoff_ms.store((b * 2).min(180000), Ordering::Relaxed);
        }
        sleep(1000).await;
        continue;
      };
      if st.captcha {
        self.set_state("CAPTCHA");
        if !self.visible.load(Ordering::Relaxed) {
          self.log("warn", "Ha salido un CAPTCHA: te traigo esa ventana para que lo resuelvas e inicies sesión. Luego vuelve sola a segundo plano.");
          self.ghost(false);
        }
        sleep(2000).await;
        continue;
      }
      if self.visible.load(Ordering::Relaxed) && st.game && !st.login {
        self.log("ok", "Dentro del juego: escondo la ventana y sigo en segundo plano.");
        self.ghost(true);
      }
      if st.login {
        self.set_state("INICIANDO SESIÓN");
        self.in_zone.store(false, Ordering::Relaxed);
        let wait = if self.login_tries.load(Ordering::Relaxed) >= 5 { 60 } else { 20 };
        let last = *self.last_login.lock().unwrap();
        if last.map(|t| t.elapsed() > Duration::from_secs(wait)).unwrap_or(true) {
          self.login().await;
        }
        sleep(1500).await;
        continue;
      }
      if !st.game {
        self.set_state("CARGANDO");
        if self.state_age() > Duration::from_secs(90) {
          self.reload("lleva mucho cargando").await;
        }
        sleep(1000).await;
        continue;
      }
      self.login_tries.store(0, Ordering::Relaxed);
      self.backoff_ms.store(30000, Ordering::Relaxed);

      if self.in_zone.load(Ordering::Relaxed) && st.in_room && self.me(&st).is_some() {
        let tiles_ok = ensure_tiles(self, run).await;
        if !tiles_ok && self.role == "receptor" {
          self.set_state("ESPERANDO");
          sleep(2000).await;
          continue;
        }
        if tiles_ok {
          let m = self.read().await.and_then(|s| self.me(&s));
          if m.map(|m| (m.x, m.y) == self.tile()).unwrap_or(false) {
            self.wake().await;
            self.set_state("LISTO");
            return true;
          }
          self.set_state("CAMINANDO");
          if self.walk_to_tile(run).await {
            self.wake().await;
            self.set_state("LISTO");
            return true;
          }
          self.log("warn", "No consigo llegar a la baldosa; vuelvo a entrar en el área.");
        }
        self.in_zone.store(false, Ordering::Relaxed);
      }

      self.set_state("NAVEGANDO");
      let r = self.nav_step(&st).await;
      if r == "zone" {
        sleep(1500).await;
        let end = Instant::now() + Duration::from_secs(20);
        let mut loaded = false;
        while Instant::now() < end && alive(run) {
          if let Some(s2) = self.read().await {
            if s2.in_room && self.me(&s2).is_some() {
              loaded = true;
              break;
            }
          }
          if self.zone_pass_box().await.is_some() {
            break;
          }
          sleep(500).await;
        }
        if loaded {
          self.in_zone.store(true, Ordering::Relaxed);
          nav_fails = 0;
          let c = cfg();
          self.log("ok", &format!("Dentro de {} → {}.", store::s(c.get("isla")), store::s(c.get("zona"))));
          sleep(1200).await;
          continue;
        }
      }
      if r == "nopass" {
        sleep(30000).await;
        continue;
      }
      nav_fails += 1;
      if nav_fails > 25 {
        nav_fails = 0;
        self.reload("me he perdido navegando").await;
      }
      sleep(1600).await;
    }
    false
  }
}

fn is_red(p: [u8; 3]) -> bool {
  p[0] >= 170 && p[1] <= 90 && p[2] <= 90 && (p[0] as u32) > 2 * (p[1].max(p[2]).max(1) as u32)
}
fn is_white(p: [u8; 3]) -> bool {
  let (mx, mn) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
  p[0] >= 215 && p[1] >= 215 && p[2] >= 215 && mx - mn <= 25
}

/// Captura PNG de la página, en RGB.
struct Img {
  w: u32,
  h: u32,
  bpp: usize,
  data: Vec<u8>,
}
impl Img {
  fn decode(bytes: &[u8]) -> Option<Img> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let bpp = match info.color_type {
      png::ColorType::Rgba => 4,
      png::ColorType::Rgb => 3,
      _ => return None,
    };
    buf.truncate(info.buffer_size());
    Some(Img { w: info.width, h: info.height, bpp, data: buf })
  }
  fn px(&self, x: f64, y: f64) -> Option<[u8; 3]> {
    let (x, y) = (x.round(), y.round());
    if x < 0.0 || y < 0.0 || x >= self.w as f64 || y >= self.h as f64 {
      return None;
    }
    let i = (y as usize * self.w as usize + x as usize) * self.bpp;
    Some([*self.data.get(i)?, *self.data.get(i + 1)?, *self.data.get(i + 2)?])
  }
}

/// Las baldosas se buscan con el emisor una vez por entrada en el área (y se recuerdan por área,
/// así una reconexión con las pantallas apagadas no necesita volver a buscarlas).
async fn ensure_tiles(bot: &Bot, run: u64) -> bool {
  let m = mgr();
  let c = cfg();
  if c["baldosasAuto"] == false || m.tiles_found.load(Ordering::Relaxed) {
    return true;
  }
  let key = format!("{}|{}", store::s(c.get("isla")).to_lowercase(), store::s(c.get("zona")).to_lowercase());
  if bot.role != "emisor" {
    let end = Instant::now() + Duration::from_secs(60);
    while !m.tiles_found.load(Ordering::Relaxed) && Instant::now() < end && alive(run) {
      sleep(300).await;
    }
    return m.tiles_found.load(Ordering::Relaxed);
  }
  let bots = m.bots.lock().unwrap().clone();
  let Some((e, r)) = bots else { return false };
  for _ in 0..3 {
    if !alive(run) {
      return false;
    }
    if let Some((red, white)) = bot.detect_tiles().await {
      *e.tile.lock().unwrap() = white;
      *r.tile.lock().unwrap() = red;
      m.tiles_found.store(true, Ordering::Relaxed);
      remember_tiles(&key, red, white);
      log("ok", &format!("Baldosas encontradas: roja ({},{}) para {} · blanca ({},{}) para {}.", red.0, red.1, r.profile_name, white.0, white.1, e.profile_name), "");
      push_status();
      return true;
    }
    sleep(1500).await;
  }
  // Sin imagen (por ejemplo con las pantallas apagadas): las de la última vez en esta misma área.
  if let Some((red, white)) = c["baldosasCache"].get(&key).and_then(|v| {
    let t = |k: &str| Some((v.get(k)?.get("x")?.as_i64()?, v.get(k)?.get("y")?.as_i64()?));
    Some((t("roja")?, t("blanca")?))
  }) {
    *e.tile.lock().unwrap() = white;
    *r.tile.lock().unwrap() = red;
    m.tiles_found.store(true, Ordering::Relaxed);
    log("info", &format!("Uso las baldosas de la última vez en «{}»: roja ({},{}) · blanca ({},{}).", store::s(c.get("zona")), red.0, red.1, white.0, white.1), "");
    return true;
  }
  log("fail", &format!("No encuentro la baldosa roja con la blanca al lado en «{}». Revisa que estén en el área y sin nadie encima, o pon sus posiciones a mano.", store::s(c.get("zona"))), "");
  sleep(15000).await;
  false
}

fn remember_tiles(key: &str, red: (i64, i64), white: (i64, i64)) {
  let mut c = cfg();
  if !c["baldosasCache"].is_object() {
    c["baldosasCache"] = json!({});
  }
  c["baldosasCache"][key] = json!({ "roja": { "x": red.0, "y": red.1 }, "blanca": { "x": white.0, "y": white.1 } });
  *mgr().cfg.lock().unwrap() = c.clone();
  write_config(&c, None);
}

// ------------------------------------------------------------------ que Windows no se suspenda
#[cfg(windows)]
fn keep_awake(flag: Arc<AtomicBool>) {
  std::thread::spawn(move || {
    use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};
    unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
    while flag.load(Ordering::Relaxed) {
      std::thread::sleep(Duration::from_secs(2));
    }
    unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
  });
}
#[cfg(not(windows))]
fn keep_awake(_flag: Arc<AtomicBool>) {}

// ------------------------------------------------------------------ empezar / parar
pub fn start(cfg_in: &Value, zona_pass: Option<&str>) -> Value {
  if running() {
    return json!({ "ok": false, "message": "Ya está en marcha." });
  }
  let mut merged = merge(&read_config(), cfg_in);
  // Al empezar, cada dato vuelve a su espera (Beso 3100, Flor 4900, Cóctel 8800, o la que hayas escrito tú).
  let base = normalize(&merged)["esperasBase"].clone();
  merged["esperas"] = base;
  let c = write_config(&merged, zona_pass.filter(|p| !p.is_empty()));
  let profiles = store::read_profiles();
  let find = |k: &str| profiles.iter().find(|p| store::s(p.get("id")) == store::s(c.get(k))).cloned();
  let (Some(pe), Some(pr)) = (find("emisorId"), find("receptorId")) else {
    return json!({ "ok": false, "message": "Elige la cuenta que envía y la que recibe." });
  };
  let (ie, ir) = (store::s(pe.get("id")), store::s(pr.get("id")));
  let (ne, nr) = (store::s(pe.get("name")), store::s(pr.get("name")));
  if ie == ir {
    return json!({ "ok": false, "message": "Tienen que ser dos cuentas distintas." });
  }
  if store::s(c.get("isla")).is_empty() || store::s(c.get("zona")).is_empty() {
    return json!({ "ok": false, "message": "Escribe el nombre de la isla y del área." });
  }
  let Some((ue, pe_pass)) = creds::get(&ie) else {
    return json!({ "ok": false, "message": format!("{ne} no tiene el auto-login guardado. Ábrela una vez desde Perfiles e inicia sesión.") });
  };
  let Some((ur, pr_pass)) = creds::get(&ir) else {
    return json!({ "ok": false, "message": format!("{nr} no tiene el auto-login guardado. Ábrela una vez desde Perfiles e inicia sesión.") });
  };
  for (id, name) in [(&ie, &ne), (&ir, &nr)] {
    if core::get_game(id).is_some() {
      return json!({ "ok": false, "message": format!("Cierra el juego de {name} antes de empezar (una cuenta no puede estar abierta dos veces).") });
    }
  }
  let tile = |k: &str| (c[k]["x"].as_i64().unwrap_or(0), c[k]["y"].as_i64().unwrap_or(0));
  let e = Arc::new(Bot::new("emisor", &pe, ue, pe_pass, tile("baldosaE")));
  let r = Arc::new(Bot::new("receptor", &pr, ur, pr_pass, tile("baldosaR")));

  let m = mgr();
  let run = m.next_run.fetch_add(1, Ordering::Relaxed);
  *m.cfg.lock().unwrap() = c.clone();
  *m.zona_pass.lock().unwrap() = read_zona_pass();
  m.count.store(0, Ordering::Relaxed);
  m.cancels.store(0, Ordering::Relaxed);
  *m.started.lock().unwrap() = now_ms();
  m.tiles_found.store(false, Ordering::Relaxed);
  m.paused.store(false, Ordering::Relaxed);
  *m.bots.lock().unwrap() = Some((e.clone(), r.clone()));
  m.run.store(run, Ordering::Relaxed);
  let awake = Arc::new(AtomicBool::new(true));
  keep_awake(awake.clone());
  *m.awake.lock().unwrap() = Some(awake);

  log("info", &format!("En marcha: {ne} envía {} a {nr} en {} → {}.", store::s(c.get("dato")), store::s(c.get("isla")), store::s(c.get("zona"))), "");
  r.log("info", &format!("Conectando con {nr}..."));
  if let Err(err) = r.open(false) {
    r.log("fail", &format!("No se pudo abrir: {err}"));
  }
  e.log("info", &format!("Conectando con {}...", e.profile_name));
  if let Err(err) = e.open(false) {
    e.log("fail", &format!("No se pudo abrir: {err}"));
  }
  push_status();
  tauri::async_runtime::spawn(main_loop(run, e, r));
  json!({ "ok": true })
}

pub fn stop(reason: &str) -> Value {
  let m = mgr();
  if !running() {
    return json!({ "ok": true });
  }
  m.run.store(0, Ordering::Relaxed);
  if let Some(a) = m.awake.lock().unwrap().take() {
    a.store(false, Ordering::Relaxed);
  }
  if let Some((e, r)) = m.bots.lock().unwrap().clone() {
    for b in [e, r] {
      if let Some(w) = b.win() {
        let _ = w.destroy();
      }
    }
  }
  let count = m.count.load(Ordering::Relaxed);
  log("info", &format!("Parado{}. {count} datos subidos.", if reason.is_empty() { String::new() } else { format!(" ({reason})") }), "");
  push_status();
  json!({ "ok": true })
}

fn merge(base: &Value, patch: &Value) -> Value {
  let mut out = store::obj(base);
  if let Some(p) = patch.as_object() {
    for (k, v) in p {
      out.insert(k.clone(), v.clone());
    }
  }
  Value::Object(out)
}

/// Guardar desde la pantalla. En marcha solo cambia lo que se puede cambiar en directo (dato y ritmo).
pub fn save(cfg_in: &Value, zona_pass: Option<&str>) -> Value {
  let saved = write_config(&merge(&read_config(), cfg_in), zona_pass);
  if running() {
    let cur = cfg();
    let mut live = saved.clone();
    for k in ["emisorId", "receptorId", "isla", "zona", "baldosasAuto", "baldosaE", "baldosaR"] {
      live[k] = cur[k].clone();
    }
    *mgr().cfg.lock().unwrap() = normalize(&live);
    push_status();
    return cfg();
  }
  *mgr().cfg.lock().unwrap() = saved.clone();
  saved
}

pub fn get_data() -> Value {
  let c = if running() { cfg() } else { read_config() };
  let profiles: Vec<Value> = store::read_profiles()
    .iter()
    .map(|p| {
      let id = store::s(p.get("id"));
      json!({ "id": id, "name": store::s(p.get("name")), "hasAuth": creds::has(&id), "gameOpen": core::get_game(&id).is_some() })
    })
    .collect();
  json!({
    "cfg": c, "hasZonaPass": has_zona_pass(), "status": status(), "log": log_lines(),
    "profiles": profiles, "gifts": GIFTS.iter().map(|g| g.0).collect::<Vec<_>>(), "minEspera": MIN_ESPERA
  })
}

// ------------------------------------------------------------------ el bucle
async fn handle_fail(run: u64, e: &Bot, r: &Bot, fails: &AtomicU64, why: &str) {
  let m = mgr();
  let n = fails.fetch_add(1, Ordering::Relaxed) + 1;
  log("warn", &format!("{why} (fallo {n} seguido)"), "");
  if n == 4 {
    m.paused.store(true, Ordering::Relaxed);
    log("warn", "Recoloco a los dos en sus baldosas.", "");
    let _ = tokio::join!(r.walk_to_tile(run), e.walk_to_tile(run));
    m.paused.store(false, Ordering::Relaxed);
  } else if n == 7 {
    log("warn", "Vuelvo a entrar en el área con las dos cuentas.", "");
    e.in_zone.store(false, Ordering::Relaxed);
    r.in_zone.store(false, Ordering::Relaxed);
    m.tiles_found.store(false, Ordering::Relaxed);
  } else if n >= 10 {
    m.paused.store(true, Ordering::Relaxed);
    fails.store(0, Ordering::Relaxed);
    m.tiles_found.store(false, Ordering::Relaxed);
    log("warn", "Sigue fallando: recargo el juego en las dos cuentas.", "");
    let _ = tokio::join!(e.reload("demasiados fallos"), r.reload("demasiados fallos"));
    sleep(5000).await;
    m.paused.store(false, Ordering::Relaxed);
  } else {
    sleep(300).await;
  }
}

async fn main_loop(run: u64, e: Arc<Bot>, r: Arc<Bot>) {
  let fails = Arc::new(AtomicU64::new(0));

  // RECEPTOR: acepta el cartel en cuanto sale.
  {
    let r = r.clone();
    tauri::async_runtime::spawn(async move {
      let mut since: Option<Instant> = None;
      let mut last_check = Instant::now();
      while alive(run) {
        let c = cfg();
        if mgr().paused.load(Ordering::Relaxed) || r.state() != "LISTO" {
          since = None;
          sleep(150).await;
          continue;
        }
        let t = r
          .js("const a = __byImg(/action\\/aceptar\\.svg/i); const x = __byImg(/action\\/cancelar\\.svg/i); return a ? { a: __center(a), x: x ? __center(x) : null } : null;")
          .await;
        if let Some(t) = t.filter(|t| t.is_object()) {
          LAST_CARTEL.store(now_ms(), Ordering::Relaxed);
          let atasco = store::num(c.get("atascoR")).unwrap_or(120.0);
          let start = *since.get_or_insert_with(Instant::now);
          let xy = |v: &Value| (store::num(v.get("x")).unwrap_or(0.0), store::num(v.get("y")).unwrap_or(0.0));
          if start.elapsed() > Duration::from_secs_f64(atasco) && t["x"].is_object() {
            r.log("warn", &format!("El cartel lleva {atasco} s sin aceptarse: le doy a la X para que el otro vuelva a enviar."));
            let p = xy(&t["x"]);
            r.click(p.0, p.1).await;
            since = None;
            sleep(500).await;
            continue;
          }
          let p = xy(&t["a"]);
          r.click(p.0, p.1).await;
          // Un solo clic: espera a que el cartel se vaya. Si seguía clicando en el mismo sitio, el clic
          // caía en la sala (o en el Keko del otro) y el juego dejaba de mostrar los siguientes carteles.
          let until = Instant::now() + Duration::from_millis(1500);
          while Instant::now() < until && alive(run) {
            sleep(60).await;
            if !r.has_img(r"/action\/aceptar\.svg/i").await {
              break;
            }
          }
          // El cartel sale encima de su Keko: tras cerrarse, un clic de más abriría su propia ficha.
          sleep(600).await;
          continue;
        } else {
          since = None;
          if last_check.elapsed() > Duration::from_millis(800) {
            last_check = Instant::now();
            if r.own_ficha_open().await {
              r.log("info", "Tenía su ficha abierta (así no le salen los carteles): la cierro.");
              r.close_own_ficha().await;
            }
          }
        }
        sleep(store::num(c.get("clicR")).unwrap_or(70.0) as u64).await;
      }
    });
  }

  // EMISOR: un clic por envío y la espera de cada dato entre envío y envío.
  {
    let (e, r, fails) = (e.clone(), r.clone(), fails.clone());
    tauri::async_runtime::spawn(async move {
      const BAJAR_CADA: u32 = 15; // tras 15 datos seguidos sin cuelgues, la espera baja 100 ms hacia su valor
      const BAJAR_MS: i64 = 100;
      let mut enviado_since: Option<Instant> = None;
      let (mut prev_env, mut cancelled) = (false, false);
      let (mut no_ficha, mut ok_streak) = (0u32, 0u32);
      let mut next_allowed = Instant::now();
      let mut sin_cartel = 0u32;
      while alive(run) {
        let m = mgr();
        if m.paused.load(Ordering::Relaxed) || e.state() != "LISTO" || r.state() != "LISTO" {
          sleep(150).await;
          continue;
        }
        let c = cfg();
        let dato = store::s(c.get("dato"));
        let (_, img, _, _) = gift(&dato);
        let Some(s) = e.js(&format!("const g = __byImg({img}); return {{ g: g ? __center(g) : null, env: !!__byText('Enviado a') }};")).await else {
          sleep(200).await;
          continue;
        };
        let env = s["env"] == true;

        // «Enviado a» desaparece sin haber cancelado = el receptor lo ha aceptado → un dato más.
        if prev_env && !env && !cancelled {
          let n = m.count.fetch_add(1, Ordering::Relaxed) + 1;
          fails.store(0, Ordering::Relaxed);
          let espera = c["esperas"][&dato].as_i64().unwrap_or(MIN_ESPERA);
          next_allowed = Instant::now() + Duration::from_millis(espera as u64);
          // Todo va bien: si la espera subió por algún lag, vuelve poco a poco a su valor.
          let base = c["esperasBase"][&dato].as_i64().unwrap_or(gift(&dato).3);
          if espera > base {
            ok_streak += 1;
            if ok_streak >= BAJAR_CADA {
              ok_streak = 0;
              let mut nc = cfg();
              nc["esperas"][&dato] = json!((espera - BAJAR_MS).max(base));
              *m.cfg.lock().unwrap() = nc.clone();
              write_config(&nc, None);
              log("info", &format!("Va bien: espera del {} bajada a {} ms.", dato.to_lowercase(), nc["esperas"][&dato]), "");
            }
          } else {
            ok_streak = 0;
          }
          sin_cartel = 0;
          log("dato", &format!("Dato #{n} ({dato})"), "");
          push_status();
        }
        if !env {
          cancelled = false;
        }
        prev_env = env;

        if env {
          let start = *enviado_since.get_or_insert_with(Instant::now);
          let atasco = store::num(c.get("atascoE")).unwrap_or(5.0);
          if start.elapsed() > Duration::from_secs_f64(atasco) {
            m.cancels.fetch_add(1, Ordering::Relaxed);
            e.log("warn", &format!("«Enviado a» colgado {atasco} s: Cancelar y vuelvo a enviar."));
            cancelled = true;
            ok_streak = 0;
            e.click_text("Cancelar").await;
            let sent_at = now_ms() - start.elapsed().as_millis() as i64;
            enviado_since = None;
            if LAST_CARTEL.load(Ordering::Relaxed) < sent_at {
              sin_cartel += 1;
              r.log("warn", &format!("No me ha salido el cartel de aceptar ({sin_cartel}.ª vez seguida). Estado: {}.", r.diag().await));
              if let Some(path) = r.snapshot("subir-recibe.png").await {
                r.log("info", &format!("Captura de lo que ve: {path}"));
              }
              if sin_cartel >= 3 {
                sin_cartel = 0;
                r.in_zone.store(false, Ordering::Relaxed);
                r.reload("no le llegan los datos").await;
              }
            } else {
              sin_cartel = 0;
            }
            // Se ha colgado: este dato necesita más espera. Sube 0,3 s (nunca baja de 3100) y se guarda.
            let mut nc = cfg();
            let before = nc["esperas"][&dato].as_i64().unwrap_or(MIN_ESPERA);
            if sin_cartel == 0 && before < 10000 {
              nc["esperas"][&dato] = json!((before + 300).min(10000));
              *m.cfg.lock().unwrap() = nc.clone();
              write_config(&nc, None);
              log("info", &format!("Espera del {} ajustada a {} ms.", dato.to_lowercase(), nc["esperas"][&dato]), "");
            }
            next_allowed = Instant::now() + Duration::from_millis(nc["esperas"][&dato].as_i64().unwrap_or(MIN_ESPERA) as u64);
            push_status();
            sleep(300).await;
            continue;
          }
          sleep(30).await;
          continue;
        }
        enviado_since = None;

        if let Some(g) = s.get("g").filter(|g| g.is_object()) {
          no_ficha = 0;
          if Instant::now() < next_allowed {
            sleep((next_allowed - Instant::now()).as_millis().min(50) as u64).await;
            continue;
          }
          e.click(store::num(g.get("x")).unwrap_or(0.0), store::num(g.get("y")).unwrap_or(0.0)).await;
          let clic = store::num(c.get("clicE")).unwrap_or(70.0) as u64;
          let until = Instant::now() + Duration::from_millis((clic * 4).max(400));
          while Instant::now() < until && alive(run) {
            sleep(25).await;
            if e.has_text("Enviado a").await {
              break;
            }
          }
          sleep(clic).await;
          continue;
        }

        // Ficha cerrada → fichar en la sombra de los pies.
        let Some(st) = e.read().await else {
          sleep(300).await;
          continue;
        };
        let target = Bot::find(&st, &r.user).or_else(|| Bot::find(&st, &r.profile_name));
        let Some(target) = target else {
          handle_fail(run, &e, &r, &fails, &format!("No veo a {} en la sala de {}", r.profile_name, e.profile_name)).await;
          e.in_zone.store(false, Ordering::Relaxed);
          continue;
        };
        if let Some(p) = Bot::game_to_win(&st, (target.sx, target.sy)) {
          e.click(p.0, p.1).await;
        }
        let mut ok = false;
        for _ in 0..25 {
          sleep(80).await;
          if e.has_img(img).await {
            ok = true;
            break;
          }
        }
        if !ok {
          no_ficha += 1;
          if no_ficha >= 2 {
            no_ficha = 0;
            handle_fail(run, &e, &r, &fails, &format!("No se abre la ficha de {}", r.profile_name)).await;
          }
        }
      }
    });
  }

  // Vigilante: mantiene las dos cuentas conectadas y en su sitio.
  while alive(run) {
    let _ = tokio::join!(r.ensure_ready(run), e.ensure_ready(run));
    push_status();
    sleep(2000).await;
  }
}
