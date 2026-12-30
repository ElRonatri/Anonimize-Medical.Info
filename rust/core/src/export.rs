//! Exportación del resultado: Markdown, texto, JSON y Word (port de `exporters.py`).
//!
//! El JSON nunca incluye los valores originales: sólo marcadores, categorías y cantidades.
//! El .docx se arma aquí mismo (un zip sin comprimir con el XML de Word) con los estilos de
//! la plantilla de python-docx (MIT), recortados a los que se usan; el `document.xml` es
//! idéntico al de la versión Python. No lleva metadatos de autor (docProps).

use regex::Regex;
use serde::Serialize;
use serde_json::Value;
use std::sync::LazyLock;

pub const FORMATS: [(&str, &str, &str); 4] =
    [("md", "Markdown", ".md"), ("txt", "Texto", ".txt"), ("docx", "Word", ".docx"), ("json", "JSON", ".json")];

pub fn export_bytes(fmt: &str, text: &str, meta: &Value) -> Vec<u8> {
    match fmt {
        "docx" => to_docx(text, meta.get("format").and_then(Value::as_str).unwrap_or("markdown") == "markdown"),
        "json" => to_json(text, meta, &now_iso()).into_bytes(),
        _ => text.as_bytes().to_vec(),
    }
}

// --------------------------------------------------------------------------- JSON

#[derive(Serialize)]
struct EntityOut<'a> {
    placeholder: &'a Value,
    category: &'a Value,
    count: Value,
}

#[derive(Serialize)]
struct JsonOut<'a> {
    source_file: &'a Value,
    generated_at: &'a str,
    generator: &'a str,
    language: &'a Value,
    format: Value,
    pages: &'a Value,
    ocr_pages: Value,
    replacements: Value,
    entities: Vec<EntityOut<'a>>,
    text: &'a str,
}

/// Fecha y hora UTC actual como `datetime.isoformat(timespec="seconds")`.
pub fn now_iso() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) as i64;
    iso_from_unix(secs)
}

pub fn iso_from_unix(secs: i64) -> String {
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Días desde 1970-01-01 a fecha civil (algoritmo de Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}+00:00", rem / 3600, rem % 3600 / 60, rem % 60)
}

pub fn to_json(text: &str, meta: &Value, generated_at: &str) -> String {
    let empty = vec![];
    let entities: Vec<EntityOut> = meta
        .get("entities")
        .and_then(Value::as_array)
        .unwrap_or(&empty)
        .iter()
        .map(|e| EntityOut {
            placeholder: e.get("placeholder").unwrap_or(&Value::Null),
            category: e.get("category").unwrap_or(&Value::Null),
            count: e.get("count").cloned().unwrap_or(Value::from(0)),
        })
        .collect();
    let replacements = meta.get("replacements").cloned().unwrap_or_else(|| {
        Value::from(entities.iter().map(|e| e.count.as_i64().unwrap_or(0)).sum::<i64>())
    });
    let out = JsonOut {
        source_file: meta.get("name").unwrap_or(&Value::Null),
        generated_at,
        generator: "Anonimize Medical",
        language: meta.get("language").unwrap_or(&Value::Null),
        format: meta.get("format").cloned().unwrap_or(Value::from("markdown")),
        pages: meta.get("pages").unwrap_or(&Value::Null),
        ocr_pages: meta.get("ocr_pages").cloned().unwrap_or(Value::from(0)),
        replacements,
        entities,
        text,
    };
    serde_json::to_string_pretty(&out).unwrap_or_default()
}

// --------------------------------------------------------------------------- Word

const ESCAPED_PIPE: char = '\u{0}';
const ACCENT: &str = "0F766E";
/// Ancho útil de la página de la plantilla (12240 - 2 x 1800 twips).
const BLOCK_TWIPS: usize = 8640;

static PLACEHOLDER_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[[A-Z][A-Z_]*\d*\]").unwrap());
static PLACEHOLDER_FULL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[[A-Z][A-Z_]*\d*\]$").unwrap());
static BOLD_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\*\*[^*]+\*\*").unwrap());
static HEADING_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(#{1,6})\s+(.*)$").unwrap());
static BULLET_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*[-*]\s+(.*)$").unwrap());
static NUMBERED_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*\d{1,3}[.)]\s+(.*)$").unwrap());
static TABLE_SEP_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\|?\s*:?-{3,}:?\s*(\|\s*:?-{3,}:?\s*)*\|?$").unwrap());
static PAGE_MARK_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\*([^*]+)\*$").unwrap());

