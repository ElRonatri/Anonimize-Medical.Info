//! Sondas del CI de Windows con la ventana real (port de `privacy_probe.py` y `memory_probe.py`).
//!
//! * Privacidad: maneja la interfaz con JavaScript (pega un texto con un nombre centinela, lo
//!   anonimiza y copia el resultado), procesa PDF escaneados por OCR, exporta todos los formatos
//!   y PDF censurados, y cierra (o termina de golpe con `--probe-crash`). El informe no lleva el
//!   centinela: el CI lo busca después en el disco (`scripts/scan_residue.ps1`).
//! * Memoria: marca cada etapa en el informe; el CI mide el árbol de procesos desde fuera
//!   mientras tanto (ventana abierta, pico del OCR, al terminar y tras el reposo).

use anonimizer_api::prefs::{prefs_path, webview_profile_dir, PrefStore};
use anonimizer_api::selftest::scanned_pdf;
use anonimizer_api::Api;
use anonimizer_core::export::{export_bytes, FORMATS};
use anonimizer_pdf::writer::synthetic_text_pdf;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, WebviewWindow};

pub const PROBE_TEXT: &str = "EPICRISIS\nPaciente: {sentinel}\nRUT: 12.345.678-5\nFecha de nacimiento: 21/08/1985\n\
Diagnóstico: Neumonía adquirida en la comunidad.\nSe conversó con la paciente Sra. {last} sobre el control.\n";

/// JavaScript que maneja la interfaz real; devuelve el resultado (sin el centinela) por `invoke`.
const UI_SCRIPT: &str = r#"
(async () => {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const until = async (fn, ms = 30000) => {
    const end = Date.now() + ms;
    while (Date.now() < end) { const v = fn(); if (v) return v; await sleep(100); }
    throw new Error('timeout');
  };
  const steps = [];
  let probe;
  try {
    const ok = await until(() => document.querySelector('[data-testid=responsible-ok]'));
    ok.click(); steps.push('aviso');
    document.querySelector('[data-testid=theme-toggle]')?.click(); steps.push('tema');
    (await until(() => document.querySelector('[data-testid=option-paste]'))).click();
    const ta = await until(() => document.querySelector('[data-testid=paste-text]'));
    const setter = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set;
    setter.call(ta, __TEXT__);
    ta.dispatchEvent(new Event('input', { bubbles: true }));
    const ready = () => {
      const b = document.querySelector('[data-testid=anonymize-text]');
      return b && !b.disabled && b;
    };
    (await until(ready)).click();
    steps.push('anonimizar');
    const copy = await until(() => document.querySelector('[data-testid=copy-result]'));
    await sleep(300);
    const shown = document.body.innerText;
    copy.click(); steps.push('copiar');
    await sleep(500);
    probe = { ok: true, steps, placeholder_shown: shown.includes('[PACIENTE'), sentinel_in_result: shown.includes(__TOKEN__) };
  } catch (e) {
    probe = { ok: false, steps, error: String(e && e.message || e) };
  }
  window.__TAURI__.core.invoke('api', { method: '__probe_ui', args: [probe] });
})();
"#;

pub const PROBE_UI_METHOD: &str = "__probe_ui";
static UI_RESULT: OnceLock<Mutex<Option<Value>>> = OnceLock::new();
pub static PAGE_LOADED: AtomicBool = AtomicBool::new(false);

/// El comando `api` entrega aquí el resultado del script (sólo mientras corre una sonda).
pub fn store_ui_result(value: Value) -> bool {
    match UI_RESULT.get() {
        Some(slot) => {
            *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(value);
            true
        }
        None => false,
    }
}

#[derive(Clone, Debug)]
pub struct PrivacyArgs {
    pub dir: PathBuf,
    pub sentinel: String,
    pub crash: bool,
    pub hold: f64,
    pub deadline: f64,
}

#[derive(Clone, Debug)]
pub struct MemoryArgs {
    pub report: PathBuf,
    pub idle: f64,
    pub deadline: f64,
}

type Report = Arc<Mutex<Map<String, Value>>>;

fn write_atomic(path: &Path, value: &Value) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, serde_json::to_string_pretty(value).unwrap_or_default()).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

fn set(report: &Report, key: &str, value: Value) {
    report.lock().unwrap_or_else(|e| e.into_inner()).insert(key.into(), value);
}

