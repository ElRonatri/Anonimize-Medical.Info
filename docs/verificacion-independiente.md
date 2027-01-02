# Segunda capa de privacidad: verificación independiente del archivo final

Estado: implementada en Python y en Rust, con paridad comprobada. **No es una validación clínica.**
Los números de este documento salen de datos sintéticos inventados. No demuestran que no haya fugas
con documentos reales.

## Flujo

```
original → extracción / OCR → motor principal → resultado provisional
        → archivo final serializado en memoria → verificación independiente → escribir o bloquear
```

1. El motor principal (`detector.py` / `detector.rs`) anonimiza el documento, igual que antes.
2. El archivo final (TXT, MD, JSON, DOCX o PDF) se genera **en memoria**.
3. `file_guard` extrae todo lo que ese archivo puede mostrar o conservar. `guard` lo revisa con
   reglas propias, sin usar las entidades, diccionarios ni expresiones regulares del motor principal.
4. Se escribe sólo si no hay hallazgos críticos, y siempre con escritura atómica: primero un
   temporal oculto `.nombre.xxxx.partial` en la misma carpeta y luego un renombrado. Ante un error,
   el temporal se borra.

Solo se entrega con veredicto «pass».
- **Bloqueo** (`privacy_check_failed`): un hallazgo crítico, una parte que no se puede revisar o un
  error.
- **Alerta pendiente** (`privacy_review_required`): un hallazgo ambiguo, como un RUT válido sin
  formato o un nombre sin contexto. Tampoco se escribe ni se copia nada, ni se sobrescribe un archivo
  existente, hasta que el usuario resuelva cada alerta: ocultar el dato o conservar ese valor
  concreto con la lista de excepciones. Corrige la revisión de Codex `e99d13c`.
- **Avisos** (`notices`): por ejemplo, las páginas como imagen del modo «apariencia original». No son
  alertas de identidad y no detienen la exportación.

En todos los casos se detiene si la verificación falla, se interrumpe o no puede leer el archivo. La respuesta incluye un informe `guard` sin valores: veredicto, conteos
por categoría y severidad, páginas y partes que no se pudieron revisar.

## Qué revisa el detector independiente (`backend/anonymizer/guard.py`, `rust/core/src/guard.rs`)

| Regla | Severidad | Ejemplo sintético |
|---|---|---|
| Valor tras una etiqueta de identidad que no es un marcador | crítica | `Paciente: Ignatius Okonkwo`, `Domicilio: Los Aromos 1234`, `Ficha clínica: 4471023` |
| Correo (también con espacios o «(at)» del OCR) | crítica | `i.okonkwo44@correo.cl` |
| RUT con módulo 11 válido **y** formato o etiqueta | crítica | `13.775.513-0`, `R.U.T 137755130` |
| Teléfono (forma o contexto de teléfono, 8–13 dígitos, sin unidad clínica) | crítica | `+56 9 8765 4321`, `(2) 2452 9511` |
| Nombre tras un contexto de persona | crítica | `acompañada por su hija renata flores` |
| Contexto deformado por el OCR (distancia de edición 1) | crítica | `detivo a Pedro Álvarez Díaz` |
| Tratamiento + apellido | crítica | `El Sr. Okonkwo evoluciona…` |
| Secuencia con mayúsculas junto a un RUT o tras «la paciente» | crítica | `Cama 3: Cristóbal Morales Núñez, RUT …` |
| Palabra del nombre del paciente o familiar **del original** que reaparece | crítica (revisión si está dentro del nombre de un profesional) | `Okonkwo-Prieto` suelto en otra línea |
| Secuencia de 2–4 palabras con mayúscula fuera de su léxico clínico | revisión | `Maniobra de Valsalva` no; `Francisco Silva` sí |
| RUT válido sin formato ni etiqueta / número largo sin contexto | revisión | `137755130` |
| Resto pegado a un marcador: 4 dígitos o más, letras tras un marcador de persona, letras antes de un correo | crítica | `[ID_1]45.678-5`, `[PACIENTE_1]ez`, `juan[EMAIL_1]` |
| Resto pegado a un marcador con 2 o 3 dígitos | revisión | `[TELEFONO_1]-877l` |

Se revisa el texto **tal como se ve**: sin caracteres invisibles (espacio y unión de ancho cero,
guion suave, marcas bidi, BOM), con el ancho completo en ASCII y las tildes compuestas. Un espacio
de ancho cero dentro de «Juan Pérez» ya no esconde el nombre. Esa lectura es propia del
verificador (no usa la del detector). Las posiciones de los hallazgos siguen refiriéndose al texto
recibido. En 10 000 documentos sintéticos, los restos pegados sólo dieron alertas de revisión
(finales de teléfono con ruido del OCR), ninguna en el oráculo de redacción perfecta.

