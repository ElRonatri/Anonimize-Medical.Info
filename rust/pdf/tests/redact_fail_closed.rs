//! Privacidad: si no se puede ubicar el texto de una página (falla el OCR), el PDF censurado no
//! debe mostrarla con sus datos (tampoco si el OCR vuelve vacío). La página sale tapada entera y el informe la lista.
//! Sólo documentos sintéticos.

use anonimizer_core::detector::Options;
use anonimizer_core::document::Document;
use anonimizer_pdf::extract::{load_bytes, OcrMode};
use anonimizer_pdf::pdfium::{self, Doc, PdfiumLibraryBindingsAccessor};
use anonimizer_pdf::redact::{redact_pdf, redact_pdfs_combined, render_rgb, OcrWord, OcrWords, Rgb, Settings, Source};
use anonimizer_pdf::writer::synthetic_text_pdf;

struct FailingOcr;

/// Revisión de Codex: el OCR responde bien pero sin ninguna palabra.
struct EmptyOcr;

impl OcrWords for EmptyOcr {
    fn dpi(&self) -> f64 {
        72.0
    }
    fn recognize_words(&self, _: Rgb) -> Result<Vec<Vec<OcrWord>>, String> {
        Ok(vec![])
    }
}

impl OcrWords for FailingOcr {
    fn dpi(&self) -> f64 {
        72.0
    }
    fn recognize_words(&self, _: Rgb) -> Result<Vec<Vec<OcrWord>>, String> {
        Err("ocr_failed".into())
    }
}

fn pdfium_ok() -> bool {
    match pdfium::lock() {
        Ok(_) => true,
        Err(e) if std::env::var_os("ANONIMIZE_REQUIRE_PDFIUM").is_some() => panic!("{e}"),
        Err(_) => false,
    }
}

/// Fracción de píxeles claros de cada página del PDF de salida.
fn light_fraction(pdf: &[u8]) -> Vec<f64> {
    let lib = pdfium::lock().unwrap();
    let doc = Doc::open(lib.bindings(), pdf).unwrap();
    (0..doc.page_count())
        .map(|i| {
            let img = render_rgb(&doc.page(i).unwrap(), 1.0).unwrap();
            let light = img.data.chunks(3).filter(|p| p.iter().all(|&c| c > 100)).count();
            light as f64 / (img.width * img.height) as f64
        })
        .collect()
}

/// Documento leído de su capa de texto pero marcado como OCR (así el censurado pide OCR).
fn as_ocr(mut doc: Document) -> Document {
    doc.pages.iter_mut().for_each(|p| p.ocr = true);
    doc.ocr_engine = Some("falso".into());
    doc
}

const NOTE: [&str; 2] = ["Nombre: Juana Zxqwerty Ficticia", "Hemoglobina 13.1 g/dL"];

#[test]
fn a_page_whose_ocr_fails_is_hidden_entirely() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let data = synthetic_text_pdf(&NOTE);
    let doc = load_bytes("a.pdf", &data, OcrMode::Off, None, None).unwrap();
    let opts = Options::default();
    // Normal (capa de texto): se censura y la página se ve.
    let (ok_pdf, ok_report, _) = redact_pdf(&data, &doc, &opts, &Settings::default(), None).unwrap();
    assert!(ok_report["redactions"].as_u64().unwrap() >= 1);
    assert_eq!(ok_report["pages_hidden"], 0);
    assert!(light_fraction(&ok_pdf)[0] > 0.5, "la página normal debe verse");
    // El OCR falla (y también si no hay motor): la página sale negra entera.
    let ocr_doc = as_ocr(doc);
    for ocr in [Some(&FailingOcr as &dyn OcrWords), Some(&EmptyOcr), None] {
        let settings = Settings { ocr, ..Settings::default() };
        let (pdf, report, _) = redact_pdf(&data, &ocr_doc, &opts, &settings, None).unwrap();
        assert!(light_fraction(&pdf)[0] < 0.001, "la página con OCR fallido no debe mostrar su contenido");
        assert_eq!(report["page_errors"], serde_json::json!([1]));
        assert_eq!(report["pages_hidden"], 1);
        assert_eq!(report["pages"], 1);
    }
}

#[test]
fn combined_export_hides_only_the_failing_page() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let (d1, d2) = (synthetic_text_pdf(&NOTE), synthetic_text_pdf(&["Control de Juana Zxqwerty Ficticia"]));
    let doc1 = load_bytes("uno.pdf", &d1, OcrMode::Off, None, None).unwrap();
    let doc2 = as_ocr(load_bytes("dos.pdf", &d2, OcrMode::Off, None, None).unwrap());
    let sources = [Source { data: &d1, doc: &doc1 }, Source { data: &d2, doc: &doc2 }];
    for ocr in [&FailingOcr as &dyn OcrWords, &EmptyOcr] {
        let settings = Settings { ocr: Some(ocr), ..Settings::default() };
        let (pdf, report, _) = redact_pdfs_combined(&sources, &[&doc1, &doc2], &Options::default(), &settings, None).unwrap();
        let light = light_fraction(&pdf);
        assert!(light[0] > 0.5 && light[1] < 0.001, "{light:?}");
        assert_eq!(report["page_errors"], serde_json::json!([2]));
        assert_eq!(report["pages_hidden"], 1);
    }
}

/// OCR falso que devuelve las líneas de `NOTE` (con cajas inventadas). Las primeras `full`
/// llamadas devuelven todo; después sólo la línea clínica (se pierde al paciente).
struct PartialOcr {
    full: usize,
    calls: std::sync::atomic::AtomicUsize,
}

fn words(line: &str, top: f64) -> Vec<OcrWord> {
    let mut x = 50.0;
    line.split(' ')
        .map(|w| {
            let x0 = x;
            x += 8.0 * w.chars().count() as f64 + 4.0;
            (w.to_string(), x0, top, x - 4.0, top + 12.0)
        })
        .collect()
}

impl OcrWords for PartialOcr {
    fn dpi(&self) -> f64 {
        72.0
    }
    fn recognize_words(&self, _: Rgb) -> Result<Vec<Vec<OcrWord>>, String> {
        let n = self.calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let clinical = words(NOTE[1], 120.0);
        Ok(if n < self.full { vec![words(NOTE[0], 100.0), clinical] } else { vec![clinical] })
    }
}

#[test]
fn a_page_whose_ocr_loses_the_patient_is_hidden() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let data = synthetic_text_pdf(&NOTE);
    let doc = as_ocr(load_bytes("a.pdf", &data, OcrMode::Off, None, None).unwrap());
    let opts = Options::default();
    let full = PartialOcr { full: usize::MAX, calls: Default::default() };
    let (pdf, report, _) = redact_pdf(&data, &doc, &opts, &Settings { ocr: Some(&full), ..Settings::default() }, None).unwrap();
    assert_eq!(report["pages_hidden"], 0, "{report}");
    assert!(report["redactions"].as_u64().unwrap() >= 1);
    assert!(light_fraction(&pdf)[0] > 0.5);
    let partial = PartialOcr { full: 0, calls: Default::default() };
    let (pdf, report, _) = redact_pdf(&data, &doc, &opts, &Settings { ocr: Some(&partial), ..Settings::default() }, None).unwrap();
    assert!(light_fraction(&pdf)[0] < 0.001, "la página con datos sin ubicar no debe mostrarse");
    assert_eq!(report["page_errors"], serde_json::json!([1]));
    assert_eq!(report["pages_hidden"], 1);
}

