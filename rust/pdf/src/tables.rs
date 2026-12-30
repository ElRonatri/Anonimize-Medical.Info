//! Tablas a partir de las líneas dibujadas (port de `TableFinder` de pdfplumber con la
//! estrategia "lines" y sus valores por omisión).

use crate::layout::{Char, Edge, Orientation};
use crate::words::{cell_text, cluster_by};
use std::collections::{HashMap, HashSet};

const SNAP: f64 = 3.0;
const JOIN: f64 = 3.0;
const EDGE_MIN_LENGTH: f64 = 3.0;
const EDGE_MIN_PREFILTER: f64 = 1.0;
const INTERSECTION: f64 = 3.0;

pub type BBox = (f64, f64, f64, f64); // x0, top, x1, bottom

fn length(e: &Edge) -> f64 {
    if e.orientation == Orientation::V { e.height() } else { e.width() }
}

/// Clave exacta de un número (para comparar y usar en tablas hash como Python).
fn k(v: f64) -> u64 {
    (v + 0.0).to_bits()
}

type Point = (u64, u64);

fn snap(edges: Vec<Edge>) -> Vec<Edge> {
    let (v, h): (Vec<Edge>, Vec<Edge>) = edges.into_iter().partition(|e| e.orientation == Orientation::V);
    let mut out = vec![];
    for (group, vertical) in [(v, true), (h, false)] {
        let key = |e: &Edge| if vertical { e.x0 } else { e.top };
        for cluster in cluster_by(&group, key, SNAP) {
            let avg = cluster.iter().map(|&i| key(&group[i])).sum::<f64>() / cluster.len() as f64;
            for i in cluster {
                let mut e = group[i];
                let d = avg - key(&e);
                if vertical {
                    e.x0 += d;
                    e.x1 += d;
                } else {
                    e.top += d;
                    e.bottom += d;
                }
                out.push(e);
            }
        }
    }
    out
}

fn join_group(mut edges: Vec<Edge>, horizontal: bool) -> Vec<Edge> {
    let lo = |e: &Edge| if horizontal { e.x0 } else { e.top };
    let hi = |e: &Edge| if horizontal { e.x1 } else { e.bottom };
    edges.sort_by(|a, b| lo(a).total_cmp(&lo(b)));
    let mut joined: Vec<Edge> = vec![edges[0]];
    for e in edges.into_iter().skip(1) {
        let last = joined.last_mut().unwrap();
        if lo(&e) <= hi(last) + JOIN {
            if hi(&e) > hi(last) {
                if horizontal { last.x1 = e.x1 } else { last.bottom = e.bottom }
            }
        } else {
            joined.push(e);
        }
    }
    joined
}

fn merge_edges(edges: Vec<Edge>) -> Vec<Edge> {
    let mut edges = snap(edges);
    // sorted(key=(orientation, posición)) y groupby: "h" antes que "v".
    let group_key = |e: &Edge| match e.orientation {
        Orientation::H => (0u8, e.top),
        Orientation::V => (1u8, e.x0),
    };
    edges.sort_by(|a, b| group_key(a).partial_cmp(&group_key(b)).unwrap());
    let mut out = vec![];
    let mut i = 0;
    while i < edges.len() {
        let key = group_key(&edges[i]);
        let mut j = i;
        while j < edges.len() && group_key(&edges[j]) == key {
            j += 1;
        }
        out.extend(join_group(edges[i..j].to_vec(), key.0 == 0));
        i = j;
    }
    out
}

pub fn table_edges(page_edges: &[Edge]) -> Vec<Edge> {
    let keep = |o: Orientation| page_edges.iter().filter(move |e| e.orientation == o && length(e) >= EDGE_MIN_PREFILTER);
    let edges: Vec<Edge> = keep(Orientation::V).chain(keep(Orientation::H)).copied().collect();
    merge_edges(edges).into_iter().filter(|e| length(e) >= EDGE_MIN_LENGTH).collect()
}

