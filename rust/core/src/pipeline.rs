//! Punto de entrada: documento -> texto anonimizado + reporte (port de `pipeline.py`).

use crate::detector::{build_knowledge, Options, Redactor};
use crate::document::Document;
use crate::lang::{detect_language, SUPPORTED_LANGUAGES};
use crate::render::{render, strip_repeated_lines};
use serde_json::{json, Value};
use std::time::Instant;

fn heading_title(n: usize, total: usize, lang: &str) -> String {
    if lang == "en" { format!("Document {n} of {total}") } else { format!("Documento {n} de {total}") }
}

pub fn document_heading(n: usize, total: usize, lang: &str, output_format: &str) -> String {
    let title = heading_title(n, total, lang);
    if output_format == "text" { format!("########## {title} ##########") } else { format!("# {title}") }
}

fn language_for(opts: &Options, detected: &str) -> String {
    if SUPPORTED_LANGUAGES.contains(&opts.language.as_str()) { opts.language.clone() } else { detected.to_string() }
}

/// Como `anonymize_with_redactor`: también devuelve el `Redactor` usado (mismos marcadores).
pub fn anonymize_with_redactor(doc: &Document, opts: &Options) -> (Value, Redactor) {
    let started = Instant::now();
    let full_text = doc.full_text();
    let detected = detect_language(&full_text, "es");
    let lang = language_for(opts, &detected);
    // La detección usa SIEMPRE el texto completo (los encabezados suelen traer el nombre).
    let mut redactor = Redactor::new(build_knowledge(&full_text, opts), opts.clone(), &lang);
    let view = if opts.remove_repeated { strip_repeated_lines(doc) } else { doc.clone() };
    let output = render(&view, &mut |s: &str| redactor.redact(s), &opts.output_format, &lang, opts.page_markers);
    let summary = summary(output, opts, &lang, &detected, &[doc], &redactor, full_text.chars().count(), started);
    (summary, redactor)
}

pub fn anonymize_document(doc: &Document, opts: &Options) -> Value {
    anonymize_with_redactor(doc, opts).0
}

/// Varios documentos como uno solo (vista "todo junto"): un único `Redactor`.
pub fn anonymize_combined(docs: &[&Document], opts: &Options) -> (Value, Redactor) {
    let started = Instant::now();
    let full_text = docs.iter().map(|d| d.full_text()).collect::<Vec<_>>().join("\n");
    let detected = detect_language(&full_text, "es");
    let lang = language_for(opts, &detected);
    let mut redactor = Redactor::new(build_knowledge(&full_text, opts), opts.clone(), &lang);
    let mut parts = vec![];
    for (n, doc) in docs.iter().enumerate() {
        let view = if opts.remove_repeated { strip_repeated_lines(doc) } else { (*doc).clone() };
        let body = render(&view, &mut |s: &str| redactor.redact(s), &opts.output_format, &lang, opts.page_markers);
        let heading = document_heading(n + 1, docs.len(), &lang, &opts.output_format);
        parts.push(format!("{heading}\n\n{}", body.trim()));
    }
    let output = parts.join("\n\n") + "\n";
    let mut summary = summary(output, opts, &lang, &detected, docs, &redactor, full_text.chars().count(), started);
    summary["documents"] = json!(docs.len());
    (summary, redactor)
}

#[allow(clippy::too_many_arguments)]
fn summary(output: String, opts: &Options, lang: &str, detected: &str, docs: &[&Document], redactor: &Redactor,
           characters: usize, started: Instant) -> Value {
    let entities = redactor.entities();
    let pages: Vec<_> = docs.iter().flat_map(|d| d.pages.iter()).collect();
    let mut warnings: Vec<&String> = vec![];
    for w in docs.iter().flat_map(|d| d.warnings.iter()) {
        if !warnings.contains(&w) {
            warnings.push(w);
        }
    }
    json!({
        "text": output,
        "format": if opts.output_format == "text" { "text" } else { "markdown" },
        "language": lang,
        "detected_language": detected,
        "pages": pages.len(),
        "ocr_pages": pages.iter().filter(|p| p.ocr).count(),
        "ocr_engine": docs.iter().find_map(|d| d.ocr_engine.clone()),
        "empty_pages": pages.iter().filter(|p| p.empty()).count(),
        "replacements": entities.iter().map(|e| e.count).sum::<usize>(),
        "entities": entities,
        "warnings": warnings,
        "ner": {"used": false},
        "characters": characters,
        "elapsed_ms": started.elapsed().as_millis() as u64,
    })
}
