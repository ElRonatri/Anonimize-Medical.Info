"""PDF censurado: el mismo documento, página por página, con los datos tapados.

Cada página se reproduce con su mismo tamaño y aspecto, y los datos detectados se cubren con
un recuadro negro (opcionalmente con su marcador, p. ej. ``[PACIENTE_1]``).

Diseño (privacidad primero):

* **Censura irreversible.** La página se renderiza a imagen (pypdfium2) y el recuadro se pinta
  sobre los píxeles; el PDF resultante sólo contiene esas imágenes. No queda capa de texto,
  metadatos, anotaciones, formularios, adjuntos ni JavaScript del original que pudieran
  conservar el dato bajo el recuadro (el error clásico de "tapar" con un rectángulo encima).
* **Mismas decisiones que el texto exportado.** Se usa el mismo `Redactor` (mismas reglas,
  excepciones y numeración de marcadores) sobre el texto de cada página, reconstruido con la
  posición de cada carácter (pdfplumber) o de cada palabra (OCR en páginas escaneadas).
* **Red de seguridad.** Todo valor que se ocultó en el texto se busca además en cada página (sin
  tildes ni mayúsculas, con espacios flexibles); si alguno no se logra ubicar, el informe lo
  dice (por marcador, nunca con el valor) para que el usuario revise.
* **Sin archivos temporales:** todo ocurre en memoria; sólo se escribe el PDF que el usuario guarda.

Limitaciones: texto dentro de imágenes de páginas con texto seleccionable (logos, firmas
escaneadas) no se detecta salvo con OCR "Todas las páginas"; anotaciones y campos de formulario
se omiten porque no se pueden revisar.
"""

from __future__ import annotations

import io
import logging
import math
import re
from collections import Counter
from collections.abc import Callable
from dataclasses import dataclass, field
from typing import TYPE_CHECKING, Any

from . import ocr
from .detector import Redactor, compile_terms, norm
from .document import Document, clean_text, clean_with_map
from .extract import LINE_TOLERANCE, WIDE_GAP_FACTOR, unrotated_copy
from .pipeline import anonymize_combined, anonymize_with_redactor
from .privacy import log_exception

if TYPE_CHECKING:
    from pdfplumber.page import Page as PdfPage

# Una página en blanco renderiza 255 en todos sus píxeles: cualquier otro valor cuenta como
# contenido (también un escaneo de muy bajo contraste).
INK_LEVEL = 255

log = logging.getLogger(__name__)

ALLOWED_DPI = (150, 200, 300)
DEFAULT_DPI = 200
JPEG_QUALITY = 88
PAD = 1.2  # puntos de margen alrededor de cada dato
# En páginas con OCR, cada imagen se revisa en celdas de este lado (puntos): una celda con tinta
# donde no cae ninguna palabra leída no se verificó y se tapa. Tinta = algún canal más oscuro que
# el fondo (el tono más común en las imágenes) por más de max(INK_MARGIN, 3 × su ruido); nunca se
# exige menos que bajo CELL_INK.
CELL_PT = 6.0
CELL_INK = 224
INK_MARGIN = 2
WORD_PAD = 2.0  # margen (puntos) de cada palabra leída al decidir qué celdas cubre
# Dos palabras leídas seguidas se protegen juntas (con el espacio entre ellas) sólo si el hueco no
# supera esta fracción de su altura: un espacio normal. Un hueco mayor puede esconder un dato sin leer.
WORD_GAP = 1.0

Progress = Callable[[int, int], None]


@dataclass
class Box:
    x0: float
    top: float
    x1: float
    bottom: float


@dataclass
class PageMap:
    """Texto de una página y la caja (en puntos, marco de pdfplumber) de cada carácter."""

    text: str = ""
    boxes: list[Box | None] = field(default_factory=list)

    def add(self, text: str, box: Box | None) -> None:
        self.text += text
        self.boxes.extend([box] * len(text))


@dataclass
class Redaction:
    rects: list[Box]
    label: str


# --------------------------------------------------------------------------- texto con posiciones

def _clean_word(word: tuple[str, list[Box], float]) -> tuple[str, list[Box], float]:
    """La palabra como la lee el documento (`Block` limpia igual), con la caja de cada carácter."""
    text, boxes, top = word
    cleaned = clean_text(text)
    if cleaned is text:
        return word
    cleaned, index = clean_with_map(text)
    return cleaned, [boxes[min(i, len(boxes) - 1)] for i in index], top


