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
- cuenta las fugas exactas (el dato tal cual en el resultado) y las aproximadas (un nombre con un
  error de OCR).

**Resultados.** Tesseract 5, 8 casos y 14 páginas; 48 datos por degradación:

| Degradación | Fugas antes | Fugas ahora | Páginas sin texto | Tiempo |
|---|---|---|---|---|
| Limpio | 0 | 0 | 0 | 9 s |
| Baja resolución (~50 ppp) | 4 | 2 | 0 | 9 s |
| Inclinado (2–3°) | 2 | 2 | 0 | 8 s |
| Ruido | 7 | 2 | 2 | 17 s |
| Bajo contraste | 0 | 0 | 0 | 9 s |
| Todo junto | 0 | 0 | 10 | 290 s |

**RapidOCR.** Mismos casos (`--engine rapidocr`), después de las correcciones:

| Degradación | Fugas | Fugas aproximadas | Páginas sin texto | Tiempo |
|---|---|---|---|---|
| Limpio | 0 | 2 | 0 | 24 s |
| Baja resolución | 0 | 0 | 0 | 18 s |
| Inclinado | 0 | 1 | 0 | 17 s |
| Ruido | 1 → 0 | 0 | 0 | 17 s |
| Bajo contraste | 1 → 0 | 2 | 0 | 17 s |
| Todo junto | 2 → 1 | 0 | 0 | 17 s |

- **Fugas corregidas:** dos fechas de nacimiento con la etiqueta mal leída («nacímiento»,
  «denacimiento») y un «RUt».
- **Fuga que queda:** el familiar en minúscula («su madre isabel Flores»).
- **Fugas aproximadas:** el nombre aparece con un error de OCR, por ejemplo una letra cambiada.

**Correcciones de esta rama.** Un valor rotulado que el OCR deja ilegible ahora se oculta igual:
- un RUT con los grupos separados («14. 029. 171-4») o partido («14.782. 574-3»);
- «RUT,» en lugar de «RUT:»;
- un correo sin arroba o con espacios;
- un nombre con la primera letra en minúscula;
- una etiqueta de nacimiento sin tilde o sin espacio;
- «RUt» por «RUT».

**Fugas que siguen (limitaciones conocidas):**
- **Etiqueta mal leída y RUT sin separadores** («AUT: 137755130»). Sin etiqueta y sin guion, el
  número no se reconoce como RUT.
- **Familiar en minúscula** («su madre isabel Flores»). Las reglas sin etiqueta exigen mayúscula
  inicial.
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

**Pendiente:** este cambio solo se verifica al ejecutar el workflow en Windows.

## Pendiente

- Evaluar con documentos reales autorizados, sin subirlos al repositorio.
- RUT sin separadores ni etiqueta: requiere decidir cuántos falsos positivos se aceptan.
- Prueba manual de la interfaz en Windows.
