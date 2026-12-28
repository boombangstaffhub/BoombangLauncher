//! Subir datos: dos perfiles del launcher en segundo plano, uno envía y otro acepta.
//!   EMISOR   → baldosa BLANCA, envía Beso / Cóctel / Flor
//!   RECEPTOR → baldosa ROJA, acepta con el tick verde
//! El trabajo lo hace el MISMO motor de la 1.9.4 (Electron, ventanas invisibles de verdad, sigue con las pantallas
//! apagadas): «BBSubirDatos», en la carpeta subir-electron del repositorio. El launcher lo descarga la primera vez
//! (solo se vuelve a descargar si cambia de versión), lo abre al pulsar Empezar y lo cierra al parar.
//! Hablan por 127.0.0.1 (un puerto al azar y una clave de un solo uso), una línea JSON por mensaje.
//! Las contraseñas solo viajan por esa conexión local, nunca se escriben en disco sin cifrar.
use crate::{core, creds, net, store};
use serde_json::{json, Map, Value};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const MIN_ESPERA: i64 = 3100; // por debajo el juego cuelga los envíos
const FILE: &str = "subir-datos.json";
/// Versión del motor (subir-electron/VERSION). Si cambia, el launcher descarga el nuevo.
const MOTOR_VER: &str = include_str!("../../subir-electron/VERSION");
const MOTOR_EXE: &str = "BBSubirDatos.exe";

/// (nombre, -, -, espera por defecto en ms: lo que aguanta sin colgarse)
const GIFTS: [(&str, &str, &str, i64); 3] = [("Beso", "", "", 3100), ("Cóctel", "", "", 8800), ("Flor", "", "", 4900)];

fn now_ms() -> i64 {
  chrono::Utc::now().timestamp_millis()
}
fn motor_ver() -> &'static str {
  MOTOR_VER.trim()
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


// ------------------------------------------------------------------ estado
struct Mgr {
  want: AtomicBool, // la persona lo quiere en marcha (si el motor se cae, se vuelve a abrir)
  gen: AtomicU64,   // cada arranque del motor tiene su número
  busy: AtomicBool, // descargando / abriendo
  status: Mutex<Value>,
  log: Mutex<VecDeque<Value>>,
  conn: Mutex<Option<TcpStream>>,
  child: Mutex<Option<Child>>,
  payload: Mutex<Option<Value>>,
  ids: Mutex<(String, String)>,
  restarts: Mutex<VecDeque<Instant>>,
}

fn mgr() -> &'static Mgr {
  static M: OnceLock<Mgr> = OnceLock::new();
  M.get_or_init(|| Mgr {
    want: AtomicBool::new(false),
    gen: AtomicU64::new(0),
    busy: AtomicBool::new(false),
    status: Mutex::new(Value::Null),
    log: Mutex::new(VecDeque::new()),
    conn: Mutex::new(None),
    child: Mutex::new(None),
    payload: Mutex::new(None),
    ids: Mutex::new((String::new(), String::new())),
    restarts: Mutex::new(VecDeque::new()),
  })
}

pub fn running() -> bool {
  mgr().want.load(Ordering::Relaxed)
}

fn push_log(line: Value) {
  {
    let mut l = mgr().log.lock().unwrap();
    l.push_back(line.clone());
    while l.len() > 300 {
      l.pop_front();
    }
  }
  core::notify_launcher("subir:log", line);
}
fn log(kind: &str, msg: &str) {
  push_log(json!({ "t": now_ms(), "kind": kind, "tag": "", "msg": msg }));
}

pub fn status() -> Value {
  let m = mgr();
  let mut s = m.status.lock().unwrap().clone();
  if !s.is_object() {
    s = json!({ "running": false, "emisor": null, "receptor": null, "count": 0, "cancels": 0, "perMin": 0, "startedAt": 0, "baldosas": null });
  }
  let want = running();
  s["running"] = json!(want);
  if !want {
    s["emisor"] = Value::Null;
    s["receptor"] = Value::Null;
  } else if s["emisor"].is_null() {
    // Aún descargando / abriendo el motor
    let (e, r) = m.ids.lock().unwrap().clone();
    let name = |id: &str| store::read_profiles().iter().find(|p| store::s(p.get("id")) == id).map(|p| store::s(p.get("name"))).unwrap_or_default();
    s["emisor"] = json!({ "name": name(&e), "state": "PREPARANDO" });
    s["receptor"] = json!({ "name": name(&r), "state": "PREPARANDO" });
  }
  if s["cfg"].is_null() {
    s["cfg"] = read_config();
  }
  s
}
fn push_status() {
  core::notify_launcher("subir:status", status());
}