def _line_join(page_map: PageMap, words: list[tuple[str, list[Box], float]]) -> None:
    """Une las palabras de una línea con la misma regla de huecos que la extracción de texto."""
    words = [w for w in map(_clean_word, words) if w[0]]
    for i, (text, boxes, _) in enumerate(words):
        if i:
            prev_text, prev_boxes, _ = words[i - 1]
            char_w = max((prev_boxes[-1].x1 - prev_boxes[0].x0) / max(len(prev_text), 1), 2.0)
            gap = boxes[0].x0 - prev_boxes[-1].x1
            page_map.add("   " if gap > WIDE_GAP_FACTOR * char_w else " ", None)
        for ch, box in zip(text, boxes, strict=False):
            page_map.add(ch, box)
    page_map.add("\n", None)


def map_text_page(pdf_page: PdfPage) -> PageMap:
    """Texto de una página con capa de texto, carácter por carácter."""
    words = pdf_page.extract_words(keep_blank_chars=False, use_text_flow=False, x_tolerance=1.5,
                                   return_chars=True)
    items: list[tuple[str, list[Box], float]] = []
    for w in words:
        text, boxes = "", []
        for c in w.get("chars", []):
            box = Box(float(c["x0"]), float(c["top"]), float(c["x1"]), float(c["bottom"]))
            text += c["text"]
            boxes.extend([box] * len(c["text"]))
        if text:
            items.append((text, boxes, float(w["top"])))
    items.sort(key=lambda it: (round(it[2]), it[1][0].x0))
    lines: list[list[tuple[str, list[Box], float]]] = []
    for item in items:
        if lines and abs(lines[-1][0][2] - item[2]) <= LINE_TOLERANCE:
            lines[-1].append(item)
        else:
            lines.append([item])
    page_map = PageMap()
    for line in lines:
        _line_join(page_map, sorted(line, key=lambda it: it[1][0].x0))
    return page_map


def map_ocr_words(lines: list[list[ocr.OcrWord]]) -> PageMap:
    """Texto de una página escaneada: cada palabra reparte su caja entre sus caracteres."""
    page_map = PageMap()
    for line in lines:
        items: list[tuple[str, list[Box], float]] = []
        for text, x0, top, x1, bottom in line:
            step = (x1 - x0) / max(len(text), 1)
            boxes = [Box(x0 + i * step, top, x0 + (i + 1) * step, bottom) for i in range(len(text))]
            items.append((text, boxes, top))
        if items:
            _line_join(page_map, items)
    return page_map


# --------------------------------------------------------------------------- qué tapar

def _rects(boxes: list[Box]) -> list[Box]:
    """Une las cajas de un tramo en un rectángulo por línea."""
    rects: list[Box] = []
    for b in boxes:
        last = rects[-1] if rects else None
        if last and abs(((last.top + last.bottom) / 2) - ((b.top + b.bottom) / 2)) < (b.bottom - b.top) * 0.6:
            last.x0, last.x1 = min(last.x0, b.x0), max(last.x1, b.x1)
            last.top, last.bottom = min(last.top, b.top), max(last.bottom, b.bottom)
        else:
            rects.append(Box(b.x0, b.top, b.x1, b.bottom))
    return [Box(r.x0 - PAD, r.top - PAD, r.x1 + PAD, r.bottom + PAD) for r in rects]


def _literal_hits(text: str, redactor: Redactor, originals: dict[str, str]) -> list[re.Match[str]]:
    """Apariciones literales de los valores ocultados, fuera de la lista de excepciones."""
    pattern = compile_terms(list(originals))
    if pattern is None:
        return []
    allowed: list[tuple[int, int]] = []
    if redactor.knowledge.whitelist_re is not None:
        allowed = [(m.start(), m.end()) for m in redactor.knowledge.whitelist_re.finditer(text)]
    return [m for m in pattern.finditer(text) if not any(a <= m.start() and m.end() <= b for a, b in allowed)]


