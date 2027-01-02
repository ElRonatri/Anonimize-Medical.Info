"""Controles del evaluador sin descargar corpus ni modelos."""
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from benchmark_meddocan import corpus, score  # noqa: E402

DOCS = [("Ána 23 Chile", [("NAME", 0, 3), ("AGE", 4, 6), ("PLACE", 7, 12)])]


def test_exact_and_character_coverage():
    result = score(DOCS, [[(0, 3), (4, 6), (7, 12)]])
    assert result["exact"]["f2"] == result["characters"]["precision"] == 1
    assert result["incomplete"] == 0
    assert score(DOCS, [[]])["coverage"]["miss"] == 3


def test_partial_overlapping_and_overmasking():
    result = score(DOCS, [[(0, 2), (1, 3), (4, 5)]])
    assert result["coverage"] == {"full": 1, "partial": 1, "miss": 1}
    assert result["exact"]["recall"] == 0
    assert result["characters"]["recall"] == 0.4
    assert result["incomplete"] == 1
    result = score(DOCS, [[(0, 12)]])
    assert result["characters"]["precision"] < 1
    assert result["exact"]["precision"] == 0


def test_invalid_data_fails_closed(tmp_path):
    with pytest.raises(ValueError):
        list(corpus(tmp_path, "dev"))
    for invalid in ([], [[(0, 13)]], [[(-1, 1)]], [[(2, 2)]], [[], []]):
        with pytest.raises(ValueError):
            score(DOCS, invalid)