pub fn log_lines() -> Vec<Value> {
  mgr().log.lock().unwrap().iter().cloned().collect()
}

pub fn uses_profile(id: &str) -> bool {
  if !running() {
    return false;
  }
  let (e, r) = mgr().ids.lock().unwrap().clone();
  e == id || r == id
}

fn send(v: &Value) -> bool {
  let mut c = mgr().conn.lock().unwrap();
  if let Some(s) = c.as_mut() {
    let line = format!("{}\n", v);
    if s.write_all(line.as_bytes()).and_then(|_| s.flush()).is_ok() {
      return true;
    }
  }
  false
}

// ------------------------------------------------------------------ el motor (descarga)
fn motor_dir() -> PathBuf {
  store::data_root().join("subir-motor").join(motor_ver())
}
fn motor_exe() -> PathBuf {
  motor_dir().join(MOTOR_EXE)
}

async fn ensure_motor() -> Result<PathBuf, String> {
  let exe = motor_exe();
  if exe.exists() {
    return Ok(exe);
  }
  let url = format!("https://github.com/boombangstaffhub/BoombangLauncher/releases/download/motor-subir-{0}/BBSubirDatos-win-x64.zip", motor_ver());
  log("info", "Descargando el motor de Subir datos (solo la primera vez, unos 100 MB)...");
  let mut res = net::client().get(&url).send().await.map_err(|e| format!("No se pudo descargar el motor: {e}"))?;
  if !res.status().is_success() {
    return Err(format!("No se pudo descargar el motor (error {}).", res.status().as_u16()));
  }
  let total = res.content_length().unwrap_or(0);
  let root = store::data_root().join("subir-motor");
  let _ = std::fs::create_dir_all(&root);
  let zip_path = root.join(format!("motor-{}.zip", motor_ver()));
  let mut file = std::fs::File::create(&zip_path).map_err(|e| e.to_string())?;
  let (mut got, mut last_pct) = (0u64, 0u64);
  while let Some(chunk) = res.chunk().await.map_err(|e| format!("Se cortó la descarga del motor: {e}"))? {
    file.write_all(&chunk).map_err(|e| e.to_string())?;
    got += chunk.len() as u64;
    if total > 0 {
      let pct = got * 100 / total;
      if pct >= last_pct + 20 && pct < 100 {
        last_pct = pct - pct % 20;
        log("info", &format!("Descargando el motor... {last_pct} %"));
      }
    }
  }
  drop(file);
  // Se descomprime aparte y se mueve al final: si algo falla, no queda un motor a medias.
  let tmp = root.join(format!("{}-tmp", motor_ver()));
  let _ = std::fs::remove_dir_all(&tmp);
  let zp = zip_path.clone();
  let tp = tmp.clone();
  tokio::task::spawn_blocking(move || -> Result<(), String> {
    let f = std::fs::File::open(&zp).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| format!("El motor descargado está dañado: {e}"))?;
    z.extract(&tp).map_err(|e| format!("No se pudo descomprimir el motor: {e}"))
  })
  .await
  .map_err(|e| e.to_string())??;
  let _ = std::fs::remove_file(&zip_path);
  let dir = motor_dir();
  let _ = std::fs::remove_dir_all(&dir);
  std::fs::rename(&tmp, &dir).map_err(|e| format!("No se pudo instalar el motor: {e}"))?;
  // Las versiones viejas del motor sobran.
  if let Ok(rd) = std::fs::read_dir(&root) {
    for e in rd.flatten() {
      if e.file_name().to_string_lossy() != motor_ver() && e.path().is_dir() {
        let _ = std::fs::remove_dir_all(e.path());
      }
    }
  }
  if !exe.exists() {
    return Err("El motor descargado no trae BBSubirDatos.exe.".into());
  }
  log("ok", "Motor de Subir datos listo.");
  Ok(exe)
}

