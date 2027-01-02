//! PDF censurado (port de `redact_pdf.py`): cada página se renderiza a imagen, los datos se
//! cubren con un recuadro negro (con su marcador si cabe) y el PDF nuevo sólo trae esas imágenes.
//!
//! Mismas decisiones que el texto exportado (el mismo `Redactor`), red de seguridad con los
//! valores ya ocultados, informe sin valores y todo en memoria.

use crate::font;
use crate::layout::{read_page, Layout};
use crate::pdfium::{self, Doc, Page, PdfiumLibraryBindingsAccessor, RawBox};
use crate::words::{extract_words, group_lines, Word, LINE_TOLERANCE, WIDE_GAP_FACTOR};
use crate::writer::{write_pdf, JpegPage};
use anonimizer_core::detector::{Options, Redactor};
use anonimizer_core::document::Document;
use anonimizer_core::normalize::{clean_text, clean_with_map, compile_terms, norm};
use anonimizer_core::pipeline::{anonymize_combined, anonymize_with_redactor};
use anonimizer_core::rx::find_all;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap, HashSet};

pub const ALLOWED_DPI: [u32; 3] = [150, 200, 300];
pub const DEFAULT_DPI: u32 = 200;
pub const JPEG_QUALITY: u8 = 88;
pub const PAD: f64 = 1.2;
/// En páginas con OCR, cada imagen se revisa en celdas de este lado (puntos): una celda con tinta
/// donde no cae ninguna palabra leída no se verificó y se tapa. Tinta = algún canal más oscuro que
/// el fondo (el tono más común en las imágenes) por más de max(`INK_MARGIN`, 3 × su ruido); nunca
/// se exige menos que bajo `CELL_INK`.
const CELL_PT: f64 = 6.0;
const CELL_INK: u8 = 224;
const INK_MARGIN: u32 = 2;

/// Nivel bajo el cual un píxel es tinta, según el fondo (el tono más común) y su ruido (medido sólo
/// sobre los tonos más claros que el fondo, que no pueden ser tinta). Igual que `_ink_threshold`.
fn ink_threshold(histogram: &[u64; 256]) -> u8 {
    // Ante empates gana el tono más claro (como `max` en Python, que se queda con el primero).
    let background = (0..256usize).fold(0, |best, v| if histogram[v] > histogram[best] { v } else { best });
    let above = (background + 1..256.min(background + 21)).map(|v| (v, histogram[v]));
    let count: u64 = above.clone().map(|(_, c)| c).sum();
    let noise = if count == 0 {
        0.0
    } else {
        (above.map(|(v, c)| c as f64 * ((v - background) as f64).powi(2)).sum::<f64>() / count as f64).sqrt()
    };
    let margin = INK_MARGIN.max((3.0 * noise).ceil() as u32) as i64;
    (background as i64 - margin).max(CELL_INK as i64) as u8
}
/// Margen (puntos) de cada palabra leída al decidir qué celdas cubre.
const WORD_PAD: f64 = 2.0;
/// Dos palabras leídas seguidas se protegen juntas (con el espacio entre ellas) sólo si el hueco no
/// supera esta fracción de su altura: un espacio normal. Un hueco mayor puede esconder un dato.
const WORD_GAP: f64 = 1.0;

