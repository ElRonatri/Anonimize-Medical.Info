# Revisión de claude/tauri-rust

Desde a3a0c79 hasta acbf82a, inclusive en el extremo final. Datos sintéticos.

- [ ] backend/anonymizer/redact_pdf.py:337 — Privacidad crítica. Tras reconocer al paciente con OCR forzado, simular que ocr_word_lines devuelve [] produjo cero censuras y pages_hidden=0. Un segundo OCR del PDF recuperó el apellido. Con RuntimeError la página sí quedó tapada. Si una página con texto detectado pierde todas sus cajas, ocultarla y comprobar el resultado en exportación individual y agrupada.
- [ ] rust/pdf/src/redact.rs:462 — El mismo riesgo por inspección. Ok con mapa vacío deja hidden=false incluso si la extracción previa detectó datos. Probar un motor que devuelva Ok(vec![]) y exigir que la página afectada quede oculta.

## Pendientes anteriores sin cambios en este intervalo

- [ ] rust/api/src/api.rs:355 — Si falla el primer arranque del proceso configurado, None permite procesar el PDF dentro de la aplicación. Distinguir el fallo de arranque del modo sin aislamiento.
- [ ] rust/api/src/worker.rs:415 — Si el hijo deja de emitir mensajes, read_frame puede bloquear la consulta de cancelación. Probar la cancelación con un hijo detenido y verificar que se libera el proceso.