// ------------------------------------------------------------------ el motor (abrir y hablar con él)
fn launch(exe: PathBuf) -> Result<(), String> {
  let m = mgr();
  let gen = m.gen.fetch_add(1, Ordering::Relaxed) + 1;
  let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
  let port = listener.local_addr().map_err(|e| e.to_string())?.port();
  let token: String = {
    use rand::Rng;
    let mut r = rand::thread_rng();
    (0..32).map(|_| format!("{:x}", r.gen_range(0..16))).collect()
  };
  let data = store::data_root().join("subir-motor").join("datos");
  let _ = std::fs::create_dir_all(&data);
  let mut cmd = Command::new(&exe);
  cmd.arg(format!("--port={port}")).arg(format!("--token={token}")).arg(format!("--data={}", data.display()));
  cmd.current_dir(exe.parent().unwrap_or(&data));
  #[cfg(windows)]
  {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
  }
  let child = cmd.spawn().map_err(|e| format!("No se pudo abrir el motor: {e}"))?;
  *m.child.lock().unwrap() = Some(child);

  std::thread::spawn(move || {
    let _ = listener.set_nonblocking(true);
    let deadline = Instant::now() + Duration::from_secs(60);
    let stream = loop {
      match listener.accept() {
        Ok((s, _)) => break Some(s),
        Err(_) if Instant::now() < deadline && mgr().gen.load(Ordering::Relaxed) == gen => std::thread::sleep(Duration::from_millis(100)),
        Err(_) => break None,
      }
    };
    let Some(stream) = stream else {
      log("fail", "El motor de Subir datos no ha respondido.");
      motor_ended(gen);
      return;
    };
    let _ = stream.set_nonblocking(false);
    let mut reader = BufReader::new(stream.try_clone().expect("socket"));
    // Primero la clave: así nadie más del PC puede hablar con el launcher por ese puerto.
    let mut first = String::new();
    let ok = reader.read_line(&mut first).is_ok() && serde_json::from_str::<Value>(&first).ok().map(|v| store::s(v.get("hello")) == token).unwrap_or(false);
    if !ok {
      motor_ended(gen);
      return;
    }
    *mgr().conn.lock().unwrap() = Some(stream);
    if let Some(p) = mgr().payload.lock().unwrap().clone() {
      send(&json!({ "cmd": "start", "data": p }));
    }
    let mut line = String::new();
    loop {
      line.clear();
      match reader.read_line(&mut line) {
        Ok(0) | Err(_) => break,
        Ok(_) => {}
      }
      let Ok(v) = serde_json::from_str::<Value>(line.trim()) else { continue };
      let data = v["data"].clone();
      match store::s(v.get("ev")).as_str() {
        "subir:log" => push_log(data),
        "subir:status" => {
          if data.is_object() {
            *mgr().status.lock().unwrap() = data;
          }
          push_status();
        }
        "save" => {
          // La espera de un dato ha cambiado (sube si se cuelga, baja si va bien): se guarda.
          write_config(&data, None);
        }
        "started" => {
          if data["ok"] != true {
            log("fail", &store::s(data.get("message")));
            mgr().want.store(false, Ordering::Relaxed);
          }
          push_status();
        }
        _ => {}
      }
    }
    motor_ended(gen);
  });
  Ok(())
}

/// El motor se ha cerrado. Si se ha parado a propósito, ya está; si no, se vuelve a abrir.
fn motor_ended(gen: u64) {
  let m = mgr();
  if m.gen.load(Ordering::Relaxed) != gen {
    return;
  }
  *m.conn.lock().unwrap() = None;
  if let Some(mut c) = m.child.lock().unwrap().take() {
    let _ = c.kill();
    let _ = c.wait();
  }
  if !running() {
    push_status();
    return;
  }
  let too_many = {
    let mut r = m.restarts.lock().unwrap();
    r.push_back(Instant::now());
    while r.front().map(|t| t.elapsed() > Duration::from_secs(600)).unwrap_or(false) {
      r.pop_front();
    }
    r.len() > 5
  };
  if too_many {
    log("fail", "El motor de Subir datos se ha cerrado demasiadas veces. Páralo y vuelve a empezar.");
    m.want.store(false, Ordering::Relaxed);
    push_status();
    return;
  }
  log("warn", "El motor de Subir datos se ha cerrado: lo vuelvo a abrir...");
  tauri::async_runtime::spawn(async move {
    tokio::time::sleep(Duration::from_secs(5)).await;
    if running() && mgr().gen.load(Ordering::Relaxed) == gen {
      if let Err(e) = launch(motor_exe()) {
        log("fail", &e);
        mgr().want.store(false, Ordering::Relaxed);
        push_status();
      }
    }
  });
}