Controles negativos incluidos en las pruebas: diagnósticos, antecedentes familiares, rangos de
referencia (`4.500 - 11.000`), presión arterial, dosis, decimales, códigos CIE-10, signos y escalas
con epónimos, y profesionales («Dra. Carolina Muñoz»).

Un **RUT con dígito verificador válido no basta**: sin formato o etiqueta queda sólo como revisión.

La lista de excepciones del usuario se aplica valor por valor. No existe una confirmación genérica
que desactive la verificación.

## Qué partes del archivo se revisan (`file_guard.py`, `rust/core/src/file_guard.rs`, `rust/pdf/src/inspect.rs`)

- **TXT / MD**: el texto, decodificado en UTF-8 estricto. Si no decodifica, se bloquea.
- **JSON**: el texto y todas las demás cadenas, claves incluidas (metadatos).
- **DOCX**: cuerpo, encabezados, pies, notas, comentarios y propiedades (`docProps`, `customXml`).
  Cualquier parte desconocida bloquea: imágenes, objetos incrustados, macros. En Rust, un zip
  comprimido también bloquea, porque la app no comprime. Cada párrafo se lee como una línea, sin
  los espacios que dejan las etiquetas XML: así un teléfono o una dirección partidos en dos
  párrafos se detienen igual que en TXT. Antes, en 10 000 documentos sintéticos, 35 DOCX pasaban o
  quedaban en revisión con el mismo texto que en TXT se bloqueaba (27 con fuga). Ahora son 0.
- **PDF** (pdfium):
  - Se revisan el texto de cada página, incluida una capa invisible, y los metadatos Info.
  - Bloquean: adjuntos, JavaScript, formularios y anotaciones.
  - Modo reconstruido: una imagen bloquea, porque ese PDF sólo lleva texto.
  - Modo «apariencia original»: las páginas son imágenes ya censuradas y quedan como «revisión»,
    porque aquí no se vuelven a pasar por OCR.
- **Nombre del archivo**: dos palabras no genéricas o 7 dígitos o más bloquean.
- **Portapapeles**: la copia siempre pasa por el backend, que aplica el mismo detector. Si el backend
  tiene portapapeles nativo (Python), copia él. Si no (Tauri), solo aprueba y la interfaz copia ese
  mismo texto. Ante un rechazo o un error no se copia nada. Antes, la interfaz escribía directo con
  `navigator.clipboard` (revisión de Codex `e99d13c`).
- **Lote y «todo junto»**: todos los archivos se generan y se verifican en memoria antes de escribir
  el primero. Si uno no pasa, no se escribe ninguno y la respuesta indica cuál (`failed_index`). Un
  error de escritura deshace los ya escritos.
- **Resultados editados a mano**: se verifican igual. Es justamente el caso en que el motor principal
  no ve lo que el usuario escribió.

## Resultados (datos sintéticos)

Corpus de texto (`scripts/synth_corpus.py`, 300 documentos, 1.800 valores personales):

| Medición | Resultado |
|---|---|
| Control: originales sin censurar con hallazgo crítico sobre el valor | 1.722 / 1.800 (95,7 %) |
| Valores del original sin hallazgo crítico (sí quedan en «revisión» o en el mismo documento bloqueado) | 78, todos `PATIENT` en frases sin etiqueta («Francisco Silva no presenta…») |
| Documentos originales bloqueados | 300 / 300 |
| Salidas correctas bloqueadas (falsos positivos) | 0 / 300 |
| Salidas correctas con alerta pendiente (no se exportan hasta resolverla) | 13 / 300: todas son un médico con el mismo nombre que el paciente («Dr. Luis Flores») |
| Exportaciones TXT/MD/JSON/DOCX del original sin censurar bloqueadas (80 × 4) | 320 / 320 |
| Exportaciones correctas bloqueadas (80 × 4) | 0 / 320 |

Paridad Python ↔ Rust (`scripts/check_guard_parity.py -n 150`): 906 casos (originales y salidas
del corpus, frases y mutaciones aleatorias con semilla fija, nombres de archivo), **0 distintos**.
Control: al desactivar una regla en Python, la comparación marca 64 casos distintos.

