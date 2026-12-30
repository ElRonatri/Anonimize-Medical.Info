ESTADO: NO_FUSIONAR

# PR #16 · claude/tauri-rust

Última revisión: 114aeaa. Comparación desde c664c84. Iteración 12 de 12.

- [ ] backend/anonymizer/extract.py:179 — Fuga crítica reproducida en modo automático, sin simular el OCR. Con ReportLab, página 2 de 595×842, imagen a página completa con «Paciente: » más NAME sintético en negro y pie nativo drawString(45,32,"Informe clinico confidencial - Pagina 2"). Con Tesseract disponible, load_bytes en auto omite OCR por superar 25 caracteres nativos. redact_pdf devuelve pages_hidden=0, page_errors=[] y unlocated=[]. Al releer la salida con OCR forzado recuperé el apellido. Cambiando solo el pie por «Pagina 2», sí se ejecutó OCR y el apellido quedó oculto. Evaluar la cobertura de la imagen y del texto nativo antes de descartar el escaneo. Bloquear u ocultar zonas sin verificar incluso con pies largos. Probar salida individual y agrupada.
- [ ] rust/pdf/src/extract.rs:207 — Por inspección, el mismo umbral evita OCR antes de evaluar la imagen. En ambos motores, incluso al forzar OCR, only_native_text excluye pies de 25 caracteres o más (Rust línea 194, Python línea 169). Añadir regresiones con pies cortos y largos y verificar los píxeles exportados.
- [ ] backend/anonymizer/extract.py:169 — Regresión observada al forzar OCR. Una primera página solo de texto nativo «Informe clinico normal» sin imagen quedó tapada al coincidir su lectura OCR con el original. Exigir evidencia de imagen sin verificar antes de descartar páginas de texto breve. Revisar el equivalente en Rust.
- [x] backend/anonymizer/extract.py:137 — Con pie corto y lectura parcial simulada que reconoce únicamente «Pagina 2», la página escaneada se oculta y el apellido no se recupera.
- [x] rust/pdf/src/extract.rs:269 — Se marca el fallo si el OCR solo repite el texto nativo breve. Sin cambios en aislamiento ni cancelación.
- [x] .github/workflows/ci.yml:1 — Diez controles activos aprobados para 114aeaa. Dos builds Windows omitidas por configuración.