// ------------------------------------------------------------------ empezar / parar
fn merge(base: &Value, patch: &Value) -> Value {
  let mut out = store::obj(base);
  if let Some(p) = patch.as_object() {
    for (k, v) in p {
      out.insert(k.clone(), v.clone());
    }
  }
  Value::Object(out)
}

pub async fn start(cfg_in: &Value, zona_pass: Option<&str>) -> Value {
  let m = mgr();
  if running() || m.busy.load(Ordering::Relaxed) {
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
  let Some((ue, pwe)) = creds::get(&ie) else {
    return json!({ "ok": false, "message": format!("{ne} no tiene el auto-login guardado. Ábrela una vez desde Perfiles e inicia sesión.") });
  };
  let Some((ur, pwr)) = creds::get(&ir) else {
    return json!({ "ok": false, "message": format!("{nr} no tiene el auto-login guardado. Ábrela una vez desde Perfiles e inicia sesión.") });
  };
  for (id, name) in [(&ie, &ne), (&ir, &nr)] {
    if core::get_game(id).is_some() {
      return json!({ "ok": false, "message": format!("Cierra el juego de {name} antes de empezar (una cuenta no puede estar abierta dos veces).") });
    }
  }
  let payload = json!({
    "cfg": c,
    "emisor": { "profile": { "id": ie, "name": ne }, "creds": { "username": ue, "password": pwe } },
    "receptor": { "profile": { "id": ir, "name": nr }, "creds": { "username": ur, "password": pwr } },
    "zonaPass": read_zona_pass()
  });
  *m.payload.lock().unwrap() = Some(payload);
  *m.ids.lock().unwrap() = (ie, ir);
  *m.status.lock().unwrap() = Value::Null;
  m.restarts.lock().unwrap().clear();
  m.want.store(true, Ordering::Relaxed);
  m.busy.store(true, Ordering::Relaxed);
  push_status();
  let exe = ensure_motor().await;
  m.busy.store(false, Ordering::Relaxed);
  let res = exe.and_then(|exe| if running() { launch(exe) } else { Ok(()) });
  if let Err(e) = res {
    m.want.store(false, Ordering::Relaxed);
    *m.payload.lock().unwrap() = None;
    log("fail", &e);
    push_status();
    return json!({ "ok": false, "message": e });
  }
  json!({ "ok": true })
}

pub fn stop(reason: &str) -> Value {
  let m = mgr();
  if !running() {
    return json!({ "ok": true });
  }
  m.want.store(false, Ordering::Relaxed);
  *m.payload.lock().unwrap() = None;
  let sent = send(&json!({ "cmd": "stop", "reason": reason }));
  let gen = m.gen.load(Ordering::Relaxed);
  if !sent {
    if let Some(mut c) = m.child.lock().unwrap().take() {
      let _ = c.kill();
    }
  } else {
    // Si el motor no se cierra solo en unos segundos, se cierra a la fuerza.
    std::thread::spawn(move || {
      std::thread::sleep(Duration::from_secs(6));
      let m = mgr();
      if m.gen.load(Ordering::Relaxed) == gen && !running() {
        if let Some(mut c) = m.child.lock().unwrap().take() {
          let _ = c.kill();
        }
      }
    });
  }
  push_status();
  json!({ "ok": true })
}

/// Guardar desde la pantalla. En marcha solo cambia lo que se puede cambiar en directo (dato y ritmo).
pub fn save(cfg_in: &Value, zona_pass: Option<&str>) -> Value {
  let saved = write_config(&merge(&read_config(), cfg_in), zona_pass);
  if running() {
    send(&json!({ "cmd": "live", "data": saved }));
  }
  saved
}

pub fn get_data() -> Value {
  let st = status();
  let c = if running() && st["cfg"].is_object() { st["cfg"].clone() } else { read_config() };
  let profiles: Vec<Value> = store::read_profiles()
    .iter()
    .map(|p| {
      let id = store::s(p.get("id"));
      json!({ "id": id, "name": store::s(p.get("name")), "hasAuth": creds::has(&id), "gameOpen": core::get_game(&id).is_some() })
    })
    .collect();
  json!({
    "cfg": c, "hasZonaPass": has_zona_pass(), "status": st, "log": log_lines(),
    "profiles": profiles, "gifts": GIFTS.iter().map(|g| g.0).collect::<Vec<_>>(), "minEspera": MIN_ESPERA
  })
}