#[test]
fn same_name_on_two_pages_partial_ocr_hides_only_that_page() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let (d1, d2) = (synthetic_text_pdf(&NOTE), synthetic_text_pdf(&NOTE));
    let doc1 = as_ocr(load_bytes("uno.pdf", &d1, OcrMode::Off, None, None).unwrap());
    let doc2 = as_ocr(load_bytes("dos.pdf", &d2, OcrMode::Off, None, None).unwrap());
    let sources = [Source { data: &d1, doc: &doc1 }, Source { data: &d2, doc: &doc2 }];
    let ocr = PartialOcr { full: 1, calls: Default::default() };
    let settings = Settings { ocr: Some(&ocr), ..Settings::default() };
    let (pdf, report, _) = redact_pdfs_combined(&sources, &[&doc1, &doc2], &Options::default(), &settings, None).unwrap();
    let light = light_fraction(&pdf);
    assert!(light[0] > 0.5 && light[1] < 0.001, "{light:?}");
    assert_eq!(report["page_errors"], serde_json::json!([2]));
    assert_eq!(report["pages_hidden"], 1);
}

/// Revisión de Codex: el paciente aparece dos veces en la página y el OCR pierde sólo la
/// segunda. Con `drop_last` el OCR falso devuelve todas las líneas menos la última.
struct RepeatOcr {
    lines: Vec<&'static str>,
    drop_last: bool,
}

impl OcrWords for RepeatOcr {
    fn dpi(&self) -> f64 {
        72.0
    }
    fn recognize_words(&self, _: Rgb) -> Result<Vec<Vec<OcrWord>>, String> {
        let keep = self.lines.len() - usize::from(self.drop_last);
        Ok(self.lines[..keep].iter().enumerate().map(|(i, l)| words(l, 100.0 + 20.0 * i as f64)).collect())
    }
}

const REPEATED: [&str; 3] = ["Nombre: Juana Zxqwerty Ficticia", "Hemoglobina 13.1 g/dL", "Control: Juana Zxqwerty Ficticia"];

#[test]
fn losing_the_second_occurrence_of_the_patient_hides_the_page() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let data = synthetic_text_pdf(&REPEATED);
    let doc = as_ocr(load_bytes("a.pdf", &data, OcrMode::Off, None, None).unwrap());
    let opts = Options::default();
    let full = RepeatOcr { lines: REPEATED.to_vec(), drop_last: false };
    let (_, control, _) = redact_pdf(&data, &doc, &opts, &Settings { ocr: Some(&full), ..Settings::default() }, None).unwrap();
    assert_eq!(control["pages_hidden"], 0, "{control}");
    let partial = RepeatOcr { lines: REPEATED.to_vec(), drop_last: true };
    let (pdf, report, _) = redact_pdf(&data, &doc, &opts, &Settings { ocr: Some(&partial), ..Settings::default() }, None).unwrap();
    assert!(light_fraction(&pdf)[0] < 0.001, "una aparición sin tapar no debe quedar visible");
    assert_eq!(report["page_errors"], serde_json::json!([1]));
    assert_eq!(report["pages_hidden"], 1);

    // Agrupada: sólo se tapa la página que perdió la aparición.
    let d1 = synthetic_text_pdf(&NOTE);
    let doc1 = load_bytes("uno.pdf", &d1, OcrMode::Off, None, None).unwrap();
    let sources = [Source { data: &d1, doc: &doc1 }, Source { data: &data, doc: &doc }];
    let settings = Settings { ocr: Some(&partial), ..Settings::default() };
    let (pdf, report, _) = redact_pdfs_combined(&sources, &[&doc1, &doc], &opts, &settings, None).unwrap();
    let light = light_fraction(&pdf);
    assert!(light[0] > 0.5 && light[1] < 0.001, "{light:?}");
    assert_eq!(report["page_errors"], serde_json::json!([2]));
}

/// Revisión de Codex: el OCR pierde la última línea y repite la primera en el mismo lugar.
struct DuplicateFirstOcr;

impl OcrWords for DuplicateFirstOcr {
    fn dpi(&self) -> f64 {
        72.0
    }
    fn recognize_words(&self, _: Rgb) -> Result<Vec<Vec<OcrWord>>, String> {
        let mut lines: Vec<Vec<OcrWord>> =
            REPEATED[..2].iter().enumerate().map(|(i, l)| words(l, 100.0 + 20.0 * i as f64)).collect();
        lines.push(lines[0].clone());
        Ok(lines)
    }
}

#[test]
fn two_detections_in_the_same_place_do_not_cover_two_occurrences() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let data = synthetic_text_pdf(&REPEATED);
    let doc = as_ocr(load_bytes("a.pdf", &data, OcrMode::Off, None, None).unwrap());
    let opts = Options::default();
    let settings = Settings { ocr: Some(&DuplicateFirstOcr), ..Settings::default() };
    let (pdf, report, _) = redact_pdf(&data, &doc, &opts, &settings, None).unwrap();
    assert!(light_fraction(&pdf)[0] < 0.001, "la segunda aparición quedaría visible");
    assert_eq!(report["page_errors"], serde_json::json!([1]));
    let d1 = synthetic_text_pdf(&NOTE);
    let doc1 = load_bytes("uno.pdf", &d1, OcrMode::Off, None, None).unwrap();
    let sources = [Source { data: &d1, doc: &doc1 }, Source { data: &data, doc: &doc }];
    let (pdf, report, _) = redact_pdfs_combined(&sources, &[&doc1, &doc], &opts, &settings, None).unwrap();
    let light = light_fraction(&pdf);
    assert!(light[0] > 0.5 && light[1] < 0.001, "{light:?}");
    assert_eq!(report["page_errors"], serde_json::json!([2]));
}

/// Revisión de Codex: como `DuplicateFirstOcr`, con la copia corrida 0,25 pt. Con `real` devuelve
/// las tres líneas reales (control: dos apariciones en líneas próximas, sin solaparse).
struct ShiftedOcr {
    real: bool,
}

impl OcrWords for ShiftedOcr {
    fn dpi(&self) -> f64 {
        72.0
    }
    fn recognize_words(&self, _: Rgb) -> Result<Vec<Vec<OcrWord>>, String> {
        let line = |i: usize| words(REPEATED[i], 100.0 + 14.0 * i as f64);
        if self.real {
            return Ok(vec![line(0), line(1), line(2)]);
        }
        let copy = line(0).into_iter().map(|(t, x0, top, x1, bottom)| (t, x0 + 0.25, top, x1 + 0.25, bottom)).collect();
        Ok(vec![line(0), line(1), copy])
    }
}

