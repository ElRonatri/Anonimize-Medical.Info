"""PDF reconstruido (modo de privacidad estricta, predeterminado).

En lugar de copiar las páginas originales (píxeles, imágenes, objetos), crea un PDF nuevo y limpio
con el texto ya anonimizado de cada página: el contenido original no verificado nunca llega a la
salida, así que no se puede recuperar con contraste, brillo, extracción de imágenes ni OCR.

- Una página de salida (o más, si no cabe) por cada página del original, en el mismo orden.
- Títulos en negrita, tablas con columnas alineadas, párrafos y listas como líneas de texto.
- Fuente Courier estándar (no se incrusta ningún archivo): ancho fijo, mismo diseño en Python y
  Rust, sin tablas de medidas.
- Sin imágenes, anotaciones, formularios, adjuntos, capas, metadatos ni revisiones del original.
- Una página sin texto verificable (escaneo sin OCR, OCR fallido o vacío) sale con un aviso.

Antes de devolver el PDF, un control independiente busca en el texto escrito cada valor ocultado
(fuera de la lista de excepciones): si queda alguno, se lanza `PrivacyCheckError` y no hay salida.
El informe sólo tiene conteos, números de página y marcadores, nunca valores.
"""

from __future__ import annotations

import unicodedata
from typing import Any

from .detector import Redactor, norm
from .document import Document, Page
from .lang import NO_TEXT_PAGE, PAGE_LABEL
from .render import _is_heading

PAGE_W, PAGE_H = 595, 842
MARGIN = 50
FONT_SIZE = 10
LEADING = 12.5
CHAR_W = 0.6 * FONT_SIZE  # Courier: 600/1000 del cuerpo
COLUMNS = int((PAGE_W - 2 * MARGIN) / CHAR_W)  # 82
ROWS = int((PAGE_H - 2 * MARGIN) / LEADING)  # 59
CELL_MAX = 40  # ancho máximo de una columna de tabla (caracteres)

HEADER = {"es": "Documento anonimizado", "en": "Anonymized document"}
SOURCE_LABEL = {"es": "Documento", "en": "Document"}
NOTE = {
    "es": "Reconstruido a partir del texto anonimizado: no incluye imágenes, firmas ni sellos.",
    "en": "Rebuilt from the anonymized text: images, signatures and stamps are not included.",
}
UNVERIFIED = {
    "es": "[El OCR no pudo leer la imagen de esta página: su contenido se omitió]",
    "en": "[OCR could not read the image on this page: its content was left out]",
}

Line = tuple[str, bool]  # (texto, negrita)


class PrivacyCheckError(Exception):
    """El control final encontró un valor ocultado en la salida. El mensaje nunca lo incluye."""


def _wrap(text: str, width: int = COLUMNS) -> list[str]:
    """Corta en palabras; una palabra más larga que la línea se parte."""
    out: list[str] = []
    current = ""
    for word in text.split(" "):
        while len(word) > width:
            if current:
                out.append(current)
                current = ""
            out.append(word[:width])
            word = word[width:]
        if not current:
            current = word
        elif len(current) + 1 + len(word) <= width:
            current += " " + word
        else:
            out.append(current)
            current = word
    if current or not out:
        out.append(current)
    return out


def _table_lines(rows: list[list[str]]) -> list[Line]:
    if not rows:
        return []
    n = max(len(r) for r in rows)
    rows = [r + [""] * (n - len(r)) for r in rows]
    widths = [min(CELL_MAX, max(len(r[i]) for r in rows)) for i in range(n)]
    if sum(widths) + 3 * (n - 1) > COLUMNS:
        return [(piece, False) for r in rows for piece in _wrap(" | ".join(c for c in r))]
    lines: list[Line] = []
    for r in rows:
        cells = [_wrap(c, widths[i]) if c else [""] for i, c in enumerate(r)]
        for k in range(max(len(c) for c in cells)):
            parts = [(cells[i][k] if k < len(cells[i]) else "").ljust(widths[i]) for i in range(n)]
            lines.append((" | ".join(parts).rstrip(), False))
    return lines


