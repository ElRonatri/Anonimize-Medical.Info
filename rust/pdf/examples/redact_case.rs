//! Genera el PDF censurado de un caso del corpus dorado (para revisarlo a ojo).
use anonimizer_core::detector::Options;
use anonimizer_core::document::Document;
use anonimizer_pdf::redact::{redact_pdf, Settings};
fn main() {
    let mut a = std::env::args().skip(1);
    let n: usize = a.next().unwrap().parse().unwrap();
    let out = a.next().unwrap();
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../golden/pdf.jsonl");
    let case: serde_json::Value = std::fs::read_to_string(path).unwrap().lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap()).filter(|c| c["kind"] == "redact").nth(n).unwrap();
    let id = case["sources"][0].as_str().unwrap();
    let data = std::fs::read(format!("{}/../golden/pdf/{id}.pdf", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let docs: Vec<Document> = serde_json::from_value(case["source_docs"].clone()).unwrap();
    let settings = Settings { labels: case["labels"].as_bool().unwrap(), ..Default::default() };
    let (pdf, report, _) = redact_pdf(&data, &docs[0], &Options::from_value(&case["options"]), &settings, None).unwrap();
    std::fs::write(&out, pdf).unwrap();
    println!("{report}");
}