fn snapshot(report: &Report) -> Value {
    Value::Object(report.lock().unwrap_or_else(|e| e.into_inner()).clone())
}

/// Plazo máximo: si algo se cuelga, el informe dice en qué etapa quedó y el proceso termina.
fn watchdog(report: Report, path: PathBuf, deadline: f64) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs_f64(deadline));
        let stage = snapshot(&report)["stage"].clone();
        set(&report, "error", json!(format!("plazo de {deadline:.0} s agotado en la etapa: {stage}")));
        write_atomic(&path, &snapshot(&report));
        std::process::exit(4);
    });
}

fn wait_page(limit: Duration) -> bool {
    let end = Instant::now() + limit;
    while Instant::now() < end {
        if PAGE_LOADED.load(Ordering::Relaxed) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

fn wait_job(api: &Api, job: &Value, limit: Duration) -> Value {
    let id = job["job_id"].as_str().unwrap_or("").to_string();
    let end = Instant::now() + limit;
    let mut state = api.get_job(&id, vec![]);
    while state["done"] != json!(true) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(200));
        state = api.get_job(&id, vec![]);
    }
    state
}

fn contains(data: &[u8], token: &str) -> bool {
    let utf16: Vec<u8> = token.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let has = |needle: &[u8]| !needle.is_empty() && data.windows(needle.len()).any(|w| w == needle);
    has(token.as_bytes()) || has(&utf16)
}

fn walk(dir: &Path, base: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let path = e.path();
        out.push(path.strip_prefix(base).unwrap_or(&path).to_string_lossy().replace('\\', "/"));
        if path.is_dir() {
            walk(&path, base, out);
        }
    }
}

pub fn profile_snapshot(profile: &Path) -> Value {
    if !profile.exists() {
        return json!({"exists": false});
    }
    let mut entries = vec![];
    walk(profile, profile, &mut entries);
    entries.sort();
    let mut top: Vec<String> = entries.iter().map(|e| e.split('/').next().unwrap_or("").to_string()).collect();
    top.sort();
    top.dedup();
    top.truncate(40);
    json!({
        "exists": true,
        "files": entries.len(),
        "crashpad": entries.iter().any(|e| e.contains("Crashpad")),
        "local_storage": entries.iter().any(|e| e.contains("Local Storage")),
        "top_level": top,
    })
}

fn b64(data: &[u8]) -> String {
    anonimizer_api::api::b64encode(data)
}

/// Cierra como el usuario: al destruir la última ventana termina el bucle de Tauri y `main`
/// borra el perfil y escribe el informe final. No se llama `app.exit` después: con el bucle ya
/// terminado, Tauri haría `process::exit` y cortaría esa limpieza.
fn close(app: &AppHandle, window: &WebviewWindow) {
    if window.destroy().is_err() {
        app.exit(0);
    }
}

pub struct Privacy {
    args: PrivacyArgs,
    report: Report,
    path: PathBuf,
}

impl Privacy {
    pub fn start(args: PrivacyArgs) -> Self {
        let _ = UI_RESULT.set(Mutex::new(None));
        let _ = std::fs::create_dir_all(&args.dir);
        let path = args.dir.join("probe-report.json");
        let mut map = Map::new();
        map.insert("profile_dir".into(), json!(webview_profile_dir().to_string_lossy()));
        map.insert("prefs_file".into(), json!(prefs_path().to_string_lossy()));
        map.insert("crash_simulated".into(), json!(args.crash));
        map.insert("checks".into(), json!({}));
        map.insert("stage".into(), json!("esperando la ventana"));
        let report = Arc::new(Mutex::new(map));
        watchdog(report.clone(), path.clone(), args.deadline);
        Privacy { args, report, path }
    }

    fn check(&self, key: &str, ok: bool) {
        let mut r = self.report.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(Value::Object(c)) = r.get_mut("checks") {
            c.insert(key.into(), json!(ok));
        }
    }

    fn stage(&self, s: &str) {
        set(&self.report, "stage", json!(s));
    }

    /// Corre en un hilo aparte mientras la ventana está abierta.
    pub fn drive(&self, app: &AppHandle, window: &WebviewWindow, api: &Api) {
        if let Err(e) = self.steps(window, api) {
            set(&self.report, "error", json!(e));
        }
        write_atomic(&self.path, &snapshot(&self.report));
        if self.args.crash {
            std::process::exit(3); // cierre abrupto: sin limpieza (prueba la limpieza al iniciar)
        }
        close(app, window);
    }

