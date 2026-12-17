//! Actualizaciones desde las Releases de GitHub: mira la última versión, descarga el instalador, comprueba que
//! está entero (sha512 de latest.yml) y lo instala en silencio; el instalador vuelve a abrir el launcher.
use crate::core;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const REPO: &str = "boombangstaffhub/BoombangLauncher";
const SETUP: &str = "BoomBang-Launcher-Setup.exe";

fn parse(v: &str) -> Option<[u64; 3]> {
  let v = v.trim().trim_start_matches(['v', 'V']);
  let mut it = v.split(|c: char| c == '.' || c == '-' || c == '+');
  Some([it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?])
}

pub fn is_newer(latest: &str, current: &str) -> bool {
  match (parse(latest), parse(current)) {
    (Some(a), Some(b)) => a > b,
    _ => false,
  }
}

async fn latest_release() -> Result<Value, String> {
  let r = crate::net::client()
    .get(format!("https://api.github.com/repos/{REPO}/releases/latest"))
    .header("Accept", "application/vnd.github+json")
    .timeout(Duration::from_secs(15))
    .send()
    .await
    .map_err(|e| e.to_string())?;
  if !r.status().is_success() {
    return Err(format!("HTTP {}", r.status().as_u16()));
  }
  r.json::<Value>().await.map_err(|e| e.to_string())
}

pub async fn check() -> Value {
  let current = core::version();
  if cfg!(feature = "pruebas") {
    return json!({ "ok": true, "configured": false, "current": current, "latest": current, "available": false, "notes": "" });
  }
  match latest_release().await {
    Ok(rel) => {
      let latest = crate::store::s(rel.get("tag_name")).trim_start_matches('v').to_string();
      if latest.is_empty() {
        return json!({ "ok": false, "configured": true, "current": current, "message": "No se encontró ninguna versión publicada." });
      }
      let available = is_newer(&latest, &current);
      let notes = if available { crate::store::s(rel.get("body")).trim().to_string() } else { String::new() };
      json!({ "ok": true, "configured": true, "current": current, "latest": latest, "available": available, "notes": notes })
    }
    Err(e) => json!({ "ok": false, "configured": true, "current": current, "message": format!("No se pudo comprobar ({}).", e.chars().take(160).collect::<String>()) }),
  }
}

static BUSY: AtomicBool = AtomicBool::new(false);

pub async fn apply() -> Value {
  if core::games_count() > 0 {
    return json!({ "ok": false, "message": "Cierra BoomBang antes de actualizar." });
  }
  if BUSY.swap(true, Ordering::Relaxed) {
    return json!({ "ok": false, "message": "Ya se está actualizando." });
  }
  let r = apply_inner().await;
  BUSY.store(false, Ordering::Relaxed);
  match r {
    Ok(v) => v,
    Err(e) => json!({ "ok": false, "message": format!("No se pudo actualizar: {}.", e.chars().take(160).collect::<String>()) }),
  }
}

async fn apply_inner() -> Result<Value, String> {
  if cfg!(feature = "pruebas") {
    return Err("la versión de pruebas no se actualiza".into());
  }
  use base64::Engine;
  use sha2::{Digest, Sha512};
  let rel = latest_release().await?;
  let latest = crate::store::s(rel.get("tag_name")).trim_start_matches('v').to_string();
  if !is_newer(&latest, &core::version()) {
    return Err("ya tienes la última versión".into());
  }
  let assets = rel["assets"].as_array().cloned().unwrap_or_default();
  let url_of = |name: &str| assets.iter().find(|a| crate::store::s(a.get("name")) == name).map(|a| crate::store::s(a.get("browser_download_url")));
  let exe_url = url_of(SETUP).ok_or("la versión publicada no tiene instalador")?;
  let yml_url = url_of("latest.yml").ok_or("falta latest.yml")?;
  let yml = crate::net::client().get(&yml_url).timeout(Duration::from_secs(20)).send().await.map_err(|e| e.to_string())?.text().await.map_err(|e| e.to_string())?;
  let expected = yml.lines().find_map(|l| l.strip_prefix("sha512:")).map(|s| s.trim().to_string()).ok_or("latest.yml sin sha512")?;
  core::notify_launcher("update:progress", json!("Descargando…"));
  let mut resp = crate::net::client().get(&exe_url).timeout(Duration::from_secs(600)).send().await.map_err(|e| e.to_string())?;
  if !resp.status().is_success() {
    return Err(format!("HTTP {}", resp.status().as_u16()));
  }
  let total = resp.content_length().unwrap_or(0);
  let mut data: Vec<u8> = Vec::with_capacity(total as usize);
  let mut last = 0u64;
  while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
    data.extend_from_slice(&chunk);
    if total > 0 {
      let pct = data.len() as u64 * 100 / total;
      if pct != last {
        last = pct;
        core::notify_launcher("update:progress", json!(format!("Descargando… {pct}%")));
      }
    }
    if data.len() > 400 * 1024 * 1024 {
      return Err("archivo demasiado grande".into());
    }
  }
  let got = base64::engine::general_purpose::STANDARD.encode(Sha512::digest(&data));
  if got != expected {
    return Err("el instalador descargado no está entero".into());
  }
  let dir = std::env::temp_dir().join("BoomBangLauncherUpdate");
  let _ = std::fs::create_dir_all(&dir);
  let file = dir.join(SETUP);
  std::fs::write(&file, &data).map_err(|e| e.to_string())?;
  core::notify_launcher("update:progress", json!("Listo. Instalando y reiniciando…"));
  let f = file.clone();
  tauri::async_runtime::spawn(async move {
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let mut cmd = std::process::Command::new(&f);
    cmd.args(["/S", "--force-run"]);
    if cmd.spawn().is_ok() {
      core::quit();
    }
  });
  Ok(json!({ "ok": true, "version": latest }))
}

pub fn schedule_check() {
  if crate::store::read_settings().get("autoUpdateCheck") == Some(&Value::Bool(false)) {
    return;
  }
  tauri::async_runtime::spawn(async {
    tokio::time::sleep(Duration::from_secs(4)).await;
    let r = check().await;
    if crate::store::truthy(&r["ok"]) && crate::store::truthy(&r["available"]) {
      core::notify_launcher("update:available", r);
    }
  });
}

#[cfg(test)]
mod tests {
  #[test]
  fn versions() {
    assert!(super::is_newer("2.0.0", "1.9.4"));
    assert!(!super::is_newer("v1.9.4", "1.9.4"));
    assert!(super::is_newer("v2.0.1", "2.0.0"));
  }
}
