ESTADO: NO_FUSIONAR

# PR #16 · claude/tauri-rust

Última revisión: c17d573. Comparación desde 4a2b183.

- [x] backend/anonymizer/redact_pdf.py:309 — Fuga crítica reproducida en el mismo escenario de _gap_scan. Mantener «Ingreso» y «Estable» en negro, dibujar el RUT en RGB (230,230,230) sobre blanco y simular que ambas pasadas OCR solo reconocen los extremos. El umbral CELL_INK=224 excluye el identificador. Sin avisos en page_errors ni unlocated. El OCR de página completa omitió el RUT, pero renderizando el PDF exportado a 150 ppp, recortando (280,135,741,247), aplicando ImageOps.autocontrast en gris y Tesseract --psm 7 se recuperó el RUT sintético completo. Sustituir por un fondo uniforme los píxeles sin verificar, incluidos los claros. Probar la salida individual y agrupada tras aumentar el contraste.
- [x] rust/pdf/src/redact.rs:470 — Riesgo equivalente por inspección. El mismo umbral conserva trazos claros en regiones sin cajas OCR. Comprobar uniformidad del área exportada y usar un control positivo que recupere el identificador original tras ajustar contraste.
- [x] backend/anonymizer/redact_pdf.py:266 — El caso anterior con RUT negro entre palabras quedó cubierto. Pasaron las tres pruebas dirigidas de huecos y líneas omitidas, con exportación individual y agrupada.
- [x] rust/pdf/src/redact.rs:35 — Se separan las cajas con huecos grandes. Sin cambios en aislamiento ni cancelación.
- [x] .github/workflows/ci.yml:1 — Diez controles activos aprobados y dos compilaciones Windows omitidas por configuración.
