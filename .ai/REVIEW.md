ESTADO: NO_FUSIONAR

# PR #16 · claude/tauri-rust

Última revisión: 530e967. Comparación desde 6c9016a. Los cambios de tipos y recorrido de píxeles conservan el umbral de 200 y el riesgo reproducido en la revisión anterior.

- [x] backend/anonymizer/redact_pdf.py:230 — Fuga reproducida en un escaneo de bajo contraste. Repetir el PDF sintético de dos imágenes blancas (1240×1754, 150 ppp) con texto gris RGB (225,225,225), ImageFont.load_default(size=45) y «Paciente: » más NAME en la segunda. Forzar ocr.ocr_page a devolver [] solo para esa página durante la lectura inicial. La prueba de tinta con umbral 200 acepta la imagen como blanca. Resultado sin avisos, pages_hidden=0, page_errors=[] y unlocated=[]. Un nuevo OCR del PDF exportado recuperó el apellido. Si no hay texto verificable, sustituir siempre el contenido por una página uniforme o bloquear la salida. Para mantener páginas blancas, generar un fondo blanco limpio sin copiar píxeles originales.
- [x] rust/pdf/src/redact.rs:486 — Mismo riesgo por inspección. El umbral de gris permite conservar contenido legible. Añadir regresión con escaneo claro y verificar la uniformidad de la página resultante en exportación individual y agrupada.
- [x] backend/anonymizer/redact_pdf.py:415 — Con texto negro y OCR inicial vacío en la segunda página, se tapó solo esa página, se informó su número y el apellido ya no se recuperó.
- [x] rust/pdf/src/redact.rs:554 — La detección de contenido oscuro está implementada. Sin cambios en aislamiento ni cancelación.
- [x] .github/workflows/ci.yml:1 — Diez controles activos aprobados. Las dos compilaciones Windows se omitieron por configuración.
