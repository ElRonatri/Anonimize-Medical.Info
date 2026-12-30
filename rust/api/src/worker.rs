//! Procesos de extracción: aíslan los fallos graves de pdfium.
//!
//! pdfium lee archivos ajenos y, si se cae (memoria corrupta, archivo malicioso), se lleva el
//! proceso entero. Por eso todo lo que usa pdfium sobre archivos del usuario corre en un proceso
//! hijo (el mismo ejecutable con `--extract-worker`): leer cada archivo de un lote y generar el
//! PDF censurado. Si el hijo muere, la app sigue: se reintenta una vez en un hijo nuevo y, si
//! vuelve a morir, queda el error `process_crashed`.
//!
//! * Todo viaja por las tuberías estándar (stdin/stdout), nunca por el disco. El hijo no escribe
//!   nada en stderr (se descarta) ni en archivos.
//! * El OCR sigue en la app: el hijo renderiza la página, la envía y recibe las líneas (o las
//!   palabras, para el PDF censurado). Así se comparte una sola sesión de RapidOCR.
//! * Si la app se cierra o se cae, el hijo lee fin de archivo y termina.
//! * Un vigilante (un hilo por pedido) cierra el hijo a la fuerza si se cancela el lote o si el
//!   hijo pasa `WorkerCommand::stall` sin dar señales (colgado): la app nunca queda esperando
//!   una tubería que no responde.
//!
//! Tramas: 1 byte de tipo + 4 bytes de largo (little endian) + contenido.
//! * App → hijo: `J` pedido (JSON), uno o más `D` con los bytes de cada archivo, `L` respuesta
//!   del OCR (JSON).
//! * Hijo → app: `P` avance `[página, total, etapa]`, `I` / `W` imagen para OCR por líneas / por
//!   palabras (ancho, alto u32 + RGB), `B` bytes del PDF censurado, `R` resultado
//!   (`{"ok": valor}` o `{"err": código}`).

use anonimizer_core::detector::Options;
use anonimizer_core::document::Document;
use anonimizer_pdf::extract::{load_bytes, OcrEngine, OcrMode};
use anonimizer_pdf::redact::{redact_pdf, redact_pdfs_combined, OcrWord, OcrWords, Rgb, Settings, Source};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Argumento que convierte el ejecutable de la app en un proceso de extracción.
pub const WORKER_ARG: &str = "--extract-worker";
/// Sólo para pruebas: si el archivo contiene este texto, el hijo se cae a propósito (abort).
/// Con el prefijo `redact:` o `extract:`, sólo en ese pedido.
pub const ABORT_MARKER_ENV: &str = "ANONIMIZE_TEST_WORKER_ABORT";
/// Sólo para pruebas: como `ABORT_MARKER_ENV`, pero el hijo se queda colgado (sin responder).
pub const HANG_MARKER_ENV: &str = "ANONIMIZE_TEST_WORKER_HANG";
/// Código de error de un archivo cuyo proceso murió dos veces.
pub const CRASHED: &str = "process_crashed";
/// Código de error de un archivo cuyo proceso dejó de responder (se cerró a la fuerza).
pub const HUNG: &str = "process_timeout";
/// Código de error si no se pudo crear el proceso aparte (el archivo no se lee dentro de la app).
pub const WORKER_UNAVAILABLE: &str = "worker_unavailable";
/// Tiempo máximo sin señales del hijo (avance, imagen o resultado). Cada página da señales, y
/// el OCR corre en la app (ese tiempo no cuenta), así que sólo lo supera un hijo colgado.
pub const DEFAULT_STALL: Duration = Duration::from_secs(120);
const MAX_FRAME: usize = 1 << 30;

/// Cómo lanzar un proceso de extracción.
#[derive(Clone, Debug)]
pub struct WorkerCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub envs: Vec<(String, String)>,
    /// Ver `DEFAULT_STALL`.
    pub stall: Duration,
}

