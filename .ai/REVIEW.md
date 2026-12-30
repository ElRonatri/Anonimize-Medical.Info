# PR #16 · claude/tauri-rust

Última revisión: fd1c325. Comparación desde 512fcd2. Cambio funcional 7137e02.

## Pendientes

- [x] backend/anonymizer/redact_pdf.py:163 — Fuga reproducida sin aviso. El conjunto de valores no distingue dos apariciones del mismo paciente en una página. Con make_pdf(extra=[("Paciente: "+NAME, 550)]) y Tesseract forzado, devolver real(*args)[:-1] en ocr_word_lines al exportar. Hubo tres censuras en lugar de cuatro, pages_hidden=0, page_errors=[] y unlocated=[]. Un nuevo OCR recuperó el apellido ficticio. Comparar las apariciones esperadas por página con las efectivamente cubiertas por cajas distintas y tapar la página si falta alguna. Probar también la salida agrupada.
- [x] rust/pdf/src/redact.rs:197 — El mismo riesgo por inspección. found.contains(k) acepta una sola localización para todas las repeticiones del valor. Añadir un caso dorado que pierda solo la segunda aparición en la misma página.
- [x] rust/ocr/src/rapid.rs:171 — Si run_inner entra en pánico con cancel presente y sin activar, se omite done.store. El scope espera al vigilante, que continúa en el bucle de la línea 162 hasta una cancelación externa. Marcar done mediante Drop dentro del scope y probar un pánico simulado con tiempo límite.

## Comprobaciones

- [x] backend/anonymizer/redact_pdf.py:356 — El caso anterior de OCR parcial con solo la tercera línea oculta la página. El control completo censuró las cuatro apariciones sin dejar legible el apellido.
- [x] rust/pdf/src/redact.rs:488 — La pérdida total de un valor en una página se comprueba por página. Revisión estática.
- [x] rust/ocr/src/rapid.rs:164 — La cancelación solicita terminate a ONNX Runtime. Comprobado por lectura del código, sin medir latencia.
