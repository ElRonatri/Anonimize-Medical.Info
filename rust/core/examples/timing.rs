//! Tiempo por caso del corpus dorado (para encontrar regex lentas).
use anonimizer_core::{anonymize_document, Document, Options};
use std::time::Instant;

fn main() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../golden/corpus.jsonl");
    let only: Option<String> = std::env::args().nth(1);
    for line in std::fs::read_to_string(path).unwrap().lines() {
        let case: serde_json::Value = serde_json::from_str(line).unwrap();
        let id = case["id"].as_str().unwrap();
        if only.as_deref().is_some_and(|o| o != id) {
            continue;
        }
        let doc: Document = serde_json::from_value(case["doc"].clone()).unwrap();
        let opts = Options::from_value(&case["options"]);
        let t = Instant::now();
        let r = anonymize_document(&doc, &opts);
        let ok = r["text"] == case["expected"]["text"];
        println!("{id} {:>8.1} ms  chars={:>7} ok={ok}", t.elapsed().as_secs_f64() * 1000.0, doc.full_text().len());
    }
}
