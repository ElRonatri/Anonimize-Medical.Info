//! Cancelar corta la inferencia de RapidOCR en curso (revisión de Codex sobre 512fcd2), y el
//! motor sigue sirviendo después. Usa un PDF escaneado sintético de `golden/ocr`.

use anonimizer_ocr::{page_image, Ocr, RAPIDOCR};
use anonimizer_pdf::OcrEngine;
use anonimizer_pdf::pdfium::{lock, Doc, PdfiumLibraryBindingsAccessor};
use anonimizer_pdf::redact::Rgb;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[test]
fn cancel_stops_a_running_rapidocr_inference() {
    let lib = match lock() {
        Ok(l) => l,
        Err(e) if std::env::var_os("ANONIMIZE_REQUIRE_PDFIUM").is_some() => panic!("{e}"),
        Err(_) => return eprintln!("pdfium no disponible: prueba omitida"),
    };
    let ocr = Ocr::new(None);
    if !ocr.available_engines().contains(&RAPIDOCR) {
        assert!(std::env::var_os("ANONIMIZE_REQUIRE_OCR").is_none(), "rapidocr no disponible");
        return eprintln!("rapidocr no disponible: prueba omitida");
    }
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../golden/ocr");
    let name = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).find(|p| p.extension().is_some_and(|x| x == "pdf")).unwrap();
    let data = std::fs::read(name).unwrap();
    let doc = Doc::open(lib.bindings(), &data).unwrap();
    let engine = ocr.engine(Some(RAPIDOCR)).unwrap();
    let image = page_image(&doc.page(0).unwrap(), engine.dpi()).unwrap();
    drop(doc);
    drop(lib);
    let rgb = || Rgb { width: image.width, height: image.height, data: image.data.clone() };

    let never = AtomicBool::new(false);
    let want = engine.recognize_lines_until(rgb(), &never).unwrap(); // carga la sesión
    let start = Instant::now();
    assert_eq!(engine.recognize_lines_until(rgb(), &never).unwrap(), want);
    let full = start.elapsed();

    let cancel = AtomicBool::new(false);
    let start = Instant::now();
    let result = std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(full / 5);
            cancel.store(true, Ordering::Relaxed);
        });
        engine.recognize_lines_until(rgb(), &cancel)
    });
    let took = start.elapsed();
    assert_eq!(result, Err("cancelled".to_string()));
    // Sin cortar la inferencia, el detector (una sola llamada larga) seguía hasta terminar: más
    // que la página completa. Cortándola, vuelve poco después de cancelar.
    assert!(took < full / 2 && took < Duration::from_secs(5), "cancelar tardó {took:?} (página completa: {full:?})");
    // La sesión compartida sigue sirviendo.
    assert_eq!(engine.recognize_lines_until(rgb(), &never).unwrap(), want);
}
