//! Comandos de la aplicación (equivalen a tests/test_batch_export.py, test_combined.py y las
//! partes de test_disk_privacy.py y test_redact_pdf.py que tocan la API).

use anonimizer_api::{Api, PrefStore, Window};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const NOTE_A: &str = "Nombre: Juana Prueba Ficticia\nRUT: 11.111.111-1\nLa Sra. Ficticia refiere cefalea. Hemoglobina 13.1 g/dL.\n";
const NOTE_B: &str = "Control: Juana Prueba Ficticia acude acompañada.\nPresión 120/80.\n";

fn b64(data: &[u8]) -> String {
    anonimizer_api::api::b64encode(data)
}


fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("anonimize-api-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[derive(Default)]
struct FakeWindow {
    save_to: Option<PathBuf>,
    folder: Option<PathBuf>,
    saved_names: std::sync::Arc<Mutex<Vec<String>>>,
}

impl Window for FakeWindow {
    fn open_files(&self) -> Vec<String> {
        vec!["/tmp/a.pdf".into()]
    }
    fn save_file(&self, default_name: &str, _label: &str, _ext: &str) -> Option<PathBuf> {
        self.saved_names.lock().unwrap().push(default_name.to_string());
        self.save_to.clone()
    }
    fn pick_folder(&self) -> Option<PathBuf> {
        self.folder.clone()
    }
    fn copy_text(&self, _text: &str) -> Result<(), String> {
        Ok(())
    }
}

fn api_in(dir: &Path, window: Option<FakeWindow>) -> Api {
    Api::new(PrefStore::new(Some(dir.join("prefs.json"))), false, window.map(|w| Box::new(w) as Box<dyn Window>))
}

fn wait(api: &Api, job: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let state = api.get_job(job, vec![]);
        if state["done"] == json!(true) || Instant::now() > deadline {
            return state;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn text_file(name: &str, text: &str) -> Value {
    json!({"name": name, "data": format!("data:text/plain;base64,{}", b64(text.as_bytes()))})
}

fn pdfium_ok() -> bool {
    match anonimizer_pdf::pdfium::lock() {
        Ok(_) => true,
        Err(e) if std::env::var_os("ANONIMIZE_REQUIRE_PDFIUM").is_some() => panic!("{e}"),
        Err(_) => false,
    }
}

#[test]
fn batch_runs_in_background_and_sends_each_result_once() {
    let dir = temp_dir("batch");
    let api = api_in(&dir, None);
    let started = api.start_batch(vec![text_file("a.txt", NOTE_A), text_file("b.txt", NOTE_B)], json!({"region": "CL"}));
    assert_eq!(started["ok"], json!(true));
    let job = started["job_id"].as_str().unwrap().to_string();
    let state = wait(&api, &job);
    assert_eq!(state["completed"], json!(2));
    assert!(state["items"].as_array().unwrap().iter().all(|i| i["status"] == "done"));
    let results = state["results"].as_object().unwrap();
    assert_eq!(results.len(), 2);
    // Cada archivo se anonimiza por separado (la nota B sola no tiene etiqueta "Nombre:").
    let first = state["items"][0]["id"].as_str().unwrap();
    let text = results[first]["text"].as_str().unwrap();
    assert!(!text.contains("Juana") && text.contains("[PACIENTE_1]") && text.contains("13.1 g/dL"), "{text}");
    // Lo ya recibido no se repite.
    let known: Vec<String> = results.keys().cloned().collect();
    assert!(api.get_job(&job, known)["results"].as_object().unwrap().is_empty());
    assert_eq!(api.get_job("nope", vec![])["error"], json!("no_job"));
    api.shutdown();
}

#[test]
fn rejected_files_are_reported_without_processing() {
    let dir = temp_dir("rejected");
    let api = api_in(&dir, None);
    let res = api.start_batch(
        vec![json!({"name": "x.txt", "data": "a"}), json!({"name": "sin_datos.txt"}), json!({"path": "/no/existe.pdf"})],
        json!({}),
    );
    let items = res["items"].as_array().unwrap();
    assert_eq!(items[0]["error"], json!("read_error"));
    assert_eq!(items[1]["error"], json!("file_not_found"));
    let state = wait(&api, res["job_id"].as_str().unwrap());
    let third = &state["items"][0];
    assert_eq!((third["status"].as_str(), third["error"].as_str()), (Some("error"), Some("file_not_found")));
    let docx = api.start_batch(vec![json!({"name": "x.docx", "data": b64(b"PK")})], json!({}));
    let state = wait(&api, docx["job_id"].as_str().unwrap());
    assert_eq!(state["items"][0]["error"], json!("unsupported"));
    assert_eq!(state["items"][0]["detail"], json!("unsupported:.docx"));
    api.shutdown();
}

#[test]
fn reprocess_uses_cached_documents_and_cancel_marks_the_job() {
    let dir = temp_dir("reprocess");
    let api = api_in(&dir, None);
    let job = api.start_batch(vec![text_file("a.txt", NOTE_A)], json!({}))["job_id"].as_str().unwrap().to_string();
    let state = wait(&api, &job);
    let id = state["items"][0]["id"].as_str().unwrap().to_string();
    let res = api.reprocess(json!({"replacement_style": "generic"}), Some(vec![id.clone()]));
    assert_eq!(res["ok"], json!(true));
    assert!(!res["results"][&id]["text"].as_str().unwrap().contains("Juana"));
    assert_eq!(api.reprocess(json!({}), Some(vec!["nope".into()]))["error"], json!("no_document"));
    assert_eq!(api.cancel_job(&job)["ok"], json!(true));
    assert_eq!(api.get_job(&job, vec![])["cancelled"], json!(true));
    assert_eq!(api.cancel_job("nope")["error"], json!("no_job"));
    api.shutdown();
}

#[test]
fn process_text_and_export_to_folder() {
    let dir = temp_dir("export");
    let out = dir.join("salida");
    std::fs::create_dir_all(&out).unwrap();
    let api = api_in(&dir, None);
    assert_eq!(api.process_text("   ", json!({}))["error"], json!("empty_text"));
    let res = api.process_text(NOTE_A, json!({"region": "CL"}));
    let result = &res["result"];
    let doc = json!({"id": result["id"], "name": "Juana Prueba.txt", "text": result["text"], "edited": false, "meta": result});
    for fmt in ["md", "txt", "json", "docx"] {
        let r = api.export_to_folder(&out, &[doc.clone(), doc.clone()], fmt, &json!({}), false);
        assert_eq!(r["count"], json!(2), "{fmt}");
        let written: Vec<String> = serde_json::from_value(r["written"].clone()).unwrap();
        // El nombre del archivo llevaba el del paciente: nunca se reutiliza.
        assert!(written[0].ends_with(&format!("documento_01_anonimizado.{fmt}")), "{written:?}");
        assert!(written[1].ends_with(&format!("documento_02_anonimizado.{fmt}")));
        assert!(!written.iter().any(|w| w.contains("Juana")));
    }
    // Nombres genéricos: sin el nombre del archivo original (suele llevar el del paciente).
    let out = dir.join("genericos");
    std::fs::create_dir_all(&out).unwrap();
    let r = api.export_to_folder(&out, std::slice::from_ref(&doc), "json", &json!({}), true);
    let path = r["written"][0].as_str().unwrap();
    assert!(path.ends_with("documento_01_anonimizado.json"));
    let json_text = std::fs::read_to_string(path).unwrap();
    assert!(!json_text.contains("Juana") && !json_text.contains("11.111.111"));
    let parsed: Value = serde_json::from_str(&json_text).unwrap();
    assert_eq!(parsed["source_file"], json!("documento_01_anonimizado.json"));
    assert_eq!(api.export_to_folder(&out, std::slice::from_ref(&doc), "exe", &json!({}), false)["error"], json!("unsupported_format"));
    // Sin ventana no hay diálogos.
    assert_eq!(api.export_file(&doc, "md", &json!({}))["error"], json!("no_window"));
    // PDF de un texto pegado: no hay PDF que recrear.
    let r = api.export_to_folder(&out, &[doc], "pdf", &json!({}), false);
    assert_eq!((r["count"].as_u64(), r["skipped"].as_u64()), (Some(0), Some(1)));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn export_file_uses_the_dialog_and_adds_the_extension() {
    let dir = temp_dir("dialog");
    let window = FakeWindow { save_to: Some(dir.join("elegido")), ..Default::default() };
    let api = api_in(&dir, Some(window));
    let res = api.process_text(NOTE_A, json!({}));
    let r = &res["result"];
    let doc = json!({"id": r["id"], "name": "Juana Prueba.txt", "text": r["text"], "meta": r});
    let out = api.export_file(&doc, "md", &json!({}));
    assert_eq!(out["ok"], json!(true));
    assert!(dir.join("elegido.md").is_file());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn combined_view_shares_placeholders_keeps_order_and_uses_a_generic_name() {
    let dir = temp_dir("combined");
    let api = api_in(&dir, None);
    let a = api.process_text(NOTE_A, json!({}))["result"]["id"].as_str().unwrap().to_string();
    let b = api.process_text(NOTE_B, json!({}))["result"]["id"].as_str().unwrap().to_string();
    let res = api.combine_items(vec![b.clone(), "nope".into(), a.clone(), b.clone()], json!({}));
    let result = &res["result"];
    assert_eq!(result["ids"], json!([b, a]));
    assert_eq!(result["id"], json!("combined"));
    let text = result["text"].as_str().unwrap();
    assert!(!text.contains("Juana") && !text.contains("Ficticia"));
    assert_eq!(api.combine_items(vec!["nope".into()], json!({}))["error"], json!("no_document"));
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let doc = json!({"id": "combined", "ids": result["ids"], "name": "x", "text": text, "meta": result});
    let written = api.export_document(&out.join("todo.json"), &doc, "json", &json!({}));
    assert_eq!(written["ok"], json!(true));
    let parsed: Value = serde_json::from_str(&std::fs::read_to_string(out.join("todo.json")).unwrap()).unwrap();
    assert_eq!(parsed["source_file"], json!("documentos_agrupados"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn redacted_pdf_export_single_and_combined() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let dir = temp_dir("pdf");
    let api = api_in(&dir, None);
    let pdf1 = anonimizer_pdf::writer::synthetic_text_pdf(&["Nombre: Juana Prueba Ficticia", "Hemoglobina 13.1 g/dL"]);
    let pdf2 = anonimizer_pdf::writer::synthetic_text_pdf(&["Control de Juana Prueba Ficticia", "Sin novedades"]);
    let files = vec![json!({"name": "uno.pdf", "data": b64(&pdf1)}), json!({"name": "dos.pdf", "data": b64(&pdf2)})];
    let job = api.start_batch(files, json!({"ocr_mode": "off"}))["job_id"].as_str().unwrap().to_string();
    let state = wait(&api, &job);
    let docs: Vec<Value> = state["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            let r = &state["results"][i["id"].as_str().unwrap()];
            json!({"id": i["id"], "name": i["name"], "text": r["text"], "edited": true, "meta": r})
        })
        .collect();
    assert!(docs[0]["text"].as_str().unwrap().contains("[PACIENTE_1]"));
    let r = api.export_to_folder(&dir, &docs, "pdf", &json!({"pdf_dpi": 150, "pdf_mode": "original"}), false);
    assert_eq!(r["count"], json!(2));
    assert_eq!(r["report"]["edited_ignored"], json!(true));
    // Sólo la nota 1 tiene la etiqueta "Nombre:" (como en Python, cada PDF se anonimiza solo).
    assert_eq!(r["report"]["redactions"], json!(1), "{r}");
    let out = std::fs::read(r["written"][0].as_str().unwrap()).unwrap();
    assert!(out.starts_with(b"%PDF-") && !out.windows(8).any(|w| w == b"Ficticia"));
    let ids: Vec<Value> = docs.iter().map(|d| d["id"].clone()).collect();
    let combined = json!({"id": "combined", "ids": ids, "text": "", "meta": {}});
    let r = api.export_document(&dir.join("todo.pdf"), &combined, "pdf", &json!({"pdf_mode": "original"}));
    assert_eq!(r["report"]["pages"], json!(2));
    assert_eq!(r["report"]["skipped"], json!(0));
    assert_eq!(r["report"]["mode"], json!("original"));

    // Predeterminado: PDF reconstruido con el texto anonimizado, decisiones compartidas.
    let r = api.export_document(&dir.join("nuevo.pdf"), &combined, "pdf", &json!({}));
    assert_eq!(r["ok"], json!(true), "{r}");
    assert_eq!((r["report"]["mode"].clone(), r["report"]["privacy_check"].clone()), (json!("rebuilt"), json!("passed")));
    let out = std::fs::read(dir.join("nuevo.pdf")).unwrap();
    assert!(out.starts_with(b"%PDF-") && !out.windows(8).any(|w| w == b"Ficticia"));
    assert!(!out.windows(5).any(|w| w == b"/Info" || w == b"/XObj"), "sin metadatos ni imágenes");
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("Control de [PACIENTE_1]") && text.contains("Hemoglobina 13.1 g/dL"), "{text}");
    std::fs::create_dir_all(dir.join("x")).unwrap();
    let r = api.export_to_folder(&dir.join("x"), &docs[..1], "pdf", &json!({}), false);
    assert_eq!((r["report"]["mode"].clone(), r["report"]["privacy_check"].clone()), (json!("rebuilt"), json!("passed")), "{r}");
    api.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn prefs_and_app_info() {
    let dir = temp_dir("prefs");
    let api = api_in(&dir, None);
    assert_eq!(api.set_pref("theme", &json!("dark"))["ok"], json!(true));
    assert_eq!(api.set_pref("notes", &json!("Juana"))["error"], json!("invalid_pref"));
    assert_eq!(api.get_prefs()["prefs"], json!({"theme": "dark"}));
    assert_eq!(api.get_app_info()["low_resources"], json!(false));
    api.set_pref("lowResources", &json!(true));
    let info = api.get_app_info();
    assert_eq!(info["low_resources"], json!(true));
    assert_eq!(info["export_formats"], json!(["md", "txt", "docx", "json", "pdf"]));
    assert_eq!(info["pdf_dpi"], json!({"allowed": [150, 200, 300], "default": 200}));
    assert!(info["regions"]["latam"].as_array().unwrap().contains(&json!("CL")));
    assert_eq!(info["country_formats"]["CL"], json!(["RUN/RUT"]));
    assert_eq!(info["ner"]["available"], json!(false));
    assert_eq!(api.call("no_existe", &[])["error"], json!("unknown_method"));
    assert_eq!(api.call("get_prefs", &[])["ok"], json!(true));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn helpers() {
    use anonimizer_api::api::{b64decode, safe_stem};
    assert_eq!(safe_stem(Some("C:\\docs\\Juan: <Pérez>.pdf"), "documento"), "Juan_ _Pérez");
    assert_eq!(safe_stem(Some("..."), "documento"), "documento");
    assert_eq!(safe_stem(None, "x"), "x");
    assert_eq!(b64decode("aG9sYQ==").unwrap(), b"hola");
    assert_eq!(b64decode("aG9s\nYQ").unwrap(), b"hola");
    assert!(b64decode("a").is_err());
}

#[test]
fn self_test_passes() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let dir = temp_dir("selftest");
    let api = api_in(&dir, None);
    let expect = std::env::var("ANONIMIZE_REQUIRE_OCR").ok().map(|_| "tesseract");
    let report = anonimizer_api::selftest::self_test(&api, expect, true);
    assert_eq!(report["ok"], json!(true), "{report}");
    assert!(!dir.join("prefs.json").exists(), "la autoprueba no escribe preferencias");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn resolve_workers_like_python() {
    use anonimizer_api::api::{cpu_count, default_workers, resolve_workers};
    assert_eq!(resolve_workers(None), default_workers());
    assert_eq!(resolve_workers(Some(&json!("auto"))), default_workers());
    assert_eq!(resolve_workers(Some(&json!(0))), default_workers());
    assert_eq!(resolve_workers(Some(&json!("x"))), default_workers());
    assert_eq!(resolve_workers(Some(&json!(1))), 1);
    assert_eq!(resolve_workers(Some(&json!("2"))), 2.min(cpu_count()));
    assert_eq!(resolve_workers(Some(&json!(10_000))), cpu_count());
}

fn pdf_files(n: usize) -> Vec<Value> {
    (1..=n)
        .map(|i| {
            let pdf = anonimizer_pdf::writer::synthetic_text_pdf(&[
                &format!("Nombre: {} Prueba Ficticia", ["Juana", "Marta", "Rosa", "Elena", "Clara"][(i - 1) % 5]),
                &format!("Hemoglobina 1{i}.1 g/dL"),
            ]);
            json!({"name": format!("doc_{i}.pdf"), "data": b64(&pdf)})
        })
        .collect()
}

fn texts(state: &Value) -> Vec<String> {
    state["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| state["results"][i["id"].as_str().unwrap()]["text"].as_str().unwrap_or("").to_string())
        .collect()
}

#[test]
fn parallel_and_sequential_give_identical_results_in_queue_order() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let dir = temp_dir("parallel");
    let api = api_in(&dir, None);
    let par = api.start_batch(pdf_files(5), json!({"ocr_mode": "off", "parallel": "force", "max_workers": 3}));
    let par = wait(&api, par["job_id"].as_str().unwrap());
    let seq = api.start_batch(pdf_files(5), json!({"ocr_mode": "off", "max_workers": 1}));
    let seq = wait(&api, seq["job_id"].as_str().unwrap());
    let expected_workers = 3.min(anonimizer_api::api::cpu_count());
    if expected_workers > 1 {
        assert_eq!(par["mode"], json!("parallel"), "{par}");
    }
    assert_eq!(par["workers"], json!(expected_workers));
    assert_eq!((seq["mode"].as_str(), seq["workers"].as_u64()), (Some("sequential"), Some(1)));
    assert_eq!(texts(&par), texts(&seq));
    assert!(texts(&par).iter().all(|t| t.contains("[PACIENTE_1]") && !t.contains("Ficticia")));
    let names: Vec<&str> = par["items"].as_array().unwrap().iter().map(|i| i["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["doc_1.pdf", "doc_2.pdf", "doc_3.pdf", "doc_4.pdf", "doc_5.pdf"]);
    let workers: Vec<u64> = par["items"].as_array().unwrap().iter().map(|i| i["worker"].as_u64().unwrap()).collect();
    assert!(workers.iter().all(|w| (1..=expected_workers as u64).contains(w)), "{workers:?}");
    api.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn small_text_batches_and_low_resources_stay_sequential() {
    let dir = temp_dir("seqrules");
    let api = api_in(&dir, None);
    let job = api.start_batch(vec![text_file("a.txt", NOTE_A), text_file("b.txt", NOTE_B)], json!({"max_workers": 4}));
    let state = wait(&api, job["job_id"].as_str().unwrap());
    assert_eq!(state["mode"], json!("sequential")); // pocos bytes y sin OCR forzado
    api.set_pref("lowResources", &json!(true));
    let job = api.start_batch(vec![text_file("a.txt", NOTE_A), text_file("b.txt", NOTE_B)], json!({"parallel": "force"}));
    let state = wait(&api, job["job_id"].as_str().unwrap());
    assert_eq!((state["mode"].as_str(), state["workers"].as_u64()), (Some("sequential"), Some(1)));
    api.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn cancel_stops_a_parallel_batch() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let dir = temp_dir("pcancel");
    let api = api_in(&dir, None);
    let job = api.start_batch(pdf_files(12), json!({"ocr_mode": "off", "parallel": "force", "max_workers": 2}));
    let id = job["job_id"].as_str().unwrap();
    api.cancel_job(id);
    let state = wait(&api, id);
    assert_eq!(state["done"], json!(true));
    let statuses: Vec<&str> = state["items"].as_array().unwrap().iter().map(|i| i["status"].as_str().unwrap()).collect();
    assert!(statuses.iter().all(|s| *s == "done" || *s == "cancelled"), "{statuses:?}");
    assert!(statuses.contains(&"cancelled"), "{statuses:?}");
    api.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn parallel_ocr_batch_uses_several_workers() {
    if !pdfium_ok() || anonimizer_api::api::cpu_count() < 3 {
        return eprintln!("pdfium o núcleos insuficientes: prueba omitida");
    }
    let dir = temp_dir("pocr");
    let api = api_in(&dir, None);
    if api.ocr().available_engines().is_empty() {
        assert!(std::env::var_os("ANONIMIZE_REQUIRE_OCR").is_none(), "se exige OCR y no hay motor");
        return eprintln!("sin motor de OCR: prueba omitida");
    }
    let scan = anonimizer_api::selftest::scanned_pdf(&["Nombre: Juana Prueba", "Hemoglobina 13.1 g/dL"]).unwrap();
    let files = (1..=4).map(|n| json!({"name": format!("escaneo_{n}.pdf"), "data": b64(&scan)})).collect();
    let job = api.start_batch(files, json!({"ocr_mode": "force", "max_workers": 2}));
    let id = job["job_id"].as_str().unwrap().to_string();
    let mut max_active = 0;
    let deadline = Instant::now() + Duration::from_secs(300);
    let state = loop {
        let s = api.get_job(&id, vec![]);
        max_active = max_active.max(s["active"].as_array().map_or(0, Vec::len));
        if s["done"] == json!(true) || Instant::now() > deadline {
            break s;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(state["mode"], json!("parallel")); // OCR forzado: en paralelo
    assert!(texts(&state).iter().all(|t| t.to_lowercase().contains("hemoglobina") && !t.contains("Juana")));
    assert_eq!(max_active, 2, "se esperaban 2 archivos a la vez");
    api.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(feature = "rapidocr")]
#[test]
fn parallel_rapidocr_shares_one_session() {
    if !pdfium_ok() || anonimizer_api::api::cpu_count() < 3 {
        return eprintln!("pdfium o núcleos insuficientes: prueba omitida");
    }
    let dir = temp_dir("prapid");
    let api = api_in(&dir, None);
    if !api.ocr().available_engines().contains(&"rapidocr") {
        assert!(std::env::var_os("ANONIMIZE_REQUIRE_OCR").is_none(), "se exige OCR y no hay RapidOCR");
        return eprintln!("sin RapidOCR: prueba omitida");
    }
    let scan = anonimizer_api::selftest::scanned_pdf(&["Nombre: Juana Prueba", "Hemoglobina 13.1 g/dL"]).unwrap();
    let files = |n: usize| (1..=n).map(|i| json!({"name": format!("r{i}.pdf"), "data": b64(&scan)})).collect();
    let opts = |w: usize| json!({"ocr_mode": "force", "ocr_engine": "rapidocr", "max_workers": w});
    let par = api.start_batch(files(4), opts(2));
    let par = wait(&api, par["job_id"].as_str().unwrap());
    assert_eq!(par["mode"], json!("parallel"));
    assert_eq!(api.ocr().rapid_sessions(), (1, 1), "una sola sesión compartida, devuelta");
    let seq = api.start_batch(files(2), opts(1));
    let seq = wait(&api, seq["job_id"].as_str().unwrap());
    assert_eq!(api.ocr().rapid_sessions(), (1, 1), "secuencial: una sola sesión");
    assert!(texts(&par).iter().all(|t| *t == texts(&seq)[0] && !t.contains("Juana")));
    assert!(api.ocr().release());
    assert_eq!(api.ocr().rapid_sessions(), (0, 0));
    api.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn text_exports_hide_the_file_name_and_block_restored_values() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let dir = temp_dir("export-check");
    let api = api_in(&dir, None);
    let pdf = anonimizer_pdf::writer::synthetic_text_pdf(&["Nombre: Juana Prueba Ficticia", "Hemoglobina 13.1 g/dL"]);
    let name = "Ficticia_epicrisis.pdf";
    let job = api.start_batch(vec![json!({"name": name, "data": b64(&pdf)})], json!({"ocr_mode": "off"}))["job_id"]
        .as_str()
        .unwrap()
        .to_string();
    let state = wait(&api, &job);
    let id = state["items"][0]["id"].clone();
    let result = state["results"][id.as_str().unwrap()].clone();
    let doc = json!({"id": id, "name": name, "text": result["text"], "edited": false, "meta": result});
    for fmt in ["md", "txt", "json", "docx"] {
        // Control negativo: el nombre del archivo trae el apellido.
        assert!(name.contains("Ficticia"));
        let target = dir.join(format!("x.{fmt}"));
        let r = api.export_document(&target, &doc, fmt, &json!({}));
        assert_eq!(r["ok"], json!(true), "{r}");
        let out = std::fs::read(&target).unwrap();
        assert!(!out.windows(8).any(|w| w == b"Ficticia"), "{fmt}");
        let folder = dir.join(format!("carpeta_{fmt}"));
        std::fs::create_dir_all(&folder).unwrap();
        let r = api.export_to_folder(&folder, std::slice::from_ref(&doc), fmt, &json!({}), false);
        let path = r["written"][0].as_str().unwrap().to_string();
        assert!(path.ends_with(&format!("documento_01_anonimizado.{fmt}")), "{path}");
        assert!(!path.contains("Ficticia"), "{path}");
        // Una edición que vuelve a escribir el dato no se guarda (salvo en la lista de excepciones).
        let text = format!("{}\nNota: control de Juana Prueba Ficticia.", result["text"].as_str().unwrap());
        let edited = json!({"id": doc["id"], "name": "a.pdf", "text": text, "edited": true, "meta": result});
        let target = dir.join(format!("editado.{fmt}"));
        let r = api.export_document(&target, &edited, fmt, &json!({}));
        assert_eq!(r["error"], json!("privacy_check_failed"), "{fmt} {r}");
        assert!(!target.exists() && !r.to_string().contains("Ficticia"));
        let r = api.export_document(&target, &edited, fmt, &json!({"whitelist": ["Juana Prueba Ficticia"]}));
        assert_eq!(r["ok"], json!(true), "{r}");
    }
    api.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

/// Letras y dígitos en minúsculas: busca el dato con cualquier separador.
fn flat(text: &str) -> String {
    text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

#[test]
fn original_file_names_never_reach_the_output() {
    // Revisión de Codex (cf6d115, bf0feb3): RUT con separadores variados, sin dígito verificador,
    // otro RUT y otro apellido que sólo están en el nombre. Lo que sólo está en el nombre no se puede
    // detectar: el nombre original no se usa nunca (carpeta, diálogo ni contenido del archivo).
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let dir = temp_dir("names");
    let names = std::sync::Arc::new(Mutex::new(vec![]));
    let window = FakeWindow { save_to: Some(dir.join("saved")), saved_names: names.clone(), ..Default::default() };
    let api = api_in(&dir, Some(window));
    let pdf = anonimizer_pdf::writer::synthetic_text_pdf(&["Nombre: Juana Prueba Ficticia", "RUT: 15.234.567-K", "Hemoglobina 13.1 g/dL"]);
    let cases = [
        "15.234.567-K_epicrisis.pdf",
        "epicrisis 15234567K.pdf",
        "15234567_epicrisis.pdf",
        "12.345.678-5_epicrisis.pdf",
        "Ficticia-epicrisis.pdf",
        "Qorbandel Wixtrum epicrisis.pdf",
    ];
    let leaks = |t: &str| ["15234567", "12345678", "ficticia", "qorbandel", "wixtrum"].iter().any(|s| flat(t).contains(s));
    for (n, name) in cases.iter().enumerate() {
        assert!(leaks(name), "control: el nombre original lo trae");
        let job = api.start_batch(vec![json!({"name": name, "data": b64(&pdf)})], json!({"ocr_mode": "off", "region": "CL"}))["job_id"]
            .as_str()
            .unwrap()
            .to_string();
        let state = wait(&api, &job);
        let id = state["items"][0]["id"].clone();
        let result = state["results"][id.as_str().unwrap()].clone();
        let doc = json!({"id": id, "name": name, "text": result["text"], "edited": false, "meta": result});
        for fmt in ["md", "txt", "json", "docx", "pdf"] {
            for generic in [true, false] {
                let folder = dir.join(format!("c{n}_{fmt}_{generic}"));
                std::fs::create_dir_all(&folder).unwrap();
                let r = api.export_to_folder(&folder, std::slice::from_ref(&doc), fmt, &json!({"region": "CL"}), generic);
                let path = r["written"][0].as_str().unwrap_or("").to_string();
                assert!(path.ends_with(&format!("documento_01_anonimizado.{fmt}")), "{r}");
                assert!(!leaks(&String::from_utf8_lossy(&std::fs::read(&path).unwrap())), "{fmt} {name}");
            }
            let r = api.export_file(&doc, fmt, &json!({"region": "CL"}));
            assert_eq!(r["ok"], json!(true), "{r}");
            assert_eq!(names.lock().unwrap().last().unwrap(), &format!("documento_anonimizado.{fmt}"));
            let saved = std::fs::read(r["path"].as_str().unwrap()).unwrap();
            assert!(!leaks(&String::from_utf8_lossy(&saved)), "diálogo {fmt} {name}");
        }
    }
    api.shutdown();
    // Por omisión (sin indicarlo), la exportación por lotes usa nombres genéricos.
    let out = dir.join("lote");
    std::fs::create_dir_all(&out).unwrap();
    let api = api_in(&dir, Some(FakeWindow { folder: Some(out.clone()), ..Default::default() }));
    let res = api.process_text("Nombre: Juana Prueba Ficticia", json!({}));
    let doc = json!({"id": res["result"]["id"], "name": "Ficticia.txt", "text": res["result"]["text"], "edited": false, "meta": res["result"]});
    let r = api.call("export_batch", &[json!([doc]), json!("md"), json!({})]);
    assert!(r["written"][0].as_str().unwrap().ends_with("documento_01_anonimizado.md"), "{r}");
    api.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}
