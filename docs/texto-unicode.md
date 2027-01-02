# Caracteres invisibles, ancho completo y tildes separadas

Texto copiado de la web, de Word o de un PDF puede traer caracteres que no se ven. Para quien lee,
«Ju​an Pé​rez» dice «Juan Pérez». Para una regla, son otras palabras.

## Qué se limpia

`clean_text` (Python `backend/anonymizer/document.py`, Rust `rust/core/src/normalize.rs`):

| Cambio | Caracteres |
|---|---|
| Se quitan | guion suave U+00AD, espacios y uniones de ancho cero U+200B–U+200F, U+2060–U+2064, marcas bidi U+202A–U+202E y U+2066–U+206F, BOM U+FEFF, selectores de variante U+FE00–U+FE0F, U+180B–U+180F y otros rellenos (U+034F, U+061C, U+115F, U+1160, U+17B4, U+17B5, U+3164, U+FFA0) |
| Pasan a ASCII | ancho completo U+FF01–U+FF5E («１２３» → «123») |
| Pasan a espacio | U+3000, separadores de línea y párrafo U+2028 y U+2029 |
| Se componen (NFC) | letra y tilde separadas («e» + U+0301 → «é») |

Se aplica al crear cada bloque del documento (`Block`), en TXT, MD, PDF, OCR y tablas, y al
armar el mapa de caracteres del PDF censurado. Ahí cada carácter visible conserva su caja.

## Resultados

Casos de `tests/test_unicode_clean.py` y `rust/core/tests/unicode_clean.rs` (datos inventados):

| Caso | Antes | Ahora |
|---|---|---|
| RUT con espacio de ancho cero | quedaba «45.678-5» | oculto |
| Nombre en prosa con espacio de ancho cero | nombre completo visible | oculto |
| Nombre con etiqueta y espacio de ancho cero | visible (el verificador bloqueaba) | oculto |
| Nombre con guion suave | visible (el verificador bloqueaba) | oculto |
| Correo con «word joiner» | quedaba «juan» | oculto |
| Nombre con tildes separadas (NFD) | visible (el verificador bloqueaba) | oculto |
| BOM, marcas bidi y ancho completo | ya se ocultaban | sin cambios |

Corpus sintético de 10 000 documentos, que no trae estos caracteres: mismas cifras que antes
(control de que no cambia nada más).

## Límites

- La salida tampoco lleva esos caracteres. Es texto visible igual, sin los invisibles.
- El verificador (PR #20) aún revisa el texto tal cual. Debe revisar también la versión limpia.
- Las letras latinas fuera del español («Ł», «ş», «ễ», «ß») son un caso aparte: se tratan en otro
  cambio.

## Origen

El normalizador de Presidio (MIT), `full_width_and_invisible_chars_normalizer.py`, sirvió de
referencia para la idea. La lista y el código son propios.
