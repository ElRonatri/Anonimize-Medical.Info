//! Procesos de extracción: mismos resultados que leer en la app, y un proceso que se cae no
//! cierra la app ni afecta a los demás archivos.

use anonimizer_api::api::b64encode as b64;
use anonimizer_api::worker::{Outcome, Worker, WorkerCommand, ABORT_MARKER_ENV, CRASHED, HANG_MARKER_ENV, HUNG, WORKER_UNAVAILABLE};
use anonimizer_api::{Api, PrefStore};
use anonimizer_pdf::writer::synthetic_text_pdf;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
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
fn without_a_usable_worker_files_fail_instead_of_losing_isolation() {
    // Con procesos aparte configurados, un archivo nunca se lee dentro de la app (revisión de
    // Codex sobre a3a0c79): si el proceso no se puede crear, queda un error claro.
    let api = api("no-worker", Some(WorkerCommand::new("/no/existe/anonimizer-worker")));
    let state = run(&api, files(), json!({"ocr_mode": "off"}));
    assert!(field(&state, "status").iter().all(|s| s == "error"), "{state}");
    assert!(field(&state, "error").iter().all(|e| e == &json!(WORKER_UNAVAILABLE)), "{state}");
    assert!(field(&state, "isolated").iter().all(|v| v == &json!(true)));
    api.shutdown();
}

#[test]
fn if_the_app_cannot_find_its_own_exe_files_fail_isolated() {
    // Revisión de Codex: si `current_exe` falla, la app no debe pasar a leer sin aislamiento.
    let cmd = WorkerCommand::from_exe(Err(std::io::Error::other("sin ruta")));
    let api = api("no-exe", Some(cmd));
    let state = run(&api, files(), json!({"ocr_mode": "off"}));
    assert!(field(&state, "error").iter().all(|e| e == &json!(WORKER_UNAVAILABLE)), "{state}");
    assert!(field(&state, "isolated").iter().all(|v| v == &json!(true)));
    api.shutdown();
}

/// Lanza un lote con un archivo que cuelga el proceso hijo; devuelve (api, id del lote).
fn hung_batch(tag: &str, stall: Duration) -> (Api, String) {
    let mut cmd = worker_cmd();
    cmd.envs.push((HANG_MARKER_ENV.into(), format!("extract:{}", hang_marker(tag))));
    cmd.stall = stall;
    let api = api(tag, Some(cmd));
    let batch = vec![pdf("colgado.pdf", &[&hang_marker(tag)]), pdf("bueno.pdf", &["Nombre: Juana Prueba Ficticia"])];
    let job = api.start_batch(batch, json!({"ocr_mode": "off", "max_workers": 1}));
    let id = job["job_id"].as_str().unwrap().to_string();
    (api, id)
}

fn wait_done(api: &Api, id: &str, limit: Duration) -> Value {
    let deadline = Instant::now() + limit;
    loop {
        let state = api.get_job(id, vec![]);
        if state["done"] == json!(true) {
            return state;
        }
        assert!(Instant::now() < deadline, "el lote no terminó a tiempo: {state}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn hang_marker(tag: &str) -> String {
    format!("COLGADO_{}", tag.replace('-', "_").to_uppercase())
}

/// Hijos vivos (no zombis) de esta prueba: los reconoce por su marca en el entorno, porque las
/// demás pruebas corren a la vez y también tienen hijos.
#[cfg(target_os = "linux")]
fn alive_children(tag: &str) -> usize {
    let mark = format!("{HANG_MARKER_ENV}=extract:{}", hang_marker(tag));
    std::fs::read_dir("/proc")
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| {
            let dir = e.path();
            let alive = std::fs::read_to_string(dir.join("stat"))
                .is_ok_and(|st| st.rsplit_once(") ").is_some_and(|(_, rest)| !rest.starts_with('Z')));
            let env = std::fs::read(dir.join("environ")).unwrap_or_default();
            alive && env.split(|&b| b == 0).any(|v| v == mark.as_bytes())
        })
        .count()
}

#[test]
fn cancel_closes_a_worker_that_does_not_respond() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    // Sin tiempo límite práctico: sólo la cancelación puede cortar la espera.
    let (api, id) = hung_batch("hang-cancel", Duration::from_secs(3600));
    let deadline = Instant::now() + Duration::from_secs(60);
    while api.get_job(&id, vec![])["items"][0]["status"] != json!("processing") {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(300)); // el hijo ya está colgado
    let asked = Instant::now();
    api.cancel_job(&id);
    let state = wait_done(&api, &id, Duration::from_secs(10));
    assert!(asked.elapsed() < Duration::from_secs(5), "la cancelación tardó {:?}", asked.elapsed());
    assert_eq!(field(&state, "status"), [json!("cancelled"), json!("cancelled")], "{state}");
    assert!(api.worker_pids().is_empty(), "el hijo colgado no vuelve a la reserva");
    #[cfg(target_os = "linux")]
    assert_eq!(alive_children("hang-cancel"), 0, "el hijo colgado debe estar cerrado");
    api.shutdown();
}