def page_lines(page: Page, redact: Any, lang: str) -> list[Line]:
    """Líneas (ya anonimizadas) de una página, con su estilo."""
    lines: list[Line] = []
    for block in page.blocks:
        if block.kind == "table":
            lines.extend(_table_lines([[redact(c).strip() for c in row] for row in block.rows]))
            lines.append(("", False))
            continue
        raw = " ".join(block.text.split())
        if not raw:
            if lines and lines[-1][0]:
                lines.append(("", False))
            continue
        text = redact(raw)
        bold = _is_heading(text.rstrip(":"))
        lines.extend((piece, bold) for piece in _wrap(text))
    while lines and not lines[-1][0]:
        lines.pop()
    if page.empty:
        lines.append((NO_TEXT_PAGE.get(lang, NO_TEXT_PAGE["es"]), False))
    elif page.ocr_failed and not page.ocr:
        lines.append(("", False))
        lines.append((UNVERIFIED.get(lang, UNVERIFIED["es"]), False))
    return lines


_DASHES = frozenset("−‐‑‒⁻₋")


def _fits(s: str) -> bool:
    try:
        s.encode("cp1252")
    except UnicodeEncodeError:
        return False
    return all(c >= " " for c in s)


def _encode(text: str) -> str:
    """Texto que de verdad se escribe: WinAnsi (cp1252). Un carácter fuera de WinAnsi se escribe en su forma
    compatible si cabe («SpO₂» → «SpO2», «Na⁺» → «Na+», «−» → «-»); si no, '?'. Sin caracteres de control.
    Lo que se verifica es este texto (revisión de Codex aa02ac8)."""
    out = []
    for c in (c if c >= " " else " " for c in text):
        if _fits(c):
            out.append(c)
        elif c in _DASHES:
            out.append("-")
        else:
            compat = unicodedata.normalize("NFKC", c)
            out.append(compat if compat and _fits(compat) else "?")
    return "".join(out)


def _escape(text: str) -> bytes:
    data = text.encode("cp1252", "replace")
    return data.replace(b"\\", b"\\\\").replace(b"(", b"\\(").replace(b")", b"\\)")


def _layout(sources: list[Document], redact: Any, lang: str) -> tuple[list[list[Line]], dict[str, Any]]:
    """Reparte las líneas en páginas de salida. Devuelve las páginas y los datos del informe."""
    out: list[list[Line]] = []
    info: dict[str, Any] = {"pages": 0, "pages_without_text": [], "pages_unverified": [], "ocr_pages": []}
    page_label = PAGE_LABEL.get(lang, PAGE_LABEL["es"])
    number = 0
    for k, doc in enumerate(sources, start=1):
        for page in doc.pages:
            number += 1
            info["pages"] += 1
            if page.empty:
                info["pages_without_text"].append(number)
            elif page.ocr_failed and not page.ocr:
                info["pages_unverified"].append(number)
            if page.ocr:
                info["ocr_pages"].append(number)
            where = f"{SOURCE_LABEL.get(lang, 'Documento')} {k} · " if len(sources) > 1 else ""
            title = f"{HEADER.get(lang, HEADER['es'])} · {where}{page_label} {page.number}"
            body = page_lines(page, redact, lang)
            first = True
            while first or body:
                head: list[Line] = [(title, True)]
                if not out:
                    head.append((NOTE.get(lang, NOTE["es"]), False))
                head.append(("", False))
                room = ROWS - len(head)
                out.append(head + body[:room])
                body = body[room:]
                first = False
    return out, info


