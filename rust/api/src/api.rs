//! Comandos que usa la interfaz React (port de `backend/api.py`), con los mismos nombres,
//! argumentos y respuestas JSON.
//!
//! El trabajo pesado (lectura de PDF y OCR) corre en hilos que consumen una cola de lotes; la
//! interfaz consulta el avance con `get_job`. Con `with_worker`, cada archivo se lee en un
//! proceso aparte (`worker`): si pdfium se cae, la app sigue.

use crate::prefs::{PrefStore, LOW_RESOURCES_KEY};
use crate::worker::{Outcome, RedactJob, Worker, WorkerCommand, CRASHED, HUNG, WORKER_UNAVAILABLE};
use anonimizer_core::detector::Options;
use anonimizer_core::{file_guard, guard, review};
use anonimizer_core::document::Document;
use anonimizer_core::export::{export_bytes, FORMATS};
use anonimizer_core::pipeline::{anonymize_combined, anonymize_document, anonymize_with_redactor};
use anonimizer_ocr::Ocr;
use anonimizer_pdf::extract::{load_bytes, load_text, ExtractionError, OcrMode};
use anonimizer_pdf::rebuild::{rebuild_pdf, PRIVACY_CHECK_FAILED};
use anonimizer_pdf::redact::{redact_pdf, redact_pdfs_combined, Settings, Source, ALLOWED_DPI, DEFAULT_DPI};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const MAX_FILE_BYTES: usize = 80 * 1024 * 1024;
pub const PDF_FORMAT: &str = "pdf";
pub const COMBINED_ID: &str = "combined";
pub const COMBINED_NAME: &str = "documentos_agrupados";
const IDLE_RELEASE: Duration = Duration::from_secs(60);
const LOW_IDLE_RELEASE: Duration = Duration::from_millis(500);
const NER_THRESHOLD: f64 = 0.80;

/// Diálogos y portapapeles de la ventana (Tauri). Sin ventana (pruebas): `NoWindow`.
pub trait Window: Send + Sync {
    fn open_files(&self) -> Vec<String>;
    fn save_file(&self, default_name: &str, label: &str, ext: &str) -> Option<PathBuf>;
    fn pick_folder(&self) -> Option<PathBuf>;
    fn copy_text(&self, text: &str) -> Result<(), String>;
}

pub fn export_formats() -> Vec<(&'static str, &'static str, &'static str)> {
    let mut out = FORMATS.to_vec();
    out.push((PDF_FORMAT, "PDF censurado", ".pdf"));
    out
}

fn format_info(fmt: &str) -> Option<(&'static str, &'static str)> {
    export_formats().into_iter().find(|f| f.0 == fmt).map(|f| (f.1, f.2))
}

fn error(code: &str, detail: &str) -> Value {
    json!({"ok": false, "error": code, "detail": detail})
}

fn new_id() -> String {
    // 12 caracteres hexadecimales únicos en el proceso (no se derivan del contenido).
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let mut x = t ^ n.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (std::process::id() as u64) << 32;
    x ^= x >> 33;
    x = x.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    x ^= x >> 33;
    format!("{:012x}", x & 0xFFFF_FFFF_FFFF)
}

/// `Path(name).stem` sin caracteres inválidos en nombres de archivo de Windows.
pub fn safe_stem(name: Option<&str>, fallback: &str) -> String {
    let base = name.unwrap_or("").rsplit(['/', '\\']).next().unwrap_or("");
    let stem = match base.rfind('.') {
        Some(i) if i > 0 => &base[..i],
        _ => base,
    };
    let mut clean = String::new();
    let mut last_bad = false;
    for c in stem.chars() {
        let bad = matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (c as u32) < 0x20;
        if bad {
            if !last_bad {
                clean.push('_');
            }
        } else {
            clean.push(c);
        }
        last_bad = bad;
    }
    let trimmed: String = clean.trim_matches([' ', '.', '_']).chars().take(120).collect();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed
    }
}

pub fn b64encode(data: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |acc, (i, b)| acc | (*b as u32) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// base64 permisivo como `base64.b64decode` (ignora caracteres ajenos al alfabeto).
pub fn b64decode(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits, mut count) = (0u32, 0u32, 0usize);
    for b in text.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => continue,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        count += 1;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    if count % 4 == 1 {
        return Err("Incorrect padding".into());
    }
    Ok(out)
}

#[derive(Clone)]
struct Item {
    id: String,
    name: String,
    path: Option<String>,
    data: Option<Arc<Vec<u8>>>,
    doc: Option<Arc<Document>>,
    status: &'static str, // queued | processing | done | error | cancelled
    stage: &'static str,  // text | ocr | anonymize
    page: usize,
    pages: usize,
    error: String,
    detail: String,
    result: Option<Value>,
    size: u64,
    worker: Option<u32>,
    isolated: bool, // leído en un proceso aparte
}

impl Item {
    fn new(name: String, path: Option<String>) -> Self {
        Item {
            id: new_id(),
            name,
            path,
            data: None,
            doc: None,
            status: "queued",
            stage: "",
            page: 0,
            pages: 0,
            error: String::new(),
            detail: String::new(),
            result: None,
            size: 1,
            worker: None,
            isolated: false,
        }
    }

    fn public(&self) -> Value {
        json!({"id": self.id, "name": self.name, "status": self.status, "stage": self.stage, "page": self.page,
               "pages": self.pages, "error": self.error, "detail": self.detail, "worker": self.worker,
               "isolated": self.isolated})
    }

    fn fraction(&self) -> f64 {
        match self.status {
            "done" | "error" | "cancelled" => 1.0,
            "processing" if self.pages > 0 => 0.95 * self.page.min(self.pages) as f64 / self.pages as f64,
            _ => 0.0,
        }
    }
}

struct Job {
    item_ids: Vec<String>,
    options: Value,
    workers: usize,
    mode: &'static str, // sequential | parallel
    cancelled: Arc<AtomicBool>,
    done: bool,
    current: Option<String>,
    started: Option<Instant>,
}

#[derive(Default)]
struct State {
    items: HashMap<String, Item>,
    order: Vec<String>,
    jobs: HashMap<String, Job>,
}

impl State {
    fn insert(&mut self, item: Item) {
        if !self.items.contains_key(&item.id) {
            self.order.push(item.id.clone());
        }
        self.items.insert(item.id.clone(), item);
    }
}

enum Msg {
    Job(String),
    Stop,
}

struct Inner {
    state: Mutex<State>,
    prefs: PrefStore,
    force_low: bool,
    window: Option<Box<dyn Window>>,
    ocr: Ocr,
    queue: Mutex<Option<Sender<Msg>>>,
    /// Procesos de extracción: cómo lanzarlos y los que están libres.
    worker: Option<WorkerCommand>,
    idle_workers: Mutex<Vec<Worker>>,
}

enum Extracted {
    Doc(Document),
    Cancelled,
    Failed(String),
}

#[derive(Clone)]
pub struct Api {
    inner: Arc<Inner>,
}

fn read_source(path: Option<&str>, data: Option<&Arc<Vec<u8>>>) -> Result<Arc<Vec<u8>>, String> {
    if let Some(d) = data {
        return Ok(d.clone());
    }
    let path = Path::new(path.ok_or("file_not_found")?);
    let meta = std::fs::metadata(path).map_err(|_| "file_not_found")?;
    if !meta.is_file() {
        return Err("file_not_found".into());
    }
    if meta.len() > MAX_FILE_BYTES as u64 {
        return Err("file_too_large".into());
    }
    std::fs::read(path).map(Arc::new).map_err(|_| "file_not_found".into())
}

fn opt_str<'a>(v: &'a Value, key: &str, default: &'a str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or(default)
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

pub fn cpu_count() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

pub fn default_workers() -> usize {
    cpu_count().saturating_sub(1).clamp(1, 4)
}

