//! `--self-test`: verifica motor, exportadores, lotes, PDF censurado y OCR con datos ficticios,
//! sin abrir la ventana y sin escribir nada salvo el informe opcional (port de `main.self_test`).

use crate::api::{Api, VERSION};
use crate::prefs::PrefStore;
use crate::worker::{WorkerCommand, ABORT_MARKER_ENV, CRASHED};
use anonimizer_core::detector::Options;
use anonimizer_core::export::export_bytes;
use anonimizer_core::identifiers::RULES;
use anonimizer_core::pipeline::anonymize_document;
use anonimizer_pdf::extract::{load_bytes, load_text, OcrMode};
use anonimizer_pdf::redact::{redact_pdf, Settings};
use anonimizer_pdf::writer::synthetic_text_pdf;
use serde_json::{json, Map, Value};
use std::time::{Duration, Instant};

pub const SELF_TEST_TEXT: &str = "Nombre: Juana Prueba Ficticia\nRUT: 11.111.111-1\nFecha de nacimiento: 01/01/1970\n\
La Sra. Ficticia refiere cefalea. Hemoglobina 13.1 g/dL.\n";

fn batch_works() -> bool {
    // Un lote de 3 textos ficticios con 2 hilos de trabajo; preferencias en memoria (sin disco).
    let dir = std::env::temp_dir().join(format!("anonimize-selftest-{}", std::process::id()));
    let api = Api::new(PrefStore::new(Some(dir.join("no-se-escribe.json"))), false, None);
    let data = crate::api::b64encode(SELF_TEST_TEXT.as_bytes());
    let files = (0..3).map(|n| json!({"name": format!("ficticio_{n}.txt"), "data": data})).collect();
    let job = api.start_batch(files, json!({"max_workers": 2, "parallel": "force"}));
    let id = job["job_id"].as_str().unwrap_or("").to_string();
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut state = api.get_job(&id, vec![]);
    while state["done"] != json!(true) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
        state = api.get_job(&id, vec![]);
    }
    api.shutdown();
    let items = state["items"].as_array().cloned().unwrap_or_default();
    let parallel = crate::api::cpu_count() < 2 || state["mode"] == json!("parallel"); // 1 núcleo: secuencial
    state["done"] == json!(true)
        && parallel
        && items.len() == 3
        && items.iter().all(|i| i["status"] == "done")
        && state["results"].as_object().is_some_and(|r| r.values().all(|v| !v["text"].as_str().unwrap_or("Juana").contains("Juana")))
}

/// Procesos de extracción: un PDF se lee en un proceso aparte y otro, que lo hace caerse a
/// propósito, queda con `process_crashed` sin cerrar la app.
fn isolation_works(cmd: &WorkerCommand) -> bool {
    let marker = format!("CAIDA{}", std::process::id());
    let mut cmd = cmd.clone();
    cmd.envs.push((ABORT_MARKER_ENV.into(), marker.clone()));
    let dir = std::env::temp_dir().join(format!("anonimize-selftest-{}", std::process::id()));
    let api = Api::new(PrefStore::new(Some(dir.join("no-se-escribe.json"))), false, None).with_worker(Some(cmd));
    let good = synthetic_text_pdf(&["Nombre: Juana Prueba Ficticia", "Hemoglobina 13.1 g/dL"]);
    let bad = synthetic_text_pdf(&[&marker]);
    let files = vec![
        json!({"name": "bueno.pdf", "data": crate::api::b64encode(&good)}),
        json!({"name": "malo.pdf", "data": crate::api::b64encode(&bad)}),
    ];
    let job = api.start_batch(files, json!({"ocr_mode": "off", "max_workers": 1}));
    let id = job["job_id"].as_str().unwrap_or("").to_string();
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut state = api.get_job(&id, vec![]);
    while state["done"] != json!(true) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
        state = api.get_job(&id, vec![]);
    }
    api.shutdown();
    let items = state["items"].as_array().cloned().unwrap_or_default();
    let field = |n: usize, k: &str| items.get(n).map(|i| i[k].clone()).unwrap_or_default();
    items.len() == 2
        && field(0, "status") == "done"
        && field(0, "isolated") == true
        && field(1, "status") == "error"
        && field(1, "error") == CRASHED
        && state["results"].as_object().is_some_and(|r| r.values().all(|v| !v["text"].as_str().unwrap_or("Juana").contains("Juana")))
}