def missing_on_page(page_text: str, page_map: PageMap, redactor: Redactor, originals: dict[str, str]) -> set[str]:
    """Valores ocultados que la lectura del documento vio en esta página más veces de las que se
    ubicaron ahora con cajas (cada aparición cuenta: dos veces el mismo nombre son dos)."""
    seen = Counter(norm(m.group(0)) for m in _literal_hits(page_text, redactor, originals))
    # Cada aparición necesita su propia zona en la página: detecciones que se solapan (p. ej. una
    # línea repetida por el OCR, aunque corrida un poco) cubren una sola aparición.
    regions: dict[str, list[Box]] = {}
    for m in _literal_hits(page_map.text, redactor, originals):
        boxes = [b for b in page_map.boxes[m.start():m.end()] if b is not None]
        if boxes:
            regions.setdefault(norm(m.group(0)), []).append(Box(
                min(b.x0 for b in boxes), min(b.top for b in boxes),
                max(b.x1 for b in boxes), max(b.bottom for b in boxes)))
    return {value for value, n in seen.items() if _separate_zones(regions.get(value, [])) < n}


def _separate_zones(boxes: list[Box]) -> int:
    """Cuántas zonas físicas distintas forman las cajas (las que se solapan son una sola)."""
    parent = list(range(len(boxes)))

    def root(i: int) -> int:
        while parent[i] != i:
            i = parent[i]
        return i

    for i, a in enumerate(boxes):
        for j in range(i):
            b = boxes[j]
            if a.x0 < b.x1 and b.x0 < a.x1 and a.top < b.bottom and b.top < a.bottom:
                parent[root(i)] = root(j)
    return len({root(i) for i in range(len(boxes))})


def find_redactions(page_map: PageMap, redactor: Redactor,
                    originals: dict[str, str]) -> tuple[list[Redaction], set[str]]:
    """Tramos a tapar en una página y qué valores (normalizados) quedaron cubiertos en ella.

    `originals`: valor tal como apareció -> marcador, de todo lo que se ocultó en el texto exportado.
    """
    text = page_map.text
    spans = list(redactor.locate(text))
    by_norm = {norm(v): label for v, label in originals.items()}

    # Red de seguridad: cada valor ya ocultado se busca también literalmente (sin tildes ni
    # mayúsculas, espacios flexibles), salvo dentro de un término de la lista de excepciones.
    covered: set[str] = set()
    for m in _literal_hits(text, redactor, originals):
        covered.add(norm(m.group(0)))
        if not any(s < m.end() and m.start() < e for s, e, _ in spans):
            spans.append((m.start(), m.end(), by_norm.get(norm(m.group(0)), "")))

    redactions: list[Redaction] = []
    for start, end, label in sorted(spans):
        boxes = [b for b in page_map.boxes[start:end] if b is not None]
        if boxes:
            covered.add(norm(text[start:end]))
            redactions.append(Redaction(_rects(boxes), label))
    return redactions, covered


# --------------------------------------------------------------------------- render y salida

def _image_covers(pdf_page: Any) -> list[Redaction]:
    """Una tapa por cada imagen de la página (marco de pdfplumber, como el texto)."""
    covers = []
    for im in pdf_page.images:
        box = Box(min(im["x0"], im["x1"]), min(im["top"], im["bottom"]),
                  max(im["x0"], im["x1"]), max(im["top"], im["bottom"]))
        if box.x1 > box.x0 and box.bottom > box.top:
            covers.append(Redaction([box], ""))
    return covers


def _overlaps(a: Box, b: Box) -> bool:
    return a.x0 < b.x1 and b.x0 < a.x1 and a.top < b.bottom and b.top < a.bottom


def _unread_images(pdf_page: Any, lines: list[list[ocr.OcrWord]]) -> list[Redaction]:
    """Imágenes de una página OCR sin ninguna palabra leída dentro, sin contar las que caen sobre
    texto nativo (un pie mal leído no prueba que se leyó la imagen). Mismo marco que el OCR."""
    native = [Box(c["x0"], c["top"], c["x1"], c["bottom"]) for c in pdf_page.chars if c["text"].strip()]
    words = [Box(x0, top, x1, bottom) for line in lines for _t, x0, top, x1, bottom in line]
    unread = []
    for cover in _image_covers(pdf_page):
        im = cover.rects[0]
        read = any(im.x0 <= (w.x0 + w.x1) / 2 <= im.x1 and im.top <= (w.top + w.bottom) / 2 <= im.bottom
                   and not any(_overlaps(w, n) for n in native) for w in words)
        if not read:
            unread.append(cover)
    return unread


