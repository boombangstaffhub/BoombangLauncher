//! Usuario y contraseña de cada perfil para el auto-login (secure-profiles.json).
//! Se cifran con DPAPI de Windows: solo tu usuario de Windows en este PC puede descifrarlos.
//! También lee las que guardó la versión de Electron (safeStorage: AES-GCM con la clave de "Local State"),
//! así que al pasar a la 2.0.0 nadie tiene que volver a escribir su contraseña.
use crate::store;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde_json::{json, Value};

const V2_PREFIX: &str = "bbv2:";

pub fn get(profile_id: &str) -> Option<(String, String)> {
  let all = store::read_json(&store::file("secure-profiles.json"), json!({}));
  let blob = all.get(profile_id)?.as_str()?.to_string();
  let plain = decrypt(&blob)?;
  let parsed: Value = serde_json::from_slice(&plain).ok()?;
  let u = parsed.get("username")?.as_str()?.to_string();
  let p = parsed.get("password")?.as_str()?.to_string();
  if u.is_empty() || p.is_empty() {
    return None;
  }
  Some((u, p))
}

pub fn has(profile_id: &str) -> bool {
  get(profile_id).is_some()
}

pub fn save(profile_id: &str, username: &str, password: &str) -> bool {
  let u = username.trim();
  if u.is_empty() || password.is_empty() {
    return false;
  }
  let plain = json!({ "username": u, "password": password }).to_string();
  let Some(enc) = protect(plain.as_bytes()) else { return false };
  let path = store::file("secure-profiles.json");
  let mut all = store::obj(&store::read_json(&path, json!({})));
  all.insert(profile_id.to_string(), json!(format!("{V2_PREFIX}{}", B64.encode(enc))));
  store::write_json(&path, &Value::Object(all)).is_ok()
}

pub fn clear(profile_id: &str) {
  let path = store::file("secure-profiles.json");
  let mut all = store::obj(&store::read_json(&path, json!({})));
  if all.remove(profile_id).is_some() {
    let _ = store::write_json(&path, &Value::Object(all));
  }
}

/// Cifra un texto suelto (lo mismo que safeStorage.encryptString) y lo devuelve en base64.
pub fn encrypt_string(text: &str) -> Option<String> {
  protect(text.as_bytes()).map(|b| format!("{V2_PREFIX}{}", B64.encode(b)))
}

/// Descifra un texto guardado con encrypt_string.
pub fn decrypt_string(blob: &str) -> Option<String> {
  decrypt(blob).and_then(|b| String::from_utf8(b).ok())
}

fn decrypt(blob: &str) -> Option<Vec<u8>> {
  if let Some(rest) = blob.strip_prefix(V2_PREFIX) {
    return unprotect(&B64.decode(rest).ok()?);
  }
  let raw = B64.decode(blob).ok()?;
  if raw.starts_with(b"v10") || raw.starts_with(b"v11") {
    return electron_v10(&raw);
  }
  unprotect(&raw)
}

/// Formato de Electron/Chromium: "v10" + nonce (12) + datos cifrados con AES-256-GCM.
fn electron_v10(raw: &[u8]) -> Option<Vec<u8>> {
  use aes_gcm::aead::{Aead, KeyInit};
  use aes_gcm::{Aes256Gcm, Nonce};
  if raw.len() < 3 + 12 + 16 {
    return None;
  }
  let key = electron_key()?;
  let cipher = Aes256Gcm::new_from_slice(&key).ok()?;
  cipher.decrypt(Nonce::from_slice(&raw[3..15]), &raw[15..]).ok()
}

fn electron_key() -> Option<Vec<u8>> {
  let local_state = store::read_json(&store::data_root().join("Local State"), json!({}));
  let enc = local_state.get("os_crypt")?.get("encrypted_key")?.as_str()?;
  let bytes = B64.decode(enc).ok()?;
  let dpapi = bytes.strip_prefix(b"DPAPI")?;
  let key = unprotect(dpapi)?;
  (key.len() == 32).then_some(key)
}

#[cfg(windows)]
fn protect(data: &[u8]) -> Option<Vec<u8>> {
  use windows::Win32::Foundation::{LocalFree, HLOCAL};
  use windows::Win32::Security::Cryptography::{CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};
  unsafe {
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB::default();
    CryptProtectData(&input, windows::core::w!("BoomBang Launcher"), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
    let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
    let _ = LocalFree(Some(HLOCAL(out.pbData as _)));
    Some(v)
  }
}

#[cfg(windows)]
fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
  use windows::Win32::Foundation::{LocalFree, HLOCAL};
  use windows::Win32::Security::Cryptography::{CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};
  unsafe {
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB::default();
    CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
    let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
    let _ = LocalFree(Some(HLOCAL(out.pbData as _)));
    Some(v)
  }
}

// Fuera de Windows (solo para compilar y probar): sin cifrado del sistema, no se guarda nada.
#[cfg(not(windows))]
fn protect(_data: &[u8]) -> Option<Vec<u8>> {
  None
}
#[cfg(not(windows))]
fn unprotect(_data: &[u8]) -> Option<Vec<u8>> {
  None
}