/// `re.split` con un grupo de captura: trozos alternados (texto, coincidencia, texto...).
fn split_keep<'t>(re: &Regex, text: &'t str) -> Vec<&'t str> {
    let mut out = vec![];
    let mut last = 0;
    for m in re.find_iter(text) {
        out.push(&text[last..m.start()]);
        out.push(m.as_str());
        last = m.end();
    }
    out.push(&text[last..]);
    out
}

fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            // Caracteres de control no válidos en XML (Python fallaría): se omiten.
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' && c != '\r' => {}
            '\u{FFFE}' | '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
}

/// Contenido de un `w:r` como `_RunContentAppender` de python-docx.
fn run_content(text: &str, out: &mut String) {
    let mut buf = String::new();
    let flush = |buf: &mut String, out: &mut String| {
        if !buf.is_empty() {
            if buf.trim().len() < buf.len() {
                out.push_str("<w:t xml:space=\"preserve\">");
            } else {
                out.push_str("<w:t>");
            }
            escape(buf, out);
            out.push_str("</w:t>");
            buf.clear();
        }
    };
    for c in text.chars() {
        match c {
            '\t' => {
                flush(&mut buf, out);
                out.push_str("<w:tab/>");
            }
            '\r' | '\n' => {
                flush(&mut buf, out);
                out.push_str("<w:br/>");
            }
            c => buf.push(c),
        }
    }
    flush(&mut buf, out);
}

#[derive(Default)]
struct Para {
    style: Option<String>,
    xml: String,
}

impl Para {
    fn styled(style: &str) -> Self {
        Para { style: Some(style.into()), xml: String::new() }
    }

    fn run(&mut self, text: &str, bold: bool, italic: bool, accent: bool) {
        self.xml.push_str("<w:r><w:rPr>");
        self.xml.push_str(if bold { "<w:b/>" } else { "<w:b w:val=\"0\"/>" });
        self.xml.push_str(if italic { "<w:i/>" } else { "<w:i w:val=\"0\"/>" });
        if accent {
            self.xml.push_str(&format!("<w:color w:val=\"{ACCENT}\"/>"));
        }
        self.xml.push_str("</w:rPr>");
        run_content(text, &mut self.xml);
        self.xml.push_str("</w:r>");
    }

    fn line_break(&mut self) {
        self.xml.push_str("<w:r><w:br/></w:r>");
    }

    fn page_break() -> Self {
        Para { style: None, xml: "<w:r><w:br w:type=\"page\"/></w:r>".into() }
    }

    fn add_runs(&mut self, content: &str, markdown: bool, bold: bool, italic: bool) {
        let parts = if markdown { split_keep(&BOLD_RE, content) } else { vec![content] };
        for part in parts {
            if part.is_empty() {
                continue;
            }
            let (mut part, mut is_bold) = (part, bold);
            if markdown && part.starts_with("**") && part.ends_with("**") && part.chars().count() > 4 {
                part = &part[2..part.len() - 2];
                is_bold = true;
            }
            for chunk in split_keep(&PLACEHOLDER_RE, part) {
                if chunk.is_empty() {
                    continue;
                }
                let placeholder = PLACEHOLDER_FULL.is_match(chunk);
                self.run(&chunk.replace(ESCAPED_PIPE, "|"), is_bold || placeholder, italic, placeholder);
            }
        }
    }

    fn render(&self, out: &mut String) {
        if self.style.is_none() && self.xml.is_empty() {
            out.push_str("<w:p/>");
            return;
        }
        out.push_str("<w:p>");
        if let Some(s) = &self.style {
            out.push_str(&format!("<w:pPr><w:pStyle w:val=\"{s}\"/></w:pPr>"));
        }
        out.push_str(&self.xml);
        out.push_str("</w:p>");
    }
}

struct Body {
    xml: String,
    paragraphs: usize,
    pending: Vec<String>,
    markdown: bool,
}

impl Body {
    fn emit(&mut self, p: Para) {
        p.render(&mut self.xml);
        self.paragraphs += 1;
    }

    fn flush(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let mut p = Para::default();
        for (n, line) in self.pending.iter().enumerate() {
            if n > 0 {
                p.line_break();
            }
            p.add_runs(line, self.markdown, false, false);
        }
        self.pending.clear();
        self.emit(p);
    }

    fn single(&mut self, style: Option<&str>, content: &str, italic: bool) {
        self.flush();
        let mut p = style.map(Para::styled).unwrap_or_default();
        p.add_runs(content, self.markdown, false, italic);
        self.emit(p);
    }

