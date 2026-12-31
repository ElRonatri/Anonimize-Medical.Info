# Semáforo de revisión de privacidad

Antes de copiar o exportar, cada documento muestra un estado. Lo calcula el backend con el mismo
verificador independiente que revisa el archivo final (`docs/verificacion-independiente.md`).
Python (`backend/anonymizer/review.py`) y Rust (`rust/core/src/review.rs`) siguen las mismas reglas.

| Estado | Cuándo | Copiar / exportar |
|---|---|---|
| Verde | Sin alertas y todas las páginas verificadas | Permitido. **No es una garantía**: las reglas pueden no reconocer un dato |
| Amarillo | Alertas ambiguas pendientes (p. ej. un RUT sin formato, un nombre sin contexto) | Bloqueado hasta resolver cada alerta |
| Rojo | Dato personal casi seguro visible | Bloqueado |
| Gris | Páginas sin verificar: OCR fallido o sin texto, página dañada, escaneo sin OCR | Bloqueado hasta aceptar esas páginas en ese documento |

## Qué ve el usuario

- El estado del documento y un resumen por página: total, sin alertas, por revisar, con riesgo y
  sin verificar.
- Cada alerta con su tipo, su página y una vista previa del fragmento marcado. La vista previa se
  arma en la interfaz con las posiciones que entrega el backend. El backend nunca devuelve ni
  registra el valor.
- Acciones por alerta:
  - **Ocultar**: agrega ese valor a las palabras a censurar. El documento se vuelve a anonimizar.
  - **No es un dato personal: conservar este valor**: agrega solo ese valor a las excepciones de la
    sesión. No se guarda en las preferencias.
- Páginas grises: el botón nombra cuántas páginas acepta y vale solo para ese documento.
- En «todo junto» la aceptación se guarda ligada al documento (`<id>#<página>`), no a su
  posición (`2:3`). El backend (Python y Rust) solo acepta esa forma en la vista agrupada: al
  quitar, agregar o reordenar documentos, la aceptación no pasa a la página de otro documento
  (revisión de Codex `33f557c`). Aceptar más páginas se suma a las ya aceptadas.
- Un punto de color por documento en la lista y un resumen del lote.

No hay una confirmación general que desbloquee todo. Cada decisión es por valor o por página.

## Se vuelve a verificar tras cada cambio

Editar el texto, ocultar o conservar un valor, aceptar páginas o cambiar opciones lanza una nueva
revisión. Mientras tanto el estado es «Verificando…» y copiar y exportar esperan. Si la revisión
falla, el estado es rojo, nunca verde.

## Lo hace cumplir el backend, no solo la interfaz

- Amarillo y rojo: la exportación y el portapapeles ya se detenían (`privacy_review_required`,
  `privacy_check_failed`).
- Gris: `export_document`, `export_to_folder` y `copy_to_clipboard` (cuando recibe el documento)
  devuelven `incomplete_pages` con la lista de páginas. No escriben, no copian y no sobrescriben,
  salvo que el documento traiga `accept_incomplete` con esas páginas.
- Lote: si un documento no está terminado o no está en verde, no se exporta ninguno. La interfaz
  dice cuántos documentos bloquean el lote; no los omite en silencio.

## Pruebas

- `tests/test_review.py`: estados, páginas (Markdown, texto y vista «todo junto»), páginas grises
  por cada causa, bloqueo y aceptación en la API, y error de revisión que nunca da verde.
- `rust/core/src/review.rs` (pruebas unitarias) y `rust/api/tests/guard.rs` (documento gris en la
  API Rust).
- `frontend/e2e/ui.mjs`: verde sin promesa de garantía, nueva revisión tras editar, vista previa,
  copiar bloqueado sin llamar al backend, «conservar» agrega solo ese valor, gris y aceptación por
  página, y lote bloqueado. Control: sin el bloqueo del lote, la prueba falla.

## Limitaciones

- El semáforo depende de reglas. Verde significa «sin alertas detectadas», no «anónimo».
- La vista previa muestra el fragmento en pantalla. Es el mismo texto que ya se ve en el resultado.
- La aceptación de páginas grises y los valores conservados duran solo la sesión.
- No se validó con usuarios ni con documentos clínicos reales. No está validado para uso clínico.
