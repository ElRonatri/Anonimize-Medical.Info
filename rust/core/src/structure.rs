//! Analizador estructural (fase 1a de docs/arquitectura-deteccion-v2.md). Equivalente a
//! `backend/anonymizer/structure.py`: líneas, secciones, registros y campos lógicos con sus
//! continuaciones, en posiciones (bytes) del texto recibido. Función pura. Todavía no la usa el
//! detector. El verificador (`guard.rs`) no debe importar este módulo.

use crate::rules::{self, LabelRule};
use crate::rx::fancy;
use fancy_regex::Regex;
use std::collections::BTreeMap;
use std::sync::LazyLock;

pub const MAX_FIELD_LINES: usize = 6;
pub const MAX_FIELD_CHARS: usize = 240;
pub const MAX_BLANKS: usize = 2;

pub const BLANK: &str = "blank";
pub const HEADING: &str = "heading";
pub const LABEL: &str = "label";
pub const TABLE_ROW: &str = "table_row";
pub const RECORD: &str = "record";
pub const TEXT: &str = "text";

fn rx(p: &str) -> Regex {
    fancy(p).expect("regex")
}

static HEADING_MD_RE: LazyLock<Regex> = LazyLock::new(|| rx(r"^[ \t]*#{1,6}[ \t]+\S"));
static RECORD_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"(?i)^[ \t>*•\-|]*(?:\*\*)?(?:cama|cub[ií]culo|box|sala|bed)[ \t]*(?:n[°º]\.?[ \t]*)?\d")
});
static LEAD_RE: LazyLock<Regex> = LazyLock::new(|| rx(r"^[ \t]*(?:[-*•>][ \t]+)?(?:\*\*|__)?"));
static CLINICAL_LABEL_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(concat!(
        r"(?i)^[ \t]*(?:[-*•>][ \t]+)?(?:\*\*|__)?(?:diagn[oó]sticos?|dg|hip[oó]tesis(?:[ \t]+diagn[oó]stica)?|indicaciones",
        r"|tratamiento|rp|receta|medicamentos?|f[aá]rmacos?|examen(?:[ \t]+f[ií]sico)?|ex[aá]menes|laboratorio",
        r"|signos[ \t]+vitales|evoluci[oó]n|plan|antecedentes|anamnesis|motivo(?:[ \t]+de[ \t]+consulta)?|alergias",
        r"|epicrisis|procedimientos?|cie-?10)\b[^\n:]{0,20}[:：]"
    ))
});
const CLINICAL_TITLES: &[&str] = &[
    "diagn", "indicac", "tratamiento", "evoluc", "examen", "laborator", "signos vitales", "plan", "epicrisis",
    "anamnesis", "antecedentes", "procedim", "receta", "medicament", "alergia",
];
const PERSONAL_TITLES: &[&str] =
    &["identificaci", "datos del paciente", "datos personales", "datos de la paciente", "contacto", "paciente"];

const STREET_PREFIXES: &[&str] = &[
    "av", "avda", "avenida", "calle", "pasaje", "psje", "pje", "camino", "pob", "poblacion", "población", "villa",
    "jiron", "jirón", "jr", "calzada", "diagonal", "carrera", "cra", "street", "st", "road", "rd", "avenue", "ave",
];
static UNIT_LINE_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(concat!(
        r"(?i)^(?:depto|dpto|departamento|block|blk|torre|casa|piso|of|oficina|local|interior|int|parcela|lote|sitio)",
        r"\.?[ \t]*(?:n[°º]\.?[ \t]*)?\d"
    ))
});
static HOUSE_LINE_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"(?i)^(?:(?:n[°º]|nro|n[úu]m|#)\.?[ \t]*)?\d{1,5}(?!\d)(?![.,]\d)[A-Za-z]?(?![^\W\d_])")
});
static MEASURE_RE: LazyLock<Regex> = LazyLock::new(|| {
    rx(concat!(
        r"(?i)\d[ \t]*(?:mg|mcg|ug|g|kg|ml|dl|l|mmhg|mm|cm|ui|u|meq|mmol|lpm|rpm|%|x|hrs?|horas?|d[ií]as?|semanas?",
        r"|meses|años?|°c|ºc)(?![^\W\d_])|(?<!\d)\d{1,3}[ \t]*/[ \t]*\d{1,3}(?!\d)|\d[.,]\d"
    ))
});
static RESULT_START_RE: LazyLock<Regex> =
    LazyLock::new(|| rx(r"(?<![\w°º⁺₀-₉])[A-Za-z][A-Za-z0-9°º⁺+₀-₉]{0,11}[\-−⁻]?[ \t]*[=:][ \t]*[-+<>]?\d"));
