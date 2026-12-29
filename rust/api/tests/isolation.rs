//! Procesos de extracción: mismos resultados que leer en la app, y un proceso que se cae no
//! cierra la app ni afecta a los demás archivos.

use anonimizer_api::api::b64encode as b64;
use anonimizer_api::worker::{WorkerCommand, ABORT_MARKER_ENV, CRASHED};
use anonimizer_api::{Api, PrefStore};
use anonimizer_pdf::writer::synthetic_text_pdf;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const WORKER: &str = env!("CARGO_BIN_EXE_anonimizer-extract-worker");

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("anonimize-iso-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn api(tag: &str, worker: Option<WorkerCommand>) -> Api {
    Api::new(PrefStore::new(Some(temp_dir(tag).join("prefs.json"))), false, None).with_worker(worker)
}

fn worker_cmd() -> WorkerCommand {
    WorkerCommand::new(WORKER)
}

fn pdfium_ok() -> bool {
    match anonimizer_pdf::pdfium::lock() {
        Ok(_) => true,
        Err(e) if std::env::var_os("ANONIMIZE_REQUIRE_PDFIUM").is_some() => panic!("{e}"),
        Err(_) => false,
    }
}

fn run(api: &Api, files: Vec<Value>, options: Value) -> Value {
    let job = api.start_batch(files, options);
    let id = job["job_id"].as_str().unwrap().to_string();
    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        let state = api.get_job(&id, vec![]);
        if state["done"] == json!(true) {
            return state;
        }
        assert!(Instant::now() < deadline, "el lote no terminó");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn pdf(name: &str, lines: &[&str]) -> Value {
    json!({"name": name, "data": b64(&synthetic_text_pdf(lines))})
}

fn field(state: &Value, key: &str) -> Vec<Value> {
    state["items"].as_array().unwrap().iter().map(|i| i[key].clone()).collect()
}

fn texts(state: &Value) -> Vec<String> {
    let ids = field(state, "id");
    ids.iter().map(|id| state["results"][id.as_str().unwrap()]["text"].as_str().unwrap_or("").to_string()).collect()
}

fn files() -> Vec<Value> {
    vec![
        pdf("a.pdf", &["Nombre: Juana Prueba Ficticia", "Hemoglobina 13.1 g/dL"]),
        pdf("b.pdf", &["Nombre: Marta Prueba Ficticia", "Glucosa 90 mg/dL"]),
        json!({"name": "c.txt", "data": b64("Paciente: Rosa Prueba Ficticia\nControl en 3 meses.".as_bytes())}),
        pdf("d.pdf", &["Nombre: Elena Prueba Ficticia", "Creatinina 0.9 mg/dL"]),
    ]
}

#[test]
fn isolated_results_match_in_process_and_idle_workers_are_released() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let plain = api("plain", None);
    let isolated = api("isolated", Some(worker_cmd()));
    let expected = run(&plain, files(), json!({"ocr_mode": "off", "max_workers": 1}));
    for options in [json!({"ocr_mode": "off", "max_workers": 1}), json!({"ocr_mode": "off", "parallel": "force", "max_workers": 2})] {
        let state = run(&isolated, files(), options);
        assert_eq!(texts(&state), texts(&expected));
        assert!(field(&state, "isolated").iter().all(|v| v == &json!(true)), "{state}");
        assert!(field(&expected, "isolated").iter().all(|v| v == &json!(false)));
    }
    assert!(texts(&expected).iter().all(|t| !t.contains("Ficticia")));
    let pids = isolated.worker_pids();
    assert!(!pids.is_empty() && pids.iter().all(|p| *p != std::process::id()), "{pids:?}");
    assert_eq!(isolated.release_workers(), pids.len());
    assert!(isolated.worker_pids().is_empty());
    #[cfg(target_os = "linux")]
    for pid in pids {
        assert!(!std::path::Path::new(&format!("/proc/{pid}")).exists(), "el proceso {pid} sigue vivo");
    }
    plain.shutdown();
    isolated.shutdown();
}