#[test]
fn a_worker_that_stops_responding_is_closed_and_the_batch_goes_on() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let (api, id) = hung_batch("hang-stall", Duration::from_millis(700));
    let state = wait_done(&api, &id, Duration::from_secs(60));
    assert_eq!(field(&state, "status"), [json!("error"), json!("done")], "{state}");
    assert_eq!(field(&state, "error")[0], json!(HUNG));
    assert!(texts(&state)[1].contains("Nombre:") && !texts(&state)[1].contains("Juana"));
    assert_eq!(api.worker_pids().len(), 1, "sólo vuelve a la reserva el hijo del segundo archivo");
    #[cfg(target_os = "linux")]
    assert_eq!(alive_children("hang-stall"), 1, "el hijo colgado debe estar cerrado");
    api.shutdown();
    #[cfg(target_os = "linux")]
    assert_eq!(alive_children("hang-stall"), 0);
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
    // Los dos modos: diseño original (en el proceso aislado) y reconstruido (sin pdfium).
    let modes = ["original", "rebuilt"];
    all.iter()
        .flat_map(|d| modes.iter().map(move |m| (d, *m)))
        .enumerate()
        .map(|(n, (d, mode))| {
            let target = dir.join(format!("salida_{n}.pdf"));
            let r = api.export_document(&target, d, "pdf", &json!({"pdf_dpi": 150, "pdf_mode": mode}));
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
    let bad = api.export_document(&dir.join("malo.pdf"), &docs[1], "pdf", &json!({"pdf_mode": "original"}));
    assert_eq!((bad["ok"].clone(), bad["error"].clone()), (json!(false), json!(CRASHED)), "{bad}");
    assert!(!dir.join("malo.pdf").exists());
    let good = api.export_document(&dir.join("bueno.pdf"), &docs[0], "pdf", &json!({"pdf_mode": "original"}));
    assert_eq!(good["ok"], json!(true), "{good}");
    api.shutdown();
}

#[test]
fn a_worker_that_hangs_while_redacting_only_fails_that_export() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let mut cmd = worker_cmd();
    cmd.envs.push((HANG_MARKER_ENV.into(), "redact:COLGADO_AL_CENSURAR".into()));
    // Margen para la primera página del PDF bueno en compilación debug.
    cmd.stall = Duration::from_secs(3);
    let api = api("redact-hang", Some(cmd));
    let batch = vec![
        pdf("bueno.pdf", &["Nombre: Juana Prueba Ficticia"]),
        pdf("malo.pdf", &["Nombre: Marta Prueba Ficticia", "COLGADO_AL_CENSURAR"]),
    ];
    let state = run(&api, batch, json!({"ocr_mode": "off"}));
    let dir = temp_dir("redact-hang-out");
    let docs = result_docs(&state);
    let started = Instant::now();
    let bad = api.export_document(&dir.join("malo.pdf"), &docs[1], "pdf", &json!({"pdf_mode": "original"}));
    assert!(started.elapsed() < Duration::from_secs(30));
    assert_eq!((bad["ok"].clone(), bad["error"].clone()), (json!(false), json!(HUNG)), "{bad}");
    assert!(!dir.join("malo.pdf").exists());
    let good = api.export_document(&dir.join("bueno.pdf"), &docs[0], "pdf", &json!({"pdf_mode": "original"}));
    assert_eq!(good["ok"], json!(true), "{good}");
    api.shutdown();
}

/// OCR falso de la app: entra en pánico, o se queda esperando hasta que se cancele.
struct FakeOcr {
    panic: bool,
    stopped: std::sync::atomic::AtomicBool,
}

impl anonimizer_pdf::OcrEngine for FakeOcr {
    fn name(&self) -> &str {
        "falso"
    }
    fn dpi(&self) -> f64 {
        72.0
    }
    fn recognize_lines(&self, _: anonimizer_pdf::redact::Rgb) -> Result<Vec<String>, String> {
        panic!("OCR falso");
    }
    fn recognize_lines_until(&self, image: anonimizer_pdf::redact::Rgb, cancel: &AtomicBool) -> Result<Vec<String>, String> {
        if self.panic {
            return self.recognize_lines(image);
        }
        while !cancel.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(10));
        }
        self.stopped.store(true, Ordering::Relaxed);
        Err("cancelled".into())
    }
}

/// Corre una extracción con OCR forzado en otro hilo y espera su fin, con un límite externo.
fn extract_with(ocr: FakeOcr, cancel_after: Option<Duration>) -> (std::thread::Result<&'static str>, FakeOcr) {
    let scan = anonimizer_api::selftest::scanned_pdf(&["Nombre: Juana Prueba"]).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let cancel = AtomicBool::new(false);
        let result = std::thread::scope(|s| {
            if let Some(after) = cancel_after {
                let cancel = &cancel;
                s.spawn(move || {
                    std::thread::sleep(after);
                    cancel.store(true, Ordering::Relaxed);
                });
            }
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let worker = Worker::spawn(&worker_cmd()).unwrap();
                let (outcome, _) = worker.extract("escaneo.pdf", &scan, "force", Some(&ocr), &cancel, &mut |_, _, _| true);
                match outcome {
                    Outcome::Cancelled => "cancelled",
                    Outcome::Done(_) => "done",
                    Outcome::Crashed => "crashed",
                    Outcome::Hung => "hung",
                }
            }))
        });
        let _ = tx.send((result, ocr));
    });
    rx.recv_timeout(Duration::from_secs(30)).expect("la extracción quedó bloqueada")
}

#[test]
fn a_panicking_ocr_does_not_block_the_request() {
    if !pdfium_ok() {
        return;
    }
    let (result, _) = extract_with(FakeOcr { panic: true, stopped: Default::default() }, None);
    assert!(result.is_err(), "el pánico del OCR debe llegar a quien llamó");
}

#[test]
fn cancel_reaches_an_ocr_that_is_running() {
    if !pdfium_ok() {
        return;
    }
    let start = Instant::now();
    let (result, ocr) = extract_with(FakeOcr { panic: false, stopped: Default::default() }, Some(Duration::from_millis(500)));
    assert_eq!(result.unwrap(), "cancelled");
    assert!(ocr.stopped.load(Ordering::Relaxed), "el OCR debía enterarse de la cancelación");
    assert!(start.elapsed() < Duration::from_secs(10), "tardó {:?}", start.elapsed());
}
