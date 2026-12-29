//! Palabras y líneas a partir de caracteres (port de `WordExtractor` de pdfplumber y de
//! `_lines_from_words` de `extract.py`).

use crate::layout::Char;

pub const LINE_TOLERANCE: f64 = 3.0;
pub const WIDE_GAP_FACTOR: f64 = 3.0;

#[derive(Debug, Clone)]
pub struct Word {
    pub text: String,
    pub x0: f64,
    pub x1: f64,
    pub top: f64,
    pub bottom: f64,
    /// Índices (en el arreglo de caracteres de entrada) de sus caracteres, en orden.
    pub chars: Vec<usize>,
}

/// `cluster_objects` de pdfplumber: agrupa por valor con tolerancia encadenada; los grupos salen
/// ordenados por valor y, dentro de cada uno, en el orden de entrada.
pub fn cluster_by<T>(items: &[T], key: impl Fn(&T) -> f64, tolerance: f64) -> Vec<Vec<usize>> {
    let mut values: Vec<f64> = items.iter().map(&key).collect();
    values.sort_by(f64::total_cmp);
    values.dedup();
    let mut cluster_of: Vec<(f64, usize)> = Vec::with_capacity(values.len());
    let mut id = 0;
    for (i, v) in values.iter().enumerate() {
        if i > 0 && !(tolerance > 0.0 && *v <= values[i - 1] + tolerance) {
            id += 1;
        }
        cluster_of.push((*v, id));
    }
    let lookup = |v: f64| cluster_of[cluster_of.partition_point(|(x, _)| x.total_cmp(&v).is_lt())].1;
    let mut tagged: Vec<(usize, usize)> = items.iter().enumerate().map(|(i, it)| (lookup(key(it)), i)).collect();
    tagged.sort_by_key(|(c, _)| *c);
    let mut out: Vec<Vec<usize>> = vec![];
    let mut last = usize::MAX;
    for (c, i) in tagged {
        if c != last {
            out.push(vec![]);
            last = c;
        }
        out.last_mut().unwrap().push(i);
    }
    out
}

fn expand(text: &str) -> &str {
    match text {
        "ﬀ" => "ff",
        "ﬃ" => "ffi",
        "ﬄ" => "ffl",
        "ﬁ" => "fi",
        "ﬂ" => "fl",
        "ﬆ" | "ﬅ" => "st",
        t => t,
    }
}

fn is_space(text: &str) -> bool {
    !text.is_empty() && text.chars().all(char::is_whitespace)
}

fn merge(chars: &[Char], ids: Vec<usize>) -> Word {
    let mut w = Word { text: String::new(), x0: f64::MAX, x1: f64::MIN, top: f64::MAX, bottom: f64::MIN, chars: vec![] };
    for &i in &ids {
        let c = &chars[i];
        w.text.push_str(expand(&c.text));
        w.x0 = w.x0.min(c.x0);
        w.x1 = w.x1.max(c.x1);
        w.top = w.top.min(c.top);
        w.bottom = w.bottom.max(c.bottom);
    }
    w.chars = ids;
    w
}

/// `extract_words(x_tolerance, y_tolerance)` sin texto continuo ni caracteres en blanco.
pub fn extract_words(chars: &[Char], x_tol: f64, y_tol: f64) -> Vec<Word> {
    let mut words = vec![];
    let mut start = 0;
    while start < chars.len() {
        // groupby("upright"): tramos consecutivos con la misma orientación.
        let upright = chars[start].upright;
        let mut end = start;
        while end < chars.len() && chars[end].upright == upright {
            end += 1;
        }
        let group: Vec<usize> = (start..end).collect();
        let sub: Vec<&Char> = group.iter().map(|&i| &chars[i]).collect();
        let lines = if upright {
            cluster_by(&sub, |c| c.top, y_tol)
        } else {
            cluster_by(&sub, |c| c.x0, x_tol)
        };
        for mut line in lines {
            if upright {
                line.sort_by(|&a, &b| sub[a].x0.total_cmp(&sub[b].x0));
            } else {
                line.sort_by(|&a, &b| (sub[a].top, sub[a].bottom).partial_cmp(&(sub[b].top, sub[b].bottom)).unwrap());
            }
            let mut current: Vec<usize> = vec![];
            for li in line {
                let c = sub[li];
                let index = group[li];
                if is_space(&c.text) {
                    if !current.is_empty() {
                        words.push(merge(chars, std::mem::take(&mut current)));
                    }
                    continue;
                }
                if let Some(&prev) = current.last() {
                    let p = &chars[prev];
                    let new_word = if upright {
                        c.x0 < p.x0 || c.x0 > p.x1 + x_tol || (c.top - p.top).abs() > y_tol
                    } else {
                        c.top < p.top || c.top > p.bottom + y_tol || (c.x0 - p.x0).abs() > x_tol
                    };
                    if new_word {
                        words.push(merge(chars, std::mem::take(&mut current)));
                    }
                }
                current.push(index);
            }
            if !current.is_empty() {
                words.push(merge(chars, current));
            }
        }
        start = end;
    }
    words
}

