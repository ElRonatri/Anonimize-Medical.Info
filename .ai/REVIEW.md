# Revisión de claude/tauri-rust · PR #16

Última revisión: 5a63e17. Comparado con acbf82a, incluido el push 8e68788. La integración posterior solo cambió archivos de CI. Hallazgos Rust por inspección.

## Aislamiento y cancelación

- [ ] rust/api/src/worker.rs:504 — Si el OCR entra en pánico dentro de app_work, busy queda activo y se omite watch.finish(). El scope espera al vigilante, que nunca vence mientras busy esté activo. En exportación cancel siempre es falso. Garantizar finish con un guard de Drop dentro del scope y probar un OCR que haga panic con un límite de tiempo externo.
- [ ] rust/api/src/worker.rs:559 — La cancelación mata al lector PDF pero el hilo sigue dentro del OCR síncrono del padre. Tesseract puede esperar hasta 180 s y el vigilante excluye ese tiempo. Propagar la cancelación al motor y comprobar que un OCR detenido no retenga el lote ni deje procesos vivos.
- [ ] rust/app/src/main.rs:187 — Si current_exe falla, worker.rs:74 devuelve None y api.rs:352 lo interpreta como modo sin aislamiento. Exigir un comando válido en la aplicación y devolver worker_unavailable si no se puede resolver. Simular ese error antes del spawn.

## Privacidad pendiente desde acbf82a

- [ ] backend/anonymizer/redact_pdf.py:337 — Privacidad crítica. Tras reconocer al paciente con OCR forzado, simular que ocr_word_lines devuelve [] produjo cero censuras y pages_hidden=0. Un segundo OCR del PDF recuperó el apellido. Con RuntimeError la página sí quedó tapada. Si una página con texto detectado pierde todas sus cajas, ocultarla y comprobar el resultado en exportación individual y agrupada.
- [ ] rust/pdf/src/redact.rs:462 — El mismo riesgo por inspección. Ok con mapa vacío deja hidden=false incluso si la extracción previa detectó datos. Probar un motor que devuelva Ok(vec![]) y exigir que la página afectada quede oculta.

- [ ] .github/checks/test_export_privacy.py:20 — La prueba importada desde main exige una excepción incluso si se oculta toda la página. Aceptar también una página totalmente tapada comprobando los píxeles e informe. Incluir el retorno vacío además de la excepción, tanto en exportación individual como agrupada.

## Corregido en 8e68788 por inspección

- [x] rust/api/src/api.rs:359 — Si el comando está configurado y falla spawn, se reintenta y se devuelve un error sin abrir el PDF en la aplicación.
- [x] rust/api/src/worker.rs:381 — El vigilante puede interrumpir la espera de una tubería sin progreso al cancelar o agotar el tiempo. Hay pruebas de hijos bloqueados en isolation.rs.