#[test]
fn a_slightly_shifted_duplicate_does_not_cover_a_lost_occurrence() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let data = synthetic_text_pdf(&REPEATED);
    let doc = as_ocr(load_bytes("a.pdf", &data, OcrMode::Off, None, None).unwrap());
    let opts = Options::default();
    let real = Settings { ocr: Some(&ShiftedOcr { real: true }), ..Settings::default() };
    let (pdf, report, _) = redact_pdf(&data, &doc, &opts, &real, None).unwrap();
    assert_eq!(report["pages_hidden"], 0, "control: líneas próximas sin solaparse son dos zonas: {report}");
    assert!(light_fraction(&pdf)[0] > 0.5);
    let shifted = Settings { ocr: Some(&ShiftedOcr { real: false }), ..Settings::default() };
    let (pdf, report, _) = redact_pdf(&data, &doc, &opts, &shifted, None).unwrap();
    assert!(light_fraction(&pdf)[0] < 0.001, "la segunda aparición quedaría visible");
    assert_eq!(report["page_errors"], serde_json::json!([1]));
    let d1 = synthetic_text_pdf(&NOTE);
    let doc1 = load_bytes("uno.pdf", &d1, OcrMode::Off, None, None).unwrap();
    let sources = [Source { data: &d1, doc: &doc1 }, Source { data: &data, doc: &doc }];
    let (pdf, report, _) = redact_pdfs_combined(&sources, &[&doc1, &doc], &opts, &shifted, None).unwrap();
    let light = light_fraction(&pdf);
    assert!(light[0] > 0.5 && light[1] < 0.001, "{light:?}");
    assert_eq!(report["page_errors"], serde_json::json!([2]));
}

/// OCR de la primera lectura que no ve nada (o falla) en la página escaneada.
struct BlindOcr {
    fail: bool,
}

impl anonimizer_pdf::OcrEngine for BlindOcr {
    fn name(&self) -> &str {
        "falso"
    }
    fn dpi(&self) -> f64 {
        72.0
    }
    fn recognize_lines(&self, _: Rgb) -> Result<Vec<String>, String> {
        if self.fail { Err("motor caído (simulado)".into()) } else { Ok(vec![]) }
    }
}

/// PDF sólo de imágenes: un escaneo con el paciente y una página realmente blanca.
fn scan_and_blank() -> Vec<u8> {
    let (a, b) = (synthetic_text_pdf(&NOTE), synthetic_text_pdf(&[]));
    let da = load_bytes("a.pdf", &a, OcrMode::Off, None, None).unwrap();
    let db = load_bytes("b.pdf", &b, OcrMode::Off, None, None).unwrap();
    let nothing = Options { only_custom: true, ..Options::default() }; // no tapa nada
    let settings = Settings { labels: false, ..Settings::default() };
    let sources = [Source { data: &a, doc: &da }, Source { data: &b, doc: &db }];
    redact_pdfs_combined(&sources, &[&da, &db], &nothing, &settings, None).unwrap().0
}

#[test]
fn a_scanned_page_whose_first_ocr_saw_nothing_is_hidden() {
    // Revisión de Codex: la primera lectura no reconoce nada en el escaneo (ocr=false, página
    // vacía); al exportar no hay texto que ubicar, pero la página muestra al paciente.
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let scan = scan_and_blank();
    let clinical = synthetic_text_pdf(&["Hemoglobina 13.1 g/dL", "Control en 3 meses"]);
    let doc1 = load_bytes("uno.pdf", &clinical, OcrMode::Off, None, None).unwrap();
    for fail in [false, true] {
        let doc = load_bytes("escaneo.pdf", &scan, OcrMode::Auto, Some(&BlindOcr { fail }), None).unwrap();
        assert!(doc.pages[0].empty() && !doc.pages[0].ocr, "la lectura no vio nada en el escaneo");
        let (pdf, report, _) = redact_pdf(&scan, &doc, &Options::default(), &Settings::default(), None).unwrap();
        let light = light_fraction(&pdf);
        assert!(light[0] < 0.001 && light[1] > 0.99, "escaneo tapado, página blanca intacta: {light:?}");
        assert_eq!(report["page_errors"], serde_json::json!([1]));
        assert_eq!(report["pages_hidden"], 1);
        let sources = [Source { data: &clinical, doc: &doc1 }, Source { data: &scan, doc: &doc }];
        let (pdf, report, _) = redact_pdfs_combined(&sources, &[&doc1, &doc], &Options::default(), &Settings::default(), None).unwrap();
        let light = light_fraction(&pdf);
        assert!(light[0] > 0.5 && light[1] < 0.001 && light[2] > 0.99, "{light:?}");
        assert_eq!(report["page_errors"], serde_json::json!([2]));
    }
}

/// Revisión de Codex: escaneo de muy bajo contraste (trazos gris 225 sobre blanco) y página
/// blanca, como imágenes JPEG sin capa de texto.
fn faint_scan_and_blank() -> Vec<u8> {
    use anonimizer_pdf::writer::{write_pdf, JpegPage};
    use jpeg_encoder::{ColorType, Encoder};
    let (w, h) = (595usize, 842usize);
    let page = |faint: bool| {
        let mut px = vec![255u8; w * h * 3];
        if faint {
            for y in 100..112 {
                for x in (60..400).filter(|x| x % 9 < 6) {
                    px[(y * w + x) * 3..(y * w + x) * 3 + 3].fill(225);
                }
            }
        }
        let mut jpeg = vec![];
        Encoder::new(&mut jpeg, 95).encode(&px, w as u16, h as u16, ColorType::Rgb).unwrap();
        JpegPage { width_pt: w as f64, height_pt: h as f64, jpeg, pixel_width: w as u32, pixel_height: h as u32, gray: false }
    };
    write_pdf(&[page(true), page(false)])
}

/// Valor de gris si la página es de un solo color.
fn uniform(pdf: &[u8], index: usize) -> Option<u8> {
    let lib = pdfium::lock().unwrap();
    let doc = Doc::open(lib.bindings(), pdf).unwrap();
    let img = render_rgb(&doc.page(index).unwrap(), 1.0).unwrap();
    let first = img.data[0];
    img.data.iter().all(|&c| c == first).then_some(first)
}