    fn table(&mut self, rows: &[Vec<String>]) {
        let width = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
        let col = BLOCK_TWIPS / width;
        self.xml.push_str("<w:tbl><w:tblPr><w:tblStyle w:val=\"TableGrid\"/><w:tblW w:type=\"auto\" w:w=\"0\"/><w:tblLook w:firstColumn=\"1\" w:firstRow=\"1\" w:lastColumn=\"0\" w:lastRow=\"0\" w:noHBand=\"0\" w:noVBand=\"1\" w:val=\"04A0\"/></w:tblPr><w:tblGrid>");
        for _ in 0..width {
            self.xml.push_str(&format!("<w:gridCol w:w=\"{col}\"/>"));
        }
        self.xml.push_str("</w:tblGrid>");
        for (r, cells) in rows.iter().enumerate() {
            self.xml.push_str("<w:tr>");
            for c in 0..width {
                self.xml.push_str(&format!("<w:tc><w:tcPr><w:tcW w:type=\"dxa\" w:w=\"{col}\"/></w:tcPr>"));
                let mut p = Para::default();
                p.add_runs(cells.get(c).map_or("", String::as_str), self.markdown, r == 0, false);
                p.render(&mut self.xml);
                self.xml.push_str("</w:tc>");
            }
            self.xml.push_str("</w:tr>");
        }
        self.xml.push_str("</w:tbl>");
        self.emit(Para::default());
    }
}

/// Cuerpo de `word/document.xml` (sin la declaración ni `sectPr`).
pub fn docx_body(text: &str, markdown: bool) -> String {
    let normalized = text.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut b = Body { xml: String::new(), paragraphs: 0, pending: vec![], markdown };
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let stripped = line.trim();
        i += 1;
        if !markdown {
            if stripped.starts_with("=====") && stripped.ends_with("=====") {
                b.flush();
                if b.paragraphs > 1 {
                    b.emit(Para::page_break());
                }
                b.single(None, stripped.trim_matches(['=', ' ']), true);
            } else if !stripped.is_empty() {
                b.pending.push(line.trim_end().to_string());
            } else {
                b.flush();
            }
            continue;
        }
        if stripped.is_empty() {
            b.flush();
        } else if stripped == "---" {
            b.flush();
            b.emit(Para::page_break());
        } else if let Some(h) = HEADING_RE.captures(stripped) {
            let level = h[1].len().min(4);
            b.single(Some(&format!("Heading{level}")), &h[2], false);
        } else if stripped.starts_with('|') {
            b.flush();
            let mut rows: Vec<Vec<String>> = vec![];
            i -= 1;
            while i < lines.len() && lines[i].trim().starts_with('|') {
                let row = lines[i].trim();
                if !TABLE_SEP_RE.is_match(row) {
                    let row = row.replace("\\|", &ESCAPED_PIPE.to_string());
                    rows.push(row.trim_matches('|').split('|').map(|c| c.trim().to_string()).collect());
                }
                i += 1;
            }
            if !rows.is_empty() {
                b.table(&rows);
            }
        } else if let Some(c) = BULLET_RE.captures(line) {
            b.single(Some("ListBullet"), &c[1], false);
        } else if let Some(c) = NUMBERED_RE.captures(line) {
            b.single(Some("ListNumber"), &c[1], false);
        } else if let Some(c) = PAGE_MARK_RE.captures(stripped) {
            b.single(None, &c[1], true);
        } else if stripped.starts_with('>') {
            b.single(None, stripped.trim_start_matches(['>', ' ']), true);
        } else {
            b.pending.push(stripped.to_string());
        }
    }
    b.flush();
    b.xml
}

const DOCUMENT_HEAD: &str = r#"<?xml version='1.0' encoding='UTF-8' standalone='yes'?>
<w:document xmlns:wpc="http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas" xmlns:mo="http://schemas.microsoft.com/office/mac/office/2008/main" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:mv="urn:schemas-microsoft-com:mac:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:v="urn:schemas-microsoft-com:vml" xmlns:wp14="http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:w10="urn:schemas-microsoft-com:office:word" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" xmlns:wpg="http://schemas.microsoft.com/office/word/2010/wordprocessingGroup" xmlns:wpi="http://schemas.microsoft.com/office/word/2010/wordprocessingInk" xmlns:wne="http://schemas.microsoft.com/office/word/2006/wordml" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" mc:Ignorable="w14 wp14"><w:body>"#;
const DOCUMENT_TAIL: &str = r#"<w:sectPr w:rsidR="00FC693F" w:rsidRPr="0006063C" w:rsidSect="00034616"><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1800" w:bottom="1440" w:left="1800" w:header="720" w:footer="720" w:gutter="0"/><w:cols w:space="720"/><w:docGrid w:linePitch="360"/></w:sectPr></w:body></w:document>"#;

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/></Types>"#;
const ROOT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
const DOCUMENT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering" Target="numbering.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme" Target="theme/theme1.xml"/></Relationships>"#;

