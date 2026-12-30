//! Caracteres, bordes e imágenes de una página, con la geometría de pdfminer/pdfplumber.
//!
//! Marco de coordenadas: `x` del PDF y `top` medido hacia abajo desde el borde superior de la
//! MediaBox, sin aplicar /Rotate (la orientación natural del texto, como la copia sin rotar
//! que usa la versión Python).

use crate::pdfium::{matrix, Bindings, Page, FPDF_PAGEOBJECT, FPDF_TEXTPAGE};
use pdfium_render::prelude::{FS_MATRIX, FS_RECTF};

#[derive(Debug, Clone)]
pub struct Char {
    pub text: String,
    pub x0: f64,
    pub x1: f64,
    pub top: f64,
    pub bottom: f64,
    pub upright: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Orientation {
    H,
    V,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Edge {
    pub x0: f64,
    pub x1: f64,
    pub top: f64,
    pub bottom: f64,
    pub orientation: Orientation,
}

impl Edge {
    pub fn width(&self) -> f64 {
        self.x1 - self.x0
    }
    pub fn height(&self) -> f64 {
        self.bottom - self.top
    }
}

#[derive(Debug, Default)]
pub struct Layout {
    pub chars: Vec<Char>,
    pub edges: Vec<Edge>,
    pub image_area: f64,
    /// Caja de cada imagen (x0, top, x1, bottom), en el mismo marco que los caracteres.
    pub images: Vec<(f64, f64, f64, f64)>,
    pub width: f64,
    pub height: f64,
}

/// Descenso de las fuentes estándar según sus métricas AFM (pdfminer las usa en lugar del
/// descriptor de la fuente cuando el nombre coincide).
fn afm_descent(name: &str) -> Option<f64> {
    let base = name.split(',').next().unwrap_or(name);
    let v = match name {
        "Symbol" | "ZapfDingbats" => return Some(0.0),
        _ if base.starts_with("Courier") => -194.0,
        _ if base.starts_with("Helvetica") || base == "Arial" => -207.0,
        _ if base.starts_with("Times") => -217.0,
        _ => return None,
    };
    let known = [
        "Courier", "Courier-Bold", "Courier-BoldOblique", "Courier-Oblique", "Helvetica", "Helvetica-Bold",
        "Helvetica-BoldOblique", "Helvetica-Oblique", "Times-Bold", "Times-BoldItalic", "Times-Italic",
        "Times-Roman", "Arial", "Arial,Italic", "Arial,Bold", "Arial,BoldItalic", "CourierNew",
        "CourierNew,Italic", "CourierNew,Bold", "CourierNew,BoldItalic", "TimesNewRoman",
        "TimesNewRoman,Italic", "TimesNewRoman,Bold", "TimesNewRoman,BoldItalic",
    ];
    known.contains(&name).then_some(v / 1000.0)
}

fn font_name(b: &Bindings, font: pdfium_render::prelude::FPDF_FONT) -> String {
    let mut buf = vec![0u8; 256];
    let n = unsafe { b.FPDFFont_GetBaseFontName(font, buf.as_mut_ptr() as *mut _, buf.len()) };
    if n == 0 || n > buf.len() {
        return String::new();
    }
    buf.truncate(n.saturating_sub(1));
    String::from_utf8_lossy(&buf).into_owned()
}

fn char_descent(b: &Bindings, obj: FPDF_PAGEOBJECT) -> f64 {
    let font = unsafe { b.FPDFTextObj_GetFont(obj) };
    if font.is_null() {
        return 0.0;
    }
    if let Some(d) = afm_descent(&font_name(b, font)) {
        return d;
    }
    let mut d = 0f32;
    unsafe { b.FPDFFont_GetDescent(font, 1.0, &mut d) };
    if d > 0.0 { -(d as f64) } else { d as f64 }
}

struct RawChar {
    text: String,
    obj: FPDF_PAGEOBJECT,
    origin: (f64, f64),
    loose: (f64, f64, f64, f64),
    m: (f64, f64, f64, f64),
}

fn read_chars(b: &Bindings, tp: FPDF_TEXTPAGE, top_y: f64) -> Vec<Char> {
    let n = unsafe { b.FPDFText_CountChars(tp) };
    let mut raw: Vec<RawChar> = Vec::with_capacity(n.max(0) as usize);
    let mut i = 0;
    while i < n {
        let index = i;
        i += 1;
        if unsafe { b.FPDFText_IsGenerated(tp, index) } == 1 {
            continue;
        }
        let mut u = unsafe { b.FPDFText_GetUnicode(tp, index) };
        if (0xD800..0xDC00).contains(&u) && i < n {
            let low = unsafe { b.FPDFText_GetUnicode(tp, i) };
            if (0xDC00..0xE000).contains(&low) {
                u = 0x10000 + ((u - 0xD800) << 10) + (low - 0xDC00);
                i += 1;
            }
        }
        let Some(ch) = char::from_u32(u).filter(|c| *c != '\0' && *c != '\u{FFFE}') else { continue };
        let (mut ox, mut oy) = (0f64, 0f64);
        let mut lb = FS_RECTF { left: 0.0, top: 0.0, right: 0.0, bottom: 0.0 };
        let mut m: FS_MATRIX = matrix();
        unsafe {
            b.FPDFText_GetCharOrigin(tp, index, &mut ox, &mut oy);
            b.FPDFText_GetLooseCharBox(tp, index, &mut lb);
            b.FPDFText_GetMatrix(tp, index, &mut m);
        }
        raw.push(RawChar {
            text: if ch.is_control() { " ".to_string() } else { ch.to_string() },
            obj: unsafe { b.FPDFText_GetTextObject(tp, index) },
            origin: (ox, oy),
            loose: (lb.left as f64, lb.bottom as f64, lb.right as f64, lb.top as f64),
            m: (m.a as f64, m.b as f64, m.c as f64, m.d as f64),
        });
    }

    let mut out: Vec<Char> = Vec::with_capacity(raw.len());
    let mut font: (FPDF_PAGEOBJECT, f64, f64) = (std::ptr::null_mut(), 0.0, 0.0);
    for (k, rc) in raw.iter().enumerate() {
        if rc.obj != font.0 {
            let mut size = 0f32;
            unsafe { b.FPDFTextObj_GetFontSize(rc.obj, &mut size) };
            font = (rc.obj, size as f64, char_descent(b, rc.obj));
        }
        let (fs, descent) = (font.1, font.2);
        let (a, bb, c, d) = rc.m;
        let (ox, oy) = rc.origin;
        let (ll, lbot, lr, ltop) = rc.loose;
        let upright = a * d > 0.0 && bb * c <= 0.0;
        let (x0, x1, y0, y1) = if upright && bb == 0.0 && c == 0.0 && fs > 0.0 {
            // pdfium ensancha la caja "suelta" de algunos glifos (usa la fuente sustituta);
            // el origen del carácter siguiente del mismo objeto da el avance real.
            let mut adv = lr - ll;
            if let Some(next) = raw.get(k + 1) {
                let step = next.origin.0 - ox;
                if next.obj == rc.obj && (next.origin.1 - oy).abs() < 1e-3 && step > 0.0 && step < adv {
                    adv = step;
                }
            }
            let y0 = oy + descent * fs * d;
            (ox, ox + adv, y0, y0 + fs * d)
        } else {
            (ll, lr, lbot, ltop)
        };
        out.push(Char {
            text: rc.text.clone(),
            x0: x0.min(x1),
            x1: x0.max(x1),
            top: top_y - y0.max(y1),
            bottom: top_y - y0.min(y1),
            upright,
        });
    }
    out
}

fn mul(m: &FS_MATRIX, n: &FS_MATRIX) -> FS_MATRIX {
    // Primero `m`, después `n` (convención de PDF: [x y 1] · M).
    FS_MATRIX {
        a: m.a * n.a + m.b * n.c,
        b: m.a * n.b + m.b * n.d,
        c: m.c * n.a + m.d * n.c,
        d: m.c * n.b + m.d * n.d,
        e: m.e * n.a + m.f * n.c + n.e,
        f: m.e * n.b + m.f * n.d + n.f,
    }
}

fn apply(m: &FS_MATRIX, x: f32, y: f32) -> (f64, f64) {
    ((m.a * x + m.c * y + m.e) as f64, (m.b * x + m.d * y + m.f) as f64)
}

/// Un trazo tal como pdfminer lo clasifica (línea, rectángulo o curva) y sus bordes.
fn path_edges(shape: &str, pts: &[(f64, f64)], top_y: f64, edges: &mut Vec<Edge>) {
    let mut shape = shape.to_string();
    let mut pts = pts.to_vec();
    if shape.len() > 3 && shape.ends_with("lh") && pts[pts.len() - 2] == pts[0] {
        shape = format!("{}h", &shape[..shape.len() - 2]);
        pts.pop();
    }
    let frame = |(x, y): (f64, f64)| (x, top_y - y);
    if shape == "mlh" || shape == "ml" {
        let (p0, p1) = (frame(pts[0]), frame(pts[1]));
        let (top, bottom) = (p0.1.min(p1.1), p0.1.max(p1.1));
        edges.push(Edge {
            x0: p0.0.min(p1.0),
            x1: p0.0.max(p1.0),
            top,
            bottom,
            orientation: if top == bottom { Orientation::H } else { Orientation::V },
        });
        return;
    }
    if (shape == "mlllh" || shape == "mllll") && pts.len() == 5 {
        let [(x0, y0), (x1, y1), (x2, y2), (x3, y3), _] = [pts[0], pts[1], pts[2], pts[3], pts[4]];
        let closed = pts[0] == pts[4];
        let square = (x0 == x1 && y1 == y2 && x2 == x3 && y3 == y0) || (y0 == y1 && x1 == x2 && y2 == y3 && x3 == x0);
        if closed && square {
            let (a, c) = (frame(pts[0]), frame(pts[2]));
            let (l, r, t, bo) = (a.0.min(c.0), a.0.max(c.0), a.1.min(c.1), a.1.max(c.1));
            edges.push(Edge { x0: l, x1: r, top: t, bottom: t, orientation: Orientation::H });
            edges.push(Edge { x0: l, x1: r, top: bo, bottom: bo, orientation: Orientation::H });
            edges.push(Edge { x0: l, x1: l, top: t, bottom: bo, orientation: Orientation::V });
            edges.push(Edge { x0: r, x1: r, top: t, bottom: bo, orientation: Orientation::V });
            return;
        }
    }
    // Curva: un borde por cada par de puntos consecutivos horizontal o vertical.
    for w in pts.windows(2) {
        let (p0, p1) = (frame(w[0]), frame(w[1]));
        let orientation = if p0.0 == p1.0 {
            Orientation::V
        } else if p0.1 == p1.1 {
            Orientation::H
        } else {
            continue;
        };
        edges.push(Edge {
            x0: p0.0.min(p1.0),
            x1: p0.0.max(p1.0),
            top: p0.1.min(p1.1),
            bottom: p0.1.max(p1.1),
            orientation,
        });
    }
}

fn read_path(b: &Bindings, obj: FPDF_PAGEOBJECT, m: &FS_MATRIX, top_y: f64, edges: &mut Vec<Edge>) {
    let (mut fill, mut stroke) = (0, 0);
    unsafe { b.FPDFPath_GetDrawMode(obj, &mut fill, &mut stroke) };
    if fill == 0 && stroke == 0 {
        return; // "n": trazo sin pintar (pdfminer no lo registra)
    }
    let mut subpaths: Vec<(String, Vec<(f64, f64)>)> = vec![];
    let mut bezier = 0;
    for s in 0..unsafe { b.FPDFPath_CountSegments(obj) } {
        let seg = unsafe { b.FPDFPath_GetPathSegment(obj, s) };
        let (mut x, mut y) = (0f32, 0f32);
        unsafe { b.FPDFPathSegment_GetPoint(seg, &mut x, &mut y) };
        let p = apply(m, x, y);
        let kind = unsafe { b.FPDFPathSegment_GetType(seg) };
        match kind {
            2 => {
                subpaths.push(("m".into(), vec![p]));
                bezier = 0;
            }
            1 => {
                bezier += 1;
                if bezier % 3 != 0 {
                    continue; // pdfminer guarda sólo el punto final de cada curva
                }
                if let Some(sp) = subpaths.last_mut() {
                    sp.0.push('c');
                    sp.1.push(p);
                }
            }
            _ => {
                bezier = 0;
                if let Some(sp) = subpaths.last_mut() {
                    sp.0.push('l');
                    sp.1.push(p);
                }
            }
        }
        if unsafe { b.FPDFPathSegment_GetClose(seg) } != 0 {
            if let Some(sp) = subpaths.last_mut() {
                let start = sp.1[0];
                sp.0.push('h');
                sp.1.push(start);
            }
        }
    }
    for (shape, pts) in subpaths {
        if shape.len() >= 2 {
            path_edges(&shape, &pts, top_y, edges);
        }
    }
}

fn walk_objects(b: &Bindings, objs: &[(FPDF_PAGEOBJECT, FS_MATRIX)], top_y: f64, out: &mut Layout) {
    for (obj, parent) in objs {
        let mut own = matrix();
        unsafe { b.FPDFPageObj_GetMatrix(*obj, &mut own) };
        match unsafe { b.FPDFPageObj_GetType(*obj) } {
            2 => {
                // En pdfium los puntos de un trazo ya están en el espacio de su objeto padre.
                let m = mul(&own, parent);
                read_path(b, *obj, &m, top_y, &mut out.edges);
            }
            3 => {
                let (mut l, mut bo, mut r, mut t) = (0f32, 0f32, 0f32, 0f32);
                if unsafe { b.FPDFPageObj_GetBounds(*obj, &mut l, &mut bo, &mut r, &mut t) } != 0 {
                    let corners = [apply(parent, l, bo), apply(parent, r, t), apply(parent, l, t), apply(parent, r, bo)];
                    let xs = corners.iter().map(|c| c.0);
                    let ys = corners.iter().map(|c| c.1);
                    let (w, h) = (
                        xs.clone().fold(f64::MIN, f64::max) - xs.fold(f64::MAX, f64::min),
                        ys.clone().fold(f64::MIN, f64::max) - ys.fold(f64::MAX, f64::min),
                    );
                    out.image_area += (w * h).abs();
                    let span = |v: [f64; 4]| (v.iter().copied().fold(f64::MAX, f64::min), v.iter().copied().fold(f64::MIN, f64::max));
                    let (x0, x1) = span(corners.map(|c| c.0));
                    let (y0, y1) = span(corners.map(|c| c.1));
                    out.images.push((x0, top_y - y1, x1, top_y - y0));
                }
            }
            5 => {
                let m = mul(&own, parent);
                let n = unsafe { b.FPDFFormObj_CountObjects(*obj) };
                let children: Vec<_> =
                    (0..n).map(|i| (unsafe { b.FPDFFormObj_GetObject(*obj, i as _) }, m)).collect();
                walk_objects(b, &children, top_y, out);
            }
            _ => {}
        }
    }
}

/// Caracteres, bordes (para tablas) y área cubierta por imágenes de una página.
pub fn read_page(page: &Page) -> Layout {
    let b = page.b;
    let mb = page.mediabox();
    let mut out = Layout { width: mb.right - mb.left, height: mb.top - mb.bottom, ..Default::default() };
    let tp = unsafe { b.FPDFText_LoadPage(page.handle) };
    if !tp.is_null() {
        out.chars = read_chars(b, tp, mb.top);
        unsafe { b.FPDFText_ClosePage(tp) };
    }
    let n = unsafe { b.FPDFPage_CountObjects(page.handle) };
    let objs: Vec<_> = (0..n).map(|i| (unsafe { b.FPDFPage_GetObject(page.handle, i) }, matrix())).collect();
    walk_objects(b, &objs, mb.top, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangle_paths_become_four_edges() {
        let mut edges = vec![];
        let pts = [(0.0, 0.0), (10.0, 0.0), (10.0, 5.0), (0.0, 5.0), (0.0, 0.0), (0.0, 0.0)];
        path_edges("mllllh", &pts, 100.0, &mut edges);
        assert_eq!(edges.len(), 4);
        assert_eq!(edges[0], Edge { x0: 0.0, x1: 10.0, top: 95.0, bottom: 95.0, orientation: Orientation::H });
        let mut line = vec![];
        path_edges("ml", &[(1.0, 1.0), (1.0, 9.0)], 10.0, &mut line);
        assert_eq!(line[0].orientation, Orientation::V);
        assert_eq!(afm_descent("Helvetica-Bold"), Some(-0.207));
        assert_eq!(afm_descent("ABCDEF+Helvetica"), None);
    }
}