/// Cajas de las palabras leídas; dos palabras seguidas de una línea se unen (con el espacio entre
/// ellas) sólo si el hueco no supera `WORD_GAP` veces su altura. Igual que `_read_spans` en Python.
fn read_spans(lines: &[Vec<OcrWord>]) -> Vec<BoxF> {
    let mut spans = vec![];
    for line in lines {
        let mut words: Vec<BoxF> = line.iter().map(|&(_, x0, top, x1, bottom)| BoxF { x0, top, x1, bottom }).collect();
        words.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        let mut current: Option<BoxF> = None;
        for w in words {
            current = match current {
                Some(c) if w.x0 - c.x1 <= WORD_GAP * (c.bottom - c.top).max(w.bottom - w.top) => {
                    Some(BoxF { x0: c.x0, top: c.top.min(w.top), x1: c.x1.max(w.x1), bottom: c.bottom.max(w.bottom) })
                }
                Some(c) => {
                    spans.push(c);
                    Some(w)
                }
                None => Some(w),
            };
        }
        spans.extend(current);
    }
    spans
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxF {
    pub x0: f64,
    pub top: f64,
    pub x1: f64,
    pub bottom: f64,
}

/// Texto de una página y la caja de cada byte del texto (`None` en separadores).
#[derive(Debug, Default)]
pub struct PageMap {
    pub text: String,
    pub boxes: Vec<Option<BoxF>>,
}

impl PageMap {
    fn add(&mut self, text: &str, b: Option<BoxF>) {
        self.text.push_str(text);
        self.boxes.extend(std::iter::repeat_n(b, text.len()));
    }
}

#[derive(Debug, Clone)]
pub struct Redaction {
    pub rects: Vec<BoxF>,
    pub label: String,
}

/// Una palabra con la caja de cada uno de sus caracteres.
pub struct MapWord {
    pub text: String,
    pub boxes: Vec<BoxF>,
    pub top: f64,
}

/// La palabra como la lee el documento (`Block` limpia igual), con la caja de cada carácter.
fn clean_word(w: &MapWord) -> Option<MapWord> {
    let (text, boxes) = match clean_text(&w.text) {
        std::borrow::Cow::Borrowed(_) => (w.text.clone(), w.boxes.clone()),
        std::borrow::Cow::Owned(_) => {
            let (text, index) = clean_with_map(&w.text);
            let last = w.boxes.len().saturating_sub(1);
            (text, index.iter().filter_map(|&i| w.boxes.get(i.min(last)).copied()).collect())
        }
    };
    (!text.is_empty() && !boxes.is_empty()).then_some(MapWord { text, boxes, top: w.top })
}

fn line_join(map: &mut PageMap, words: &[MapWord]) {
    let words: Vec<MapWord> = words.iter().filter_map(clean_word).collect();
    for (i, w) in words.iter().enumerate() {
        if i > 0 {
            let p = &words[i - 1];
            let n = p.text.chars().count().max(1) as f64;
            let char_w = ((p.boxes.last().unwrap().x1 - p.boxes[0].x0) / n).max(2.0);
            let gap = w.boxes[0].x0 - p.boxes.last().unwrap().x1;
            map.add(if gap > WIDE_GAP_FACTOR * char_w { "   " } else { " " }, None);
        }
        for (ch, b) in w.text.chars().zip(&w.boxes) {
            let mut buf = [0u8; 4];
            map.add(ch.encode_utf8(&mut buf), Some(*b));
        }
    }
    map.add("\n", None);
}

/// Texto de una página con capa de texto, carácter por carácter (como `map_text_page`).
pub fn map_text_page(layout: &Layout) -> PageMap {
    let words: Vec<Word> = extract_words(&layout.chars, 1.5, 3.0);
    let mut items: Vec<MapWord> = vec![];
    for w in words {
        let mut text = String::new();
        let mut boxes = vec![];
        for &i in &w.chars {
            let c = &layout.chars[i];
            let b = BoxF { x0: c.x0, top: c.top, x1: c.x1, bottom: c.bottom };
            text.push_str(&c.text);
            boxes.extend(std::iter::repeat_n(b, c.text.chars().count()));
        }
        if !text.is_empty() {
            items.push(MapWord { text, boxes, top: w.top });
        }
    }
    items.sort_by(|a, b| (a.top.round_ties_even(), a.boxes[0].x0).partial_cmp(&(b.top.round_ties_even(), b.boxes[0].x0)).unwrap());
    let mut lines: Vec<Vec<MapWord>> = vec![];
    for item in items {
        match lines.last_mut() {
            Some(line) if (line[0].top - item.top).abs() <= LINE_TOLERANCE => line.push(item),
            _ => lines.push(vec![item]),
        }
    }
    let mut map = PageMap::default();
    for mut line in lines {
        line.sort_by(|a, b| a.boxes[0].x0.total_cmp(&b.boxes[0].x0));
        line_join(&mut map, &line);
    }
    let _ = group_lines; // misma regla que la extracción de texto
    map
}

/// Texto de una página escaneada: cada palabra reparte su caja entre sus caracteres.
/// Palabra de OCR: (texto, x0, top, x1, bottom) en puntos sobre la página mostrada.
pub type OcrWord = (String, f64, f64, f64, f64);

pub fn map_ocr_words(lines: &[Vec<OcrWord>]) -> PageMap {
    let mut map = PageMap::default();
    for line in lines {
        let items: Vec<MapWord> = line
            .iter()
            .map(|(text, x0, top, x1, bottom)| {
                let n = text.chars().count().max(1) as f64;
                let step = (x1 - x0) / n;
                let boxes = (0..text.chars().count())
                    .map(|i| BoxF { x0: x0 + i as f64 * step, top: *top, x1: x0 + (i + 1) as f64 * step, bottom: *bottom })
                    .collect();
                MapWord { text: text.clone(), boxes, top: *top }
            })
            .filter(|w: &MapWord| !w.boxes.is_empty())
            .collect();
        if !items.is_empty() {
            line_join(&mut map, &items);
        }
    }
    map
}

fn rects(boxes: &[BoxF]) -> Vec<BoxF> {
    let mut out: Vec<BoxF> = vec![];
    for b in boxes {
        match out.last_mut() {
            Some(last) if ((last.top + last.bottom) / 2.0 - (b.top + b.bottom) / 2.0).abs() < (b.bottom - b.top) * 0.6 => {
                last.x0 = last.x0.min(b.x0);
                last.x1 = last.x1.max(b.x1);
                last.top = last.top.min(b.top);
                last.bottom = last.bottom.max(b.bottom);
            }
            _ => out.push(*b),
        }
    }
    out.into_iter().map(|r| BoxF { x0: r.x0 - PAD, top: r.top - PAD, x1: r.x1 + PAD, bottom: r.bottom + PAD }).collect()
}

/// Valores ya ocultados en el texto exportado: (valor tal como apareció, marcador).
pub type Originals = Vec<(String, String)>;

pub(crate) fn originals_of(result: &Value) -> Originals {
    let mut out: Originals = vec![];
    let mut index: HashMap<String, usize> = HashMap::new();
    for e in result["entities"].as_array().into_iter().flatten() {
        let label = e["placeholder"].as_str().unwrap_or("").to_string();
        for v in e["values"].as_array().into_iter().flatten() {
            let v = v.as_str().unwrap_or("").to_string();
            match index.get(&v) {
                Some(&i) => out[i].1 = label.clone(),
                None => {
                    index.insert(v.clone(), out.len());
                    out.push((v, label.clone()));
                }
            }
        }
    }
    out
}

/// Tramos a tapar en una página y qué valores (normalizados) quedaron cubiertos en ella.
/// Apariciones literales (inicio, fin) de los valores ocultados, fuera de la lista de excepciones.
pub(crate) fn literal_hits(text: &str, redactor: &Redactor, originals: &Originals) -> Vec<(usize, usize)> {
    let values: Vec<String> = originals.iter().map(|(v, _)| v.clone()).collect();
    let Some(pattern) = compile_terms(&values) else {
        return vec![];
    };
    let allowed: Vec<(usize, usize)> =
        redactor.whitelist_re().map(|re| find_all(re, text).map(|m| (m.start(), m.end())).collect()).unwrap_or_default();
    find_all(&pattern, text)
        .map(|m| (m.start(), m.end()))
        .filter(|(s, e)| !allowed.iter().any(|(a, b)| a <= s && e <= b))
        .collect()
}

/// Texto de una página tal como se leyó (como `"\n".join(b.flat_text() ...)` en Python).
fn page_text(page: &anonimizer_core::document::Page) -> String {
    page.blocks.iter().map(|b| b.flat_text()).collect::<Vec<_>>().join("\n")
}

/// Valores ocultados que la lectura del documento vio en esta página más veces de las que se
/// ubicaron ahora con cajas (cada aparición cuenta: dos veces el mismo nombre son dos).
pub fn missing_on_page(page_text: &str, map: &PageMap, redactor: &Redactor, originals: &Originals) -> HashSet<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (s, e) in literal_hits(page_text, redactor, originals) {
        *seen.entry(norm(&page_text[s..e])).or_default() += 1;
    }
    // Cada aparición necesita su propia zona en la página: detecciones que se solapan (p. ej. una
    // línea repetida por el OCR, aunque corrida un poco) cubren una sola aparición.
    let mut regions: HashMap<String, Vec<BoxF>> = HashMap::new();
    for (s, e) in literal_hits(&map.text, redactor, originals) {
        let boxes: Vec<BoxF> = map.boxes[s..e].iter().flatten().copied().collect();
        if boxes.is_empty() {
            continue;
        }
        let fold = |f: fn(&BoxF) -> f64, pick: fn(f64, f64) -> f64| boxes.iter().map(f).reduce(pick).unwrap_or(0.0);
        let region = BoxF { x0: fold(|b| b.x0, f64::min), top: fold(|b| b.top, f64::min), x1: fold(|b| b.x1, f64::max), bottom: fold(|b| b.bottom, f64::max) };
        regions.entry(norm(&map.text[s..e])).or_default().push(region);
    }
    seen.into_iter().filter(|(k, n)| regions.get(k).map_or(0, |r| separate_zones(r)) < *n).map(|(k, _)| k).collect()
}

