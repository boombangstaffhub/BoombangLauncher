//! Archivos de datos del launcher en %APPDATA%\BoomBangLauncher: los mismos que usaba la versión de Electron
//! (profiles.json, settings.json, client-settings.json, client-hub.json…), así que al actualizar no se pierde nada.
use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

pub fn data_root() -> PathBuf {
  let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
  base.join(if cfg!(feature = "pruebas") { "BoomBangLauncherPruebas" } else { "BoomBangLauncher" })
}

pub fn ensure_root() {
  let _ = fs::create_dir_all(data_root());
}

pub fn read_json(file: &Path, fallback: Value) -> Value {
  match fs::read_to_string(file) {
    Ok(text) => serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or(fallback),
    Err(_) => fallback,
  }
}

/// Escribe en un archivo temporal y lo cambia de nombre: si el PC se apaga a mitad, el archivo anterior sigue entero.
pub fn write_json(file: &Path, value: &Value) -> Result<(), String> {
  ensure_root();
  if let Some(dir) = file.parent() {
    let _ = fs::create_dir_all(dir);
  }
  let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
  let tmp = file.with_extension("json.tmp");
  fs::write(&tmp, text).map_err(|e| e.to_string())?;
  fs::rename(&tmp, file).map_err(|e| e.to_string())
}

pub fn file(name: &str) -> PathBuf {
  data_root().join(name)
}

/// { ...a, ...b } de JavaScript.
pub fn merge(a: &Value, b: &Value) -> Value {
  let mut out = a.as_object().cloned().unwrap_or_default();
  if let Some(bm) = b.as_object() {
    for (k, v) in bm {
      out.insert(k.clone(), v.clone());
    }
  }
  Value::Object(out)
}

pub fn obj(v: &Value) -> Map<String, Value> {
  v.as_object().cloned().unwrap_or_default()
}

// ------------------------------------------------------------------ ajustes del launcher
pub fn default_settings() -> Value {
  json!({
    "autoLogin": true,
    "autoclickEnabled": false,
    "autoUpdateCheck": true,
    "fpsLimit": 60,
    "fpsBackground": 30,
    "forceAnimations": false,
    "discordBounds": null,
    "autoclickInterval": 1,
    "autoclickKeys": null,
    "dropAlert": null,
    "hideLauncherOnGameLaunch": false,
    "rememberWindowSize": true,
    "checkServerOnStart": true,
    "startWithWindows": false,
    "minimizeToTray": false
  })
}

pub fn read_settings() -> Value {
  merge(&default_settings(), &read_json(&file("settings.json"), json!({})))
}

pub fn write_settings(v: &Value) -> Result<(), String> {
  write_json(&file("settings.json"), &merge(&default_settings(), v))
}

// ------------------------------------------------------------------ perfiles
pub fn read_profiles() -> Vec<Value> {
  read_json(&file("profiles.json"), json!([])).as_array().cloned().unwrap_or_default()
}

pub fn write_profiles(list: &[Value]) -> Result<(), String> {
  write_json(&file("profiles.json"), &Value::Array(list.to_vec()))
}

pub fn profile_name(id: &str) -> Option<String> {
  read_profiles()
    .into_iter()
    .find(|p| p.get("id").and_then(|v| v.as_str()) == Some(id))
    .and_then(|p| p.get("name").and_then(|v| v.as_str()).map(String::from))
}

// ------------------------------------------------------------------ ajustes de cada cuenta en el juego
pub fn default_client_settings() -> Value {
  json!({
    "qualityLock": true,
    "fitMode": "fill",
    "zoom": 100,
    "showPerformance": false,
    "showStatusBar": true,
    "cleanMode": false,
    "alwaysOnTop": false,
    "muted": false,
    "performanceMode": false,
    "smartBar": true,
    "smartBarX": 12,
    "smartBarY": 10,
    "smartBarCompact": false,
    "pingHost": crate::net::DEFAULT_PING_HOST,
    "upperColors": null,
    "hotkeys": null,
    "smartBarItems": null,
    "smartBarShowPing": true,
    "smartBarShowGear": true,
    "discordBubble": false,
    "discordBubbleX": null,
    "discordBubbleY": null,
    "discordHeads": []
  })
}

pub fn get_client_settings(profile_id: &str) -> Value {
  let path = file("client-settings.json");
  let mut all = obj(&read_json(&path, json!({})));
  let mut raw = all.get(profile_id).map(obj).unwrap_or_default();
  let mut dirty = false;
  if raw.get("_v165FitRepair") != Some(&Value::Bool(true)) {
    raw.insert("fitMode".into(), json!("fill"));
    raw.insert("_v165FitRepair".into(), json!(true));
    dirty = true;
  }
  for legacy in ["visualNav", "visualChat", "visualTheme", "visualHud", "customCursor"] {
    if raw.remove(legacy).is_some() {
      dirty = true;
    }
  }
  let merged = merge(&default_client_settings(), &Value::Object(raw));
  if dirty {
    all.insert(profile_id.to_string(), merged.clone());
    let _ = write_json(&path, &Value::Object(all));
  }
  merged
}

