//! Documento (ya anonimizado pieza a pieza) -> Markdown o texto plano (port de `render.py`).

use crate::document::{Document, Page};
use crate::lang::{no_text_page, page_label};
use crate::rules::NEXT_LABEL_RE;
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

pub type Redact<'a> = dyn FnMut(&str) -> String + 'a;

static BULLET_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*[-•·*–▪●◦■□➢►]\s+").unwrap());
static NUMBERED_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*\d{1,2}[.)]\s+").unwrap());
static KV_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([^:|]{1,45}?)\s*:\s*(.+)$").unwrap());
static TIME_LIKE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d\s*$").unwrap());
static WIDE_GAP_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s{3,}").unwrap());
static DIGITS_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+").unwrap());

fn collapse_ws(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

// --------------------------------------------------------------------------- encabezados/pies repetidos

fn signature(text: &str) -> String {
    DIGITS_RE.replace_all(&collapse_ws(&text.to_lowercase()), "#").into_owned()
}

/// Índices de las líneas de borde (las primeras y últimas `window` líneas con texto).
fn edge_lines(page: &Page, window: usize) -> Vec<usize> {
    let lines: Vec<usize> = page
        .blocks
        .iter()
        .enumerate()
        .filter(|(_, b)| b.kind == "line" && !b.text.trim().is_empty())
        .map(|(i, _)| i)
        .collect();
    let mut edges: Vec<usize> = lines.iter().take(window).copied().collect();
    edges.extend(lines.iter().skip(lines.len().saturating_sub(window)).copied());
    edges
}

/// Quita encabezados y pies que se repiten en la mayoría de las páginas (conserva el primero).
pub fn strip_repeated_lines(doc: &Document) -> Document {
    const WINDOW: usize = 4;
    let pages: Vec<&Page> = doc.pages.iter().filter(|p| !p.empty()).collect();
    if pages.len() < 2 {
        return doc.clone();
    }
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut variants: HashMap<String, HashSet<String>> = HashMap::new();
    for page in &pages {
        let mut sigs = HashSet::new();
        for i in edge_lines(page, WINDOW) {
            let text = &page.blocks[i].text;
            let sig = signature(text);
            variants.entry(sig.clone()).or_default().insert(collapse_ws(text));
            sigs.insert(sig);
        }
        for sig in sigs {
            *counts.entry(sig).or_default() += 1;
        }
    }
    let threshold = 2.max((pages.len() as f64 * 0.6 + 0.5) as usize);
    let repeated: HashSet<&String> =
        counts.iter().filter(|(sig, n)| **n >= threshold && !sig.is_empty()).map(|(s, _)| s).collect();
    if repeated.is_empty() {
        return doc.clone();
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut new_pages = Vec::with_capacity(doc.pages.len());
    for page in &doc.pages {
        let edges: HashSet<usize> = edge_lines(page, WINDOW).into_iter().collect();
        let mut blocks = Vec::new();
        for (i, block) in page.blocks.iter().enumerate() {
            if edges.contains(&i) {
                let sig = signature(&block.text);
                if repeated.contains(&sig) {
                    // Idéntico en cada página (membrete): se conserva la primera vez.
                    // Sólo cambia en números ("Página 3"): se elimina siempre.
                    if seen.contains(&sig) || variants[&sig].len() > 1 {
                        continue;
                    }
                    seen.insert(sig);
                }
            }
            blocks.push(block.clone());
        }
        new_pages.push(Page { number: page.number, blocks, ocr: page.ocr, ocr_failed: page.ocr_failed });
    }
    Document { name: doc.name.clone(), pages: new_pages, warnings: doc.warnings.clone(), ocr_engine: None }
}

// --------------------------------------------------------------------------- markdown

/// Título: línea corta toda en mayúsculas (también la usa el PDF reconstruido).
pub fn is_heading(text: &str) -> bool {
    if text.chars().count() > 70 || text.to_uppercase() != text {
        return false;
    }
    let letters: Vec<char> = text.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.len() < 3 || text.split_whitespace().count() > 10 {
        return false;
    }
    if text.trim_end_matches(':').contains(':') {
        return false;
    }
    letters.iter().filter(|c| c.is_uppercase()).count() == letters.len()
}

fn kv(text: &str) -> Option<(String, String)> {
    let caps = KV_RE.captures(text)?;
    let label = caps[1].trim().to_string();
    let value = caps[2].trim().to_string();
    if !label.chars().any(char::is_alphabetic) || TIME_LIKE_RE.is_match(&label) {
        return None;
    }
    if value.starts_with("//") {
        return None; // URLs
    }
    Some((label, value))
}

/// "Nombre: X RUT: Y" -> ["Nombre: X", "RUT: Y"] usando etiquetas conocidas.
fn split_on_labels(segment: &str) -> Vec<String> {
    let cuts: Vec<usize> = NEXT_LABEL_RE
        .find_iter(segment)
        .map_while(Result::ok)
        .map(|m| m.start())
        .filter(|&s| s > 0)
        .collect();
    if cuts.is_empty() {
        return vec![segment.to_string()];
    }
    let mut bounds = vec![0];
    bounds.extend(cuts);
    bounds.push(segment.len());
    bounds
        .windows(2)
        .map(|w| segment[w[0]..w[1]].trim().trim_end_matches([' ', '-', '–', ',', ';']).trim().to_string())
        .filter(|p| !p.is_empty())
        .collect()
}

fn md_escape_cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ").trim().to_string()
}

fn md_table(rows: &[Vec<String>]) -> String {
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    let norm: Vec<Vec<String>> = rows
        .iter()
        .map(|r| {
            let mut cells: Vec<String> = r.iter().map(|c| md_escape_cell(c)).collect();
            cells.resize(width, String::new());
            cells
        })
        .collect();
    let mut lines = vec![
        format!("| {} |", norm[0].join(" | ")),
        format!("|{}|", vec![" --- "; width].join("|")),
    ];
    lines.extend(norm[1..].iter().map(|r| format!("| {} |", r.join(" | "))));
    lines.join("\n")
}

fn continues(previous: &str, line: &str) -> bool {
    match (previous.chars().last(), line.chars().next()) {
        (Some(last), Some(first)) => !".:;!?".contains(last) && first.is_lowercase(),
        _ => false,
    }
}

struct Chunks {
    chunks: Vec<String>,
    current: Vec<String>,
    kind: Option<&'static str>,
}

impl Chunks {
    fn flush(&mut self) {
        if !self.current.is_empty() {
            self.chunks.push(self.current.join("\n"));
        }
        self.current.clear();
        self.kind = None;
    }

    fn push(&mut self, kind: &'static str, line: String) {
        if self.kind != Some(kind) {
            self.flush();
            self.kind = Some(kind);
        }
        self.current.push(line);
    }
}

fn render_page_markdown(page: &Page, redact: &mut Redact) -> Vec<String> {
    let mut c = Chunks { chunks: vec![], current: vec![], kind: None };
    for block in &page.blocks {
        if block.is_table() {
            c.flush();
            let rows: Vec<Vec<String>> = block.rows.iter().map(|r| r.iter().map(|x| redact(x)).collect()).collect();
            c.chunks.push(md_table(&rows));
            continue;
        }
        let raw = block.text.trim();
        if raw.is_empty() {
            c.flush();
            continue;
        }
        let text = redact(raw);

        if BULLET_RE.is_match(&text) {
            c.push("list", format!("- {}", BULLET_RE.replacen(&text, 1, "")));
            continue;
        }
        if NUMBERED_RE.is_match(&text) {
            c.push("olist", text);
            continue;
        }
        let gapless = WIDE_GAP_RE.replace_all(&text, " ");
        if is_heading(gapless.trim_end_matches(':')) {
            c.flush();
            c.chunks.push(format!("## {}", gapless.trim_end_matches(':').trim()));
            continue;
        }

        let segments: Vec<String> =
            WIDE_GAP_RE.split(&text).map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect();
        let mut kvs: Vec<Option<(String, String)>> = segments.iter().map(|s| kv(s)).collect();
        if kvs.iter().all(Option::is_some) {
            let split: Vec<String> = segments.iter().flat_map(|s| split_on_labels(s)).collect();
            let split_kvs: Vec<Option<(String, String)>> = split.iter().map(|s| kv(s)).collect();
            if split_kvs.iter().all(Option::is_some) {
                kvs = split_kvs;
            }
        }
        if kvs.iter().all(Option::is_some) {
            for (label, value) in kvs.into_iter().flatten() {
                c.push("kv", format!("- **{label}:** {value}"));
            }
            continue;
        }
        if segments.len() == 1 && text.ends_with(':') && text.chars().count() <= 60 {
            c.flush();
            c.chunks.push(format!("**{text}**"));
            continue;
        }
        let line = segments.join("  ");
        if c.kind == Some("para") && c.current.last().is_some_and(|prev| continues(prev, &line)) {
            let last = c.current.last_mut().unwrap();
            last.push(' ');
            last.push_str(&line);
        } else {
            c.push("para", line);
        }
    }
    c.flush();
    c.chunks
}

pub fn render_markdown(doc: &Document, redact: &mut Redact, lang: &str, page_markers: bool) -> String {
    let mut parts: Vec<String> = vec![];
    let multi = doc.pages.len() > 1;
    for page in &doc.pages {
        if page_markers && multi {
            if !parts.is_empty() {
                parts.push("---".into());
            }
            parts.push(format!("*{} {}*", page_label(lang), page.number));
        }
        if page.empty() {
            parts.push(format!("> {}", no_text_page(lang)));
            continue;
        }
        parts.extend(render_page_markdown(page, redact));
    }
    format!("{}\n", parts.join("\n\n").trim())
}

// --------------------------------------------------------------------------- texto plano

pub fn render_text(doc: &Document, redact: &mut Redact, lang: &str, page_markers: bool) -> String {
    let mut out: Vec<String> = vec![];
    let multi = doc.pages.len() > 1;
    for page in &doc.pages {
        if page_markers && multi {
            if !out.is_empty() {
                out.push(String::new());
            }
            out.push(format!("===== {} {} =====", page_label(lang), page.number));
            out.push(String::new());
        }
        if page.empty() {
            out.push(no_text_page(lang).into());
            continue;
        }
        let mut previous_blank = false;
        for block in &page.blocks {
            if block.is_table() {
                for row in &block.rows {
                    out.push(row.iter().map(|c| redact(c)).collect::<Vec<_>>().join(" | "));
                }
                out.push(String::new());
                previous_blank = true;
                continue;
            }
            let text = block.text.trim_end();
            if text.trim().is_empty() {
                if !previous_blank {
                    out.push(String::new());
                }
                previous_blank = true;
                continue;
            }
            out.push(redact(text));
            previous_blank = false;
        }
    }
    format!("{}\n", out.join("\n").trim())
}

pub fn render(doc: &Document, redact: &mut Redact, fmt: &str, lang: &str, page_markers: bool) -> String {
    if fmt == "text" {
        render_text(doc, redact, lang, page_markers)
    } else {
        render_markdown(doc, redact, lang, page_markers)
    }
}