/// `max_workers` de las opciones: "auto" (o vacío) = `default_workers()`; un número, entre 1 y
/// los núcleos del equipo (como `parallel.resolve_workers`).
pub fn resolve_workers(requested: Option<&Value>) -> usize {
    let n = match requested {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) if s != "auto" => s.trim().parse::<f64>().ok(),
        _ => None,
    };
    match n {
        Some(n) if n >= 1.0 => (n as usize).min(cpu_count()),
        _ => default_workers(),
    }
}

/// Lotes desde este tamaño total van en paralelo aunque no fuercen OCR (como Python).
pub const PARALLEL_MIN_BYTES: u64 = 1024 * 1024;

/// Hilos de Tesseract por hilo de trabajo: los núcleos se reparten (`ocr_threads_per_worker`).
pub fn ocr_threads_per_worker(workers: usize) -> usize {
    (cpu_count() / workers.max(1)).max(1)
}

impl Api {
    pub fn new(prefs: PrefStore, low_resources: bool, window: Option<Box<dyn Window>>) -> Self {
        Api {
            inner: Arc::new(Inner {
                state: Mutex::new(State::default()),
                prefs,
                force_low: low_resources,
                window,
                ocr: Ocr::new(None),
                queue: Mutex::new(None),
                worker: None,
                idle_workers: Mutex::new(vec![]),
            }),
        }
    }

    /// Lee cada archivo en un proceso aparte lanzado con `cmd` (aísla los fallos de pdfium).
    /// Sólo al crear la API, antes de usarla.
    pub fn with_worker(mut self, cmd: Option<WorkerCommand>) -> Self {
        Arc::get_mut(&mut self.inner).expect("with_worker antes de usar la API").worker = cmd;
        self
    }

    pub fn worker_command(&self) -> Option<&WorkerCommand> {
        self.inner.worker.as_ref()
    }

    /// Cierra los procesos de extracción libres. Devuelve cuántos había.
    pub fn release_workers(&self) -> usize {
        let workers: Vec<Worker> = std::mem::take(&mut *self.inner.idle_workers.lock().unwrap_or_else(|e| e.into_inner()));
        let n = workers.len();
        workers.into_iter().for_each(Worker::kill);
        n
    }

    /// Pids de los procesos de extracción libres (para las pruebas y las sondas).
    pub fn worker_pids(&self) -> Vec<u32> {
        self.inner.idle_workers.lock().unwrap_or_else(|e| e.into_inner()).iter().map(Worker::pid).collect()
    }

    /// Corre `task` en un proceso aparte. None sólo si la app no usa procesos aparte (pruebas,
    /// bibliotecas): entonces se hace aquí. Con procesos configurados nunca se vuelve a leer el
    /// archivo dentro de la app: si no se puede crear el proceso queda `WORKER_UNAVAILABLE`. Si el
    /// proceso muere (o no se pudo crear) se reintenta una vez en uno nuevo.
    fn in_worker<T>(&self, mut task: impl FnMut(Worker) -> (Outcome<T>, Option<Worker>)) -> Option<Outcome<T>> {
        let cmd = self.inner.worker.as_ref()?;
        let mut last = Outcome::Crashed;
        for _ in 0..2 {
            let idle = self.inner.idle_workers.lock().unwrap_or_else(|e| e.into_inner()).pop();
            let worker = match idle.map_or_else(|| Worker::spawn(cmd), Ok) {
                Ok(w) => w,
                Err(_) => {
                    last = Outcome::Done(Err(WORKER_UNAVAILABLE.into()));
                    continue;
                }
            };
            let (outcome, back) = task(worker);
            if let Some(w) = back {
                self.inner.idle_workers.lock().unwrap_or_else(|e| e.into_inner()).push(w);
            }
            match outcome {
                Outcome::Crashed => last = Outcome::Crashed, // otro intento, en un proceso nuevo
                other => return Some(other),
            }
        }
        Some(last)
    }

    fn extract_isolated(
        &self,
        name: &str,
        data: &[u8],
        mode: &str,
        engine: Option<&dyn anonimizer_pdf::OcrEngine>,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(usize, usize, &str) -> bool,
    ) -> Option<Extracted> {
        let outcome = self.in_worker(|w| w.extract(name, data, mode, engine, cancel, progress))?;
        Some(match outcome {
            Outcome::Done(Ok(doc)) => Extracted::Doc(doc),
            Outcome::Done(Err(code)) if code == ExtractionError::Cancelled.to_string() => Extracted::Cancelled,
            Outcome::Done(Err(code)) => Extracted::Failed(code),
            Outcome::Cancelled => Extracted::Cancelled,
            Outcome::Crashed => Extracted::Failed(CRASHED.into()),
            Outcome::Hung => Extracted::Failed(HUNG.into()),
        })
    }

    /// PDF censurado (bytes, informe): en un proceso aparte si se puede, si no aquí.
    fn redact(&self, job: RedactJob, words: Option<&dyn anonimizer_pdf::redact::OcrWords>) -> Result<(Vec<u8>, Value), String> {
        match self.in_worker(|w| w.redact(&job, words)) {
            Some(Outcome::Done(r)) => return r,
            Some(Outcome::Hung) => return Err(HUNG.into()),
            Some(_) => return Err(CRASHED.into()),
            None => {}
        }
        let (opts, settings) = (Options::from_value(job.options), Settings { dpi: job.dpi, labels: job.labels, ocr: words });
        let result = if job.combined {
            let srcs: Vec<Source> = job.sources.iter().map(|(data, doc)| Source { data, doc }).collect();
            redact_pdfs_combined(&srcs, &job.docs, &opts, &settings, None)
        } else {
            let (data, doc) = job.sources.first().ok_or("not_pdf")?;
            redact_pdf(data, doc, &opts, &settings, None)
        };
        result.map(|(pdf, report, _)| (pdf, report))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.inner.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Llamada genérica desde la interfaz: `method` y sus argumentos posicionales.
    pub fn call(&self, method: &str, args: &[Value]) -> Value {
        let arg = |i: usize| args.get(i).cloned().unwrap_or(Value::Null);
        let strs = |v: Value| -> Option<Vec<String>> {
            v.as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect())
        };
        match method {
            "get_prefs" => self.get_prefs(),
            "set_pref" => self.set_pref(arg(0).as_str().unwrap_or(""), &arg(1)),
            "get_app_info" => self.get_app_info(),
            "open_file_dialog" => json!(self.open_file_dialog()),
            "start_batch" => self.start_batch(arg(0).as_array().cloned().unwrap_or_default(), arg(1)),
            "reload_items" => self.reload_items(strs(arg(0)).unwrap_or_default(), arg(1)),
            "get_job" => self.get_job(arg(0).as_str().unwrap_or(""), strs(arg(1)).unwrap_or_default()),
            "cancel_job" => self.cancel_job(arg(0).as_str().unwrap_or("")),
            "remove_items" => self.remove_items(strs(arg(0)).unwrap_or_default()),
            "process_text" => self.process_text(arg(0).as_str().unwrap_or(""), arg(1)),
            "reprocess" => self.reprocess(arg(0), strs(arg(1))),
            "combine_items" => self.combine_items(strs(arg(0)).unwrap_or_default(), arg(1)),
            "export_file" => self.export_file(&arg(0), arg(1).as_str().unwrap_or("md"), &arg(2)),
            "export_batch" => self.export_batch(
                arg(0).as_array().cloned().unwrap_or_default(),
                arg(1).as_str().unwrap_or("md"),
                &arg(2),
                // Nombres genéricos salvo que se pidan los originales (suelen llevar datos).
                args.get(3).is_none_or(|v| v.is_null() || truthy(Some(v))),
            ),
            "copy_to_clipboard" => {
                let document = arg(2);
                self.copy_checked(arg(0).as_str().unwrap_or(""), &arg(1), (!document.is_null()).then_some(&document))
            }
            "review_documents" => self.review_documents(&arg(0).as_array().cloned().unwrap_or_default(), &arg(1)),
            _ => error("unknown_method", method),
        }
    }

    // ------------------------------------------------------------------ preferencias
    pub fn get_prefs(&self) -> Value {
        json!({"ok": true, "prefs": self.inner.prefs.load()})
    }

