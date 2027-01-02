# Validación de privacidad con datos sintéticos

**Esto no es una validación clínica.** Todos los documentos son inventados
(`scripts/synth_corpus.py`): nombres comunes combinados al azar y RUT con dígito verificador válido,
también inventados. Los resultados sirven para encontrar fallas y evitar regresiones. No sirven para
estimar el desempeño con documentos reales; para eso hace falta una evaluación con datos
representativos y debidamente autorizados.

## Corpus y métricas

- **Corpus:** 80 casos de cuatro tipos:
  - epicrisis con familiar y términos clínicos con mayúscula («Signo de Murphy», «Paciente Diabético Tipo 2»);
  - informe de laboratorio en tabla, con el encabezado repetido en cada página;
  - listado de turno con varios pacientes;
  - interconsulta en prosa, sin etiquetas y con el nombre repetido en otra página.
- **Comando:** `python scripts/eval_corpus.py` mide, por categoría:
  - sensibilidad;
  - falsos negativos (solo el id del caso y la categoría);
  - precisión;
  - información clínica perdida.
- **Pruebas:** `tests/test_corpus_eval.py` exige umbrales e incluye un control: si la salida fuera el
  texto original, el evaluador marca todos los datos como fuga.

| Categoría | Antes (main `ce1f320`) | Ahora |
|---|---|---|
| ID (RUT) | 100 % | 100 % |
| Teléfono | 80,0 % | 100 % |
| Correo, dirección, nacimiento, ficha | 100 % | 100 % |
| Familiar (PERSON) | 65,0 % | 100 % |
| Paciente | 39,5 % | 99,0 % |
| **Global** | **71,7 %** | **99,6 %** |
| Precisión | 100 % | 100 % |
| Información clínica perdida | — | 0 de 520 |

**Fallas que quedan en texto (2):** el nombre de pila o el apellido del paciente coincide con el del
médico tratante («Dr. Matías Morales»). Los profesionales se conservan por defecto. El nombre
completo del paciente nunca queda visible.

**Cuidado con el sobreajuste:** el corpus y las reglas nuevas se hicieron en la misma rama. Estas
cifras muestran que las fallas encontradas se corrigieron. No predicen el desempeño con documentos
de otros formatos.

## Exportaciones

- **Formatos:** el corpus se exporta por la API a MD, TXT, JSON, DOCX y PDF reconstruido. En cada
  archivo final no queda ningún dato anotado y lo clínico se conserva.
- **Control final:** sigue activo. Si una edición reintroduce un valor ocultado, la exportación se
  bloquea con `privacy_check_failed`.

## OCR degradado

**Método.** `python scripts/eval_ocr_degraded.py --engine tesseract -n 8`:
- dibuja los casos como escaneos sin capa de texto;
- los degrada y los procesa como la aplicación: OCR, anonimización y PDF reconstruido;
- mide por separado:
  - **detección:** el dato sigue en el texto intermedio, es decir, lo que decidió el detector;
  - **exportación:** el dato está en el PDF entregado, releído con PDFium. Un caso bloqueado por el
    control final no entrega archivo: cuenta como bloqueado, no como fuga exportada;
- cuenta también las fugas aproximadas en el PDF: un nombre con un error de OCR.

`tests/test_eval_ocr_degraded.py` comprueba la medición con controles:
- una salida sin censurar cuenta todas las fugas, tanto de detección como de exportación;
- un bloqueo forzado no cuenta como fuga exportada;
- una página vacía y otra leída en parte no exportan datos.

**Resultados.** 8 casos, 14 páginas y 48 datos por degradación. Medición final de esta rama,
después de la revisión 75d131f:

| Degradación | Tesseract: detección | Tesseract: exportado | RapidOCR: detección | RapidOCR: exportado | Páginas sin texto (Tesseract) |
|---|---|---|---|---|---|
| Limpio | 0 | 0 | 0 | 0 | 0 |
| Baja resolución (~50 ppp) | 0 | 0 | 0 | 0 | 0 |
| Inclinado (2–3°) | 2 | 2 | 0 | 0 | 0 |
| Ruido | 2 | 2 | 0 | 0 | 2 |
| Bajo contraste | 0 | 0 | 0 | 0 | 0 |
| Todo junto | 0 | 0 | 0 | 0 | 10 |

