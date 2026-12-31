#!/usr/bin/env bash
# Publica el release vVERSION con los ZIP y SHA256SUMS.txt de la carpeta release/.
# Lo usan .github/workflows/release.yml y release-rust.yml (job "publish"); necesita gh
# autenticado (GH_TOKEN). Opcionales: TAG_PREFIX (por defecto "v"; la versión Rust usa
# "rust-v"), TITLE (título) y PRERELEASE=1 (prerelease, sin marcarlo como «latest»).
#
#   VERSION=1.1.0 GITHUB_SHA=<commit> GITHUB_REF=<ref> GITHUB_REPOSITORY=<dueño/repo> \
#     scripts/publish_release.sh release notes.md
#
# Casos:
#   * El release ya está publicado            -> error (no se sobrescribe).
#   * Hay un BORRADOR vVERSION (p. ej. creado
#     en la web)                              -> sube los archivos y lo publica.
#   * El tag existe                           -> debe apuntar a GITHUB_SHA; crea el release.
#   * El tag no existe (ejecución manual)     -> sólo desde main: GitHub crea el tag en GITHUB_SHA.
#   * Un error al consultar el tag o el release (red, 5xx) -> error: nada se crea ni se modifica.
#   * El borrador tiene adjuntos que no son de este build -> error.
set -euo pipefail

DIR="${1:?carpeta con los ZIP y SHA256SUMS.txt}"
NOTES="${2:?archivo de notas}"
TAG="${TAG_PREFIX:-v}${VERSION:?}"
TITLE="${TITLE:-Anonimize Medical ${VERSION}}"
FILES=("$DIR"/*.zip "$DIR/SHA256SUMS.txt")
EXTRA=()
if [ "${PRERELEASE:-}" = "1" ]; then
  EXTRA=(--prerelease --latest=false)
fi

fail() { echo "$*" >&2; exit 1; }

# Estado del tag, consultado UNA sola vez: TAG_COMMIT = commit al que apunta, o vacío si GitHub
# confirma que no existe. Cualquier otro error (red, 5xx, permisos) aborta sin publicar nada: un
# error transitorio no debe tomarse como «no existe».
resolve_tag() {
  local out
  if out="$(gh api "repos/${GITHUB_REPOSITORY:?}/commits/${TAG}" --jq .sha 2>&1)"; then
    [[ "$out" =~ ^[0-9a-f]{40}$ ]] || fail "Respuesta inesperada al consultar el tag ${TAG}; no se publica nada."
    TAG_COMMIT="$out"
  elif grep -q "No commit found for SHA" <<<"$out"; then
    TAG_COMMIT=""
  else
    fail "No se pudo consultar el tag ${TAG} (error de la API); no se publica nada."
  fi
  if [ -n "$TAG_COMMIT" ] && [ "$TAG_COMMIT" != "${GITHUB_SHA:?}" ]; then
    fail "El tag ${TAG} apunta a ${TAG_COMMIT}, no al commit compilado ${GITHUB_SHA}."
  fi
  if [ -z "$TAG_COMMIT" ] && [ "${GITHUB_REF:?}" != "refs/heads/main" ]; then
    fail "El tag ${TAG} no existe: sólo se crea al publicar desde main (ref actual: ${GITHUB_REF})."
  fi
}

# Estado del release: RELEASE = none | draft | published. Igual: sólo «release not found» cuenta
# como inexistente; otro error aborta.
resolve_release() {
  local out
  if out="$(gh release view "$TAG" --json isDraft --jq .isDraft 2>&1)"; then
    case "$out" in
      true) RELEASE=draft ;;
      false) RELEASE=published ;;
      *) fail "Respuesta inesperada al consultar el release ${TAG}; no se publica nada." ;;
    esac
  elif grep -qi "release not found" <<<"$out"; then
    RELEASE=none
  else
    fail "No se pudo consultar el release ${TAG} (error de la API); no se publica nada."
  fi
}

# Un borrador sólo puede tener (o no tener aún) los archivos de este build: un adjunto sobrante
# quedaría publicado fuera de SHA256SUMS.txt.
check_draft_assets() {
  local assets name expected f ok
  assets="$(gh release view "$TAG" --json assets --jq '.assets[].name' 2>&1)" \
    || fail "No se pudo leer los adjuntos del borrador ${TAG}; no se publica nada."
  while IFS= read -r name; do
    [ -z "$name" ] && continue
    ok=""
    for f in "${FILES[@]}"; do
      expected="$(basename "$f")"
      [ "$name" = "$expected" ] && ok=1
    done
    [ -n "$ok" ] || fail "El borrador ${TAG} tiene un adjunto que no es de este build (${name}); bórralo antes de publicar."
  done <<<"$assets"
}

resolve_release
if [ "$RELEASE" = published ]; then
  fail "El release ${TAG} ya está publicado; no se modifica."
fi
resolve_tag
if [ "$RELEASE" = draft ]; then
  check_draft_assets
  echo "Completando el borrador ${TAG}"
  gh release upload "$TAG" "${FILES[@]}" --clobber
  gh release edit "$TAG" --title "$TITLE" --notes-file "$NOTES" --target "$GITHUB_SHA" --draft=false ${EXTRA[@]+"${EXTRA[@]}"}
elif [ -n "$TAG_COMMIT" ]; then
  echo "Publicando ${TAG} (tag existente en ${TAG_COMMIT})"
  gh release create "$TAG" "${FILES[@]}" --verify-tag --title "$TITLE" --notes-file "$NOTES" ${EXTRA[@]+"${EXTRA[@]}"}
else
  echo "Publicando ${TAG} (se crea el tag en ${GITHUB_SHA})"
  gh release create "$TAG" "${FILES[@]}" --target "$GITHUB_SHA" --title "$TITLE" --notes-file "$NOTES" ${EXTRA[@]+"${EXTRA[@]}"}
fi
