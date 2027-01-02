//! Paridad del analizador estructural: lee JSONL `{"id", "text", "pages", "clinical"}` y escribe
//! `{"id", "layout"}` con posiciones en caracteres. Lo usa `scripts/check_structure_parity.py`.
use anonimizer_core::structure::analyze;
use serde_json::json;
use std::io::{BufRead, Write};

fn main() {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let case: serde_json::Value = serde_json::from_str(&line.unwrap()).unwrap();
        let text = case["text"].as_str().unwrap();
        // posiciones de página en caracteres -> bytes
        let byte_of: Vec<usize> = text.char_indices().map(|(b, _)| b).chain(std::iter::once(text.len())).collect();
        let pages: Vec<usize> =
            case["pages"].as_array().unwrap().iter().map(|p| byte_of[p.as_u64().unwrap() as usize]).collect();
        let clinical: Vec<String> =
            case["clinical"].as_array().unwrap().iter().map(|w| w.as_str().unwrap().to_string()).collect();
        let lay = analyze(text, &pages, &|w: &str| clinical.iter().any(|c| c == w));
        let ch = |b: usize| text[..b].chars().count();
        let layout = json!({
            "lines": lay.lines.iter().map(|l| json!([ch(l.start), ch(l.end), l.page, l.kind])).collect::<Vec<_>>(),
            "sections": lay.sections.iter().map(|s| json!([ch(s.start), ch(s.end), ch(s.title_start), ch(s.title_end), s.kind])).collect::<Vec<_>>(),
            "records": lay.records.iter().map(|r| json!([ch(r.start), ch(r.end)])).collect::<Vec<_>>(),
            "fields": lay.fields.iter().map(|f| json!([ch(f.label_start), ch(f.label_end), f.kind, f.category,
                f.segments.iter().map(|&(a, b)| json!([ch(a), ch(b)])).collect::<Vec<_>>(), f.closed_by, f.ambiguous])).collect::<Vec<_>>(),
        });
        writeln!(out, "{}", json!({"id": case["id"], "layout": layout})).unwrap();
    }
}