    fn steps(&self, window: &WebviewWindow, api: &Api) -> Result<(), String> {
        let words: Vec<&str> = self.args.sentinel.split_whitespace().collect();
        let token = words.last().copied().unwrap_or("").to_string(); // parte aleatoria: única en el disco
        let last = if words.len() >= 2 { words[words.len() - 2] } else { "" };
        let text = PROBE_TEXT.replace("{sentinel}", &self.args.sentinel).replace("{last}", last);

        self.stage("interfaz (texto pegado)");
        if !wait_page(Duration::from_secs(60)) {
            return Err("la interfaz no cargó".into());
        }
        let script = UI_SCRIPT.replace("__TEXT__", &json!(text).to_string()).replace("__TOKEN__", &json!(token).to_string());
        window.eval(&script).map_err(|e| e.to_string())?;
        let end = Instant::now() + Duration::from_secs(90);
        let mut ui = Value::Null;
        while Instant::now() < end && ui.is_null() {
            std::thread::sleep(Duration::from_millis(250));
            ui = UI_RESULT.get().and_then(|s| s.lock().ok()?.clone()).unwrap_or(Value::Null);
        }
        set(&self.report, "ui", ui.clone());
        let ui_ok = ui["ok"] == json!(true);
        self.check("ui_flow", ui_ok && ui["placeholder_shown"] == json!(true));
        self.check("ui_result_anonymized", ui_ok && ui["sentinel_in_result"] == json!(false));

        // PDF escaneados por OCR, como un lote real.
        self.stage("OCR");
        set(&self.report, "ocr_engines", json!(api.ocr().available_engines()));
        let scan = scanned_pdf(&["EPICRISIS", &format!("Paciente: {}", self.args.sentinel), "Hemoglobina 13.1 g/dL"])
            .ok_or("no se pudo crear el PDF escaneado")?;
        let files = (1..=2).map(|n| json!({"name": format!("escaneo_sintetico_{n}.pdf"), "data": b64(&scan)})).collect();
        let job = api.start_batch(files, json!({"ocr_mode": "force", "output_format": "markdown"}));
        let state = wait_job(api, &job, Duration::from_secs(300));
        let items = state["items"].as_array().cloned().unwrap_or_default();
        let raw: String = items.iter().filter_map(|i| api.document_text(i["id"].as_str()?)).collect::<Vec<_>>().join(" ");
        let read_by_ocr = raw.to_lowercase().contains(&token.to_lowercase());
        set(
            &self.report,
            "ocr",
            json!({"statuses": items.iter().map(|i| i["status"].clone()).collect::<Vec<_>>(), "sentinel_read_by_ocr": read_by_ocr}),
        );
        let outputs: Vec<&str> = state["results"].as_object().into_iter().flatten().filter_map(|(_, r)| r["text"].as_str()).collect();
        self.check("ocr_output_anonymized", outputs.iter().all(|t| !t.contains(&token)));
        // pdfium leyó cada PDF en un proceso aparte (sin disco: todo por tuberías).
        self.check("isolated_extraction", !items.is_empty() && items.iter().all(|i| i["isolated"] == json!(true)));

        // Exportación (lo que haría «Guardar como») del texto pegado.
        self.stage("exportación");
        let pasted = api.process_text(&text, json!({"output_format": "markdown"}));
        let result = &pasted["result"];
        let export_dir = self.args.dir.join("export");
        std::fs::create_dir_all(&export_dir).map_err(|e| e.to_string())?;
        let mut leaked = vec![];
        for (fmt, _, _) in FORMATS {
            let data = export_bytes(fmt, result["text"].as_str().unwrap_or(""), result);
            std::fs::write(export_dir.join(format!("resultado.{fmt}")), &data).map_err(|e| e.to_string())?;
            if contains(&data, &token) {
                leaked.push(fmt); // el .docx va sin comprimir: basta buscar en los bytes
            }
        }
        set(&self.report, "export_formats", json!(FORMATS.iter().map(|f| f.0).collect::<Vec<_>>()));
        self.check("exports_anonymized", leaked.is_empty());
        set(&self.report, "profile_during_run", profile_snapshot(&webview_profile_dir()));

        // PDF censurado: uno con capa de texto y los escaneados.
        self.stage("PDF censurado");
        let text_pdf = synthetic_text_pdf(&[
            &format!("Paciente: {}", self.args.sentinel),
            "RUT: 15.234.567-K",
            "Diagnostico: Neumonia adquirida en la comunidad.",
        ]);
        let job = api.start_batch(vec![json!({"name": "texto_sintetico.pdf", "data": b64(&text_pdf)})], json!({"ocr_mode": "off"}));
        let text_state = wait_job(api, &job, Duration::from_secs(120));
        let mut pdf_items = text_state["items"].as_array().cloned().unwrap_or_default();
        pdf_items.extend(items);
        let mut reports = vec![];
        // Los dos modos: reconstruido (predeterminado) y diseño original (proceso aislado).
        let cases = pdf_items.iter().flat_map(|item| ["rebuilt", "original"].map(|mode| (item, mode)));
        for (n, (item, mode)) in cases.enumerate() {
            let target = export_dir.join(format!("censurado_{n}.pdf"));
            let res = api.export_document(&target, &json!({"id": item["id"]}), "pdf", &json!({"pdf_mode": mode}));
            let ok = res["ok"] == json!(true);
            let out = if ok { std::fs::read(&target).unwrap_or_default() } else { vec![] };
            reports.push(json!({
                "mode": mode,
                "privacy_check": res["report"]["privacy_check"],
                "ok": ok,
                "redactions": res["report"]["redactions"].as_u64().unwrap_or(0),
                "unlocated": res["report"]["unlocated"].as_array().map_or(0, Vec::len),
                "sentinel_in_file": contains(&out, &token),
            }));
        }
        let first = reports.first().cloned().unwrap_or(Value::Null);
        self.check(
            "redacted_pdf_text_layer",
            first["ok"] == json!(true) && first["redactions"].as_u64().unwrap_or(0) >= 1 && first["unlocated"] == json!(0),
        );
        self.check(
            "redacted_pdfs_without_sentinel",
            !reports.is_empty() && reports.iter().all(|r| r["ok"] == json!(true) && r["sentinel_in_file"] == json!(false)),
        );
        if read_by_ocr {
            self.check("redacted_pdf_scanned", reports[2..].iter().all(|r| r["redactions"].as_u64().unwrap_or(0) >= 1));
        }
        set(&self.report, "redacted_pdfs", json!(reports));

        self.stage("ventana abierta (muestreo del CI)");
        std::thread::sleep(Duration::from_secs_f64(self.args.hold)); // el CI inspecciona WebView2
        Ok(())
    }