/// Cuántas zonas físicas distintas forman las cajas (las que se solapan son una sola).
fn separate_zones(boxes: &[BoxF]) -> usize {
    let mut parent: Vec<usize> = (0..boxes.len()).collect();
    fn root(parent: &[usize], mut i: usize) -> usize {
        while parent[i] != i {
            i = parent[i];
        }
        i
    }
    for i in 0..boxes.len() {
        for j in 0..i {
            let (a, b) = (&boxes[i], &boxes[j]);
            if a.x0 < b.x1 && b.x0 < a.x1 && a.top < b.bottom && b.top < a.bottom {
                let (ri, rj) = (root(&parent, i), root(&parent, j));
                parent[ri] = rj;
            }
        }
    }
    (0..boxes.len()).map(|i| root(&parent, i)).collect::<HashSet<_>>().len()
}

pub fn find_redactions(map: &PageMap, redactor: &mut Redactor, originals: &Originals) -> (Vec<Redaction>, HashSet<String>) {
    let text = &map.text;
    let mut spans = redactor.locate(text);
    let by_norm: HashMap<String, String> = originals.iter().map(|(v, l)| (norm(v), l.clone())).collect();
    let mut covered: HashSet<String> = HashSet::new();
    for (start, end) in literal_hits(text, redactor, originals) {
        let key = norm(&text[start..end]);
        if !spans.iter().any(|(s, e, _)| *s < end && start < *e) {
            spans.push((start, end, by_norm.get(&key).cloned().unwrap_or_default()));
        }
        covered.insert(key);
    }
    spans.sort();
    let mut out = vec![];
    for (start, end, label) in spans {
        let boxes: Vec<BoxF> = map.boxes[start..end].iter().flatten().copied().collect();
        if !boxes.is_empty() {
            covered.insert(norm(&text[start..end]));
            out.push(Redaction { rects: rects(&boxes), label });
        }
    }
    (out, covered)
}

