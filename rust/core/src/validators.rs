//! Validadores de dígito verificador (port de `validators.py`).
//!
//! En Python un valor mal formado lanza ValueError/IndexError y se descarta; aquí cada
//! validador devuelve `None` en ese caso y [`check`] lo trata como inválido.

fn digits(s: &str) -> Vec<u32> {
    s.chars().filter_map(|c| c.to_digit(10)).collect()
}

fn run_cl(s: &str) -> Option<bool> {
    let s: Vec<char> = s.replace(['.', '-'], "").to_uppercase().chars().collect();
    let (dv, cuerpo) = s.split_last()?;
    let (mut suma, mut m) = (0u32, 2u32);
    for d in cuerpo.iter().rev() {
        suma += d.to_digit(10)? * m;
        m = if m < 7 { m + 1 } else { 2 };
    }
    let r = 11 - suma % 11;
    let esperado = match r {
        11 => '0',
        10 => 'K',
        r => char::from_digit(r, 10)?,
    };
    Some(*dv == esperado)
}

fn cuit_ar(s: &str) -> Option<bool> {
    let d = digits(s);
    if d.len() != 11 {
        return Some(false);
    }
    let pesos = [5, 4, 3, 2, 7, 6, 5, 4, 3, 2];
    let r = 11 - d.iter().zip(pesos).map(|(a, b)| a * b).sum::<u32>() % 11;
    let r = if r == 11 { 0 } else { r };
    Some(r != 10 && r == d[10])
}

fn cpf_br(s: &str) -> Option<bool> {
    let d = digits(s);
    if d.len() != 11 || d.iter().all(|&x| x == d[0]) {
        return Some(false);
    }
    for n in [9usize, 10] {
        let r = (0..n).map(|i| d[i] * (n as u32 + 1 - i as u32)).sum::<u32>() * 10 % 11;
        if r % 10 != d[n] {
            return Some(false);
        }
    }
    Some(true)
}

fn cns_br(s: &str) -> Option<bool> {
    let d = digits(s);
    Some(d.len() == 15 && [1, 2, 7, 8, 9].contains(&d[0])
        && d.iter().enumerate().map(|(i, x)| x * (15 - i as u32)).sum::<u32>() % 11 == 0)
}

fn ci_ec(s: &str) -> Option<bool> {
    let d = digits(s);
    if d.len() != 10 {
        return Some(false);
    }
    let (prov, tercero) = (d[0] * 10 + d[1], d[2]);
    if !((1..=24).contains(&prov) || prov == 30) || tercero >= 6 {
        return Some(false);
    }
    let suma: u32 = (0..9)
        .map(|i| {
            let p = d[i] * if i % 2 == 0 { 2 } else { 1 };
            if p > 9 { p - 9 } else { p }
        })
        .sum();
    Some((10 - suma % 10) % 10 == d[9])
}

fn ci_uy(s: &str) -> Option<bool> {
    let d = digits(s);
    if !(7..=8).contains(&d.len()) {
        return Some(false);
    }
    let (dv, cuerpo) = d.split_last()?;
    let mut padded = vec![0; 7usize.saturating_sub(cuerpo.len())];
    padded.extend_from_slice(cuerpo);
    let suma: u32 = padded.iter().zip([2, 9, 8, 7, 6, 3, 4]).map(|(a, b)| a * b).sum();
    Some((10 - suma % 10) % 10 == *dv)
}

const LETRAS_DNI: &[u8] = b"TRWAGMYFPDXBNJZSQVHLCKE";

fn dni_es(s: &str) -> Option<bool> {
    let s: Vec<char> = s.replace(['-', ' '], "").to_uppercase().chars().collect();
    let num: u64 = s.get(..8)?.iter().collect::<String>().parse().ok()?;
    Some(LETRAS_DNI[(num % 23) as usize] as char == *s.get(8)?)
}

fn nie_es(s: &str) -> Option<bool> {
    let s: Vec<char> = s.replace(['-', ' '], "").to_uppercase().chars().collect();
    let first = "XYZ".find(*s.first()?)?;
    let num: u64 = format!("{first}{}", s.get(1..8)?.iter().collect::<String>()).parse().ok()?;
    Some(LETRAS_DNI[(num % 23) as usize] as char == *s.get(8)?)
}

fn nir_fr(s: &str) -> Option<bool> {
    let s: String = s.replace(' ', "").to_uppercase();
    if s.chars().count() != 15 {
        return Some(false);
    }
    let chars: Vec<char> = s.chars().collect();
    let cuerpo = chars[..13].iter().collect::<String>().replace("2A", "19").replace("2B", "18");
    if cuerpo.is_empty() || !cuerpo.chars().all(|c| c.is_ascii_digit()) {
        return Some(false);
    }
    let cuerpo: u128 = cuerpo.parse().ok()?;
    let clave: u128 = chars[13..].iter().collect::<String>().parse().ok()?;
    Some(97 - cuerpo % 97 == clave)
}

fn id_cn(s: &str) -> Option<bool> {
    let s: Vec<char> = s.to_uppercase().chars().collect();
    let pesos = [7, 9, 10, 5, 8, 4, 2, 1, 6, 3, 7, 9, 10, 5, 8, 4, 2];
    let mut suma = 0;
    for (c, p) in s.iter().take(17).zip(pesos) {
        suma += c.to_digit(10)? * p;
    }
    Some("10X98765432".chars().nth((suma % 11) as usize)? == *s.get(17)?)
}

