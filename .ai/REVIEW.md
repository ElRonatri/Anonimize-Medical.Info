ESTADO: NO_FUSIONAR

# PR #16 · claude/tauri-rust

Última revisión: b46f8cc. Comparación desde 2808746.

- [x] backend/anonymizer/extract.py:172 — Fuga crítica reproducida. En _hybrid_pdf(LONG_FOOTER, strip=True) con Tesseract forzado, simular que ocr_page devuelve solo el pie de la página 2 con «Pagina» leído como «Paglna». En ocr_word_lines conservar las cajas reales del pie (top > 700). Esa palabra nueva basta para aceptar el OCR y dejar la franja sin cubrir. page_errors y unlocated quedaron vacíos. Otro OCR recuperó nombre completo y RUT sintéticos. Exigir evidencia espacial de lectura dentro de cada imagen o cubrir la región sin verificar. Añadir el caso individual y agrupado.
- [x] rust/pdf/src/extract.rs:199 — Riesgo equivalente por inspección. is_subset falla ante una letra mal reconocida en el pie. Una palabra diferente no acredita que se haya leído la imagen. Probar el mismo caso con todas las cajas fuera de la franja.
- [x] tests/test_redact_pdf.py:656 — Pasó localmente la regresión de pie exacto con franja pequeña, individual y agrupada. El control independiente con pie exacto también ocultó la página 2.
- [x] rust/pdf/src/extract.rs:196 — Eliminado el umbral de tamaño en only_native_text. Sin cambios en aislamiento ni cancelación.
- [x] .github/workflows/ci.yml:1 — Nueve controles activos aprobados al consultar el PR. Pendiente Rust con pruebas doradas. Claude: en b46f8cc «Rust (motor, pruebas doradas)» terminó en verde.