    /// Tras cerrar la ventana y borrar el perfil: comprobaciones finales. Devuelve el código de salida.
    pub fn finish(&self, cleanup_seconds: f64) -> i32 {
        self.stage("cerrada");
        set(&self.report, "profile_cleanup_seconds", json!((cleanup_seconds * 10.0).round() / 10.0));
        let profile = webview_profile_dir();
        set(&self.report, "profile_after_close", profile_snapshot(&profile));
        self.check("profile_removed_on_close", !profile.exists());
        let token = self.args.sentinel.split_whitespace().last().unwrap_or("").to_string();
        let prefs = prefs_path();
        let keys: Vec<String> = if prefs.exists() { PrefStore::new(Some(prefs.clone())).load().keys().cloned().collect() } else { vec![] };
        set(&self.report, "prefs_keys", json!(keys));
        self.check("prefs_without_sentinel", !(prefs.exists() && contains(&std::fs::read(&prefs).unwrap_or_default(), &token)));
        let r = snapshot(&self.report);
        let ok = r["checks"].as_object().is_some_and(|c| c.values().all(|v| v == &json!(true))) && r.get("error").is_none();
        set(&self.report, "ok", json!(ok));
        write_atomic(&self.path, &snapshot(&self.report));
        if ok {
            0
        } else {
            1
        }
    }
}

pub struct Memory {
    args: MemoryArgs,
    report: Report,
}