#[test]
fn a_faint_scan_without_verifiable_text_is_replaced_by_a_uniform_page() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let scan = faint_scan_and_blank();
    let doc = load_bytes("tenue.pdf", &scan, OcrMode::Auto, Some(&BlindOcr { fail: false }), None).unwrap();
    assert!(doc.pages[0].empty());
    let (pdf, report, _) = redact_pdf(&scan, &doc, &Options::default(), &Settings::default(), None).unwrap();
    assert_eq!((uniform(&pdf, 0), uniform(&pdf, 1)), (Some(0), Some(255)), "escaneo negro, blanca limpia");
    assert_eq!(report["page_errors"], serde_json::json!([1]));
    let clinical = synthetic_text_pdf(&["Hemoglobina 13.1 g/dL"]);
    let doc1 = load_bytes("uno.pdf", &clinical, OcrMode::Off, None, None).unwrap();
    let sources = [Source { data: &clinical, doc: &doc1 }, Source { data: &scan, doc: &doc }];
    let (pdf, report, _) = redact_pdfs_combined(&sources, &[&doc1, &doc], &Options::default(), &Settings::default(), None).unwrap();
    assert!(light_fraction(&pdf)[0] > 0.5);
    assert_eq!((uniform(&pdf, 1), uniform(&pdf, 2)), (Some(0), Some(255)));
    assert_eq!(report["page_errors"], serde_json::json!([2]));
}

/// Revisión de Codex: página A4 con un escaneo de página completa (el paciente, en negro) y,
/// si `footer`, un pie de página con texto nativo («Pagina 2»).
fn hybrid_page(footer: bool) -> Vec<u8> {
    hybrid_page_with(if footer { Some("Pagina 2") } else { None }, false)
}

const LONG_FOOTER: &str = "Informe clinico confidencial - Pagina 2";

/// `strip`: en lugar del escaneo de página completa, sólo una franja arriba (21 % de la página).
fn hybrid_page_with(footer: Option<&str>, strip: bool) -> Vec<u8> {
    scan_of(&NOTE, footer, strip)
}

/// PDF de imagen: `lines` renderizadas (sin capa de texto), con `footer` nativo opcional.
fn scan_of(lines: &[&str], footer: Option<&str>, strip: bool) -> Vec<u8> {
    scan_edited(lines, footer, strip, &|_| {})
}

/// Como `scan_of`, pero `edit` retoca los píxeles del escaneo (1 px = 1 pt) antes de guardarlo.
fn scan_edited(lines: &[&str], footer: Option<&str>, strip: bool, edit: &dyn Fn(&mut Rgb)) -> Vec<u8> {
    use jpeg_encoder::{ColorType, Encoder};
    let note = synthetic_text_pdf(lines);
    let lib = pdfium::lock().unwrap();
    let doc = Doc::open(lib.bindings(), &note).unwrap();
    let mut scan = render_rgb(&doc.page(0).unwrap(), 1.0).unwrap();
    edit(&mut scan);
    drop(doc);
    drop(lib);
    let scan = if strip {
        let rows = scan.height * 180 / 842;
        Rgb { width: scan.width, height: rows, data: scan.data[..scan.width * rows * 3].to_vec() }
    } else {
        scan
    };
    let place = if strip { "595 0 0 180 0 662" } else { "595 0 0 842 0 0" };
    let mut jpeg = vec![];
    Encoder::new(&mut jpeg, 90).encode(&scan.data, scan.width as u16, scan.height as u16, ColorType::Rgb).unwrap();
    let text = footer.map(|f| format!("BT /F1 10 Tf 1 0 0 1 45 32 Tm ({f}) Tj ET\n")).unwrap_or_default();
    let ops = format!("q {place} cm /Im0 Do Q\n{text}");
    let mut image = format!(
        "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
        scan.width, scan.height, jpeg.len()
    )
    .into_bytes();
    image.extend_from_slice(&jpeg);
    image.extend_from_slice(b"\nendstream");
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /XObject << /Im0 5 0 R >> /Font << /F1 6 0 R >> >> /Contents 4 0 R >>".to_vec(),
        format!("<< /Length {} >>\nstream\n{ops}endstream", ops.len()).into_bytes(),
        image,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec(),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = vec![];
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
    out
}

#[test]
fn a_scan_with_a_native_footer_whose_first_ocr_failed_is_hidden() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let clinical = synthetic_text_pdf(&["Hemoglobina 13.1 g/dL", "Control en 3 meses"]);
    let doc1 = load_bytes("uno.pdf", &clinical, OcrMode::Off, None, None).unwrap();
    for footer in [true, false] {
        let data = hybrid_page(footer);
        for fail in [false, true] {
            let doc = load_bytes("hibrido.pdf", &data, OcrMode::Auto, Some(&BlindOcr { fail }), None).unwrap();
            assert!(doc.pages[0].ocr_failed && !doc.pages[0].ocr);
            assert_eq!(doc.pages[0].empty(), !footer, "con pie, la página conserva su texto nativo");
            let (pdf, report, _) = redact_pdf(&data, &doc, &Options::default(), &Settings::default(), None).unwrap();
            assert_eq!(uniform(&pdf, 0), Some(0), "el escaneo no verificado no debe mostrarse (pie: {footer})");
            assert_eq!(report["page_errors"], serde_json::json!([1]));
            let sources = [Source { data: &clinical, doc: &doc1 }, Source { data: &data, doc: &doc }];
            let (pdf, report, _) = redact_pdfs_combined(&sources, &[&doc1, &doc], &Options::default(), &Settings::default(), None).unwrap();
            assert!(light_fraction(&pdf)[0] > 0.5);
            assert_eq!(uniform(&pdf, 1), Some(0));
            assert_eq!(report["page_errors"], serde_json::json!([2]));
        }
    }
}