pub fn document_xml(text: &str, markdown: bool) -> String {
    format!("{DOCUMENT_HEAD}{}{DOCUMENT_TAIL}", docx_body(text, markdown))
}

pub fn to_docx(text: &str, markdown: bool) -> Vec<u8> {
    let document = document_xml(text, markdown);
    let parts: [(&str, &[u8]); 7] = [
        ("[Content_Types].xml", CONTENT_TYPES.as_bytes()),
        ("_rels/.rels", ROOT_RELS.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", DOCUMENT_RELS.as_bytes()),
        ("word/styles.xml", include_bytes!("../assets/docx/styles.xml")),
        ("word/numbering.xml", include_bytes!("../assets/docx/numbering.xml")),
        ("word/theme/theme1.xml", include_bytes!("../assets/docx/theme1.xml")),
    ];
    zip_stored(&parts)
}

// --------------------------------------------------------------------------- zip

fn crc32(data: &[u8]) -> u32 {
    static TABLE: LazyLock<[u32; 256]> = LazyLock::new(|| {
        let mut t = [0u32; 256];
        for (i, slot) in t.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            *slot = c;
        }
        t
    });
    !data.iter().fold(!0u32, |c, &b| TABLE[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8))
}

/// Zip sin compresión ("stored"), fecha fija 1980-01-01.
pub fn zip_stored(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = vec![];
    let mut central = vec![];
    for (name, data) in parts {
        let (crc, size, offset) = (crc32(data), data.len() as u32, out.len() as u32);
        let common = |buf: &mut Vec<u8>| {
            buf.extend_from_slice(&20u16.to_le_bytes()); // versión necesaria
            buf.extend_from_slice(&0u16.to_le_bytes()); // banderas
            buf.extend_from_slice(&0u16.to_le_bytes()); // método: sin compresión
            buf.extend_from_slice(&0u16.to_le_bytes()); // hora
            buf.extend_from_slice(&0x0021u16.to_le_bytes()); // fecha 1980-01-01
            buf.extend_from_slice(&crc.to_le_bytes());
            buf.extend_from_slice(&size.to_le_bytes());
            buf.extend_from_slice(&size.to_le_bytes());
            buf.extend_from_slice(&(name.len() as u16).to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes()); // extra
        };
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        common(&mut out);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);

        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // versión que lo creó
        common(&mut central);
        central.extend_from_slice(&[0u8; 6]); // comentario, disco, atributos internos
        central.extend_from_slice(&0u32.to_le_bytes()); // atributos externos
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let (cd_offset, cd_size) = (out.len() as u32, central.len() as u32);
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0u8; 4]);
    out.extend_from_slice(&(parts.len() as u16).to_le_bytes());
    out.extend_from_slice(&(parts.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_dates() {
        assert_eq!(iso_from_unix(0), "1970-01-01T00:00:00+00:00");
        assert_eq!(iso_from_unix(1_798_502_400), "2026-12-29T00:00:00+00:00");
        assert_eq!(iso_from_unix(951_782_400 + 3_661), "2000-02-29T01:01:01+00:00");
    }

    #[test]
    fn crc_and_zip() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        let z = zip_stored(&[("a.txt", b"hola")]);
        assert_eq!(&z[..4], b"PK\x03\x04");
        assert!(z.windows(4).any(|w| w == b"PK\x05\x06"));
    }

    #[test]
    fn runs_like_python_docx() {
        let body = docx_body("a\tb  c\n**x** y [PACIENTE_1] & <z>\n\n=====\n", true);
        assert_eq!(
            body,
            "<w:p><w:r><w:rPr><w:b w:val=\"0\"/><w:i w:val=\"0\"/></w:rPr><w:t>a</w:t><w:tab/><w:t>b  c</w:t></w:r><w:r><w:br/></w:r><w:r><w:rPr><w:b/><w:i w:val=\"0\"/></w:rPr><w:t>x</w:t></w:r><w:r><w:rPr><w:b w:val=\"0\"/><w:i w:val=\"0\"/></w:rPr><w:t xml:space=\"preserve\"> y </w:t></w:r><w:r><w:rPr><w:b/><w:i w:val=\"0\"/><w:color w:val=\"0F766E\"/></w:rPr><w:t>[PACIENTE_1]</w:t></w:r><w:r><w:rPr><w:b w:val=\"0\"/><w:i w:val=\"0\"/></w:rPr><w:t xml:space=\"preserve\"> &amp; &lt;z&gt;</w:t></w:r></w:p><w:p><w:r><w:rPr><w:b w:val=\"0\"/><w:i w:val=\"0\"/></w:rPr><w:t>=====</w:t></w:r></w:p>"
        );
    }
}
