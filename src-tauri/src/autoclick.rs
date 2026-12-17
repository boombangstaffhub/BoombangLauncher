//! Autoclick CEROSIETE, ahora dentro del propio launcher (antes era un PowerShell aparte que compilaba C# cada vez).
//!   F3 guarda la posición del ratón · F1 empieza · F2 para (teclas configurables en el BB Hub)
//! Mismo ritmo que el original: 6 clics por golpe (8 en «máximo», intervalo 1 ms) con el temporizador de Windows
//! (como mínimo ~15 ms entre golpes, igual que el programa original).
//! Si el punto está dentro de una ventana del juego, los clics van directos al juego y tu ratón no se mueve.
use crate::{core, store, wv};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

pub const DEFAULT_KEYS: [(&str, &str); 3] = [("set", "F3"), ("start", "F1"), ("stop", "F2")];

pub fn key_codes() -> Vec<(String, i32)> {
  let mut m: Vec<(String, i32)> = vec![];
  for i in 1..=12 {
    m.push((format!("F{i}"), 0x6F + i));
  }
  for c in b'A'..=b'Z' {
    m.push(((c as char).to_string(), c as i32));
  }
  for d in 0..=9 {
    m.push((d.to_string(), 0x30 + d));
  }
  for (k, v) in [
    ("Insert", 0x2D), ("Delete", 0x2E), ("Home", 0x24), ("End", 0x23), ("PageUp", 0x21), ("PageDown", 0x22),
    ("ArrowLeft", 0x25), ("ArrowUp", 0x26), ("ArrowRight", 0x27), ("ArrowDown", 0x28), ("Pause", 0x13), ("ScrollLock", 0x91),
    ("Mouse3", 0x04), ("Mouse4", 0x05), ("Mouse5", 0x06),
  ] {
    m.push((k.to_string(), v));
  }
  m
}

fn code_of(name: &str) -> Option<i32> {
  key_codes().into_iter().find(|(k, _)| k == name).map(|(_, v)| v)
}

/// Teclas de cada acción (nunca dos acciones en la misma tecla).
pub fn keys(st: &Value) -> Value {
  let k = st.get("autoclickKeys").filter(|v| v.is_object()).cloned().unwrap_or(json!({}));
  let mut out = serde_json::Map::new();
  for (role, def) in DEFAULT_KEYS {
    let v = store::s(k.get(role));
    out.insert(role.into(), json!(if code_of(&v).is_some() { v } else { def.to_string() }));
  }
  let vals: std::collections::HashSet<String> = out.values().map(|v| store::s(Some(v))).collect();
  if vals.len() == 3 {
    Value::Object(out)
  } else {
    json!({ "set": "F3", "start": "F1", "stop": "F2" })
  }
}

pub fn interval_of(st: &Value) -> i64 {
  // Igual que en la 1.x: Math.round(Number(v) || 1) entre 1 y 1000.
  let v = store::num(st.get("autoclickInterval")).unwrap_or(1.0);
  let v = if !v.is_finite() || v == 0.0 { 1.0 } else { v };
  (v.round() as i64).clamp(1, 1000)
}

pub fn clicks_for(interval: i64) -> u32 {
  if interval <= 1 { 8 } else { 6 }
}

pub fn state() -> Value {
  let st = store::read_settings();
  json!({
    "enabled": st.get("autoclickEnabled") != Some(&Value::Bool(false)),
    "interval": interval_of(&st),
    "keys": keys(&st),
    "defaults": { "set": "F3", "start": "F1", "stop": "F2" },
    "keyNames": key_codes().into_iter().map(|(k, _)| k).collect::<Vec<_>>()
  })
}

struct Running {
  conf: String,
  stop: Arc<AtomicBool>,
}

fn running() -> &'static Mutex<Option<Running>> {
  static R: OnceLock<Mutex<Option<Running>>> = OnceLock::new();
  R.get_or_init(|| Mutex::new(None))
}

static PAUSED_UNTIL: AtomicI64 = AtomicI64::new(0);

pub fn pause(on: bool) {
  PAUSED_UNTIL.store(if on { store::now_ms() + 30_000 } else { 0 }, Ordering::Relaxed);
  sync();
  if on {
    std::thread::spawn(|| {
      std::thread::sleep(Duration::from_millis(30_500));
      if PAUSED_UNTIL.load(Ordering::Relaxed) != 0 && store::now_ms() >= PAUSED_UNTIL.load(Ordering::Relaxed) {
        PAUSED_UNTIL.store(0, Ordering::Relaxed);
        sync();
      }
    });
  }
}

