# Cómo publicar un release

Cada release publica las cuatro variantes de Windows (base, ocr, tesseract, ner) como ZIP, junto con
`SHA256SUMS.txt`. Todo lo hace `.github/workflows/release.yml`; nada se compila a mano.

## Pasos

1. **Versión.** Actualiza `__version__` en `backend/anonymizer/__init__.py` y `version` en
   `frontend/package.json` (una prueba exige que coincidan).
2. **CHANGELOG.** Renombra `## [Unreleased]` a `## [X.Y.Z] - AAAA-MM-DD` y deja un
   `## [Unreleased]` vacío arriba. Las notas del release salen de esa sección.
3. **Ensayo (opcional, recomendado).** En GitHub: *Actions → Release → Run workflow* con
   «publish» desactivado. Compila y prueba las cuatro variantes y deja `SHA256SUMS.txt` y los ZIP
   como artefacto, sin publicar nada.
4. **Tag.** Tras fusionar a `main`:
   ```bash
   git tag -a vX.Y.Z -m "Anonimize Medical X.Y.Z"
   git push origin vX.Y.Z
   ```
   El workflow verifica que el tag coincida con `__version__` y que el CHANGELOG tenga la sección;
   compila las variantes, ejecuta la autoprueba de cada `.exe` (motor, exportación, red bloqueada,
   procesos en paralelo, OCR sin conexión) y publica el release con las sumas.

   **Sin git local:** *Actions → Release → Run workflow* sobre `main` con «publish» activado.
   Si el tag no existe, GitHub lo crea en el commit compilado; si ya hay un borrador `vX.Y.Z`
   (creado en la web) se le suben los archivos y se publica. Nunca sobrescribe un release ya
   publicado ni usa un tag que apunte a otro commit (`scripts/publish_release.sh`).

## Versión Rust (experimental)

La versión Rust + Tauri se publica aparte, como **prerelease** con tag `rust-vX.Y.Z` (no
reemplaza al release de Python como «latest»), con dos variantes: `windows-rust` y
`windows-rust-ocr` (RapidOCR incluido), más `SHA256SUMS.txt`. Lo hace
`.github/workflows/release-rust.yml`, sólo a mano:

1. La versión es la misma que la de Python: `version` de `[workspace.package]` en
   `rust/Cargo.toml` debe coincidir con `__version__` (el job «Versión y CHANGELOG» lo exige) y el
   CHANGELOG debe tener su sección. Si sólo cambia la versión Rust, igual sube la versión en
   `__init__.py`, `package.json`, `rust/Cargo.toml` y `rust/Cargo.lock`.
2. **Ensayo:** *Actions → Release Rust → Run workflow* con «publish» desactivado. Compila las dos
   variantes y corre la autoprueba, la sonda de privacidad con la ventana real y la de memoria;
   deja los ZIP, `SHA256SUMS.txt` y las notas (`notes.md`) como artefacto.
3. **Publicar:** lo mismo sobre `main` con «publish» activado. Si el tag `rust-vX.Y.Z` no existe,
   GitHub lo crea en el commit compilado; nunca sobrescribe un release publicado.

Las notas empiezan con un aviso (experimental, sin firma, no validada para uso clínico) y siguen
con la sección del CHANGELOG de esa versión. Necesita WebView2 (incluido en Windows 10/11).

## Verificar una descarga

En PowerShell:

```powershell
Get-FileHash .\AnonimizeMedical-X.Y.Z-windows-base.zip -Algorithm SHA256
```

o con `certutil -hashfile AnonimizeMedical-X.Y.Z-windows-base.zip SHA256`, y compara el resultado
con la línea correspondiente de `SHA256SUMS.txt` (también aparece en las notas del release). Con
Python: `python scripts/checksums.py verify SHA256SUMS.txt` en la carpeta de las descargas.

Los builds de PyInstaller no son reproducibles bit a bit: la suma certifica el archivo publicado,
no un build hecho en otro equipo.

## ZIP descargado de internet

Al extraer con el Explorador un ZIP descargado, Windows marca cada archivo como «descargado de
internet» (*Mark of the Web*) y .NET Framework se niega a cargar las DLL de la ventana
(*Failed to resolve Python.Runtime.Loader.Initialize*). Desde la 1.2.1 el programa lo evita solo:

- `AnonimizeMedical.exe.config` junto al ejecutable permite cargar las DLL propias
  (`loadFromRemoteSources`), y
- al iniciar se quita la marca a las DLL de la carpeta del programa (como `Unblock-File`).

Si aun así no abre, muestra un mensaje con la solución manual:
`Get-ChildItem -Recurse | Unblock-File` en la carpeta, o *Propiedades → Desbloquear* en el ZIP antes
de extraerlo. El CI de Windows reproduce el caso marcando todos los archivos y exige que la
ventana cargue (paso «ZIP descargado de internet», con control negativo sin las defensas).

## Firma

El ejecutable todavía no se firma. Ver [signing.md](signing.md) para activarla.