/// Glifos sin Unicode aparecen en pdfminer como "(cid:127)" (pdfium no los produce).
pub fn fix_cid(text: &str) -> String {
    text.trim().to_string()
}

/// Separador entre dos palabras de una línea: "   " si el hueco es mayor a N anchos de carácter.
pub fn gap(prev: &Word, cur: &Word) -> &'static str {
    let char_w = ((prev.x1 - prev.x0) / prev.text.chars().count().max(1) as f64).max(2.0);
    if cur.x0 - prev.x1 > WIDE_GAP_FACTOR * char_w { "   " } else { " " }
}

/// Palabras agrupadas en líneas: orden por `round(top)` y `x0`, misma línea si el `top` difiere
/// a lo más `LINE_TOLERANCE` del de la primera palabra.
pub fn group_lines(mut words: Vec<Word>) -> Vec<Vec<Word>> {
    words.sort_by(|a, b| (a.top.round_ties_even(), a.x0).partial_cmp(&(b.top.round_ties_even(), b.x0)).unwrap());
    let mut lines: Vec<Vec<Word>> = vec![];
    for w in words {
        match lines.last_mut() {
            Some(line) if (line[0].top - w.top).abs() <= LINE_TOLERANCE => line.push(w),
            _ => lines.push(vec![w]),
        }
    }
    for line in &mut lines {
        line.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    }
    lines
}

/// `_lines_from_words`: (top, texto) de cada línea.
pub fn lines_from_words(chars: &[Char]) -> Vec<(f64, String)> {
    let words = extract_words(chars, 1.5, 3.0);
    let mut out = vec![];
    for line in group_lines(words) {
        let mut text = line[0].text.clone();
        for pair in line.windows(2) {
            text.push_str(gap(&pair[0], &pair[1]));
            text.push_str(&pair[1].text);
        }
        let text = fix_cid(&text);
        if !text.is_empty() {
            out.push((line[0].top, text));
        }
    }
    out
}

/// `extract_text` sin layout, como lo usa `_clean_cell`: palabras unidas por espacios.
pub fn cell_text(chars: &[Char]) -> String {
    let words = extract_words(chars, 3.0, 3.0);
    let lines = cluster_by(&words, |w| w.top, 3.0);
    let joined: Vec<String> =
        lines.iter().map(|l| l.iter().map(|&i| words[i].text.as_str()).collect::<Vec<_>>().join(" ")).collect();
    joined.join("\n").split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(text: &str, x0: f64, top: f64) -> Char {
        Char { text: text.into(), x0, x1: x0 + 5.0, top, bottom: top + 9.0, upright: true }
    }

    #[test]
    fn clusters_chain_like_pdfplumber() {
        let items = [5.0, 1.0, 2.5, 9.0, 3.9];
        let groups = cluster_by(&items, |v| *v, 1.5);
        assert_eq!(groups, vec![vec![0, 1, 2, 4], vec![3]]); // igual que pdfplumber
    }

    #[test]
    fn words_and_wide_gaps() {
        let chars = vec![
            ch("H", 10.0, 50.0), ch("o", 15.0, 50.0), ch(" ", 20.0, 50.0), ch("l", 25.0, 50.0),
            ch("a", 30.0, 50.2), ch("X", 80.0, 50.0), ch("ﬁ", 10.0, 70.0),
        ];
        let lines = lines_from_words(&chars);
        assert_eq!(lines, vec![(50.0, "Ho la   X".to_string()), (70.0, "fi".to_string())]);
    }
}