pub fn write_client_settings(profile_id: &str, updates: &Value) -> Value {
  let path = file("client-settings.json");
  let current = get_client_settings(profile_id);
  let next = merge(&current, updates);
  let mut all = obj(&read_json(&path, json!({})));
  all.insert(profile_id.to_string(), next.clone());
  let _ = write_json(&path, &Value::Object(all));
  next
}

// ------------------------------------------------------------------ BB Hub (atajos, estadísticas, historial)
fn default_hub() -> Value {
  json!({
    "theme": "crystal",
    "openMode": "window",
    "shortcuts": { "gg": "gg", "srt": "srt {user}" },
    "streamerMode": false,
    "stats": { "totalSeconds": 0, "sessions": 0, "lastPlayedDate": null, "currentStreak": 0 },
    "history": []
  })
}

pub fn get_hub_data(profile_id: &str) -> Value {
  let all = read_json(&file("client-hub.json"), json!({}));
  let raw = all.get(profile_id).cloned().unwrap_or(json!({}));
  let d = default_hub();
  let mut shortcuts = merge(&d["shortcuts"], raw.get("shortcuts").unwrap_or(&json!({})));
  if let Some(m) = shortcuts.as_object_mut() {
    m.remove("brb");
    m.remove("afk");
  }
  let open_mode = match raw.get("openMode").and_then(|v| v.as_str()) {
    Some(m @ ("overlay" | "window" | "window-top")) => m.to_string(),
    _ => "window".to_string(),
  };
  let history: Vec<Value> = raw.get("history").and_then(|v| v.as_array()).map(|a| a.iter().take(100).cloned().collect()).unwrap_or_default();
  let mut out = obj(&d);
  out.insert("openMode".into(), json!(open_mode));
  out.insert("theme".into(), json!("crystal"));
  out.insert("streamerMode".into(), json!(raw.get("streamerMode").map(truthy).unwrap_or(false)));
  out.insert("shortcuts".into(), shortcuts);
  out.insert("stats".into(), merge(&d["stats"], raw.get("stats").unwrap_or(&json!({}))));
  out.insert("history".into(), Value::Array(history));
  Value::Object(out)
}

pub fn write_hub_data(profile_id: &str, updates: &Value) -> Value {
  let path = file("client-hub.json");
  let mut all = obj(&read_json(&path, json!({})));
  let current = get_hub_data(profile_id);
  let mut next = obj(&current);
  if let Some(m) = updates.get("openMode").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
    next.insert("openMode".into(), json!(m));
  }
  if let Some(b) = updates.get("streamerMode").and_then(|v| v.as_bool()) {
    next.insert("streamerMode".into(), json!(b));
  }
  next.insert("shortcuts".into(), merge(&current["shortcuts"], updates.get("shortcuts").unwrap_or(&json!({}))));
  next.insert("stats".into(), merge(&current["stats"], updates.get("stats").unwrap_or(&json!({}))));
  if let Some(h) = updates.get("history").and_then(|v| v.as_array()) {
    next.insert("history".into(), Value::Array(h.iter().take(100).cloned().collect()));
  }
  let next = Value::Object(next);
  all.insert(profile_id.to_string(), next.clone());
  let _ = write_json(&path, &Value::Object(all));
  next
}

/// "Verdadero" como en JavaScript.
pub fn truthy(v: &Value) -> bool {
  match v {
    Value::Null => false,
    Value::Bool(b) => *b,
    Value::Number(n) => n.as_f64().map(|f| f != 0.0 && !f.is_nan()).unwrap_or(false),
    Value::String(s) => !s.is_empty(),
    _ => true,
  }
}

/// String(x || '') de JavaScript.
pub fn s(v: Option<&Value>) -> String {
  match v {
    Some(Value::String(x)) => x.clone(),
    Some(Value::Number(n)) => n.to_string(),
    Some(Value::Bool(true)) => "true".into(),
    _ => String::new(),
  }
}

pub fn num(v: Option<&Value>) -> Option<f64> {
  match v {
    Some(Value::Number(n)) => n.as_f64(),
    Some(Value::String(x)) => x.trim().parse().ok(),
    Some(Value::Bool(b)) => Some(if *b { 1.0 } else { 0.0 }),
    _ => None,
  }
}

pub fn now_ms() -> i64 {
  std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

pub fn iso_now() -> String {
  chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}
