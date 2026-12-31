ESTADO: NO_FUSIONAR

# PR #20 · Segunda capa de privacidad

Última revisión: 9d94502 frente a e99d13c.

- [ ] backend/anonymizer/guard.py:355 — Una coincidencia parcial en cualquier dirección suprime incluso alertas críticas. Con texto sintético «RUT: 13.775.513-0» y whitelist=["775"], Api._write(target, "txt", texto, None, opciones) sobrescribió el TXT con el RUT íntegro y copy_to_clipboard aprobó la copia sin portapapeles nativo. Sin excepción se bloquean ambas salidas. También se permite «Correo: paciente@example.org» con ["org"] y «137755130» con ["1377551300"]. Comparar el valor completo normalizado por categoría y probar ambas direcciones de coincidencia parcial en texto editado, archivo final y copia. Mantener intacto el destino al rechazar.
- [ ] rust/core/src/guard.rs:671 — Por inspección, el filtro usa la misma comparación parcial bidireccional. Corregir en paralelo y añadir regresiones equivalentes para que una excepción no autorice otros identificadores.
- [x] frontend/src/api.js:86 — Con portapapeles simulado, el rechazo y la respuesta sin aprobación no escribieron nada. Solo una aprobación explícita permitió la copia web.
- [x] backend/api.py:1006 — Sin excepciones, el RUT sin formato 137755130 requiere revisión. La prueba conservó el TXT previo y denegó la copia.

Pasaron 126 pruebas locales de guard y corpus. Ambos PR tienen 10 checks exitosos y dos builds de Windows omitidas. La reproducción fue en Python y Node.

# PR #19 · 8c987df

ESTADO: APROBADO_PARA_FUSION

Sin commits nuevos. Se mantiene la aprobación exclusiva del PR #19.