// --------------------------------------------------------------------------- render y dibujo

/// Imagen RGB de la página tal como se muestra (con /Rotate), a `scale` píxeles por punto.
pub struct Rgb {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

pub fn render_rgb(page: &Page, scale: f64) -> Result<Rgb, String> {
    render_rgb_flags(page, scale, 0)
}

/// Banderas con las que pdfplumber renderiza para OCR (`to_image`, sin suavizado y con
/// anotaciones): FPDF_ANNOT | NO_SMOOTHTEXT | NO_SMOOTHIMAGE | NO_SMOOTHPATH.
pub const OCR_RENDER_FLAGS: i32 = 0x01 | 0x1000 | 0x2000 | 0x4000;

pub fn render_rgb_flags(page: &Page, scale: f64, flags: i32) -> Result<Rgb, String> {
    let b = page.b;
    let (w_pt, h_pt) = page.display_size();
    let (w, h) = ((w_pt * scale).ceil().max(1.0) as i32, (h_pt * scale).ceil().max(1.0) as i32);
    unsafe {
        let bitmap = b.FPDFBitmap_Create(w, h, 0);
        if bitmap.is_null() {
            return Err("render_failed".into());
        }
        b.FPDFBitmap_FillRect(bitmap, 0, 0, w, h, 0xFFFF_FFFF);
        b.FPDF_RenderPageBitmap(bitmap, page.handle, 0, 0, w, h, 0, flags as _);
        let stride = b.FPDFBitmap_GetStride(bitmap) as usize;
        let buf = std::slice::from_raw_parts(b.FPDFBitmap_GetBuffer(bitmap) as *const u8, stride * h as usize);
        let mut data = Vec::with_capacity(w as usize * h as usize * 3);
        for row in buf.chunks(stride) {
            for px in row[..w as usize * 4].chunks(4) {
                data.extend_from_slice(&[px[2], px[1], px[0]]); // BGRx -> RGB
            }
        }
        b.FPDFBitmap_Destroy(bitmap);
        Ok(Rgb { width: w as usize, height: h as usize, data })
    }
}

impl Rgb {
    fn fill(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, value: u8) {
        let cx = |v: f64| (v.round().max(0.0) as usize).min(self.width);
        let cy = |v: f64| (v.round().max(0.0) as usize).min(self.height);
        let (xa, xb, ya, yb) = (cx(x0), cx(x1 + 1.0), cy(y0), cy(y1 + 1.0));
        for y in ya..yb {
            let row = &mut self.data[y * self.width * 3..(y + 1) * self.width * 3];
            row[xa * 3..xb * 3].fill(value);
        }
    }

    fn fill_exact(&mut self, x: f64, y: f64, w: f64, h: f64, value: u8) {
        let (xa, ya) = (x.round().max(0.0) as usize, y.round().max(0.0) as usize);
        let (xb, yb) = (((x + w).round() as usize).min(self.width), ((y + h).round() as usize).min(self.height));
        for yy in ya..yb {
            for xx in xa..xb.max(xa) {
                let i = (yy * self.width + xx) * 3;
                self.data[i..i + 3].fill(value);
            }
        }
    }

    /// ¿Tiene color? Se mira una versión reducida 8 veces (promedio de bloques de 8x8).
    fn colorful(&self) -> bool {
        let (sw, sh) = ((self.width / 8).max(1), (self.height / 8).max(1));
        for by in 0..sh {
            for bx in 0..sw {
                let mut sum = [0u32; 3];
                let mut n = 0;
                for y in by * 8..((by + 1) * 8).min(self.height) {
                    for x in bx * 8..((bx + 1) * 8).min(self.width) {
                        let i = (y * self.width + x) * 3;
                        for (s, v) in sum.iter_mut().zip(&self.data[i..i + 3]) {
                            *s += *v as u32;
                        }
                        n += 1;
                    }
                }
                if n == 0 {
                    continue;
                }
                let avg = sum.map(|s| s / n);
                if avg.iter().max().unwrap() - avg.iter().min().unwrap() > 24 {
                    return true;
                }
            }
        }
        false
    }

