"""Semáforo de revisión por documento y por página (lo que muestra la interfaz antes de exportar).

- **red**: la segunda capa encontró un dato personal casi seguro. No se exporta ni se copia.
- **yellow**: alertas ambiguas pendientes. No se exporta ni se copia hasta resolver cada una
  (ocultar el dato o conservar ese valor concreto).
- **gray**: incompleto: hay páginas que no se pudieron leer ni verificar (OCR fallido, página
  dañada, escaneo sin OCR). Bloqueado salvo que el usuario acepte esas páginas en ese documento.
- **green**: sin alertas y todas las páginas verificadas. No es una garantía: las reglas pueden
  no reconocer un dato.

La revisión usa el mismo verificador independiente que la exportación (`guard.scan`). Nunca
devuelve valores: sólo categoría, regla, severidad, página y posición (en caracteres) del texto
revisado, para que la interfaz resalte el fragmento localmente.
"""

from __future__ import annotations

import re
from collections.abc import Iterable
from typing import Any

from . import guard
from .document import Document

RED, YELLOW, GRAY, GREEN = "red", "yellow", "gray", "green"
_NO_TEXT = ("no_text", "no_text_after_ocr", "some_pages_without_text")

_PAGE_RE = re.compile(r"^(?:-{3}\s*)?[*=\s]*(?:P[áa]gina|Page)\s+(\d+)\b", re.IGNORECASE | re.MULTILINE)
_DOC_RE = re.compile(r"^[#=\s]*(?:Documento|Document)\s+(\d+)\s+(?:de|of)\s+\d+", re.IGNORECASE | re.MULTILINE)


def page_label(doc_index: int | None, page: int) -> str:
    """«3» en un documento; «2:3» (documento 2, página 3) en la vista «todo junto»."""
    return f"{doc_index}:{page}" if doc_index is not None else str(page)


def incomplete_pages(docs: list[Document]) -> list[str]:
    """Páginas sin verificar: OCR fallido o sin texto reconocido, página dañada, o escaneo sin texto."""
    combined = len(docs) > 1
    out: list[str] = []
    for n, doc in enumerate(docs, start=1):
        errors = set()
        for w in doc.warnings:
            parts = w.split(":")
            if parts[0] in ("page_error", "ocr_error") and len(parts) > 1 and parts[1].isdigit():
                errors.add(int(parts[1]))
        no_text = any(w in _NO_TEXT for w in doc.warnings)
        for page in doc.pages:
            if (page.ocr_failed and not page.ocr) or page.number in errors or (no_text and page.empty):
                out.append(page_label(n if combined else None, page.number))
    return out


def page_labels(docs: list[Document]) -> list[str]:
    combined = len(docs) > 1
    return [page_label(n if combined else None, p.number)
            for n, doc in enumerate(docs, start=1) for p in doc.pages]


def _locate(text: str, combined: bool) -> list[tuple[int, str]]:
    """Inicio (en caracteres) de cada página marcada en el texto y su etiqueta, en orden."""
    marks: list[tuple[int, str]] = []
    docs = [(m.start(), int(m.group(1))) for m in _DOC_RE.finditer(text)] if combined else []
    for m in _PAGE_RE.finditer(text):
        doc = None
        if combined:
            doc = next((d for start, d in reversed(docs) if start <= m.start()), None)
            if doc is None:
                continue
        marks.append((m.start(), page_label(doc, int(m.group(1)))))
    if combined:  # un documento de una sola página no tiene marcador: su encabezado lo es
        for start, d in docs:
            if not any(lbl.startswith(f"{d}:") for _, lbl in marks):
                marks.append((start, page_label(d, 1)))
        marks.sort()
    return marks


def _page_at(marks: list[tuple[int, str]], pos: int, single: str | None) -> str | None:
    label = single
    for start, lbl in marks:
        if start > pos:
            break
        label = lbl
    return label


def review(text: str, *, source: str | None, docs: list[Document], whitelist: Iterable[str] | None = None,
           accepted_incomplete: Iterable[str] | None = None) -> dict[str, Any]:
    """Estado del semáforo para el texto que se exportaría (o copiaría)."""
    combined = len(docs) > 1
    labels = page_labels(docs) or ["1"]
    findings = guard.scan(text or "", source, whitelist=list(whitelist or []))
    marks = _locate(text or "", combined)
    single = labels[0] if len(labels) == 1 else None
    alerts = []
    for f in findings:
        alerts.append({**f.public(), "page": _page_at(marks, f.start, single)})
    accepted = {str(p) for p in accepted_incomplete or []}
    incomplete = incomplete_pages(docs)
    pending = [p for p in incomplete if p not in accepted]

    pages: dict[str, str] = {}
    for lbl in labels:
        level = GREEN
        if lbl in pending:
            level = GRAY
        if any(a["page"] == lbl and a["severity"] == guard.REVIEW for a in alerts):
            level = YELLOW
        if any(a["page"] == lbl and a["severity"] == guard.CRITICAL for a in alerts):
            level = RED
        pages[lbl] = level

    if any(a["severity"] == guard.CRITICAL for a in alerts):
        status = RED
    elif alerts:
        status = YELLOW
    elif pending:
        status = GRAY
    else:
        status = GREEN
    counts = {level: sum(1 for v in pages.values() if v == level) for level in (GREEN, YELLOW, RED, GRAY)}
    return {"status": status, "alerts": alerts, "pages": pages, "page_counts": counts,
            "total_pages": len(labels), "incomplete_pages": incomplete, "pending_incomplete": pending,
            "unplaced_alerts": sum(1 for a in alerts if a["page"] is None)}


def incomplete_error(docs: list[Document], accepted: Iterable[str] | None) -> list[str]:
    """Páginas sin verificar que el usuario no aceptó en ese documento (vacío: se puede entregar)."""
    accepted_set = {str(p) for p in accepted or []}
    return [p for p in incomplete_pages(docs) if p not in accepted_set]