Las 4 fugas de Tesseract son del mismo paciente (sint-003): una palabra de contexto mal leída
(«detivo a») y una inclinación que deja el nombre solo en su línea. Siguen como limitación conocida.
La fuga de baja resolución era «AUT: 137755130» y ya se corrigió.

**Evolución.** Las cifras anteriores contaban el texto intermedio:
- con Tesseract se pasó de 13 a 5 fugas en 288 datos, y a 4 tras la revisión 75d131f;
- con RapidOCR, de 4 a 0;
- no hubo exportaciones bloqueadas.

**Fugas aproximadas en el PDF exportado:**
- Tesseract: 1, con ruido;
- RapidOCR: 2 en limpio, 1 inclinado y 2 con bajo contraste.

**Tiempos.** Con Tesseract, 9–30 s por degradación y 270 s con todo junto; con RapidOCR, unos
17 s. Los tiempos se midieron en un contenedor compartido y solo sirven de referencia.

**Correcciones de esta rama.** Un valor rotulado que el OCR deja ilegible ahora se oculta igual:
- un RUT con los grupos separados («14. 029. 171-4») o partido («14.782. 574-3»);
- «RUT,» en lugar de «RUT:»;
- un correo sin arroba o con espacios;
- un nombre con la primera letra en minúscula;
- una etiqueta de nacimiento sin tilde o sin espacio;
- «RUt» por «RUT».

## Nombres tras un contexto de persona (revisión de Codex 75d131f)

La lista cerrada de nombres de pila dejaba visible «su madre renata flores». Se reemplazó por una
regla contextual, la misma en Python (`detector._context_person_name`) y en Rust:

- **Contexto fuerte** (`PERSON_CONTEXT_RE`):
  - parentescos;
  - «acompañado por», «en compañía de», «se informa a», «se conversa con»;
  - «responsable del paciente», «cuidador principal», «contacto de emergencia»;
  - «representante legal», «identificado como», «derivado por», «a cargo de».
- **Nombre:** las palabras que siguen, con mayúscula o sin ella y aunque no estén en ninguna lista
  (extranjeros, compuestos con guion, con tilde, diéresis o ñ). Se saltan artículos y parentescos
  («a su hija, ...»). Hacen falta al menos dos palabras.
- **Fin del nombre:** la primera palabra funcional, un verbo o estado habitual
  (`PERSON_CONTEXT_STOP`), un término clínico de `data/clinical_terms.txt` (sin la sección de
  epónimos), un número o un signo de puntuación.
- **Valores rotulados:** lo mismo se aplica a una etiqueta cuyo valor no tiene forma de nombre
  («Contacto de emergencia: hermano jürgen müller»).

**Controles negativos.** Se conservan, en Python y en Rust:
- «Antecedentes familiares: madre diabetes mellitus tipo 2»;
- «Derivado por dolor torácico»;
- «Acompañado por personal de enfermería»;
- «Madre usuaria de insulina NPH 20 UI»;
- «Abuela materna con enfermedad de Parkinson»;
- «Paciente identificado como portador de marcapasos»;
- «Tía con artritis reumatoide en tratamiento con metotrexato 15 mg».

## RUT deteriorado por el OCR (revisión de Codex 75d131f)

`backend/anonymizer/rut_ocr.py` y su espejo `rust/core/src/rut_ocr.rs` validan el dígito
verificador con módulo 11. Un dígito válido no basta: 1 de cada 11 números lo tiene, así que se
mira también el contexto.

**Con etiqueta.** Vale también una etiqueta deteriorada («AUT», «RU7», «R.U.T», «R U N»,
«Cédula», «C.I.»), en la misma línea o al final de la anterior. Se toleran:
- separadores irregulares y un salto de línea dentro del número;
- hasta 3 confusiones de OCR: O/o/D→0, I/l/|→1, S/s→5, B→8, Z/z→2.