impl WorkerCommand {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        WorkerCommand { program: program.into(), args: vec![], envs: vec![], stall: DEFAULT_STALL }
    }

    /// El propio ejecutable con `--extract-worker` (la app de escritorio). Siempre hay comando:
    /// si no se puede saber la ruta del ejecutable, el comando queda vacío y cada archivo falla
    /// con `worker_unavailable` (nunca se lee dentro de la app).
    pub fn current_exe() -> Self {
        Self::from_exe(std::env::current_exe())
    }

    /// Como `current_exe`, con la ruta ya resuelta (o su error).
    pub fn from_exe(exe: io::Result<PathBuf>) -> Self {
        let mut cmd = Self::new(exe.unwrap_or_default());
        cmd.args.push(WORKER_ARG.into());
        cmd
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Request {
    /// Leer un archivo (va en un `D`). `engine`: motor de OCR (nombre, dpi), si hay.
    Extract { name: String, ocr_mode: String, engine: Option<(String, f64)> },
    /// PDF censurado: un `D` por cada documento de `sources`; `docs` son los que se anonimizan
    /// juntos (`combined`) o el único. `ocr_dpi`: hay OCR por palabras.
    Redact { combined: bool, docs: Vec<Document>, sources: Vec<Document>, options: Value, dpi: u32, labels: bool, ocr_dpi: Option<f64> },
}

impl Request {
    fn files(&self) -> usize {
        match self {
            Request::Extract { .. } => 1,
            Request::Redact { sources, .. } => sources.len(),
        }
    }
}

/// Pedido de PDF censurado (ver `Worker::redact`).
pub struct RedactJob<'a> {
    pub combined: bool,
    pub docs: Vec<&'a Document>,
    pub sources: Vec<(&'a [u8], &'a Document)>,
    pub options: &'a Value,
    pub dpi: u32,
    pub labels: bool,
}

fn write_frame(w: &mut impl Write, kind: u8, parts: &[&[u8]]) -> io::Result<()> {
    let len: usize = parts.iter().map(|p| p.len()).sum();
    let len = u32::try_from(len).map_err(|_| io::Error::other("trama demasiado grande"))?;
    w.write_all(&[kind])?;
    w.write_all(&len.to_le_bytes())?;
    for p in parts {
        w.write_all(p)?;
    }
    w.flush()
}

fn read_frame(r: &mut impl Read) -> io::Result<(u8, Vec<u8>)> {
    let mut head = [0u8; 5];
    r.read_exact(&mut head)?;
    let len = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if len > MAX_FRAME {
        return Err(io::Error::other("trama demasiado grande"));
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body)?;
    Ok((head[0], body))
}

fn bad(what: &str) -> io::Error {
    io::Error::other(what.to_string())
}

/// En Windows: sin ventana de «dejó de funcionar» y sin el heap (texto de los documentos) en
/// los informes de error. Sólo afecta a este proceso. En otros sistemas no hace nada.
pub fn limit_crash_reports(no_error_dialogs: bool) {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn SetErrorMode(mode: u32) -> u32;
        }
        #[link(name = "wer")]
        extern "system" {
            fn WerSetFlags(flags: u32) -> i32;
        }
        const WER_FAULT_REPORTING_FLAG_NOHEAP: u32 = 1;
        const SEM_FAILCRITICALERRORS: u32 = 0x0001;
        const SEM_NOGPFAULTERRORBOX: u32 = 0x0002;
        const SEM_NOOPENFILEERRORBOX: u32 = 0x8000;
        // SAFETY: funciones de Win32 sin punteros; sólo cambian banderas de este proceso.
        unsafe {
            WerSetFlags(WER_FAULT_REPORTING_FLAG_NOHEAP);
            if no_error_dialogs {
                SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX);
            }
        }
    }
    #[cfg(not(windows))]
    let _ = no_error_dialogs;
}

// ------------------------------------------------------------------------------------ hijo

struct Pipe<R, W> {
    r: R,
    w: W,
}

/// OCR del hijo: pide el reconocimiento a la app.
struct Remote<'a, R: Read, W: Write> {
    name: String,
    dpi: f64,
    pipe: &'a RefCell<Pipe<R, W>>,
}

impl<R: Read, W: Write> Remote<'_, R, W> {
    fn ask<T: serde::de::DeserializeOwned>(&self, kind: u8, image: Rgb) -> Result<T, String> {
        let mut p = self.pipe.borrow_mut();
        let dims = [(image.width as u32).to_le_bytes(), (image.height as u32).to_le_bytes()].concat();
        let Pipe { r, w } = &mut *p;
        write_frame(w, kind, &[&dims, &image.data]).map_err(|_| "ocr_failed".to_string())?;
        match read_frame(r) {
            Ok((b'L', body)) => serde_json::from_slice::<Result<T, String>>(&body).map_err(|_| "ocr_failed".to_string())?,
            _ => std::process::exit(0), // la app ya no está
        }
    }
}

