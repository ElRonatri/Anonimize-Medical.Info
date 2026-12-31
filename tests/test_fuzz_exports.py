"""Controles de la medición de entrega, con texto sintético."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))

from eval_fuzz_exports import FORMATS, chunk, read_export  # noqa: E402


def test_export_counts_include_visible_annotation_and_clean_control():
    # Un término clínico deliberadamente anotado como nombre debe seguir visible.
    annotation = {"page": 1, "start": 0, "end": 6, "category": "PATIENT"}
    cases = [{"id": str(i), "pages": ["Asma en control."], "spans": spans}
             for i, spans in enumerate(([annotation], []))]
    counts = chunk(cases)
    for fmt in FORMATS:
        assert counts[fmt, "leaked", "written_leak"] == 1
        assert counts[fmt, "clean", "written_clean"] == 1


def test_blocked_is_not_counted_as_clean(monkeypatch):
    case = {"id": "control", "pages": ["Asma en control."], "spans": []}
    for verdict, error in (("block", "privacy_check_failed"), ("review", "privacy_review_required")):
        monkeypatch.setattr("api.verify_output", lambda *a, v=verdict, **kw: {"verdict": v})
        counts = chunk([case])
        assert sum(counts.values()) == len(FORMATS)
        for fmt in FORMATS:
            assert counts[fmt, "clean", error] == 1


def test_read_visible_text(tmp_path):
    from docx import Document

    doc = Document()
    doc.add_paragraph("Uno")
    doc.add_paragraph("Dos")
    doc.save(tmp_path / "test.docx")
    assert read_export(tmp_path / "test.docx", "docx") == "Uno\nDos"
    target = tmp_path / "test.json"
    target.write_text(r'{"text":"R\u00edos\nDos"}', encoding="utf-8")
    assert read_export(target, "json") == "Ríos\nDos"
