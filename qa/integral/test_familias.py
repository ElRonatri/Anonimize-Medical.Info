"""Controles independientes del motor, con entradas inventadas."""
from familias import addresses, check, summarize


def test_cases():
    data = list(addresses())
    assert len(data) == len({c[1] for c in data}) == 154
    for _, text, tokens, clinical in data:
        assert check(text, tokens, clinical) == {"visible": list(tokens), "loss": False}
        assert check("", tokens, clinical) == {"visible": [], "loss": True}
        assert check(clinical, tokens, clinical) == {"visible": [], "loss": False}


def test_check():
    assert check("CP=７５０００００\n**Na+**= 139", ["7500000"], "Na+=139") == {
        "visible": ["7500000"], "loss": False}
    assert check("Na=139", [], "Na+=139")["loss"]


def test_counts():
    leak = {"visible": ["Aromos"], "loss": False}
    rows = [dict(family="a", status="green", pre=leak, exports={
        "txt": dict(status="written", **leak), "pdf": dict(status="privacy_check_failed")})]
    counts = summarize(rows)["total"]
    assert counts["written"] == counts["green_visible"] == counts["privacy_check_failed"] == 1


def test_clinical_controls():
    from familias import clinical_cases

    cases = list(clinical_cases())
    assert len(cases) == len({c[1] for c in cases}) == 246
    for _, text, tokens, clinical in cases:
        assert check(text, tokens, clinical) == {"visible": list(tokens), "loss": False}
        assert check(clinical, tokens, clinical) == {"visible": [], "loss": False}
