//! Geometría del post-proceso de detección de RapidOCR (DBPostProcess): contornos de la máscara,
//! rectángulo de área mínima (`cv2.minAreaRect`), puntaje de la caja y expansión con esquinas
//! redondeadas (pyclipper, `JT_ROUND`).

pub type Pt = [f64; 2];

/// Contornos de la máscara binaria (como `cv2.findContours(RETR_LIST)`): por cada componente
/// 8-conexa de primer plano, sus píxeles de borde; por cada hueco 4-conexo, los píxeles de primer
/// plano que lo rodean. Para el rectángulo mínimo sólo importa la envolvente convexa.
pub fn contours(mask: &[u8], width: usize, height: usize) -> Vec<Vec<Pt>> {
    let mut label = vec![0u32; mask.len()];
    let mut out = vec![];
    let mut stack = vec![];
    // Primer plano (8-conexo).
    for start in 0..mask.len() {
        if mask[start] == 0 || label[start] != 0 {
            continue;
        }
        let id = out.len() as u32 + 1;
        label[start] = id;
        stack.push(start);
        let mut rows: std::collections::BTreeMap<usize, (usize, usize)> = Default::default();
        while let Some(i) = stack.pop() {
            let (x, y) = (i % width, i / width);
            let e = rows.entry(y).or_insert((x, x));
            e.0 = e.0.min(x);
            e.1 = e.1.max(x);
            for dy in -1i64..=1 {
                for dx in -1i64..=1 {
                    let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                    if nx < 0 || ny < 0 || nx >= width as i64 || ny >= height as i64 {
                        continue;
                    }
                    let j = ny as usize * width + nx as usize;
                    if mask[j] != 0 && label[j] == 0 {
                        label[j] = id;
                        stack.push(j);
                    }
                }
            }
        }
        out.push(rows.iter().flat_map(|(&y, &(a, b))| [[a as f64, y as f64], [b as f64, y as f64]]).collect());
    }
    // Huecos (fondo 4-conexo que no toca el borde).
    let mut seen = vec![false; mask.len()];
    for start in 0..mask.len() {
        if mask[start] != 0 || seen[start] {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let mut touches = false;
        let mut ring: std::collections::BTreeMap<usize, (usize, usize)> = Default::default();
        while let Some(i) = stack.pop() {
            let (x, y) = (i % width, i / width);
            if x == 0 || y == 0 || x + 1 == width || y + 1 == height {
                touches = true;
            }
            for (dx, dy) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)] {
                let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                if nx < 0 || ny < 0 || nx >= width as i64 || ny >= height as i64 {
                    continue;
                }
                let j = ny as usize * width + nx as usize;
                if mask[j] != 0 {
                    let e = ring.entry(ny as usize).or_insert((nx as usize, nx as usize));
                    e.0 = e.0.min(nx as usize);
                    e.1 = e.1.max(nx as usize);
                } else if !seen[j] {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        if !touches && !ring.is_empty() {
            out.push(ring.iter().flat_map(|(&y, &(a, b))| [[a as f64, y as f64], [b as f64, y as f64]]).collect());
        }
    }
    out
}

fn cross(o: Pt, a: Pt, b: Pt) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

/// Envolvente convexa (cadena monótona de Andrew), sentido antihorario en ejes matemáticos.
pub fn hull(points: &[Pt]) -> Vec<Pt> {
    let mut pts = points.to_vec();
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    pts.dedup();
    if pts.len() < 3 {
        return pts;
    }
    let mut lower: Vec<Pt> = vec![];
    for &p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<Pt> = vec![];
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Rectángulo de área mínima: (4 esquinas, lado menor).
pub fn min_area_rect(points: &[Pt]) -> Option<([Pt; 4], f64)> {
    let h = hull(points);
    if h.len() < 3 {
        return None;
    }
    let mut best: Option<(f64, [Pt; 4], f64)> = None;
    for i in 0..h.len() {
        let (a, b) = (h[i], h[(i + 1) % h.len()]);
        let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        if len == 0.0 {
            continue;
        }
        let u = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
        let v = [-u[1], u[0]];
        let (mut u0, mut u1, mut v0, mut v1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for p in &h {
            let (pu, pv) = (p[0] * u[0] + p[1] * u[1], p[0] * v[0] + p[1] * v[1]);
            u0 = u0.min(pu);
            u1 = u1.max(pu);
            v0 = v0.min(pv);
            v1 = v1.max(pv);
        }
        let area = (u1 - u0) * (v1 - v0);
        if best.as_ref().is_none_or(|(ba, ..)| area < *ba - 1e-9) {
            let corner = |s: f64, t: f64| [s * u[0] + t * v[0], s * u[1] + t * v[1]];
            let rect = [corner(u0, v0), corner(u1, v0), corner(u1, v1), corner(u0, v1)];
            best = Some((area, rect, (u1 - u0).min(v1 - v0)));
        }
    }
    best.map(|(_, r, s)| (r.map(|p| [p[0] as f32 as f64, p[1] as f32 as f64]), s))
}

/// `get_mini_boxes`: esquinas ordenadas arriba-izquierda, arriba-derecha, abajo-derecha,
/// abajo-izquierda, y el lado menor.
pub fn mini_box(points: &[Pt]) -> Option<([Pt; 4], f64)> {
    let (mut rect, side) = min_area_rect(points)?;
    rect.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let (i1, i4) = if rect[1][1] > rect[0][1] { (0, 1) } else { (1, 0) };
    let (i2, i3) = if rect[3][1] > rect[2][1] { (2, 3) } else { (3, 2) };
    Some(([rect[i1], rect[i2], rect[i3], rect[i4]], side))
}

/// Promedio del mapa de probabilidad dentro del polígono (`box_score_fast`).
pub fn box_score(pred: &[f32], width: usize, height: usize, quad: &[Pt; 4]) -> f64 {
    let clip = |v: f64, hi: usize| (v as i64).clamp(0, hi as i64 - 1) as usize;
    let xmin = clip(quad.iter().map(|p| p[0]).fold(f64::MAX, f64::min).floor(), width);
    let xmax = clip(quad.iter().map(|p| p[0]).fold(f64::MIN, f64::max).ceil(), width);
    let ymin = clip(quad.iter().map(|p| p[1]).fold(f64::MAX, f64::min).floor(), height);
    let ymax = clip(quad.iter().map(|p| p[1]).fold(f64::MIN, f64::max).ceil(), height);
    // Vértices enteros (astype(int32) trunca), relativos a la esquina del recorte.
    let poly: Vec<Pt> =
        quad.iter().map(|p| [(p[0] - xmin as f64).trunc(), (p[1] - ymin as f64).trunc()]).collect();
    let (mut sum, mut count) = (0.0f64, 0usize);
    for y in 0..=(ymax - ymin) {
        let yf = y as f64;
        let (mut lo, mut hi) = (f64::MAX, f64::MIN);
        for i in 0..4 {
            let (a, b) = (poly[i], poly[(i + 1) % 4]);
            if (a[1] <= yf && yf <= b[1]) || (b[1] <= yf && yf <= a[1]) {
                if a[1] == b[1] {
                    lo = lo.min(a[0].min(b[0]));
                    hi = hi.max(a[0].max(b[0]));
                } else {
                    let x = a[0] + (yf - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
                    lo = lo.min(x);
                    hi = hi.max(x);
                }
            }
        }
        if lo > hi {
            continue;
        }
        let x0 = lo.round().max(0.0) as usize;
        let x1 = (hi.round() as i64).min((xmax - xmin) as i64);
        for x in x0 as i64..=x1 {
            sum += pred[(ymin + y) * width + xmin + x as usize] as f64;
            count += 1;
        }
    }
    if count == 0 {
        0.0
    } else {
        sum / count as f64
    }
}

fn polygon_area_length(p: &[Pt]) -> (f64, f64) {
    let (mut area, mut len) = (0.0, 0.0);
    for i in 0..p.len() {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        area += a[0] * b[1] - b[0] * a[1];
        len += ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
    }
    (area.abs() / 2.0, len)
}

fn clipper_round(v: f64) -> f64 {
    if v < 0.0 {
        (v - 0.5).trunc()
    } else {
        (v + 0.5).trunc()
    }
}

/// `unclip`: expande la caja `area * ratio / perímetro` con esquinas redondeadas, como
/// `pyclipper.PyclipperOffset` (JT_ROUND, ET_CLOSEDPOLYGON, ArcTolerance 0.25).
pub fn unclip(quad: &[Pt; 4], ratio: f64) -> Vec<Pt> {
    let (area, length) = polygon_area_length(quad);
    if length == 0.0 {
        return vec![];
    }
    let delta = area * ratio / length;
    let mut src: Vec<Pt> = quad.iter().map(|p| [p[0].trunc(), p[1].trunc()]).collect();
    src.dedup();
    while src.len() > 1 && src.first() == src.last() {
        src.pop();
    }
    if src.len() < 3 {
        return vec![];
    }
    // Clipper: Area >= 0 es la orientación "positiva"; si no, se invierte el polígono.
    let mut a = 0.0;
    for i in 0..src.len() {
        let j = (i + src.len() - 1) % src.len();
        a += (src[j][0] + src[i][0]) * (src[j][1] - src[i][1]);
    }
    if -a * 0.5 < 0.0 {
        src.reverse();
    }
    let tol = if 0.25 > delta.abs() * 0.25 { delta.abs() * 0.25 } else { 0.25 };
    let mut steps = std::f64::consts::PI / (1.0 - tol / delta.abs()).acos();
    if steps > delta.abs() * std::f64::consts::PI {
        steps = delta.abs() * std::f64::consts::PI;
    }
    let two_pi = 2.0 * std::f64::consts::PI;
    let (sin, cos, steps_per_rad) = ((two_pi / steps).sin(), (two_pi / steps).cos(), steps / two_pi);
    let n = src.len();
    let normals: Vec<Pt> = (0..n)
        .map(|j| {
            let (p, q) = (src[j], src[(j + 1) % n]);
            let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
            let f = (dx * dx + dy * dy).sqrt();
            if f == 0.0 {
                [0.0, 0.0]
            } else {
                [dy / f, -dx / f]
            }
        })
        .collect();
    let mut out = vec![];
    let at = |j: usize, nrm: Pt| [clipper_round(src[j][0] + nrm[0] * delta), clipper_round(src[j][1] + nrm[1] * delta)];
    let mut k = n - 1;
    for j in 0..n {
        let mut sin_a = normals[k][0] * normals[j][1] - normals[j][0] * normals[k][1];
        if (sin_a * delta).abs() < 1.0 {
            let cos_a = normals[k][0] * normals[j][0] + normals[j][1] * normals[k][1];
            if cos_a > 0.0 {
                out.push(at(j, normals[k]));
                continue;
            }
        } else {
            sin_a = sin_a.clamp(-1.0, 1.0);
        }
        if sin_a * delta < 0.0 {
            out.push(at(j, normals[k]));
            out.push(src[j]);
            out.push(at(j, normals[j]));
        } else {
            let ang = sin_a.atan2(normals[k][0] * normals[j][0] + normals[k][1] * normals[j][1]);
            let count = ((steps_per_rad * ang.abs()).round() as i64).max(1);
            let (mut x, mut y) = (normals[k][0], normals[k][1]);
            for _ in 0..count {
                out.push(at(j, [x, y]));
                let x2 = x;
                x = x * cos - sin * y;
                y = x2 * sin + y * cos;
            }
            out.push(at(j, normals[j]));
        }
        k = j;
    }
    out
}

/// `order_points_clockwise` + `clip_det_res`.
pub fn order_clockwise(quad: &[Pt; 4], width: usize, height: usize) -> [Pt; 4] {
    let mut idx = [0usize, 1, 2, 3];
    idx.sort_by(|&a, &b| quad[a][0].total_cmp(&quad[b][0]));
    let mut left = [quad[idx[0]], quad[idx[1]]];
    let mut right = [quad[idx[2]], quad[idx[3]]];
    left.sort_by(|a, b| a[1].total_cmp(&b[1]));
    right.sort_by(|a, b| a[1].total_cmp(&b[1]));
    let clip = |p: Pt| [p[0].clamp(0.0, width as f64 - 1.0).trunc(), p[1].clamp(0.0, height as f64 - 1.0).trunc()];
    [clip(left[0]), clip(right[0]), clip(right[1]), clip(left[1])]
}

pub fn dist(a: Pt, b: Pt) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_of_axis_aligned_blob() {
        let pts: Vec<Pt> = (0..=10).flat_map(|x| [[x as f64, 2.0], [x as f64, 6.0]]).collect();
        let (b, side) = mini_box(&pts).unwrap();
        assert_eq!(b, [[0.0, 2.0], [10.0, 2.0], [10.0, 6.0], [0.0, 6.0]]);
        assert_eq!(side, 4.0);
    }

    #[test]
    fn unclip_like_pyclipper() {
        // pyclipper: [[0.7,0.7],[10.6,0.2],[10.9,5.5],[0.2,5.9]] con delta 2 ->
        // envolvente de x en [-2, 12] e y en [-2, 7].
        let quad = [[0.7, 0.7], [10.6, 0.2], [10.9, 5.5], [0.2, 5.9]];
        let (area, len) = polygon_area_length(&quad);
        let out = unclip(&quad, 2.0 * len / area);
        let xs: Vec<f64> = out.iter().map(|p| p[0]).collect();
        let ys: Vec<f64> = out.iter().map(|p| p[1]).collect();
        assert_eq!(xs.iter().cloned().fold(f64::MAX, f64::min), -2.0);
        assert_eq!(xs.iter().cloned().fold(f64::MIN, f64::max), 12.0);
        assert_eq!(ys.iter().cloned().fold(f64::MIN, f64::max), 7.0);
    }

    #[test]
    fn hole_and_blob_contours() {
        // Anillo 5x5 con hueco 1x1 en el centro, más un punto aislado.
        let (w, h) = (9, 7);
        let mut m = vec![0u8; w * h];
        for y in 1..6 {
            for x in 1..6 {
                m[y * w + x] = 1;
            }
        }
        m[3 * w + 3] = 0;
        m[3 * w + 7] = 1;
        assert_eq!(contours(&m, w, h).len(), 3);
    }
}