    pub fn set_pref(&self, key: &str, value: &Value) -> Value {
        match self.inner.prefs.set(key, value) {
            Ok(true) => json!({"ok": true}),
            Ok(false) => error("invalid_pref", ""),
            Err(_) => error("write_error", ""),
        }
    }

    pub fn low_resources(&self) -> bool {
        self.inner.force_low || self.inner.prefs.load().get(LOW_RESOURCES_KEY) == Some(&Value::Bool(true))
    }

    // ------------------------------------------------------------------ info
    pub fn get_app_info(&self) -> Value {
        use anonimizer_core::identifiers::{formatos_por_pais, RULES};
        let ocr = self.inner.ocr.info();
        let regions: Map<String, Value> = RULES.regions.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
        let formats: Map<String, Value> = formatos_por_pais().into_iter().map(|(k, v)| (k, json!(v))).collect();
        json!({
            "version": VERSION,
            "ocr_available": ocr["available"],
            "ocr": ocr,
            "regions": regions,
            "country_formats": formats,
            "export_formats": export_formats().iter().map(|f| f.0).collect::<Vec<_>>(),
            "pdf_dpi": {"allowed": ALLOWED_DPI, "default": DEFAULT_DPI},
            "ner": {"available": false, "models": {}, "threshold": NER_THRESHOLD},
            "cpu_count": cpu_count(),
            "default_workers": default_workers(),
            "low_resources": self.low_resources(),
        })
    }

    pub fn ocr(&self) -> &Ocr {
        &self.inner.ocr
    }

    // ------------------------------------------------------------------ selección de archivos
    pub fn open_file_dialog(&self) -> Vec<String> {
        self.inner.window.as_ref().map(|w| w.open_files()).unwrap_or_default()
    }

