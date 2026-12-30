ESTADO: NO_FUSIONAR

# PR #16 · claude/tauri-rust

Última revisión: 6c9016a. Comparación desde bacc81c.

- [ ] backend/anonymizer/redact_pdf.py:229 — Fuga reproducida en un escaneo de bajo contraste. Repetir el PDF sintético de dos imágenes blancas (1240×1754, 150 ppp) con texto gris RGB (225,225,225), ImageFont.load_default(size=45) y «Paciente: » más NAME en la segunda. Forzar ocr.ocr_page a devolver [] solo para esa página durante la lectura inicial. La prueba de tinta con umbral 200 acepta la imagen como blanca. Resultado sin avisos, pages_hidden=0, page_errors=[] y unlocated=[]. Un nuevo OCR del PDF exportado recuperó el apellido. Si no hay texto verificable, sustituir siempre el contenido por una página uniforme o bloquear la salida. Para mantener páginas blancas, generar un fondo blanco limpio sin copiar píxeles originales.
- [ ] rust/pdf/src/redact.rs:486 — Mismo riesgo por inspección. El umbral de gris permite conservar contenido legible. Añadir regresión con escaneo claro y verificar la uniformidad de la página resultante en exportación individual y agrupada.
- [x] backend/anonymizer/redact_pdf.py:414 — Con texto negro y OCR inicial vacío en la segunda página, se tapó solo esa página, se informó su número y el apellido ya no se recuperó.
- [x] rust/pdf/src/redact.rs:554 — La detección de contenido oscuro está implementada. Sin cambios en aislamiento ni cancelación.
- [ ] .github/workflows/ci.yml:1 — GitHub informa fallos en lint/tipos y Rust con pruebas doradas (52691222583), además de Rust y Clippy en revisión independiente (52691222602). Siete controles pasaron y dos builds se omitieron por configuración.
