//! Proceso de extracción suelto (para las pruebas de `anonimizer-api`). La app de escritorio usa
//! su propio ejecutable con `--extract-worker`.

fn main() {
    std::process::exit(anonimizer_api::worker::serve());
}
