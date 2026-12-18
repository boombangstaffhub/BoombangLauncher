//! Utilidades de WebView2: protocolo de DevTools (para leer resultados de scripts, clics dentro del juego,
//! borrar caché…), silenciar el sonido y mandar mensajes a las páginas.
use serde_json::{json, Value};
use std::time::Duration;
use tauri::{Runtime, WebviewWindow};

/// Ejecuta JavaScript en la ventana sin esperar respuesta. El texto debe ser una expresión o sentencias válidas.
pub fn eval<R: Runtime>(w: &WebviewWindow<R>, js: &str) {
  let _ = w.eval(js);
}

/// Avisa a una página: window.__bbEmit(canal, datos) (en el juego lo reparte también a sus marcos).
pub fn emit<R: Runtime>(w: &WebviewWindow<R>, channel: &str, payload: &Value) {
  let js = format!("try{{window.__bbEmit&&window.__bbEmit({},{})}}catch(e){{}}", json!(channel), payload);
  eval(w, &js);
}

#[cfg(windows)]
pub async fn cdp<R: Runtime>(w: &WebviewWindow<R>, method: &str, params: Value) -> Result<Value, String> {
  use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
  use windows::core::HSTRING;
  let (tx, rx) = tokio::sync::oneshot::channel::<Result<String, String>>();
  let method = method.to_string();
  let params = params.to_string();
  w.with_webview(move |pw| unsafe {
    let run = || -> windows::core::Result<()> {
      let core = pw.controller().CoreWebView2()?;
      let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, json| {
        let _ = tx.send(if hr.is_ok() { Ok(json) } else { Err(format!("{hr:?}")) });
        Ok(())
      }));
      core.CallDevToolsProtocolMethod(&HSTRING::from(method), &HSTRING::from(params), &handler)
    };
    let _ = run();
  })
  .map_err(|e| e.to_string())?;
  let text = tokio::time::timeout(Duration::from_secs(30), rx)
    .await
    .map_err(|_| "tiempo de espera agotado".to_string())?
    .map_err(|_| "sin respuesta".to_string())??;
  serde_json::from_str(&text).map_err(|e| e.to_string())
}

#[cfg(not(windows))]
pub async fn cdp<R: Runtime>(_w: &WebviewWindow<R>, _method: &str, _params: Value) -> Result<Value, String> {
  Err("solo en Windows".into())
}

/// Evalúa una expresión (puede ser una promesa) en el marco de arriba de la ventana y devuelve su valor.
pub async fn eval_value<R: Runtime>(w: &WebviewWindow<R>, expr: &str) -> Result<Value, String> {
  let r = cdp(w, "Runtime.evaluate", json!({ "expression": expr, "awaitPromise": true, "returnByValue": true, "userGesture": true })).await?;
  if let Some(ex) = r.get("exceptionDetails") {
    return Err(crate::store::s(ex.get("text")));
  }
  Ok(r.get("result").and_then(|x| x.get("value")).cloned().unwrap_or(Value::Null))
}

/// Clic de ratón de verdad (como un clic físico) en un punto de la página, en píxeles CSS.
pub async fn click<R: Runtime>(w: &WebviewWindow<R>, x: f64, y: f64, times: u32) -> Result<(), String> {
  cdp(w, "Input.dispatchMouseEvent", json!({ "type": "mouseMoved", "x": x, "y": y, "button": "none" })).await?;
  for _ in 0..times.max(1) {
    cdp(w, "Input.dispatchMouseEvent", json!({ "type": "mousePressed", "x": x, "y": y, "button": "left", "buttons": 1, "clickCount": 1 })).await?;
    cdp(w, "Input.dispatchMouseEvent", json!({ "type": "mouseReleased", "x": x, "y": y, "button": "left", "buttons": 0, "clickCount": 1 })).await?;
  }
  Ok(())
}

pub async fn mouse_move<R: Runtime>(w: &WebviewWindow<R>, x: f64, y: f64) {
  let _ = cdp(w, "Input.dispatchMouseEvent", json!({ "type": "mouseMoved", "x": x, "y": y, "button": "none" })).await;
}

#[cfg(windows)]
pub fn set_muted<R: Runtime>(w: &WebviewWindow<R>, muted: bool) {
  use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_8;
  use windows::core::Interface;
  let _ = w.with_webview(move |pw| unsafe {
    if let Ok(core) = pw.controller().CoreWebView2() {
      if let Ok(c8) = core.cast::<ICoreWebView2_8>() {
        let _ = c8.SetIsMuted(muted.into());
      }
    }
  });
}