impl<R: Read, W: Write> OcrEngine for Remote<'_, R, W> {
    fn name(&self) -> &str {
        &self.name
    }
    fn dpi(&self) -> f64 {
        self.dpi
    }
    fn recognize_lines(&self, image: Rgb) -> Result<Vec<String>, String> {
        self.ask(b'I', image)
    }
}

impl<R: Read, W: Write> OcrWords for Remote<'_, R, W> {
    fn dpi(&self) -> f64 {
        self.dpi
    }
    fn recognize_words(&self, image: Rgb) -> Result<Vec<Vec<OcrWord>>, String> {
        self.ask(b'W', image)
    }
}

/// Bucle del proceso hijo. Devuelve el código de salida (0: la app cerró la tubería).
pub fn serve() -> i32 {
    limit_crash_reports(true);
    let pipe = RefCell::new(Pipe { r: BufReader::new(io::stdin().lock()), w: BufWriter::new(io::stdout().lock()) });
    let marker = |env: &str| std::env::var(env).ok().filter(|m| !m.is_empty());
    let markers = TestMarkers { abort: marker(ABORT_MARKER_ENV), hang: marker(HANG_MARKER_ENV) };
    loop {
        match serve_one(&pipe, &markers) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return 0,
            Err(_) => return 2,
        }
    }
}

/// Sólo para pruebas: fallos graves a propósito (ver `ABORT_MARKER_ENV`).
struct TestMarkers {
    abort: Option<String>,
    hang: Option<String>,
}

/// ¿Algún archivo contiene `marker`? Con prefijo `extract:` / `redact:`, sólo en ese pedido.
fn marker_hit(marker: Option<&str>, kind: &str, files: &[Vec<u8>]) -> bool {
    let marker = marker.and_then(|m| match m.split_once(':') {
        Some((k, rest)) if ["extract", "redact"].contains(&k) => (format!("{k}:") == kind).then_some(rest),
        _ => Some(m),
    });
    marker.is_some_and(|m| files.iter().any(|d| d.windows(m.len()).any(|w| w == m.as_bytes())))
}

fn serve_one<R: Read, W: Write>(pipe: &RefCell<Pipe<R, W>>, markers: &TestMarkers) -> io::Result<()> {
    let (request, files) = {
        let mut p = pipe.borrow_mut();
        let (kind, head) = read_frame(&mut p.r)?;
        if kind != b'J' {
            return Err(bad("trama inesperada"));
        }
        let request = serde_json::from_slice::<Request>(&head).map_err(|_| bad("pedido inválido"))?;
        let mut files = vec![];
        for _ in 0..request.files() {
            match read_frame(&mut p.r)? {
                (b'D', data) => files.push(data),
                _ => return Err(bad("trama inesperada")),
            }
        }
        (request, files)
    };
    let kind = if matches!(request, Request::Extract { .. }) { "extract:" } else { "redact:" };
    if marker_hit(markers.abort.as_deref(), kind, &files) {
        std::process::abort(); // prueba de un fallo grave
    }
    if marker_hit(markers.hang.as_deref(), kind, &files) {
        loop {
            std::thread::sleep(Duration::from_secs(3600)); // prueba de un hijo colgado
        }
    }
    let reply = match request {
        Request::Extract { name, ocr_mode, engine } => {
            let remote = engine.map(|(name, dpi)| Remote { name, dpi, pipe });
            let mut progress = |page: usize, total: usize, stage: &str| -> bool {
                let body = serde_json::to_vec(&(page, total, stage)).unwrap_or_default();
                write_frame(&mut pipe.borrow_mut().w, b'P', &[&body]).is_ok()
            };
            let engine = remote.as_ref().map(|e| e as &dyn OcrEngine);
            match load_bytes(&name, &files[0], OcrMode::parse(&ocr_mode), engine, Some(&mut progress)) {
                Ok(doc) => json!({ "ok": doc }),
                Err(e) => json!({ "err": e.to_string() }),
            }
        }
        Request::Redact { combined, docs, sources, options, dpi, labels, ocr_dpi } => {
            let remote = ocr_dpi.map(|dpi| Remote { name: String::new(), dpi, pipe });
            let settings = Settings { dpi, labels, ocr: remote.as_ref().map(|e| e as &dyn OcrWords) };
            let opts = Options::from_value(&options);
            let srcs: Vec<Source> = files.iter().zip(&sources).map(|(data, doc)| Source { data, doc }).collect();
            // Avance por página: es la señal de vida que mira el vigilante de la app.
            let mut progress = |page: usize, total: usize| {
                let body = serde_json::to_vec(&(page, total, "redact")).unwrap_or_default();
                let _ = write_frame(&mut pipe.borrow_mut().w, b'P', &[&body]);
            };
            let result = if combined {
                redact_pdfs_combined(&srcs, &docs.iter().collect::<Vec<_>>(), &opts, &settings, Some(&mut progress))
            } else if let ([source], [doc]) = (srcs.as_slice(), docs.as_slice()) {
                redact_pdf(source.data, doc, &opts, &settings, Some(&mut progress))
            } else {
                Err("bad_request".into())
            };
            match result {
                Ok((pdf, report, _)) => {
                    write_frame(&mut pipe.borrow_mut().w, b'B', &[&pdf])?;
                    json!({ "ok": report })
                }
                Err(e) => json!({ "err": e }),
            }
        }
    };
    let body = serde_json::to_vec(&reply).map_err(|_| bad("resultado"))?;
    write_frame(&mut pipe.borrow_mut().w, b'R', &[&body])
}

