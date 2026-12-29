//! OCR igual a Python sobre PDF escaneados sintéticos (`scripts/golden_ocr.py`).
//!
//! Tesseract: mismas líneas y mismas cajas de palabras. RapidOCR: mismo texto y cajas a menos
//! de 1 pt (OpenCV redondea distinto en algunos píxeles). Si falta pdfium o un motor, la prueba
//! se omite, salvo con `ANONIMIZE_REQUIRE_PDFIUM` / `ANONIMIZE_REQUIRE_OCR`.

use anonimizer_ocr::{Ocr, OcrWord};
use anonimizer_pdf::pdfium::{lock, Doc, PdfiumLibraryBindingsAccessor};
use anonimizer_pdf::redact::{redact_pdf, Settings};
use serde_json::Value;

fn corpus() -> Vec<Value> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../golden/ocr.jsonl");
    std::fs::read_to_string(path).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

fn words_of(v: &Value) -> Vec<Vec<OcrWord>> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|line| {
            line.as_array()
                .unwrap()
                .iter()
                .map(|w| {
                    let n = |i: usize| w[i].as_f64().unwrap();
                    (w[0].as_str().unwrap().to_string(), n(1), n(2), n(3), n(4))
                })
                .collect()
        })
        .collect()
}

fn check(engine: &str, tolerance: f64) {
    let mut guard = Some(match lock() {
        Ok(l) => l,
        Err(e) if std::env::var_os("ANONIMIZE_REQUIRE_PDFIUM").is_some() => panic!("{e}"),
        Err(_) => return eprintln!("pdfium no disponible: prueba omitida"),
    });
    let ocr = Ocr::new(None);
    if !ocr.available_engines().contains(&engine) {
        assert!(std::env::var_os("ANONIMIZE_REQUIRE_OCR").is_none(), "{engine} no disponible");
        return eprintln!("{engine} no disponible: prueba omitida");
    }
    let e = ocr.engine(Some(engine)).unwrap();
    let mut failures = vec![];
    let mut total = 0;
    let mut max_diff = 0f64;
    for case in corpus().iter().filter(|c| c["engine"] == engine) {
        total += 1;
        let name = case["name"].as_str().unwrap();
        let data = std::fs::read(format!("{}/../golden/ocr/{name}.pdf", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let lib = guard.as_ref().unwrap();
        let doc = Doc::open(lib.bindings(), &data).unwrap();
        let page = doc.page(0).unwrap();
        let lines = e.lines(&page).unwrap();
        let want: Vec<String> = serde_json::from_value(case["lines"].clone()).unwrap();
        if lines != want {
            failures.push(format!("{name}: líneas\n  rust:   {lines:?}\n  python: {want:?}"));
        }
        let words = e.words(&page).unwrap();
        let want = words_of(&case["words"]);
        for (a, b) in words.iter().flatten().zip(want.iter().flatten()) {
            max_diff = max_diff.max((a.1 - b.1).abs()).max((a.2 - b.2).abs()).max((a.3 - b.3).abs()).max((a.4 - b.4).abs());
        }
        let same = words.len() == want.len()
            && words.iter().zip(&want).all(|(a, b)| {
                a.len() == b.len()
                    && a.iter().zip(b).all(|(x, y)| {
                        x.0 == y.0
                            && (x.1 - y.1).abs() <= tolerance
                            && (x.2 - y.2).abs() <= tolerance
                            && (x.3 - y.3).abs() <= tolerance
                            && (x.4 - y.4).abs() <= tolerance
                    })
            });
        if !same {
            failures.push(format!("{name}: palabras\n  rust:   {words:?}\n  python: {want:?}"));
        }
        drop(page);
        drop(doc);
        drop(guard.take());
        let doc_rust = anonimizer_pdf::load_bytes(
            &format!("{name}.pdf"),
            &data,
            anonimizer_pdf::OcrMode::Auto,
            Some(&e as &dyn anonimizer_pdf::OcrEngine),
            None,
        )
        .unwrap();
        let doc_python: anonimizer_core::document::Document = serde_json::from_value(case["document"].clone()).unwrap();
        if doc_rust != doc_python {
            failures.push(format!("{name}: documento\n  rust:   {doc_rust:?}\n  python: {doc_python:?}"));
        }
        // PDF censurado: el mismo informe y los mismos recuadros, con las palabras del OCR.
        let opts = anonimizer_core::detector::Options::from_value(&serde_json::json!({}));
        let settings = Settings { ocr: Some(&e), ..Default::default() };
        let (_, report, trace) = redact_pdf(&data, &doc_rust, &opts, &settings, None).unwrap();
        let mut want_report = case["redact"]["report"].clone();
        want_report["dpi"] = report["dpi"].clone();
        if report != want_report {
            failures.push(format!("{name}: informe\n  rust:   {report}\n  python: {want_report}"));
        }
        for (got, want) in trace.iter().zip(case["redact"]["pages"].as_array().unwrap()) {
            let want = want.as_array().unwrap();
            let same = got.len() == want.len()
                && got.iter().zip(want).all(|(g, w)| {
                    let wr = w["rects"].as_array().unwrap();
                    g.label == w["label"].as_str().unwrap()
                        && g.rects.len() == wr.len()
                        && g.rects.iter().zip(wr).all(|(r, wr)| {
                            [r.x0, r.top, r.x1, r.bottom]
                                .iter()
                                .zip(wr.as_array().unwrap())
                                .all(|(a, b)| (a - b.as_f64().unwrap()).abs() <= tolerance.max(0.006))
                        })
                });
            if !same {
                failures.push(format!("{name}: recuadros\n  rust:   {got:?}\n  python: {want:?}"));
            }
        }
        guard = Some(lock().unwrap());
    }
    eprintln!("{engine}: diferencia máxima de cajas {max_diff:.3} pt");
    assert!(total >= 4);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn tesseract_matches_python() {
    check("tesseract", 1e-9);
}

#[test]
fn rapidocr_matches_python() {
    check("rapidocr", 1.0);
}
