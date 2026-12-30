ESTADO: NO_FUSIONAR

# PR #16 · claude/tauri-rust

Última revisión: 14007f4. Comparación desde b46f8cc.

- [ ] backend/anonymizer/redact_pdf.py:251 — Fuga crítica reproducida con OCR parcial simulado. En _hybrid_pdf(LONG_FOOTER, strip=False), conservar en ambas lecturas de la página 2 solo las líneas reales de diagnóstico y pie (lines[2:3] + lines[-1:]), con «Paglna» en la primera pasada. La caja del diagnóstico basta para mostrar toda la imagen, aunque las líneas de paciente y RUT quedaron sin leer. Cero imágenes cubiertas, page_errors=[] y unlocated=[]. Un nuevo OCR sin filtros recuperó el apellido y el inicio del RUT sintéticos. Cubrir las regiones de texto no verificadas o bloquear la salida cuando no se pueda acreditar la cobertura. Probar salida individual y agrupada examinando los píxeles de la zona del paciente.
- [ ] rust/pdf/src/redact.rs:429 — Mismo riesgo por inspección. Una sola palabra fuera del pie permite conservar todo el escaneo. Añadir una prueba con cajas reales únicamente en el diagnóstico y el pie.
- [x] backend/anonymizer/redact_pdf.py:251 — Al reconocer solo el pie mal escrito, la imagen quedó cubierta y no se recuperaron apellido ni RUT. Pasaron las tres pruebas Python dirigidas al cambio.
- [x] rust/pdf/src/redact.rs:429 — Se excluyen las cajas sobre texto nativo. Sin cambios en aislamiento ni cancelación.
- [x] .github/workflows/ci.yml:1 — Diez controles activos aprobados. Dos builds Windows omitidas por configuración.