def _read_spans(lines: list[list[ocr.OcrWord]]) -> list[Box]:
    """Cajas de las palabras leídas; dos palabras seguidas de una línea se unen (con el espacio entre
    ellas) sólo si el hueco no supera WORD_GAP veces su altura."""
    spans: list[Box] = []
    for line in lines:
        current: Box | None = None
        for _t, x0, top, x1, bottom in sorted(line, key=lambda w: w[1]):
            word = Box(x0, top, x1, bottom)
            height = max(current.bottom - current.top if current else 0.0, bottom - top)
            if current is not None and x0 - current.x1 <= WORD_GAP * height:
                current = Box(current.x0, min(current.top, top), max(current.x1, x1),
                              max(current.bottom, bottom))
            else:
                if current is not None:
                    spans.append(current)
                current = word
        if current is not None:
            spans.append(current)
    return spans


def _ink_threshold(histogram: list[int]) -> int:
    """Nivel bajo el cual un píxel es tinta, según el fondo (el tono más común) y su ruido (medido
    sólo sobre los tonos más claros que el fondo, que no pueden ser tinta)."""
    background = max(range(256), key=lambda v: histogram[v])
    above = [(v, histogram[v]) for v in range(background + 1, min(256, background + 21))]
    count = sum(c for _, c in above)
    noise = (sum(c * (v - background) ** 2 for v, c in above) / count) ** 0.5 if count else 0.0
    return max(CELL_INK, background - max(INK_MARGIN, math.ceil(3 * noise)))


def _unread_ink(image: Any, scale: float, offset: tuple[float, float], pdf_page: Any,
                lines: list[list[ocr.OcrWord]]) -> tuple[Any, int] | None:
    """Máscara (blanco = tapar) de lo que tiene tinta dentro de las imágenes de la página y no cae
    bajo ninguna palabra leída por el OCR: lo que muestra no se verificó. Se marca por celdas de
    CELL_PT, más una celda alrededor (bordes suaves de las letras); cada celda se tapa entera, fondo
    incluido (una superficie uniforme que no conserva la forma de los trazos), salvo las líneas
    leídas. Devuelve la máscara y cuántas celdas marca,
    o None si no hay nada que tapar. Marco del OCR."""
    from PIL import Image, ImageChops, ImageDraw, ImageFilter

    images = _image_covers(pdf_page)
    if not images:
        return None
    ox, oy = offset

    def px(b: Box, pad: float = 0.0) -> tuple[float, float, float, float]:
        return ((b.x0 - pad - ox) * scale, (b.top - pad - oy) * scale,
                (b.x1 + pad - ox) * scale, (b.bottom + pad - oy) * scale)

    n = max(1, round(CELL_PT * scale))
    r, g, b = image.convert("RGB").split()
    darkest = ImageChops.darker(r, ImageChops.darker(g, b))
    area = Image.new("L", image.size, 0)
    draw_area = ImageDraw.Draw(area)
    for cover in images:
        draw_area.rectangle(px(cover.rects[0]), fill=255)
    level = _ink_threshold(darkest.histogram(mask=area))
    ink = darkest.point(lambda v: 255 if v < level else 0)
    read = Image.new("L", image.size, 0)
    draw_read = ImageDraw.Draw(read)
    for span in _read_spans(lines):
        draw_read.rectangle(px(span, WORD_PAD), fill=255)
    on = lambda v: 255 if v else 0  # noqa: E731
    cells = ImageChops.subtract(ink, read).reduce(n).point(on).filter(ImageFilter.MaxFilter(3))
    cells = ImageChops.multiply(cells, area.reduce(n).point(on))
    box = cells.getbbox()
    if box is None:
        return None
    mask = Image.new("L", image.size, 0)
    draw_mask = ImageDraw.Draw(mask)
    data = cells.load()
    if data is None:
        return None
    count = 0
    for j in range(box[1], box[3]):
        for i in range(box[0], box[2]):
            if data[i, j]:
                count += 1
                draw_mask.rectangle((i * n, j * n, (i + 1) * n - 1, (j + 1) * n - 1), fill=255)
    return ImageChops.subtract(mask, read), count


def _has_ink(image: Any) -> bool:
    """¿La página renderizada muestra algo más que blanco puro? (cualquier canal bajo 255)."""
    darkest: int = min(low for low, _ in image.convert("RGB").getextrema())
    return darkest < INK_LEVEL


