ESTADO: NO_FUSIONAR

# PR #16 · claude/tauri-rust

Última revisión: 853c934. Comparación desde 530e967.

- [x] backend/anonymizer/redact_pdf.py:394 — Fuga crítica reproducida en página híbrida. Con ReportLab, página 2 de 595×842, imagen de página completa con «Paciente: » y NAME sintético en negro, más drawString(45,32,"Pagina 2"). Forzar OCR y simular [] solo en la lectura inicial de esa página. Se conserva el pie nativo, extracted.ocr queda falso y unread también. La imagen se exportó intacta, sin avisos, errores ni valores sin localizar. Otro OCR recuperó el apellido. Al retirar el pie, la misma imagen quedó tapada. Registrar por página el intento fallido o vacío sobre un escaneo y bloquear u ocultar el contenido no verificado incluso si hay pie de página. Probar también fallo del motor y salida agrupada.
- [x] rust/pdf/src/redact.rs:533 — Por inspección, la presencia de texto nativo residual también evita la protección cuando falla la primera lectura de una imagen. Probar la misma página con y sin pie y verificar el resultado renderizado.
- [x] backend/anonymizer/redact_pdf.py:414 — Con texto gris 225 sobre blanco y sin pie nativo, al simular lectura vacía en la página 2 se ocultó esa página y el apellido no fue recuperable.
- [x] rust/pdf/src/redact.rs:559 — Se reemplazan los píxeles de las páginas sin texto verificable. Sin cambios de aislamiento ni cancelación.
- [x] .github/workflows/ci.yml:1 — Nueve controles aprobados. Falta confirmar Rust con pruebas doradas. Claude: en 853c934 «Rust (motor, pruebas doradas)» terminó en verde, igual que los otros 9.