pub fn end_pause() {
  PAUSED_UNTIL.store(0, Ordering::Relaxed);
}

pub fn stop() {
  if let Some(r) = running().lock().unwrap().take() {
    r.stop.store(true, Ordering::Relaxed);
  }
}

/// Arranca, para o reinicia el autoclick según los ajustes.
pub fn sync() {
  let st = store::read_settings();
  let interval = interval_of(&st);
  let clicks = clicks_for(interval);
  let k = keys(&st);
  let paused = store::now_ms() < PAUSED_UNTIL.load(Ordering::Relaxed);
  let enabled = st.get("autoclickEnabled") != Some(&Value::Bool(false));
  let conf = if !enabled || paused {
    String::new()
  } else {
    format!("{interval}|{clicks}|{}|{}|{}", store::s(k.get("start")), store::s(k.get("stop")), store::s(k.get("set")))
  };
  let mut guard = running().lock().unwrap();
  if let Some(r) = guard.as_ref() {
    if r.conf == conf {
      return;
    }
  } else if conf.is_empty() {
    return;
  }
  if let Some(r) = guard.take() {
    r.stop.store(true, Ordering::Relaxed);
  }
  if conf.is_empty() {
    return;
  }
  let stop_flag = Arc::new(AtomicBool::new(false));
  let flag = stop_flag.clone();
  let vk_start = code_of(&store::s(k.get("start"))).unwrap_or(0x70);
  let vk_stop = code_of(&store::s(k.get("stop"))).unwrap_or(0x71);
  let vk_set = code_of(&store::s(k.get("set"))).unwrap_or(0x72);
  std::thread::spawn(move || run(flag, interval as u64, clicks, vk_start, vk_stop, vk_set));
  *guard = Some(Running { conf, stop: stop_flag });
}

#[cfg(windows)]
fn run(stop: Arc<AtomicBool>, interval: u64, clicks: u32, vk_start: i32, vk_stop: i32, vk_set: i32) {
  use windows::Win32::Foundation::POINT;
  use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
  use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
  let pressed = |vk: i32| unsafe { GetAsyncKeyState(vk) } != 0;
  // Ritmo del temporizador de Windows Forms del original: ~15,6 ms como mínimo.
  let period = Duration::from_millis(interval.max(16));
  let mut active = false;
  let mut target: Option<POINT> = None;
  let mut last_click = std::time::Instant::now();
  let busy = Arc::new(AtomicBool::new(false));
  while !stop.load(Ordering::Relaxed) {
    if pressed(vk_set) {
      let mut p = POINT::default();
      if unsafe { GetCursorPos(&mut p) }.is_ok() {
        target = Some(p);
      }
    }
    if pressed(vk_start) && !active {
      active = true;
      last_click = std::time::Instant::now() - period;
    }
    if pressed(vk_stop) && active {
      active = false;
    }
    if active && last_click.elapsed() >= period {
      last_click = std::time::Instant::now();
      if let Some(t) = target {
        click_at(t.x, t.y, clicks, &busy);
      }
    }
    std::thread::sleep(Duration::from_millis(4));
  }
}

#[cfg(windows)]
fn click_at(x: i32, y: i32, clicks: u32, busy: &Arc<AtomicBool>) {
  // ¿El punto cae en una ventana del juego? Entonces los clics van dentro del juego.
  if let Some((w, cx, cy)) = game_at(x, y) {
    if busy.swap(true, Ordering::Relaxed) {
      return; // el golpe anterior aún se está entregando: este se salta (no se acumulan)
    }
    let busy = busy.clone();
    tauri::async_runtime::spawn(async move {
      let _ = wv::click(&w, cx, cy, clicks).await;
      // Deja el «hover» del juego donde está tu ratón de verdad.
      if let Some((cur_w, mx, my)) = cursor_in(&w) {
        wv::mouse_move(&cur_w, mx, my).await;
      }
      busy.store(false, Ordering::Relaxed);
    });
    return;
  }
  send_input_burst(x, y, clicks);
}

