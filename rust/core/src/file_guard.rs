//! Verificación del archivo final en memoria, antes de escribirlo (port de `file_guard.py`).
//!
//! TXT/MD: UTF-8 estricto. JSON: el texto y todas las demás cadenas (metadatos). DOCX: cuerpo,
//! encabezados, pies, notas, comentarios y propiedades; una parte inesperada bloquea. El PDF lo
//! lee `anonimizer_pdf::inspect` y se pasa aquí como secciones. Nunca devuelve valores.

use crate::guard::{self, Finding, CRITICAL};
use crate::rx::fancy;
use fancy_regex::Regex;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::LazyLock;

static DOCX_TEXT_PARTS: LazyLock<Regex> = LazyLock::new(|| {
    fancy(concat!(
        r"^(?:word/(?:document|header\d*|footer\d*|footnotes|endnotes|comments(?:Extended)?|people)\.xml",
        r"|docProps/(?:core|app|custom)\.xml|customXml/item(?:Props)?\d+\.xml)$"
    ))
    .expect("regex")
});
static DOCX_ALLOWED: LazyLock<Regex> = LazyLock::new(|| {
    fancy(concat!(
        r"^(?:\[Content_Types\]\.xml|_rels/\.rels|word/_rels/[\w.]+\.rels|word/(?:styles|numbering|settings|",
        r"fontTable|webSettings|stylesWithEffects|theme/theme\d+)\.xml|customXml/_rels/item\d+\.xml\.rels",
        r"|docProps/thumbnail\.(?:jpeg|png))$"
    ))
    .expect("regex")
});
static XML_BREAK: LazyLock<Regex> =
    LazyLock::new(|| fancy(r"</w:p>|<w:br/>|<w:tab/>|</w:tc>").expect("regex"));
// Una fila de tabla es una línea con sus celdas separadas por «|» (como `_xml_text` de Python).
static XML_CELL: LazyLock<Regex> = LazyLock::new(|| fancy(r"</w:p>\s*</w:tc>").expect("regex"));
static XML_ROW: LazyLock<Regex> = LazyLock::new(|| fancy(r"</w:tr>").expect("regex"));
static XML_TAG: LazyLock<Regex> = LazyLock::new(|| fancy(r"<[^>]+>").expect("regex"));

/// (dónde, texto) de cada parte revisable.
pub type Sections = Vec<(String, String)>;
/// Secciones, partes sin revisar e imágenes; Err si el archivo no se pudo leer.
pub type Parts = Result<(Sections, Vec<String>, usize), String>;

#[derive(Debug, Default)]
pub struct Inspection {
    pub fmt: String,
    pub findings: Vec<Finding>,
    pub leaked: usize,
    pub unverified: Vec<String>,
    pub images: usize,
}

impl Inspection {
    pub fn blocking_unverified(&self) -> bool {
        self.unverified.iter().any(|u| u.starts_with("block:"))
    }

