//! Paridad del verificador independiente con Python (`scripts/check_guard_parity.py`).
//! Entrada (stdin): JSONL {"id", "text", "source"?, "whitelist"?}. Salida: JSONL {"id", "findings"}.
use anonimizer_core::guard;
use serde_json::{json, Value};
use std::io::{BufRead, Write};

fn main() {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let text = v["text"].as_str().unwrap_or("");
        let source = v["source"].as_str();
        let wl: Vec<String> = v["whitelist"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|w| w.as_str().map(String::from))
            .collect();
        let findings: Vec<Value> = if v["filename"].as_bool() == Some(true) {
            guard::scan_filename(text)
        } else {
            guard::scan(text, source, "text", &wl)
        }
        .iter()
        .map(|f| json!([f.category, f.rule, f.severity, f.start, f.end, f.page]))
        .collect();
        writeln!(out, "{}", json!({"id": v["id"], "findings": findings})).unwrap();
    }
}
