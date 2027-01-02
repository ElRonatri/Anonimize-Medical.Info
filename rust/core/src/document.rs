//! Modelo intermedio de documento (port de `document.py`).

use crate::normalize::clean_text;
use serde::{Deserialize, Deserializer, Serialize};

/// Todo texto que entra al motor se limpia al crear el bloque (como `Block.__post_init__`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub kind: String, // "line" | "table"
    #[serde(default, deserialize_with = "clean_de")]
    pub text: String,
    #[serde(default, deserialize_with = "clean_rows_de")]
    pub rows: Vec<Vec<String>>,
}

fn clean(text: String) -> String {
    match clean_text(&text) {
        std::borrow::Cow::Borrowed(_) => text,
        std::borrow::Cow::Owned(c) => c,
    }
}

fn clean_de<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    String::deserialize(d).map(clean)
}

fn clean_rows_de<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Vec<String>>, D::Error> {
    Vec::<Vec<String>>::deserialize(d).map(clean_rows)
}

fn clean_rows(rows: Vec<Vec<String>>) -> Vec<Vec<String>> {
    rows.into_iter().map(|r| r.into_iter().map(clean).collect()).collect()
}

impl Block {
    pub fn line(text: impl Into<String>) -> Self {
        Block { kind: "line".into(), text: clean(text.into()), rows: vec![] }
    }

    pub fn table(rows: Vec<Vec<String>>) -> Self {
        Block { kind: "table".into(), text: String::new(), rows: clean_rows(rows) }
    }

    pub fn is_table(&self) -> bool {
        self.kind == "table"
    }

    pub fn pieces(&self) -> Vec<&str> {
        if self.is_table() {
            self.rows.iter().flatten().map(String::as_str).collect()
        } else {
            vec![self.text.as_str()]
        }
    }

    pub fn flat_text(&self) -> String {
        if self.is_table() {
            self.rows.iter().map(|r| r.join(" | ")).collect::<Vec<_>>().join("\n")
        } else {
            self.text.clone()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub number: u32,
    #[serde(default)]
    pub blocks: Vec<Block>,
    #[serde(default)]
    pub ocr: bool,
    /// La lectura intentó OCR en esta página y falló o no reconoció nada: lo que muestre la
    /// imagen no se pudo verificar (el PDF censurado la tapa).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ocr_failed: bool,
}

impl Page {
    pub fn empty(&self) -> bool {
        !self.blocks.iter().any(|b| !b.flat_text().trim().is_empty())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Document {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub pages: Vec<Page>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub ocr_engine: Option<String>,
}

impl Document {
    pub fn full_text(&self) -> String {
        self.pages
            .iter()
            .flat_map(|p| p.blocks.iter().map(Block::flat_text))
            .collect::<Vec<_>>()
            .join("\n")
    }
}