def _frame_offset(page: Any, rotation: int) -> tuple[float, float]:
    """Desplazamiento de la cropbox (lo que se renderiza) en el marco de coordenadas de pdfplumber.

    pdfplumber mide desde la mediabox, ya rotada según /Rotate; pypdfium2 renderiza la cropbox.
    """
    ml, mb, mr, mt = page.get_mediabox()
    cl, cb, cr, ct = page.get_cropbox()

    def to_frame(x: float, y: float) -> tuple[float, float]:
        if rotation == 90:
            return y - mb, x - ml
        if rotation == 180:
            return mr - x, y - mb
        if rotation == 270:
            return mt - y, mr - x
        return x - ml, mt - y

    corners = [to_frame(x, y) for x in (cl, cr) for y in (cb, ct)]
    return min(c[0] for c in corners), min(c[1] for c in corners)


def _draw(image: Any, redactions: list[Redaction], scale: float, offset: tuple[float, float],
          labels: bool) -> None:
    from PIL import ImageDraw, ImageFont

    draw = ImageDraw.Draw(image)
    ox, oy = offset
    for red in redactions:
        for i, r in enumerate(red.rects):
            box = ((r.x0 - ox) * scale, (r.top - oy) * scale, (r.x1 - ox) * scale, (r.bottom - oy) * scale)
            draw.rectangle(box, fill="black")
            if not (labels and red.label and i == 0):
                continue
            height = box[3] - box[1]
            size = int(height * 0.62)
            if size < 7:
                continue
            font = ImageFont.load_default(size=size)
            width = draw.textlength(red.label, font=font)
            while width > (box[2] - box[0]) - 2 and size > 7:
                size -= 1
                font = ImageFont.load_default(size=size)
                width = draw.textlength(red.label, font=font)
            if width <= (box[2] - box[0]) - 2:
                draw.text((box[0] + 1, box[1] + (height - size) / 2 - 1), red.label, fill="white", font=font)


