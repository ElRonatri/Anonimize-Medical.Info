#!/usr/bin/env bash
# Compila fuera del repositorio contra una copia de un commit ya revisado.
set -eu
repo=$(realpath "$1")
dest=$(realpath -m "$2")
mkdir -p "$dest"
git -C "$repo" archive HEAD rust backend/anonymizer/data | tar -x -C "$dest"
cp "$(dirname "$0")/probe.rs" "$dest/rust/core/examples/qa_probe.rs"
cd "$dest/rust"
export RUSTFLAGS='--check-cfg=cfg(qa_guard)'
if grep -q 'pub mod guard;' core/src/lib.rs; then
    export RUSTFLAGS="$RUSTFLAGS --cfg qa_guard"
fi
cargo build --offline --release --locked -p anonimizer-core --example qa_probe
cp target/release/examples/qa_probe "$dest/probe"
git -C "$repo" rev-parse HEAD > "$dest/commit"