/// Ventana en segundo plano (escondida o minimizada): WebView2 deja de pintar, baja su memoria y la página
/// para sus animaciones. Al volver, todo sigue donde estaba. Solo para el launcher: el juego nunca se para.
#[cfg(windows)]
pub fn set_background<R: Runtime>(w: &WebviewWindow<R>, bg: bool) {
  use webview2_com::Microsoft::Web::WebView2::Win32::*;
  use windows::core::Interface;
  let _ = w.eval(&format!("try{{window.__BB_BG_PAUSE__&&window.__BB_BG_PAUSE__({bg})}}catch(e){{}}"));
  let _ = w.with_webview(move |pw| unsafe {
    let ctrl = pw.controller();
    let _ = ctrl.SetIsVisible((!bg).into());
    if let Ok(core) = ctrl.CoreWebView2() {
      if let Ok(c19) = core.cast::<ICoreWebView2_19>() {
        let _ = c19.SetMemoryUsageTargetLevel(if bg { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL });
      }
    }
  });
}

#[cfg(not(windows))]
pub fn set_background<R: Runtime>(w: &WebviewWindow<R>, bg: bool) {
  let _ = w.eval(&format!("try{{window.__BB_BG_PAUSE__&&window.__BB_BG_PAUSE__({bg})}}catch(e){{}}"));
}

#[cfg(not(windows))]
pub fn set_muted<R: Runtime>(_w: &WebviewWindow<R>, _muted: bool) {}

/// "Reduce motion" de Windows: si el usuario lo pide, las páginas se animan igual (Emulation de DevTools).
pub async fn set_force_animations<R: Runtime>(w: &WebviewWindow<R>, force: bool) {
  let features = if force { json!([{ "name": "prefers-reduced-motion", "value": "no-preference" }]) } else { json!([]) };
  let _ = cdp(w, "Emulation.setEmulatedMedia", json!({ "features": features })).await;
}

/// Borra la caché descargada (imágenes, scripts, sombreadores) sin cerrar la sesión.
pub async fn clear_cache<R: Runtime>(w: &WebviewWindow<R>) -> bool {
  let a = cdp(w, "Network.clearBrowserCache", json!({})).await.is_ok();
  for origin in ["https://www.boombang.tv", "https://static.boombang.tv"] {
    let _ = cdp(w, "Storage.clearDataForOrigin", json!({ "origin": origin, "storageTypes": "shader_cache,cache_storage" })).await;
  }
  a
}

/// Borra todo lo de la sesión (cookies, almacenamiento y caché): cerrar sesión de verdad.
pub async fn clear_all_data<R: Runtime>(w: &WebviewWindow<R>) {
  let _ = cdp(w, "Network.clearBrowserCookies", json!({})).await;
  let _ = cdp(w, "Network.clearBrowserCache", json!({})).await;
  let _ = cdp(w, "Storage.clearDataForOrigin", json!({ "origin": "*", "storageTypes": "all" })).await;
}

/// Bloquea las ventanas emergentes y abre los enlaces en el navegador normal.
pub fn open_external(url: &str) {
  if url.starts_with("http://") || url.starts_with("https://") {
    let _ = open::that_detached(url);
  }
}

/// Permisos de la página (cámara, micrófono, ubicación…): todo denegado salvo lo de `allow` (p. ej. "notifications").
#[cfg(windows)]
pub fn restrict_permissions<R: Runtime>(w: &WebviewWindow<R>, allow: &[&str]) {
  use webview2_com::Microsoft::Web::WebView2::Win32::*;
  use webview2_com::PermissionRequestedEventHandler;
  let notifications = allow.contains(&"notifications");
  let _ = w.with_webview(move |pw| unsafe {
    if let Ok(core) = pw.controller().CoreWebView2() {
      let mut token = 0i64;
      let _ = core.add_PermissionRequested(
        &PermissionRequestedEventHandler::create(Box::new(move |_, args| {
          let Some(args) = args else { return Ok(()) };
          let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
          args.PermissionKind(&mut kind)?;
          let ok = notifications && kind == COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS;
          args.SetState(if ok { COREWEBVIEW2_PERMISSION_STATE_ALLOW } else { COREWEBVIEW2_PERMISSION_STATE_DENY })?;
          Ok(())
        })),
        &mut token,
      );
    }
  });
}

#[cfg(not(windows))]
pub fn restrict_permissions<R: Runtime>(_w: &WebviewWindow<R>, _allow: &[&str]) {}