def _jpeg(image: Any) -> bytes:
    """JPEG de la página; en gris si la página no tiene color (más liviano)."""
    rgb = image.convert("RGB")
    small = rgb.resize((max(1, rgb.width // 8), max(1, rgb.height // 8)))
    raw = small.tobytes()  # RGB intercalado; funciona con cualquier versión de Pillow
    colorful = any(max(raw[i:i + 3]) - min(raw[i:i + 3]) > 24 for i in range(0, len(raw), 3))
    out = io.BytesIO()
    (rgb if colorful else rgb.convert("L")).save(out, format="JPEG", quality=JPEG_QUALITY, optimize=True)
    return out.getvalue()


def _annotation_count(page: Any) -> int:
    import pypdfium2.raw as raw

    try:
        return int(raw.FPDFPage_GetAnnotCount(page.raw))
    except Exception:
        return 0


def redact_pdf(data: bytes, doc: Document, options: dict[str, Any] | None = None, *,
               dpi: int = DEFAULT_DPI, labels: bool = True,
               progress: Progress | None = None) -> tuple[bytes, dict[str, Any]]:
    """Recrea el PDF `data` con los datos tapados. `doc` es su extracción (con OCR si lo hubo).

    Devuelve (bytes del PDF censurado, informe). El informe nunca incluye valores detectados.
    """
    result, redactor = anonymize_with_redactor(doc, options)
    return _redact_sources([(data, doc)], result, redactor, dpi=dpi, labels=labels, progress=progress)


def redact_pdfs_combined(sources: list[tuple[bytes, Document]], docs: list[Document],
                         options: dict[str, Any] | None = None, *, dpi: int = DEFAULT_DPI,
                         labels: bool = True, progress: Progress | None = None,
                         ) -> tuple[bytes, dict[str, Any]]:
    """Un solo PDF censurado con las páginas de varios PDFs (vista "todo junto").

    `docs` son TODOS los documentos agrupados (también los que no son PDF): las decisiones salen
    de `anonymize_combined`, igual que el texto combinado, y se aplican a cada PDF de `sources`.
    """
    result, redactor = anonymize_combined(docs, options)
    return _redact_sources(sources, result, redactor, dpi=dpi, labels=labels, progress=progress)


def _redact_sources(sources: list[tuple[bytes, Document]], result: dict[str, Any], redactor: Redactor, *,
                    dpi: int, labels: bool, progress: Progress | None) -> tuple[bytes, dict[str, Any]]:
    import pypdfium2 as pdfium

    dpi = dpi if dpi in ALLOWED_DPI else DEFAULT_DPI
    # Todo lo que se ocultó en el texto exportado: valor tal como apareció -> marcador.
    originals = {v: e["placeholder"] for e in result["entities"] for v in e["values"]}
    report: dict[str, Any] = {"pages": 0, "redactions": 0, "ocr_pages": 0, "annotations_removed": 0,
                              "dpi": dpi, "unlocated": [], "page_errors": [],
                              "pages_hidden": 0}
    located: set[str] = set()
    output = pdfium.PdfDocument.new()
    try:
        total = sum(len(doc.pages) for _, doc in sources) or 1
        for data, doc in sources:
            offset = report["pages"]
            step = None if progress is None else (lambda i, _n, offset=offset: progress(offset + i, total))
            _append_redacted(output, data, doc, redactor, originals, report, located,
                             scale=dpi / 72.0, labels=labels, progress=step)
        buffer = io.BytesIO()
        output.save(buffer)
    finally:
        output.close()

    # Sólo cuentan los valores que aparecen en estos PDFs (en la vista "todo junto" puede haber
    # valores que sólo están en un .txt o texto pegado).
    present = norm("\n".join(doc.full_text() for _, doc in sources))
    report["unlocated"] = sorted({label for v, label in originals.items()
                                  if norm(v) not in located and norm(v) in present})
    return buffer.getvalue(), report


def _append_redacted(output: Any, data: bytes, doc: Document, redactor: Redactor, originals: dict[str, str],
                     report: dict[str, Any], located: set[str], *, scale: float, labels: bool,
                     progress: Progress | None) -> None:
    """Agrega a `output` las páginas de `data` censuradas y actualiza el informe."""
    import pdfplumber
    import pypdfium2 as pdfium

    first_page = report["pages"]
    source = pdfium.PdfDocument(data)
    try:
        # Páginas con /Rotate: la capa de texto se lee y se dibuja sobre una copia sin rotar
        # (orientación natural del texto) y la imagen se rota al final; el OCR usa la página rotada.
        flat_bytes = unrotated_copy(data)
        flat = pdfium.PdfDocument(flat_bytes) if flat_bytes is not None else source
        with pdfplumber.open(io.BytesIO(data)) as plumber, \
                pdfplumber.open(io.BytesIO(flat_bytes if flat_bytes is not None else data)) as plumber_flat:
            total = len(plumber.pages)
            for index in range(total):
                if progress:
                    progress(index + 1, total)
                page = source[index]
                rotation = page.get_rotation()
                width_pt, height_pt = page.get_size()  # tamaño exacto, ya con /Rotate aplicado
                extracted = doc.pages[index] if index < len(doc.pages) else None
                use_ocr = bool(extracted is not None and extracted.ocr and doc.ocr_engine)
                redactions: list[Redaction] = []
                hidden = unread = False
                ocr_lines: list[list[ocr.OcrWord]] = []
                try:
                    if use_ocr:
                        ocr_lines = ocr.ocr_word_lines(plumber.pages[index], doc.ocr_engine)
                        page_map = map_ocr_words(ocr_lines)
                        report["ocr_pages"] += 1
                    else:
                        page_map = map_text_page(plumber_flat.pages[index])
                    if extracted is not None and not extracted.empty and not page_map.text.strip():
                        # Se leyó texto en la página pero ahora no se ubica nada (p. ej. el OCR
                        # volvió vacío): no se puede saber dónde están los datos.
                        raise ValueError("página sin texto ubicable")
                    unread = not page_map.text.strip()
                    redactions, found = find_redactions(page_map, redactor, originals)
                    if use_ocr and extracted is not None and missing_on_page(
                            "\n".join(b.flat_text() for b in extracted.blocks), page_map, redactor, originals):
                        # El OCR de ahora perdió datos que el OCR de la lectura vio en esta página:
                        # no se sabe dónde están, así que no se puede mostrar la página.
                        raise ValueError("datos sin ubicar en la página")
                    located |= found
                except Exception as exc:
                    # Sin ubicar el texto no se sabe qué censurar: la página sale tapada entera
                    # (nunca con sus datos visibles) y el informe lo advierte.
                    log_exception(log, "Error ubicando datos en la página %s", exc, first_page + index + 1)
                    report["page_errors"].append(first_page + index + 1)
                    report["pages_hidden"] += 1
                    hidden = True

                if use_ocr or not rotation:
                    target, post_rotation = page, 0
                else:
                    target, post_rotation = flat[index], rotation
                bitmap = target.render(scale=scale, may_draw_forms=False, draw_annots=False)
                image = bitmap.to_pil()
                # La lectura no pudo verificar el escaneo de esta página (OCR fallido o vacío): aunque
                # quede texto nativo (p. ej. un pie de página), la imagen puede mostrar datos.
                unverified = extracted is not None and extracted.ocr_failed and not extracted.ocr
                if not hidden and (unread or unverified) and _has_ink(image):
                    # No se ubicó ningún texto, pero la página muestra algo (p. ej. un escaneo cuyo
                    # OCR no reconoció nada): no se puede verificar que no tenga datos.
                    log.warning("Página %s con contenido visible y sin texto verificable", first_page + index + 1)
                    report["page_errors"].append(first_page + index + 1)
                    report["pages_hidden"] += 1
                    redactions = []
                    hidden = True
                if not hidden:
                    # Las imágenes de una página leída sólo por su capa de texto no se verificaron
                    # (pueden ser un escaneo con datos): se tapan; el texto sigue visible y censurado.
                    # Con OCR, se tapa cada imagen sin ninguna palabra leída dentro (fuera del texto
                    # nativo, p. ej. un pie): el OCR no la leyó.
                    covers = (_unread_images(plumber.pages[index], ocr_lines) if use_ocr
                              else _image_covers(plumber_flat.pages[index]))
                    if use_ocr:
                        # Dentro de las imágenes leídas, lo que tiene tinta y no quedó bajo ninguna
                        # palabra del OCR (p. ej. líneas que el OCR no reconoció) también se tapa.
                        unread_ink = _unread_ink(image, scale, _frame_offset(target, target.get_rotation()),
                                                 plumber.pages[index], ocr_lines)
                        if unread_ink is not None:
                            mask, _count = unread_ink
                            image.paste((0, 0, 0) if image.mode == "RGB" else 0, (0, 0, *image.size), mask)
                    if covers:
                        _draw(image, covers, scale, _frame_offset(target, target.get_rotation()), False)
                        report["images_covered"] = report.get("images_covered", 0) + len(covers)
                if hidden:
                    image.paste((0, 0, 0) if image.mode == "RGB" else 0, (0, 0, *image.size))
                elif unread:
                    # Sin texto verificable nunca se copian los píxeles originales: página blanca
                    # limpia (sólo llega aquí si ya era blanca pura).
                    image.paste((255, 255, 255) if image.mode == "RGB" else 255, (0, 0, *image.size))
                else:
                    _draw(image, redactions, scale, _frame_offset(target, target.get_rotation()), labels)
                if post_rotation:  # /Rotate gira en sentido horario; PIL, antihorario
                    image = image.rotate(-post_rotation, expand=True)
                report["redactions"] += sum(len(r.rects) for r in redactions)
                report["annotations_removed"] += _annotation_count(page)

                new_page = output.new_page(width_pt, height_pt)
                pdf_image = pdfium.PdfImage.new(output)
                pdf_image.load_jpeg(io.BytesIO(_jpeg(image)), inline=False, autoclose=True)
                pdf_image.set_matrix(pdfium.PdfMatrix().scale(width_pt, height_pt))
                new_page.insert_obj(pdf_image)
                new_page.gen_content()
                report["pages"] += 1
                image.close()
                bitmap.close()
                if target is not page:
                    target.close()
                page.close()
                new_page.close()
        if flat is not source:
            flat.close()
    finally:
        source.close()


def synthetic_text_pdf(lines: list[str]) -> bytes:
    """PDF de una página con capa de texto, creado en memoria (autoprueba y sonda de privacidad)."""
    import ctypes
    import io

    import pypdfium2 as pdfium
    import pypdfium2.raw as raw

    doc = pdfium.PdfDocument.new()
    try:
        page = doc.new_page(595, 842)
        for i, line in enumerate(lines):
            obj = raw.FPDFPageObj_NewTextObj(doc.raw, b"Helvetica", ctypes.c_float(14))
            encoded = (line + "\0").encode("utf-16-le")
            raw.FPDFText_SetText(obj, (ctypes.c_ushort * (len(encoded) // 2)).from_buffer_copy(encoded))
            raw.FPDFPageObj_Transform(obj, 1, 0, 0, 1, 80, 700 - 22 * i)
            raw.FPDFPage_InsertObject(page.raw, obj)
        page.gen_content()
        out = io.BytesIO()
        doc.save(out)
        return out.getvalue()
    finally:
        doc.close()
