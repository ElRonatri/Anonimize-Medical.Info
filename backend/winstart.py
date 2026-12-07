"""Arranque en Windows: archivos bloqueados por "descargado de internet" y errores legibles.

Al extraer con el Explorador un ZIP descargado de internet, cada archivo hereda la marca
*Mark of the Web* (flujo alternativo ``Zone.Identifier``). .NET Framework se niega entonces a
cargar las DLL de pythonnet y WebView2, y la ventana no abre:

    RuntimeError: Failed to resolve Python.Runtime.Loader.Initialize from ...\\Python.Runtime.dll

Defensas (ver docs/release.md):

1. ``AnonimizeMedical.exe.config`` junto al ejecutable con ``loadFromRemoteSources`` (lo genera el
   .spec): .NET carga igual las DLL propias del programa.
2. :func:`unblock_own_files`: al iniciar se quita la marca a las DLL/EXE de la carpeta del programa
   (lo mismo que ``Unblock-File``). Sólo archivos del propio programa; si no hay permiso, se ignora.
3. :func:`show_startup_error`: si aun así falla, un mensaje en español con la solución, en vez del
   volcado técnico de PyInstaller.
"""

from __future__ import annotations

import logging
import os
import sys
from pathlib import Path

from anonymizer.privacy import is_windows

ENV_SKIP_UNBLOCK = "ANONIMIZE_NO_UNBLOCK"  # sólo para el control negativo del CI
UNBLOCK_SUFFIXES = {".dll", ".exe", ".pyd", ".config"}
ZONE_STREAM = ":Zone.Identifier"

log = logging.getLogger(__name__)


def unblock_own_files(root: Path) -> int:
    """Quita la marca "descargado de internet" de los binarios bajo `root`. Devuelve cuántos."""
    if os.environ.get(ENV_SKIP_UNBLOCK):
        return 0
    removed = 0
    for folder, _dirs, files in os.walk(root):
        for name in files:
            if Path(name).suffix.lower() not in UNBLOCK_SUFFIXES:
                continue
            try:
                os.remove(os.path.join(folder, name) + ZONE_STREAM)
                removed += 1
            except OSError:  # sin marca (lo normal) o sin permiso de escritura
                continue
    if removed:
        log.info("Se desbloquearon %d archivos marcados como descargados de internet", removed)
    return removed


STARTUP_ERROR_ES = (
    "Anonimize Medical no pudo abrir su ventana.\n\n"
    "Causa más probable: Windows bloqueó los archivos del programa porque el ZIP se descargó "
    "de internet.\n\n"
    "Solución:\n"
    "1. Cierre este mensaje.\n"
    "2. Abra PowerShell en la carpeta del programa y ejecute:\n"
    "       Get-ChildItem -Recurse | Unblock-File\n"
    "   (o, antes de extraer el ZIP: clic derecho → Propiedades → Desbloquear).\n"
    "3. Vuelva a abrir AnonimizeMedical.exe.\n\n"
    "Si continúa, verifique que esté instalado «Microsoft Edge WebView2 Runtime».\n\n"
    "Detalle técnico: {detail}"
)


def startup_error_text(exc: BaseException) -> str:
    detail = f"{type(exc).__name__}: {exc}"
    return STARTUP_ERROR_ES.format(detail=detail[:300])


def show_startup_error(exc: BaseException) -> None:
    """Cuadro de diálogo nativo con la explicación (sin depender de la ventana que falló)."""
    text = startup_error_text(exc)
    if not is_windows():
        print(text, file=sys.stderr)
        return
    try:
        import ctypes

        message_box = getattr(ctypes, "windll").user32.MessageBoxW  # noqa: B009 (sólo existe en Windows)
        message_box(None, text, "Anonimize Medical", 0x10)  # MB_ICONERROR
    except Exception:
        pass