static WORD_RE: LazyLock<Regex> = LazyLock::new(|| rx(r"[^\W\d_]+"));
static CAP_WORD_RE: LazyLock<Regex> = LazyLock::new(|| rx(r"^[^\W\d_a-záéíóúñü]"));
const PARTICLES: &[&str] = &["de", "del", "la", "las", "los", "el", "y"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub start: usize,
    pub end: usize,
    pub page: usize,
    pub kind: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub start: usize,
    pub end: usize,
    pub title_start: usize,
    pub title_end: usize,
    pub kind: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub label_start: usize,
    pub label_end: usize,
    pub kind: &'static str,
    pub category: &'static str,
    pub segments: Vec<(usize, usize)>,
    pub closed_by: &'static str,
    pub ambiguous: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Layout {
    pub lines: Vec<Line>,
    pub sections: Vec<Section>,
    pub records: Vec<Record>,
    pub fields: Vec<Field>,
}

fn is_match(re: &Regex, s: &str) -> bool {
    re.is_match(s).unwrap_or(false)
}

fn has_digit(s: &str) -> bool {
    s.bytes().any(|b| b.is_ascii_digit())
}

fn strip_span(text: &str, mut start: usize, mut end: usize) -> (usize, usize) {
    while start < end && matches!(text.as_bytes()[start], b' ' | b'\t' | b'*' | b'_') {
        start += 1;
    }
    while end > start && matches!(text.as_bytes()[end - 1], b' ' | b'\t' | b'*' | b'_' | b',' | b';' | b':') {
        end -= 1;
    }
    (start, end)
}

fn split_lines(text: &str, page_starts: &[usize]) -> Vec<(usize, usize, usize)> {
    let mut pages: Vec<usize> = page_starts.to_vec();
    pages.sort_unstable();
    if pages.is_empty() {
        pages.push(0);
    }
    let mut out = vec![];
    let (mut pos, mut page) = (0, 0);
    loop {
        let nl = text[pos..].find('\n').map(|i| pos + i);
        let end = nl.unwrap_or(text.len());
        while page + 1 < pages.len() && pages[page + 1] <= pos {
            page += 1;
        }
        out.push((pos, end, page));
        match nl {
            Some(n) => pos = n + 1,
            None => break,
        }
    }
    out
}

fn is_heading(s: &str) -> bool {
    if is_match(&HEADING_MD_RE, s) {
        return true;
    }
    let v = s.trim().trim_matches(['*', '_']).trim();
    let letters: Vec<char> = v.chars().filter(|c| c.is_alphabetic()).collect();
    letters.len() >= 2
        && v.chars().count() <= 40
        && !v.contains(':')
        && !has_digit(v)
        && letters.iter().all(|c| c.is_uppercase())
        && v.split_whitespace().count() <= 5
}

fn classify(s: &str, is_label: bool) -> &'static str {
    if s.trim().is_empty() {
        BLANK
    } else if is_match(&RECORD_RE, s) {
        RECORD
    } else if s.matches('|').count() >= 2 || s.matches('\t').count() >= 2 {
        TABLE_ROW
    } else if is_label || is_match(&CLINICAL_LABEL_RE, s) {
        LABEL
    } else if is_heading(s) {
        HEADING
    } else {
        TEXT
    }
}

fn section_kind(title: &str) -> &'static str {
    let t = title.to_lowercase();
    if CLINICAL_TITLES.iter().any(|k| t.contains(k)) {
        "clinical"
    } else if PERSONAL_TITLES.iter().any(|k| t.contains(k)) {
        "personal"
    } else {
        "unknown"
    }
}

fn value_extent(text: &str, start: usize, end: usize) -> (usize, usize) {
    let rest = &text[start..end];
    let mut cut = rest.len();
    if let Some(m) = rules::VALUE_STOP_RE.find(rest).ok().flatten() {
        cut = m.start();
    }
    if let Some(m) = rules::NEXT_LABEL_RE.find(&rest[..cut]).ok().flatten() {
        if m.start() > 0 {
            cut = m.start();
        }
    }
    strip_span(text, start, start + cut)
}