OCR degradado (`scripts/eval_ocr_degraded.py -n 8`): 8 casos × 6 degradaciones, 14 páginas y 48
valores por fila, PDF reconstruido. «Exportado» son las fugas exactas en el PDF antes de esta capa.
«Guardia» son los documentos que esta capa bloqueó. «Innec.» son los bloqueados sin fuga exacta ni
aproximada. «Entregado» son las fugas en archivos que sí se habrían entregado.

| Motor | Degradación | Exportado | Aprox. | Guardia | Innec. | Entregado |
|---|---|---|---|---|---|---|
| Tesseract | limpio | 0 | 0 | 0 | 0 | 0 |
| Tesseract | baja resolución¹ | 1 | 0 | 1 | 0 | 0 |
| Tesseract | inclinado | 2 | 0 | 0 | 0 | **2** |
| Tesseract | ruido | 2 | 1 | 2 | 1 | 0 |
| Tesseract | bajo contraste | 0 | 0 | 0 | 0 | 0 |
| Tesseract | todo | 0 | 0 | 0 | 0 | 0 |
| RapidOCR | limpio | 0 | 2 | 0 | 0 | 0 |
| RapidOCR | baja resolución | 0 | 0 | 0 | 0 | 0 |
| RapidOCR | inclinado | 0 | 1 | 2 | 1 | 0 |
| RapidOCR | ruido | 0 | 0 | 0 | 0 | 0 |
| RapidOCR | bajo contraste | 0 | 2 | 1 | 0 | 0 |
| RapidOCR | todo | 0 | 0 | 0 | 0 | 0 |

¹ En esta corrida, 3 páginas de esa fila agotaron el tiempo de Tesseract porque la máquina estaba
ocupada con otras pruebas. Su fuga y su bloqueo dependen de eso: hay que repetir la medición en una
máquina libre.

- Tesseract: las fugas entregadas bajan de 4 a 2. Las dos de «ruido» («detivo a Pedro Álvarez
  Díaz») quedan bloqueadas. Una de ellas era además un teléfono deformado por el OCR
  (`+56962069555` → `156962060555`) que el motor principal no vio.
- **Pendiente:** las 2 de «inclinado» siguen. La inclinación separa el nombre de su contexto
  («derivo a por colecistitis … ⏎ Pedro Álvarez Díaz»), así que sólo queda como alerta pendiente y no se exporta sin resolverla.
- Muestra pequeña (8 casos). No sirve para estimar tasas con intervalos de confianza útiles.

## Limitaciones conocidas

- Es un detector de reglas: un nombre sin etiqueta, sin contexto y fuera del original («Constanza
  tolera la dieta») sólo produce una alerta pendiente. Se resuelve valor por valor, nunca con una
  confirmación genérica. La interfaz para revisar y resolver cada alerta es la fase siguiente; hasta
  entonces, la vía es editar el texto o usar la lista de excepciones.
- Con el modo «apariencia original», el texto que queda dentro de la imagen de la página no se
  relee aquí. Ese modo ya tiene su propio control (`unlocated`) y se informa como «revisión».
- pdfium no expone los metadatos XMP. Los PDF que genera la app no los incluyen.
- El cruce con el original sólo usa los nombres que el propio verificador encuentra en él (por
  etiqueta o contexto). No correlaciona documentos distintos: cada uno se verifica con su original,
  y el «todo junto» con los originales de su grupo.
- Una sola regla de OCR tolerante (distancia 1 sobre palabras de contexto de seis letras o más). Otros
  errores de OCR siguen dependiendo de la «revisión».

## Lista de excepciones: solo valores completos

Revisión de Codex `9d94502`. Antes, una coincidencia parcial en cualquier dirección quitaba la alerta:
«775» autorizaba el RUT 13.775.513-0, y «org» autorizaba un correo.

Ahora un hallazgo se conserva solo si cae entero dentro de una aparición, en el texto, del valor
conservado:
- Un identificador (solo dígitos, separadores y quizá una K final) se compara por la secuencia
  completa de dígitos, con o sin puntos, guiones o espacios. «775» o «1377551300» no autorizan
  137755130.
- Cualquier otro valor se compara completo, letras incluidas (revisión de Codex `f627fa0`).
  «REF137755130», «137755130@example.org» o «Ficha 137755130» no autorizan el RUT 13.775.513-0.
- Con palabras se comparan las palabras completas en orden, sin tildes ni mayúsculas.
- Conservar «Ignacio Vadremkuz Lefebre» cubre sus palabras solo dentro de ese nombre. «Vadremkuz»
  suelto en otra frase sigue alertando.

Igual en Python y Rust. La prueba de paridad incluye excepciones parciales y alfanuméricas.

## Nombres en la entrega de turno