#[test]
fn a_crashing_worker_only_fails_its_own_file() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let mut cmd = worker_cmd();
    cmd.envs.push((ABORT_MARKER_ENV.into(), "CAIDA_DE_PRUEBA".into()));
    let api = api("crash", Some(cmd));
    for options in [json!({"ocr_mode": "off", "max_workers": 1}), json!({"ocr_mode": "off", "parallel": "force", "max_workers": 2})] {
        let mut batch = files();
        batch.insert(1, pdf("malo.pdf", &["CAIDA_DE_PRUEBA"]));
        let state = run(&api, batch, options);
        let status = field(&state, "status");
        assert_eq!(status, ["done", "error", "done", "done", "done"].map(|s| json!(s)), "{state}");
        assert_eq!(field(&state, "error")[1], json!(CRASHED));
        assert!(texts(&state).iter().enumerate().all(|(n, t)| n == 1 || !t.contains("Ficticia")));
    }
    api.shutdown();
}

#[test]
fn without_a_usable_worker_the_app_reads_the_file_itself() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let api = api("fallback", Some(WorkerCommand::new("/no/existe/anonimizer-worker")));
    let state = run(&api, files(), json!({"ocr_mode": "off"}));
    assert!(field(&state, "status").iter().all(|s| s == "done"), "{state}");
    assert!(field(&state, "isolated").iter().all(|v| v == &json!(false)));
    api.shutdown();
}

#[test]
fn cancel_closes_the_running_workers() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let api = api("cancel", Some(worker_cmd()));
    let many: Vec<Value> = (0..20).map(|n| pdf(&format!("{n}.pdf"), &["Nombre: Juana Prueba Ficticia"])).collect();
    let job = api.start_batch(many, json!({"ocr_mode": "off", "parallel": "force", "max_workers": 2}));
    let id = job["job_id"].as_str().unwrap().to_string();
    api.cancel_job(&id);
    let deadline = Instant::now() + Duration::from_secs(120);
    while api.get_job(&id, vec![])["done"] != json!(true) {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    let state = api.get_job(&id, vec![]);
    assert!(field(&state, "status").iter().all(|s| s == "done" || s == "cancelled"), "{state}");
    assert!(field(&state, "status").contains(&json!("cancelled")));
    api.shutdown();
    assert!(api.worker_pids().is_empty());
}

#[test]
fn isolated_ocr_matches_in_process() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let plain = api("ocr-plain", None);
    let isolated = api("ocr-iso", Some(worker_cmd()));
    let engines = plain.ocr().available_engines();
    if engines.is_empty() {
        assert!(std::env::var_os("ANONIMIZE_REQUIRE_OCR").is_none(), "se exige OCR y no hay motor");
        return eprintln!("sin motor de OCR: prueba omitida");
    }
    let scan = anonimizer_api::selftest::scanned_pdf(&["Nombre: Juana Prueba", "Hemoglobina 13.1 g/dL"]).unwrap();
    for engine in engines {
        let batch = || vec![json!({"name": "escaneo.pdf", "data": b64(&scan)}), json!({"name": "escaneo2.pdf", "data": b64(&scan)})];
        let options = json!({"ocr_mode": "force", "ocr_engine": engine, "parallel": "force", "max_workers": 2});
        let a = run(&plain, batch(), options.clone());
        let b = run(&isolated, batch(), options);
        assert_eq!(texts(&a), texts(&b), "{engine}");
        assert!(texts(&b).iter().all(|t| t.to_lowercase().contains("hemoglobina") && !t.contains("Juana")), "{engine}");
        assert!(field(&b, "isolated").iter().all(|v| v == &json!(true)));
    }
    plain.shutdown();
    isolated.shutdown();
}

#[test]
fn the_worker_exits_when_the_app_closes_its_pipe() {
    let mut child = Command::new(WORKER).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    drop(child.stdin.take()); // la app se cerró (o se cayó)
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success(), "{status}");
            break;
        }
        assert!(Instant::now() < deadline, "el proceso de extracción no terminó");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn result_docs(state: &Value) -> Vec<Value> {
    state["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            let r = &state["results"][i["id"].as_str().unwrap()];
            json!({"id": i["id"], "name": i["name"], "text": r["text"], "meta": r})
        })
        .collect()
}

