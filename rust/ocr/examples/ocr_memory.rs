//! Medición local de RapidOCR: tiempo y pico de memoria (Linux, `VmHWM`) por imagen.
//!
//! Uso (compilación con OCR; la imagen es RGB crudo de `ancho x alto`, p. ej. de
//! `scripts/bench_ocr_rust.py`):
//!     cargo run --release -p anonimizer-ocr --features rapidocr --example ocr_memory -- \
//!         MODELOS LIBONNXRUNTIME imagen.rgb ANCHO ALTO HILOS REPETICIONES
//! Imprime una línea JSON. Sólo mide: no escribe archivos ni usa la red.

#[cfg(feature = "rapidocr")]
fn status(key: &str) -> f64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| s.lines().find(|l| l.starts_with(key)).map(str::to_string))
        .and_then(|l| l.split_whitespace().nth(1).and_then(|v| v.parse::<f64>().ok()))
        .map_or(0.0, |kb| (kb / 1024.0 * 10.0).round() / 10.0)
}

#[cfg(feature = "rapidocr")]
fn main() {
    use anonimizer_ocr::image::Image;
    use anonimizer_ocr::rapid::{find_models, Rapid};
    use std::path::PathBuf;
    use std::time::Instant;

    let a: Vec<String> = std::env::args().collect();
    let models = find_models(&[PathBuf::from(&a[1])]).expect("modelos");
    let (w, h): (usize, usize) = (a[4].parse().unwrap(), a[5].parse().unwrap());
    let threads: usize = a[6].parse().unwrap();
    let reps: usize = a[7].parse().unwrap();
    let data = std::fs::read(&a[3]).expect("imagen");
    assert_eq!(data.len(), w * h * 3);
    let image = Image { width: w, height: h, channels: 3, data };
    let base = status("VmRSS:");
    let t = Instant::now();
    let rapid = Rapid::load(&models, std::path::Path::new(&a[2]), Some(threads)).expect("carga");
    let load_s = t.elapsed().as_secs_f64();
    let after_load = status("VmRSS:");
    let mut times = vec![];
    let mut lines = 0;
    let mut digest: u64 = 0xcbf29ce484222325; // FNV-1a del texto y las coordenadas exactas
    for _ in 0..reps {
        let t = Instant::now();
        let found = rapid.run(&image).expect("ocr");
        lines = found.len();
        digest = 0xcbf29ce484222325;
        for (quad, text) in &found {
            let coords: Vec<u8> = quad.iter().flat_map(|p| p.iter().flat_map(|v| v.to_bits().to_le_bytes())).collect();
            for b in text.as_bytes().iter().chain(&coords) {
                digest = (digest ^ *b as u64).wrapping_mul(0x100000001b3);
            }
        }
        times.push((t.elapsed().as_secs_f64() * 100.0).round() / 100.0);
    }
    let after_run = status("VmRSS:");
    drop(rapid);
    println!(
        "{{\"threads\":{threads},\"width\":{w},\"height\":{h},\"load_s\":{:.2},\"run_s\":{times:?},\"lines\":{lines},\"digest\":\"{digest:016x}\",\
\"rss_base_mb\":{base},\"rss_after_load_mb\":{after_load},\"rss_after_runs_mb\":{after_run},\
\"rss_after_release_mb\":{},\"peak_mb\":{}}}",
        load_s,
        status("VmRSS:"),
        status("VmHWM:")
    );
}

#[cfg(not(feature = "rapidocr"))]
fn main() {
    eprintln!("compilar con --features rapidocr");
}