    // ------------------------------------------------------------------ lotes
    /// `files`: [{"path": "C:/..."} | {"name": "x.pdf", "data": "<base64 o data URL>"}]
    pub fn start_batch(&self, files: Vec<Value>, options: Value) -> Value {
        let mut items = vec![];
        let mut rejected = HashSet::new();
        for f in &files {
            let path = f.get("path").and_then(Value::as_str).map(String::from);
            let name = f.get("name").and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| {
                let p = path.as_deref().unwrap_or("documento");
                p.rsplit(['/', '\\']).next().unwrap_or(p).to_string()
            });
            let mut item = Item::new(name, path);
            if let Some(data) = f.get("data").filter(|d| !d.is_null()) {
                let text = data.as_str().unwrap_or("");
                let head: String = text.chars().take(100).collect();
                let body = if head.contains(',') { text.split_once(',').map_or(text, |(_, b)| b) } else { text };
                match b64decode(body) {
                    Ok(bytes) => item.data = Some(Arc::new(bytes)),
                    Err(e) => (item.status, item.error, item.detail) = ("error", "read_error".into(), e),
                }
            }
            if item.data.as_ref().is_some_and(|d| d.len() > MAX_FILE_BYTES) {
                (item.status, item.error, item.data) = ("error", "file_too_large".into(), None);
            }
            if item.path.is_none() && item.data.is_none() && item.status != "error" {
                (item.status, item.error) = ("error", "file_not_found".into());
            }
            item.size = match (&item.data, &item.path) {
                (Some(d), _) => d.len() as u64,
                (None, Some(p)) => std::fs::metadata(p).map_or(1, |m| m.len().max(1)),
                _ => 1,
            };
            if item.status == "error" {
                rejected.insert(item.id.clone());
            }
            items.push(item);
        }
        let ids: Vec<String> = items.iter().filter(|i| !rejected.contains(&i.id)).map(|i| i.id.clone()).collect();
        let public: Vec<Value> = items.iter().map(Item::public).collect();
        {
            let mut st = self.state();
            for item in items {
                st.insert(item);
            }
        }
        let job_id = self.enqueue(ids, options);
        json!({"ok": true, "job_id": job_id, "items": public})
    }

    /// Vuelve a extraer (p. ej. tras cambiar el modo de OCR) documentos ya cargados.
    pub fn reload_items(&self, item_ids: Vec<String>, options: Value) -> Value {
        let (ids, public) = {
            let mut st = self.state();
            let ids: Vec<String> = item_ids
                .into_iter()
                .filter(|i| st.items.get(i).is_some_and(|it| it.path.is_some() || it.data.is_some()))
                .collect();
            for i in &ids {
                let it = st.items.get_mut(i).unwrap();
                (it.status, it.stage, it.page) = ("queued", "", 0);
                it.error.clear();
                it.detail.clear();
            }
            let public: Vec<Value> = ids.iter().map(|i| st.items[i].public()).collect();
            (ids, public)
        };
        let job_id = self.enqueue(ids, options);
        json!({"ok": true, "job_id": job_id, "items": public})
    }

    fn enqueue(&self, ids: Vec<String>, options: Value) -> String {
        let options = if options.is_object() { options } else { json!({}) };
        let job_id = new_id();
        let empty = ids.is_empty();
        let workers = if self.low_resources() { 1 } else { resolve_workers(options.get("max_workers")) };
        let job = Job {
            item_ids: ids,
            options,
            workers,
            mode: "sequential",
            cancelled: Arc::new(AtomicBool::new(false)),
            done: empty,
            current: None,
            started: None,
        };
        self.state().jobs.insert(job_id.clone(), job);
        if !empty {
            let mut queue = self.inner.queue.lock().unwrap_or_else(|e| e.into_inner());
            let sender = queue.get_or_insert_with(|| self.spawn_worker());
            if sender.send(Msg::Job(job_id.clone())).is_err() {
                // El hilo terminó (shutdown): se crea otro.
                let fresh = self.spawn_worker();
                let _ = fresh.send(Msg::Job(job_id.clone()));
                *queue = Some(fresh);
            }
        }
        job_id
    }

    fn spawn_worker(&self) -> Sender<Msg> {
        let (tx, rx) = channel::<Msg>();
        let weak = Arc::downgrade(&self.inner);
        std::thread::Builder::new()
            .name("anonymizer-worker".into())
            .spawn(move || {
                let mut idle_pending = false;
                loop {
                    let low = match weak.upgrade() {
                        Some(inner) => Api { inner }.low_resources(),
                        None => return,
                    };
                    let msg = if idle_pending {
                        match rx.recv_timeout(if low { LOW_IDLE_RELEASE } else { IDLE_RELEASE }) {
                            Ok(m) => m,
                            Err(RecvTimeoutError::Timeout) => {
                                idle_pending = false;
                                if let Some(inner) = weak.upgrade() {
                                    let api = Api { inner };
                                    api.inner.ocr.release(); // sin lotes pendientes: se liberan los modelos
                                    api.release_workers(); // y los procesos de extracción
                                }
                                continue;
                            }
                            Err(RecvTimeoutError::Disconnected) => return,
                        }
                    } else {
                        match rx.recv() {
                            Ok(m) => m,
                            Err(_) => return,
                        }
                    };
                    let Msg::Job(job_id) = msg else { return };
                    let Some(inner) = weak.upgrade() else { return };
                    Api { inner }.run_job(&job_id);
                    idle_pending = true;
                }
            })
            .expect("hilo de trabajo");
        tx
    }

    fn use_parallel(&self, workers: usize, ids: &[String], options: &Value) -> bool {
        if workers <= 1 || ids.len() <= 1 {
            return false;
        }
        let total: u64 = {
            let st = self.state();
            ids.iter().filter_map(|i| st.items.get(i)).map(|i| i.size).sum()
        };
        opt_str(options, "parallel", "") == "force" || opt_str(options, "ocr_mode", "auto") == "force" || total >= PARALLEL_MIN_BYTES
    }

    fn run_job(&self, job_id: &str) {
        let (ids, options, cancelled, workers) = {
            let mut st = self.state();
            let Some(job) = st.jobs.get_mut(job_id) else { return };
            job.started = Some(Instant::now());
            (job.item_ids.clone(), job.options.clone(), job.cancelled.clone(), job.workers)
        };
        if self.use_parallel(workers, &ids, &options) {
            // Hilos que toman los archivos en el orden de la cola. pdfium sigue siendo de a uno
            // (candado global), pero el OCR, lo lento, corre a la vez en todos los hilos.
            if let Some(job) = self.state().jobs.get_mut(job_id) {
                job.mode = "parallel";
            }
            let threads = Some(ocr_threads_per_worker(workers));
            // Una sola sesión de RapidOCR compartida, con todos los núcleos: una por hilo casi no
            // ganaba tiempo y sumaba ~550 MB cada una (ver docs/rust-notas.md).
            self.inner.ocr.configure_rapid(1, None);
            let next = std::sync::atomic::AtomicUsize::new(0);
            std::thread::scope(|scope| {
                for worker in 1..=workers.min(ids.len()) {
                    let (ids, next, options, cancelled) = (&ids, &next, &options, &cancelled);
                    std::thread::Builder::new()
                        .name(format!("anonymizer-worker-{worker}"))
                        .spawn_scoped(scope, move || loop {
                            let Some(item_id) = ids.get(next.fetch_add(1, Ordering::Relaxed)) else { return };
                            self.process_isolated(None, item_id, options, cancelled, worker as u32, threads);
                        })
                        .expect("hilo de trabajo");
                }
            });
        } else {
            self.inner.ocr.configure_rapid(1, None);
            for item_id in &ids {
                self.process_isolated(Some(job_id), item_id, &options, &cancelled, 1, None);
            }
        }
        let mut st = self.state();
        if let Some(job) = st.jobs.get_mut(job_id) {
            job.current = None;
            job.done = true;
        }
    }

    /// Un archivo del lote. Un pánico (error inesperado) marca sólo ese archivo, no el lote.
    fn process_isolated(
        &self,
        current_of: Option<&str>,
        item_id: &str,
        options: &Value,
        cancelled: &AtomicBool,
        worker: u32,
        threads: Option<usize>,
    ) {
        let run = std::panic::AssertUnwindSafe(|| self.process_item(current_of, item_id, options, cancelled, worker, threads));
        if std::panic::catch_unwind(run).is_err() {
            self.fail(item_id, "process_error");
        }
    }

    fn process_item(
        &self,
        current_of: Option<&str>,
        item_id: &str,
        options: &Value,
        cancelled: &AtomicBool,
        worker: u32,
        threads: Option<usize>,
    ) {
        let (name, path, data) = {
            let mut st = self.state();
            let Some(item) = st.items.get_mut(item_id) else { return };
            if cancelled.load(Ordering::Relaxed) {
                item.status = "cancelled";
                return;
            }
            (item.status, item.stage, item.page, item.worker) = ("processing", "text", 0, Some(worker));
            let snapshot = (item.name.clone(), item.path.clone(), item.data.clone());
            if let Some(job) = current_of.and_then(|j| st.jobs.get_mut(j)) {
                job.current = Some(item_id.to_string());
            }
            snapshot
        };
        let data = match read_source(path.as_deref(), data.as_ref()) {
            Ok(d) => d,
            Err(code) => return self.fail(item_id, &code),
        };
        if let Some(item) = self.state().items.get_mut(item_id) {
            item.data = Some(data.clone());
        }
        let mode = OcrMode::parse(opt_str(options, "ocr_mode", "auto"));
        let engine = self.inner.ocr.engine_with_threads(Some(opt_str(options, "ocr_engine", "auto")), threads);
        let mut progress = |page: usize, total: usize, stage: &str| -> bool {
            if cancelled.load(Ordering::Relaxed) {
                return false; // se abandona el documento en la página actual
            }
            if let Some(item) = self.state().items.get_mut(item_id) {
                (item.page, item.pages) = (page, total);
                item.stage = if stage == "ocr" { "ocr" } else { "text" };
            }
            true
        };
        let engine = engine.as_ref().map(|e| e as &dyn anonimizer_pdf::OcrEngine);
        let mode_name = opt_str(options, "ocr_mode", "auto");
        let result = match self.extract_isolated(&name, &data, mode_name, engine, cancelled, &mut progress) {
            Some(r) => {
                if let Some(item) = self.state().items.get_mut(item_id) {
                    item.isolated = true;
                }
                r
            }
            None => match load_bytes(&name, &data, mode, engine, Some(&mut progress)) {
                Ok(doc) => Extracted::Doc(doc),
                Err(ExtractionError::Cancelled) => Extracted::Cancelled,
                Err(e) => Extracted::Failed(e.to_string()),
            },
        };
        match result {
            Extracted::Doc(doc) => self.finish(item_id, doc, options),
            Extracted::Cancelled => {
                if let Some(item) = self.state().items.get_mut(item_id) {
                    item.status = "cancelled";
                }
            }
            Extracted::Failed(code) => self.fail(item_id, &code),
        }
    }

    fn finish(&self, item_id: &str, doc: Document, options: &Value) {
        let name = {
            let mut st = self.state();
            let Some(item) = st.items.get_mut(item_id) else { return };
            item.stage = "anonymize";
            item.name.clone()
        };
        let result = anonymize(&doc, options, item_id, &name);
        if let Some(item) = self.state().items.get_mut(item_id) {
            item.pages = result["pages"].as_u64().unwrap_or(0) as usize;
            item.doc = Some(Arc::new(doc));
            item.result = Some(result);
            item.status = "done";
        }
    }

    fn fail(&self, item_id: &str, code: &str) {
        if let Some(item) = self.state().items.get_mut(item_id) {
            item.status = "error";
            item.error = code.split(':').next().unwrap_or(code).to_string();
            item.detail = code.to_string();
        }
    }

    /// Estado del lote. Incluye el resultado de cada archivo terminado sólo una vez.
    pub fn get_job(&self, job_id: &str, known: Vec<String>) -> Value {
        let known: HashSet<String> = known.into_iter().collect();
        let st = self.state();
        let Some(job) = st.jobs.get(job_id) else { return error("no_job", "") };
        let items: Vec<&Item> = job.item_ids.iter().filter_map(|i| st.items.get(i)).collect();
        let results: Map<String, Value> = items
            .iter()
            .filter(|i| i.status == "done" && !known.contains(&i.id))
            .filter_map(|i| i.result.as_ref().filter(|r| truthy(Some(r))).map(|r| (i.id.clone(), r.clone())))
            .collect();
        let active: Vec<&str> = items.iter().filter(|i| i.status == "processing").map(|i| i.id.as_str()).collect();
        let eta = if job.done { Value::Null } else { eta(job, &items) };
        json!({
            "ok": true,
            "done": job.done,
            "cancelled": job.cancelled.load(Ordering::Relaxed),
            "current": job.current.clone().or_else(|| active.first().map(|s| s.to_string())),
            "active": active,
            "workers": job.workers,
            "mode": job.mode,
            "total": items.len(),
            "completed": items.iter().filter(|i| matches!(i.status, "done" | "error" | "cancelled")).count(),
            "eta_seconds": eta,
            "items": items.iter().map(|i| i.public()).collect::<Vec<_>>(),
            "results": results,
        })
    }

    pub fn cancel_job(&self, job_id: &str) -> Value {
        match self.state().jobs.get(job_id) {
            Some(job) => {
                job.cancelled.store(true, Ordering::Relaxed);
                json!({"ok": true})
            }
            None => error("no_job", ""),
        }
    }

    /// Detiene el hilo de trabajo (al cerrar la aplicación).
    pub fn shutdown(&self) {
        if let Some(tx) = self.inner.queue.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = tx.send(Msg::Stop);
        }
        self.inner.ocr.release();
        self.release_workers();
    }

    /// Texto extraído de un archivo (sin anonimizar). Sólo para las sondas del CI, que lo
    /// revisan en memoria y nunca lo escriben.
    pub fn document_text(&self, item_id: &str) -> Option<String> {
        self.state().items.get(item_id).and_then(|i| i.doc.as_ref().map(|d| d.full_text()))
    }

    pub fn remove_items(&self, item_ids: Vec<String>) -> Value {
        let mut st = self.state();
        for i in &item_ids {
            st.items.remove(i);
        }
        let ids: HashSet<&String> = item_ids.iter().collect();
        st.order.retain(|i| !ids.contains(i));
        json!({"ok": true})
    }

    // ------------------------------------------------------------------ texto pegado
    pub fn process_text(&self, text: &str, options: Value) -> Value {
        if text.trim().is_empty() {
            return error("empty_text", "");
        }
        let mut item = Item::new("texto".into(), None);
        let doc = load_text(text, "texto");
        let result = anonymize(&doc, &options, &item.id, &item.name);
        item.status = "done";
        item.pages = result["pages"].as_u64().unwrap_or(0) as usize;
        item.doc = Some(Arc::new(doc));
        item.result = Some(result.clone());
        let public = item.public();
        self.state().insert(item);
        json!({"ok": true, "item": public, "result": result})
    }

    // ------------------------------------------------------------------ re-anonimizar
    /// Re-anonimiza documentos ya extraídos con nuevas opciones (sin releer los PDF).
    pub fn reprocess(&self, options: Value, item_ids: Option<Vec<String>>) -> Value {
        let targets: Vec<(String, String, Arc<Document>)> = {
            let st = self.state();
            let ids = item_ids.clone().unwrap_or_else(|| st.order.clone());
            ids.iter()
                .filter_map(|i| st.items.get(i))
                .filter_map(|it| it.doc.clone().map(|d| (it.id.clone(), it.name.clone(), d)))
                .collect()
        };
        let mut results = Map::new();
        for (id, name, doc) in targets {
            let result = anonymize(&doc, &options, &id, &name);
            if let Some(item) = self.state().items.get_mut(&id) {
                item.result = Some(result.clone());
            }
            results.insert(id, result);
        }
        if results.is_empty() && item_ids.is_some_and(|i| !i.is_empty()) {
            return error("no_document", "");
        }
        json!({"ok": true, "results": results})
    }

    // ------------------------------------------------------------------ todo junto
    fn combined_docs(&self, item_ids: &[String]) -> (Vec<String>, Vec<Arc<Document>>) {
        let st = self.state();
        let mut seen = HashSet::new();
        let mut ids = vec![];
        let mut docs = vec![];
        for i in item_ids {
            if !seen.insert(i.clone()) {
                continue;
            }
            if let Some(item) = st.items.get(i).filter(|it| it.status == "done") {
                if let Some(doc) = &item.doc {
                    ids.push(i.clone());
                    docs.push(doc.clone());
                }
            }
        }
        (ids, docs)
    }

    /// Anonimiza varios documentos ya procesados como uno solo (vista "todo junto").
    pub fn combine_items(&self, item_ids: Vec<String>, options: Value) -> Value {
        let (ids, docs) = self.combined_docs(&item_ids);
        if docs.is_empty() {
            return error("no_document", "");
        }
        let refs: Vec<&Document> = docs.iter().map(|d| d.as_ref()).collect();
        let (mut result, _) = anonymize_combined(&refs, &Options::from_value(&options));
        result["ok"] = json!(true);
        result["id"] = json!(COMBINED_ID);
        result["ids"] = json!(ids);
        result["file_name"] = json!(COMBINED_NAME);
        json!({"ok": true, "result": result})
    }

    // ------------------------------------------------------------------ exportación
    /// Texto y metadatos a exportar. Si el usuario no editó el resultado, se regenera en el
    /// formato más adecuado (texto para .txt, Markdown para .docx); si lo editó, se respeta.
    fn content(&self, document: &Value, fmt: &str, options: &Value) -> (String, Map<String, Value>) {
        let text = document.get("text").and_then(Value::as_str).unwrap_or("").to_string();
        let meta = document.get("meta").and_then(Value::as_object).cloned().unwrap_or_default();
        if truthy(document.get("edited")) {
            return (text, meta);
        }
        let want = match fmt {
            "txt" => Some("text"),
            "docx" => Some("markdown"),
            _ => None,
        };
        let differs = |want: &str| meta.get("format").and_then(Value::as_str) != Some(want);
        let regen_opts = |want: &str| {
            let mut o = options.as_object().cloned().unwrap_or_default();
            o.insert("output_format".into(), json!(want));
            Options::from_value(&Value::Object(o))
        };
        let merge = |result: Value| {
            let mut out = meta.clone();
            if let Value::Object(r) = result {
                out.extend(r);
            }
            out
        };
        if let Some(ids) = document.get("ids").filter(|v| !v.is_null()) {
            let ids: Vec<String> = ids.as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
            let (_, docs) = self.combined_docs(&ids);
            if let Some(want) = want.filter(|w| !docs.is_empty() && differs(w)) {
                let refs: Vec<&Document> = docs.iter().map(|d| d.as_ref()).collect();
                let (result, _) = anonymize_combined(&refs, &regen_opts(want));
                return (result["text"].as_str().unwrap_or("").to_string(), merge(result));
            }
            return (text, meta);
        }
        let doc = {
            let st = self.state();
            st.items.get(document.get("id").and_then(Value::as_str).unwrap_or("")).and_then(|i| i.doc.clone())
        };
        if let (Some(want), Some(doc)) = (want, doc) {
            if differs(want) {
                let result = anonymize_document(&doc, &regen_opts(want));
                return (result["text"].as_str().unwrap_or("").to_string(), merge(result));
            }
        }
        (text, meta)
    }

    // ------------------------------------------------------------------ revisión (semáforo)
    /// Documentos leídos (en memoria) detrás de un resultado o de la vista «todo junto».
    fn docs_of(&self, document: &Value) -> Vec<Arc<Document>> {
        if Self::is_combined(document) {
            let ids: Vec<String> =
                document["ids"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
            return self.combined_docs(&ids).1;
        }
        let st = self.state();
        st.items.get(document.get("id").and_then(Value::as_str).unwrap_or("")).and_then(|i| i.doc.clone()).into_iter().collect()
    }

    /// Páginas sin verificar que el usuario aceptó. En «todo junto» cada una va ligada a su
    /// documento («<id>#<página>») y se traduce a la etiqueta de la posición actual («2:3»): una
    /// etiqueta por posición no vale, porque al quitar o reordenar documentos señalaría otra página.
    fn accepted_of(&self, document: &Value) -> Vec<String> {
        let raw: Vec<String> = document["accept_incomplete"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|v| v.as_str().map(String::from).unwrap_or_else(|| v.to_string()))
            .collect();
        if !Self::is_combined(document) {
            return raw;
        }
        let wanted: Vec<String> =
            document["ids"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
        let (ids, _) = self.combined_docs(&wanted);
        raw.iter()
            .filter_map(|entry| {
                let (doc_id, page) = entry.rsplit_once('#')?;
                let page: u32 = page.parse().ok()?;
                let n = ids.iter().position(|i| i == doc_id)? + 1;
                Some(review::page_label((ids.len() > 1).then_some(n), page))
            })
            .collect()
    }

    /// Semáforo de cada resultado (`{"id", "text", "ids"?, "accept_incomplete"?}`) sin valores.
    pub fn review_documents(&self, documents: &[Value], options: &Value) -> Value {
        let whitelist = whitelist_of(options);
        let mut reviews = serde_json::Map::new();
        for document in documents {
            let id = document["id"].as_str().map(String::from).unwrap_or_else(|| document["id"].to_string());
            let docs = self.docs_of(document);
            let refs: Vec<&Document> = docs.iter().map(|d| d.as_ref()).collect();
            let source = self.source_text(document);
            let text = document["text"].as_str().unwrap_or("").to_string();
            let accepted = self.accepted_of(document);
            // ante la duda, rojo: nunca verde por un error
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                review::review(&text, source.as_deref(), &refs, &whitelist, &accepted)
            }))
            .unwrap_or_else(|_| json!({"status": review::RED, "alerts": [], "error": true}));
            reviews.insert(id, r);
        }
        json!({"ok": true, "reviews": reviews})
    }

    /// Páginas sin verificar no aceptadas por el usuario en ese documento: no se entrega.
    fn incomplete_blocked(&self, document: &Value) -> Option<Value> {
        let docs = self.docs_of(document);
        let refs: Vec<&Document> = docs.iter().map(|d| d.as_ref()).collect();
        let pending = review::incomplete_error(&refs, &self.accepted_of(document));
        if pending.is_empty() {
            return None;
        }
        let mut out = error("incomplete_pages", "");
        out["pages"] = json!(pending);
        Some(out)
    }

    fn is_combined(document: &Value) -> bool {
        document.get("ids").is_some_and(|v| !v.is_null())
    }

    /// Guarda un resultado. `document`: {"id", "name", "text", "edited", "meta"}.
    pub fn export_file(&self, document: &Value, fmt: &str, options: &Value) -> Value {
        let Some((label, ext)) = format_info(fmt) else { return error("unsupported_format", fmt) };
        let Some(window) = self.inner.window.as_ref() else { return error("no_window", "") };
        let combined = Self::is_combined(document);
        if fmt == PDF_FORMAT
            && !(if combined { !self.combined_pdf_sources(document).is_empty() } else { self.pdf_source(document).is_some() })
        {
            return error("not_pdf", "");
        }
        let name = if combined { COMBINED_NAME } else { GENERIC_NAME };
        let Some(mut target) = window.save_file(&format!("{name}_anonimizado{ext}"), label, ext) else {
            return json!({"ok": false, "cancelled": true});
        };
        let has_ext = target.extension().and_then(|e| e.to_str()).is_some_and(|e| format!(".{}", e.to_lowercase()) == ext);
        if !has_ext {
            let mut s = target.into_os_string();
            s.push(ext);
            target = PathBuf::from(s);
        }
        self.export_document(&target, document, fmt, options)
    }

    /// Escribe un resultado (o el resultado "todo junto", si trae `ids`) en `target`.
    pub fn export_document(&self, target: &Path, document: &Value, fmt: &str, options: &Value) -> Value {
        if let Some(blocked) = self.incomplete_blocked(document) {
            return blocked;
        }
        let combined = Self::is_combined(document);
        if fmt == PDF_FORMAT {
            return if combined {
                self.write_combined_pdf(target, document, options)
            } else {
                self.write_redacted_pdf(target, document, options)
            };
        }
        let (text, mut meta) = self.content(document, fmt, options);
        // Nunca el nombre original.
        meta.insert("name".into(), json!(if combined { COMBINED_NAME } else { GENERIC_NAME }));
        let source = self.source_text(document);
        commit(target, serialize(target, fmt, &text, &Value::Object(meta), options, source.as_deref()))
    }

    /// Exporta varios resultados a una carpeta elegida por el usuario.
    pub fn export_batch(&self, documents: Vec<Value>, fmt: &str, options: &Value, generic_names: bool) -> Value {
        if format_info(fmt).is_none() {
            return error("unsupported_format", fmt);
        }
        let Some(window) = self.inner.window.as_ref() else { return error("no_window", "") };
        let Some(folder) = window.pick_folder() else { return json!({"ok": false, "cancelled": true}) };
        self.export_to_folder(&folder, &documents, fmt, options, generic_names)
    }

    pub fn export_to_folder(&self, folder: &Path, documents: &[Value], fmt: &str, options: &Value, generic_names: bool) -> Value {
        let Some((_, ext)) = format_info(fmt) else { return error("unsupported_format", fmt) };
        let mut written: Vec<String> = vec![];
        let mut used: HashSet<String> = HashSet::new();
        let mut skipped = 0;
        let mut reports = vec![];
        let mut pending: Vec<(PathBuf, Vec<u8>)> = vec![];
        // 1) Todo se genera y se verifica en memoria; si un documento no pasa, no se escribe ninguno.
        for (index, document) in documents.iter().enumerate() {
            if let Some(mut blocked) = self.incomplete_blocked(document) {
                blocked["written"] = json!([]);
                blocked["failed_index"] = json!(index + 1);
                return blocked;
            }
            if fmt == PDF_FORMAT && self.pdf_source(document).is_none() {
                skipped += 1; // texto pegado o .txt: no hay PDF que recrear
                continue;
            }
            // Los nombres originales suelen incluir el nombre del paciente: opción genérica.
            // `generic_names` se mantiene por compatibilidad: el nombre original no se usa nunca.
            let _ = generic_names;
            let stem = format!("{GENERIC_NAME}_{:02}", index + 1);
            let stem = format!("{stem}_anonimizado");
            let (mut candidate, mut n) = (stem.clone(), 2);
            while used.contains(&candidate.to_lowercase()) || folder.join(format!("{candidate}{ext}")).exists() {
                candidate = format!("{stem}_{n}");
                n += 1;
            }
            used.insert(candidate.to_lowercase());
            let target = folder.join(format!("{candidate}{ext}"));
            let res = if fmt == PDF_FORMAT {
                self.redacted_pdf_bytes(&target, document, options).map(|(pdf, report)| {
                    reports.push(report);
                    pdf
                })
            } else {
                let (text, mut meta) = self.content(document, fmt, options);
                meta.insert("name".into(), json!(format!("{candidate}{ext}")));
                let source = self.source_text(document);
                serialize(&target, fmt, &text, &Value::Object(meta), options, source.as_deref()).map(|(data, _)| data)
            };
            match res {
                Ok(data) => pending.push((target, data)),
                Err(mut e) => {
                    e["written"] = json!([]);
                    e["failed_index"] = json!(index + 1);
                    return e;
                }
            }
        }
        // 2) Escritura atómica de cada archivo; ante un error se deshace lo ya escrito.
        for (target, data) in &pending {
            if let Err(e) = atomic_write(target, data) {
                for done in &written {
                    let _ = std::fs::remove_file(done);
                }
                let mut out = error("write_error", &e.to_string());
                out["written"] = json!([]);
                return out;
            }
            written.push(target.to_string_lossy().into_owned());
        }
        let mut out = json!({"ok": true, "folder": folder.to_string_lossy(), "count": written.len(), "written": written});
        if fmt == PDF_FORMAT {
            out["skipped"] = json!(skipped);
            out["report"] = merge_pdf_reports(&reports);
        }
        out
    }

    /// Texto original (sólo en memoria) para que la verificación cruce los nombres del original.
    fn source_text(&self, document: &Value) -> Option<String> {
        if Self::is_combined(document) {
            let ids: Vec<String> =
                document.get("ids").and_then(Value::as_array).into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
            let (_, docs) = self.combined_docs(&ids);
            let text = docs.iter().map(|d| d.full_text()).collect::<Vec<_>>().join("\n");
            return (!text.is_empty()).then_some(text);
        }
        let st = self.state();
        let item = st.items.get(document.get("id").and_then(Value::as_str).unwrap_or(""))?;
        item.doc.as_ref().map(|d| d.full_text())
    }

    // ------------------------------------------------------------------ PDF censurado
    /// Los bytes del PDF original y su documento, si el resultado proviene de un PDF.
    fn pdf_source(&self, document: &Value) -> Option<(Arc<Vec<u8>>, Arc<Document>)> {
        let (path, data, doc) = {
            let st = self.state();
            let item = st.items.get(document.get("id").and_then(Value::as_str).unwrap_or(""))?;
            (item.path.clone(), item.data.clone(), item.doc.clone()?)
        };
        if data.is_none() && path.is_none() {
            return None; // p. ej. texto pegado: no hay PDF original
        }
        let data = read_source(path.as_deref(), data.as_ref()).ok()?;
        data.starts_with(b"%PDF-").then_some((data, doc))
    }

    fn combined_pdf_sources(&self, document: &Value) -> Vec<(Arc<Vec<u8>>, Arc<Document>)> {
        document
            .get("ids")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|id| self.pdf_source(&json!({"id": id})))
            .collect()
    }

    fn pdf_settings(options: &Value) -> (u32, bool) {
        let dpi = options.get("pdf_dpi").and_then(Value::as_f64).map_or(DEFAULT_DPI, |v| v as u32);
        let labels = options.get("pdf_labels").is_none_or(|v| truthy(Some(v)));
        (dpi, labels)
    }

    /// "rebuilt" (predeterminado, privacidad estricta): PDF nuevo con el texto anonimizado;
    /// "original": cada página como imagen con los datos tapados.
    fn rebuilt_mode(options: &Value) -> bool {
        options.get("pdf_mode").and_then(Value::as_str) != Some("original")
    }

    /// PDF reconstruido (no usa pdfium: se genera en este proceso).
    fn rebuilt(docs: &[&Document], options: &Value) -> Result<(Vec<u8>, Value), Value> {
        let opts = Options::from_value(options);
        let (result, mut redactor) =
            if docs.len() == 1 { anonymize_with_redactor(docs[0], &opts) } else { anonymize_combined(docs, &opts) };
        rebuild_pdf(docs, &result, &mut redactor).map_err(|e| error(&e, ""))
    }

    /// Control final del modo "original": un dato detectado que no se ubicó en las páginas podría
    /// seguir visible, así que no se guarda (se sugiere el PDF reconstruido).
    fn blocked(report: &mut Value) -> Option<Value> {
        if report.get("unlocated").and_then(Value::as_array).is_some_and(|u| !u.is_empty()) {
            report["privacy_check"] = json!("failed");
            let mut out = error(PRIVACY_CHECK_FAILED, "");
            out["report"] = report.clone();
            return Some(out);
        }
        report["privacy_check"] = json!("passed");
        report["mode"] = json!("original");
        None
    }

    /// Verificación independiente del PDF final en memoria (Err: bloqueado, con su informe).
    fn guard_pdf(target: &Path, pdf: &[u8], report: &mut Value, rebuilt: bool, source: &str, options: &Value) -> Result<(), Value> {
        let g = verify_output("pdf", pdf, &Value::Null, Some(source), target, &whitelist_of(options), rebuilt);
        report["guard"] = g.clone();
        if g["verdict"] != json!("pass") {
            let mut out = guard_blocked(g);
            report["privacy_check"] = json!("failed");
            out["report"] = report.clone();
            return Err(out);
        }
        Ok(())
    }

    fn redacted_pdf_bytes(&self, target: &Path, document: &Value, options: &Value) -> Result<(Vec<u8>, Value), Value> {
        let Some((data, doc)) = self.pdf_source(document) else { return Err(error("not_pdf", "")) };
        let rebuilt = Self::rebuilt_mode(options);
        let (pdf, mut report) = if rebuilt {
            Self::rebuilt(&[&doc], options)?
        } else {
            let (dpi, labels) = Self::pdf_settings(options);
            let engine = self.inner.ocr.engine(doc.ocr_engine.as_deref());
            let job = RedactJob { combined: false, docs: vec![&doc], sources: vec![(&data, &doc)], options, dpi, labels };
            let (pdf, mut report) = match self.redact(job, engine.as_ref().map(|e| e as &dyn anonimizer_pdf::redact::OcrWords)) {
                Ok(r) => r,
                Err(e) if [CRASHED, HUNG, WORKER_UNAVAILABLE].contains(&e.as_str()) => return Err(error(&e, "")),
                Err(e) => return Err(error("process_error", &e)),
            };
            if let Some(blocked) = Self::blocked(&mut report) {
                return Err(blocked);
            }
            (pdf, report)
        };
        // Las ediciones manuales del texto no se pueden trasladar al PDF: se avisa.
        report["edited_ignored"] = json!(truthy(document.get("edited")));
        Self::guard_pdf(target, &pdf, &mut report, rebuilt, &doc.full_text(), options)?;
        Ok((pdf, report))
    }

    /// Un único PDF censurado con las páginas de todos los PDF agrupados, en orden (en memoria).
    fn combined_pdf_bytes(&self, target: &Path, document: &Value, options: &Value) -> Result<(Vec<u8>, Value), Value> {
        let sources = self.combined_pdf_sources(document);
        let ids: Vec<String> =
            document.get("ids").and_then(Value::as_array).into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
        let (ids, docs) = self.combined_docs(&ids);
        if sources.is_empty() {
            return Err(error("not_pdf", ""));
        }
        let rebuilt = Self::rebuilt_mode(options);
        let (pdf, mut report) = if rebuilt {
            // Incluye también el texto pegado y los .txt del grupo.
            let refs: Vec<&Document> = docs.iter().map(|d| d.as_ref()).collect();
            let (pdf, mut report) = Self::rebuilt(&refs, options)?;
            report["skipped"] = json!(0);
            (pdf, report)
        } else {
            let (dpi, labels) = Self::pdf_settings(options);
            let ocr_name = sources.iter().find_map(|(_, d)| d.ocr_engine.clone());
            let engine = ocr_name.as_deref().and_then(|n| self.inner.ocr.engine(Some(n)));
            let job = RedactJob {
                combined: true,
                docs: docs.iter().map(|d| d.as_ref()).collect(),
                sources: sources.iter().map(|(d, doc)| (d.as_slice(), doc.as_ref())).collect(),
                options,
                dpi,
                labels,
            };
            let (pdf, mut report) = match self.redact(job, engine.as_ref().map(|e| e as &dyn anonimizer_pdf::redact::OcrWords)) {
                Ok(r) => r,
                Err(e) if [CRASHED, HUNG, WORKER_UNAVAILABLE].contains(&e.as_str()) => return Err(error(&e, "")),
                Err(e) => return Err(error("process_error", &e)),
            };
            if let Some(blocked) = Self::blocked(&mut report) {
                return Err(blocked);
            }
            report["skipped"] = json!(ids.len() - sources.len()); // texto pegado o .txt
            (pdf, report)
        };
        report["edited_ignored"] = json!(truthy(document.get("edited")));
        let source = docs.iter().map(|d| d.full_text()).collect::<Vec<_>>().join("\n");
        Self::guard_pdf(target, &pdf, &mut report, rebuilt, &source, options)?;
        Ok((pdf, report))
    }

    fn write_redacted_pdf(&self, target: &Path, document: &Value, options: &Value) -> Value {
        commit(target, self.redacted_pdf_bytes(target, document, options).map(|(pdf, report)| (pdf, json!({"ok": true, "report": report}))))
    }

    fn write_combined_pdf(&self, target: &Path, document: &Value, options: &Value) -> Value {
        commit(target, self.combined_pdf_bytes(target, document, options).map(|(pdf, report)| (pdf, json!({"ok": true, "report": report}))))
    }

    pub fn copy_to_clipboard(&self, text: &str) -> Value {
        self.copy_to_clipboard_with(text, &Value::Null)
    }

    /// El portapapeles también es una salida: la misma verificación, y sólo si pasa se copia.
    /// `copied`: se copió aquí. `approved` sin `copied`: no hay portapapeles nativo y la interfaz puede
    /// copiar ese mismo texto. Bloqueo, alerta pendiente o error: no se copia nada.
    pub fn copy_to_clipboard_with(&self, text: &str, options: &Value) -> Value {
        self.copy_checked(text, options, None)
    }

    /// Como `copy_to_clipboard_with`; con `document` (o `options.document`), tampoco se copia si tiene
    /// páginas sin verificar que el usuario no aceptó, y el texto se cruza con su original.
    pub fn copy_checked(&self, text: &str, options: &Value, document: Option<&Value>) -> Value {
        let document = document.or_else(|| options.get("document").filter(|d| d.is_object()));
        if let Some(blocked) = document.and_then(|d| self.incomplete_blocked(d)) {
            return blocked;
        }
        let source = document.and_then(|d| self.source_text(d));
        let findings = guard::scan(text, source.as_deref(), "clipboard", &whitelist_of(options));
        if guard::verdict(&findings) != "pass" {
            let mut report = guard::summary(&findings);
            report["where"] = json!(["clipboard"]);
            report["alerts"] = json!(findings.iter().map(guard::Finding::public).collect::<Vec<_>>());
            return guard_blocked(report);
        }
        match self.inner.window.as_ref().map(|w| w.copy_text(text)) {
            Some(Ok(())) => json!({"ok": true, "approved": true, "copied": true}),
            Some(Err(e)) if e == "no_clipboard" => json!({"ok": true, "approved": true, "copied": false}),
            Some(Err(e)) => error("clipboard_error", &e),
            None => error("clipboard_error", "no_window"),
        }
    }
}

