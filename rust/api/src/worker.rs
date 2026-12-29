//! Procesos de extracción: aíslan los fallos graves de pdfium.
//!
//! pdfium lee archivos ajenos y, si se cae (memoria corrupta, archivo malicioso), se lleva el
//! proceso entero. Por eso cada archivo de un lote se lee en un proceso hijo (el mismo ejecutable
//! con `--extract-worker`). Si el hijo muere, la app sigue: se reintenta una vez en un hijo nuevo
//! y, si vuelve a morir, ese archivo queda con el error `process_crashed`.
//!
//! * Todo viaja por las tuberías estándar (stdin/stdout), nunca por el disco. El hijo no escribe
//!   nada en stderr (se descarta) ni en archivos.
//! * El OCR sigue en la app: el hijo renderiza la página, la envía y recibe las líneas. Así los
//!   hilos siguen compartiendo una sola sesión de RapidOCR (ver `docs/rust-notas.md`).
//! * Si la app se cierra o se cae, el hijo lee fin de archivo y termina.
//!
//! Tramas: 1 byte de tipo + 4 bytes de largo (little endian) + contenido.
//! * App → hijo: `J` pedido (JSON), `D` bytes del archivo, `L` respuesta del OCR (JSON).
//! * Hijo → app: `P` avance `[página, total, etapa]`, `I` imagen (ancho, alto u32 + RGB),
//!   `R` resultado (`{"ok": documento}` o `{"err": código}`).

use anonimizer_core::document::Document;
use anonimizer_pdf::extract::{load_bytes, OcrEngine, OcrMode};
use anonimizer_pdf::redact::Rgb;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

/// Argumento que convierte el ejecutable de la app en un proceso de extracción.
pub const WORKER_ARG: &str = "--extract-worker";
/// Sólo para pruebas: si el archivo contiene este texto, el hijo se cae a propósito (abort).
pub const ABORT_MARKER_ENV: &str = "ANONIMIZE_TEST_WORKER_ABORT";
/// Código de error de un archivo cuyo proceso murió dos veces.
pub const CRASHED: &str = "process_crashed";
const MAX_FRAME: usize = 1 << 30;

/// Cómo lanzar un proceso de extracción.
#[derive(Clone, Debug)]
pub struct WorkerCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub envs: Vec<(String, String)>,
}

impl WorkerCommand {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        WorkerCommand { program: program.into(), args: vec![], envs: vec![] }
    }

    /// El propio ejecutable con `--extract-worker` (la app de escritorio).
    pub fn current_exe() -> Option<Self> {
        let mut cmd = Self::new(std::env::current_exe().ok()?);
        cmd.args.push(WORKER_ARG.into());
        Some(cmd)
    }
}

#[derive(Serialize, Deserialize)]
struct Request {
    name: String,
    ocr_mode: String,
    /// Motor de OCR (nombre, dpi), si hay.
    engine: Option<(String, f64)>,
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

/// Motor de OCR del hijo: pide el reconocimiento a la app.
struct Remote<'a, R: Read, W: Write> {
    name: String,
    dpi: f64,
    pipe: &'a RefCell<Pipe<R, W>>,
}

impl<R: Read, W: Write> OcrEngine for Remote<'_, R, W> {
    fn name(&self) -> &str {
        &self.name
    }
    fn dpi(&self) -> f64 {
        self.dpi
    }
    fn recognize_lines(&self, image: Rgb) -> Result<Vec<String>, String> {
        let mut p = self.pipe.borrow_mut();
        let dims = [(image.width as u32).to_le_bytes(), (image.height as u32).to_le_bytes()].concat();
        let Pipe { r, w } = &mut *p;
        write_frame(w, b'I', &[&dims, &image.data]).map_err(|_| "ocr_failed".to_string())?;
        match read_frame(r) {
            Ok((b'L', body)) => serde_json::from_slice(&body).map_err(|_| "ocr_failed".to_string())?,
            _ => std::process::exit(0), // la app ya no está
        }
    }
}

/// Bucle del proceso hijo. Devuelve el código de salida (0: la app cerró la tubería).
pub fn serve() -> i32 {
    limit_crash_reports(true);
    let pipe = RefCell::new(Pipe { r: BufReader::new(io::stdin().lock()), w: BufWriter::new(io::stdout().lock()) });
    let abort_marker = std::env::var(ABORT_MARKER_ENV).ok().filter(|m| !m.is_empty());
    loop {
        match serve_one(&pipe, abort_marker.as_deref()) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return 0,
            Err(_) => return 2,
        }
    }
}

