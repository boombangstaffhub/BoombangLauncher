//! BoomBang Launcher 2.0 — núcleo en Rust (Tauri + WebView2).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autoclick;
mod catalog;
mod core;
mod creds;
mod discord;
mod ipc;
mod net;
mod store;
mod subir;
mod updater;
mod wv;

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Comprueba el servidor cada minuto (si está activado en Ajustes). Cada llamada reinicia el ciclo.
static MONITOR_GEN: AtomicU64 = AtomicU64::new(0);
pub fn start_server_monitor() {
  let generation = MONITOR_GEN.fetch_add(1, Ordering::Relaxed) + 1;
  if !store::truthy(&store::read_settings()["checkServerOnStart"]) {
    return;
  }
  tauri::async_runtime::spawn(async move {
    loop {
      if MONITOR_GEN.load(Ordering::Relaxed) != generation {
        break;
      }
      let r = net::check_server().await;
      if MONITOR_GEN.load(Ordering::Relaxed) != generation {
        break;
      }
      core::notify_launcher("server:status", r);
      tokio::time::sleep(Duration::from_secs(60)).await;
    }
  });
}

/// La versión instalada no guarda los informes de prueba.
fn remove_test_logs() {
  if cfg!(debug_assertions) {
    return;
  }
  for f in ["parpadeos-log.txt", "parpadeos-log-anterior.txt", "catalogo-log.txt", "discord-log.txt"] {
    let _ = std::fs::remove_file(store::file(f));
  }
}

fn main() {
  let app = tauri::Builder::default()
    .plugin(tauri_plugin_single_instance::init(|_app, _argv, _cwd| {
      // Abrir el launcher otra vez solo enseña la ventana que ya hay.
      core::show_launcher();
    }))
    .invoke_handler(tauri::generate_handler![ipc::bb_invoke])
    .setup(|app| {
      core::init(app.handle().clone());
      store::ensure_root();
      remove_test_logs();
      if std::env::args().any(|a| a == "--hidden") {
        core::core().start_hidden.store(true, Ordering::Relaxed);
      }
      let settings = store::read_settings();
      core::apply_startup(&settings);
      core::create_launcher().map_err(|e| Box::<dyn std::error::Error>::from(e))?;
      core::create_tray();
      autoclick::sync();
      updater::schedule_check();
      start_server_monitor();
      tauri::async_runtime::spawn(async {
        tokio::time::sleep(Duration::from_secs(20)).await;
        catalog::warm_up();
      });
      Ok(())
    })
    .build(tauri::generate_context!())
    .expect("no se pudo iniciar BoomBang Launcher");

  app.run(|_app, event| {
    if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
      // Todas las ventanas cerradas pero el launcher vive en la bandeja: sigue abierto.
      let quitting = core::core().quitting.load(Ordering::Relaxed);
      let tray = store::truthy(&store::read_settings()["minimizeToTray"]) && core::core().tray.lock().unwrap().is_some();
      if code.is_none() && !quitting && tray {
        api.prevent_exit();
      } else {
        autoclick::stop();
        subir::stop("saliendo");
      }
    }
  });
}
