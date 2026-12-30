//! Lo único que la aplicación guarda en disco (port de `backend/appdata.py`).
//!
//! * `prefs.json`: idioma, tema, opciones y el aviso de uso responsable, validados contra una
//!   lista cerrada de claves y tipos. Lo demás se descarta: ningún texto clínico puede terminar
//!   ahí aunque la interfaz lo enviara por error. Los términos a ocultar (`custom_terms`, suelen
//!   ser nombres de pacientes) nunca se guardan.
//! * Perfil de la vista web: carpeta de sesión que se borra al abrir y al cerrar.
//!
//! Rutas en Windows: `%APPDATA%\AnonimizeMedical\prefs.json` y `%LOCALAPPDATA%\AnonimizeMedical\`
//! (perfil). `ANONIMIZE_DATA_DIR` reemplaza ambas raíces (pruebas y CI).

use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const APP_DIR_NAME: &str = "AnonimizeMedical";
pub const ENV_DATA_DIR: &str = "ANONIMIZE_DATA_DIR";
pub const PREFS_FILE: &str = "prefs.json";
pub const PROFILE_DIR: &str = "WebView2";
pub const LOW_RESOURCES_KEY: &str = "lowResources";
const MAX_WHITELIST_ITEMS: usize = 1000;
const MAX_WHITELIST_CHARS: usize = 200;

/// (raíz de preferencias, raíz de datos locales).
pub fn roots() -> (PathBuf, PathBuf) {
    if let Some(base) = std::env::var_os(ENV_DATA_DIR).filter(|v| !v.is_empty()) {
        let base = PathBuf::from(base);
        return (base.clone(), base);
    }
    let home = || std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default();
    let env_or = |key: &str, fallback: PathBuf| std::env::var_os(key).filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or(fallback);
    if cfg!(windows) {
        let roaming = env_or("APPDATA", home().join("AppData").join("Roaming"));
        let local = env_or("LOCALAPPDATA", home().join("AppData").join("Local"));
        (roaming.join(APP_DIR_NAME), local.join(APP_DIR_NAME))
    } else {
        let config = env_or("XDG_CONFIG_HOME", home().join(".config"));
        let cache = env_or("XDG_CACHE_HOME", home().join(".cache"));
        (config.join("anonimize-medical"), cache.join("anonimize-medical"))
    }
}

pub fn prefs_path() -> PathBuf {
    roots().0.join(PREFS_FILE)
}

pub fn webview_profile_dir() -> PathBuf {
    roots().1.join(PROFILE_DIR)
}

/// Borra el perfil de sesión de la vista web. Reintenta: el navegador tarda en soltar archivos.
pub fn cleanup_profile(path: &Path) -> bool {
    cleanup_profile_with(path, 10)
}