fn anonymize(doc: &Document, options: &Value, id: &str, name: &str) -> Value {
    let mut result = anonymize_document(doc, &Options::from_value(options));
    result["ok"] = json!(true);
    result["id"] = json!(id);
    result["file_name"] = json!(name);
    result
}

/// Valores ocultados del resultado (valor, marcador). Nunca se registran ni se devuelven.
fn hidden_values(meta: &Value) -> Vec<(String, String)> {
    let mut out = vec![];
    for e in meta.get("entities").and_then(Value::as_array).into_iter().flatten() {
        let label = e.get("placeholder").and_then(Value::as_str).unwrap_or("").to_string();
        for v in e.get("values").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            out.push((v.to_string(), label.clone()));
        }
    }
    out
}

/// Los nombres de archivo originales no se reutilizan nunca (salida, diálogo ni `source_file` del
/// .json): suelen llevar el nombre o el RUT del paciente, y lo que sólo está en el nombre no se puede
/// detectar en el texto. Siempre un nombre genérico.
const GENERIC_NAME: &str = "documento";

/// Texto que de verdad queda en el archivo exportado (el .docx va sin comprimir: su XML sin
/// etiquetas).
fn export_text(fmt: &str, data: &[u8]) -> String {
    let raw = String::from_utf8_lossy(data);
    if fmt != "docx" {
        return raw.into_owned();
    }
    let mut out = String::new();
    let mut in_tag = false;
    for c in raw.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// Control final de una exportación: cuántos valores ocultados siguen en `text` (fuera de la
/// lista de excepciones). Sólo un número: nunca los valores.
pub fn leaked_values(text: &str, meta: &Value, whitelist: &[String]) -> usize {
    let values: Vec<String> = hidden_values(meta).into_iter().map(|(v, _)| v).collect();
    let Some(pattern) = anonimizer_core::normalize::compile_terms(&values) else { return 0 };
    let allowed: Vec<(usize, usize)> = anonimizer_core::normalize::compile_terms(whitelist)
        .map(|re| anonimizer_core::rx::find_all(&re, text).map(|m| (m.start(), m.end())).collect())
        .unwrap_or_default();
    anonimizer_core::rx::find_all(&pattern, text).filter(|m| !allowed.iter().any(|(a, b)| *a <= m.start() && m.end() <= *b)).count()
}

fn whitelist_of(options: &Value) -> Vec<String> {
    options.get("whitelist").and_then(Value::as_array).into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect()
}

/// Escribe sólo un archivo ya verificado: primero en un temporal oculto de la misma carpeta y luego
/// se renombra. Un corte o cierre abrupto no deja un archivo final a medias; si algo falla, el
/// temporal se borra.
pub fn atomic_write(target: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = target.with_file_name(format!(".{name}.{}.partial", new_id()));
    let result = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, target)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Segunda capa (detector independiente + valores ocultados) sobre el archivo final en memoria.
/// Devuelve el informe sin valores; `verdict == "block"` impide escribirlo.
pub fn verify_output(fmt: &str, data: &[u8], meta: &Value, source: Option<&str>, target: &Path, whitelist: &[String], rebuilt: bool) -> Value {
    let filename = target.file_name().map(|n| n.to_string_lossy().into_owned());
    let sections = if fmt == PDF_FORMAT {
        anonimizer_pdf::inspect::pdf_parts(data, rebuilt).map(|p| (p.sections, p.unverified, p.images)).map_err(|e| e.0)
    } else {
        file_guard::text_parts(fmt, data).map(|(s, u)| (s, u, 0))
    };
    let inspection = file_guard::inspect_sections(fmt, sections, source, filename.as_deref(), whitelist, &|_| 0);
    let mut report = inspection.public();
    if fmt != PDF_FORMAT {
        let leaked = leaked_values(&export_text(fmt, data), meta, whitelist);
        report["leaked"] = json!(leaked);
        if leaked > 0 {
            report["verdict"] = json!("block");
        }
    }
    report
}

/// Error de una salida que no se entrega: «privacy_check_failed» (bloqueo) o
/// «privacy_review_required» (alertas pendientes: ocultarlas o conservar ese valor concreto).
pub const REVIEW_REQUIRED: &str = "privacy_review_required";

fn guard_blocked(report: Value) -> Value {
    let code = if report["verdict"] == json!("review") { REVIEW_REQUIRED } else { PRIVACY_CHECK_FAILED };
    let mut out = error(code, "");
    out["guard"] = report;
    out
}

/// Archivo final en memoria y su verificación. Err si no se puede entregar.
fn serialize(target: &Path, fmt: &str, text: &str, meta: &Value, options: &Value, source: Option<&str>) -> Result<(Vec<u8>, Value), Value> {
    let mut meta = meta.clone();
    // Sólo nombres genéricos llegan al archivo.
    let name = meta.get("name").and_then(Value::as_str).unwrap_or("");
    if !meta.is_null() && !(name == COMBINED_NAME || name.starts_with(GENERIC_NAME)) {
        meta["name"] = json!(GENERIC_NAME);
    }
    let data = export_bytes(fmt, text, &meta);
    // Control final: valores ocultados (p. ej. reescritos al editar) y detector independiente.
    let report = verify_output(fmt, &data, &meta, source, target, &whitelist_of(options), true);
    if report["verdict"] != json!("pass") {
        return Err(guard_blocked(report));
    }
    Ok((data, json!({"ok": true, "guard": report})))
}

fn commit(target: &Path, res: Result<(Vec<u8>, Value), Value>) -> Value {
    match res {
        Err(e) => e,
        Ok((data, mut ok)) => match atomic_write(target, &data) {
            Ok(()) => {
                ok["path"] = json!(target.to_string_lossy());
                ok
            }
            Err(e) => error("write_error", &e.to_string()),
        },
    }
}

fn eta(job: &Job, items: &[&Item]) -> Value {
    let Some(started) = job.started else { return Value::Null };
    let elapsed = started.elapsed().as_secs_f64();
    let total: f64 = items.iter().map(|i| i.size as f64).sum();
    let done: f64 = items.iter().map(|i| i.size as f64 * i.fraction()).sum();
    if items.is_empty() || elapsed < 1.0 || done <= 0.0 || total <= 0.0 {
        return Value::Null;
    }
    json!((elapsed * (total - done) / done * 10.0).round() / 10.0)
}

/// Resumen de varios informes de PDF censurado (sin valores, sólo conteos y marcadores).
pub fn merge_pdf_reports(reports: &[Value]) -> Value {
    let sum = |k: &str| reports.iter().map(|r| r.get(k).and_then(Value::as_u64).unwrap_or(0)).sum::<u64>();
    let mut unlocated: Vec<String> = reports
        .iter()
        .flat_map(|r| r.get("unlocated").and_then(Value::as_array).cloned().unwrap_or_default())
        .filter_map(|v| v.as_str().map(String::from))
        .collect();
    unlocated.sort();
    unlocated.dedup();
    json!({
        "pages": sum("pages"),
        "redactions": sum("redactions"),
        "annotations_removed": sum("annotations_removed"),
        "unlocated": unlocated,
        "page_errors": reports.iter().map(|r| r.get("page_errors").and_then(Value::as_array).map_or(0, Vec::len)).sum::<usize>(),
        "edited_ignored": reports.iter().any(|r| truthy(r.get("edited_ignored"))),
        "pages_unverified": reports
            .iter()
            .map(|r| ["pages_without_text", "pages_unverified"].iter().map(|k| r.get(*k).and_then(Value::as_array).map_or(0, Vec::len)).sum::<usize>())
            .sum::<usize>(),
        "manual_review": reports.iter().any(|r| truthy(r.get("manual_review"))),
        "privacy_check": if !reports.is_empty() && reports.iter().all(|r| r.get("privacy_check").and_then(Value::as_str) == Some("passed")) { json!("passed") } else { Value::Null },
        "mode": reports.first().and_then(|r| r.get("mode")).cloned().unwrap_or(Value::Null),
    })
}
