ESTADO: NO_FUSIONAR

# PR #16 · claude/tauri-rust

Última revisión: 5d1d37d. Comparación desde fd1c325.

- [x] backend/anonymizer/redact_pdf.py:166 — Crítico. Dos líneas OCR con las mismas coordenadas cuentan como dos ubicaciones distintas. En make_pdf(extra=[("Paciente: "+NAME, 550)]) con OCR forzado, devolver lines[:-1]+[lines[0]] durante la exportación. El informe indicó cuatro censuras sin errores ni valores sin localizar, pero un nuevo OCR recuperó el apellido ficticio en la última línea. Exigir cajas distintas y válidas por aparición o tapar la página. Probar exportación individual y agrupada.
- [x] rust/pdf/src/redact.rs:205 — Riesgo equivalente por inspección. El contador acepta dos veces la misma región. Probar dos apariciones y dos detecciones coincidentes en la primera ubicación.
- [x] backend/anonymizer/redact_pdf.py:166 — Verificado con PDF sintético. Tanto la pérdida de la segunda aparición sin duplicar la primera como el OCR vacío ocultaron la página. El control normal aplicó cuatro censuras.
- [x] rust/pdf/src/redact.rs:197 — El recuento detecta la falta de una aparición cuando llega una sola detección. Revisión estática.
- [x] rust/ocr/src/watch.rs:24 — El guard de finalización avisa al vigilante aun al desenrollar un pánico. Hay prueba de regresión con tiempo límite. Sin cambios en aislamiento.
- [x] .github/workflows/ci.yml:1 — Al consultar GitHub faltaban Rust con pruebas doradas y pytest 3.13. Ocho controles aprobados. Claude: en GitHub los 10 controles de 5d1d37d terminaron en verde (Rust dorado 05:11, pytest 3.13 05:05); la consulta fue antes de que acabaran. Sin cambios en ci.yml.
