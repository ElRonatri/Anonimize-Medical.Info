# Fuzzing de privacidad: 10 000 documentos sintéticos

Mide cuánto oculta el motor ante variaciones del texto y dónde falla. Todos los datos son
inventados. No se usó ningún documento real.

- Generador: `scripts/fuzz_corpus.py`. Cada dato personal queda anotado con su posición exacta.
- Métricas: `scripts/eval_fuzz.py`.
- Prueba rápida en cada PR: `tests/test_fuzz_metrics.py`, 500 casos, unos 3 s.
- Batería completa, a mano: `python scripts/eval_fuzz.py -n 10000 --workers 4 --json m.json`
  (unos 15 s con 4 procesos).

## Qué genera

- 5 plantillas: ficha con etiquetas, interconsulta en prosa, tabla de laboratorio, entrega de
  turno con varios pacientes y receta.
- 8 categorías: paciente, otra persona, RUT, teléfono, correo, dirección, fecha de nacimiento y
  ficha clínica.
- 7 variaciones, combinadas al azar en cada caso (18 % cada una):
  - mayúsculas;
  - minúsculas;
  - sin tildes;
  - otros separadores de etiqueta (`=`, `-`, tabulador);
  - ruido de OCR (0→O, 1→l, 5→S, m→rn);
  - espacios extra;
  - valor partido en dos líneas.
- Trampas que deben conservarse: epónimos, instituciones, resultados, rangos, dosis, fechas de
  atención y números largos que no son datos (lote, N° de orden, código FONASA).
- El médico tratante se anota como neutral: se conserva por defecto y no cuenta como error. Nunca
  comparte nombre con el paciente, para no inflar las fugas.

## Métricas

- **Detección, por posición:**
  - VP: el dato quedó oculto entero.
  - Parcial: quedó oculta solo una parte. Cuenta como omisión.
  - FN: el dato no se tocó.
  - FP: se ocultó algo que no era un dato anotado.
  - Sensibilidad, con intervalo de Wilson al 95 %.
  - Precisión, por tramo y por carácter.
  - F1 y F2. F2 pesa más la sensibilidad.
