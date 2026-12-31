"""Notas de un release a partir de CHANGELOG.md y verificación de versión.

Uso:
    python scripts/release_notes.py version             # imprime __version__
    python scripts/release_notes.py check v1.1.0        # el tag coincide con __version__ y el CHANGELOG
    python scripts/release_notes.py notes 1.1.0         # sección del CHANGELOG para esa versión
    python scripts/release_notes.py check-rust          # rust/Cargo.toml coincide con __version__
    python scripts/release_notes.py rust-notes 1.1.0    # notas del release de la versión Rust
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def version() -> str:
    text = (ROOT / "backend" / "anonymizer" / "__init__.py").read_text(encoding="utf-8")
    match = re.search(r'^__version__ = "([^"]+)"', text, re.M)
    if not match:
        raise SystemExit("No se encontró __version__")
    return match.group(1)


def notes(ver: str, changelog: Path = ROOT / "CHANGELOG.md") -> str:
    text = changelog.read_text(encoding="utf-8")
    match = re.search(rf"^## \[{re.escape(ver)}\][^\n]*\n(.*?)(?=^## \[|\Z)", text, re.M | re.S)
    if not match or not match.group(1).strip():
        raise SystemExit(f"CHANGELOG.md no tiene una sección para la versión {ver}")
    return match.group(1).strip() + "\n"


def check(tag: str) -> str:
    ver = version()
    if tag.removeprefix("v") != ver:
        raise SystemExit(f"El tag {tag} no coincide con __version__ = {ver}")
    notes(ver)
    return ver


def rust_version() -> str:
    text = (ROOT / "rust" / "Cargo.toml").read_text(encoding="utf-8")
    match = re.search(r'^\[workspace\.package\][^\[]*?^version = "([^"]+)"', text, re.M | re.S)
    if not match:
        raise SystemExit("No se encontró la versión en rust/Cargo.toml ([workspace.package])")
    return match.group(1)


def check_rust() -> str:
    """La versión Rust se publica con la misma versión que la de Python (y su CHANGELOG)."""
    ver = version()
    if rust_version() != ver:
        raise SystemExit(f"rust/Cargo.toml ({rust_version()}) no coincide con __version__ = {ver}")
    notes(ver)
    return ver


RUST_INTRO = """**Versión Rust + Tauri (experimental).** Misma interfaz y mismo motor de anonimización que la
versión Python {ver}, reescritos en Rust: un ejecutable más liviano que usa WebView2 (incluido en
Windows 10/11). Todo se procesa en el equipo, sin red.

- `windows-rust`: lectura de PDF y TXT, exportaciones y PDF censurado. Usa Tesseract para el OCR
  si está instalado en el equipo.
- `windows-rust-ocr`: además trae RapidOCR (onnxruntime y modelos incluidos, sin descargas).

Experimental: puede tener diferencias con la versión Python (ver `docs/rust-notas.md`). Los
ejecutables no están firmados. No está validada para uso clínico: revisa siempre el resultado
antes de compartirlo.

### Cambios de la versión {ver}

"""


def rust_notes(ver: str, changelog: Path = ROOT / "CHANGELOG.md") -> str:
    return RUST_INTRO.format(ver=ver) + notes(ver, changelog)


def main(argv: list[str]) -> int:
    if not argv:
        print(__doc__)
        return 2
    command, *rest = argv
    if command == "version":
        print(version())
    elif command == "check":
        print(check(rest[0]))
    elif command == "notes":
        sys.stdout.write(notes(rest[0] if rest else version()))
    elif command == "check-rust":
        print(check_rust())
    elif command == "rust-notes":
        sys.stdout.write(rust_notes(rest[0] if rest else version()))
    else:
        print(__doc__)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