impl Memory {
    pub fn start(args: MemoryArgs) -> Self {
        let mut map = Map::new();
        map.insert("stage".into(), json!("esperando la ventana"));
        map.insert("pid".into(), json!(std::process::id()));
        let report = Arc::new(Mutex::new(map));
        watchdog(report.clone(), args.report.clone(), args.deadline);
        let m = Memory { args, report };
        m.write();
        m
    }

    fn write(&self) {
        write_atomic(&self.args.report, &snapshot(&self.report));
    }

    /// Cambia de etapa: el CI mide el árbol de procesos mientras dura cada una.
    fn stage(&self, s: &str, hold: f64) {
        set(&self.report, "stage", json!(s));
        self.write();
        std::thread::sleep(Duration::from_secs_f64(hold));
    }

    pub fn drive(&self, app: &AppHandle, api: &Api) {
        set(&self.report, "low_resources", json!(api.low_resources()));
        set(&self.report, "ocr_engines", json!(api.ocr().available_engines()));
        wait_page(Duration::from_secs(60));
        self.stage("settle", 8.0); // la interfaz termina de cargar y WebView2 se estabiliza
        self.stage("window_open", 3.0);
        let result = (|| -> Result<(), String> {
            let scan = scanned_pdf(&["EPICRISIS", "Paciente: Zxqwerty Memoria Qwmzk", "Hemoglobina 13.1 g/dL"])
                .ok_or("no se pudo crear el PDF escaneado")?;
            let files = (1..=4).map(|n| json!({"name": format!("escaneo_{n}.pdf"), "data": b64(&scan)})).collect();
            set(&self.report, "stage", json!("ocr_peak"));
            self.write();
            let started = Instant::now();
            let job = api.start_batch(files, json!({"ocr_mode": "force", "max_workers": "auto"}));
            let state = wait_job(api, &job, Duration::from_secs(300));
            set(&self.report, "ocr_seconds", json!((started.elapsed().as_secs_f64() * 10.0).round() / 10.0));
            set(&self.report, "ocr_statuses", json!(state["items"].as_array().map(|a| a.iter().map(|i| i["status"].clone()).collect::<Vec<_>>())));
            set(&self.report, "mode", state["mode"].clone());
            set(&self.report, "workers", state["workers"].clone());
            set(&self.report, "isolated", json!(state["items"].as_array().is_some_and(|a| a.iter().all(|i| i["isolated"] == json!(true)))));
            self.stage("after_ocr", 3.0);
            self.stage("reposo", self.args.idle);
            self.stage("idle", 3.0);
            set(&self.report, "idle_seconds", json!(self.args.idle));
            let statuses = state["items"].as_array().cloned().unwrap_or_default();
            set(&self.report, "ok", json!(!statuses.is_empty() && statuses.iter().all(|i| i["status"] == "done")));
            Ok(())
        })();
        if let Err(e) = result {
            set(&self.report, "error", json!(e));
        }
        set(&self.report, "stage", json!("cerrada"));
        self.write();
        match app.get_webview_window("main") {
            Some(w) => close(app, &w),
            None => app.exit(0),
        }
    }

    pub fn exit_code(&self) -> i32 {
        let r = snapshot(&self.report);
        if r["ok"] == json!(true) && r.get("error").is_none() {
            0
        } else {
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contains_finds_utf8_and_utf16() {
        let utf16: Vec<u8> = "xx Qwmzk yy".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        assert!(contains(b"a Qwmzk b", "Qwmzk"));
        assert!(contains(&utf16, "Qwmzk"));
        assert!(!contains(b"a Qwmz b", "Qwmzk"));
        assert!(!contains(b"abc", ""));
    }

    #[test]
    fn snapshot_of_missing_and_present_profile() {
        let dir = std::env::temp_dir().join(format!("anonimize-probe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(profile_snapshot(&dir), json!({"exists": false}));
        std::fs::create_dir_all(dir.join("EBWebView").join("Crashpad")).unwrap();
        let snap = profile_snapshot(&dir);
        assert_eq!((snap["files"].as_u64(), snap["crashpad"].as_bool()), (Some(2), Some(true)));
        assert_eq!(snap["top_level"], json!(["EBWebView"]));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn ui_result_is_ignored_without_probe() {
        // Sin sonda activa, `__probe_ui` no se guarda (y `api` lo trata como método desconocido).
        if UI_RESULT.get().is_none() {
            assert!(!store_ui_result(json!({"ok": true})));
        }
    }
}