    fn jpeg(&self) -> Result<(Vec<u8>, bool), String> {
        use jpeg_encoder::{ColorType, Encoder};
        let gray = !self.colorful();
        let mut out = vec![];
        let mut enc = Encoder::new(&mut out, JPEG_QUALITY);
        enc.set_optimized_huffman_tables(true);
        let (w, h) = (self.width as u16, self.height as u16);
        if gray {
            let luma: Vec<u8> = self
                .data
                .chunks(3)
                .map(|p| ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000) as u8)
                .collect();
            enc.encode(&luma, w, h, ColorType::Luma).map_err(|e| e.to_string())?;
        } else {
            enc.encode(&self.data, w, h, ColorType::Rgb).map_err(|e| e.to_string())?;
        }
        Ok((out, gray))
    }
}

/// Cómo pasar una caja al marco de la imagen mostrada (en puntos, desde su esquina superior izquierda).
#[derive(Clone, Copy)]
pub enum Frame {
    /// Caja medida en la página sin rotar (capa de texto).
    Page { rotation: u32, crop: RawBox, mb_top: f64 },
    /// Caja ya medida sobre la imagen mostrada (OCR).
    Display,
}

impl Frame {
    fn to_display(self, r: &BoxF) -> BoxF {
        let Frame::Page { rotation, crop, mb_top } = self else { return *r };
        let map = |x: f64, top: f64| {
            let y = mb_top - top;
            match rotation {
                90 => (y - crop.bottom, x - crop.left),
                180 => (crop.right - x, y - crop.bottom),
                270 => (crop.top - y, crop.right - x),
                _ => (x - crop.left, crop.top - y),
            }
        };
        let (a, b) = (map(r.x0, r.top), map(r.x1, r.bottom));
        BoxF { x0: a.0.min(b.0), top: a.1.min(b.1), x1: a.0.max(b.0), bottom: a.1.max(b.1) }
    }
}

/// Una tapa por cada imagen de la página (marco de la capa de texto).
fn image_covers(layout: &Layout) -> Vec<Redaction> {
    layout
        .images
        .iter()
        .filter(|(x0, top, x1, bottom)| x1 > x0 && bottom > top)
        .map(|&(x0, top, x1, bottom)| Redaction { rects: vec![BoxF { x0, top, x1, bottom }], label: String::new() })
        .collect()
}

/// Tapa (en negro) lo que tiene tinta dentro de las imágenes de la página y no cae bajo ninguna
/// palabra leída por el OCR: lo que muestra no se verificó. Se marca por celdas de `CELL_PT`, más
/// una celda alrededor (bordes suaves de las letras); cada celda se tapa entera, fondo incluido
/// (una superficie uniforme que no conserva la forma de los trazos), salvo las líneas leídas. Igual que `_unread_ink` en Python.
fn cover_unread_ink(image: &mut Rgb, scale: f64, layout: &Layout, frame: Frame, lines: &[Vec<OcrWord>]) {
    let images: Vec<BoxF> = image_covers(layout).iter().map(|c| frame.to_display(&c.rects[0])).collect();
    let (w, h) = (image.width, image.height);
    if images.is_empty() || w == 0 || h == 0 {
        return;
    }
    // Rectángulo en píxeles (con margen en puntos), recortado a la imagen.
    let rect = |b: &BoxF, pad: f64| {
        let c = |v: f64, max: usize| (v.max(0.0) as usize).min(max);
        (c((b.x0 - pad) * scale, w), c((b.top - pad) * scale, h), c((b.x1 + pad) * scale + 1.0, w), c((b.bottom + pad) * scale + 1.0, h))
    };
    let mut read = vec![false; w * h];
    for span in read_spans(lines) {
        let (xa, ya, xb, yb) = rect(&span, WORD_PAD);
        for y in ya..yb {
            read[y * w + xa..y * w + xb].fill(true);
        }
    }
    // Fondo y ruido: tonos (canal más oscuro) de los píxeles dentro de las imágenes.
    let mut inside = vec![false; w * h];
    for im in &images {
        let (xa, ya, xb, yb) = rect(im, 0.0);
        for y in ya..yb {
            inside[y * w + xa..y * w + xb.max(xa)].fill(true);
        }
    }
    let mut histogram = [0u64; 256];
    for (k, px) in image.data.chunks(3).enumerate() {
        if inside[k] {
            histogram[*px.iter().min().unwrap() as usize] += 1;
        }
    }
    let level = ink_threshold(&histogram);
    let n = ((CELL_PT * scale).round() as usize).max(1);
    let (cw, ch) = (w.div_ceil(n), h.div_ceil(n));
    let mut ink = vec![false; cw * ch];
    for (k, px) in image.data.chunks(3).enumerate() {
        if !read[k] && px.iter().any(|&c| c < level) {
            ink[(k / w / n) * cw + (k % w) / n] = true;
        }
    }
    let mut area = vec![false; cw * ch];
    for im in &images {
        let (xa, ya, xb, yb) = rect(im, 0.0);
        if xb > xa && yb > ya {
            for j in ya / n..=(yb - 1) / n {
                area[j * cw + xa / n..=j * cw + (xb - 1) / n].fill(true);
            }
        }
    }
    for j in 0..ch {
        for i in 0..cw {
            if !area[j * cw + i] {
                continue;
            }
            let near = (j.saturating_sub(1)..=(j + 1).min(ch - 1))
                .any(|dj| (i.saturating_sub(1)..=(i + 1).min(cw - 1)).any(|di| ink[dj * cw + di]));
            if !near {
                continue;
            }
            for y in j * n..((j + 1) * n).min(h) {
                for x in i * n..((i + 1) * n).min(w) {
                    if !read[y * w + x] {
                        image.data[(y * w + x) * 3..(y * w + x) * 3 + 3].fill(0);
                    }
                }
            }
        }
    }
}

