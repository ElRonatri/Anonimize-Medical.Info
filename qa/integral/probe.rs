//! Solo entradas sintéticas. Cada línea es un texto codificado como JSON.
use anonimizer_core::detector::Options;
use anonimizer_core::document::{Block, Document, Page};
use anonimizer_core::pipeline::anonymize_document;
use serde_json::json;
use std::io::{self, BufRead};

fn main() {
    let opts = Options::from_value(&json!({"region":"CL"}));
    for line in io::stdin().lock().lines() {
        let text: String = serde_json::from_str(&line.unwrap()).unwrap();
        let page = Page {
            number: 1,
            blocks: text.lines().map(Block::line).collect(),
            ocr: false,
            ocr_failed: false,
        };
        let doc = Document {
            name: "simulado.txt".into(),
            pages: vec![page],
            ..Default::default()
        };
        let result = anonymize_document(&doc, &opts);
        let out = result["text"].as_str().unwrap();
        #[cfg(qa_guard)]
        let verdict = {
            use anonimizer_core::guard::{scan, verdict};
            verdict(&scan(out, Some(&text), "text", &[]))
        };
        #[cfg(not(qa_guard))]
        let verdict = "absent";
        println!("{}", json!([out, verdict]));
    }
}
