ESTADO: NO_FUSIONAR

# PR #16 · claude/tauri-rust

Última revisión: 4a2b183. Comparación desde be0ea9b.

- [x] backend/anonymizer/redact_pdf.py:290 — Fuga crítica reproducida con OCR parcial simulado dentro de una línea. Crear un PDF de imagen blanca 1240×1754 a 150 ppp, con «Ingreso     RUT: 15.234.567-K     Estable» en negro en (65,160), ImageFont.load_default(size=50). En OCR forzado devolver «Ingreso Estable» y conservar solo las cajas reales de la primera y última palabra. El rectángulo de línea marca como leído también el hueco central. Cero censuras, page_errors y unlocated vacíos. Tesseract sin filtros recuperó el RUT sintético completo al releer la salida. Proteger solo las cajas de palabras verificadas y cubrir la tinta intermedia no reconocida. Probar salida individual y agrupada con relectura del identificador.
- [x] rust/pdf/src/redact.rs:434 — Riesgo equivalente por inspección. El rectángulo entre extremos marca el hueco como leído en la línea 442. Añadir una prueba dorada con dos cajas separadas y un identificador sin caja entre ellas. Claude: prueba de regresión en redact_fail_closed.rs (no se regeneran los dorados, según CLAUDE.md).
- [x] backend/anonymizer/redact_pdf.py:314 — La máscara ahora incluye el fondo. Pasaron ambas pruebas de líneas completas omitidas en franja y página entera con exportación individual y agrupada. El control independiente de una línea negra omitida tampoco reveló el RUT.
- [x] tests/test_redact_pdf.py:721 — La regresión comprueba el original como control negativo y relee el PDF con Tesseract. Rust también comprueba el fondo. Sin cambios en aislamiento ni cancelación.
- [x] .github/workflows/ci.yml:1 — Diez controles activos aprobados. Dos builds Windows omitidas por configuración.
