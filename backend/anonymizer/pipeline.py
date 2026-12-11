"""Punto de entrada de alto nivel: documento -> texto anonimizado + reporte."""

from __future__ import annotations

import time
from typing import Any

from .detector import Options, Redactor, build_knowledge
from .document import Document
from .lang import SUPPORTED_LANGUAGES, detect_language
from .render import render, strip_repeated_lines

# Encabezado de cada documento en la vista "todo junto". Nunca usa el nombre del archivo
# (suele incluir el nombre del paciente).
DOCUMENT_HEADING = {"es": "Documento {n} de {total}", "en": "Document {n} of {total}"}


def anonymize_document(doc: Document, options: dict[str, Any] | Options | None = None) -> dict[str, Any]:
    return anonymize_with_redactor(doc, options)[0]


def anonymize_with_redactor(doc: Document, options: dict[str, Any] | Options | None = None,
                            ) -> tuple[dict[str, Any], Redactor]:
    """Como `anonymize_document`, pero también devuelve el `Redactor` ya usado (con la numeración
    de marcadores asignada), para aplicar exactamente las mismas decisiones a otra salida."""
    started = time.perf_counter()
    opts = options if isinstance(options, Options) else Options.from_dict(options)

    full_text = doc.full_text()
    detected = detect_language(full_text)
    lang = opts.language if opts.language in SUPPORTED_LANGUAGES else detected

    # La detección usa SIEMPRE el texto completo (los encabezados suelen traer el nombre).
    knowledge = build_knowledge(full_text, opts, lang)
    redactor = Redactor(knowledge, opts, lang)

    view = strip_repeated_lines(doc) if opts.remove_repeated else doc
    output = render(view, redactor.redact, opts.output_format, lang, opts.page_markers)

    return _summary(output, opts, lang, detected, [doc], redactor, knowledge.ner_summary,
                    len(full_text), started), redactor


def document_heading(n: int, total: int, lang: str, output_format: str) -> str:
    title = DOCUMENT_HEADING.get(lang, DOCUMENT_HEADING["es"]).format(n=n, total=total)
    return f"########## {title} ##########" if output_format == "text" else f"# {title}"


def anonymize_combined(docs: list[Document], options: dict[str, Any] | Options | None = None,
                       ) -> tuple[dict[str, Any], Redactor]:
    """Anonimiza varios documentos como uno solo (vista "todo junto").

    La detección usa el texto de TODOS los documentos y un único `Redactor`: la misma persona
    recibe el mismo marcador en todos ellos, y un nombre que sólo aparece con su etiqueta en un
    documento (p. ej. el encabezado de la epicrisis) también se oculta en los demás. Cada
    documento se presenta tras un encabezado genérico ("Documento 2 de 3"), en el orden dado.
    """
    started = time.perf_counter()
    opts = options if isinstance(options, Options) else Options.from_dict(options)

    full_text = "\n".join(doc.full_text() for doc in docs)
    detected = detect_language(full_text)
    lang = opts.language if opts.language in SUPPORTED_LANGUAGES else detected

    knowledge = build_knowledge(full_text, opts, lang)
    redactor = Redactor(knowledge, opts, lang)

    parts = []
    for n, doc in enumerate(docs, start=1):
        view = strip_repeated_lines(doc) if opts.remove_repeated else doc
        body = render(view, redactor.redact, opts.output_format, lang, opts.page_markers)
        parts.append(f"{document_heading(n, len(docs), lang, opts.output_format)}\n\n{body.strip()}")
    output = "\n\n".join(parts) + "\n"

    summary = _summary(output, opts, lang, detected, docs, redactor, knowledge.ner_summary,
                       len(full_text), started)
    summary["documents"] = len(docs)
    return summary, redactor


def _summary(output: str, opts: Options, lang: str, detected: str, docs: list[Document],
             redactor: Redactor, ner_summary: Any, characters: int, started: float) -> dict[str, Any]:
    entities = redactor.entities()
    pages = [p for doc in docs for p in doc.pages]
    engines = [doc.ocr_engine for doc in docs if doc.ocr_engine]
    return {
        "text": output,
        "format": "text" if opts.output_format == "text" else "markdown",
        "language": lang,
        "detected_language": detected,
        "pages": len(pages),
        "ocr_pages": sum(1 for p in pages if p.ocr),
        "ocr_engine": engines[0] if engines else None,
        "empty_pages": sum(1 for p in pages if p.empty),
        "entities": entities,
        "replacements": sum(e["count"] for e in entities),
        "warnings": list(dict.fromkeys(w for doc in docs for w in doc.warnings)),
        "ner": ner_summary,
        "characters": characters,
        "elapsed_ms": int((time.perf_counter() - started) * 1000),
    }
