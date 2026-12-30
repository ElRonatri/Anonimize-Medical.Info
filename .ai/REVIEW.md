ESTADO: NO_FUSIONAR

# PR #16 · claude/tauri-rust

Última revisión: 2808746. Comparación desde 114aeaa.

- [ ] backend/anonymizer/extract.py:169 — Fuga crítica reproducida con OCR forzado y reconocimiento parcial simulado. En página 595×842 colocar imagen 595×180 arriba (21,4 % del área) con «Paciente: » más NAME sintético y pie nativo «Informe clinico confidencial - Pagina 2». Devolver solo el pie en ocr_page y conservar únicamente las cajas reales del pie (top > 700) en ocr_word_lines. El umbral del 30 % acepta el pie como lectura suficiente y use_ocr evita cubrir la imagen. Resultado sin errores, sin páginas ocultas ni valores sin localizar. Tesseract recuperó el apellido al releer el PDF. Cubrir las imágenes sin OCR verificable independientemente de su tamaño. Probar también la salida agrupada.
- [ ] rust/pdf/src/extract.rs:195 — Riesgo equivalente por inspección. El umbral descarta imágenes pequeñas en only_native_text y rust/pdf/src/redact.rs:530 genera cubiertas solo en la ruta sin OCR. Añadir la regresión con una franja escaneada y pie reconocido.
- [x] backend/anonymizer/redact_pdf.py:438 — Con imagen a página completa y pie largo, el modo automático tapó la imagen y el OCR forzado que solo reconoció el pie ocultó la página. No se recuperó el apellido en ninguno de los dos casos.
- [x] backend/anonymizer/extract.py:169 — El control de texto nativo breve sin imagen se conservó con OCR forzado. Sin cambios en aislamiento ni cancelación.
- [x] .github/workflows/ci.yml:1 — Diez controles activos aprobados y dos builds Windows omitidas por configuración.
