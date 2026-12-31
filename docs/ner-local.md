# Fase 5: NER local (prueba de concepto)

Pregunta: ¿la pasada NER que ya existe (variante `--ner`) reduce las fugas que encontró el
fuzzing de la fase 4 (`docs/fuzzing-privacidad.md`)?

- Modelo: `xx_ent_wiki_sm` (spaCy, MIT, unos 11 MB). Es el mismo de `requirements-ner.txt`.
- Todo es local. No se descarga nada en tiempo de ejecución. No agrega dependencias nuevas.
- Comparación: `python scripts/eval_ner_fuzz.py -n 10000 --workers 4`. Compara reglas solas
  con reglas + NER a umbrales 0,6, 0,8 y 0,9, sobre los mismos 10 000 documentos.
- Sin la variante NER instalada, el script lo informa y termina.

## Resultados: 10 000 documentos sintéticos

| Configuración | Sensibilidad | Precisión | Documentos con fuga | Clínico conservado | Daño clínico | Tiempo* |
|---|---|---|---|---|---|---|
| Reglas | 88,56 % | 98,74 % | 28,81 % | 98,85 % | 563 | 13 s |
| NER 0,6 | 89,29 % | 98,76 % | 26,71 % | 98,85 % | 563 | 43 s |
| **NER 0,8** (por defecto) | 89,24 % | 98,76 % | 26,80 % | 98,85 % | 563 | 43 s |
| NER 0,9 | 89,22 % | 98,75 % | 26,88 % | 98,85 % | 563 | 41 s |

\* 4 procesos. NER tarda unas 3,3 veces más.

Diferencia de NER 0,8 frente a reglas, en puntos de sensibilidad:

- Por categoría: paciente +1,7. Las demás categorías no cambian (NER solo busca nombres).
- Por variación: separador distinto +2,0, valor partido en dos líneas +1,9, sin tildes +0,9,
  espacios +0,7, OCR +0,6.
- **Minúsculas: +0,0.** Es la peor falla de la fase 4 y la NER no la mejora.

## Lo que se corrigió en esta fase

1. **Daño clínico causado por la NER.** Antes de corregirlo, la NER ocultaba «Bloqueo de Rama
   Derecha» y «Maniobra de Valsalva»: 201 valores clínicos más perdidos (764 frente a 563).
   - Primer intento (`0a8f9e7`): agregar `bloqueo`, `rama` y `maniobra` al léxico clínico general.
     **Era una regresión** (revisión de Codex): ese léxico también lo usan las reglas, y «su madre
     renata rama» o «rama flores» quedaban visibles sin NER. Se revirtió.
   - Ahora el filtro vive solo en la pasada NER (`backend/anonymizer/ner.py`): frases
     (`bloqueo de rama`, `maniobra de`) y lateralidad (`derecha`, `izquierda`…), porque el modelo
     también devuelve el trozo «Rama Derecha».
   - Resultado: la NER no pierde ningún valor clínico más que las reglas, y «renata rama» se oculta
     con y sin NER (pruebas en Python y Rust).
   - Si el paciente se apellida «Rama», la propagación del nombre también oculta esa palabra en
     «Bloqueo de Rama Derecha». Es la prioridad de privacidad y se mantiene.
2. **Métrica rota en `scripts/eval_ner.py`.** Daba 21,7 % con y sin NER. Ver la corrección en
   `docs/ner.md`. Ahora: ES 91,7 %, EN 90,0 %.

## Por qué la NER no resuelve las minúsculas

El modelo pequeño depende de las mayúsculas. Ejemplo con el texto en minúsculas «se conversa con
luis ñancupil y su hija bernardita quiroga»:

- «luis ñancupil»: confianza 1,0;
- «bernardita quiroga»: confianza menor a 0,001.

En mayúsculas sostenidas, el modelo devuelve frases enteras como organización. Además, el filtro
exige nombres con mayúscula inicial para evitar falsos positivos. Bajar ese filtro solo con este
modelo no es confiable. Un modelo más grande aumentaría mucho el tamaño (hoy la variante NER pesa
278 MB frente a 73 MB) y hay que instalarlo en el build. Descargarlo después del build está
prohibido.

## Conclusión y recomendación

- Con NER, los documentos con fuga bajan unos 2 puntos (de 28,8 % a 26,8 %). No cambian la
  precisión ni la conservación clínica. Cuesta 3,3 veces más tiempo y unos 200 MB más de
  ejecutable.
- Las fallas grandes de la fase 4 (minúsculas, teléfonos, separador `=`, «Apellido, Nombre»)
  son de las reglas. Corregirlas en las reglas rinde más que la NER.
- Recomendación: mantener la NER como variante opcional y desactivada por defecto, con el umbral
  en 0,8. Mejorar primero las reglas y medir con el mismo fuzzing.

## Pruebas

- `tests/test_ner.py` (corre en el job `test-ner` del CI, que instala la variante):
  - con 300 documentos, la NER sube la sensibilidad y la de pacientes, baja los documentos con
    fuga y no pierde valores clínicos;
  - control: sin el filtro clínico, la métrica detecta el daño clínico.
- Sin la variante NER instalada, esas pruebas se saltan.

## Limitaciones

- Corpus sintético con plantillas escritas a mano. No representa todos los documentos reales.
- Solo se probó `xx_ent_wiki_sm`.
- No es una validación clínica.