**Sin etiqueta.** Solo se aceptan dígitos reales con forma de RUT: «137755130», «13.775.513 0» o
«13775513 0». Se descarta si sigue una unidad o un porcentaje («mg», «/uL», «copias») o si es parte
de un decimal.

**Normalización Unicode.** Se convierten los dígitos de ancho completo y de otros alfabetos, los
guiones tipográficos y los espacios especiales. Cada carácter tiene una sola lectura, así que no
hay combinaciones que probar.

**Repeticiones y saltos de línea.** La forma normal del RUT se oculta también en el resto del
documento. Si el RUT viene partido entre dos líneas, se oculta cada trozo.

**Pruebas.** `tests/test_rut_ocr.py`:
- el módulo 11 coincide con el validador existente en 3.663 números × 11 dígitos verificadores;
- 13 formas que deben reconocerse;
- 9 controles que no deben reconocerse (números clínicos y conjeturas inseguras).

`test_the_final_pdf_hides_unknown_names_and_damaged_ruts` exporta el PDF, lo relee con PDFium y
comprueba dos cosas: que el original tenía el dato (control) y que la salida ya no lo tiene.

**Equivalencia Python/Rust.** `python scripts/check_engine_parity.py -n 600` compara 1.418 salidas
(80 documentos del corpus, 29 frases y 600 combinaciones aleatorias de contextos, nombres y RUT
con confusiones, en las regiones CL y general). Las 1.418 fueron idénticas.

**Fugas que siguen (limitaciones conocidas):**
- **Un nombre suelto tras un contexto** («su madre renata»): una sola palabra no se oculta.
- **Un nombre seguido de una palabra que también es un término clínico** («su hija rosa tos»,
  «hermano juan asma»): el nombre se corta en ese término y, si queda una sola palabra, no se
  oculta.
- **Un RUT sin etiqueta y con confusiones de OCR** («Valor 1377S513O»): no se reconoce, para no
  inventar RUT en números clínicos.
- **Inclinación que separa la frase en columnas.** «derivo a» queda en una línea y el nombre en
  otra, más abajo.
- **Errores de OCR en la palabra de contexto** («detivo a» en lugar de «derivo a»).
- **Páginas ilegibles.** Con todas las degradaciones juntas, la mayoría de las páginas quedan sin
  texto. El PDF reconstruido muestra un aviso neutro en esas páginas y nunca incluye la imagen; los
  datos de esas páginas no aparecen.

**Recomendación al usuario:** revisar siempre el resultado de un escaneo de mala calidad antes de
compartirlo.

## Cancelación, cierre abrupto y residuos

- **Cancelación (`tests/test_cancel_residue.py`):** cancelar un lote con OCR en curso, con procesos
  en paralelo, no deja el dato centinela en las carpetas temporales ni en la de datos. Un control
  positivo demuestra que la búsqueda lo encontraría.
- **Cierre abrupto y perfil de WebView2:** los cubren las sondas de Windows
  (`build-windows-rust.yml`, `build-windows.yml`).

## Windows (CI)

La variante `rust` ahora:
- prueba el OCR con el Tesseract del sistema, instalado solo en el runner y sin empaquetarlo;
- corre las sondas de una sola copia y de memoria, igual que `rust-ocr`.

**Verificado** en la ejecución manual 52894916660: las dos variantes pasaron todos los pasos.
Resultados en la variante `rust`:
- Tesseract 5.5 del sistema;
- OCR en 2,4 s;
- pico de memoria de 804 MB en modo normal y 540 MB en modo ahorro;
- centinela no encontrado;
- una sola copia abierta.

## Segunda capa (verificación independiente)

Ver `docs/verificacion-independiente.md`: reglas, partes revisadas por formato, resultados con el
corpus y el OCR degradado, y limitaciones.

## Pendiente

- Evaluar con documentos reales autorizados, sin subirlos al repositorio.
- Nombre suelto tras un contexto: por ahora no se oculta; candidato a «revisión necesaria» en el
  semáforo de la fase siguiente.
- Prueba manual de la interfaz en Windows.
