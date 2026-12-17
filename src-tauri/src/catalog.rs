//! Precio de rares (":objeto donut" en el chat del juego): lee el catálogo público de la web, guarda una copia
//! (catalogo-cache.json) un día y busca en ella. Cada página de categoría trae la lista entera dentro
//! (datos "turbo-stream" de React Router), así que basta una descarga por categoría.
use crate::store;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use unicode_normalization::UnicodeNormalization;

const CATALOG_URL: &str = "https://www.boombang.tv/es/community?ver=catalogo";
const CATEGORIES: [(u8, &str); 5] = [(1, "Único"), (2, "Casi único"), (3, "LTD"), (4, "Muy rare"), (5, "Rare")];
const MAX_AGE: i64 = 24 * 60 * 60 * 1000;

#[derive(Default)]
struct State {
  cache: Option<Value>,
  building: bool,
  progress: String,
}

fn state() -> &'static Mutex<State> {
  static S: OnceLock<Mutex<State>> = OnceLock::new();
  S.get_or_init(|| Mutex::new(State::default()))
}

fn cache_file() -> std::path::PathBuf {
  store::file("catalogo-cache.json")
}

pub fn norm(s: &str) -> String {
  let lower = s.to_lowercase();
  let stripped: String = lower.nfd().filter(|c| !('\u{0300}'..='\u{036f}').contains(c)).collect();
  let mut out = String::new();
  let mut space = false;
  for c in stripped.chars() {
    if c.is_ascii_lowercase() || c.is_ascii_digit() || c == 'ñ' {
      if space && !out.is_empty() {
        out.push(' ');
      }
      space = false;
      out.push(c);
    } else {
      space = true;
    }
  }
  out
}

// ------------------------------------------------------------------ datos dentro de la página
fn decode_turbo(arr: &[Value]) -> Value {
  fn h(i: &Value, arr: &[Value], memo: &mut HashMap<i64, Value>, depth: usize) -> Value {
    let Some(i) = i.as_i64().filter(|_| i.is_number()) else { return i.clone() };
    if i < 0 {
      return Value::Null;
    }
    if let Some(v) = memo.get(&i) {
      return v.clone();
    }
    if depth > 200 {
      return Value::Null;
    }
    let Some(v) = arr.get(i as usize) else { return Value::Null };
    let out = match v {
      Value::Array(items) => Value::Array(items.iter().map(|x| h(x, arr, memo, depth + 1)).collect()),
      Value::Object(o) => {
        let mut m = Map::new();
        for (k, val) in o {
          let key = match k.strip_prefix('_').and_then(|n| n.parse::<usize>().ok()) {
            Some(n) if k[1..].chars().all(|c| c.is_ascii_digit()) => arr.get(n).and_then(|x| x.as_str()).map(String::from).unwrap_or_else(|| k.clone()),
            _ => k.clone(),
          };
          m.insert(key, h(val, arr, memo, depth + 1));
        }
        Value::Object(m)
      }
      other => other.clone(),
    };
    memo.insert(i, out.clone());
    out
  }
  let mut memo = HashMap::new();
  h(&json!(0), arr, &mut memo, 0)
}

fn loader_data(html: &str) -> Vec<Value> {
  static RE: OnceLock<regex::Regex> = OnceLock::new();
  let re = RE.get_or_init(|| regex::Regex::new(r#"streamController\.enqueue\(("(?:[^"\\]|\\.)*")\)"#).unwrap());
  let mut out = vec![];
  for c in re.captures_iter(html) {
    let Ok(inner) = serde_json::from_str::<String>(&c[1]) else { continue };
    if let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&inner) {
      out.push(decode_turbo(&arr));
    }
  }
  out
}

fn pick<'a>(o: &'a Value, keys: &[&str]) -> Option<&'a Value> {
  keys.iter().filter_map(|k| o.get(*k)).find(|v| !v.is_null() && v.as_str() != Some(""))
}