/// Un resultado («Na+=139», «Hb: 13.2») cierra el tramo de domicilio en la misma línea.
fn cut_result(text: &str, start: usize, end: usize) -> (usize, usize) {
    match RESULT_START_RE.find(&text[start..end]).ok().flatten() {
        Some(cut) if cut.start() > 0 => strip_span(text, start, start + cut.start()),
        _ => (start, end),
    }
}

fn words(s: &str) -> Vec<&str> {
    WORD_RE.find_iter(s).map_while(Result::ok).map(|m| m.as_str()).collect()
}

fn address_shape(value: &str, previous: &str, clinical: &dyn Fn(&str) -> bool) -> Option<&'static str> {
    let lead = LEAD_RE.find(value).ok().flatten().map_or(0, |m| m.end());
    let v = value[lead..].trim();
    if v.is_empty() || v.starts_with('[') {
        return None;
    }
    if is_match(&UNIT_LINE_RE, v) {
        return Some("unit");
    }
    if is_match(&MEASURE_RE, v) {
        return None;
    }
    let ws = words(v);
    let head = ws.iter().map(|w| w.to_lowercase()).find(|w| !PARTICLES.contains(&w.as_str()));
    if let Some(h) = &head {
        if clinical(h) {
            return None;
        }
    }
    if is_match(&HOUSE_LINE_RE, v) {
        return if matches!(previous, "street_prefix" | "street") { Some("house") } else { None };
    }
    let cap = |w: &str| is_match(&CAP_WORD_RE, w);
    if !ws.is_empty() && cap(ws[0]) && (previous == "street_prefix" || previous == "street" && has_digit(v)) {
        return Some("street");
    }
    if matches!(previous, "house" | "street_number" | "unit")
        && !ws.is_empty()
        && ws.len() <= 3
        && ws.iter().all(|w| cap(w) || PARTICLES.contains(&w.to_lowercase().as_str()))
        && !has_digit(v)
    {
        return Some("commune");
    }
    None
}

fn value_state(value: &str) -> &'static str {
    let ws: Vec<String> = words(value).iter().map(|w| w.to_lowercase()).collect();
    if has_digit(value) {
        "street_number"
    } else if (1..=2).contains(&ws.len()) && ws.iter().all(|w| STREET_PREFIXES.contains(&w.as_str())) {
        "street_prefix"
    } else {
        "street"
    }
}

/// Estructura del texto. `clinical_word` dice si una palabra (en minúsculas) es clínica.
pub fn analyze(text: &str, page_starts: &[usize], clinical_word: &dyn Fn(&str) -> bool) -> Layout {
    let lowered = rules::lower_same_length(text);
    let (regex, active) = rules::combined_rules(true, true);
    let raw = split_lines(text, page_starts);
    let starts: Vec<usize> = raw.iter().map(|r| r.0).collect();
    let mut label_at: BTreeMap<usize, Vec<(usize, usize, usize)>> = BTreeMap::new();
    for caps in regex.captures_iter(&lowered).map_while(Result::ok) {
        let m = caps.get(0).expect("match");
        let index = (0..active.len()).find(|i| caps.name(&format!("r{i}")).is_some()).unwrap_or(0);
        let line = starts.partition_point(|&s| s <= m.start()).saturating_sub(1);
        label_at.entry(line).or_default().push((m.start(), m.end(), index));
    }
    let mut lines = vec![];
    for (i, &(start, end, page)) in raw.iter().enumerate() {
        let is_label = label_at.get(&i).and_then(|v| v.first()).is_some_and(|&(ls, _, _)| {
            let before = &text[start..ls];
            let lead = LEAD_RE.find(before).ok().flatten().map_or(0, |m| m.end());
            before[lead..].trim().is_empty()
        });
        lines.push(Line { start, end, page, kind: classify(&text[start..end], is_label) });
    }
    let mut sections: Vec<Section> = vec![];
    let mut records: Vec<Record> = vec![];
    for ln in &lines {
        if ln.kind == HEADING {
            if let Some(prev) = sections.last_mut() {
                prev.end = ln.start;
            }
            sections.push(Section {
                start: ln.start,
                end: text.len(),
                title_start: ln.start,
                title_end: ln.end,
                kind: section_kind(&text[ln.start..ln.end]),
            });
        }
        if ln.kind == RECORD {
            if let Some(prev) = records.last_mut() {
                if prev.end == text.len() {
                    prev.end = ln.start;
                }
            }
            records.push(Record { start: ln.start, end: text.len() });
        } else if ln.kind == HEADING {
            if let Some(prev) = records.last_mut() {
                if prev.end == text.len() {
                    prev.end = ln.start;
                }
            }
        }
    }
    let mut fields = vec![];
    for (&i, matches) in &label_at {
        for &(ms, me, index) in matches {
            fields.push(field(text, &lines, i, ms, me, &active[index], clinical_word));
        }
    }
    Layout { lines, sections, records, fields }
}

