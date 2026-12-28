//! Todas las llamadas de las páginas (launcher, BB Hub y juego) entran por aquí: un solo comando `bb_invoke` con el
//! nombre del canal de la 1.x (los mismos que tenía Electron) y sus argumentos.
//!
//! Seguridad: las páginas del juego son de boombang.tv; solo pueden usar los canales que necesita el cliente
//! (lista CANALES_JUEGO), y las contraseñas guardadas solo se entregan a la ventana de su propia cuenta.
use crate::{autoclick, catalog, core, creds, discord, net, store, subir, updater, wv};
use serde_json::{json, Value};
use tauri::{Manager, WebviewWindow};

enum Caller {
  Launcher,
  Hub(String),
  Game(String),
  Other,
}

fn profile_for_label(label: &str, make: fn(&str) -> String) -> Option<String> {
  store::read_profiles().into_iter().map(|p| store::s(p.get("id"))).find(|id| make(id) == label)
}

fn caller_of(w: &WebviewWindow) -> Caller {
  let label = w.label();
  if label == "launcher" {
    Caller::Launcher
  } else if label.starts_with("game-") {
    profile_for_label(label, core::game_label).map(Caller::Game).unwrap_or(Caller::Other)
  } else if label.starts_with("hub-") {
    profile_for_label(label, core::hub_label).map(Caller::Hub).unwrap_or(Caller::Other)
  } else {
    Caller::Other
  }
}

/// Lo que puede pedir el cliente del juego (y el BB Hub, que es lo mismo en otra ventana).
const CANALES_JUEGO: &[&str] = &[
  "alerts:add-image", "alerts:debug", "alerts:drop", "alerts:get", "alerts:learn", "alerts:learn-visual", "alerts:pixi-status",
  "alerts:save", "alerts:scores", "alerts:template", "alerts:test", "alerts:probe",
  "auth:get", "auth:save",
  "autoclick:get", "autoclick:pause", "autoclick:save",
  "catalog:find", "catalog:status",
  "client:copy-settings", "client:focused-user", "client:game-click", "client:game-context", "client:game-ready",
  "client:get-settings", "client:get-status", "client:panel-action", "client:probe-display-ping", "client:probe-ping",
  "client:save-settings", "client:session-ready", "client:status", "client:open-panel", "client:get-focused-user",
  "client:probe-latency", "client:is-muted", "client:is-fullscreen", "client:is-always-on-top",
  "diag:flicker-log",
  "discord:add-friend", "discord:login", "discord:logout", "discord:open-chat", "discord:state", "discord:status", "discord:toggle",
  "hub:close-window", "hub:get-data", "hub:launcher-theme", "hub:quick-action", "hub:save-data", "hub:get-context",
  "hub:open-url", "hub:focus-window", "hub:performance",
  "perf:current-fps", "perf:get", "perf:save",
  "profiles:list", "settings:get", "app:version", "games:count",
];

#[tauri::command]
pub async fn bb_invoke(webview: WebviewWindow, ch: String, args: Vec<Value>) -> Result<Value, String> {
  let caller = caller_of(&webview);
  match &caller {
    Caller::Launcher => {}
    Caller::Game(_) if ch == "internal:exec-result" => {}
    Caller::Game(_) | Caller::Hub(_) => {
      if !CANALES_JUEGO.contains(&ch.as_str()) {
        return Err(format!("Canal no permitido: {ch}"));
      }
    }
    Caller::Other => return Err("Ventana desconocida.".into()),
  }
  let own = match &caller {
    Caller::Game(id) | Caller::Hub(id) => Some(id.clone()),
    _ => None,
  };
  dispatch(&ch, &args, own).await
}

fn arg(args: &[Value], i: usize) -> &Value {
  static NULL: Value = Value::Null;
  args.get(i).unwrap_or(&NULL)
}
fn sarg(args: &[Value], i: usize) -> String {
  store::s(Some(arg(args, i)))
}
fn obj_or_empty(v: &Value) -> Value {
  if v.is_object() { v.clone() } else { json!({}) }
}