struct Hit {
    v: HashSet<[u64; 4]>,
    h: HashSet<[u64; 4]>,
}

fn bbox_key(e: &Edge) -> [u64; 4] {
    [k(e.x0), k(e.top), k(e.x1), k(e.bottom)]
}

fn intersections(edges: &[Edge]) -> HashMap<Point, Hit> {
    let mut v: Vec<&Edge> = edges.iter().filter(|e| e.orientation == Orientation::V).collect();
    let mut h: Vec<&Edge> = edges.iter().filter(|e| e.orientation == Orientation::H).collect();
    v.sort_by(|a, b| (a.x0, a.top).partial_cmp(&(b.x0, b.top)).unwrap());
    h.sort_by(|a, b| (a.top, a.x0).partial_cmp(&(b.top, b.x0)).unwrap());
    let mut out: HashMap<Point, Hit> = HashMap::new();
    for ve in &v {
        for he in &h {
            if ve.top <= he.top + INTERSECTION
                && ve.bottom >= he.top - INTERSECTION
                && ve.x0 >= he.x0 - INTERSECTION
                && ve.x0 <= he.x1 + INTERSECTION
            {
                let hit = out.entry((k(ve.x0), k(he.top))).or_insert_with(|| Hit { v: HashSet::new(), h: HashSet::new() });
                hit.v.insert(bbox_key(ve));
                hit.h.insert(bbox_key(he));
            }
        }
    }
    out
}

fn cells(points_map: &HashMap<Point, Hit>) -> Vec<BBox> {
    let f = f64::from_bits;
    let mut points: Vec<Point> = points_map.keys().copied().collect();
    points.sort_by(|a, b| (f(a.0), f(a.1)).partial_cmp(&(f(b.0), f(b.1))).unwrap());
    let connects = |p1: &Point, p2: &Point| {
        let (a, b) = (&points_map[p1], &points_map[p2]);
        (p1.0 == p2.0 && !a.v.is_disjoint(&b.v)) || (p1.1 == p2.1 && !a.h.is_disjoint(&b.h))
    };
    let mut out = vec![];
    for (i, pt) in points.iter().enumerate() {
        if i == points.len() - 1 {
            break;
        }
        let rest = &points[i + 1..];
        let below: Vec<&Point> = rest.iter().filter(|p| p.0 == pt.0).collect();
        let right: Vec<&Point> = rest.iter().filter(|p| p.1 == pt.1).collect();
        'found: for below_pt in &below {
            if !connects(pt, below_pt) {
                continue;
            }
            for right_pt in &right {
                if !connects(pt, right_pt) {
                    continue;
                }
                let corner = (right_pt.0, below_pt.1);
                if points_map.contains_key(&corner) && connects(&corner, right_pt) && connects(&corner, below_pt) {
                    out.push((f(pt.0), f(pt.1), f(corner.0), f(corner.1)));
                    break 'found;
                }
            }
        }
    }
    out
}

fn corners(c: &BBox) -> [Point; 4] {
    [(k(c.0), k(c.1)), (k(c.0), k(c.3)), (k(c.2), k(c.1)), (k(c.2), k(c.3))]
}

fn cells_to_tables(cells: Vec<BBox>) -> Vec<Vec<BBox>> {
    let mut remaining = cells;
    let mut current_corners: HashSet<Point> = HashSet::new();
    let mut current: Vec<BBox> = vec![];
    let mut tables: Vec<Vec<BBox>> = vec![];
    while !remaining.is_empty() {
        let initial = current.len();
        let snapshot = remaining.clone();
        for cell in snapshot {
            let cs = corners(&cell);
            if current.is_empty() || cs.iter().any(|c| current_corners.contains(c)) {
                current_corners.extend(cs);
                current.push(cell);
                let pos = remaining.iter().position(|c| *c == cell).unwrap();
                remaining.remove(pos);
            }
        }
        if current.len() == initial {
            tables.push(std::mem::take(&mut current));
            current_corners.clear();
        }
    }
    if !current.is_empty() {
        tables.push(current);
    }
    let min_key = |t: &Vec<BBox>| t.iter().map(|c| (c.1, c.0)).fold((f64::MAX, f64::MAX), |a, b| if b < a { b } else { a });
    tables.sort_by(|a, b| min_key(a).partial_cmp(&min_key(b)).unwrap());
    tables.retain(|t| t.len() > 1);
    tables
}