// ------------------------------------------------------------------------------------- app

/// Resultado de un pedido a un proceso hijo.
pub enum Outcome<T> {
    Done(Result<T, String>),
    /// `progress` devolvió false: el hijo se cerró a la fuerza.
    Cancelled,
    /// El hijo murió (o respondió algo inválido) y ya se cerró.
    Crashed,
    /// El hijo dejó de responder y se cerró a la fuerza (no se reintenta: volvería a colgarse).
    Hung,
}

const WATCH_RUNNING: u8 = 0;
const WATCH_CANCELLED: u8 = 1;
const WATCH_STALLED: u8 = 2;

/// Estado que comparten un pedido y su vigilante.
struct Watch {
    state: Mutex<WatchState>,
    wake: Condvar,
    /// La app está haciendo su parte (OCR, avance): ese tiempo no cuenta como silencio del hijo.
    busy: AtomicBool,
}

struct WatchState {
    done: bool,
    last: Instant,
    verdict: u8,
}

impl Watch {
    fn new() -> Self {
        Watch {
            state: Mutex::new(WatchState { done: false, last: Instant::now(), verdict: WATCH_RUNNING }),
            wake: Condvar::new(),
            busy: AtomicBool::new(false),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, WatchState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// El hijo dio señales.
    fn alive(&self) {
        self.lock().last = Instant::now();
    }

    /// La app hace su parte; al terminar, el reloj del hijo vuelve a cero.
    fn app_work<R>(&self, f: impl FnOnce() -> R) -> R {
        self.busy.store(true, Ordering::Relaxed);
        let r = f();
        self.alive();
        self.busy.store(false, Ordering::Relaxed);
        r
    }

    fn finish(&self) -> u8 {
        let mut st = self.lock();
        st.done = true;
        self.wake.notify_all();
        st.verdict
    }

    /// Hilo vigilante: cierra el hijo si se cancela o si calla más de `stall`.
    fn guard(&self, child: &Mutex<Child>, cancel: &AtomicBool, stall: Duration) {
        let tick = Duration::from_millis(50).min(stall);
        let mut st = self.lock();
        while !st.done {
            let verdict = if cancel.load(Ordering::Relaxed) {
                WATCH_CANCELLED
            } else if !self.busy.load(Ordering::Relaxed) && st.last.elapsed() >= stall {
                WATCH_STALLED
            } else {
                st = self.wake.wait_timeout(st, tick).unwrap_or_else(|e| e.into_inner()).0;
                continue;
            };
            st.verdict = verdict;
            // Cerrar el hijo rompe sus tuberías: la lectura (o escritura) bloqueada del pedido
            // termina con error enseguida.
            let _ = child.lock().unwrap_or_else(|e| e.into_inner()).kill();
            return;
        }
    }
}

/// Marca el pedido como terminado al salir del alcance, también si hubo pánico.
struct Finished<'a>(&'a Watch);

impl Drop for Finished<'_> {
    fn drop(&mut self) {
        self.0.busy.store(false, Ordering::Relaxed);
        self.0.finish();
    }
}