/// Exporta cada documento y el combinado; devuelve (respuesta, bytes) de cada uno.
fn exports(api: &Api, state: &Value, dir: &std::path::Path) -> Vec<(Value, Vec<u8>)> {
    let docs = result_docs(state);
    let ids: Vec<Value> = docs.iter().map(|d| d["id"].clone()).collect();
    let mut all = docs;
    all.push(json!({"id": "combined", "ids": ids, "text": "", "meta": {}}));
    all.iter()
        .enumerate()
        .map(|(n, d)| {
            let target = dir.join(format!("salida_{n}.pdf"));
            let r = api.export_document(&target, d, "pdf", &json!({"pdf_dpi": 150}));
            let bytes = std::fs::read(&target).unwrap_or_default();
            let mut r = r;
            r["path"] = Value::Null;
            (r, bytes)
        })
        .collect()
}

#[test]
fn isolated_redacted_pdfs_are_identical_with_and_without_ocr() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let plain = api("redact-plain", None);
    let isolated = api("redact-iso", Some(worker_cmd()));
    let mut cases = vec![(files().into_iter().filter(|f| f["name"] != "c.txt").collect::<Vec<_>>(), json!({"ocr_mode": "off"}))];
    if let Some(engine) = plain.ocr().available_engines().first() {
        let scan = anonimizer_api::selftest::scanned_pdf(&["Nombre: Juana Prueba", "Hemoglobina 13.1 g/dL"]).unwrap();
        cases.push((vec![json!({"name": "escaneo.pdf", "data": b64(&scan)})], json!({"ocr_mode": "force", "ocr_engine": engine})));
    }
    for (n, (batch, options)) in cases.into_iter().enumerate() {
        let a = run(&plain, batch.clone(), options.clone());
        let b = run(&isolated, batch, options);
        let (da, db) = (temp_dir(&format!("ra{n}")), temp_dir(&format!("rb{n}")));
        let (ea, eb) = (exports(&plain, &a, &da), exports(&isolated, &b, &db));
        assert_eq!(ea.len(), eb.len());
        for ((ra, pa), (rb, pb)) in ea.iter().zip(&eb) {
            assert_eq!(ra["ok"], json!(true), "{ra}");
            assert_eq!(ra, rb);
            assert!(pa.starts_with(b"%PDF-") && pa == pb, "los PDF censurados difieren");
            assert!(!pb.windows(5).any(|w| w == b"Juana"));
        }
        assert!(ea[0].0["report"]["redactions"].as_u64().unwrap() >= 1);
    }
    plain.shutdown();
    isolated.shutdown();
}

#[test]
fn a_crash_while_redacting_only_fails_that_export() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let mut cmd = worker_cmd();
    cmd.envs.push((ABORT_MARKER_ENV.into(), "redact:CAIDA_AL_CENSURAR".into()));
    let api = api("redact-crash", Some(cmd));
    let batch = vec![
        pdf("bueno.pdf", &["Nombre: Juana Prueba Ficticia"]),
        pdf("malo.pdf", &["Nombre: Marta Prueba Ficticia", "CAIDA_AL_CENSURAR"]),
    ];
    let state = run(&api, batch, json!({"ocr_mode": "off"}));
    assert!(field(&state, "status").iter().all(|s| s == "done"), "la lectura no debe caerse: {state}");
    let dir = temp_dir("redact-crash-out");
    let docs = result_docs(&state);
    let bad = api.export_document(&dir.join("malo.pdf"), &docs[1], "pdf", &json!({}));
    assert_eq!((bad["ok"].clone(), bad["error"].clone()), (json!(false), json!(CRASHED)), "{bad}");
    assert!(!dir.join("malo.pdf").exists());
    let good = api.export_document(&dir.join("bueno.pdf"), &docs[0], "pdf", &json!({}));
    assert_eq!(good["ok"], json!(true), "{good}");
    api.shutdown();
}
