//! Equivalencia con Python fuera del corpus dorado: lee un JSONL con `{"id", "doc", "options"}`
//! y escribe `{"id", "text"}` por línea. Lo usa `scripts/check_engine_parity.py`.
use anonimizer_core::{anonymize_document, Document, Options};
use std::io::{BufRead, Write};

fn main() {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let case: serde_json::Value = serde_json::from_str(&line.unwrap()).unwrap();
        let doc: Document = serde_json::from_value(case["doc"].clone()).unwrap();
        let r = anonymize_document(&doc, &Options::from_value(&case["options"]));
        writeln!(out, "{}", serde_json::json!({"id": case["id"], "text": r["text"]})).unwrap();
    }
}