fn serve_one<R: Read, W: Write>(pipe: &RefCell<Pipe<R, W>>, abort_marker: Option<&str>) -> io::Result<()> {
    let (request, data) = {
        let mut p = pipe.borrow_mut();
        let (kind, head) = read_frame(&mut p.r)?;
        let (kind2, data) = read_frame(&mut p.r)?;
        if kind != b'J' || kind2 != b'D' {
            return Err(bad("trama inesperada"));
        }
        (serde_json::from_slice::<Request>(&head).map_err(|_| bad("pedido inválido"))?, data)
    };
    if let Some(marker) = abort_marker {
        if data.windows(marker.len()).any(|w| w == marker.as_bytes()) {
            std::process::abort(); // prueba de un fallo grave
        }
    }
    let remote = request.engine.map(|(name, dpi)| Remote { name, dpi, pipe });
    let mut progress = |page: usize, total: usize, stage: &str| -> bool {
        let body = serde_json::to_vec(&(page, total, stage)).unwrap_or_default();
        write_frame(&mut pipe.borrow_mut().w, b'P', &[&body]).is_ok()
    };
    let result = load_bytes(
        &request.name,
        &data,
        OcrMode::parse(&request.ocr_mode),
        remote.as_ref().map(|e| e as &dyn OcrEngine),
        Some(&mut progress),
    );
    let body = match result {
        Ok(doc) => serde_json::to_vec(&serde_json::json!({ "ok": doc })),
        Err(e) => serde_json::to_vec(&serde_json::json!({ "err": e.to_string() })),
    }
    .map_err(|_| bad("resultado"))?;
    write_frame(&mut pipe.borrow_mut().w, b'R', &[&body])
}

// ------------------------------------------------------------------------------------- app

/// Resultado de leer un archivo en un proceso hijo.
pub enum Outcome {
    Done(Result<Document, String>),
    /// `progress` devolvió false: el hijo se cerró a la fuerza.
    Cancelled,
    /// El hijo murió (o respondió algo inválido) y ya se cerró.
    Crashed,
}

/// Un proceso de extracción vivo, que sirve un archivo tras otro.
pub struct Worker {
    child: Child,
    w: BufWriter<ChildStdin>,
    r: BufReader<ChildStdout>,
}

impl Worker {
    pub fn spawn(cmd: &WorkerCommand) -> io::Result<Worker> {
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
        Ok(Worker { child, w: BufWriter::new(w), r: BufReader::new(r) })
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Cierra el proceso (si sigue vivo) y espera a que termine.
    pub fn kill(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// Lee un archivo. `engine` hace el OCR que pida el hijo. En `Cancelled` y `Crashed` el
    /// proceso ya se cerró; en `Done` puede seguir usándose.
    pub fn extract(
        mut self,
        name: &str,
        data: &[u8],
        mode: &str,
        engine: Option<&dyn OcrEngine>,
        progress: &mut dyn FnMut(usize, usize, &str) -> bool,
    ) -> (Outcome, Option<Worker>) {
        match self.exchange(name, data, mode, engine, progress) {
            Ok(Some(result)) => (Outcome::Done(result), Some(self)),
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
        name: &str,
        data: &[u8],
        mode: &str,
        engine: Option<&dyn OcrEngine>,
        progress: &mut dyn FnMut(usize, usize, &str) -> bool,
    ) -> io::Result<Option<Result<Document, String>>> {
        let request = Request {
            name: name.into(),
            ocr_mode: mode.into(),
            engine: engine.map(|e| (e.name().to_string(), e.dpi())),
        };
        let head = serde_json::to_vec(&request).map_err(|_| bad("pedido"))?;
        write_frame(&mut self.w, b'J', &[&head])?;
        write_frame(&mut self.w, b'D', &[data])?;
        loop {
            let (kind, body) = read_frame(&mut self.r)?;
            match kind {
                b'P' => {
                    let (page, total, stage): (usize, usize, String) =
                        serde_json::from_slice(&body).map_err(|_| bad("avance"))?;
                    if !progress(page, total, &stage) {
                        return Ok(None);
                    }
                }
                b'I' => {
                    let engine = engine.ok_or_else(|| bad("OCR sin motor"))?;
                    if body.len() < 8 {
                        return Err(bad("imagen"));
                    }
                    let width = u32::from_le_bytes([body[0], body[1], body[2], body[3]]) as usize;
                    let height = u32::from_le_bytes([body[4], body[5], body[6], body[7]]) as usize;
                    let data = body[8..].to_vec();
                    if data.len() != width * height * 3 {
                        return Err(bad("imagen"));
                    }
                    let lines = engine.recognize_lines(Rgb { width, height, data });
                    let answer = serde_json::to_vec(&lines).map_err(|_| bad("ocr"))?;
                    write_frame(&mut self.w, b'L', &[&answer])?;
                }
                b'R' => {
                    #[derive(Deserialize)]
                    struct Reply {
                        ok: Option<Document>,
                        err: Option<String>,
                    }
                    let reply: Reply = serde_json::from_slice(&body).map_err(|_| bad("resultado"))?;
                    return match (reply.ok, reply.err) {
                        (Some(doc), _) => Ok(Some(Ok(doc))),
                        (None, Some(code)) => Ok(Some(Err(code))),
                        _ => Err(bad("resultado")),
                    };
                }
                _ => return Err(bad("trama inesperada")),
            }
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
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