Revisión de Codex (caso `fuzz-00053` del PR #22). En «Cama 3: agustina castro pérez, RUT
[RUN_CL_3]. Dg: …» el motor ocultaba el RUT y dejaba el nombre en minúsculas, y el verificador no
lo veía.

Regla `bed_line` (crítica), **por registro** (revisión de Codex `b725596`; antes dependía de un RUT
después del nombre):

- En cada «Cama N», «Box N», «Pieza N» o «Camilla N», el primer campo es el nombre del paciente,
  con o sin mayúsculas y **con o sin RUT** después.
- Reconoce viñetas, numeración, negritas y columnas de tabla («- Cama 1:», «**Cama 1:**»,
  «| Cama 1 | nombre | RUT … |»), y un salto de línea tras los dos puntos.
- El campo termina en un signo («,», «;», «·», «|», «.», «:»…), en un fin de línea o en un campo
  clínico («Dg:», «Diagnóstico», «Motivo»…). «Cama», «RUT» y «Dg» nunca son parte del nombre, así
  que no se unen camas ni campos distintos.
- Una fila sin nombre no alerta: «Cama 3: Neumonía…», «Cama 2: libre», «Cama 4:» seguido de «Dg:»,
  o «paciente estable». Se descarta el campo si su primera palabra, o todas, es común, un estado de
  la cama o un término del léxico clínico de las reglas (sin epónimos).
- El hallazgo cubre solo el nombre. La exportación se bloquea y no se escribe nada.

Reglas `record_name` (crítica) y `record_list` (a revisar), **por estructura del registro** y no
por separador (segunda revisión de Codex sobre `b725596`):

- Cada línea se corta en campos por cualquier signo, ASCII o Unicode («,», «;», «·», «•», «—», «：»,
  «|»), un tabulador, dos o más espacios o una palabra de campo («RUT», «Dg»…). El primer campo de
  palabras (2 a 6) es el nombre si la línea:
  1. tiene una clave de registro y un número: «Cama», «Box», «Pieza», «Camilla», «Hab.»,
     «Cubículo», «Cupo» y, con «:» o «-», «Paciente 2» o «Sala 1». También con OCR («Carna l») y
     a mitad de línea tras «.», «;» o «|» (varias camas en un párrafo). Si «Cama 1:» queda sola en
     su línea, el registro sigue en la próxima línea con texto;
  2. o tiene un identificador: «RUT», «RUN», un número con dígito verificador o su marcador
     («[RUN_CL_1]»). Cubre filas sin cama y tablas con encabezado («| 1 | nombre | RUT | Dg |»);
  3. o, sin clave ni identificador, forma una lista: dos o más líneas seguidas «nombre —
     diagnóstico» (o el mismo patrón tres veces en un párrafo). Es una alerta **a revisar**: el
     semáforo queda amarillo y la exportación espera la revisión.
- Se descarta el campo si empieza con una palabra común, un estado de la cama («libre», «estable»)
  o un término del léxico clínico. Así «Cama 3: Neumonía…», «Cama 39.» al final de una frase o
  «Fiebre persistente — Neumonía grave» no alertan.
- En el DOCX, cada fila de tabla se lee como una línea con sus celdas separadas por «|», para ver el
  registro completo y no celdas sueltas.
- La edad y el sexo antes del nombre se saltan, en su propio campo («54 años, nombre»,
  «F 54 años | nombre») o en el mismo («54 años nombre», «M 54a nombre») (revisiones de Codex
  `22b61a4` y `94eaf79`).
- Con el nombre antes de la clave («nombre | Cama 1 | Dg»), se revisa el campo previo si lo separa
  un signo (no un punto: «Dolor abdominal. Cama 3» no alerta).
- Un número escrito como letra por OCR («Carna l:») exige un signo de campo detrás; así «Camila»
  no se lee como «Cama 1».
- Hasta dos diagnósticos antes del nombre dentro del mismo registro se saltan («Cama 1 |
  Colecistitis aguda | nombre»). El registro no se mezcla con otro: el segmento termina en la cama
  siguiente. Tras un diagnóstico el campo se exige más estricto (ninguna palabra común, clínica ni
  de estado), para que «hemodinamia estable» no alerte. El salto sólo se hace en registros de cama:
  en una línea con RUT sin cama («Médico tratante: Dr. … RUT …») no se salta nada, y un título
  («Dr.», «Sra.») detiene la búsqueda, porque los nombres de profesionales los revisan sus reglas.
- En un registro de cama se revisan **todos** sus campos, sin límite: diagnósticos escritos o
  codificados («J18.9 | I10 | E11.9 | N18.3»), puntajes («Barthel 85»), marcadores o números no
  detienen la búsqueda (revisiones de Codex `2b7dac9` y `b4d8eb2`). El registro termina en la cama
  siguiente.
- **Resto de un nombre junto a un marcador** (`marker_residue`, crítico): palabras con mayúscula
  entre un marcador de persona y un identificador («[PACIENTE_1] Núñez· RUT …»). Aparece cuando el
  OCR pega un signo al apellido y la detección corta el nombre. La detección también separa ahora
  «·», «•» y «|» pegados a una palabra (revisión de Codex `4f6731d`, RapidOCR a 200 ppp).
- Revisión propia de Claude sobre `f4e6f21` (no sustituye la de Codex):
  - Valores rotulados en negrita de Markdown («- **Domicilio:** …», «**Nombre**: …») se revisan.
  - El valor se corta en el campo siguiente sólo en una etiqueta conocida o en la palabra justo
    antes de «:» («Los Aromos 1234 Comuna: Ñuñoa» → «Los Aromos 1234»).
  - «Domicilio: Av.» sigue en la línea siguiente, aunque haya un encabezado entre ambas
    (fuzz-01234); también en la detección.
  - Se cruzan apellidos cortos del original («Paz», «Gil»).
  - Títulos clínicos («Signos Vitales», «Plan Terapéutico») no se marcan como nombres.
  - Nombre de archivo: fechas («_2027-01-15») y palabras clínicas no bloquean.
  - Rust: una regla que no se puede evaluar (límite de retrocesos) da `guard_error` y bloquea.
  - Portapapeles: si pyperclip no tiene portapapeles del sistema, la interfaz copia el texto ya
    aprobado.
  - 10 000 documentos: TXT con fuga 407 → 376; limpios entregados 4 581 → 4 838, ninguno
    bloqueado. Oráculo 2 000: 0 bloqueados, en revisión 640 → 572.
- Dirección partida (revisión de Codex `9291a09`): si el valor de «Domicilio» no tiene número, se
  mira la siguiente línea con texto (hasta dos líneas en blanco). Con número («BRASIL 1234», «DE
  VALDIVIA 2552, …») es crítica y la detección la oculta; sólo con palabras («PEDRO DE VALDIVIA»),
  a revisar. Nunca otro campo («Diagnóstico: …») ni un valor clínico con unidad o fracción
  («Glucosa 92 mg/dL», «PA 120/80 mmHg», «20 mg»), que se conservan.
- Un campo que termina en una etiqueta («Nombre», «epicrisis pcte», «datos del paciente») se toma
  como etiqueta del campo siguiente, también en líneas con RUT sin cama.
- Limitación conocida: en un registro de cama, texto libre que no está en el léxico («régimen
  liviano», «hemodinamia estable» tras un código) puede tomarse como nombre y bloquear. Se prefiere
  la falsa alarma a la fuga; en 2 000 documentos limpios no ocurrió. Probadas las 24 permutaciones de cama,
  nombre, diagnóstico y edad (revisión de Codex `4b70ee3`).
- **Cruce con el original.** Los nombres que estas reglas encuentran en las filas del documento
  original se buscan también en la salida, palabra por palabra. Así se detecta una lista corta
  («nombre — diagnóstico» en dos filas) aunque la salida la una en un párrafo y pierda la
  separación. Con clave o identificador en el original es crítico; con sólo la forma de lista,
  a revisar. Este cruce se hace antes de las listas a revisar, para que un nombre crítico
  no quede tapado por una alerta a revisar sobre el mismo texto (el TXT rehace las líneas y el
  texto en pantalla puede estar unido en un párrafo: los dos deben bloquear). El portapapeles hace el mismo cruce: la interfaz envía el documento copiado.

Matriz verificada (28 estructuras × TXT, Markdown, JSON, DOCX, texto de PDF y portapapeles, región
CL, sin NER, sin edición ni excepciones): 0 salidas con nombres. Sin la regla, 14 de las 22
estructuras entregaban los nombres. En 2 000 documentos limpios (oráculo) la regla no alerta
ninguno. Paridad Python/Rust: 2 406 casos, 0 distintos.

Pruebas de punta a punta (procesar, exportar y releer) en Python y Rust, con todas las
disposiciones que encontró Codex y filas sin nombre como control. En 10 000 documentos sintéticos,
los TXT con fuga bajan de 654 a 407 y ningún documento limpio queda bloqueado.

Limitación: el motor de anonimización sigue sin ocultar esos nombres. El verificador evita que se
entreguen; corregirlo en el motor queda para el PR de mejoras de reglas.
