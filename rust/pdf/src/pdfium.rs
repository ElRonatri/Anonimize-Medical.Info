//! Acceso a pdfium (la misma biblioteca que usa hoy pypdfium2) mediante sus funciones C.
//!
//! La biblioteca se carga en tiempo de ejecución: `ANONIMIZE_PDFIUM` (ruta del archivo), junto al
//! ejecutable o la del sistema. Nunca se descarga nada.

use pdfium_render::prelude::*;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

pub use pdfium_render::prelude::PdfiumLibraryBindingsAccessor;
pub use pdfium_render::prelude::{FPDF_BITMAP, FPDF_DOCUMENT, FPDF_PAGE, FPDF_PAGEOBJECT, FPDF_TEXTPAGE};

#[derive(Debug)]
pub struct PdfError(pub String);

impl std::fmt::Display for PdfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PdfError {}

fn candidates() -> Vec<PathBuf> {
    let mut out = vec![];
    if let Some(p) = std::env::var_os("ANONIMIZE_PDFIUM") {
        out.push(PathBuf::from(p));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            out.push(Pdfium::pdfium_platform_library_name_at_path(dir));
            // `cargo test`: target/<perfil>/deps/
            if let Some(up) = dir.parent() {
                out.push(Pdfium::pdfium_platform_library_name_at_path(up));
            }
        }
    }
    out
}

static PDFIUM: OnceLock<Result<Mutex<Pdfium>, String>> = OnceLock::new();

/// pdfium no es reentrante: todo acceso pasa por este candado.
pub fn lock() -> Result<MutexGuard<'static, Pdfium>, PdfError> {
    let cell = PDFIUM.get_or_init(|| {
        let mut last = String::from("pdfium no encontrada");
        for path in candidates() {
            if !path.exists() {
                continue;
            }
            match Pdfium::bind_to_library(&path) {
                Ok(b) => return Ok(Mutex::new(Pdfium::new(b))),
                Err(e) => last = format!("{e:?}"),
            }
        }
        match Pdfium::bind_to_system_library() {
            Ok(b) => Ok(Mutex::new(Pdfium::new(b))),
            Err(_) => Err(last),
        }
    });
    match cell {
        Ok(m) => Ok(m.lock().unwrap_or_else(|e| e.into_inner())),
        Err(e) => Err(PdfError(format!("pdfium_unavailable:{e}"))),
    }
}

pub type Bindings = dyn PdfiumLibraryBindings;

pub fn matrix() -> FS_MATRIX {
    FS_MATRIX { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 }
}

/// Documento abierto desde memoria; se cierra al soltarlo.
pub struct Doc<'a> {
    pub b: &'a Bindings,
    pub handle: FPDF_DOCUMENT,
    _data: &'a [u8],
}

impl<'a> Doc<'a> {
    pub fn open(b: &'a Bindings, data: &'a [u8]) -> Result<Doc<'a>, PdfError> {
        let handle = unsafe { b.FPDF_LoadMemDocument64(data, None) };
        if handle.is_null() {
            let code = unsafe { b.FPDF_GetLastError() };
            return Err(PdfError(format!("invalid_pdf:pdfium error {code}")));
        }
        Ok(Doc { b, handle, _data: data })
    }

    pub fn page_count(&self) -> usize {
        unsafe { self.b.FPDF_GetPageCount(self.handle).max(0) as usize }
    }

    pub fn page(&self, index: usize) -> Result<Page<'_>, PdfError> {
        let handle = unsafe { self.b.FPDF_LoadPage(self.handle, index as i32) };
        if handle.is_null() {
            return Err(PdfError(format!("page_load_failed:{}", index + 1)));
        }
        Ok(Page { b: self.b, handle })
    }
}

impl Drop for Doc<'_> {
    fn drop(&mut self) {
        unsafe { self.b.FPDF_CloseDocument(self.handle) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RawBox {
    pub left: f64,
    pub bottom: f64,
    pub right: f64,
    pub top: f64,
}

pub struct Page<'a> {
    pub b: &'a Bindings,
    pub handle: FPDF_PAGE,
}

impl Page<'_> {
    fn read_box(&self, crop: bool) -> Option<RawBox> {
        let (mut l, mut bo, mut r, mut t) = (0f32, 0f32, 0f32, 0f32);
        let ok = unsafe {
            if crop {
                self.b.FPDFPage_GetCropBox(self.handle, &mut l, &mut bo, &mut r, &mut t)
            } else {
                self.b.FPDFPage_GetMediaBox(self.handle, &mut l, &mut bo, &mut r, &mut t)
            }
        };
        (ok != 0).then(|| RawBox {
            left: l.min(r) as f64,
            bottom: bo.min(t) as f64,
            right: l.max(r) as f64,
            top: bo.max(t) as f64,
        })
    }

    /// MediaBox (por omisión, A4 como pdfium: 612x792 si falta).
    pub fn mediabox(&self) -> RawBox {
        self.read_box(false).unwrap_or_else(|| {
            let (w, h) = unsafe { (self.b.FPDF_GetPageWidthF(self.handle), self.b.FPDF_GetPageHeightF(self.handle)) };
            RawBox { left: 0.0, bottom: 0.0, right: w as f64, top: h as f64 }
        })
    }

    pub fn cropbox(&self) -> RawBox {
        self.read_box(true).unwrap_or_else(|| self.mediabox())
    }

    /// Rotación /Rotate en grados (0, 90, 180, 270).
    pub fn rotation(&self) -> u32 {
        (unsafe { self.b.FPDFPage_GetRotation(self.handle) }.rem_euclid(4) as u32) * 90
    }

    /// Tamaño mostrado, ya con /Rotate aplicado.
    pub fn display_size(&self) -> (f64, f64) {
        unsafe { (self.b.FPDF_GetPageWidthF(self.handle) as f64, self.b.FPDF_GetPageHeightF(self.handle) as f64) }
    }

    pub fn annotation_count(&self) -> usize {
        unsafe { self.b.FPDFPage_GetAnnotCount(self.handle).max(0) as usize }
    }
}

impl Drop for Page<'_> {
    fn drop(&mut self) {
        unsafe { self.b.FPDF_ClosePage(self.handle) }
    }
}