/// OCR de la app que puede pedir el hijo.
#[derive(Clone, Copy, Default)]
struct Helpers<'a> {
    lines: Option<&'a dyn OcrEngine>,
    words: Option<&'a dyn OcrWords>,
}

struct Reply {
    result: Result<Value, String>,
    bytes: Option<Vec<u8>>,
}

/// Un proceso de extracción vivo, que sirve un pedido tras otro.
pub struct Worker {
    child: Arc<Mutex<Child>>,
    pid: u32,
    stall: Duration,
    w: BufWriter<ChildStdin>,
    r: BufReader<ChildStdout>,
}

impl Worker {
    pub fn spawn(cmd: &WorkerCommand) -> io::Result<Worker> {
        if cmd.program.as_os_str().is_empty() {
            return Err(bad("sin ejecutable"));
        }
        let mut c = Command::new(&cmd.program);
        c.args(&cmd.args).envs(cmd.envs.iter().map(|(k, v)| (k, v)));
        c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            c.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = c.spawn()?;
        let (Some(w), Some(r)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(bad("sin tuberías"));
        };
        let pid = child.id();
        Ok(Worker { child: Arc::new(Mutex::new(child)), pid, stall: cmd.stall, w: BufWriter::new(w), r: BufReader::new(r) })
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Cierra el proceso (si sigue vivo) y espera a que termine.
    pub fn kill(self) {
        // `Drop` lo cierra y espera.
    }

    /// Lee un archivo. `engine` hace el OCR que pida el hijo. Si `cancel` pasa a true el hijo se
    /// cierra al momento, aunque no responda. Salvo en `Done` el proceso ya se cerró; en `Done`
    /// puede seguir usándose.
    pub fn extract(
        self,
        name: &str,
        data: &[u8],
        mode: &str,
        engine: Option<&dyn OcrEngine>,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(usize, usize, &str) -> bool,
    ) -> (Outcome<Document>, Option<Worker>) {
        let request = Request::Extract {
            name: name.into(),
            ocr_mode: mode.into(),
            engine: engine.map(|e| (e.name().to_string(), e.dpi())),
        };
        self.run(&request, &[data], Helpers { lines: engine, words: None }, cancel, progress, |reply| {
            reply.result.map(|v| serde_json::from_value::<Document>(v).map_err(|_| ()))
        })
    }

    /// PDF censurado: (bytes, informe). `words` hace el OCR por palabras que pida el hijo.
    pub fn redact(self, job: &RedactJob, words: Option<&dyn OcrWords>) -> (Outcome<(Vec<u8>, Value)>, Option<Worker>) {
        let request = Request::Redact {
            combined: job.combined,
            docs: job.docs.iter().map(|d| (*d).clone()).collect(),
            sources: job.sources.iter().map(|(_, d)| (*d).clone()).collect(),
            options: job.options.clone(),
            dpi: job.dpi,
            labels: job.labels,
            ocr_dpi: words.map(|w| w.dpi()),
        };
        let data: Vec<&[u8]> = job.sources.iter().map(|(d, _)| *d).collect();
        let never = AtomicBool::new(false);
        self.run(&request, &data, Helpers { lines: None, words }, &never, &mut |_, _, _| true, |reply| match reply.bytes {
            Some(pdf) => reply.result.map(|report| Ok((pdf, report))),
            None => reply.result.map(|_| Err(())),
        })
    }

    fn run<T>(
        mut self,
        request: &Request,
        data: &[&[u8]],
        helpers: Helpers,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(usize, usize, &str) -> bool,
        parse: impl FnOnce(Reply) -> Result<Result<T, ()>, String>,
    ) -> (Outcome<T>, Option<Worker>) {
        let watch = Watch::new();
        let (child, stall) = (self.child.clone(), self.stall);
        let (exchanged, verdict) = std::thread::scope(|s| {
            s.spawn(|| watch.guard(&child, cancel, stall));
            // Aunque el OCR entre en pánico, el vigilante debe enterarse de que el pedido
            // terminó: si no, `scope` esperaría para siempre a su hilo.
            let _done = Finished(&watch);
            let r = self.exchange(request, data, helpers, &watch, cancel, progress);
            (r, watch.finish())
        });
        match verdict {
            WATCH_CANCELLED => return (Outcome::Cancelled, None),
            WATCH_STALLED => return (Outcome::Hung, None),
            _ if cancel.load(Ordering::Relaxed) => return (Outcome::Cancelled, None), // el OCR se detuvo antes que el vigilante
            _ => {}
        }
        match exchanged {
            Ok(Some(reply)) => match parse(reply) {
                Ok(Ok(value)) => (Outcome::Done(Ok(value)), Some(self)),
                Err(code) => (Outcome::Done(Err(code)), Some(self)),
                Ok(Err(())) => {
                    self.kill();
                    (Outcome::Crashed, None) // respuesta inválida: el proceso no es confiable
                }
            },
            Ok(None) => {
                self.kill();
                (Outcome::Cancelled, None)
            }
            Err(_) => {
                self.kill();
                (Outcome::Crashed, None)
            }
        }
    }

    fn exchange(
        &mut self,
        request: &Request,
        data: &[&[u8]],
        helpers: Helpers,
        watch: &Watch,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(usize, usize, &str) -> bool,
    ) -> io::Result<Option<Reply>> {
        let head = serde_json::to_vec(request).map_err(|_| bad("pedido"))?;
        write_frame(&mut self.w, b'J', &[&head])?;
        for d in data {
            write_frame(&mut self.w, b'D', &[d])?;
        }
        let mut bytes = None;
        loop {
            let (kind, body) = read_frame(&mut self.r)?;
            watch.alive();
            match kind {
                b'P' => {
                    let (page, total, stage): (usize, usize, String) =
                        serde_json::from_slice(&body).map_err(|_| bad("avance"))?;
                    if !watch.app_work(|| progress(page, total, &stage)) {
                        return Ok(None);
                    }
                }
                b'I' | b'W' => {
                    let image = parse_image(&body)?;
                    let answer = watch.app_work(|| match (kind, helpers.lines, helpers.words) {
                        (b'I', Some(e), _) => Some(serde_json::to_vec(&e.recognize_lines_until(image, cancel))),
                        (b'W', _, Some(e)) => Some(serde_json::to_vec(&e.recognize_words(image))),
                        _ => None,
                    })
                    .ok_or_else(|| bad("OCR sin motor"))?
                    .map_err(|_| bad("ocr"))?;
                    write_frame(&mut self.w, b'L', &[&answer])?;
                }
                b'B' => bytes = Some(body),
                b'R' => {
                    let mut reply: Value = serde_json::from_slice(&body).map_err(|_| bad("resultado"))?;
                    let result = match (reply.get_mut("ok").map(Value::take), reply.get("err").and_then(Value::as_str)) {
                        (Some(v), _) => Ok(v),
                        (None, Some(code)) => Err(code.to_string()),
                        _ => return Err(bad("resultado")),
                    };
                    return Ok(Some(Reply { result, bytes }));
                }
                _ => return Err(bad("trama inesperada")),
            }
        }
    }
}

fn parse_image(body: &[u8]) -> io::Result<Rgb> {
    if body.len() < 8 {
        return Err(bad("imagen"));
    }
    let width = u32::from_le_bytes([body[0], body[1], body[2], body[3]]) as usize;
    let height = u32::from_le_bytes([body[4], body[5], body[6], body[7]]) as usize;
    let data = body[8..].to_vec();
    if Some(data.len()) != width.checked_mul(height).and_then(|n| n.checked_mul(3)) {
        return Err(bad("imagen"));
    }
    Ok(Rgb { width, height, data })
}

impl Drop for Worker {
    fn drop(&mut self) {
        let mut child = self.child.lock().unwrap_or_else(|e| e.into_inner());
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip_and_reject_huge_lengths() {
        let mut buf = vec![];
        write_frame(&mut buf, b'P', &[b"ab", b"cd"]).unwrap();
        assert_eq!(buf, [b'P', 4, 0, 0, 0, b'a', b'b', b'c', b'd']);
        assert_eq!(read_frame(&mut buf.as_slice()).unwrap(), (b'P', b"abcd".to_vec()));
        let huge = [b'D', 0xff, 0xff, 0xff, 0xff];
        assert!(read_frame(&mut huge.as_slice()).is_err());
        assert_eq!(read_frame(&mut [b'D', 1].as_slice()).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
    }
}