def _pdf(pages: list[list[Line]]) -> bytes:
    """PDF mínimo: catálogo, páginas, contenido y dos fuentes estándar. Sin /Info ni metadatos."""
    objects: list[bytes] = [b"<< /Type /Catalog /Pages 2 0 R >>", b""]
    fonts = (b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier /Encoding /WinAnsiEncoding >>",
             b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier-Bold /Encoding /WinAnsiEncoding >>")
    objects.extend(fonts)  # 3 y 4
    kids = []
    for lines in pages:
        stream = bytearray(b"BT\n")
        y: float = PAGE_H - MARGIN - FONT_SIZE
        for text, bold in lines:
            if text:
                stream += b"/F%d %d Tf 1 0 0 1 %d %s Tm (" % (2 if bold else 1, FONT_SIZE, MARGIN, _num(y))
                stream += _escape(text) + b") Tj\n"
            y -= LEADING
        stream += b"ET\n"
        content = len(objects) + 1
        objects.append(b"<< /Length %d >>\nstream\n" % len(stream) + bytes(stream) + b"endstream")
        kids.append(len(objects) + 1)
        objects.append(b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 %d %d] /Resources << /Font << /F1 3 0 R "
                       b"/F2 4 0 R >> >> /Contents %d 0 R >>" % (PAGE_W, PAGE_H, content))
    objects[1] = b"<< /Type /Pages /Kids [%s] /Count %d >>" % (b" ".join(b"%d 0 R" % k for k in kids), len(kids))
    out = bytearray(b"%PDF-1.4\n")
    offsets = []
    for i, body in enumerate(objects, start=1):
        offsets.append(len(out))
        out += b"%d 0 obj\n" % i + body + b"\nendobj\n"
    xref = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1)
    out += b"".join(b"%010d 00000 n \n" % o for o in offsets)
    out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objects) + 1, xref)
    return bytes(out)


def _num(v: float) -> bytes:
    return (b"%.2f" % v).rstrip(b"0").rstrip(b".")


def check_text(text: str, redactor: Redactor, originals: dict[str, str]) -> list[str]:
    """Control final: marcadores de los valores ocultados que siguen en `text` (fuera de la lista de
    excepciones). Vacío = sin hallazgos. Nunca devuelve los valores."""
    from .redact_pdf import _literal_hits

    keys = {norm(v): label for v, label in originals.items()}
    return sorted({keys.get(norm(m.group(0)), "?") for m in _literal_hits(text, redactor, originals)})


def rebuild_pdf(sources: list[Document], result: dict[str, Any], redactor: Redactor,
                ) -> tuple[bytes, dict[str, Any]]:
    """PDF reconstruido de `sources` con las decisiones de `result`/`redactor`.

    Lanza `PrivacyCheckError` si el control final encuentra un valor ocultado en la salida.
    """
    lang = redactor.lang
    originals = {v: e["placeholder"] for e in result["entities"] for v in e["values"]}
    pages, info = _layout(sources, redactor.redact, lang)
    pages = [[(_encode(t), b) for t, b in lines] for lines in pages]
    written = "\n".join(t for lines in pages for t, _ in lines)
    leaks = check_text(written, redactor, originals)
    if leaks:
        raise PrivacyCheckError(f"privacy_check_failed:{len(leaks)}")
    placeholders = {e["placeholder"] for e in result["entities"]}
    report: dict[str, Any] = {
        "mode": "rebuilt",
        "pages": info["pages"],
        "pages_out": len(pages),
        "pages_verified": info["pages"] - len(info["pages_without_text"]) - len(info["pages_unverified"]),
        "pages_without_text": info["pages_without_text"],
        "pages_unverified": info["pages_unverified"],
        "ocr_pages": len(info["ocr_pages"]),
        "redactions": sum(written.count(p) for p in placeholders),
        "images_included": 0,
        "privacy_check": "passed",
    }
    report["manual_review"] = bool(info["pages_without_text"] or info["pages_unverified"] or info["ocr_pages"])
    return _pdf(pages), report
