"""Verificación del archivo final, ya serializado en memoria, antes de escribirlo en disco.

Para cada formato se extrae TODO lo que el archivo puede mostrar o conservar y se revisa con
`guard.scan` (detector independiente) y con los valores que el motor principal ocultó:

- TXT / MD: el texto (UTF-8 estricto; si no decodifica, se bloquea).
- JSON: todas las cadenas, claves incluidas (el texto decodificado, no el escapado).
- DOCX: cuerpo, encabezados, pies, notas, comentarios y propiedades (core/app/custom). Una parte
  inesperada (imágenes, objetos incrustados, macros) bloquea: no se puede revisar.
- PDF (pdfium): texto de cada página (incluida la capa invisible) y metadatos del diccionario Info.
  Anotaciones, formularios, adjuntos o JavaScript bloquean: el PDF que genera la app no los lleva.
  En modo «reconstruido» tampoco debe haber imágenes; en modo «original» cada página es una imagen
  ya censurada (no se relee con OCR aquí) y queda como «revisión».
  Limitación: pdfium no expone los metadatos XMP; los PDF que genera la app no los incluyen.
- Nombre del archivo: sin datos personales.

`inspect` nunca devuelve ni registra valores: sólo hallazgos sin contenido y un veredicto.
Cualquier error al leer el archivo bloquea («file_unreadable»): ante la duda, no se entrega.
"""

from __future__ import annotations

import html
import io
import json
import re
import zipfile
from dataclasses import dataclass, field
from typing import Any

from . import guard

DOCX_TEXT_PARTS = re.compile(
    r"^(?:word/(?:document|header\d*|footer\d*|footnotes|endnotes|comments(?:Extended)?|people)\.xml"
    r"|docProps/(?:core|app|custom)\.xml|customXml/item(?:Props)?\d+\.xml)$")
DOCX_ALLOWED = re.compile(
    r"^(?:\[Content_Types\]\.xml|_rels/\.rels|word/_rels/[\w.]+\.rels|word/(?:styles|numbering|settings|"
    r"fontTable|webSettings|stylesWithEffects|theme/theme\d+)\.xml|customXml/_rels/item\d+\.xml\.rels"
    r"|docProps/thumbnail\.(?:jpeg|png))$")  # la miniatura es la de la plantilla, no del documento


@dataclass
class Inspection:
    fmt: str
    findings: list[guard.Finding] = field(default_factory=list)
    leaked: int = 0            # valores que el motor principal ocultó y siguen en el archivo
    unverified: list[str] = field(default_factory=list)  # partes que no se pudieron revisar
    images: int = 0
    ok_to_write: bool = False

    @property
    def verdict(self) -> str:
        """«block»: no se entrega. «review»: alerta de identidad pendiente; tampoco se entrega hasta que
        el usuario la resuelva (ocultarla o conservar ese valor concreto). «pass»: se entrega.
        Los avisos (`notices`, p. ej. páginas como imagen ya censuradas) no son alertas de identidad."""
        if self.leaked or any(f.severity == guard.CRITICAL for f in self.findings) or self.blocking_unverified:
            return "block"
        return "review" if self.findings else "pass"

    @property
    def notices(self) -> list[str]:
        return [u for u in self.unverified if not u.startswith("block:")]

    @property
    def blocking_unverified(self) -> bool:
        return any(u.startswith("block:") for u in self.unverified)

    def public(self) -> dict[str, Any]:
        """Informe sin valores (para la interfaz y los logs)."""
        s = guard.summary(self.findings)
        return {"format": self.fmt, "verdict": self.verdict, "leaked": self.leaked, "critical": s["critical"],
                "review": s["review"], "by_category": s["by_category"], "pages": s["pages"],
                "where": sorted({f.where for f in self.findings}), "unverified": list(self.unverified),
                "notices": self.notices, "images": self.images,
                # alertas sin valores (categoría, regla, dónde, página y posición para resaltar localmente)
                "alerts": [f.public() for f in self.findings]}


def _xml_text(xml: str) -> str:
    # Una fila de tabla es una línea con sus celdas separadas por «|»: así la segunda capa ve el
    # registro completo («| 1 | nombre | RUT | Dg |») y no celdas sueltas.
    xml = re.sub(r"</w:p>\s*</w:tc>", " | ", xml)
    xml = re.sub(r"</w:tr>", "\n", xml)
    xml = re.sub(r"</w:p>|<w:br/>|<w:tab/>|</w:tc>", "\n", xml)
    text = html.unescape(re.sub(r"<[^>]+>", " ", xml))
    # Cada etiqueta deja un espacio: sin colapsarlos, «Fono:» y su valor quedan separados por
    # huecos que no existen en el documento y las reglas de varias líneas dejan de aplicarse.
    return "\n".join(re.sub(r"[ \t]+", " ", line).strip() for line in text.split("\n"))


