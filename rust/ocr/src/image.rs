//! Imágenes en memoria (8 bits, 1 o 3 canales) y las operaciones de OpenCV/PIL que usa el OCR.
//! Nada se escribe en disco.

#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub channels: usize,
    pub data: Vec<u8>,
}

impl Image {
    pub fn new(width: usize, height: usize, channels: usize) -> Self {
        Image { width, height, channels, data: vec![0; width * height * channels] }
    }

    #[inline]
    pub fn px(&self, x: usize, y: usize) -> &[u8] {
        let i = (y * self.width + x) * self.channels;
        &self.data[i..i + self.channels]
    }

    /// Escala de grises como `PIL.Image.convert("L")` (ITU-R 601-2 en punto fijo).
    pub fn to_gray(&self) -> Image {
        if self.channels == 1 {
            return self.clone();
        }
        let data = self
            .data
            .chunks(3)
            .map(|p| ((p[0] as u32 * 19595 + p[1] as u32 * 38470 + p[2] as u32 * 7471 + 0x8000) >> 16) as u8)
            .collect();
        Image { width: self.width, height: self.height, channels: 1, data }
    }

    /// `np.rot90`: 90° en sentido antihorario.
    pub fn rot90(&self) -> Image {
        let (w, h, c) = (self.width, self.height, self.channels);
        let mut out = Image::new(h, w, c);
        for ny in 0..w {
            for nx in 0..h {
                let src = (nx * w + (w - 1 - ny)) * c;
                let dst = (ny * h + nx) * c;
                out.data[dst..dst + c].copy_from_slice(&self.data[src..src + c]);
            }
        }
        out
    }

    /// `cv2.rotate(img, ROTATE_180)`.
    pub fn rot180(&self) -> Image {
        let c = self.channels;
        let mut out = self.clone();
        for (dst, src) in out.data.chunks_mut(c).zip(self.data.chunks(c).rev()) {
            dst.copy_from_slice(src);
        }
        out
    }

    /// Bandas negras arriba y abajo (`cv2.copyMakeBorder` con `BORDER_CONSTANT`).
    pub fn pad_vertical(&self, pad: usize) -> Image {
        let row = self.width * self.channels;
        let mut data = vec![0u8; row * pad];
        data.extend_from_slice(&self.data);
        data.extend(std::iter::repeat_n(0u8, row * pad));
        Image { width: self.width, height: self.height + 2 * pad, channels: self.channels, data }
    }

    /// Recorte horizontal de columnas `[left, left + width)`.
    pub fn crop_columns(&self, left: usize, width: usize) -> Image {
        let c = self.channels;
        let mut out = Image::new(width, self.height, c);
        for y in 0..self.height {
            let src = (y * self.width + left) * c;
            out.data[y * width * c..(y + 1) * width * c].copy_from_slice(&self.data[src..src + width * c]);
        }
        out
    }

    /// `cv2.resize` con `INTER_LINEAR` (aritmética de punto fijo de OpenCV para 8 bits).
    pub fn resize_linear(&self, dst_w: usize, dst_h: usize) -> Image {
        if dst_w == self.width && dst_h == self.height {
            return self.clone();
        }
        if dst_w * 2 == self.width && dst_h * 2 == self.height {
            return self.halve(); // OpenCV usa INTER_AREA al reducir justo a la mitad
        }
        let c = self.channels;
        const COEF: i32 = 2048;
        let table = |src: usize, dst: usize| -> Vec<(usize, usize, i32, i32)> {
            let scale = 1.0 / (dst as f64 / src as f64);
            (0..dst)
                .map(|d| {
                    let f = ((d as f64 + 0.5) * scale - 0.5) as f32;
                    let mut s = f.floor() as i64;
                    let mut frac = f - s as f32;
                    if s < 0 {
                        s = 0;
                        frac = 0.0;
                    }
                    if s >= src as i64 - 1 {
                        s = src as i64 - 1;
                        frac = 0.0;
                    }
                    let c0 = ((1.0 - frac) * COEF as f32).round() as i32;
                    let s = s as usize;
                    (s, (s + 1).min(src - 1), c0, COEF - c0)
                })
                .collect()
        };
        let xs = table(self.width, dst_w);
        let ys = table(self.height, dst_h);
        // Pasada horizontal por fila de origen (con caché de las dos filas usadas).
        let hrow = |y: usize| -> Vec<i32> {
            let row = &self.data[y * self.width * c..(y + 1) * self.width * c];
            let mut out = Vec::with_capacity(dst_w * c);
            for &(x0, x1, a0, a1) in &xs {
                for k in 0..c {
                    out.push(row[x0 * c + k] as i32 * a0 + row[x1 * c + k] as i32 * a1);
                }
            }
            out
        };
        let mut out = Image::new(dst_w, dst_h, c);
        // Dos filas horizontales en caché: las filas de origen avanzan en orden.
        let mut slots: [(usize, Vec<i32>); 2] = [(usize::MAX, vec![]), (usize::MAX, vec![])];
        for (dy, &(y0, y1, b0, b1)) in ys.iter().enumerate() {
            for y in [y0, y1] {
                if slots[0].0 != y && slots[1].0 != y {
                    let needed = |sy: usize| sy == y0 || sy == y1;
                    let free = usize::from(needed(slots[0].0));
                    slots[free] = (y, hrow(y));
                }
            }
            let find = |y: usize| if slots[0].0 == y { &slots[0].1 } else { &slots[1].1 };
            let (r0, r1) = (find(y0), find(y1));
            let dst = &mut out.data[dy * dst_w * c..(dy + 1) * dst_w * c];
            for i in 0..dst_w * c {
                // VResizeLinear de OpenCV para uchar.
                let v = (((b0 * (r0[i] >> 4)) >> 16) + ((b1 * (r1[i] >> 4)) >> 16) + 2) >> 2;
                dst[i] = v.clamp(0, 255) as u8;
            }
        }
        out
    }