fn overlaps(a: &BoxF, b: &BoxF) -> bool {
    a.x0 < b.x1 && b.x0 < a.x1 && a.top < b.bottom && b.top < a.bottom
}

/// Imágenes de una página OCR sin ninguna palabra leída dentro, sin contar las que caen sobre
/// texto nativo (un pie mal leído no prueba que se leyó la imagen). Cajas en el marco mostrado.
fn unread_images(layout: &Layout, frame: Frame, lines: &[Vec<OcrWord>]) -> Vec<Redaction> {
    let native: Vec<BoxF> = layout
        .chars
        .iter()
        .filter(|c| !c.text.trim().is_empty())
        .map(|c| frame.to_display(&BoxF { x0: c.x0, top: c.top, x1: c.x1, bottom: c.bottom }))
        .collect();
    let words: Vec<BoxF> =
        lines.iter().flatten().map(|&(_, x0, top, x1, bottom)| BoxF { x0, top, x1, bottom }).collect();
    image_covers(layout)
        .into_iter()
        .filter_map(|mut cover| {
            let im = frame.to_display(&cover.rects[0]);
            let read = words.iter().any(|w| {
                let (cx, cy) = ((w.x0 + w.x1) / 2.0, (w.top + w.bottom) / 2.0);
                (im.x0..=im.x1).contains(&cx) && (im.top..=im.bottom).contains(&cy) && !native.iter().any(|n| overlaps(w, n))
            });
            cover.rects = vec![im];
            (!read).then_some(cover)
        })
        .collect()
}

fn draw(image: &mut Rgb, redactions: &[Redaction], scale: f64, frame: Frame, labels: bool) {
    for red in redactions {
        for (i, r) in red.rects.iter().enumerate() {
            let d = frame.to_display(r);
            let (x0, y0, x1, y1) = (d.x0 * scale, d.top * scale, d.x1 * scale, d.bottom * scale);
            image.fill(x0, y0, x1, y1, 0);
            if !(labels && !red.label.is_empty() && i == 0) {
                continue;
            }
            let height = y1 - y0;
            let mut size = (height * 0.62).floor();
            if size < 7.0 {
                continue;
            }
            let room = (x1 - x0) - 2.0;
            while font::text_width(&red.label, size) > room && size > 7.0 {
                size -= 1.0;
            }
            if font::text_width(&red.label, size) <= room {
                for (cx, cy, cw, ch) in font::cells(&red.label, x0 + 1.0, y0 + (height - size) / 2.0, size) {
                    image.fill_exact(cx, cy, cw, ch, 255);
                }
            }
        }
    }
}

// --------------------------------------------------------------------------- informe y salida

/// OCR por palabras para el PDF censurado (parte 4): líneas de (texto, x0, top, x1, bottom) en
/// puntos sobre la página mostrada.
///
/// En dos pasos, como `OcrEngine`: la página se renderiza a `dpi` y `recognize_words` no usa
/// pdfium (así el reconocimiento puede hacerse en otro proceso).
pub trait OcrWords {
    fn dpi(&self) -> f64;
    /// Las coordenadas van en puntos de la página mostrada (la imagen está a `dpi()`).
    fn recognize_words(&self, image: Rgb) -> Result<Vec<Vec<OcrWord>>, String>;
}

fn ocr_word_lines(ocr: &dyn OcrWords, page: &Page) -> Result<Vec<Vec<OcrWord>>, String> {
    ocr.recognize_words(render_rgb_flags(page, ocr.dpi() / 72.0, OCR_RENDER_FLAGS)?)
}

pub struct Source<'a> {
    pub data: &'a [u8],
    pub doc: &'a Document,
}

pub type Progress<'a> = &'a mut dyn FnMut(usize, usize);

/// Detalle por página para pruebas: recuadros (en el marco de la página) de cada página.
pub type Trace = Vec<Vec<Redaction>>;

pub struct Settings<'a> {
    pub dpi: u32,
    pub labels: bool,
    pub ocr: Option<&'a dyn OcrWords>,
}

impl Default for Settings<'_> {
    fn default() -> Self {
        Settings { dpi: DEFAULT_DPI, labels: true, ocr: None }
    }
}

