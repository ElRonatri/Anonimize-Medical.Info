# PR #16 · claude/tauri-rust

Última revisión: 512fcd2. Comparación desde 5a63e17. Cambios funcionales en 902f8db.

## Pendientes

- [ ] backend/anonymizer/redact_pdf.py:341 — Privacidad crítica reproducida con make_pdf() y Tesseract forzado. En la segunda pasada, conservar solo la tercera línea real de ocr_word_lines mediante [2:3]. El PDF sale con cero censuras, cero páginas ocultas y page_errors vacío. unlocated advierte de ID y paciente, pero al releer el PDF se recupera el apellido ficticio. Con OCR normal hubo tres censuras y con [] se ocultó la página. Si faltan ubicaciones de datos sensibles detectados en esa página, bloquear la salida o taparla completa. Probar también exportación agrupada y el mismo nombre en varias páginas.
- [ ] rust/pdf/src/redact.rs:462 — Riesgo equivalente por inspección. Si el mapa conserva texto clínico pero pierde las cajas del paciente, la rama Ok deja hidden=false. Validar la cobertura de los datos sensibles por página antes de renderizar. Añadir prueba con OCR parcial.
- [ ] rust/ocr/src/lib.rs:315 — Cancelación parcial. RapidOCR sigue ejecutándose en el padre sin consultar cancel. El vigilante excluye ese tiempo en rust/api/src/worker.rs:391. Si la inferencia se bloquea, cerrar el lector PDF no libera el lote. Probar una inferencia detenida y asegurar una salida acotada.

## Correcciones comprobadas

- [x] backend/anonymizer/redact_pdf.py:341 — OCR vacío oculta la página en la reproducción local.
- [x] .github/checks/test_export_privacy.py:29 — El control acepta bloqueo o página tapada y cubre excepciones y respuestas vacías, individual y agrupada. Pasó en GitHub.
- [x] rust/pdf/src/redact.rs:462 — Por inspección, mapa vacío con texto previo activa el ocultamiento.
- [x] rust/api/src/worker.rs:524 — Finished notifica al vigilante durante el desenrollado por pánico.
- [x] rust/api/src/worker.rs:439 — La ruta de ejecutable ausente falla sin abrir el PDF en la aplicación.
- [x] rust/ocr/src/tesseract.rs:99 — Tesseract recibe la cancelación durante la extracción y termina el proceso. Revisión Rust por inspección.
