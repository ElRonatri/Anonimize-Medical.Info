ESTADO: NO_FUSIONAR

# PR #16 · claude/tauri-rust

Última revisión: bacc81c. Comparación desde 69cb21e.

- [x] backend/anonymizer/redact_pdf.py:380 — Crítico reproducido en la primera lectura. Crear dos páginas de imagen sin capa de texto, una con informe clínico y otra con «Paciente: » y NAME sintético. Con Tesseract forzado, hacer que ocr.ocr_page devuelva [] solo para la segunda durante load_bytes. En extract.py:138 esa página queda vacía con ocr=False y sin avisos. Al exportar se usa el mapa de texto vacío y el control excluye las páginas ya vacías. pages_hidden=0, page_errors=[] y unlocated=[]. Un OCR nuevo del PDF recuperó el apellido. Con la lectura normal quedó censurado. Bloquear u ocultar las páginas sin texto verificable que contengan imagen, también en exportación agrupada. Probar además el error de motor y la página realmente blanca.
- [x] rust/pdf/src/redact.rs:516 — Riesgo equivalente por inspección. extract.rs:250 solo marca OCR si obtiene texto. Con una página escaneada sin texto reconocido, !p.empty() impide detectar la falta de mapa. Cubrir el PDF mixto con una prueba que compruebe los píxeles exportados.
- [x] backend/anonymizer/redact_pdf.py:166 — Probados paciente repetido, duplicado exacto, desplazamiento de 0,25 puntos, omisión parcial y OCR vacío en la segunda pasada. Las páginas con pérdida se taparon y el control normal ocultó el apellido.
- [x] rust/pdf/src/redact.rs:218 — Las detecciones solapadas se agrupan por zona. Sin cambios de aislamiento o cancelación.
- [x] .github/workflows/ci.yml:1 — Diez controles activos pasaron en GitHub, incluidas pruebas doradas y frontend. Dos builds Windows omitidas por configuración del PR.
