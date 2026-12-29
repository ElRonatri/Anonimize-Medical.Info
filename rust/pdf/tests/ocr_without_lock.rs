//! El reconocimiento de OCR corre sin el candado de pdfium: dos hilos pueden estar haciendo OCR
//! a la vez (base de los lotes en paralelo de la versión Rust).

use anonimizer_pdf::extract::{load_bytes, OcrEngine, OcrMode};
use anonimizer_pdf::redact::Rgb;
use anonimizer_pdf::writer::synthetic_text_pdf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Motor falso: cada llamada espera (hasta 10 s) a que otro hilo también esté reconociendo.
struct Meeting {
    inside: Arc<(Mutex<usize>, Condvar)>,
    met: Arc<Mutex<bool>>,
}

impl OcrEngine for Meeting {
    fn name(&self) -> &str {
        "falso"
    }
    fn dpi(&self) -> f64 {
        72.0
    }
    fn recognize_lines(&self, image: Rgb) -> Result<Vec<String>, String> {
        assert!(image.width > 0 && image.height > 0 && image.data.len() == image.width * image.height * 3);
        let (lock, cv) = &*self.inside;
        let mut n = lock.lock().unwrap();
        *n += 1;
        cv.notify_all();
        let (n, timeout) = cv.wait_timeout_while(n, Duration::from_secs(10), |n| *n < 2).unwrap();
        if !timeout.timed_out() && *n >= 2 {
            *self.met.lock().unwrap() = true;
        }
        Ok(vec!["Texto reconocido".into()])
    }
}

fn pdfium_ok() -> bool {
    match anonimizer_pdf::pdfium::lock() {
        Ok(_) => true,
        Err(e) if std::env::var_os("ANONIMIZE_REQUIRE_PDFIUM").is_some() => panic!("{e}"),
        Err(_) => false,
    }
}

#[test]
fn two_threads_recognize_at_the_same_time() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    let inside = Arc::new((Mutex::new(0), Condvar::new()));
    let met = Arc::new(Mutex::new(false));
    let handles: Vec<_> = (0..2)
        .map(|n| {
            let engine = Meeting { inside: inside.clone(), met: met.clone() };
            std::thread::spawn(move || {
                let pdf = synthetic_text_pdf(&[&format!("Documento {n}")]);
                load_bytes("a.pdf", &pdf, OcrMode::Force, Some(&engine), None).unwrap()
            })
        })
        .collect();
    for h in handles {
        let doc = h.join().unwrap();
        assert!(doc.pages[0].ocr);
        assert_eq!(doc.full_text().trim(), "Texto reconocido");
        assert_eq!(doc.ocr_engine.as_deref(), Some("falso"));
    }
    assert!(*met.lock().unwrap(), "el OCR de un hilo esperó al otro: el candado de pdfium seguía tomado");
}

#[test]
fn several_ocr_pages_reopen_the_document_in_order() {
    if !pdfium_ok() {
        return eprintln!("pdfium no disponible: prueba omitida");
    }
    struct Count(Mutex<usize>);
    impl OcrEngine for Count {
        fn name(&self) -> &str {
            "contador"
        }
        fn dpi(&self) -> f64 {
            72.0
        }
        fn recognize_lines(&self, _: Rgb) -> Result<Vec<String>, String> {
            let mut n = self.0.lock().unwrap();
            *n += 1;
            Ok(vec![format!("pagina {n}")])
        }
    }
    // Dos PDF de una página no sirven: se arma uno de 3 páginas con /Kids repetidos.
    let one = synthetic_text_pdf(&["x"]);
    let text = String::from_utf8_lossy(&one).replace("/Kids [3 0 R] /Count 1", "/Kids [3 0 R 3 0 R 3 0 R] /Count 3");
    let engine = Count(Mutex::new(0));
    let mut stages = vec![];
    let mut progress = |page: usize, total: usize, stage: &str| {
        stages.push(format!("{page}/{total}:{stage}"));
        true
    };
    let doc = load_bytes("b.pdf", text.as_bytes(), OcrMode::Force, Some(&engine), Some(&mut progress)).unwrap();
    let texts: Vec<String> = doc.pages.iter().map(|p| p.blocks[0].flat_text()).collect();
    assert_eq!(texts, ["pagina 1", "pagina 2", "pagina 3"]);
    assert_eq!(stages, ["1/3:text", "1/3:ocr", "2/3:text", "2/3:ocr", "3/3:text", "3/3:ocr"]);
}