const VD: [[usize; 10]; 10] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9], [1, 2, 3, 4, 0, 6, 7, 8, 9, 5], [2, 3, 4, 0, 1, 7, 8, 9, 5, 6],
    [3, 4, 0, 1, 2, 8, 9, 5, 6, 7], [4, 0, 1, 2, 3, 9, 5, 6, 7, 8], [5, 9, 8, 7, 6, 0, 4, 3, 2, 1],
    [6, 5, 9, 8, 7, 1, 0, 4, 3, 2], [7, 6, 5, 9, 8, 2, 1, 0, 4, 3], [8, 7, 6, 5, 9, 3, 2, 1, 0, 4],
    [9, 8, 7, 6, 5, 4, 3, 2, 1, 0],
];
const VP: [[usize; 10]; 8] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9], [1, 5, 7, 6, 2, 8, 3, 0, 9, 4], [5, 8, 0, 3, 7, 9, 6, 1, 4, 2],
    [8, 9, 1, 6, 0, 4, 3, 5, 2, 7], [9, 4, 5, 3, 1, 2, 6, 8, 7, 0], [4, 2, 8, 6, 5, 7, 3, 9, 0, 1],
    [2, 7, 9, 3, 8, 0, 6, 4, 1, 5], [7, 0, 4, 6, 9, 1, 3, 2, 5, 8],
];

fn aadhaar_in(s: &str) -> Option<bool> {
    let d = digits(s);
    let mut c = 0;
    for (i, x) in d.iter().rev().enumerate() {
        c = VD[c][VP[i % 8][*x as usize]];
    }
    Some(d.len() == 12 && c == 0)
}

fn nhs_uk(s: &str) -> Option<bool> {
    let d = digits(s);
    if d.len() != 10 {
        return Some(false);
    }
    let r = 11 - (0..9).map(|i| d[i] * (10 - i as u32)).sum::<u32>() % 11;
    let r = if r == 11 { 0 } else { r };
    Some(r != 10 && r == d[9])
}

fn luhn(s: &str) -> Option<bool> {
    let suma: u32 = digits(s)
        .iter()
        .rev()
        .enumerate()
        .map(|(i, &n)| if i % 2 == 1 { if n > 4 { n * 2 - 9 } else { n * 2 } } else { n })
        .sum();
    Some(suma.is_multiple_of(10))
}

fn hetu_fi(s: &str) -> Option<bool> {
    let s: Vec<char> = s.to_uppercase().chars().collect();
    let mut num: String = s.get(..6)?.iter().collect();
    num.extend(s.get(7..10)?.iter());
    let n: u64 = num.parse().ok()?;
    Some("0123456789ABCDEFHJKLMNPRSTUVWXY".chars().nth((n % 31) as usize)? == *s.get(10)?)
}

/// Dígito verificador ICAO 9303 (pesos 7-3-1).
fn mrz_cd(campo: &[char], dv: char) -> Option<bool> {
    let pesos = [7, 3, 1];
    let mut suma: i64 = 0;
    for (i, c) in campo.iter().enumerate() {
        let v = if let Some(d) = c.to_digit(10) { d as i64 } else if *c == '<' { 0 } else { *c as i64 - 55 };
        suma += v * pesos[i % 3];
    }
    Some(suma.rem_euclid(10) == dv.to_digit(10)? as i64)
}

fn mrz_td3_l2(s: &str) -> Option<bool> {
    let s: Vec<char> = s.chars().collect();
    Some(mrz_cd(s.get(0..9)?, *s.get(9)?)? && mrz_cd(s.get(13..19)?, *s.get(19)?)?
        && mrz_cd(s.get(21..27)?, *s.get(27)?)?)
}

pub type Validator = fn(&str) -> Option<bool>;

pub fn get(name: &str) -> Option<Validator> {
    Some(match name {
        "run_cl" => run_cl,
        "cuit_ar" => cuit_ar,
        "cpf_br" => cpf_br,
        "cns_br" => cns_br,
        "ci_ec" => ci_ec,
        "ci_uy" => ci_uy,
        "dni_es" => dni_es,
        "nie_es" => nie_es,
        "nir_fr" => nir_fr,
        "id_cn" => id_cn,
        "aadhaar_in" => aadhaar_in,
        "nhs_uk" => nhs_uk,
        "luhn" => luhn,
        "hetu_fi" => hetu_fi,
        "mrz_td3_l2" => mrz_td3_l2,
        _ => return None,
    })
}

/// Valor válido según el validador (un valor mal formado es inválido).
pub fn check(validator: Validator, value: &str) -> bool {
    validator(value).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_values() {
        assert!(check(run_cl, "12.345.678-5"));
        assert!(!check(run_cl, "12.345.678-4"));
        assert!(check(run_cl, "11.111.111-1"));
        assert!(check(luhn, "4111111111111111"));
        assert!(check(dni_es, "12345678Z"));
        assert!(check(cpf_br, "123.456.789-09"));
        assert!(!check(cpf_br, "111.111.111-11"));
        assert!(!check(dni_es, "1234"));
        assert!(check(nhs_uk, "943 476 5919"));
    }
}