pub struct Table {
    pub cells: Vec<BBox>,
}

impl Table {
    pub fn bbox(&self) -> BBox {
        self.cells.iter().fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |a, c| {
            (a.0.min(c.0), a.1.min(c.1), a.2.max(c.2), a.3.max(c.3))
        })
    }

    /// Filas de celdas como `Table.rows`: `None` donde falta una celda.
    fn rows(&self) -> Vec<Vec<Option<BBox>>> {
        let mut sorted = self.cells.clone();
        sorted.sort_by(|a, b| (a.1, a.0).partial_cmp(&(b.1, b.0)).unwrap());
        let mut xs: Vec<f64> = self.cells.iter().map(|c| c.0).collect();
        xs.sort_by(f64::total_cmp);
        xs.dedup();
        let mut rows = vec![];
        let mut i = 0;
        while i < sorted.len() {
            let top = sorted[i].1;
            let mut xdict: HashMap<u64, BBox> = HashMap::new();
            while i < sorted.len() && sorted[i].1 == top {
                xdict.insert(k(sorted[i].0), sorted[i]);
                i += 1;
            }
            rows.push(xs.iter().map(|x| xdict.get(&k(*x)).copied()).collect());
        }
        rows
    }

    /// `Table.extract()`: texto de cada celda (`None` si la celda no existe).
    pub fn extract(&self, chars: &[Char]) -> Vec<Vec<Option<String>>> {
        let inside = |c: &Char, b: &BBox| {
            let v = (c.top + c.bottom) / 2.0;
            let h = (c.x0 + c.x1) / 2.0;
            h >= b.0 && h < b.2 && v >= b.1 && v < b.3
        };
        let mut out = vec![];
        for row in self.rows() {
            let present: Vec<BBox> = row.iter().flatten().copied().collect();
            let rb = present.iter().fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |a, c| {
                (a.0.min(c.0), a.1.min(c.1), a.2.max(c.2), a.3.max(c.3))
            });
            let row_chars: Vec<&Char> = chars.iter().filter(|c| inside(c, &rb)).collect();
            out.push(
                row.iter()
                    .map(|cell| {
                        cell.map(|cb| {
                            let cs: Vec<Char> = row_chars.iter().filter(|c| inside(c, &cb)).map(|c| (*c).clone()).collect();
                            if cs.is_empty() { String::new() } else { cell_text(&cs) }
                        })
                    })
                    .collect(),
            );
        }
        out
    }
}

pub fn find_tables(page_edges: &[Edge]) -> Vec<Table> {
    let edges = table_edges(page_edges);
    let points = intersections(&edges);
    cells_to_tables(cells(&points)).into_iter().map(|cells| Table { cells }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(x0: f64, x1: f64, y: f64) -> Edge {
        Edge { x0, x1, top: y, bottom: y, orientation: Orientation::H }
    }
    fn v(x: f64, top: f64, bottom: f64) -> Edge {
        Edge { x0: x, x1: x, top, bottom, orientation: Orientation::V }
    }

    #[test]
    fn grid_of_two_by_two() {
        let edges = vec![
            h(0.0, 100.0, 0.0), h(0.0, 100.0, 20.0), h(0.0, 100.0, 40.0),
            v(0.0, 0.0, 40.0), v(50.0, 0.0, 40.0), v(100.0, 0.0, 40.0),
        ];
        let tables = find_tables(&edges);
        assert_eq!(tables.len(), 1);
        assert_eq!(tables[0].cells.len(), 4);
        assert_eq!(tables[0].bbox(), (0.0, 0.0, 100.0, 40.0));
    }
}
