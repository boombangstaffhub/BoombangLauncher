//! Red: comprobar el servidor, noticias, ping al servidor del juego y descargas.
//! El ping se hace con la API ICMP de Windows directamente (antes se lanzaba ping.exe cada vez).
use serde_json::{json, Value};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub const DEFAULT_PING_HOST: &str = "144.217.195.55";
pub const SERVER_URL: &str = "https://www.boombang.tv/es/game";
pub const NEWS_URL: &str = "https://www.boombang.tv/es/news";

pub fn client() -> &'static reqwest::Client {
  static C: OnceLock<reqwest::Client> = OnceLock::new();
  C.get_or_init(|| {
    reqwest::Client::builder()
      .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
      .connect_timeout(Duration::from_secs(8))
      .gzip(true)
      .build()
      .expect("http client")
  })
}

pub async fn check_server() -> Value {
  let start = Instant::now();
  let res = client().get(SERVER_URL).timeout(Duration::from_secs(9)).send().await;
  match res {
    Ok(r) => {
      let code = r.status().as_u16();
      json!({ "online": (200..500).contains(&code), "status": code, "latency": start.elapsed().as_millis() as u64, "checkedAt": crate::store::iso_now() })
    }
    Err(_) => json!({ "online": false, "status": null, "latency": null, "checkedAt": crate::store::iso_now() }),
  }
}

pub async fn fetch_text(url: &str, timeout_s: u64) -> Result<String, String> {
  let r = client()
    .get(url)
    .header("Accept-Language", "es-ES,es;q=0.9")
    .header("Accept", "text/html")
    .timeout(Duration::from_secs(timeout_s))
    .send()
    .await
    .map_err(|e| e.to_string())?;
  let code = r.status().as_u16();
  if !(200..400).contains(&code) {
    return Err(format!("HTTP {code}"));
  }
  r.text().await.map_err(|e| e.to_string())
}

pub async fn fetch_news() -> Value {
  match fetch_text(NEWS_URL, 12).await {
    Ok(html) => json!({ "ok": true, "html": html, "url": NEWS_URL, "fetchedAt": crate::store::iso_now() }),
    Err(e) => json!({ "ok": false, "html": "", "url": NEWS_URL, "fetchedAt": crate::store::iso_now(), "error": if e.is_empty() { "No se pudo cargar noticias.".to_string() } else { e } }),
  }
}

/// Lo que tarda en contestar la página del juego (estado de la conexión en la barra).
pub async fn probe_latency() -> Value {
  let start = Instant::now();
  match client().get("https://static.boombang.tv/betahtml5/game.html?lang=es&bb_latency_probe=1").timeout(Duration::from_millis(3500)).send().await {
    Ok(_) => json!(start.elapsed().as_millis() as u64),
    Err(_) => Value::Null,
  }
}

fn valid_host(host: &str) -> bool {
  static RE: OnceLock<regex::Regex> = OnceLock::new();
  RE.get_or_init(|| regex::Regex::new(r"^[A-Za-z0-9]([A-Za-z0-9.-]{0,251}[A-Za-z0-9])?$").unwrap()).is_match(host)
}

/// Ping ICMP (como `ping 144.217.195.55`). None si no contesta.
pub async fn ping(host: String, timeout_ms: u32) -> Option<u32> {
  if !valid_host(&host) {
    return None;
  }
  tokio::task::spawn_blocking(move || ping_blocking(&host, timeout_ms)).await.ok().flatten()
}

#[cfg(windows)]
fn ping_blocking(host: &str, timeout_ms: u32) -> Option<u32> {
  use std::net::{IpAddr, ToSocketAddrs};
  use windows::Win32::NetworkManagement::IpHelper::{IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho, ICMP_ECHO_REPLY};
  let ip = (host, 0).to_socket_addrs().ok()?.find_map(|a| match a.ip() {
    IpAddr::V4(v4) => Some(v4),
    _ => None,
  })?;
  unsafe {
    let h = IcmpCreateFile().ok()?;
    let data = [0x42u8; 32];
    let mut reply = vec![0u8; std::mem::size_of::<ICMP_ECHO_REPLY>() + data.len() + 8];
    let n = IcmpSendEcho(h, u32::from_ne_bytes(ip.octets()), data.as_ptr() as _, data.len() as u16, None, reply.as_mut_ptr() as _, reply.len() as u32, timeout_ms);
    let _ = IcmpCloseHandle(h);
    if n == 0 {
      return None;
    }
    let r = &*(reply.as_ptr() as *const ICMP_ECHO_REPLY);
    if r.Status != 0 {
      return None;
    }
    Some(r.RoundTripTime.max(1))
  }
}

#[cfg(not(windows))]
fn ping_blocking(host: &str, timeout_ms: u32) -> Option<u32> {
  let out = std::process::Command::new("ping").args(["-c", "1", "-W", &((timeout_ms + 999) / 1000).to_string(), host]).output().ok()?;
  let text = String::from_utf8_lossy(&out.stdout);
  let re = regex::Regex::new(r"time\s*[=<]\s*(\d+(?:[.,]\d+)?)\s*ms").ok()?;
  let v: f64 = re.captures(&text)?.get(1)?.as_str().replace(',', ".").parse().ok()?;
  Some((v.round() as u32).max(1))
}

/// Mediana de las últimas 5 medidas: un paquete perdido no hace saltar el número.
#[derive(Default)]
pub struct RttTracker {
  samples: Vec<u32>,
}
impl RttTracker {
  pub fn add(&mut self, v: Option<u32>) {
    if let Some(v) = v {
      self.samples.push(v);
      while self.samples.len() > 5 {
        self.samples.remove(0);
      }
    }
  }
  pub fn median(&self) -> Option<u32> {
    if self.samples.is_empty() {
      return None;
    }
    let mut s = self.samples.clone();
    s.sort_unstable();
    let mid = s.len() / 2;
    Some(if s.len() % 2 == 1 { s[mid] } else { ((s[mid - 1] + s[mid]) as f64 / 2.0).round() as u32 })
  }
}
