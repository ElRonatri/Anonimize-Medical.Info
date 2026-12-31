ESTADO: NO_FUSIONAR

# PR #20 · e99d13c

Última revisión: e99d13c. Incluye 8c987df del PR #19. El estado inicial corresponde al PR #20.

- [ ] frontend/src/api.js:86 — El botón de copia (App.jsx:382) envía el borrador directamente a navigator.clipboard.writeText si está disponible. En Node con portapapeles simulado y backend.copy configurado para rechazar, copyText("RUT: 13.775.513-0") devolvió true, escribió el RUT y llamó cero veces al backend. El control directo de Python bloqueó ese mismo texto. Canalizar la copia por el backend y probar que no se escriba nada si el control rechaza o falla.
- [ ] backend/api.py:995 — Api._write(target, "txt", "137755130", None) devolvió ok y el TXT conservó el RUT sintético válido pese a verdict=review e ID=1. Exigir resolución previa de la alerta antes de escribir o copiar. Diferenciar las alertas de identidad de los avisos sobre imágenes. Revisar también rust/api/src/api.rs:1410, que por inspección solo frena block. Probar que una alerta pendiente no cree archivos ni sobrescriba los existentes.

Pasaron 53 pruebas locales de test_guard.py. La prueba de interfaz usó un portapapeles simulado.

# PR #19 · 8c987df

ESTADO: APROBADO_PARA_FUSION

Comparación desde e64b2aa. Aprobación exclusiva del PR #19.

- [x] tests/test_corpus_eval.py:228 — Verifiqué con PDFium que el PDF reconstruido oculta «renata Flores» y «renata flores» tras «su madre». Conserva «Su madre presenta diabetes mellitus tipo 2.».
- [x] backend/anonymizer/detector.py:722 — En el PDF final «AUT: 137755130» y «RUT: 13.775.513-O» quedan anonimizados. Se simuló la transcripción OCR con texto sintético en región CL.

Pasaron 99 pruebas locales de corpus, RUT, evaluación OCR y cancelación. En cada PR pasaron 10 checks de CI y se omitieron las dos compilaciones de Windows por configuración.