fn parse_catalog_html(html: &str) -> Option<Vec<Value>> {
  fn find(o: &Value, depth: usize) -> Option<Vec<Value>> {
    if depth > 6 || !o.is_object() {
      return None;
    }
    if let Some(Value::Array(a)) = o.get("catalogo") {
      if a.first().map(|x| x.is_object()).unwrap_or(false) {
        return Some(a.clone());
      }
    }
    for v in o.as_object()?.values() {
      if v.is_object() {
        if let Some(r) = find(v, depth + 1) {
          return Some(r);
        }
      }
    }
    None
  }
  let list = loader_data(html).iter().find_map(|r| find(r, 0))?;
  static BASE: OnceLock<regex::Regex> = OnceLock::new();
  let base = BASE
    .get_or_init(|| regex::Regex::new(r#"(?i)(https?://[^"'\s]+?/dswmedia/objetos/catalog/small/)"#).unwrap())
    .captures(html)
    .map(|c| c[1].to_string())
    .unwrap_or_else(|| "https://static.boombang.tv/dswmedia/objetos/catalog/small/".into());
  let mut items = vec![];
  for o in &list {
    let name = store::s(pick(o, &["name", "nombre", "title", "titulo"])).trim().to_string();
    if name.is_empty() {
      continue;
    }
    let sprite = store::s(pick(o, &["spriteName", "sprite", "image", "imagen", "icon", "icono", "code", "codigo", "badge"]));
    let diamonds = store::num(pick(o, &["diamonds", "diamantes", "diamond"])).unwrap_or(0.0);
    let coins = store::num(pick(o, &["goldenCoins", "coins", "monedas", "price", "precio"])).unwrap_or(0.0);
    let img = if sprite.to_lowercase().starts_with("http") { sprite.clone() } else if !sprite.is_empty() { format!("{base}{sprite}Catalog.png") } else { String::new() };
    let price = if diamonds > 0.0 { diamonds } else { coins };
    items.push(json!({
      "id": pick(o, &["id", "uid"]).cloned().unwrap_or(Value::Null),
      "name": name, "img": img, "sprite": sprite, "price": price, "owner": price == 0.0,
      "currency": if diamonds > 0.0 { "diamantes" } else { "sacos de oro" }
    }));
  }
  Some(items)
}

// ------------------------------------------------------------------ búsqueda
fn score(item: &Value, q: &str, words: &[&str]) -> i32 {
  let n = norm(&store::s(item.get("name")));
  let img = store::s(item.get("img"));
  let last = img.rsplit('/').next().unwrap_or("");
  let cut = last.to_lowercase().find("catalog.png").map(|i| &last[..i]).unwrap_or(last);
  let file = norm(cut);
  let q2 = q.replace(' ', "");
  if n == q {
    return 100;
  }
  if n.starts_with(q) {
    return 85;
  }
  if n.split(' ').enumerate().any(|(i, _)| n.split(' ').skip(i).collect::<Vec<_>>().join(" ").starts_with(q)) {
    return 75;
  }
  if n.contains(q) {
    return 60;
  }
  if words.len() > 1 && words.iter().all(|w| n.contains(w)) {
    return 55;
  }
  if !file.is_empty() && (file == q2 || file.starts_with(&q2)) {
    return 50;
  }
  if !file.is_empty() && file.contains(&q2) {
    return 40;
  }
  0
}

fn search(items: &[Value], query: &str, limit: usize) -> Vec<Value> {
  let q = norm(query);
  if q.is_empty() {
    return vec![];
  }
  let words: Vec<&str> = q.split(' ').filter(|w| !w.is_empty()).collect();
  let mut scored: Vec<(i32, &Value)> = items.iter().map(|it| (score(it, &q, &words), it)).filter(|(s, _)| *s > 0).collect();
  scored.sort_by(|a, b| b.0.cmp(&a.0).then(store::s(a.1.get("name")).chars().count().cmp(&store::s(b.1.get("name")).chars().count())));
  scored.into_iter().take(limit).map(|(_, v)| v.clone()).collect()
}

// ------------------------------------------------------------------ copia local
fn load() -> Option<Value> {
  let mut st = state().lock().unwrap();
  if st.cache.is_none() {
    let c = store::read_json(&cache_file(), Value::Null);
    if c.get("items").map(|i| i.is_array()).unwrap_or(false) {
      st.cache = Some(c);
    }
  }
  st.cache.clone()
}

fn log(line: &str) {
  if !cfg!(debug_assertions) {
    return;
  }
  let p = store::file("catalogo-log.txt");
  let _ = std::fs::write(p, format!("{}  {line}\n", chrono::Local::now().format("%d/%m/%Y %H:%M:%S")));
}

async fn read_all() -> (Vec<Value>, usize) {
  let mut items = vec![];
  let mut report = vec![];
  for (rareza, label) in CATEGORIES {
    state().lock().unwrap().progress = format!("Leyendo {label}…");
    match crate::net::fetch_text(&format!("{CATALOG_URL}&rareza={rareza}"), 20).await {
      Ok(html) => match parse_catalog_html(&html) {
        Some(got) if !got.is_empty() => {
          report.push(format!("{label}: {} objetos", got.len()));
          for mut it in got {
            it["category"] = json!(label);
            items.push(it);
          }
        }
        _ => report.push(format!("{label}: la página no trae la lista")),
      },
      Err(e) => report.push(format!("{label}: no se pudo descargar ({e})")),
    }
  }
  log(&report.join("\n"));
  let n = items.len();
  (items, n)
}

pub async fn refresh() -> usize {
  {
    let mut st = state().lock().unwrap();
    if st.building {
      return 0;
    }
    st.building = true;
  }
  let (items, expected) = read_all().await;
  let old_len = load().and_then(|c| c["items"].as_array().map(|a| a.len())).unwrap_or(0);
  // La lectura nueva sustituye a la anterior entera; si salió claramente peor (la web falló a medias), se descarta.
  if !items.is_empty() && (old_len == 0 || items.len() as f64 >= old_len as f64 * 0.9) {
    let c = json!({ "at": store::now_ms(), "expected": expected, "items": items });
    let _ = std::fs::write(cache_file(), c.to_string());
    state().lock().unwrap().cache = Some(c);
  }
  let mut st = state().lock().unwrap();
  st.building = false;
  st.progress.clear();
  items.len()
}

pub async fn find(query: &str, force: bool) -> Value {
  let c = load();
  let empty = c.as_ref().and_then(|c| c["items"].as_array()).map(|a| a.is_empty()).unwrap_or(true);
  if force || empty {
    refresh().await;
  } else if store::now_ms() - c.as_ref().and_then(|c| c["at"].as_i64()).unwrap_or(0) > MAX_AGE {
    tauri::async_runtime::spawn(async { refresh().await });
  }
  let Some(now) = load() else {
    return json!({ "ok": false, "message": "No he podido leer el catálogo de la web. Comprueba tu conexión y vuelve a probar." });
  };
  let items = now["items"].as_array().cloned().unwrap_or_default();
  if items.is_empty() {
    return json!({ "ok": false, "message": "No he podido leer el catálogo de la web. Comprueba tu conexión y vuelve a probar." });
  }
  json!({ "ok": true, "results": search(&items, query, 12), "total": items.len(), "expected": now["expected"].as_u64().unwrap_or(0), "at": now["at"] })
}

pub fn status() -> Value {
  let c = load();
  let st = state().lock().unwrap();
  json!({
    "building": st.building, "progress": st.progress,
    "at": c.as_ref().and_then(|c| c["at"].as_i64()).unwrap_or(0),
    "total": c.as_ref().and_then(|c| c["items"].as_array()).map(|a| a.len()).unwrap_or(0)
  })
}

pub fn warm_up() {
  let c = load();
  let stale = match &c {
    Some(c) => c["items"].as_array().map(|a| a.is_empty()).unwrap_or(true) || store::now_ms() - c["at"].as_i64().unwrap_or(0) > MAX_AGE,
    None => true,
  };
  if stale {
    tauri::async_runtime::spawn(async { refresh().await });
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn norm_like_js() {
    assert_eq!(norm("  Pony  Diamante! "), "pony diamante");
    assert_eq!(norm("Dónut"), "donut");
    assert_eq!(norm("Muñeco"), "muneco");
  }
  #[test]
  fn turbo_and_search() {
    let page = r#"<script>window.__reactRouterContext.streamController.enqueue("[{\"_1\":2},\"routes/community\",{\"_3\":4},\"catalogo\",[5,8],{\"_6\":7,\"_9\":10},\"name\",\"Pony Diamante\",{\"_6\":11,\"_9\":12},\"goldenCoins\",1000,\"Donut\",0]");</script><img src="https://static.boombang.tv/x/dswmedia/objetos/catalog/small/aCatalog.png">"#;
    let items = parse_catalog_html(page).unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["name"], "Pony Diamante");
    assert_eq!(items[0]["price"], 1000.0);
    let r = search(&items, "pony", 12);
    assert_eq!(r[0]["name"], "Pony Diamante");
    let r = search(&items, "dónut", 12);
    assert_eq!(r[0]["owner"], true);
  }
}