def _json_strings(value: Any) -> list[str]:
    if isinstance(value, str):
        return [value]
    if isinstance(value, dict):
        return [s for k, v in value.items() for s in (_json_strings(k) + _json_strings(v))]
    if isinstance(value, list):
        return [s for v in value for s in _json_strings(v)]
    return []


def parts(fmt: str, data: bytes, pdf_mode: str = "rebuilt") -> tuple[list[tuple[str, str]], list[str], int]:
    """[(dónde, texto)], partes sin revisar ("block:..." si impiden entregar) e imágenes."""
    unverified: list[str] = []
    if fmt in ("txt", "md"):
        return [("text", data.decode("utf-8"))], unverified, 0
    if fmt == "json":
        decoded = json.loads(data.decode("utf-8"))
        meta = {k: v for k, v in decoded.items() if k != "text"} if isinstance(decoded, dict) else {}
        body = decoded.get("text", "") if isinstance(decoded, dict) else ""
        return [("text", body if isinstance(body, str) else ""), ("metadata", "\n".join(_json_strings(meta)))], \
            unverified, 0
    if fmt == "docx":
        out = []
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            for name in z.namelist():
                if DOCX_TEXT_PARTS.match(name):
                    where = ("metadata" if name.startswith(("docProps", "customXml")) else
                             "header" if "header" in name else "footer" if "footer" in name else
                             "comment" if "comment" in name or "people" in name else "text")
                    out.append((where, _xml_text(z.read(name).decode("utf-8"))))
                elif not DOCX_ALLOWED.match(name):
                    unverified.append(f"block:docx_part:{name.rsplit('/', 1)[0]}")  # sólo la carpeta
        return out, unverified, 0
    if fmt == "pdf":
        return _pdf_parts(data, pdf_mode)
    raise ValueError("unsupported_format")


def _pdf_parts(data: bytes, pdf_mode: str) -> tuple[list[tuple[str, str]], list[str], int]:
    import pypdfium2 as pdfium
    import pypdfium2.raw as raw

    out: list[tuple[str, str]] = []
    unverified: list[str] = []
    images = 0
    pdf = pdfium.PdfDocument(data)
    try:
        meta = pdf.get_metadata_dict(skip_empty=True)
        # las fechas internas («D:20261231...») no son datos del paciente
        out.append(("metadata", "\n".join(str(v) for v in meta.values() if not re.match(r"^D:\d{8}", str(v)))))
        if raw.FPDFDoc_GetAttachmentCount(pdf) > 0:
            unverified.append("block:pdf_attachments")
        if raw.FPDFDoc_GetJavaScriptActionCount(pdf) > 0:
            unverified.append("block:pdf_javascript")
        if pdf.get_formtype() != raw.FORMTYPE_NONE:
            unverified.append("block:pdf_form")
        for index in range(len(pdf)):
            page = pdf[index]
            try:
                textpage = page.get_textpage()
                out.append(("text", f"Página {index + 1}\n" + textpage.get_text_range()))
                textpage.close()
                if raw.FPDFPage_GetAnnotCount(page) > 0:
                    # el PDF final (reconstruido o censurado) no lleva anotaciones: si aparecen, bloquean
                    unverified.append("block:pdf_annotations")
                for obj in page.get_objects(max_depth=3):
                    if obj.type == raw.FPDF_PAGEOBJ_IMAGE:
                        images += 1
            finally:
                page.close()
    finally:
        pdf.close()
    if images and pdf_mode == "rebuilt":
        unverified.append("block:pdf_images_in_rebuilt")  # el PDF reconstruido sólo lleva texto
    elif images:
        unverified.append("pdf_page_images")  # modo original: la imagen de la página (ya censurada)
    return out, unverified, images


def inspect(fmt: str, data: bytes, *, hidden_values_re: re.Pattern[str] | None = None,
            source: str | None = None, filename: str | None = None, pdf_mode: str = "rebuilt",
            whitelist: list[str] | None = None) -> Inspection:
    """Revisa el archivo final en memoria. `hidden_values_re`: valores que ocultó el motor principal."""
    result = Inspection(fmt)
    try:
        sections, result.unverified, result.images = parts(fmt, data, pdf_mode)
        for where, text in sections:
            if not text:
                continue
            result.findings += guard.scan(text, source if where == "text" else None, where=where,
                                          whitelist=whitelist)
            if hidden_values_re is not None:
                result.leaked += sum(1 for _ in hidden_values_re.finditer(text))
        if filename:
            result.findings += guard.scan_filename(filename)
    except Exception:  # noqa: BLE001 — archivo ilegible o error: no se entrega
        result.unverified.append("block:file_unreadable")
    result.ok_to_write = result.verdict != "block"
    return result