fn redacted_pdf_works() -> bool {
    let data = synthetic_text_pdf(&["Nombre: Juana Prueba Ficticia", "Hemoglobina 13.1 g/dL"]);
    let Ok(doc) = load_bytes("autoprueba.pdf", &data, OcrMode::Off, None, None) else { return false };
    let settings = Settings { dpi: 150, labels: true, ocr: None };
    let Ok((out, report, _)) = redact_pdf(&data, &doc, &Options::default(), &settings, None) else { return false };
    // La salida es sólo imagen: al releerla no queda texto.
    let no_text = load_bytes("salida.pdf", &out, OcrMode::Off, None, None).is_ok_and(|d| d.full_text().trim().is_empty());
    no_text
        && report["redactions"].as_u64().unwrap_or(0) >= 1
        && report["unlocated"].as_array().is_some_and(Vec::is_empty)
        && !out.windows(8).any(|w| w == b"Ficticia")
}

/// PDF escaneado sintético (sólo imagen, sin capa de texto): la página de `synthetic_text_pdf`
/// pasada a imagen a 200 ppp, sin censurar nada.
pub fn scanned_pdf(lines: &[&str]) -> Option<Vec<u8>> {
    let data = synthetic_text_pdf(lines);
    let doc = load_bytes("texto.pdf", &data, OcrMode::Off, None, None).ok()?;
    let settings = Settings { dpi: 200, labels: false, ocr: None };
    let nothing = Options { only_custom: true, ..Options::default() }; // sin términos: no tapa nada
    redact_pdf(&data, &doc, &nothing, &settings, None).ok().map(|(pdf, _, _)| pdf)
}

/// OCR real, sin conexión, sobre una página escaneada sintética.
fn ocr_works(api: &Api, engine: &str) -> bool {
    let ocr = api.ocr();
    if !ocr.available_engines().contains(&engine) {
        return false;
    }
    let Some(scan) = scanned_pdf(&["Nombre: Juana Prueba", "Hemoglobina 13.1 g/dL"]) else { return false };
    let Some(e) = ocr.engine(Some(engine)) else { return false };
    let Ok(doc) = load_bytes("autoprueba.pdf", &scan, OcrMode::Force, Some(&e), None) else { return false };
    let text = doc.full_text().to_lowercase();
    doc.pages.iter().any(|p| p.ocr) && text.contains("prueba") && text.contains("hemoglobina")
}

/// `frontend_bundled`: lo informa la ventana (la interfaz va incrustada en el ejecutable).
pub fn self_test(api: &Api, expect_ocr: Option<&str>, frontend_bundled: bool) -> Value {
    let mut checks = Map::new();
    let result = anonymize_document(&load_text(SELF_TEST_TEXT, "texto"), &Options::from_value(&json!({"region": "CL"})));
    let text = result["text"].as_str().unwrap_or("");
    checks.insert("anonymize".into(), json!(!text.contains("Juana") && !text.contains("Ficticia") && text.contains("[PACIENTE_1]")));
    checks.insert("clinical_values_kept".into(), json!(text.contains("13.1 g/dL")));
    checks.insert("export_docx".into(), json!(export_bytes("docx", text, &result).starts_with(b"PK")));
    let exported: Value = serde_json::from_slice(&export_bytes("json", text, &result)).unwrap_or_default();
    checks.insert("export_json".into(), json!(exported["replacements"].as_u64().unwrap_or(0) > 0));
    checks.insert("frontend_bundled".into(), json!(frontend_bundled));
    let rut = anonymize_document(&load_text("RUN 12.345.678-5", "x"), &Options::from_value(&json!({"region": "CL"})));
    checks.insert(
        "country_rules".into(),
        json!(RULES.patterns.len() >= 34 && rut["text"].as_str().is_some_and(|t| t.contains("[RUN_CL_1]"))),
    );
    checks.insert("parallel_batch".into(), json!(batch_works())); // mismo nombre que en Python
    checks.insert("redacted_pdf".into(), json!(redacted_pdf_works()));
    if let Some(cmd) = api.worker_command() {
        checks.insert("isolated_extraction".into(), json!(isolation_works(cmd)));
    }
    if let Some(engine) = expect_ocr {
        checks.insert(format!("ocr_{engine}"), json!(ocr_works(api, engine)));
    }
    let ocr = api.ocr();
    json!({
        "ok": checks.values().all(|v| v == &json!(true)),
        "version": VERSION,
        "checks": checks,
        "ocr_engines": ocr.available_engines(),
        "ner": {"available": false},
        "tesseract_cmd": ocr.tesseract_cmd().map(|p| p.to_string_lossy().into_owned()),
    })
}