/// Como `cleanup_profile`, con `attempts` intentos separados por 300 ms. Al cerrar se espera más:
/// los procesos de WebView2 terminan unos segundos después que la ventana.
pub fn cleanup_profile_with(path: &Path, attempts: u32) -> bool {
    for attempt in 0..attempts {
        if !path.exists() {
            return true;
        }
        let _ = std::fs::remove_dir_all(path);
        if !path.exists() {
            return true;
        }
        if attempt + 1 < attempts {
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
    }
    false
}

fn token(v: &Value) -> bool {
    v.as_str().is_some_and(|s| (1..=32).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
}

fn int(v: &Value) -> Option<i64> {
    if v.is_i64() || v.is_u64() {
        v.as_i64()
    } else {
        None
    }
}

fn option_ok(key: &str, v: &Value) -> bool {
    match key {
        "language" | "output_format" | "replacement_style" | "region" | "ocr_mode" | "ocr_engine" => token(v),
        "anonymize_professionals" | "anonymize_all_dates" | "anonymize_addresses" | "remove_repeated" | "page_markers"
        | "aggressive_numbers" | "ner" | "ner_orgs" | "pdf_labels" => v.is_boolean(),
        "max_workers" => v.as_str() == Some("auto") || int(v).is_some_and(|n| (1..=64).contains(&n)),
        "ner_threshold" => v.as_f64().is_some_and(|n| (0.0..=1.0).contains(&n)),
        "whitelist" => v.as_array().is_some_and(|items| {
            items.len() <= MAX_WHITELIST_ITEMS
                && items.iter().all(|i| {
                    i.as_str().is_some_and(|s| (1..=MAX_WHITELIST_CHARS).contains(&s.chars().count()) && !s.contains('\n'))
                })
        }),
        "pdf_dpi" => v.as_f64().is_some_and(|n| [150.0, 200.0, 300.0].contains(&n)),
        "pdf_mode" => v.as_str().is_some_and(|m| m == "rebuilt" || m == "original"),
        _ => false,
    }
}

/// Valor aceptado para la preferencia, o None si la clave o el valor no están permitidos.
pub fn sanitize(key: &str, value: &Value) -> Option<Value> {
    match key {
        "uiLanguage" => matches!(value.as_str(), Some("es" | "en")).then(|| value.clone()),
        "theme" => matches!(value.as_str(), Some("light" | "dark")).then(|| value.clone()),
        "exportGeneric" | "responsibleUseDismissed" | LOW_RESOURCES_KEY => value.is_boolean().then(|| value.clone()),
        "options" => value.as_object().map(|o| {
            Value::Object(o.iter().filter(|(k, v)| option_ok(k, v)).map(|(k, v)| (k.clone(), v.clone())).collect())
        }),
        _ => None,
    }
}

/// Preferencias en un JSON pequeño, escrito de forma atómica y validado al leer y al escribir.
pub struct PrefStore {
    pub path: PathBuf,
    lock: Mutex<()>,
}

impl PrefStore {
    pub fn new(path: Option<PathBuf>) -> Self {
        PrefStore { path: path.unwrap_or_else(prefs_path), lock: Mutex::new(()) }
    }

    pub fn load(&self) -> Map<String, Value> {
        let Ok(text) = std::fs::read_to_string(&self.path) else { return Map::new() };
        let Ok(Value::Object(raw)) = serde_json::from_str::<Value>(&text) else { return Map::new() };
        raw.iter().filter_map(|(k, v)| sanitize(k, v).map(|v| (k.clone(), v))).collect()
    }

    /// Ok(false) si la clave o el valor no están permitidos.
    pub fn set(&self, key: &str, value: &Value) -> std::io::Result<bool> {
        let Some(clean) = sanitize(key, value) else { return Ok(false) };
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut data = self.load();
        data.insert(key.to_string(), clean);
        self.write(&data)?;
        Ok(true)
    }

    fn write(&self, data: &Map<String, Value>) -> std::io::Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut out = vec![];
        let fmt = serde_json::ser::PrettyFormatter::with_indent(b" ");
        let mut ser = serde_json::Serializer::with_formatter(&mut out, fmt);
        serde::Serialize::serialize(data, &mut ser).map_err(std::io::Error::other)?;
        let tmp = self.path.with_file_name(format!("{PREFS_FILE}.tmp"));
        std::fs::write(&tmp, out)?;
        std::fs::rename(&tmp, &self.path) // atómico: nunca queda un archivo a medias
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn store() -> (PrefStore, PathBuf) {
        let dir = std::env::temp_dir().join(format!("anonimize-prefs-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&dir);
        (PrefStore::new(Some(dir.join(PREFS_FILE))), dir)
    }

    #[test]
    fn roundtrip_and_rejections() {
        let (s, dir) = store();
        assert!(s.set("uiLanguage", &json!("en")).unwrap());
        assert!(s.set("theme", &json!("dark")).unwrap());
        assert!(!s.set("theme", &json!("<script>")).unwrap());
        assert!(!s.set("patient", &json!("Juana Prueba")).unwrap());
        assert!(!s.set("lowResources", &json!("yes")).unwrap());
        assert_eq!(s.load(), json!({"uiLanguage": "en", "theme": "dark"}).as_object().unwrap().clone());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn options_drop_session_terms_and_free_text() {
        let (s, dir) = store();
        let opts = json!({
            "language": "es", "custom_terms": ["Juana Prueba"], "region": "CL; DROP", "max_workers": 3,
            "pdf_dpi": 300, "whitelist": ["Hospital Regional"], "ner_threshold": 1.5, "ner": true,
        });
        assert!(s.set("options", &opts).unwrap());
        let saved = &s.load()["options"];
        assert_eq!(saved, &json!({"language": "es", "max_workers": 3, "pdf_dpi": 300, "whitelist": ["Hospital Regional"], "ner": true}));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_removes_the_profile() {
        let (_, dir) = store();
        let profile = dir.join(PROFILE_DIR);
        std::fs::create_dir_all(profile.join("EBWebView").join("Default")).unwrap();
        std::fs::write(profile.join("EBWebView").join("Default").join("x"), b"x").unwrap();
        assert!(cleanup_profile_with(&profile, 3));
        assert!(!profile.exists());
        assert!(cleanup_profile(&profile)); // ya no existe: nada que hacer
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn tampered_file_is_sanitized() {
        let (s, dir) = store();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&s.path, r#"{"theme": "light", "notes": "Paciente Juana", "options": {"custom_terms": ["x"]}}"#).unwrap();
        assert_eq!(s.load(), json!({"theme": "light", "options": {}}).as_object().unwrap().clone());
        std::fs::write(&s.path, "no es json").unwrap();
        assert!(s.load().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
