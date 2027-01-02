"""Controles chilenos de líneas partidas. Devuelve 1 si hay una fuga o pérdida clínica."""
import json
from collections import Counter
from unittest.mock import patch
from zipfile import ZipFile

import eval_fuzz_exports as exports

CHECKS = [
    ("original", "AV.\nPEDRO DE VALDIVIA 2552, BLOCK 1, PUENTE ALTO", "2552", False),
    ("blanco", "AV.\n\nBRASIL 1234", "1234", False),
    ("parcial", "AV. PEDRO\nDE VALDIVIA 2552, BLOCK 1, PUENTE ALTO", "2552", False),
    ("fraccion", "AV.\nBrasil 1234/5", "1234/5", False),
    ("sufijo", "AV.\nColón 1234-B", "1234-B", False),
    ("calendario", "AV.\n21 de Mayo 987", "Mayo 987", False),
    ("departamento", "AV.\nLos Aromos 1234\nDepto 503, Providencia", "Depto 503", False),
    ("diagnostico", "AV.\nDiagnóstico: Neumonía", "Neumonía", True),
    ("farmaco", "AV.\nAtorvastatina 20 mg en la noche", "Atorvastatina 20 mg", True),
    ("presion", "AV.\nPA 120/80 mmHg", "120/80", True),
    ("lab", "AV.\nGlucosa 92 mg/dL", "Glucosa 92", True),
]


def audit(name, fragment, token, clinical):
    reader = exports.read_export
    statuses = {}

    def inspect(path, fmt):
        text = reader(path, fmt)
        found = token.casefold() in text.casefold()
        if not clinical:
            if fmt == "docx":
                with ZipFile(path) as archive:
                    found |= any(token.encode() in archive.read(n) for n in archive.namelist() if n.endswith(".xml"))
            elif fmt == "pdf":
                import pypdfium2

                pdf = pypdfium2.PdfDocument(path.read_bytes())
                try:
                    found |= any(token in v for v in pdf.get_metadata_dict().values())
                finally:
                    pdf.close()
            elif fmt == "json":
                found |= token in path.read_text(encoding="utf-8")
        statuses[fmt] = "ok" if found == clinical else ("clinical_loss" if clinical else "leak")
        return text

    case = {"id": name, "pages": ["DOMICILIO : " + fragment], "spans": []}
    with patch.object(exports, "read_export", inspect):
        counts = exports.chunk([case])
    for fmt, _, status in counts:
        statuses.setdefault(fmt, status)
    return statuses


if __name__ == "__main__":
    results = {case[0]: audit(*case) for case in CHECKS}
    print(json.dumps(results, indent=2))
    totals = Counter(status for row in results.values() for status in row.values())
    print(totals)
    raise SystemExit(bool(totals.keys() - {"ok", "privacy_review_required", "privacy_check_failed"}))