- **De punta a punta:**
  - Fuga: el dato sigue en la salida final. En nombres basta una palabra visible: «[PACIENTE_1],
    Paula» es una fuga.
  - Documentos con alguna fuga y valores clínicos conservados.
  - Si está la segunda capa (PR #20), cuántos documentos con fuga detiene.

### Controles

Demuestran que la métrica detectaría un problema:

| Motor de control | Sensibilidad | Precisión por carácter | Documentos con fuga | Clínico conservado |
|---|---|---|---|---|
| `identity` (no oculta nada) | 0 % | — | 100 % | 100 % |
| `everything` (oculta todo) | 100 % | 27 % | 0 % | 0 % |
| `oracle` (oculta lo anotado) | 100 % | 100 % | 0 % | 100 % |

## Resultados: motor actual (`main`), 10 000 casos

| Métrica | Valor |
|---|---|
| Sensibilidad | 88,6 % [88,3–88,8] |
| Precisión por tramo / por carácter | 98,7 % / 99,4 % |
| F1 / F2 | 0,934 / 0,904 |
| Documentos con alguna fuga | 2 881 (28,8 %) |
| Valores clínicos conservados | 98,9 % (se pierden «N° de orden …» y «Código FONASA …») |

| Categoría | Sensibilidad | Fugas |
|---|---|---|
| Correo, otra persona, ficha clínica | 100 % | 0–7 |
| RUT | 97,5 % (el resto, parcial: queda el dígito verificador separado) | 0 |
| Fecha de nacimiento | 97,2 % | 56 |
| Dirección | 87,2 % (parciales) | 123 |
| Teléfono | 80,9 % | 697 |
| Paciente | 79,6 % | 4 082 |

| Variación | Sensibilidad |
|---|---|
| Sin variaciones | 96,5 % |
| Mayúsculas | 92,9 % |
| Espacios extra | 89,0 % |
| Sin tildes | 88,3 % |
| Separadores distintos | 83,3 % |
| Ruido de OCR | 83,3 % |
| Valor en dos líneas | 82,8 % |
| **Minúsculas** | **66,0 %** |

### Con la segunda capa (rama del PR #21, que incluye #20)

Dos cifras distintas (revisión de Codex `4ee02d7`):

- **Estimación sobre el texto:** `guard.scan` sobre la salida, sin escribir archivos.
- **Entrega verificada:** el TXT se escribe con `Api._write`, la misma vía de la aplicación, en una
  carpeta temporal que se borra. Se relee y se buscan las fugas en el archivo.

| Documentos con fuga (2 881) | Cantidad |
|---|---|
| Bloqueados (`privacy_check_failed`, hallazgo crítico) | 1 525 |
| Detenidos por alerta pendiente (`privacy_review_required`) | 702 |
| Errores del verificador | 0 |
| **TXT escritos y releídos con fuga** | **654 (6,5 % del total)** |

La estimación sobre el texto da la misma cifra (654).

| Documentos limpios (7 119) | Cantidad |
|---|---|
| Escritos | 4 581 |
| Detenidos por alerta pendiente | 2 538 (36 %) |
| Bloqueados | 0 |

- Antes de la regla `bed_line` (entrega de turno), los TXT con fuga eran 972.
- Las alertas en documentos limpios vienen casi todas de un profesional que se conserva
  («Validado por | Constanza Yáñez») y de números largos («Lote 202405123»).
- Esa medición inicial solo verificó TXT.

## Segunda capa en cinco formatos

Prueba de Python en el PR #21 (`4f6731d`, incluye #20). Los datos anteriores
sobre TXT son históricos. Esta medición usa los mismos 10.000 documentos por
formato, semilla 20270101, CL, sin NER y sin aceptar alertas. No incluye
la corrección de celulares de la rama `codex/telefono-cl`.

```bash
python scripts/eval_fuzz_exports.py -n 10000 --workers 4 > entregas.json
```

Cada intento parte del documento sintético en memoria. TXT, MD, JSON y DOCX
pasan por `Api._write` sin metadatos opcionales, como en el control TXT anterior.
PDF pasa por `rebuild_pdf`, `Api._guard_pdf` y `Api._commit`. Se relee el
archivo temporal entregado antes de borrarlo. Se evalúan el texto UTF-8, el
campo `text` decodificado en JSON, los párrafos del cuerpo de Word (incluidas
tablas) y el texto que extrae PDFium. Se usa el mismo criterio de fuga por
anotación de `eval_fuzz.leaks`, incluidos nombres parciales.

El grupo de cada fila depende de si ya había una fuga detectable en el texto
antes de exportar. Las columnas son excluyentes. «Revisión» significa que una
alerta pendiente impidió la entrega. «Bloqueo» corresponde a
`privacy_check_failed`. Se distingue el rechazo previo de la reconstrucción
del PDF. Una salida vacía inesperada o un archivo escrito tras un bloqueo
detienen la prueba.

| Formato | Texto inicial | Bloqueo | Revisión | Rechazo previo | Entregas sin fuga detectada | Entregas con fuga | Otros errores |
|---|---|---:|---:|---:|---:|---:|---:|
| TXT | Con fuga | 2146 | 328 | 0 | 0 | 407 | 0 |
| TXT | Sin fuga detectada | 0 | 2538 | 0 | 4581 | 0 | 0 |
| MD | Con fuga | 2146 | 328 | 0 | 0 | 407 | 0 |
| MD | Sin fuga detectada | 0 | 2538 | 0 | 4581 | 0 | 0 |
| JSON | Con fuga | 2146 | 328 | 0 | 0 | 407 | 0 |
| JSON | Sin fuga detectada | 0 | 2538 | 0 | 4581 | 0 | 0 |
| DOCX | Con fuga | 2176 | 325 | 0 | 7 | 373 | 0 |
| DOCX | Sin fuga detectada | 0 | 2538 | 0 | 4571 | 10 | 0 |
| PDF | Con fuga | 2208 | 282 | 0 | 0 | 391 | 0 |
| PDF | Sin fuga detectada | 0 | 2375 | 0 | 4733 | 11 | 0 |

Se detectaron fugas en 407 de 4.988 entregas de cada formato de texto
(TXT, MD y JSON), 383 de 4.961 DOCX y 402 de 5.135 PDF. Con 10.000 intentos
por formato representan 4,07 %, 3,83 % y 4,02 %, respectivamente.

**Falso negativo reproducido.** En 10 DOCX y 11 PDF se detectaron coincidencias
ausentes de la medición del texto inicial. En `fuzz-01234` la dirección partida
tras «AV.» llega al destinatario en los cinco formatos. El encabezado Markdown
`## ` antes de la calle interrumpe la búsqueda de `eval_corpus.present` en
TXT, MD y el campo de JSON. Quitar solo ese marcador para la comparación
recupera la coincidencia. Word y PDF ya lo quitan al dar formato. Por tanto,
no cabe interpretar la diferencia como una fuga introducida por la conversión
ni usar los recuentos para elegir el formato más seguro. Conviene probar la
dirección partida en la segunda capa y normalizar encabezados en el evaluador.

### Repetición tras las correcciones de Claude (`500a0ac` + este script)

Misma orden, semilla y corpus, sobre el #21 con `588fbe2` (DOCX releído sin los huecos de las
etiquetas XML) y `70630ac` (texto tal como se ve y restos pegados a un marcador). Las cifras de
arriba, de Codex, no se modifican.