    fn halve(&self) -> Image {
        let c = self.channels;
        let (w, h) = (self.width / 2, self.height / 2);
        let mut out = Image::new(w, h, c);
        for y in 0..h {
            for x in 0..w {
                for k in 0..c {
                    let s = |dx: usize, dy: usize| self.data[((2 * y + dy) * self.width + 2 * x + dx) * c + k] as u32;
                    out.data[(y * w + x) * c + k] = ((s(0, 0) + s(1, 0) + s(0, 1) + s(1, 1) + 2) >> 2) as u8;
                }
            }
        }
        out
    }

    /// `cv2.warpPerspective(..., flags=INTER_CUBIC, borderMode=BORDER_REPLICATE)`; `inv` lleva
    /// cada píxel de destino al origen.
    pub fn warp_perspective_cubic(&self, inv: &[[f64; 3]; 3], dst_w: usize, dst_h: usize) -> Image {
        const TAB: f64 = 32.0; // INTER_TAB_SIZE de OpenCV
        let c = self.channels;
        let mut out = Image::new(dst_w, dst_h, c);
        let coeffs = |t: f64| -> [f64; 4] {
            const A: f64 = -0.75;
            let w0 = ((A * (t + 1.0) - 5.0 * A) * (t + 1.0) + 8.0 * A) * (t + 1.0) - 4.0 * A;
            let w1 = ((A + 2.0) * t - (A + 3.0)) * t * t + 1.0;
            let w2 = ((A + 2.0) * (1.0 - t) - (A + 3.0)) * (1.0 - t) * (1.0 - t) + 1.0;
            [w0, w1, w2, 1.0 - w0 - w1 - w2]
        };
        let (sw, sh) = (self.width as i64, self.height as i64);
        for dy in 0..dst_h {
            for dx in 0..dst_w {
                let (x, y) = (dx as f64, dy as f64);
                let w = inv[2][0] * x + inv[2][1] * y + inv[2][2];
                let w = if w != 0.0 { TAB / w } else { 0.0 };
                let fx = ((inv[0][0] * x + inv[0][1] * y + inv[0][2]) * w).round() as i64;
                let fy = ((inv[1][0] * x + inv[1][1] * y + inv[1][2]) * w).round() as i64;
                let (ix, iy) = (fx.div_euclid(32), fy.div_euclid(32));
                let (ax, ay) = (coeffs(fx.rem_euclid(32) as f64 / TAB), coeffs(fy.rem_euclid(32) as f64 / TAB));
                for k in 0..c {
                    let mut acc = 0.0;
                    for (j, wy) in ay.iter().enumerate() {
                        let sy = (iy - 1 + j as i64).clamp(0, sh - 1) as usize;
                        for (i, wx) in ax.iter().enumerate() {
                            let sx = (ix - 1 + i as i64).clamp(0, sw - 1) as usize;
                            acc += wy * wx * self.data[(sy * self.width + sx) * c + k] as f64;
                        }
                    }
                    out.data[(dy * dst_w + dx) * c + k] = acc.round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        out
    }

    /// PNG sin comprimir (bloques "stored" de deflate). Sólo para pasar la imagen por memoria.
    pub fn to_png(&self) -> Vec<u8> {
        let color = if self.channels == 1 { 0u8 } else { 2u8 };
        let row = self.width * self.channels;
        let mut raw = Vec::with_capacity((row + 1) * self.height);
        for y in 0..self.height {
            raw.push(0); // filtro None
            raw.extend_from_slice(&self.data[y * row..(y + 1) * row]);
        }
        let mut z = vec![0x78, 0x01];
        let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
        for (i, block) in blocks.iter().enumerate() {
            z.push(u8::from(i + 1 == blocks.len()));
            let len = block.len() as u16;
            z.extend_from_slice(&len.to_le_bytes());
            z.extend_from_slice(&(!len).to_le_bytes());
            z.extend_from_slice(block);
        }
        if blocks.is_empty() {
            z.extend_from_slice(&[1, 0, 0, 0xFF, 0xFF]);
        }
        z.extend_from_slice(&adler32(&raw).to_be_bytes());

        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut ihdr = vec![];
        ihdr.extend_from_slice(&(self.width as u32).to_be_bytes());
        ihdr.extend_from_slice(&(self.height as u32).to_be_bytes());
        ihdr.extend_from_slice(&[8, color, 0, 0, 0]);
        chunk(&mut out, b"IHDR", &ihdr);
        chunk(&mut out, b"IDAT", &z);
        chunk(&mut out, b"IEND", &[]);
        out
    }
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for block in data.chunks(5552) {
        for &x in block {
            a += x as u32;
            b += a;
        }
        a %= 65_521;
        b %= 65_521;
    }
    (b << 16) | a
}

fn crc32(parts: &[&[u8]]) -> u32 {
    let mut c = !0u32;
    for part in parts {
        for &byte in *part {
            c ^= byte as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
    }
    !c
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(&[kind, data]).to_be_bytes());
}

/// Transformación de perspectiva que lleva `from[i]` a `to[i]` (`cv2.getPerspectiveTransform`).
pub fn perspective(from: &[[f64; 2]; 4], to: &[[f64; 2]; 4]) -> [[f64; 3]; 3] {
    let mut a = [[0.0f64; 9]; 8];
    for i in 0..4 {
        let ([x, y], [u, v]) = (from[i], to[i]);
        a[i] = [x, y, 1.0, 0.0, 0.0, 0.0, -x * u, -y * u, u];
        a[i + 4] = [0.0, 0.0, 0.0, x, y, 1.0, -x * v, -y * v, v];
    }
    // Eliminación de Gauss con pivoteo parcial.
    for col in 0..8 {
        let pivot = (col..8).max_by(|&p, &q| a[p][col].abs().total_cmp(&a[q][col].abs())).unwrap_or(col);
        a.swap(col, pivot);
        let d = a[col][col];
        if d.abs() < 1e-12 {
            continue;
        }
        for v in &mut a[col][col..] {
            *v /= d;
        }
        let pivot_row = a[col];
        for (row, r) in a.iter_mut().enumerate() {
            let f = r[col];
            if row != col && f != 0.0 {
                for (v, p) in r[col..].iter_mut().zip(&pivot_row[col..]) {
                    *v -= f * p;
                }
            }
        }
    }
    let m: Vec<f64> = (0..8).map(|i| a[i][8]).collect();
    [[m[0], m[1], m[2]], [m[3], m[4], m[5]], [m[6], m[7], 1.0]]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, 1);
        for (i, v) in img.data.iter_mut().enumerate() {
            *v = (i * 7 % 256) as u8;
        }
        img
    }

    #[test]
    fn rotations() {
        let img = ramp(3, 2);
        assert_eq!(img.rot90().rot90(), img.rot180());
        assert_eq!(img.rot90().width, 2);
        assert_eq!(img.rot90().px(0, 0), img.px(2, 0)); // esquina superior derecha sube a la izquierda
    }

    #[test]
    fn identity_warp_copies() {
        let img = ramp(20, 10);
        let m = perspective(&[[0.0, 0.0], [5.0, 0.0], [5.0, 4.0], [0.0, 4.0]], &[[3.0, 2.0], [8.0, 2.0], [8.0, 6.0], [3.0, 6.0]]);
        let out = img.warp_perspective_cubic(&m, 5, 4);
        for y in 0..4 {
            for x in 0..5 {
                assert_eq!(out.px(x, y), img.px(x + 3, y + 2));
            }
        }
    }

    #[test]
    fn png_header_and_crc() {
        let png = ramp(4, 3).to_png();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(crc32(&[b"IEND"]), 0xAE42_6082);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }

    #[test]
    fn resize_keeps_flat_color() {
        let mut img = Image::new(7, 5, 3);
        img.data.fill(200);
        let out = img.resize_linear(11, 3);
        assert!(out.data.iter().all(|&v| v == 200));
    }
}
