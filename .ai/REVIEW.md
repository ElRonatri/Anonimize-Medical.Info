ESTADO: NO_FUSIONAR

# PR #19 · claude/privacy-validation

Última revisión: e64b2aa frente a 7813160.

- [x] scripts/eval_ocr_degraded.py:124 — El evaluador relee el PDF con PDFium y separa detección, fugas exportadas y bloqueos. Pasaron las regresiones de bloqueo.
- [x] backend/anonymizer/detector.py:598 — En el PDF reconstruido, «isabel Flores» e «isabel flores» se sustituyen por [PERSONA_1].
- [ ] backend/anonymizer/detector.py:598 — La lista cerrada deja visible «Acude con su madre renata Flores para control de salud.» y también «renata flores». El control «Renata Flores» se oculta. Rust aplica el mismo filtro en rust/core/src/detector.rs:427 según inspección. Añadir detección contextual o exigir revisión cuando el nombre sea incierto. Probar nombres fuera de la lista y frases clínicas en ambos motores.
- [ ] backend/anonymizer/rules.py:286 — «AUT: 137755130» llega íntegro al PDF. El validador acepta 13.775.513-0 y el control «RUT: 137755130» se oculta. Para etiquetas deterioradas en región CL, validar el dígito y ocultar o bloquear para revisión. Incluir controles con números clínicos y verificar el archivo final.

Reproducción local en Python con PDF sintético de texto, región CL, OCR desactivado y relectura del PDF reconstruido con PDFium. Se simuló la transcripción defectuosa. Ambas limitaciones ya figuran en docs/validacion-privacidad.md:100.

Pasaron 46 pruebas locales de corpus, cancelación y evaluación OCR. Nueve checks activos exitosos y pruebas doradas de Rust en curso al revisar.