| Formato | Entregas con fuga (antes, `4f6731d`) | Entregas con fuga (ahora) | Limpios bloqueados | Limpios en revisión |
|---|---:|---:|---:|---:|
| TXT / MD / JSON | 407 | 375 | 0 | 2343 |
| DOCX | 383 | 373 | 0 | 2324 |
| PDF reconstruido | 402 | 377 | 0 | 2343 |

- DOCX ya no deja pasar lo que TXT bloquea: antes, 35 DOCX pasaban o quedaban en revisión con un
  texto que en TXT se bloqueaba (27 con fuga).
- Quedan 3 DOCX «con fuga en el texto» que se entregan sin fuga detectada al releerlos: el
  evaluador lee párrafos sin los signos de Markdown. No es una fuga nueva.
- La mayoría de las fugas que quedan son direcciones y nombres que ningún detector ve todavía.

No sumar los formatos como pacientes distintos. Cada documento se procesa
cinco veces. La medición no cubre archivos originales escaneados, OCR,
metadatos, PDF de apariencia original, aceptación manual ni la interfaz.
«Sin fuga detectada» se limita a los valores y fragmentos que reconoce el
evaluador en este corpus sintético.

## Fallas principales encontradas

Ordenadas por impacto:

1. Nombres en minúsculas, sin etiqueta o tras un contexto («derivo a luis ñancupil»).
2. «Apellido Apellido, Nombre»: se ocultan los apellidos y el nombre queda visible.
3. Teléfonos sin «+» con un bloque de 8 dígitos («56 9 48142336»), y teléfonos con ruido de OCR.
4. Separador `=` en la etiqueta («Nombre= …», «Fecha de nacimiento= …»).
5. Valor partido en dos líneas (nombre, dirección o teléfono «(2)\n2270 6638»).
6. RUT con el dígito verificador separado por espacios («25.050.523 - K»): queda el dígito.

Esta fase solo mide. Las correcciones irán en PR separados, con estas métricas como antes/después.

## Limitaciones

- Plantillas y variaciones escritas a mano: no representan todos los documentos reales.
- La precisión depende de las trampas incluidas. Antes de agregar números largos y frases con
  mayúsculas daba 100 %, lo que sobreestimaba.
- Una fuga se cuenta por anotación. Una palabra compartida (el apellido en la ficha y en la
  evolución) cuenta en ambas.
- No incluye OCR real: el ruido de OCR es simulado. Las pruebas con OCR real siguen en
  `scripts/eval_ocr_degraded.py`, a mano.
- No es una validación clínica.
