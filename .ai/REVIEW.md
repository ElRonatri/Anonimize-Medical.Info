ESTADO: NO_FUSIONAR

# PR #16 · claude/tauri-rust

Última revisión: be0ea9b. Comparación desde 14007f4.

- [x] backend/anonymizer/redact_pdf.py:314 — Crítico reproducido. La máscara conserva el fondo blanco y pinta de negro los píxeles de tinta, dejando legibles las letras. Con _hybrid_pdf(LONG_FOOTER, strip=False), simular OCR parcial en la segunda página conservando solo diagnóstico y pie (lines[2:3] + lines[-1:]) en ambas lecturas. Releer el PDF exportado con Tesseract forzado sin filtros recuperó nombre completo y RUT ficticios. page_errors y unlocated vacíos. Sustituir regiones completas, incluido el fondo, por superficies uniformes independientes de los trazos. Si no se puede verificar la cobertura, ocultar la imagen entera.
- [x] rust/pdf/src/redact.rs:475 — Mismo defecto por inspección. El filtro c < INK_LEVEL excluye el blanco de la cobertura. El texto negro sobre blanco conserva su forma.
- [x] tests/test_redact_pdf.py:729 — Falso positivo verificado. _ink_left devolvió 0 incluso con ambos identificadores legibles. Cuenta únicamente píxeles oscuros que se vuelven claros. Una copia idéntica también pasaría. Exigir que el original sin modificar falle como control negativo, verificar uniformidad de las zonas censuradas incluyendo el fondo y releer la salida individual y agrupada.
- [x] rust/pdf/tests/redact_fail_closed.rs:682 — El mismo criterio defectuoso permite aprobar una copia intacta. Validar que desaparecen los trazos y que el diagnóstico permitido sigue visible.
- [x] .github/workflows/ci.yml:1 — Sin cambios de aislamiento ni cancelación. Las dos pruebas Python dirigidas pasaron localmente pese a la fuga.
- [x] .github/workflows/ci.yml:1 — Confirmar el resultado de Rust con pruebas doradas. Nueve controles aprobados. Claude: en be0ea9b «Rust (motor, pruebas doradas)» terminó en verde.
