//! Pruebas doradas de PDF: cada PDF de las pruebas Python debe dar los mismos bloques.
//! Necesita pdfium: `ANONIMIZE_PDFIUM=/ruta/a/libpdfium.so` (sin ella la prueba se omite).

use anonimizer_pdf::extract::{needs_ocr, page_blocks, OcrMode};
use anonimizer_pdf::layout::read_page;
use anonimizer_pdf::pdfium::{lock, Doc, PdfiumLibraryBindingsAccessor};
use serde_json::Value;

/// Sin pdfium la prueba se omite, salvo con `ANONIMIZE_REQUIRE_PDFIUM=1` (CI), que la hace fallar.
fn available() -> bool {
    match lock() {
        Ok(_) => true,
        Err(e) if std::env::var_os("ANONIMIZE_REQUIRE_PDFIUM").is_some() => panic!("{e}"),
        Err(_) => {
            eprintln!("pdfium no disponible: prueba omitida");
            false
        }
    }
}

fn corpus() -> Vec<Value> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../golden/pdf.jsonl");
    std::fs::read_to_string(path).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

fn pdf_bytes(id: &str) -> Vec<u8> {
    std::fs::read(format!("{}/../golden/pdf/{id}.pdf", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn text_layer_matches_pdfplumber() {
    if !available() {
        return;
    }
    let lib = lock().unwrap();
    let b = lib.bindings();
    let mut failures = vec![];
    let mut checked = 0;
    for case in corpus().iter().filter(|c| c["kind"] == "pdf") {
        let id = case["id"].as_str().unwrap();
        let data = pdf_bytes(id);
        let Some(pages) = case["pages"].as_array() else { continue };
        let doc = Doc::open(b, &data).unwrap();
        for (i, want) in pages.iter().enumerate() {
            let page = doc.page(i).unwrap();
            let layout = read_page(&page);
            let blocks = page_blocks(&layout);
            let got = serde_json::to_value(&blocks).unwrap();
            let p = anonimizer_core::document::Page { number: 1, blocks, ocr: false, ocr_failed: false };
            checked += 1;
            if got != want["blocks"] {
                failures.push(format!("{id} pág {}:\n  rust:   {got}\n  python: {}", i + 1, want["blocks"]));
            } else if needs_ocr(&layout, &p, OcrMode::Auto) != want["needs_ocr"].as_bool().unwrap() {
                failures.push(format!("{id} pág {}: needs_ocr distinto", i + 1));
            }
        }
    }
    eprintln!("páginas comparadas: {checked}");
    assert!(checked > 40, "muy pocas páginas");
    assert!(failures.is_empty(), "{} de {checked} páginas distintas:\n{}", failures.len(), failures.join("\n"));
}

fn close(a: &Value, b: &[f64; 4]) -> bool {
    a.as_array().unwrap().iter().zip(b).all(|(x, y)| (x.as_f64().unwrap() - y).abs() < 0.02)
}

/// pdfminer escribe "(cid:N)" para un glifo sin Unicode, con ancho 0; pdfium da el carácter
/// ("•") con su ancho real y corre el resto de la línea. Esas cajas no se comparan.
fn without_cid(text: &str, boxes: &[Value]) -> (String, Vec<Value>) {
    let chars: Vec<char> = text.chars().collect();
    let (mut t, mut b) = (String::new(), vec![]);
    let mut i = 0;
    let mut shifted = false;
    while i < chars.len() {
        if chars[i] == '\n' {
            shifted = false;
        }
        let rest: String = chars[i..chars.len().min(i + 12)].iter().collect();
        if let Some(end) = rest.strip_prefix("(cid:").and_then(|r| r.find(')')) {
            t.push('•');
            b.push(Value::String("cid".into()));
            i += 5 + end + 1;
            shifted = true;
            continue;
        }
        t.push(chars[i]);
        b.push(if shifted && !boxes[i].is_null() { Value::String("cid".into()) } else { boxes[i].clone() });
        i += 1;
    }
    (t, b)
}

#[test]
fn character_map_matches_pdfplumber() {
    use anonimizer_pdf::redact::map_text_page;
    if !available() {
        return;
    }
    let lib = lock().unwrap();
    let b = lib.bindings();
    let mut failures = vec![];
    for case in corpus().iter().filter(|c| c["kind"] == "pdf") {
        let id = case["id"].as_str().unwrap();
        let Some(pages) = case["pages"].as_array() else { continue };
        let data = pdf_bytes(id);
        let doc = Doc::open(b, &data).unwrap();
        for (i, want) in pages.iter().enumerate() {
            let map = map_text_page(&read_page(&doc.page(i).unwrap()));
            let (want_text, want_boxes) = without_cid(want["map_text"].as_str().unwrap(), want["map_boxes"].as_array().unwrap());
            if map.text != want_text {
                failures.push(format!("{id} pág {}: texto distinto", i + 1));
                continue;
            }
            // Python guarda una caja por carácter; Rust, una por byte.
            let starts: Vec<usize> = map.text.char_indices().map(|(p, _)| p).collect();
            let bad = want_boxes.iter().zip(&starts).position(|(w, &p)| !w.is_string() && match (w.is_null(), map.boxes[p]) {
                (true, None) => false,
                (false, Some(bx)) => !close(w, &[bx.x0, bx.top, bx.x1, bx.bottom]),
                _ => true,
            });
            if let Some(k) = bad {
                failures.push(format!("{id} pág {}: caja {k} distinta ({:?} vs {})", i + 1, map.boxes[starts[k]], want_boxes[k]));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// La salida sólo trae imágenes: sin texto ni anotaciones, y cada página con su tamaño original.
fn check_output(pdf: &[u8], sources: &[Vec<u8>]) {
    let lib = lock().unwrap();
    let b = lib.bindings();
    let out = Doc::open(b, pdf).expect("PDF censurado legible");
    let mut sizes = vec![];
    for data in sources {
        let src = Doc::open(b, data).unwrap();
        for i in 0..src.page_count() {
            sizes.push(src.page(i).unwrap().display_size());
        }
    }
    assert_eq!(out.page_count(), sizes.len());
    for (i, size) in sizes.iter().enumerate() {
        let page = out.page(i).unwrap();
        let (w, h) = page.display_size();
        assert!((w - size.0).abs() < 0.01 && (h - size.1).abs() < 0.01, "tamaño de la página {i}");
        assert_eq!(page.annotation_count(), 0);
        assert_eq!(anonimizer_pdf::layout::read_page(&page).chars.len(), 0, "capa de texto en la página {i}");
    }
    let text = String::from_utf8_lossy(pdf);
    for banned in ["/Info", "/Annots", "/JavaScript", "/AcroForm", "/EmbeddedFile", "/Font"] {
        assert!(!text.contains(banned), "{banned} en la salida");
    }
}

#[test]
fn redacted_pdfs_match_python() {
    use anonimizer_core::detector::Options;
    use anonimizer_core::document::Document;
    use anonimizer_pdf::redact::{redact_pdf, redact_pdfs_combined, Settings, Source};
    if !available() {
        return;
    }
    let mut failures = vec![];
    let mut count = 0;
    // `check_output` toma el candado de pdfium: ninguna otra prueba lo tiene tomado aquí.
    for (n, case) in corpus().iter().filter(|c| c["kind"] == "redact").enumerate() {
        let docs: Vec<Document> = serde_json::from_value(case["docs"].clone()).unwrap();
        let source_docs: Vec<Document> = serde_json::from_value(case["source_docs"].clone()).unwrap();
        let datas: Vec<Vec<u8>> = case["sources"].as_array().unwrap().iter().map(|s| pdf_bytes(s.as_str().unwrap())).collect();
        let opts = Options::from_value(&case["options"]);
        let settings = Settings { labels: case["labels"].as_bool().unwrap(), ..Default::default() };
        let (pdf, report, trace) = if case["combined"].as_bool().unwrap() {
            let sources: Vec<Source> = datas.iter().zip(&source_docs).map(|(d, doc)| Source { data: d, doc }).collect();
            let refs: Vec<&Document> = docs.iter().collect();
            redact_pdfs_combined(&sources, &refs, &opts, &settings, None).unwrap()
        } else {
            redact_pdf(&datas[0], &source_docs[0], &opts, &settings, None).unwrap()
        };
        count += 1;
        check_output(&pdf, &datas);
        let mut want_report = case["report"].clone();
        want_report["dpi"] = report["dpi"].clone();
        // `skipped` y `edited_ignored` los agrega `api.py` (parte 5), no `redact_pdf`.
        for key in ["skipped", "edited_ignored"] {
            want_report.as_object_mut().unwrap().remove(key);
        }
        if report != want_report {
            failures.push(format!("caso {n}: informe\n  rust:   {report}\n  python: {want_report}"));
        }
        for (p, (got, want)) in trace.iter().zip(case["pages"].as_array().unwrap()).enumerate() {
            let want = want.as_array().unwrap();
            let same = got.len() == want.len()
                && got.iter().zip(want).all(|(g, w)| {
                    g.label == w["label"].as_str().unwrap()
                        && g.rects.len() == w["rects"].as_array().unwrap().len()
                        && g.rects.iter().zip(w["rects"].as_array().unwrap()).all(|(r, wr)| close(wr, &[r.x0, r.top, r.x1, r.bottom]))
                });
            if !same {
                failures.push(format!("caso {n} pág {}: recuadros\n  rust:   {:?}\n  python: {:?}", p + 1, got, want));
            }
        }
    }
    eprintln!("PDF censurados comparados: {count}");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
