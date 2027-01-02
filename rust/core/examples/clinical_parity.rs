//! Paridad de los reconocedores clínicos: lee JSONL `{"id", "text"}` y escribe `{"id", "spans"}` con
//! posiciones en caracteres. Lo usa `scripts/check_clinical_parity.py`.
use anonimizer_core::clinical::find_clinical;
use serde_json::json;
use std::io::{BufRead, Write};

fn main() {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let case: serde_json::Value = serde_json::from_str(&line.unwrap()).unwrap();
        let text = case["text"].as_str().unwrap();
        let ch = |b: usize| text[..b].chars().count();
        let spans: Vec<_> =
            find_clinical(text).iter().map(|s| json!([ch(s.start), ch(s.end), s.kind, s.rule])).collect();
        writeln!(out, "{}", json!({"id": case["id"], "spans": spans})).unwrap();
    }
}