#[cfg(windows)]
fn game_at(x: i32, y: i32) -> Option<(tauri::WebviewWindow, f64, f64)> {
  use windows::Win32::Foundation::POINT;
  use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, WindowFromPoint, GA_ROOT};
  let root = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
  let mut best = None;
  for (_id, w) in core::games() {
    if w.is_minimized().unwrap_or(false) || !w.is_visible().unwrap_or(false) {
      continue;
    }
    let (Ok(pos), Ok(size), Ok(scale)) = (w.inner_position(), w.inner_size(), w.scale_factor()) else { continue };
    if x < pos.x || y < pos.y || x >= pos.x + size.width as i32 || y >= pos.y + size.height as i32 {
      continue;
    }
    let mine = w.hwnd().map(|h| h.0 == root.0).unwrap_or(false);
    let pt = (w.clone(), (x - pos.x) as f64 / scale, (y - pos.y) as f64 / scale);
    if mine || w.is_focused().unwrap_or(false) || best.is_none() {
      best = Some(pt);
      if mine {
        break;
      }
    }
  }
  best
}

#[cfg(windows)]
fn cursor_in(w: &tauri::WebviewWindow) -> Option<(tauri::WebviewWindow, f64, f64)> {
  use windows::Win32::Foundation::POINT;
  use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
  let mut p = POINT::default();
  unsafe { GetCursorPos(&mut p) }.ok()?;
  let (pos, size, scale) = (w.inner_position().ok()?, w.inner_size().ok()?, w.scale_factor().ok()?);
  if p.x < pos.x || p.y < pos.y || p.x >= pos.x + size.width as i32 || p.y >= pos.y + size.height as i32 {
    return None;
  }
  Some((w.clone(), (p.x - pos.x) as f64 / scale, (p.y - pos.y) as f64 / scale))
}

/// Fuera del juego: mover, N clics y volver, todo en una sola llamada (tu movimiento no se mezcla en medio).
#[cfg(windows)]
fn send_input_burst(x: i32, y: i32, clicks: u32) {
  use windows::Win32::Foundation::POINT;
  use windows::Win32::UI::Input::KeyboardAndMouse::*;
  use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN};
  unsafe {
    let (vx, vy, vw, vh) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
    let abs = |px: i32, py: i32| -> INPUT {
      let ax = (((px - vx) as i64 * 65535) / (vw - 1).max(1) as i64) as i32;
      let ay = (((py - vy) as i64 * 65535) / (vh - 1).max(1) as i64) as i32;
      INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: ax, dy: ay, mouseData: 0, dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, time: 0, dwExtraInfo: 0 } } }
    };
    let btn = |f: MOUSE_EVENT_FLAGS| INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: f, time: 0, dwExtraInfo: 0 } } };
    let mut back = POINT::default();
    let _ = GetCursorPos(&mut back);
    let mut batch = vec![abs(x, y)];
    for _ in 0..clicks {
      batch.push(btn(MOUSEEVENTF_LEFTDOWN));
      batch.push(btn(MOUSEEVENTF_LEFTUP));
    }
    batch.push(abs(back.x, back.y));
    SendInput(&batch, std::mem::size_of::<INPUT>() as i32);
  }
}

#[cfg(not(windows))]
fn run(_stop: Arc<AtomicBool>, _interval: u64, _clicks: u32, _a: i32, _b: i32, _c: i32) {}

pub fn broadcast_keys() {
  let k = keys(&store::read_settings());
  for (id, _) in core::games() {
    core::send_client_command(&id, json!({ "type": "autoclick-keys", "keys": k }));
  }
}

/// autoclick:save (desde el BB Hub)
pub fn save(patch: &Value) -> Result<Value, String> {
  let st = store::read_settings();
  let mut next = st.clone();
  if let Some(e) = patch.get("enabled") {
    next["autoclickEnabled"] = json!(store::truthy(e));
  }
  if let Some(i) = patch.get("interval") {
    next["autoclickInterval"] = json!(interval_of(&json!({ "autoclickInterval": i })));
  }
  if let Some(k) = patch.get("keys") {
    if k.is_null() {
      next["autoclickKeys"] = Value::Null;
    } else {
      let mut cand = keys(&st);
      for (role, _) in DEFAULT_KEYS {
        if let Some(v) = k.get(role) {
          cand[role] = json!(store::s(Some(v)));
        }
      }
      let vals: Vec<String> = DEFAULT_KEYS.iter().map(|(r, _)| store::s(cand.get(*r))).collect();
      if !vals.iter().all(|v| code_of(v).is_some()) {
        return Err("Tecla no válida para el autoclick.".into());
      }
      if vals.iter().collect::<std::collections::HashSet<_>>().len() != 3 {
        return Err("Cada acción del autoclick necesita una tecla distinta.".into());
      }
      next["autoclickKeys"] = cand;
    }
  }
  end_pause();
  store::write_settings(&next)?;
  sync();
  broadcast_keys();
  Ok(state())
}