fn profiles_with_auth() -> Value {
  Value::Array(
    store::read_profiles()
      .into_iter()
      .map(|mut p| {
        let has = creds::has(&store::s(p.get("id")));
        p["_hasAuth"] = json!(has);
        p
      })
      .collect(),
  )
}

fn clean_name(v: &Value) -> Result<String, String> {
  let n = store::s(Some(v)).trim().to_string();
  if n.is_empty() {
    return Err("Escribe un nombre de perfil.".into());
  }
  Ok(n)
}

fn new_profile_id() -> String {
  use rand::Rng;
  const A: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
  let mut r = rand::thread_rng();
  let tail: String = (0..6).map(|_| A[r.gen_range(0..A.len())] as char).collect();
  format!("{}-{tail}", store::now_ms())
}

// ------------------------------------------------------------------ caché de cada cuenta
fn dir_size(p: &std::path::Path) -> u64 {
  let Ok(rd) = std::fs::read_dir(p) else { return 0 };
  rd.flatten()
    .map(|e| match e.file_type() {
      Ok(t) if t.is_dir() => dir_size(&e.path()),
      Ok(_) => e.metadata().map(|m| m.len()).unwrap_or(0),
      Err(_) => 0,
    })
    .sum()
}

/// Carpetas de caché de un perfil de WebView2 (lo descargado; no las cookies ni el inicio de sesión).
fn cache_dirs(id: &str) -> Vec<std::path::PathBuf> {
  let base = core::profile_data_dir(id).join("EBWebView").join("Default");
  ["Cache", "Code Cache", "GPUCache", "DawnGraphiteCache", "DawnWebGPUCache"]
    .iter()
    .map(|d| base.join(d))
    .chain(std::iter::once(base.join("Service Worker").join("CacheStorage")))
    .collect()
}

fn cache_size(id: &str) -> u64 {
  cache_dirs(id).iter().map(|d| dir_size(d)).sum()
}

/// Borra la caché de una cuenta: si el juego está abierto, a través del propio navegador; si no, en disco.
async fn clear_profile_cache(id: &str) -> u64 {
  let before = cache_size(id);
  if let Some(w) = core::get_game(id) {
    wv::clear_cache(&w).await;
  } else {
    for d in cache_dirs(id) {
      let _ = std::fs::remove_dir_all(d);
    }
  }
  before.saturating_sub(cache_size(id))
}