pub fn redact_pdf(data: &[u8], doc: &Document, opts: &Options, settings: &Settings, progress: Option<Progress>)
    -> Result<(Vec<u8>, Value, Trace), String> {
    let (result, mut redactor) = anonymize_with_redactor(doc, opts);
    redact_sources(&[Source { data, doc }], &result, &mut redactor, settings, progress)
}

/// Un solo PDF censurado con las páginas de varios PDFs (vista "todo junto").
pub fn redact_pdfs_combined(sources: &[Source], docs: &[&Document], opts: &Options, settings: &Settings,
                            progress: Option<Progress>) -> Result<(Vec<u8>, Value, Trace), String> {
    let (result, mut redactor) = anonymize_combined(docs, opts);
    redact_sources(sources, &result, &mut redactor, settings, progress)
}

/// Una página en blanco renderiza 255 en todos sus píxeles: cualquier otro valor cuenta como
/// contenido (también un escaneo de muy bajo contraste).
const INK_LEVEL: u8 = 255;

/// ¿La página renderizada muestra algo más que blanco puro? (cualquier canal bajo 255).
fn has_ink(image: &Rgb) -> bool {
    image.data.iter().any(|&c| c < INK_LEVEL)
}

fn redact_sources(sources: &[Source], result: &Value, redactor: &mut Redactor, settings: &Settings,
                  mut progress: Option<Progress>) -> Result<(Vec<u8>, Value, Trace), String> {
    let dpi = if ALLOWED_DPI.contains(&settings.dpi) { settings.dpi } else { DEFAULT_DPI };
    let scale = dpi as f64 / 72.0;
    let originals = originals_of(result);
    let lib = pdfium::lock().map_err(|e| e.0)?;
    let b = lib.bindings();
    let total: usize = sources.iter().map(|s| s.doc.pages.len()).sum::<usize>().max(1);
    let mut located: HashSet<String> = HashSet::new();
    let (mut pages_out, mut trace) = (vec![], vec![]);
    let (mut redaction_count, mut ocr_pages, mut annotations, mut images_covered) = (0usize, 0usize, 0usize, 0usize);
    let mut page_errors: Vec<usize> = vec![];
    for source in sources {
        let pdf = Doc::open(b, source.data).map_err(|e| e.0)?;
        for index in 0..pdf.page_count() {
            let number = pages_out.len() + 1;
            if let Some(p) = progress.as_mut() {
                p(number, total);
            }
            let page = pdf.page(index).map_err(|e| e.0)?;
            let extracted = source.doc.pages.get(index);
            let use_ocr = extracted.is_some_and(|p| p.ocr) && source.doc.ocr_engine.is_some();
            let mut redactions = vec![];
            let frame = if use_ocr {
                Frame::Display
            } else {
                Frame::Page { rotation: page.rotation(), crop: page.cropbox(), mb_top: page.mediabox().top }
            };
            let mut covers: Vec<Redaction> = vec![];
            let mut ocr_lines: Vec<Vec<OcrWord>> = vec![];
            let map = if use_ocr {
                ocr_pages += 1;
                settings.ocr.ok_or_else(|| "ocr_unavailable".to_string()).and_then(|o| ocr_word_lines(o, &page)).map(|l| {
                    let map = map_ocr_words(&l);
                    ocr_lines = l;
                    map
                })
            } else {
                let layout = read_page(&page);
                // Las imágenes de una página leída sólo por su capa de texto no se verificaron
                // (pueden ser un escaneo con datos): se tapan; el texto sigue visible y censurado.
                covers = image_covers(&layout);
                Ok(map_text_page(&layout))
            };
            // Se leyó texto en la página pero ahora no se ubica nada (p. ej. el OCR volvió vacío):
            // tampoco se sabe dónde están los datos.
            let map = map.and_then(|m| match extracted {
                Some(p) if !p.empty() && m.text.trim().is_empty() => Err("page_text_lost".to_string()),
                _ => Ok(m),
            });
            // Si no se puede ubicar el texto de la página (falla el OCR o la capa de texto), no hay
            // forma de saber qué censurar: la página sale tapada entera (nunca con sus datos).
            let mut unread = false;
            let mut hidden = match map {
                Ok(map) => {
                    unread = map.text.trim().is_empty();
                    let (reds, found) = find_redactions(&map, redactor, &originals);
                    // El OCR de ahora perdió datos que el OCR de la lectura vio en esta página: no
                    // se sabe dónde están, así que no se puede mostrar la página.
                    let lost = use_ocr && extracted.is_some_and(|p| !missing_on_page(&page_text(p), &map, redactor, &originals).is_empty());
                    if lost {
                        page_errors.push(number);
                    } else {
                        located.extend(found);
                        redactions = reds;
                    }
                    lost
                }
                Err(_) => {
                    page_errors.push(number);
                    true
                }
            };
            let mut image = render_rgb(&page, scale)?;
            // La lectura no pudo verificar el escaneo de esta página (OCR fallido o vacío): aunque
            // quede texto nativo (p. ej. un pie de página), la imagen puede mostrar datos.
            let unverified = extracted.is_some_and(|p| p.ocr_failed && !p.ocr);
            if !hidden && (unread || unverified) && has_ink(&image) {
                // No se ubicó ningún texto, pero la página muestra algo (p. ej. un escaneo cuyo OCR
                // no reconoció nada): no se puede verificar que no tenga datos.
                page_errors.push(number);
                redactions.clear();
                hidden = true;
            }
            if use_ocr && !hidden {
                // Con OCR, se tapa cada imagen sin ninguna palabra leída dentro (fuera del texto
                // nativo, p. ej. un pie): el OCR no la leyó.
                let page_frame = Frame::Page { rotation: page.rotation(), crop: page.cropbox(), mb_top: page.mediabox().top };
                let layout = read_page(&page);
                covers = unread_images(&layout, page_frame, &ocr_lines);
                // Dentro de las imágenes leídas, lo que tiene tinta y no quedó bajo ninguna palabra
                // del OCR (p. ej. líneas que el OCR no reconoció) también se tapa.
                cover_unread_ink(&mut image, scale, &layout, page_frame, &ocr_lines);
            }
            if hidden {
                image.data.fill(0);
            } else if unread {
                // Sin texto verificable nunca se copian los píxeles originales: página blanca limpia
                // (sólo llega aquí si ya era blanca pura).
                image.data.fill(255);
            } else {
                draw(&mut image, &covers, scale, frame, false);
                images_covered += covers.len();
                draw(&mut image, &redactions, scale, frame, settings.labels);
            }
            redaction_count += redactions.iter().map(|r| r.rects.len()).sum::<usize>();
            annotations += page.annotation_count();
            let (w_pt, h_pt) = page.display_size();
            let (jpeg, gray) = image.jpeg()?;
            pages_out.push(JpegPage {
                width_pt: w_pt,
                height_pt: h_pt,
                jpeg,
                pixel_width: image.width as u32,
                pixel_height: image.height as u32,
                gray,
            });
            trace.push(redactions);
        }
    }
    let present = norm(&sources.iter().map(|s| s.doc.full_text()).collect::<Vec<_>>().join("\n"));
    let unlocated: BTreeSet<&String> = originals
        .iter()
        .filter(|(v, _)| !located.contains(&norm(v)) && present.contains(&norm(v)))
        .map(|(_, l)| l)
        .collect();
    let mut report = json!({
        "pages": pages_out.len(),
        "redactions": redaction_count,
        "ocr_pages": ocr_pages,
        "annotations_removed": annotations,
        "dpi": dpi,
        "unlocated": unlocated,
        "page_errors": page_errors,
        "pages_hidden": page_errors.len(),
    });
    if images_covered > 0 {
        // Sólo cuando hay imágenes tapadas (como en Python): los informes de siempre no cambian.
        report["images_covered"] = json!(images_covered);
    }
    Ok((write_pdf(&pages_out), report, trace))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_map_keeps_one_box_per_visible_character() {
        // como test_pdf_page_map_keeps_one_box_per_visible_character de Python
        let b = |x0: f64| BoxF { x0, top: 0.0, x1: x0 + 1.0, bottom: 10.0 };
        let words = [
            MapWord { text: "Ju\u{200b}an\u{ad}".into(), boxes: (0..6).map(|i| b(i as f64)).collect(), top: 0.0 },
            MapWord { text: "\u{200b}".into(), boxes: vec![b(9.0)], top: 0.0 },
        ];
        let mut map = PageMap::default();
        line_join(&mut map, &words);
        assert_eq!(map.text, "Juan\n");
        assert_eq!(map.boxes[..4].iter().map(|x| x.unwrap().x0).collect::<Vec<_>>(), vec![0.0, 1.0, 3.0, 4.0]);
    }

    #[test]
    fn rects_join_per_line_with_padding() {
        let b = |x0: f64, top: f64| BoxF { x0, top, x1: x0 + 5.0, bottom: top + 10.0 };
        let r = rects(&[b(0.0, 0.0), b(5.0, 0.0), b(0.0, 20.0)]);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0], BoxF { x0: -PAD, top: -PAD, x1: 10.0 + PAD, bottom: 10.0 + PAD });
    }

    #[test]
    fn display_frame_follows_rotation() {
        let crop = RawBox { left: 0.0, bottom: 0.0, right: 100.0, top: 200.0 };
        let r = BoxF { x0: 10.0, top: 20.0, x1: 30.0, bottom: 40.0 };
        let f = |rotation| Frame::Page { rotation, crop, mb_top: 200.0 }.to_display(&r);
        assert_eq!(f(0), r);
        assert_eq!(f(90), BoxF { x0: 160.0, top: 10.0, x1: 180.0, bottom: 30.0 });
        assert_eq!(f(180), BoxF { x0: 70.0, top: 160.0, x1: 90.0, bottom: 180.0 });
        assert_eq!(f(270), BoxF { x0: 20.0, top: 70.0, x1: 40.0, bottom: 90.0 });
    }
}