/// OCR de la primera lectura que devuelve las líneas dadas.
struct LinesOcr(Vec<&'static str>);

impl anonimizer_pdf::OcrEngine for LinesOcr {
    fn name(&self) -> &str {
        "falso"
    }
    fn dpi(&self) -> f64 {
        72.0
    }
    fn recognize_lines(&self, _: Rgb) -> Result<Vec<String>, String> {
        Ok(self.0.iter().map(|l| l.to_string()).collect())
    }
}

#[test]
fn a_scan_whose_ocr_only_reads_the_native_footer_is_hidden() {
    // Revisión de Codex: el OCR sólo lee el pie «Pagina 2»; la imagen con el paciente quedó sin
    // leer y no debe exportarse aunque el pie se ubique bien.
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let data = hybrid_page(true);
    let doc = load_bytes("hibrido.pdf", &data, OcrMode::Auto, Some(&LinesOcr(vec!["Pagina 2"])), None).unwrap();
    assert!(doc.pages[0].ocr_failed && !doc.pages[0].ocr);
    let (pdf, report, _) = redact_pdf(&data, &doc, &Options::default(), &Settings::default(), None).unwrap();
    assert_eq!(uniform(&pdf, 0), Some(0));
    assert_eq!(report["page_errors"], serde_json::json!([1]));
    let clinical = synthetic_text_pdf(&["Hemoglobina 13.1 g/dL"]);
    let doc1 = load_bytes("uno.pdf", &clinical, OcrMode::Off, None, None).unwrap();
    let sources = [Source { data: &clinical, doc: &doc1 }, Source { data: &data, doc: &doc }];
    let (pdf, report, _) = redact_pdfs_combined(&sources, &[&doc1, &doc], &Options::default(), &Settings::default(), None).unwrap();
    assert_eq!(uniform(&pdf, 1), Some(0));
    assert_eq!(report["page_errors"], serde_json::json!([2]));
    // Control: si el OCR lee la imagen además del pie, la página se usa como OCR normal.
    let read = LinesOcr(vec!["Nombre: Juana Zxqwerty Ficticia", "Pagina 2"]);
    let doc = load_bytes("hibrido.pdf", &data, OcrMode::Auto, Some(&read), None).unwrap();
    assert!(doc.pages[0].ocr && !doc.pages[0].ocr_failed);
}

#[test]
fn a_scan_with_a_long_native_footer_is_covered_without_ocr() {
    // Revisión de Codex: con un pie de 25 caracteres o más, el modo automático no hace OCR y el
    // escaneo no se verifica. Al exportar se tapa la imagen (la página de texto sigue visible).
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let data = hybrid_page_with(Some(LONG_FOOTER), false);
    let doc = load_bytes("hibrido.pdf", &data, OcrMode::Auto, Some(&BlindOcr { fail: false }), None).unwrap();
    assert!(!doc.pages[0].ocr && !doc.pages[0].ocr_failed && !doc.pages[0].empty());
    let (pdf, report, _) = redact_pdf(&data, &doc, &Options::default(), &Settings::default(), None).unwrap();
    assert!(light_fraction(&pdf)[0] < 0.001, "el escaneo no verificado no debe mostrarse");
    assert_eq!(report["images_covered"], serde_json::json!(1));
    assert_eq!(report["page_errors"], serde_json::json!([]));
    let clinical = synthetic_text_pdf(&["Hemoglobina 13.1 g/dL"]);
    let doc1 = load_bytes("uno.pdf", &clinical, OcrMode::Off, None, None).unwrap();
    let sources = [Source { data: &clinical, doc: &doc1 }, Source { data: &data, doc: &doc }];
    let (pdf, _, _) = redact_pdfs_combined(&sources, &[&doc1, &doc], &Options::default(), &Settings::default(), None).unwrap();
    let light = light_fraction(&pdf);
    assert!(light[0] > 0.5 && light[1] < 0.001);
    // Con OCR forzado que sólo lee el pie largo, la página se tapa entera.
    let doc = load_bytes("hibrido.pdf", &data, OcrMode::Force, Some(&LinesOcr(vec![LONG_FOOTER])), None).unwrap();
    assert!(doc.pages[0].ocr_failed && !doc.pages[0].ocr);
    let (pdf, report, _) = redact_pdf(&data, &doc, &Options::default(), &Settings::default(), None).unwrap();
    assert_eq!(uniform(&pdf, 0), Some(0));
    assert_eq!(report["page_errors"], serde_json::json!([1]));
}

#[test]
fn forced_ocr_matching_a_short_text_page_without_image_keeps_it() {
    // Revisión de Codex (regresión): página sólo de texto breve, sin imagen, cuyo OCR coincide
    // con el texto nativo: no se marca como fallida.
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let data = synthetic_text_pdf(&["Informe clinico normal"]);
    let doc = load_bytes("breve.pdf", &data, OcrMode::Force, Some(&LinesOcr(vec!["Informe clinico normal"])), None).unwrap();
    assert!(!doc.pages[0].ocr_failed);
}

#[test]
fn forced_ocr_that_only_reads_the_footer_hides_a_small_scanned_strip() {
    // Revisión de Codex: franja escaneada (21 % de la página) con el paciente y un pie largo que
    // el OCR sí lee. La franja no se verificó: la página se tapa (individual y agrupada).
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let data = hybrid_page_with(Some(LONG_FOOTER), true);
    let doc = load_bytes("franja.pdf", &data, OcrMode::Force, Some(&LinesOcr(vec![LONG_FOOTER])), None).unwrap();
    assert!(doc.pages[0].ocr_failed && !doc.pages[0].ocr);
    let (pdf, report, _) = redact_pdf(&data, &doc, &Options::default(), &Settings::default(), None).unwrap();
    assert_eq!(uniform(&pdf, 0), Some(0));
    assert_eq!(report["page_errors"], serde_json::json!([1]));
    let clinical = synthetic_text_pdf(&["Hemoglobina 13.1 g/dL"]);
    let doc1 = load_bytes("uno.pdf", &clinical, OcrMode::Off, None, None).unwrap();
    let sources = [Source { data: &clinical, doc: &doc1 }, Source { data: &data, doc: &doc }];
    let (pdf, report, _) = redact_pdfs_combined(&sources, &[&doc1, &doc], &Options::default(), &Settings::default(), None).unwrap();
    assert!(light_fraction(&pdf)[0] > 0.5);
    assert_eq!(uniform(&pdf, 1), Some(0));
    assert_eq!(report["page_errors"], serde_json::json!([2]));
}

/// OCR de la exportación que devuelve las palabras dadas (cajas en puntos, marco mostrado).
struct FixedWords(Vec<Vec<OcrWord>>);

impl OcrWords for FixedWords {
    fn dpi(&self) -> f64 {
        72.0
    }
    fn recognize_words(&self, _: Rgb) -> Result<Vec<Vec<OcrWord>>, String> {
        Ok(self.0.clone())
    }
}

/// Palabras del pie con cajas dentro de la zona real del pie (x 46–200, Helvetica 10 en y=32).
fn footer_words(line: &str) -> Vec<Vec<OcrWord>> {
    let n = line.chars().count() as f64;
    let mut x = 46.0;
    let step = 154.0 / n;
    vec![line
        .split(' ')
        .map(|w| {
            let x0 = x;
            x += step * (w.chars().count() as f64 + 1.0);
            (w.to_string(), x0, 802.0, x0 + step * w.chars().count() as f64, 810.0)
        })
        .collect()]
}

/// Fracción de píxeles claros en el 20 % superior de la página `index`.
fn top_light(pdf: &[u8], index: usize) -> f64 {
    let lib = pdfium::lock().unwrap();
    let doc = Doc::open(lib.bindings(), pdf).unwrap();
    let img = render_rgb(&doc.page(index).unwrap(), 1.0).unwrap();
    let rows = img.height / 5;
    let px = &img.data[..img.width * rows * 3];
    px.chunks(3).filter(|p| p.iter().map(|&c| c as u32).sum::<u32>() / 3 > 100).count() as f64 / (img.width * rows) as f64
}

#[test]
fn a_misread_footer_is_not_evidence_that_the_scan_was_read() {
    // Revisión de Codex: el OCR sólo lee el pie y con una letra mal («Paglna»). La palabra nueva
    // hace aceptar el OCR, pero ninguna caja leída cae en la imagen fuera del texto nativo: la
    // imagen se tapa (individual y agrupada).
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let misread = LONG_FOOTER.replace("Pagina", "Paglna");
    let footer = footer_words(&misread);
    let clinical = synthetic_text_pdf(&["Hemoglobina 13.1 g/dL"]);
    let doc1 = load_bytes("uno.pdf", &clinical, OcrMode::Off, None, None).unwrap();
    for strip in [true, false] {
        let data = hybrid_page_with(Some(LONG_FOOTER), strip);
        let first = LinesOcr(vec![Box::leak(misread.clone().into_boxed_str())]);
        let doc = load_bytes("franja.pdf", &data, OcrMode::Force, Some(&first), None).unwrap();
        assert!(doc.pages[0].ocr, "la palabra mal leída hace aceptar el OCR");
        let ocr = FixedWords(footer.clone());
        let settings = Settings { ocr: Some(&ocr), ..Default::default() };
        let (pdf, report, _) = redact_pdf(&data, &doc, &Options::default(), &settings, None).unwrap();
        assert!(top_light(&pdf, 0) < 0.001, "la imagen no leída no debe mostrarse (franja: {strip})");
        assert_eq!(report["images_covered"], serde_json::json!(1));
        let sources = [Source { data: &clinical, doc: &doc1 }, Source { data: &data, doc: &doc }];
        let (pdf, _, _) = redact_pdfs_combined(&sources, &[&doc1, &doc], &Options::default(), &settings, None).unwrap();
        assert!(light_fraction(&pdf)[0] > 0.5 && top_light(&pdf, 1) < 0.001);
    }
    // Control: una palabra leída dentro de la imagen la deja visible.
    let data = hybrid_page_with(Some(LONG_FOOTER), true);
    let first = LinesOcr(vec!["Hallazgo", LONG_FOOTER]);
    let doc = load_bytes("franja.pdf", &data, OcrMode::Force, Some(&first), None).unwrap();
    let ocr = FixedWords([vec![vec![("Hallazgo".into(), 80.0, 135.0, 150.0, 150.0)]], footer_words(LONG_FOOTER)].concat());
    let settings = Settings { ocr: Some(&ocr), ..Default::default() };
    let (_, report, _) = redact_pdf(&data, &doc, &Options::default(), &settings, None).unwrap();
    assert!(report.get("images_covered").is_none());
    assert_eq!(report["page_errors"], serde_json::json!([]));
}

/// Píxeles claros de la salida dentro del rectángulo que ocupa la tinta del original en las filas
/// `rows` (puntos). 0 = el rectángulo quedó tapado entero, fondo incluido.
fn light_in_ink_box(original: &[u8], out: &[u8], index_out: usize, rows: std::ops::Range<usize>) -> usize {
    let lib = pdfium::lock().unwrap();
    let src = Doc::open(lib.bindings(), original).unwrap();
    let src = render_rgb(&src.page(0).unwrap(), 1.0).unwrap();
    let dst = Doc::open(lib.bindings(), out).unwrap();
    let dst = render_rgb(&dst.page(index_out).unwrap(), 1.0).unwrap();
    let gray = |img: &Rgb, x: usize, y: usize| {
        let i = (y * img.width + x) * 3;
        img.data[i..i + 3].iter().map(|&c| c as u32).sum::<u32>() / 3
    };
    let ink: Vec<(usize, usize)> =
        rows.flat_map(|y| (0..src.width).map(move |x| (x, y))).filter(|&(x, y)| gray(&src, x, y) < 128).collect();
    assert!(!ink.is_empty(), "las filas del original deben tener tinta");
    let (x0, x1) = (ink.iter().map(|p| p.0).min().unwrap(), ink.iter().map(|p| p.0).max().unwrap());
    let (y0, y1) = (ink.iter().map(|p| p.1).min().unwrap(), ink.iter().map(|p| p.1).max().unwrap());
    (y0..=y1).flat_map(|y| (x0..=x1).map(move |x| (x, y))).filter(|&(x, y)| gray(&dst, x, y) > 128).count()
}

#[test]
fn lines_the_ocr_did_not_read_inside_a_scan_are_covered() {
    // Revisión de Codex: el OCR sólo lee la línea clínica y el pie; la línea del paciente, dentro
    // de la imagen, quedó sin leer y se tapa con una superficie uniforme (fondo incluido),
    // individual y agrupada. El original sin tocar no pasa la misma comprobación.
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let misread = LONG_FOOTER.replace("Pagina", "Paglna");
    let first = LinesOcr(vec![NOTE[1], Box::leak(misread.clone().into_boxed_str())]);
    // Cajas reales de «Hemoglobina 13.1 g/dL» (Helvetica 14 en x=80, línea base y=678).
    let clinical_line = vec![
        ("Hemoglobina".to_string(), 80.0, 150.0, 162.0, 167.0),
        ("13.1".to_string(), 166.0, 150.0, 193.0, 167.0),
        ("g/dL".to_string(), 197.0, 150.0, 228.0, 167.0),
    ];
    let ocr = FixedWords([vec![clinical_line], footer_words(&misread)].concat());
    let settings = Settings { ocr: Some(&ocr), ..Default::default() };
    let other = synthetic_text_pdf(&["Control en 3 meses"]);
    let doc1 = load_bytes("uno.pdf", &other, OcrMode::Off, None, None).unwrap();
    for strip in [false, true] {
        let data = hybrid_page_with(Some(LONG_FOOTER), strip);
        let doc = load_bytes("hibrido.pdf", &data, OcrMode::Force, Some(&first), None).unwrap();
        assert!(doc.pages[0].ocr);
        let (pdf, _, _) = redact_pdf(&data, &doc, &Options::default(), &settings, None).unwrap();
        assert!(light_in_ink_box(&data, &data, 0, 125..149) > 0, "control: el original se lee");
        assert_eq!(light_in_ink_box(&data, &pdf, 0, 125..149), 0, "la línea sin leer debe quedar tapada (franja: {strip})");
        assert!(light_in_ink_box(&data, &pdf, 0, 150..170) > 0, "la línea leída sigue visible");
        let sources = [Source { data: &other, doc: &doc1 }, Source { data: &data, doc: &doc }];
        let (pdf, _, _) = redact_pdfs_combined(&sources, &[&doc1, &doc], &Options::default(), &settings, None).unwrap();
        assert_eq!(light_in_ink_box(&data, &pdf, 1, 125..149), 0);
    }
}

/// Tramos con tinta (columnas, en puntos) en las filas `rows` de la página 0 de `pdf`: cada
/// palabra es un tramo; un hueco de más de 5 pt separa tramos.
fn ink_runs(pdf: &[u8], rows: std::ops::Range<usize>) -> Vec<(usize, usize)> {
    let lib = pdfium::lock().unwrap();
    let doc = Doc::open(lib.bindings(), pdf).unwrap();
    let img = render_rgb(&doc.page(0).unwrap(), 1.0).unwrap();
    let ink = |x: usize| rows.clone().any(|y| img.data[(y * img.width + x) * 3..][..3].iter().any(|&c| c < 128));
    let mut runs: Vec<(usize, usize)> = vec![];
    for x in (0..img.width).filter(|&x| ink(x)) {
        match runs.last_mut() {
            Some(r) if x <= r.1 + 5 => r.1 = x,
            _ => runs.push((x, x)),
        }
    }
    runs
}

/// Píxeles claros de la página `index` dentro del rectángulo (x0, y0, x1, y1) en puntos.
fn light_in(pdf: &[u8], index: usize, (x0, y0, x1, y1): (usize, usize, usize, usize)) -> usize {
    let lib = pdfium::lock().unwrap();
    let doc = Doc::open(lib.bindings(), pdf).unwrap();
    let img = render_rgb(&doc.page(index).unwrap(), 1.0).unwrap();
    (y0..=y1)
        .flat_map(|y| (x0..=x1).map(move |x| (x, y)))
        .filter(|&(x, y)| img.data[(y * img.width + x) * 3..][..3].iter().map(|&c| c as u32).sum::<u32>() / 3 > 128)
        .count()
}

#[test]
fn an_unread_value_between_two_read_words_is_covered() {
    // Revisión de Codex: el OCR lee «Ingreso» y «Estable» pero no el RUT que hay entre ambos. Sólo
    // las palabras leídas quedan visibles; el RUT se tapa entero (individual y agrupada).
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let data = scan_of(&["Ingreso          RUT: 15.234.567-K          Estable"], None, false);
    let rows = 128..148; // línea base en y=700 (Helvetica 14)
    let runs = ink_runs(&data, rows.clone());
    assert_eq!(runs.len(), 4, "Ingreso, RUT:, 15.234.567-K, Estable: {runs:?}");
    let word = |r: (usize, usize), t: &str| (t.to_string(), r.0 as f64, 131.0, r.1 as f64 + 1.0, 146.0);
    let ocr = FixedWords(vec![vec![word(runs[0], "Ingreso"), word(runs[3], "Estable")]]);
    let settings = Settings { ocr: Some(&ocr), ..Default::default() };
    let first = LinesOcr(vec!["Ingreso Estable"]);
    let doc = load_bytes("hueco.pdf", &data, OcrMode::Force, Some(&first), None).unwrap();
    assert!(doc.pages[0].ocr);
    let rut = (runs[1].0, 131, runs[2].1, 146);
    assert!(light_in(&data, 0, rut) > 0, "control: en el original se ve el RUT");
    let (pdf, _, _) = redact_pdf(&data, &doc, &Options::default(), &settings, None).unwrap();
    assert_eq!(light_in(&pdf, 0, rut), 0, "el RUT sin leer debe quedar tapado entero");
    assert!(light_in(&pdf, 0, (runs[0].0, 131, runs[0].1, 146)) > 0, "«Ingreso» sigue visible");
    assert!(light_in(&pdf, 0, (runs[3].0, 131, runs[3].1, 146)) > 0, "«Estable» sigue visible");
    let other = synthetic_text_pdf(&["Control en 3 meses"]);
    let doc1 = load_bytes("uno.pdf", &other, OcrMode::Off, None, None).unwrap();
    let sources = [Source { data: &other, doc: &doc1 }, Source { data: &data, doc: &doc }];
    let (pdf, _, _) = redact_pdfs_combined(&sources, &[&doc1, &doc], &Options::default(), &settings, None).unwrap();
    assert_eq!(light_in(&pdf, 1, rut), 0);
}

/// Diferencia entre el píxel más claro y el más oscuro (gris) de la página `index` dentro del
/// rectángulo (x0, y0, x1, y1) en puntos. 0 = uniforme.
fn spread(pdf: &[u8], index: usize, (x0, y0, x1, y1): (usize, usize, usize, usize)) -> u32 {
    let lib = pdfium::lock().unwrap();
    let doc = Doc::open(lib.bindings(), pdf).unwrap();
    let img = render_rgb(&doc.page(index).unwrap(), 1.0).unwrap();
    let grays: Vec<u32> = (y0..=y1)
        .flat_map(|y| (x0..=x1).map(move |x| (x, y)))
        .map(|(x, y)| img.data[(y * img.width + x) * 3..][..3].iter().map(|&c| c as u32).sum::<u32>() / 3)
        .collect();
    grays.iter().max().unwrap() - grays.iter().min().unwrap()
}

const GAP_LINE: &str = "Ingreso          RUT: 15.234.567-K          Estable";

#[test]
fn a_faint_unread_value_is_covered_even_after_raising_contrast() {
    // Revisión de Codex: el RUT en gris claro (230) entre dos palabras leídas. Debe quedar bajo una
    // superficie uniforme (ningún ajuste de contraste lo recupera), individual y agrupada.
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let runs = ink_runs(&scan_of(&[GAP_LINE], None, false), 128..148);
    assert_eq!(runs.len(), 4, "{runs:?}");
    let (rx0, rx1) = (runs[1].0, runs[2].1);
    let data = scan_edited(&[GAP_LINE], None, false, &|img: &mut Rgb| {
        for y in 120..156 {
            for x in rx0 - 2..=rx1 + 2 {
                let i = (y * img.width + x) * 3;
                for c in &mut img.data[i..i + 3] {
                    *c = 230 + (*c as u32 * 25 / 255) as u8; // negro → 230, blanco → 255
                }
            }
        }
    });
    let word = |r: (usize, usize), t: &str| (t.to_string(), r.0 as f64, 131.0, r.1 as f64 + 1.0, 146.0);
    let ocr = FixedWords(vec![vec![word(runs[0], "Ingreso"), word(runs[3], "Estable")]]);
    let settings = Settings { ocr: Some(&ocr), ..Default::default() };
    let doc = load_bytes("tenue.pdf", &data, OcrMode::Force, Some(&LinesOcr(vec!["Ingreso Estable"])), None).unwrap();
    let rut = (rx0, 131, rx1, 146);
    assert!(spread(&data, 0, rut) > 10, "control: el RUT tenue se distingue en el original");
    let (pdf, _, _) = redact_pdf(&data, &doc, &Options::default(), &settings, None).unwrap();
    assert!(spread(&pdf, 0, rut) <= 2, "el RUT tenue debe quedar bajo una superficie uniforme");
    let other = synthetic_text_pdf(&["Control en 3 meses"]);
    let doc1 = load_bytes("uno.pdf", &other, OcrMode::Off, None, None).unwrap();
    let sources = [Source { data: &other, doc: &doc1 }, Source { data: &data, doc: &doc }];
    let (pdf, _, _) = redact_pdfs_combined(&sources, &[&doc1, &doc], &Options::default(), &settings, None).unwrap();
    assert!(spread(&pdf, 1, rut) <= 2);
}

#[test]
fn the_noisy_background_of_a_read_scan_is_not_covered() {
    // Control: en un escaneo con fondo gris ruidoso cuyas palabras se leyeron todas, el fondo no se
    // confunde con tinta y no se tapa.
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let runs = ink_runs(&scan_of(&[GAP_LINE], None, false), 128..148);
    let data = scan_edited(&[GAP_LINE], None, false, &|img: &mut Rgb| {
        let mut seed = 7u32;
        for px in img.data.chunks_mut(3) {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let noise = (seed >> 16) % 9; // 0..=8
            for c in px {
                *c = (*c as u32 * (236 + noise) / 255) as u8; // fondo 236–244
            }
        }
    });
    let texts = ["Ingreso", "RUT:", "15.234.567-K", "Estable"];
    let words: Vec<OcrWord> =
        runs.iter().zip(texts).map(|(r, t)| (t.to_string(), r.0 as f64, 131.0, r.1 as f64 + 1.0, 146.0)).collect();
    let ocr = FixedWords(vec![words]);
    let settings = Settings { ocr: Some(&ocr), ..Default::default() };
    let doc = load_bytes("ruido.pdf", &data, OcrMode::Force, Some(&LinesOcr(vec![GAP_LINE])), None).unwrap();
    let (pdf, report, _) = redact_pdf(&data, &doc, &Options::default(), &settings, None).unwrap();
    let light = light_fraction(&pdf)[0];
    assert!(light > 0.95, "el fondo leído no se ennegrece: {light} {report}");
}

// --------------------------------------------------------------------------- PDF reconstruido
// Modo de privacidad estricta (predeterminado): PDF nuevo con el texto anonimizado. Cada caso
// tiene su control negativo: el original sin censurar debe fallar la misma auditoría.

use anonimizer_core::pipeline::{anonymize_combined, anonymize_with_redactor};
use anonimizer_pdf::rebuild::{check_text, rebuild_pdf, PRIVACY_CHECK_FAILED};

/// Fugas en `pdf`: valores de `secrets` en su texto y objetos que no deben estar (imágenes,
/// metadatos, anotaciones, formularios, adjuntos). Vacío = ninguna.
fn audit(pdf: &[u8], secrets: &[&str]) -> Vec<String> {
    let text = load_bytes("salida.pdf", pdf, OcrMode::Off, None, None).map(|d| d.full_text()).unwrap_or_default();
    let mut found: Vec<String> = secrets.iter().filter(|s| text.contains(**s)).map(|s| format!("texto:{s}")).collect();
    for key in ["/Image", "/XObject", "/Info", "/Metadata", "/Annots", "/AcroForm", "/EmbeddedFile"] {
        if pdf.windows(key.len()).any(|w| w == key.as_bytes()) {
            found.push(format!("objeto:{key}"));
        }
    }
    found
}

fn rebuilt(docs: &[&Document]) -> (Vec<u8>, serde_json::Value) {
    let opts = Options::default();
    let (result, mut redactor) =
        if docs.len() == 1 { anonymize_with_redactor(docs[0], &opts) } else { anonymize_combined(docs, &opts) };
    rebuild_pdf(docs, &result, &mut redactor).unwrap()
}

fn text_of(pdf: &[u8]) -> String {
    load_bytes("salida.pdf", pdf, OcrMode::Off, None, None).unwrap().full_text()
}

#[test]
fn rebuilt_pdf_keeps_clinical_text_and_nothing_of_the_original() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let data = synthetic_text_pdf(&NOTE);
    assert!(audit(&data, &["Zxqwerty"]).contains(&"texto:Zxqwerty".to_string()), "control: el original falla");
    let doc = load_bytes("a.pdf", &data, OcrMode::Off, None, None).unwrap();
    let (pdf, report) = rebuilt(&[&doc]);
    assert!(audit(&pdf, &["Zxqwerty", "Juana"]).is_empty(), "{:?}", audit(&pdf, &["Zxqwerty"]));
    let text = text_of(&pdf);
    assert!(text.contains("Hemoglobina 13.1 g/dL") && text.contains("[PACIENTE_1]"), "{text}");
    assert_eq!((report["privacy_check"].as_str(), report["pages_verified"].as_u64()), (Some("passed"), Some(1)));
    assert_eq!(report["manual_review"], false);
}

