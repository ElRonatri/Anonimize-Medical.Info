//! Partes revisables del PDF final, en memoria (port de `_pdf_parts` de `file_guard.py`).
//!
//! Texto de cada página (incluida una capa invisible) y metadatos del diccionario Info. Adjuntos,
//! JavaScript, formularios y anotaciones no se revisan: bloquean (el PDF de la app no los lleva).
//! Imágenes: en el modo reconstruido bloquean; en el original (páginas ya censuradas) son «revisión».

use crate::pdfium::{lock, Bindings, Doc, PdfError, FPDF_PAGEOBJECT};
use pdfium_render::prelude::PdfiumLibraryBindingsAccessor;

pub struct PdfParts {
    /// (dónde, texto): "metadata" y luego una entrada "text" por página («Página N» al inicio).
    pub sections: Vec<(String, String)>,
    /// Partes sin revisar; las que empiezan por «block:» impiden entregar el archivo.
    pub unverified: Vec<String>,
    pub images: usize,
}

const META_TAGS: [&str; 8] = [
    "Title",
    "Author",
    "Subject",
    "Keywords",
    "Creator",
    "Producer",
    "CreationDate",
    "ModDate",
];

fn meta_text(b: &Bindings, doc: &Doc, tag: &str) -> String {
    let size = unsafe { b.FPDF_GetMetaText(doc.handle, tag, std::ptr::null_mut(), 0) } as usize;
    if size <= 2 {
        return String::new();
    }
    let mut buf = vec![0u16; size / 2];
    unsafe { b.FPDF_GetMetaText(doc.handle, tag, buf.as_mut_ptr().cast(), size as _) };
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

fn count_images(b: &Bindings, objs: Vec<FPDF_PAGEOBJECT>, depth: usize) -> usize {
    let mut n = 0;
    for obj in objs {
        match unsafe { b.FPDFPageObj_GetType(obj) } {
            3 => n += 1,
            5 if depth < 3 => {
                let k = unsafe { b.FPDFFormObj_CountObjects(obj) }.max(0) as u64;
                let inner = (0..k)
                    .map(|i| unsafe { b.FPDFFormObj_GetObject(obj, i as _) })
                    .filter(|o| !o.is_null())
                    .collect();
                n += count_images(b, inner, depth + 1);
            }
            _ => {}
        }
    }
    n
}

pub fn pdf_parts(data: &[u8], rebuilt: bool) -> Result<PdfParts, PdfError> {
    let pdfium = lock()?;
    let b = pdfium.bindings();
    let doc = Doc::open(b, data)?;
    let mut sections = vec![];
    let mut unverified = vec![];
    let meta: Vec<String> = META_TAGS
        .iter()
        .map(|t| meta_text(b, &doc, t))
        // las fechas internas («D:20261231...») no son datos del paciente
        .filter(|v| {
            !v.is_empty()
                && !(v.starts_with("D:")
                    && v.chars()
                        .skip(2)
                        .take(8)
                        .filter(char::is_ascii_digit)
                        .count()
                        == 8)
        })
        .collect();
    sections.push(("metadata".to_string(), meta.join("\n")));
    if unsafe { b.FPDFDoc_GetAttachmentCount(doc.handle) } > 0 {
        unverified.push("block:pdf_attachments".to_string());
    }
    if unsafe { b.FPDFDoc_GetJavaScriptActionCount(doc.handle) } > 0 {
        unverified.push("block:pdf_javascript".to_string());
    }
    if unsafe { b.FPDF_GetFormType(doc.handle) } != 0 {
        unverified.push("block:pdf_form".to_string());
    }
    let mut images = 0;
    for index in 0..doc.page_count() {
        let page = doc.page(index)?;
        let tp = unsafe { b.FPDFText_LoadPage(page.handle) };
        if tp.is_null() {
            return Err(PdfError(format!("text_page_failed:{}", index + 1)));
        }
        let n = unsafe { b.FPDFText_CountChars(tp) }.max(0);
        let mut buf = vec![0u16; n as usize + 1];
        let got = unsafe { b.FPDFText_GetText(tp, 0, n, buf.as_mut_ptr()) }.max(1) as usize - 1;
        unsafe { b.FPDFText_ClosePage(tp) };
        sections.push((
            "text".to_string(),
            format!(
                "Página {}\n{}",
                index + 1,
                String::from_utf16_lossy(&buf[..got.min(buf.len())])
            ),
        ));
        if page.annotation_count() > 0 {
            unverified.push("block:pdf_annotations".to_string());
        }
        let k = unsafe { b.FPDFPage_CountObjects(page.handle) }.max(0);
        let objs = (0..k)
            .map(|i| unsafe { b.FPDFPage_GetObject(page.handle, i) })
            .filter(|o| !o.is_null())
            .collect();
        images += count_images(b, objs, 1);
    }
    if images > 0 && rebuilt {
        unverified.push("block:pdf_images_in_rebuilt".to_string());
    } else if images > 0 {
        unverified.push("pdf_page_images".to_string());
    }
    Ok(PdfParts {
        sections,
        unverified,
        images,
    })
}