/// Borra todo lo de una cuenta (al eliminar el perfil): la ventana ya está cerrada, así que se borra la carpeta.
fn remove_profile_data(id: &str) {
  let dir = core::profile_data_dir(id);
  tauri::async_runtime::spawn(async move {
    // WebView2 tarda un poco en soltar la carpeta después de cerrar la ventana.
    for _ in 0..10 {
      if std::fs::remove_dir_all(&dir).is_ok() || !dir.exists() {
        break;
      }
      tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
  });
}

fn mb(bytes: u64) -> f64 {
  (bytes as f64 / 1048576.0 * 10.0).round() / 10.0
}

// ------------------------------------------------------------------ cosas del cliente
async fn detect_client_game(id: &str) -> Value {
  const CANDIDATES: [(&str, &str); 10] = [
    ("sendero", "Sendero Oculto"), ("cocos", "Cocos Locos"), ("camino", "Camino Ninja"), ("simon", "Simón Dice"),
    ("papa", "Papa Caliente"), ("colapso", "Colapso"), ("mano", "Mano Oculta"), ("battle", "Battle Royal"),
    ("clanwars", "Clan Wars"), ("ctf", "Captura la Bandera"),
  ];
  if core::get_game(id).is_none() {
    return json!({ "id": "unknown", "label": "No disponible", "confidence": 0 });
  }
  if let Some(r) = core::exec_in_game(id, "game-context", Value::Null).await {
    let active = store::s(r.get("active"));
    if let Some((cid, label)) = CANDIDATES.iter().find(|(c, _)| *c == active) {
      return json!({ "id": cid, "label": label, "confidence": 0.98 });
    }
  }
  json!({ "id": "unknown", "label": "No detectado", "confidence": 0 })
}

async fn quick_action(id: &str, action: &str) -> Value {
  if core::get_game(id).is_none() {
    return json!({ "ok": false, "message": "El cliente no está abierto." });
  }
  if ["open-games", "games", "areas", "islands", "houses", "search"].contains(&action) {
    core::send_client_command(id, json!({ "type": "game-assist", "payload": { "action": "reset", "gameId": "unknown" } }));
  }
  match core::exec_in_game(id, "quick-action", json!(action)).await {
    Some(v) if !v.is_null() => v,
    _ => json!({ "ok": false, "message": "No se encontró el cliente HTML5." }),
  }
}

/// Clic real dentro del juego (botones de color del upper en la Smart Bar). Coordenadas de la página del juego.
async fn game_click(id: &str, point: &Value) -> Value {
  let Some(w) = core::get_game(id) else { return json!({ "ok": false, "message": "Cliente no disponible." }) };
  let (Some(px), Some(py)) = (store::num(point.get("x")), store::num(point.get("y"))) else {
    return json!({ "ok": false, "message": "Coordenadas inválidas." });
  };
  let (bw, bh) = match (w.inner_size(), w.scale_factor()) {
    (Ok(s), Ok(f)) => {
      let l = s.to_logical::<f64>(f);
      (l.width, l.height)
    }
    _ => (4000.0, 4000.0),
  };
  let x = px.round().clamp(1.0, (bw - 2.0).max(2.0));
  let y = py.round().clamp(1.0, (bh - 2.0).max(2.0));
  match wv::click(&w, x, y, 1).await {
    Ok(()) => json!({ "ok": true, "x": x, "y": y }),
    Err(e) => json!({ "ok": false, "message": if e.is_empty() { "No se pudo hacer clic.".into() } else { e } }),
  }
}

fn is_muted(id: &str) -> bool {
  store::truthy(&store::get_client_settings(id)["muted"])
}

fn set_muted(id: &str, w: &WebviewWindow, on: bool) {
  wv::set_muted(w, on);
  store::write_client_settings(id, &json!({ "muted": on }));
}

fn launcher_settings_saved(prev: &Value, next: &Value) {
  core::apply_startup(next);
  core::refresh_tray();
  crate::start_server_monitor();
  autoclick::sync();
  if store::truthy(&prev["forceAnimations"]) != store::truthy(&next["forceAnimations"]) {
    let force = store::truthy(&next["forceAnimations"]);
    let wins: Vec<WebviewWindow> = core::app().webview_windows().into_values().collect();
    tauri::async_runtime::spawn(async move {
      for w in wins {
        wv::set_force_animations(&w, force).await;
      }
    });
  }
}

/// Aviso de objetos: desactivado desde la 1.9.3 y fuera del BB Hub. Se responde lo mismo que entonces.
fn drop_alert_config() -> Value {
  let saved = store::read_settings()["dropAlert"].clone();
  let volume = store::num(saved.get("volume")).unwrap_or(40.0).clamp(0.0, 100.0).round();
  let sens = match store::s(saved.get("sensitivity")).as_str() {
    s @ ("baja" | "media" | "alta") => s.to_string(),
    _ => "media".to_string(),
  };
  let items = saved.get("items").and_then(|v| v.as_array()).cloned().unwrap_or_default();
  json!({ "enabled": false, "volume": volume, "sensitivity": sens, "items": items })
}

fn diagnostics() -> Value {
  let webview = tauri::webview_version().unwrap_or_else(|_| "—".into());
  json!({
    "launcherVersion": core::version(),
    "tauri": tauri::VERSION,
    "webview2": webview,
    "chrome": webview,
    "platform": std::env::consts::OS,
    "arch": std::env::consts::ARCH,
    "profiles": store::read_profiles().len(),
    "gamesOpen": core::games_count(),
    "dataRoot": store::data_root().to_string_lossy(),
    "sessionData": store::data_root().join("WebView2").to_string_lossy(),
    "forceAnimations": store::truthy(&store::read_settings()["forceAnimations"]),
    "gpu": "Activada"
  })
}

const COPY_BAR_KEYS: [&str; 5] = ["smartBarItems", "smartBarShowPing", "smartBarShowGear", "hotkeys", "pingHost"];
const COPY_CALIB_KEYS: [&str; 1] = ["upperColors"];

// ------------------------------------------------------------------ el reparto
async fn dispatch(ch: &str, a: &[Value], own: Option<String>) -> Result<Value, String> {
  // Las ventanas del juego y del Hub solo actúan sobre su propia cuenta cuando se trata de contraseñas.
  let id0 = sarg(a, 0);
  Ok(match ch {
    // ---- interno
    "internal:exec-result" => {
      core::exec_result(store::num(Some(arg(a, 0))).unwrap_or(0.0) as u64, arg(a, 1).clone());
      json!(true)
    }

    // ---- perfiles
    "profiles:list" => profiles_with_auth(),
    "profiles:add" => {
      let name = clean_name(arg(a, 0))?;
      let mut list = store::read_profiles();
      if list.iter().any(|p| store::s(p.get("name")).to_lowercase() == name.to_lowercase()) {
        return Err("Ya existe un perfil con ese nombre.".into());
      }
      list.push(json!({ "id": new_profile_id(), "name": name, "createdAt": store::iso_now(), "lastPlayedAt": null }));
      store::write_profiles(&list)?;
      core::refresh_tray();
      json!(list)
    }
    "profiles:rename" => {
      let name = clean_name(arg(a, 1))?;
      let mut list = store::read_profiles();
      if list.iter().any(|p| store::s(p.get("id")) != id0 && store::s(p.get("name")).to_lowercase() == name.to_lowercase()) {
        return Err("Ya existe un perfil con ese nombre.".into());
      }
      let item = list.iter_mut().find(|p| store::s(p.get("id")) == id0).ok_or("Perfil no encontrado.")?;
      item["name"] = json!(name);
      store::write_profiles(&list)?;
      core::refresh_tray();
      json!(list)
    }
    "profiles:delete" => {
      core::close_game(&id0);
      creds::clear(&id0);
      remove_profile_data(&id0);
      let list: Vec<Value> = store::read_profiles().into_iter().filter(|p| store::s(p.get("id")) != id0).collect();
      store::write_profiles(&list)?;
      core::refresh_tray();
      json!(list)
    }
    "profiles:logout" => {
      creds::clear(&id0);
      core::close_game(&id0);
      json!(true)
    }
    "profiles:hasSession" | "auth:has" => json!(creds::has(&id0)),
    "game:launch" => {
      let p = store::read_profiles().into_iter().find(|p| store::s(p.get("id")) == id0).ok_or("Perfil no encontrado.")?;
      if subir::uses_profile(&id0) {
        return Err(format!("{} está subiendo datos. Páralo en «Subir datos» antes de abrir el juego con esta cuenta.", store::s(p.get("name"))));
      }
      core::create_game(&p)?;
      json!(true)
    }
    "game:close" => {
      core::close_game(&id0);
      json!(true)
    }
    "games:count" => json!(core::games_count()),

    // ---- Subir datos (dos perfiles en segundo plano: uno envía y otro acepta)
    "subir:get" => subir::get_data(),
    "subir:save" => {
      // Sin texto = no tocar la contraseña guardada (desde JS «undefined» llega como null).
      subir::save(arg(a, 0), arg(a, 1).as_str().filter(|p| !p.is_empty()))
    }
    "subir:start" => subir::start(arg(a, 0), arg(a, 1).as_str()).await,
    "subir:stop" => subir::stop(""),

    // ---- cuentas (usuario y contraseña guardados, cifrados con Windows)
    "auth:get" => {
      let id = own.clone().unwrap_or(id0);
      core::credentials_json(&id)
    }
    "auth:save" => {
      let p = arg(a, 0);
      let id = own.clone().unwrap_or_else(|| store::s(p.get("profileId")));
      let (u, pw) = (store::s(p.get("username")), store::s(p.get("password")));
      if id.is_empty() || u.is_empty() || pw.is_empty() {
        json!(false)
      } else {
        json!(creds::save(&id, &u, &pw))
      }
    }
    "auth:clear" => {
      creds::clear(&id0);
      json!(true)
    }

    // ---- launcher y ajustes
    "launcher:show" => {
      core::show_launcher();
      Value::Null
    }
    "launcher:hide" => {
      if let Some(l) = core::launcher() {
        let _ = l.hide();
        core::launcher_background(&l, true);
      }
      Value::Null
    }
    "settings:get" => store::read_settings(),
    "settings:save" => {
      let prev = store::read_settings();
      let next = store::merge(&prev, &obj_or_empty(arg(a, 0)));
      store::write_settings(&next)?;
      launcher_settings_saved(&prev, &next);
      next
    }
    "server:check" => {
      let r = net::check_server().await;
      core::notify_launcher("server:status", r.clone());
      r
    }
    "news:fetch" => net::fetch_news().await,
    "app:openPath" => {
      if id0.is_empty() {
        json!(false)
      } else {
        let _ = open::that_detached(&id0);
        json!(true)
      }
    }
    "app:openDataFolder" => {
      store::ensure_root();
      let root = store::data_root();
      let _ = open::that_detached(&root);
      json!(root.to_string_lossy())
    }
    "app:openExternal" | "hub:open-url" => {
      let ok = id0.starts_with("http://") || id0.starts_with("https://");
      if ok {
        wv::open_external(&id0);
      }
      json!(ok)
    }
    "app:version" => json!(core::version()),
    "diagnostics:get" => diagnostics(),
    "update:check" => updater::check().await,
    "update:apply" => updater::apply().await,

    // ---- caché
    "cache:clear" => {
      clear_profile_cache(&id0).await;
      json!(true)
    }
    "cache:clear-all" => {
      let ids: Vec<String> = store::read_profiles().iter().map(|p| store::s(p.get("id"))).collect();
      let mut freed = 0u64;
      for id in &ids {
        freed += clear_profile_cache(id).await;
      }
      json!({ "ok": true, "accounts": ids.len(), "freedMB": mb(freed), "gamesOpen": core::games_count() })
    }

    // ---- copiar la Smart Bar a otras cuentas
    "client:copy-settings" => {
      let parts = arg(a, 2);
      let mut keys: Vec<&str> = vec![];
      if store::truthy(&parts["bar"]) {
        keys.extend(COPY_BAR_KEYS);
      }
      if store::truthy(&parts["calib"]) {
        keys.extend(COPY_CALIB_KEYS);
      }
      if keys.is_empty() {
        return Ok(json!({ "ok": false, "message": "Elige qué copiar." }));
      }
      let known: Vec<String> = store::read_profiles().iter().map(|p| store::s(p.get("id"))).collect();
      let targets: Vec<String> = arg(a, 1)
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|v| store::s(Some(v)))
        .filter(|t| !t.is_empty() && *t != id0 && known.contains(t))
        .collect();
      let source = store::get_client_settings(&id0);
      let mut patch = serde_json::Map::new();
      for k in keys {
        patch.insert(k.into(), source.get(k).cloned().unwrap_or(Value::Null));
      }
      let patch = Value::Object(patch);
      for t in &targets {
        store::write_client_settings(t, &patch);
        core::send_client_command(t, json!({ "type": "settings", "settings": patch }));
      }
      json!({ "ok": true, "copied": targets.len() })
    }

    // ---- autoclick
    "autoclick:get" => autoclick::state(),
    "autoclick:save" => autoclick::save(&obj_or_empty(arg(a, 0)))?,
    "autoclick:pause" => {
      autoclick::pause(store::truthy(arg(a, 0)));
      json!(true)
    }

    // ---- aviso de objetos (desactivado desde la 1.9.3: respuestas vacías para que nada falle)
    "alerts:get" | "alerts:save" => drop_alert_config(),
    "alerts:drop" => json!({ "playHere": false }),
    "alerts:pixi-status" => json!({ "ok": false, "pixi": false, "how": "" }),
    "alerts:probe" | "alerts:learn" | "alerts:learn-visual" | "alerts:add-image" => json!(false),
    "alerts:debug" | "alerts:template" => json!(""),
    "alerts:test" => json!("launcher"),
    "alerts:scores" => json!([]),

    // ---- Discord (burbujas de mensajes directos)
    "discord:state" => discord::ensure(),
    "discord:open-chat" => {
      let name: String = sarg(a, 2).chars().take(40).collect();
      discord::open_chat(&sarg(a, 1), &id0, &name);
      json!(true)
    }
    "discord:login" => {
      discord::open_login(&id0);
      json!(true)
    }
    "discord:toggle" => {
      if discord::is_open() {
        discord::hide();
      } else {
        discord::open_login(&id0);
      }
      json!(true)
    }
    "discord:logout" => discord::logout().await,
    "discord:add-friend" => discord::add_friend(&id0.chars().take(40).collect::<String>()).await,
    "discord:status" => discord::set_status(&id0).await,

    // ---- precios de rares
    "catalog:find" => {
      let q: String = id0.chars().take(60).collect();
      catalog::find(&q, store::truthy(&arg(a, 1)["force"])).await
    }
    "catalog:status" => catalog::status(),

    // ---- informe de parpadeos: solo la versión de pruebas
    "diag:flicker-log" => {
      if !cfg!(debug_assertions) {
        json!(false)
      } else {
        use std::io::Write;
        let file = store::file("parpadeos-log.txt");
        if std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0) > 300 * 1024 {
          let _ = std::fs::rename(&file, store::file("parpadeos-log-anterior.txt"));
        }
        let lines: Vec<String> = arg(a, 0).as_array().cloned().unwrap_or_default().iter().take(300).map(|l| store::s(Some(l)).chars().take(300).collect()).collect();
        let ok = std::fs::OpenOptions::new().create(true).append(true).open(&file).and_then(|mut f| writeln!(f, "{}", lines.join("\n"))).is_ok();
        json!(ok)
      }
    }

    // ---- límite de FPS
    "perf:current-fps" => json!(core::get_game(&id0).map(|g| core::fps_for(&g)).unwrap_or(60)),
    "perf:get" | "perf:save" => {
      let mut st = store::read_settings();
      if ch == "perf:save" {
        let p = arg(a, 0);
        for k in ["fpsLimit", "fpsBackground"] {
          if let Some(v) = store::num(p.get(k)) {
            if core::FPS_CHOICES.contains(&(v as i64)) && v.fract() == 0.0 {
              st[k] = json!(v as i64);
            }
          }
        }
        store::write_settings(&st)?;
        for (id, _) in core::games() {
          core::push_fps(&id);
        }
      }
      let pick = |k: &str, d: i64| store::num(st.get(k)).map(|f| f as i64).filter(|x| core::FPS_CHOICES.contains(x)).unwrap_or(d);
      json!({ "fpsLimit": pick("fpsLimit", 60), "fpsBackground": pick("fpsBackground", 30), "choices": core::FPS_CHOICES })
    }

    // ---- estado de la conexión de cada juego
    "client:status" => {
      let st = arg(a, 1);
      if st.is_object() {
        let lat = st.get("latency").and_then(|v| v.as_f64()).filter(|v| v.is_finite());
        core::core().status.lock().unwrap().insert(id0.clone(), json!({ "state": store::s(st.get("state")), "latency": lat, "at": store::now_ms() }));
      }
      Value::Null
    }
    "client:get-status" => {
      if core::get_game(&id0).is_none() {
        json!({ "state": "closed", "latency": null })
      } else {
        core::core().status.lock().unwrap().get(&id0).cloned().unwrap_or(json!({ "state": "connecting", "latency": null }))
      }
    }

    // ---- ajustes y ventana del cliente
    "client:get-settings" => store::get_client_settings(&id0),
    "client:save-settings" => store::write_client_settings(&id0, &obj_or_empty(arg(a, 1))),
    "client:reload" => {
      if let Some(g) = core::get_game(&id0) {
        let _ = g.eval("location.reload()");
      }
      json!(true)
    }
    "client:fullscreen" => match core::get_game(&id0) {
      Some(g) => {
        let next = arg(a, 1).as_bool().unwrap_or_else(|| !g.is_fullscreen().unwrap_or(false));
        let _ = g.set_fullscreen(next);
        json!(next)
      }
      None => json!(false),
    },
    "client:is-fullscreen" => json!(core::get_game(&id0).map(|g| g.is_fullscreen().unwrap_or(false)).unwrap_or(false)),
    "client:set-always-on-top" => match core::get_game(&id0) {
      Some(g) => {
        let next = store::truthy(arg(a, 1));
        let _ = g.set_always_on_top(next);
        json!(next)
      }
      None => json!(false),
    },
    "client:is-always-on-top" => json!(core::get_game(&id0).map(|g| g.is_always_on_top().unwrap_or(false)).unwrap_or(false)),
    "client:set-muted" => match core::get_game(&id0) {
      Some(g) => {
        let next = store::truthy(arg(a, 1));
        set_muted(&id0, &g, next);
        json!(next)
      }
      None => json!(false),
    },
    "client:is-muted" => json!(core::get_game(&id0).is_some() && is_muted(&id0)),
    "client:probe-latency" => net::probe_latency().await,
    "client:session-ready" => json!(core::mark_session_ready(&id0)),
    "client:probe-display-ping" => {
      let v = core::exec_in_game(&id0, "display-ping", Value::Null).await.unwrap_or(Value::Null);
      if v.is_number() { v } else { Value::Null }
    }
    "client:game-context" => detect_client_game(&id0).await,
    "client:get-focused-user" => json!(core::core().focused_users.lock().unwrap().get(&id0).cloned().unwrap_or_default()),
    "client:focused-user" => {
      let v: String = sarg(a, 1).trim().chars().take(32).collect();
      let mut m = core::core().focused_users.lock().unwrap();
      if v.is_empty() {
        m.remove(&id0);
      } else {
        m.insert(id0.clone(), v);
      }
      Value::Null
    }
    "client:game-click" => game_click(&id0, arg(a, 1)).await,
    "client:probe-ping" => {
      let host = store::s(store::get_client_settings(&id0).get("pingHost"));
      let host = if host.is_empty() { net::DEFAULT_PING_HOST.to_string() } else { host };
      let ms = net::ping(host, 2000).await;
      let mut pings = core::core().pings.lock().unwrap();
      let t = pings.entry(id0.clone()).or_default();
      t.add(ms);
      json!(t.median())
    }
    "client:game-ready" => {
      core::send_client_command(&id0, json!({ "type": "loading-done" }));
      Value::Null
    }
    "client:open-panel" => json!(core::open_hub_for_profile(&id0, "home")),
    "client:panel-action" => panel_action(&id0, &sarg(a, 1), arg(a, 2)).await,

    // ---- BB Hub
    "hub:get-context" => {
      let ready_at = core::core().sessions.lock().unwrap().get(&id0).filter(|s| s.ready).and_then(|s| s.started_at);
      json!({
        "profileId": id0,
        "profileName": store::profile_name(&id0).unwrap_or_else(|| "BoomBang".into()),
        "clientSettings": store::get_client_settings(&id0),
        "sessionStartedAt": ready_at.unwrap_or_else(store::now_ms),
        "openMode": store::s(store::get_hub_data(&id0).get("openMode")),
        "currentFps": core::get_game(&id0).map(|g| core::fps_for(&g)).unwrap_or(60)
      })
    }
    "hub:launcher-theme" => {
      let t = store::s(store::read_settings().get("theme"));
      json!(if t.is_empty() { "galaxy".to_string() } else { t })
    }
    "hub:get-data" => store::get_hub_data(&id0),
    "hub:save-data" => store::write_hub_data(&id0, &obj_or_empty(arg(a, 1))),
    "hub:quick-action" => quick_action(&id0, &sarg(a, 1)).await,
    "hub:close-window" => match core::app().get_webview_window(&core::hub_label(&id0)) {
      Some(h) => {
        let _ = h.close();
        json!(true)
      }
      None => json!(false),
    },
    "hub:focus-window" => match core::app().get_webview_window(&core::hub_label(&id0)) {
      Some(h) => {
        let _ = h.unminimize();
        let _ = h.show();
        let _ = h.set_focus();
        json!(true)
      }
      None => json!(core::open_hub_for_profile(&id0, "home")),
    },
    "hub:performance" => match core::get_game(&id0) {
      Some(g) => json!({ "ok": true, "frameRate": core::fps_for(&g), "audioMuted": is_muted(&id0), "fullScreen": g.is_fullscreen().unwrap_or(false) }),
      None => json!({ "ok": false }),
    },

    // ---- Subir datos no está en la 2.0
    c if c.starts_with("subir:") => return Err("«Subir datos» no está en esta versión del launcher.".into()),
    _ => return Err(format!("Canal desconocido: {ch}")),
  })
}

