//! Comandos que usa la interfaz React (port de `backend/api.py`), con los mismos nombres,
//! argumentos y respuestas JSON.
//!
//! El trabajo pesado (lectura de PDF y OCR) corre en hilos que consumen una cola de lotes; la
//! interfaz consulta el avance con `get_job`. Con `with_worker`, cada archivo se lee en un
//! proceso aparte (`worker`): si pdfium se cae, la app sigue.

use crate::prefs::{PrefStore, LOW_RESOURCES_KEY};
use crate::worker::{Outcome, RedactJob, Worker, WorkerCommand, CRASHED, HUNG, WORKER_UNAVAILABLE};
use anonimizer_core::detector::Options;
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
            "copy_to_clipboard" => self.copy_to_clipboard(arg(0).as_str().unwrap_or("")),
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
        let meta = document.get("meta").unwrap_or(&Value::Null);
        let name = if combined { Some(COMBINED_NAME.to_string()) } else { document.get("name").and_then(Value::as_str).map(|n| scrub_name(n, meta)) };
        let Some(mut target) = window.save_file(&format!("{}_anonimizado{ext}", safe_stem(name.as_deref(), "documento")), label, ext) else {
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
        let combined = Self::is_combined(document);
        if fmt == PDF_FORMAT {
            return if combined {
                self.write_combined_pdf(target, document, options)
            } else {
                self.write_redacted_pdf(target, document, options)
            };
        }
        let (text, mut meta) = self.content(document, fmt, options);
        if combined {
            meta.insert("name".into(), json!(COMBINED_NAME)); // sin nombres de archivo
        }
        if !meta.contains_key("name") {
            meta.insert("name".into(), document.get("name").cloned().unwrap_or(Value::Null));
        }
        write(target, fmt, &text, &Value::Object(meta), options)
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
        for (index, document) in documents.iter().enumerate() {
            if fmt == PDF_FORMAT && self.pdf_source(document).is_none() {
                skipped += 1; // texto pegado o .txt: no hay PDF que recrear
                continue;
            }
            // Los nombres originales suelen incluir el nombre del paciente: opción genérica.
            let stem = if generic_names {
                format!("documento_{:02}", index + 1)
            } else {
                let name = document.get("name").and_then(Value::as_str).map(|n| scrub_name(n, document.get("meta").unwrap_or(&Value::Null)));
                safe_stem(name.as_deref(), "documento")
            };
            let stem = format!("{stem}_anonimizado");
            let (mut candidate, mut n) = (stem.clone(), 2);
            while used.contains(&candidate.to_lowercase()) || folder.join(format!("{candidate}{ext}")).exists() {
                candidate = format!("{stem}_{n}");
                n += 1;
            }
            used.insert(candidate.to_lowercase());
            let target = folder.join(format!("{candidate}{ext}"));
            let res = if fmt == PDF_FORMAT {
                let res = self.write_redacted_pdf(&target, document, options);
                if res["ok"] == json!(true) {
                    reports.push(res["report"].clone());
                }
                res
            } else {
                let (text, mut meta) = self.content(document, fmt, options);
                let name = if generic_names { json!(format!("{candidate}{ext}")) } else { document.get("name").cloned().unwrap_or(Value::Null) };
                meta.insert("name".into(), name);
                write(&target, fmt, &text, &Value::Object(meta), options)
            };
            if res["ok"] != json!(true) {
                let mut res = res;
                res["written"] = json!(written);
                return res;
            }
            written.push(res["path"].as_str().unwrap_or("").to_string());
        }
        let mut out = json!({"ok": true, "folder": folder.to_string_lossy(), "count": written.len(), "written": written});
        if fmt == PDF_FORMAT {
            out["skipped"] = json!(skipped);
            out["report"] = merge_pdf_reports(&reports);
        }
        out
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

    fn write_redacted_pdf(&self, target: &Path, document: &Value, options: &Value) -> Value {
        let Some((data, doc)) = self.pdf_source(document) else { return error("not_pdf", "") };
        if Self::rebuilt_mode(options) {
            let (pdf, mut report) = match Self::rebuilt(&[&doc], options) {
                Ok(r) => r,
                Err(e) => return e,
            };
            report["edited_ignored"] = json!(truthy(document.get("edited")));
            return match std::fs::write(target, pdf) {
                Ok(()) => json!({"ok": true, "path": target.to_string_lossy(), "report": report}),
                Err(e) => error("write_error", &e.to_string()),
            };
        }
        let (dpi, labels) = Self::pdf_settings(options);
        let engine = self.inner.ocr.engine(doc.ocr_engine.as_deref());
        let job = RedactJob { combined: false, docs: vec![&doc], sources: vec![(&data, &doc)], options, dpi, labels };
        let (pdf, mut report) = match self.redact(job, engine.as_ref().map(|e| e as &dyn anonimizer_pdf::redact::OcrWords)) {
            Ok(r) => r,
            Err(e) if [CRASHED, HUNG, WORKER_UNAVAILABLE].contains(&e.as_str()) => return error(&e, ""),
            Err(e) => return error("process_error", &e),
        };
        if let Some(blocked) = Self::blocked(&mut report) {
            return blocked;
        }
        // Las ediciones manuales del texto no se pueden trasladar al PDF: se avisa.
        report["edited_ignored"] = json!(truthy(document.get("edited")));
        if let Err(e) = std::fs::write(target, pdf) {
            return error("write_error", &e.to_string());
        }
        json!({"ok": true, "path": target.to_string_lossy(), "report": report})
    }

    /// Un único PDF censurado con las páginas de todos los PDF agrupados, en orden.
    fn write_combined_pdf(&self, target: &Path, document: &Value, options: &Value) -> Value {
        let sources = self.combined_pdf_sources(document);
        let ids: Vec<String> =
            document.get("ids").and_then(Value::as_array).into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
        let (ids, docs) = self.combined_docs(&ids);
        if sources.is_empty() {
            return error("not_pdf", "");
        }
        if Self::rebuilt_mode(options) {
            // Incluye también el texto pegado y los .txt del grupo.
            let refs: Vec<&Document> = docs.iter().map(|d| d.as_ref()).collect();
            let (pdf, mut report) = match Self::rebuilt(&refs, options) {
                Ok(r) => r,
                Err(e) => return e,
            };
            report["edited_ignored"] = json!(truthy(document.get("edited")));
            report["skipped"] = json!(0);
            return match std::fs::write(target, pdf) {
                Ok(()) => json!({"ok": true, "path": target.to_string_lossy(), "report": report}),
                Err(e) => error("write_error", &e.to_string()),
            };
        }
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
            Err(e) if [CRASHED, HUNG, WORKER_UNAVAILABLE].contains(&e.as_str()) => return error(&e, ""),
            Err(e) => return error("process_error", &e),
        };
        if let Some(blocked) = Self::blocked(&mut report) {
            return blocked;
        }
        report["edited_ignored"] = json!(truthy(document.get("edited")));
        report["skipped"] = json!(ids.len() - sources.len()); // texto pegado o .txt
        if let Err(e) = std::fs::write(target, pdf) {
            return error("write_error", &e.to_string());
        }
        json!({"ok": true, "path": target.to_string_lossy(), "report": report})
    }

    pub fn copy_to_clipboard(&self, text: &str) -> Value {
        match self.inner.window.as_ref().map(|w| w.copy_text(text)) {
            Some(Ok(())) => json!({"ok": true}),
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

const GENERIC_NAME: &str = "documento";

/// Sólo letras y dígitos, sin tildes ni mayúsculas, con la posición (en bytes) de cada uno en
/// `text`: así "15.234.567-K_epicrisis" contiene "15.234.567-K" aunque cambien los separadores.
fn skeleton(text: &str) -> (Vec<char>, Vec<(usize, usize)>) {
    let (mut chars, mut place) = (vec![], vec![]);
    for (i, c) in text.char_indices() {
        for b in anonimizer_core::normalize::norm(&c.to_string()).chars().filter(|b| b.is_alphanumeric()) {
            chars.push(b);
            place.push((i, i + c.len_utf8()));
        }
    }
    (chars, place)
}

/// (esqueleto, marcador) de cada valor ocultado y de cada palabra de un nombre ocultado (el
/// archivo suele llevar sólo el apellido), del más largo al más corto.
fn name_terms(meta: &Value) -> Vec<(Vec<char>, String)> {
    let mut terms: Vec<(Vec<char>, String)> = vec![];
    for (value, label) in hidden_values(meta) {
        let words: Vec<&str> = value.split_whitespace().collect();
        let mut parts = vec![value.as_str()];
        if words.len() > 1 && words.iter().all(|w| w.chars().all(char::is_alphabetic)) {
            parts.extend(words);
        }
        for part in parts {
            let key = skeleton(part).0;
            if key.len() >= 3 && !terms.iter().any(|(k, _)| *k == key) {
                terms.push((key, label.clone()));
            }
        }
    }
    terms.sort_by_key(|(k, _)| std::cmp::Reverse(k.len()));
    terms
}

fn find(hay: &[char], needle: &[char], from: usize) -> Option<usize> {
    (from..=hay.len().checked_sub(needle.len())?).find(|&i| hay[i..i + needle.len()] == *needle)
}

/// ¿El nombre aún contiene un valor ocultado (con cualquier separador)? Los marcadores no cuentan.
pub fn name_leaks(name: &str, meta: &Value) -> bool {
    let terms = name_terms(meta);
    let mut rest = name.to_string();
    for (_, label) in &terms {
        rest = rest.replace(label.trim_matches(|c| c == '[' || c == ']'), " ");
    }
    let hay = skeleton(&rest).0;
    terms.iter().any(|(k, _)| find(&hay, k, 0).is_some())
}

/// Nombre de archivo sin los valores ocultados (los nombres suelen llevar el del paciente o su
/// RUT): cada aparición, con cualquier separador, se cambia por su marcador sin corchetes, p. ej.
/// "PACIENTE_1_epicrisis.pdf". Si aun así quedara alguno, el nombre pasa a ser genérico.
pub fn scrub_name(name: &str, meta: &Value) -> String {
    let terms = name_terms(meta);
    if terms.is_empty() {
        return name.to_string();
    }
    let path = Path::new(name);
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let suffix = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let (hay, place) = skeleton(&stem);
    let mut taken = vec![false; hay.len()];
    let mut spans: Vec<(usize, usize, String)> = vec![];
    for (key, label) in &terms {
        let mut from = 0;
        while let Some(start) = find(&hay, key, from) {
            let end = start + key.len();
            if !taken[start..end].iter().any(|t| *t) {
                taken[start..end].iter_mut().for_each(|t| *t = true);
                let label = label.trim_matches(|c| c == '[' || c == ']');
                spans.push((place[start].0, place[end - 1].1, if label.is_empty() { "DATO".into() } else { label.to_string() }));
            }
            from = start + 1;
        }
    }
    if spans.is_empty() {
        return name.to_string();
    }
    spans.sort();
    let (mut out, mut last) = (String::new(), 0);
    for (a, b, label) in spans {
        out.push_str(&stem[last..a]);
        out.push_str(&format!("_{label}_"));
        last = b;
    }
    out.push_str(&stem[last..]);
    let clean: Vec<&str> = out.split(|c: char| c.is_whitespace() || c == '_' || c == '-').filter(|p| !p.is_empty()).collect();
    let clean = clean.join("_");
    let clean = if name_leaks(&clean, meta) { GENERIC_NAME.to_string() } else { clean };
    format!("{clean}{suffix}")
}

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

fn write(target: &Path, fmt: &str, text: &str, meta: &Value, options: &Value) -> Value {
    let mut meta = meta.clone();
    if let Some(name) = meta.get("name").and_then(Value::as_str).map(String::from) {
        let scrubbed = scrub_name(&name, &meta);
        meta["name"] = json!(if name_leaks(&scrubbed, &meta) { GENERIC_NAME.to_string() } else { scrubbed });
    }
    let data = export_bytes(fmt, text, &meta);
    let whitelist: Vec<String> = options
        .get("whitelist")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(String::from))
        .collect();
    // Control final: si queda un valor ocultado (p. ej. reescrito al editar), no se guarda.
    if leaked_values(&export_text(fmt, &data), &meta, &whitelist) > 0 {
        return error(PRIVACY_CHECK_FAILED, "");
    }
    match std::fs::write(target, data) {
        Ok(()) => json!({"ok": true, "path": target.to_string_lossy()}),
        Err(e) => error("write_error", &e.to_string()),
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
