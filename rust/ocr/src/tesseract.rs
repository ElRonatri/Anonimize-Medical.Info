//! Tesseract llamando a su ejecutable (port de `ocr._ocr_tesseract` y `_words_tesseract`).
//!
//! La página va por stdin como PNG y el texto vuelve por stdout: nada toca el disco. El stderr
//! no se propaga (podría citar el texto).

use crate::image::Image;
use crate::{py_rstrip, py_splitlines, OcrWord};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const TEXT_DPI: f64 = 300.0;

const WINDOWS_PATHS: [&str; 2] =
    [r"C:\Program Files\Tesseract-OCR\tesseract.exe", r"C:\Program Files (x86)\Tesseract-OCR\tesseract.exe"];

#[derive(Clone, Debug)]
pub struct Tesseract {
    pub cmd: PathBuf,
    pub languages: String,
    pub threads: Option<usize>,
}

/// Busca el ejecutable: `TESSERACT_CMD`, carpeta `tesseract/` junto a la aplicación, PATH y las
/// rutas típicas de Windows.
pub fn find(app_dirs: &[PathBuf]) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = vec![];
    if let Some(cmd) = std::env::var_os("TESSERACT_CMD") {
        candidates.push(cmd.into());
    }
    for dir in app_dirs {
        candidates.push(dir.join("tesseract").join("tesseract.exe"));
        candidates.push(dir.join("tesseract").join("tesseract"));
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            candidates.push(dir.join(if cfg!(windows) { "tesseract.exe" } else { "tesseract" }));
        }
    }
    if cfg!(windows) {
        candidates.extend(WINDOWS_PATHS.iter().map(PathBuf::from));
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            candidates.push(Path::new(&local).join(r"Programs\Tesseract-OCR\tesseract.exe"));
        }
    }
    candidates.into_iter().find(|c| !c.as_os_str().is_empty() && c.is_file())
}

impl Tesseract {
    pub fn new(cmd: PathBuf, threads: Option<usize>) -> Self {
        let mut engine = Tesseract { cmd, languages: "eng".into(), threads };
        if let Ok(out) = engine.run(&["--list-langs"], None, Duration::from_secs(30), None) {
            let text = String::from_utf8_lossy(&out.1);
            let installed: Vec<&str> = py_splitlines(&text).into_iter().skip(1).map(str::trim).collect();
            let chosen: Vec<&str> = ["spa", "eng"].into_iter().filter(|c| installed.contains(c)).collect();
            if !chosen.is_empty() {
                engine.languages = chosen.join("+");
            }
        }
        engine
    }

