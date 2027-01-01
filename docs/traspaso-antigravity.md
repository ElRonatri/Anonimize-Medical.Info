# Traspaso de Claude (cierre, 2027-01-01)

## Trabajo completado (publicado en GitHub)

| PR | Rama | Último commit | Estado de Codex |
|---|---|---|---|
| #20 Segunda capa de privacidad | `claude/privacy-guard` | `f4e6f21` | NO_FUSIONAR (dirección partida) |
| #21 Semáforo de privacidad | `claude/privacy-review-ui` | `dddc2d3` (incluye #20) | NO_FUSIONAR (dirección partida) |
| #25 README Rust | `claude/readme-rust` | `1729b88` | APROBADO_PARA_FUSION |

- CI de los tres: 10 correctos y 2 omitidos (Windows).
- Corregido en #20/#21, en Python y Rust:
  - registros de cama (todas las columnas y órdenes, códigos CIE-10);
  - listas de nombres;
  - el resto de un nombre junto a un marcador (`marker_residue`);
  - el «·» pegado por el OCR;
  - la copia cruzada con el original.
- Paridad Python/Rust: 2 406 casos, 0 diferencias.
- Nada fusionado. Nada publicado como release.

## Sin publicar (trabajo a medias, sin probar)

- `docs/traspaso-direccion-partida.patch`: se aplica sobre `claude/privacy-guard` (`f4e6f21`).
  - Detector, en Python y Rust: si «Domicilio:» solo tiene el tipo de vía («AV.»), también se oculta la línea siguiente. Con esto, fuzz-01234 ya sale con `[DIRECCION_1]` en Python.
  - Verificador (solo Python): regla `_address_continuation`. **No funciona todavía con Markdown.** `_labeled` corta el valor en `**`, así que «- **Domicilio:** AV.» no llega a la regla.
  - Falta portar la regla del verificador a Rust.
  - Faltan las pruebas con controles: TXT, MD, JSON, DOCX y PDF, y el semáforo en #21.

## Hallazgos de privacidad pendientes (en `.ai/REVIEW.md` de Codex)

1. `guard.py:175`: dirección partida tras «AV.» con un encabezado entre las partes (fuzz-01234). Se entrega en todos los formatos. Es el parche de arriba.
2. `api.py:744` (#21): el semáforo da verde a fuzz-01234.
3. **Nuevo, encontrado al cerrar:** `_labeled` del verificador ignora los valores en Markdown negrita («- **Domicilio:** Los Olmos 1623» no genera hallazgo). Revisar también Rust.
4. `scripts/eval_corpus.py:40`: la medición de direcciones falla si hay un `## ` entre sus partes, así que subestima las fugas.

## Experimentos inconclusos

- A 150 ppp (sint-003, sint-007), el OCR pierde la línea con el nombre en la página 1. La página 2 deja «Pedro Álvarez no presenta…».
  - El semáforo da amarillo y la exportación se detiene.
  - Recomendación: mantener 200 ppp.
  - Codex ya asumió este experimento.

## Recomendaciones para continuar

- Aplicar el parche, corregir el Markdown en `_labeled` (en los dos motores) y añadir regresiones que fallen con el código anterior.
- Después, fusionar #20 en #21, siempre con revisión de Codex del commit exacto.
- Pendiente, en un PR aparte: nombres en prosa sin etiqueta, nombres en minúscula y «Apellido, Nombre».
- Correr solo las pruebas del módulo antes de cada push (ver `CLAUDE.md`).