fn next_content(lines: &[Line], i: usize) -> Option<usize> {
    let mut blanks = 0;
    let mut j = i + 1;
    while j < lines.len() {
        if lines[j].kind != BLANK {
            return Some(j);
        }
        blanks += 1;
        if blanks > MAX_BLANKS {
            return None;
        }
        j += 1;
    }
    None
}

fn closing(kind: &str) -> Option<&'static str> {
    match kind {
        LABEL => Some("label"),
        HEADING => Some("section"),
        RECORD | TABLE_ROW => Some("record"),
        _ => None,
    }
}

fn field(
    text: &str,
    lines: &[Line],
    mut i: usize,
    ms: usize,
    me: usize,
    rule: &LabelRule,
    clinical_word: &dyn Fn(&str) -> bool,
) -> Field {
    let mut f = Field {
        label_start: ms,
        label_end: me,
        kind: rule.kind,
        category: rule.category,
        segments: vec![],
        closed_by: "end",
        ambiguous: false,
    };
    let line = &lines[i];
    let address = rule.kind == "address";
    let (mut start, mut end) = value_extent(text, me, line.end);
    let mut full = end;
    if address {
        (start, end) = cut_result(text, start, end);
    }
    if end > start {
        f.segments.push((start, end));
    } else {
        // «Nombre:» solo al final de la línea: el valor va en la siguiente (si no es otro campo)
        let Some(j) = next_content(lines, i) else {
            f.closed_by = "blank";
            return f;
        };
        if let Some(c) = closing(lines[j].kind) {
            f.closed_by = c;
            return f;
        }
        if lines[j].page != line.page {
            f.closed_by = "page";
            return f;
        }
        (start, end) = value_extent(text, lines[j].start, lines[j].end);
        full = end;
        if address {
            (start, end) = cut_result(text, start, end);
        }
        if end > start {
            f.segments.push((start, end));
        }
        i = j;
    }
    let _ = start;
    if !address || f.segments.is_empty() || end < full {
        // tras un resultado no sigue el domicilio
        f.closed_by = if end < lines[i].end && !text[end..lines[i].end].trim().is_empty() { "label" } else { "end" };
        return f;
    }
    let (ls, le) = *f.segments.last().expect("segment");
    let mut state = value_state(&text[ls..le]);
    let mut used = 1;
    let mut chars = text[ls..le].chars().count();
    loop {
        let Some(j) = next_content(lines, i) else {
            f.closed_by = if i + 1 < lines.len() { "blank" } else { "end" };
            return f;
        };
        let nxt = &lines[j];
        let (s, e) = value_extent(text, nxt.start, nxt.end);
        let (s, e) = cut_result(text, s, e);
        let raw = &text[s..e];
        let close = closing(nxt.kind);
        // una línea en mayúsculas sin «#» puede ser la calle («AV.» + «PEDRO DE VALDIVIA»)
        let soft = nxt.kind == HEADING && !is_match(&HEADING_MD_RE, &text[nxt.start..nxt.end]);
        let shape = if close.is_none() || soft { address_shape(raw, state, clinical_word) } else { None };
        let Some(shape) = shape else {
            f.closed_by = close.unwrap_or("shape");
            return f;
        };
        if nxt.page != lines[i].page {
            f.closed_by = "page"; // sigue en otra página: a revisión, sin extender
            f.ambiguous = true;
            return f;
        }
        let n = raw.chars().count();
        if used >= MAX_FIELD_LINES || chars + n > MAX_FIELD_CHARS {
            f.closed_by = "limit";
            f.ambiguous = true;
            return f;
        }
        f.segments.push((s, e));
        used += 1;
        chars += n;
        i = j;
        if shape == "commune" {
            f.closed_by = "shape";
            return f;
        }
        state = if shape == "street" && has_digit(raw) { "street_number" } else { shape };
    }
}