async fn panel_action(id: &str, action: &str, payload: &Value) -> Value {
  let game = core::get_game(id);
  match action {
    "get-settings" => store::get_client_settings(id),
    "set-settings" => {
      let updates = obj_or_empty(payload);
      let saved = store::write_client_settings(id, &updates);
      if updates.get("alwaysOnTop").is_some() {
        if let Some(g) = &game {
          let _ = g.set_always_on_top(store::truthy(&saved["alwaysOnTop"]));
        }
      }
      core::send_client_command(id, json!({ "type": "settings", "settings": saved }));
      saved
    }
    "fullscreen" => match &game {
      Some(g) => {
        let next = payload.as_bool().unwrap_or_else(|| !g.is_fullscreen().unwrap_or(false));
        let _ = g.set_fullscreen(next);
        json!(next)
      }
      None => json!(false),
    },
    "reload" => {
      if let Some(g) = &game {
        let _ = g.eval("location.reload()");
      }
      json!(true)
    }
    "clear-cache" => {
      let freed = clear_profile_cache(id).await;
      if let Some(g) = &game {
        let _ = g.eval("location.reload()");
      }
      json!({ "ok": true, "freedMB": mb(freed) })
    }
    "mute" => match &game {
      Some(g) => {
        let next = payload.as_bool().unwrap_or_else(|| !is_muted(id));
        set_muted(id, g, next);
        json!(next)
      }
      None => json!(false),
    },
    "quick-action" => quick_action(id, &store::s(Some(payload))).await,
    "diagnostics" => {
      let s = store::get_client_settings(id);
      let viewport = game.as_ref().and_then(|g| {
        let f = g.scale_factor().ok()?;
        let p = g.inner_position().ok()?.to_logical::<f64>(f);
        let z = g.inner_size().ok()?.to_logical::<f64>(f);
        Some(json!({ "x": p.x.round(), "y": p.y.round(), "width": z.width.round(), "height": z.height.round() }))
      });
      json!({
        "launcherVersion": core::version(),
        "profileId": id,
        "profileName": store::profile_name(id).unwrap_or_else(|| "—".into()),
        "viewport": viewport,
        "fitMode": s["fitMode"], "zoom": s["zoom"], "showPerformance": s["showPerformance"],
        "showStatusBar": s["showStatusBar"], "cleanMode": s["cleanMode"],
        "alwaysOnTop": game.as_ref().map(|g| g.is_always_on_top().unwrap_or(false)).unwrap_or(store::truthy(&s["alwaysOnTop"])),
        "muted": store::truthy(&s["muted"])
      })
    }
    "show-launcher" => {
      core::show_launcher();
      json!(true)
    }
    "open-hub" => {
      let tab = store::s(payload.get("tab"));
      json!(core::open_hub_for_profile(id, if tab.is_empty() { "home" } else { &tab }))
    }
    "game-assist" | "client-visual" | "smartbar-learn" | "smartbar-upper" => json!(core::send_client_command(id, json!({ "type": action, "payload": obj_or_empty(payload) }))),
    "chat-shortcut" => json!(core::send_client_command(id, json!({ "type": "chat-shortcut", "payload": { "text": store::s(payload.get("text")) } }))),
    "get-focused-user" => json!(core::core().focused_users.lock().unwrap().get(id).cloned().unwrap_or_default()),
    "focus-game" => {
      if let Some(g) = &game {
        let _ = g.unminimize();
        let _ = g.show();
        let _ = g.set_focus();
      }
      json!(true)
    }
    "close-panel" => {
      if let Some(h) = core::app().get_webview_window(&core::hub_label(id)) {
        let _ = h.close();
      }
      json!(true)
    }
    _ => json!(false),
  }
}