    pub fn verdict(&self) -> &'static str {
        if self.leaked > 0
            || self.findings.iter().any(|f| f.severity == CRITICAL)
            || self.blocking_unverified()
        {
            "block"
        } else if !self.findings.is_empty() {
            // alerta de identidad pendiente: tampoco se entrega hasta que el usuario la resuelva
            "review"
        } else {
            "pass"
        }
    }

    /// Avisos que no son alertas de identidad (p. ej. páginas como imagen ya censuradas).
    pub fn notices(&self) -> Vec<&str> {
        self.unverified.iter().filter(|u| !u.starts_with("block:")).map(String::as_str).collect()
    }

    /// Informe sin valores (para la interfaz y los logs), con las mismas claves que Python.
    pub fn public(&self) -> Value {
        let s = guard::summary(&self.findings);
        let wheres: BTreeSet<&str> = self.findings.iter().map(|f| f.r#where.as_str()).collect();
        json!({"format": self.fmt, "verdict": self.verdict(), "leaked": self.leaked, "critical": s["critical"],
               "review": s["review"], "by_category": s["by_category"], "pages": s["pages"], "where": wheres,
               "unverified": self.unverified, "notices": self.notices(), "images": self.images,
               "alerts": self.findings.iter().map(Finding::public).collect::<Vec<_>>()})
    }
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest[..rest.len().min(12)].find(';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..end];
        let ch = match ent {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                u32::from_str_radix(&ent[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
            }
            _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn xml_text(xml: &str) -> String {
    let cells = XML_CELL.replace_all(xml, " | ");
    let rows = XML_ROW.replace_all(&cells, "\n");
    let broken = XML_BREAK.replace_all(&rows, "\n");
    let text = unescape(&XML_TAG.replace_all(&broken, " "));
    // Cada etiqueta deja un espacio: sin colapsarlos, «Fono:» y su valor quedan separados por
    // huecos que no existen en el documento y las reglas de varias líneas dejan de aplicarse.
    text.split('\n').map(collapse_blanks).collect::<Vec<_>>().join("\n")
}

/// Como `re.sub(r"[ \t]+", " ", line).strip()` de Python.
fn collapse_blanks(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut gap = false;
    for ch in line.chars() {
        if ch == ' ' || ch == '\t' {
            gap = true;
        } else {
            if gap {
                out.push(' ');
            }
            gap = false;
            out.push(ch);
        }
    }
    out.trim().to_string()
}

fn json_strings(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Array(a) => a.iter().for_each(|x| json_strings(x, out)),
        Value::Object(m) => {
            for (k, x) in m {
                out.push(k.clone());
                json_strings(x, out);
            }
        }
        _ => {}
    }
}

/// Entradas de un zip leídas desde el directorio central. Sólo «stored» (la app no comprime): otro
/// método no se puede revisar y se informa como error.
fn zip_entries(data: &[u8]) -> Result<Vec<(String, &[u8])>, String> {
    let u16_at = |i: usize| {
        data.get(i..i + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]) as usize)
            .ok_or("zip")
    };
    let u32_at = |i: usize| {
        data.get(i..i + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
            .ok_or("zip")
    };
    let eocd = (0..data.len().saturating_sub(21))
        .rev()
        .find(|&i| data[i..].starts_with(b"PK\x05\x06"))
        .ok_or("zip")?;
    let (count, mut p) = (u16_at(eocd + 10)?, u32_at(eocd + 16)?);
    let mut out = vec![];
    for _ in 0..count {
        if !data.get(p..).is_some_and(|d| d.starts_with(b"PK\x01\x02")) {
            return Err("zip".into());
        }
        let (method, size) = (u16_at(p + 10)?, u32_at(p + 20)?);
        let (nlen, xlen, clen, local) = (
            u16_at(p + 28)?,
            u16_at(p + 30)?,
            u16_at(p + 32)?,
            u32_at(p + 42)?,
        );
        let name = String::from_utf8(data.get(p + 46..p + 46 + nlen).ok_or("zip")?.to_vec())
            .map_err(|_| "zip")?;
        if method != 0 {
            return Err("zip_compressed".into());
        }
        let start = local + 30 + u16_at(local + 26)? + u16_at(local + 28)?;
        out.push((name, data.get(start..start + size).ok_or("zip")?));
        p += 46 + nlen + xlen + clen;
    }
    Ok(out)
}

/// (dónde, texto) y partes sin revisar de un archivo de texto o .docx.
pub fn text_parts(fmt: &str, data: &[u8]) -> Result<(Sections, Vec<String>), String> {
    let utf8 = |d: &[u8]| String::from_utf8(d.to_vec()).map_err(|_| "utf8".to_string());
    match fmt {
        "txt" | "md" => Ok((vec![("text".into(), utf8(data)?)], vec![])),
        "json" => {
            let v: Value = serde_json::from_str(&utf8(data)?).map_err(|_| "json")?;
            let body = v
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let mut meta = vec![];
            if let Value::Object(m) = &v {
                for (k, x) in m.iter().filter(|(k, _)| k.as_str() != "text") {
                    meta.push(k.clone());
                    json_strings(x, &mut meta);
                }
            }
            Ok((
                vec![("text".into(), body), ("metadata".into(), meta.join("\n"))],
                vec![],
            ))
        }
        "docx" => {
            let (mut out, mut unverified) = (vec![], vec![]);
            for (name, bytes) in zip_entries(data)? {
                if DOCX_TEXT_PARTS.is_match(&name).unwrap_or(false) {
                    let w = if name.starts_with("docProps") || name.starts_with("customXml") {
                        "metadata"
                    } else if name.contains("header") {
                        "header"
                    } else if name.contains("footer") {
                        "footer"
                    } else if name.contains("comment") || name.contains("people") {
                        "comment"
                    } else {
                        "text"
                    };
                    out.push((w.to_string(), xml_text(&utf8(bytes)?)));
                } else if !DOCX_ALLOWED.is_match(&name).unwrap_or(false) {
                    let folder = name.rsplit_once('/').map_or(name.as_str(), |(f, _)| f);
                    unverified.push(format!("block:docx_part:{folder}"));
                }
            }
            Ok((out, unverified))
        }
        _ => Err("unsupported_format".into()),
    }
}

/// Revisa secciones ya extraídas (`text_parts` o el lector de PDF). `hidden`: cuenta de valores que
/// ocultó el motor principal y siguen en una sección (la calcula quien llama).
pub fn inspect_sections(
    fmt: &str,
    sections: Parts,
    source: Option<&str>,
    filename: Option<&str>,
    whitelist: &[String],
    hidden: &dyn Fn(&str) -> usize,
) -> Inspection {
    let mut out = Inspection {
        fmt: fmt.to_string(),
        ..Default::default()
    };
    match sections {
        Ok((sections, unverified, images)) => {
            out.unverified = unverified;
            out.images = images;
            for (w, text) in &sections {
                if text.is_empty() {
                    continue;
                }
                out.findings.extend(guard::scan(
                    text,
                    if w == "text" { source } else { None },
                    w,
                    whitelist,
                ));
                out.leaked += hidden(text);
            }
            if let Some(name) = filename {
                out.findings.extend(guard::scan_filename(name));
            }
        }
        Err(_) => out.unverified.push("block:file_unreadable".into()),
    }
    out
}

/// Atajo para TXT/MD/JSON/DOCX.
pub fn inspect(
    fmt: &str,
    data: &[u8],
    source: Option<&str>,
    filename: Option<&str>,
    whitelist: &[String],
) -> Inspection {
    let parts = text_parts(fmt, data).map(|(s, u)| (s, u, 0));
    inspect_sections(fmt, parts, source, filename, whitelist, &|_| 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::export_bytes;

    #[test]
    fn every_text_format_blocks_the_uncensored_and_passes_the_clean() {
        for fmt in ["txt", "md", "json", "docx"] {
            let leaked = export_bytes(
                fmt,
                "Paciente: Ignatius Okonkwo-Prieto\nRUT 13.775.513-0",
                &json!({"name": "documento"}),
            );
            let clean = export_bytes(
                fmt,
                "Paciente: [PACIENTE_1]\nDiagnóstico: neumonía.",
                &json!({"name": "documento"}),
            );
            assert_eq!(
                inspect(fmt, &leaked, None, None, &[]).verdict(),
                "block",
                "{fmt}"
            );
            assert_ne!(
                inspect(fmt, &clean, None, Some("documento_anonimizado.txt"), &[]).verdict(),
                "block",
                "{fmt}"
            );
        }
    }

    #[test]
    fn docx_hidden_and_unknown_parts() {
        let w = |t: &str| format!("<w:p><w:r><w:t>{t}</w:t></w:r></w:p>");
        let header =
            crate::export::zip_stored(&[("word/header1.xml", w("RUT 13.775.513-0").as_bytes())]);
        assert_eq!(inspect("docx", &header, None, None, &[]).verdict(), "block");
        let media = crate::export::zip_stored(&[("word/media/image1.png", b"x")]);
        let i = inspect("docx", &media, None, None, &[]);
        assert!(i.verdict() == "block" && i.blocking_unverified());
    }

    #[test]
    fn unreadable_blocks() {
        for fmt in ["txt", "json", "docx"] {
            assert_eq!(
                inspect(fmt, b"\xff\xfe\x00garbage", None, None, &[]).verdict(),
                "block",
                "{fmt}"
            );
        }
    }

    #[test]
    fn entities() {
        assert_eq!(
            unescape("a &amp; b &lt;c&gt; &#233; &#xE9; & x"),
            "a & b <c> é é & x"
        );
    }
}
