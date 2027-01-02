//! Entrada JSONL con un texto por línea. Solo devuelve intervalos en caracteres Unicode.
use anonimizer_core::detector::{build_knowledge, Options, Redactor};
use std::io::{self, BufRead};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let opts = Options {
        region: "ES".into(),
        anonymize_professionals: true,
        anonymize_all_dates: true,
        ..Default::default()
    };
    for line in io::stdin().lock().lines() {
        let text: String = serde_json::from_str(&line?)?;
        let mut redactor = Redactor::new(build_knowledge(&text, &opts), opts.clone(), "es");
        let spans: Vec<_> = redactor.locate(&text).into_iter()
            .map(|(a, b, _)| (text[..a].chars().count(), text[..b].chars().count()))
            .collect();
        println!("{}", serde_json::to_string(&spans)?);
    }
    Ok(())
}
