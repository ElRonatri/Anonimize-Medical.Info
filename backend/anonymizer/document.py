"""Modelo intermedio de documento: páginas compuestas por bloques de líneas y tablas."""

from __future__ import annotations

import unicodedata
from dataclasses import dataclass, field

# Caracteres que no se ven pero cortan una palabra o un número para las reglas: guion suave,
# espacios y uniones de ancho cero, marcas de dirección (bidi), selectores de variante y BOM.
# Igual en `rust/core/src/normalize.rs` (`INVISIBLE`).
INVISIBLE = frozenset(
    "\u00ad\u034f\u061c\u115f\u1160\u17b4\u17b5\u3164\ufeff\uffa0"
    + "".join(map(chr, range(0x180B, 0x1810)))
    + "".join(map(chr, range(0x200B, 0x2010)))
    + "".join(map(chr, range(0x202A, 0x202F)))
    + "".join(map(chr, range(0x2060, 0x2065)))
    + "".join(map(chr, range(0x2066, 0x2070)))
    + "".join(map(chr, range(0xFE00, 0xFE10)))
)
# Ancho completo -> ASCII; separadores de línea y párrafo Unicode -> espacio (un bloque es una línea).
FOLD = {chr(c): chr(c - 0xFEE0) for c in range(0xFF01, 0xFF5F)} | {"\u3000": " ", "\u2028": " ", "\u2029": " "}


def clean_with_map(text: str) -> tuple[str, list[int]]:
    """Texto como lo ve quien lee y, para cada carácter, su posición en `text`.

    Quita los invisibles, pliega el ancho completo y compone cada letra con sus tildes (NFC).
    """
    out: list[str] = []
    index: list[int] = []
    i, n = 0, len(text)
    while i < n:
        ch = text[i]
        if ch in INVISIBLE:
            i += 1
            continue
        group = FOLD.get(ch, ch)
        j = i + 1
        while j < n and (text[j] in INVISIBLE or unicodedata.combining(text[j])):
            if text[j] not in INVISIBLE:
                group += text[j]
            j += 1
        for piece in unicodedata.normalize("NFC", group) if len(group) > 1 else group:
            out.append(piece)
            index.append(i)
        i = j
    return "".join(out), index


def _is_clean(text: str) -> bool:
    return (text.isascii() or (not any(c in INVISIBLE or c in FOLD for c in text)
                               and unicodedata.is_normalized("NFC", text)))


def clean_text(text: str) -> str:
    """`clean_with_map` sin el mapa (devuelve el mismo objeto si no hay nada que cambiar)."""
    return text if _is_clean(text) else clean_with_map(text)[0]


@dataclass
class Block:
    kind: str  # "line" | "table"
    text: str = ""
    rows: list[list[str]] = field(default_factory=list)

    def __post_init__(self) -> None:
        # Todo texto que entra al motor pasa por aquí (TXT, PDF, OCR, tablas).
        self.text = clean_text(self.text)
        self.rows = [[clean_text(cell) for cell in row] for row in self.rows]

    def pieces(self) -> list[str]:
        if self.kind == "table":
            return [cell for row in self.rows for cell in row]
        return [self.text]

    def flat_text(self) -> str:
        if self.kind == "table":
            return "\n".join(" | ".join(row) for row in self.rows)
        return self.text


@dataclass
class Page:
    number: int
    blocks: list[Block] = field(default_factory=list)
    ocr: bool = False
    # La lectura intentó OCR en esta página y falló o no reconoció nada: lo que muestre la imagen
    # no se pudo verificar (el PDF censurado la tapa).
    ocr_failed: bool = False

    @property
    def empty(self) -> bool:
        return not any(b.flat_text().strip() for b in self.blocks)


@dataclass
class Document:
    name: str
    pages: list[Page] = field(default_factory=list)
    warnings: list[str] = field(default_factory=list)
    ocr_engine: str | None = None

    def full_text(self) -> str:
        return "\n".join(b.flat_text() for p in self.pages for b in p.blocks)