    /// (código de salida, stdout). Si `cancel` pasa a true, el proceso se cierra (`cancelled`).
    fn run(&self, args: &[&str], input: Option<Vec<u8>>, timeout: Duration, cancel: Option<&AtomicBool>) -> Result<(i32, Vec<u8>), String> {
        let mut cmd = Command::new(&self.cmd);
        cmd.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        if let Some(n) = self.threads {
            cmd.env("OMP_THREAD_LIMIT", n.to_string()); // OpenMP de Tesseract
        }
        let tessdata = self.cmd.parent().map(|p| p.join("tessdata"));
        if let Some(dir) = tessdata.filter(|d| d.is_dir()) {
            if std::env::var_os("TESSDATA_PREFIX").is_none() {
                cmd.env("TESSDATA_PREFIX", dir); // Tesseract empaquetado/portable
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: sin ventana de consola
        }
        let mut child = cmd.spawn().map_err(|_| "tesseract_not_found".to_string())?;
        let mut stdin = child.stdin.take();
        let writer = std::thread::spawn(move || {
            if let (Some(pipe), Some(data)) = (stdin.as_mut(), input) {
                let _ = pipe.write_all(&data);
            }
            drop(stdin);
        });
        let mut stdout = child.stdout.take().ok_or("tesseract_io")?;
        let reader = std::thread::spawn(move || {
            let mut buf = vec![];
            let _ = stdout.read_to_end(&mut buf);
            buf
        });
        let deadline = Instant::now() + timeout;
        let status = loop {
            let cancelled = cancel.is_some_and(|c| c.load(Ordering::Relaxed));
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if !cancelled && Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = (writer.join(), reader.join());
                    return Err(if cancelled { "cancelled" } else { "tesseract_timeout" }.into());
                }
            }
        };
        let _ = writer.join();
        let out = reader.join().unwrap_or_default();
        Ok((status.code().unwrap_or(-1), out))
    }

    fn recognize(&self, gray: &Image, extra: &[&str], cancel: Option<&AtomicBool>) -> Result<String, String> {
        let mut args = vec!["stdin", "stdout", "-l", &self.languages, "--psm", "3"];
        args.extend_from_slice(extra);
        let (code, out) = self.run(&args, Some(gray.to_png()), Duration::from_secs(180), cancel)?;
        if code != 0 {
            return Err(format!("tesseract_exit_{code}"));
        }
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    /// Líneas de texto de la página (imagen a 300 ppp). `preserve_interword_spaces` conserva los
    /// huecos entre columnas ("Nombre: X     RUT: Y").
    pub fn lines(&self, image: &Image) -> Result<Vec<String>, String> {
        self.lines_until(image, None)
    }

    /// Como `lines`; si `cancel` pasa a true, Tesseract se cierra enseguida (`cancelled`).
    pub fn lines_until(&self, image: &Image, cancel: Option<&AtomicBool>) -> Result<Vec<String>, String> {
        let text = self.recognize(&image.to_gray(), &["-c", "preserve_interword_spaces=1"], cancel)?;
        Ok(py_splitlines(&text).into_iter().map(|l| py_rstrip(l).to_string()).collect())
    }

    /// Palabras con su caja en puntos (escala `72 / dpi`), agrupadas por línea de Tesseract.
    pub fn word_lines(&self, image: &Image, dpi: f64) -> Result<Vec<Vec<OcrWord>>, String> {
        let text = self.recognize(&image.to_gray(), &["tsv"], None)?;
        let scale = 72.0 / dpi;
        let mut lines: std::collections::BTreeMap<(i64, i64, i64), Vec<OcrWord>> = Default::default();
        for row in py_splitlines(&text).into_iter().skip(1) {
            let cols: Vec<&str> = row.split('\t').collect();
            if cols.len() < 12 || cols[0] != "5" || cols[11].trim().is_empty() {
                continue;
            }
            let num = |i: usize| cols[i].trim().parse::<i64>().unwrap_or(0);
            let (left, top, width, height) = (num(6), num(7), num(8), num(9));
            lines.entry((num(2), num(3), num(4))).or_default().push((
                cols[11].to_string(),
                left as f64 * scale,
                top as f64 * scale,
                (left + width) as f64 * scale,
                (top + height) as f64 * scale,
            ));
        }
        Ok(lines
            .into_values()
            .map(|mut words| {
                words.sort_by(|a, b| a.1.total_cmp(&b.1));
                words
            })
            .collect())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// Un «Tesseract» que nunca termina: la cancelación debe cerrarlo enseguida.
    #[test]
    fn cancel_stops_a_tesseract_that_does_not_finish() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("anonimize-tess-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cmd = dir.join("tesseract");
        std::fs::write(&cmd, "#!/bin/sh\ncat > /dev/null\nexec sleep 60\n").unwrap();
        std::fs::set_permissions(&cmd, std::fs::Permissions::from_mode(0o755)).unwrap();
        let engine = Tesseract { cmd: cmd.clone(), languages: "eng".into(), threads: None };
        let image = Image { width: 8, height: 8, channels: 3, data: vec![255; 8 * 8 * 3] };
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            flag.store(true, Ordering::Relaxed);
        });
        let start = Instant::now();
        assert_eq!(engine.lines_until(&image, Some(&cancel)), Err("cancelled".to_string()));
        assert!(start.elapsed() < Duration::from_secs(5), "tardó {:?}", start.elapsed());
        let _ = std::fs::remove_file(&cmd);
        let _ = std::fs::remove_dir(&dir);
    }
}