#[test]
fn rebuilt_scans_never_carry_the_image_whatever_the_ocr_read() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let data = hybrid_page_with(Some(LONG_FOOTER), false);
    assert!(audit(&data, &[]).contains(&"objeto:/Image".to_string()), "control: el escaneo tiene la imagen");
    let clinical = synthetic_text_pdf(&["Hemoglobina 13.1 g/dL"]);
    let doc1 = load_bytes("uno.pdf", &clinical, OcrMode::Off, None, None).unwrap();
    // OCR vacío, que sólo lee el pie, o que omite al paciente.
    for lines in [vec![], vec![LONG_FOOTER], vec![NOTE[1], "Pagina 2"]] {
        let doc = load_bytes("hibrido.pdf", &data, OcrMode::Force, Some(&LinesOcr(lines.clone())), None).unwrap();
        let (pdf, report) = rebuilt(&[&doc]);
        assert!(audit(&pdf, &["Zxqwerty", "Juana"]).is_empty(), "{lines:?}");
        assert_eq!(report["manual_review"], true);
        let (pdf, report) = rebuilt(&[&doc1, &doc]);
        assert!(audit(&pdf, &["Zxqwerty", "Juana"]).is_empty(), "agrupado {lines:?}");
        assert_eq!(report["pages"], 2);
        let text = text_of(&pdf);
        assert!(text.contains("Documento 1") && text.contains("Documento 2") && !text.contains("hibrido"), "{text}");
    }
}

