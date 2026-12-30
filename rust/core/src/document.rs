//! Modelo intermedio de documento (port de `document.py`).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub kind: String, // "line" | "table"
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub rows: Vec<Vec<String>>,
}

impl Block {
    pub fn line(text: impl Into<String>) -> Self {
        Block { kind: "line".into(), text: text.into(), rows: vec![] }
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
