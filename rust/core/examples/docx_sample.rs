//! Escribe un .docx de ejemplo (para abrirlo en Word o LibreOffice y revisarlo).
fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "muestra.docx".into());
    let text = "# Informe [PACIENTE_1]\n\n**Nombre:** [PACIENTE_1]\n\n- uno\n- dos\n1. primero\n\n| Examen | Valor |\n|---|---|\n| Hb | 12 |\n\n*Página 1*\n\n> nota\n\n---\nfin\ttab";
    std::fs::write(&out, anonimizer_core::export::to_docx(text, true)).unwrap();
}