#[test]
fn rebuilt_pdf_of_a_faint_value_between_read_words_has_only_the_read_words() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let data = scan_edited(&[GAP_LINE], None, false, &|img: &mut Rgb| {
        for c in &mut img.data {
            *c = 230 + (*c as u32 * 25 / 255) as u8; // todo en gris muy claro
        }
    });
    let doc = load_bytes("hueco.pdf", &data, OcrMode::Force, Some(&LinesOcr(vec!["Ingreso Estable"])), None).unwrap();
    let (pdf, _) = rebuilt(&[&doc]);
    assert!(audit(&pdf, &["15.234", "234.567"]).is_empty());
    assert!(text_of(&pdf).contains("Ingreso Estable"));
}

#[test]
fn the_final_check_blocks_a_value_the_redactor_missed() {
    // El nombre sin etiqueta sólo se reconoce con lo aprendido de otro documento: con un redactor
    // que no lo sabe, el PDF reconstruido lo dejaría a la vista. El control final lo bloquea.
    let labelled = anonimizer_pdf::extract::load_text("Nombre: Juana Zxqwerty Ficticia", "a.txt");
    let unlabelled = anonimizer_pdf::extract::load_text("Control de Juana Zxqwerty Ficticia. Hemoglobina 13.1 g/dL", "b.txt");
    let (combined, _) = anonymize_combined(&[&labelled, &unlabelled], &Options::default());
    let (_, mut alone) = anonymize_with_redactor(&unlabelled, &Options::default());
    assert_eq!(rebuild_pdf(&[&unlabelled], &combined, &mut alone).unwrap_err(), PRIVACY_CHECK_FAILED);
    let (_, shared) = anonymize_combined(&[&labelled, &unlabelled], &Options::default());
    assert!(!check_text("Control de Juana Zxqwerty Ficticia", &shared, &combined).is_empty());
    assert!(check_text("Control de [PACIENTE_1]", &shared, &combined).is_empty());
}
