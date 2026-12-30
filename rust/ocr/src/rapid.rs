//! RapidOCR (PP-OCR en ONNX) con onnxruntime cargado en tiempo de ejecución. Port del flujo de
//! `rapidocr` 3.x con su configuración por defecto: detección DB, clasificador de 180° y
//! reconocimiento CTC. Usa los mismos modelos que la versión Python; nunca descarga nada.

use crate::geom::{self, Pt};
use crate::image::{perspective, Image};
use ort::session::builder::GraphOptimizationLevel;
use ort::execution_providers::CPUExecutionProvider;
use ort::session::{RunOptions, Session};
use std::sync::atomic::{AtomicBool, Ordering};
use ort::value::Tensor;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const MIN_SIDE: usize = 30;
const MAX_SIDE: usize = 2000;
const WIDTH_HEIGHT_RATIO: f64 = 8.0;
const MIN_HEIGHT: usize = 30;
const DET_LIMIT: usize = 736;
const DET_THRESH: f32 = 0.3;
const BOX_THRESH: f64 = 0.5;
const MAX_CANDIDATES: usize = 1000;
const UNCLIP_RATIO: f64 = 1.6;
const MIN_SIZE: f64 = 3.0;
const CLS_SHAPE: (usize, usize) = (48, 192);
const CLS_BATCH: usize = 6;
const CLS_THRESH: f32 = 0.9;
const REC_SHAPE: (usize, usize) = (48, 320);
const REC_BATCH: usize = 6;
const TEXT_SCORE: f64 = 0.5;
const SORT_Y_THRESHOLD: f64 = 10.0;

pub struct Models {
    pub det: PathBuf,
    pub rec: PathBuf,
    pub cls: PathBuf,
}

/// Modelos incluidos (`*det*.onnx`, `*rec*.onnx`, `*cls*.onnx`) en la primera carpeta que los
/// tenga todos. Si falta alguno el motor queda desactivado.
pub fn find_models(dirs: &[PathBuf]) -> Option<Models> {
    dirs.iter().find_map(|dir| {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).collect();
        files.sort();
        let pick = |tag: &str| {
            files
                .iter()
                .find(|p| {
                    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    name.ends_with(".onnx") && name.contains(tag)
                })
                .cloned()
        };
        Some(Models { det: pick("det")?, rec: pick("rec")?, cls: pick("cls")? })
    })
}

/// Biblioteca de onnxruntime: `ANONIMIZE_ONNXRUNTIME` o junto a la aplicación.
pub fn find_runtime(dirs: &[PathBuf]) -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("ANONIMIZE_ONNXRUNTIME").map(PathBuf::from) {
        return p.is_file().then_some(p);
    }
    let names: &[&str] = if cfg!(windows) {
        &["onnxruntime.dll"]
    } else if cfg!(target_os = "macos") {
        &["libonnxruntime.dylib"]
    } else {
        &["libonnxruntime.so"]
    };
    dirs.iter().flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.is_file())
}

fn init_runtime(path: &Path) -> Result<(), String> {
    static INIT: OnceLock<Result<(), String>> = OnceLock::new();
    INIT.get_or_init(|| {
        ort::init_from(path.to_string_lossy().to_string())
            .with_name("anonimize-ocr")
            .commit()
            .map(|_| ())
            .map_err(|_| "onnxruntime_unavailable".to_string())
    })
    .clone()
}

pub struct Rapid {
    det: Mutex<Session>,
    cls: Mutex<Session>,
    rec: Mutex<Session>,
    chars: Vec<String>,
}

/// Una línea reconocida: caja (4 esquinas en píxeles de la imagen de entrada) y texto.
pub type Detection = ([Pt; 4], String);

fn err<E>(_: E) -> String {
    "rapidocr_failed".into() // sin detalles: podrían incluir datos de la imagen
}

/// Una pasada de OCR: sus opciones de ONNX Runtime (para cortarla) y la bandera de cancelar.
struct Run<'a> {
    options: RunOptions,
    cancel: Option<&'a AtomicBool>,
}

impl Run<'_> {
    fn check(&self) -> Result<(), String> {
        match self.cancel {
            Some(c) if c.load(Ordering::Relaxed) => Err("cancelled".into()),
            _ => Ok(()),
        }
    }
}

impl Rapid {
    pub fn load(models: &Models, runtime: &Path, threads: Option<usize>) -> Result<Self, String> {
        init_runtime(runtime)?;
        let open = |path: &Path| -> Result<Session, String> {
            // Sin arena de memoria de la CPU, como RapidOCR (`enable_cpu_mem_arena: false`): la
            // arena conserva el pico de cada imagen (en Windows, +~500 MB tras un lote de OCR).
            let mut b = Session::builder()
                .map_err(err)?
                .with_optimization_level(GraphOptimizationLevel::Level3)
                .map_err(err)?
                .with_execution_providers([CPUExecutionProvider::default().with_arena_allocator(false).build()])
                .map_err(err)?;
            if let Some(n) = threads {
                b = b.with_intra_threads(n).map_err(err)?.with_inter_threads(1).map_err(err)?;
            }
            b.commit_from_file(path).map_err(|_| "rapidocr_models_missing".to_string())
        };
        let rec = open(&models.rec)?;
        let chars_meta = rec.metadata().map_err(err)?.custom("character").map_err(err)?.ok_or("rapidocr_no_dictionary")?;
        let mut chars = vec!["blank".to_string()];
        chars.extend(crate::py_splitlines(&chars_meta).into_iter().map(str::to_string));
        chars.push(" ".into());
        Ok(Rapid { det: Mutex::new(open(&models.det)?), cls: Mutex::new(open(&models.cls)?), rec: Mutex::new(rec), chars })
    }

    fn infer(session: &Mutex<Session>, run: &Run, shape: [usize; 4], data: Vec<f32>) -> Result<(Vec<usize>, Vec<f32>), String> {
        run.check()?;
        let tensor = Tensor::from_array((shape.map(|d| d as i64).to_vec(), data)).map_err(err)?;
        let mut s = session.lock().map_err(err)?;
        let outputs = s.run_with_options(ort::inputs![tensor], &run.options).map_err(|e| run.check().err().unwrap_or_else(|| err(e)))?;
        let (dims, values) = outputs[0].try_extract_tensor::<f32>().map_err(err)?;
        Ok((dims.iter().map(|&d| d as usize).collect(), values.to_vec()))
    }

    /// Reconoce la imagen RGB y devuelve las líneas en el mismo orden que RapidOCR.
    pub fn run(&self, image: &Image) -> Result<Vec<Detection>, String> {
        self.run_until(image, None)
    }

    /// Como `run`; si `cancel` pasa a true, la inferencia en curso se corta (ONNX Runtime
    /// `RunOptions::terminate`) y vuelve `cancelled` enseguida.
    pub fn run_until(&self, image: &Image, cancel: Option<&AtomicBool>) -> Result<Vec<Detection>, String> {
        let run = Run { options: RunOptions::new().map_err(err)?, cancel };
        let done = AtomicBool::new(false);
        std::thread::scope(|s| {
            if let Some(flag) = cancel {
                let (run, done) = (&run, &done);
                s.spawn(move || {
                    while !done.load(Ordering::Relaxed) {
                        if flag.load(Ordering::Relaxed) {
                            let _ = run.options.terminate();
                            return;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                });
            }
            let out = self.run_inner(image, &run);
            done.store(true, Ordering::Relaxed);
            out
        })
    }

    fn run_inner(&self, image: &Image, run: &Run) -> Result<Vec<Detection>, String> {
        let (ori_w, ori_h) = (image.width, image.height);
        // resize_image_within_bounds
        let mut img = image.clone();
        if img.width.max(img.height) > MAX_SIDE {
            img = resize_side(&img, MAX_SIDE as f64 / img.width.max(img.height) as f64);
        }
        if img.width.min(img.height) < MIN_SIDE {
            img = resize_side(&img, MIN_SIDE as f64 / img.width.min(img.height) as f64);
        }
        if img.width == 0 || img.height == 0 {
            return Ok(vec![]);
        }
        let (ratio_h, ratio_w) = (ori_h as f64 / img.height as f64, ori_w as f64 / img.width as f64);
        // apply_vertical_padding
        let (h, w) = (img.height, img.width);
        let mut pad = 0;
        if h <= MIN_HEIGHT || w as f64 / h as f64 > WIDTH_HEIGHT_RATIO {
            let new_h = ((w as f64 / WIDTH_HEIGHT_RATIO) as usize).max(MIN_HEIGHT) * 2;
            pad = new_h.abs_diff(h) / 2;
            img = img.pad_vertical(pad);
        }
        let boxes = self.detect(&img, run)?;
        if boxes.is_empty() {
            return Ok(vec![]);
        }
        let crops: Vec<Image> = boxes.iter().map(|b| crop(&img, b)).collect();
        let crops = self.classify(crops, run)?;
        let texts = self.recognize(&crops, run)?;
        let mut out = vec![];
        for (b, (text, score)) in boxes.iter().zip(texts) {
            if text.trim().is_empty() || score < TEXT_SCORE {
                continue;
            }
            let mapped = b.map(|p| {
                let x = ((p[0] - 0.0) * ratio_w).max(0.0).min(ori_w as f64);
                let y = ((p[1] - pad as f64) * ratio_h).max(0.0).min(ori_h as f64);
                [x, y]
            });
            out.push((mapped, text));
        }
        Ok(out)
    }

    fn detect(&self, img: &Image, run: &Run) -> Result<Vec<[Pt; 4]>, String> {
        let (h, w) = (img.height, img.width);
        let ratio = if h.min(w) < DET_LIMIT { DET_LIMIT as f64 / h.min(w) as f64 } else { 1.0 };
        let rh = round32((h as f64 * ratio) as usize);
        let rw = round32((w as f64 * ratio) as usize);
        if rh == 0 || rw == 0 {
            return Ok(vec![]);
        }
        let resized = img.resize_linear(rw, rh);
        let (dims, pred) = Self::infer(&self.det, run, [1, 3, rh, rw], normalize_chw(&resized, rw))?;
        let (ph, pw) = (dims[2], dims[3]);
        let pred = &pred[..ph * pw];
        // Máscara binaria dilatada con un núcleo 2x2 (cada píxel toma el máximo de su vecindad
        // superior izquierda).
        let seg: Vec<bool> = pred.iter().map(|&v| v > DET_THRESH).collect();
        let mut mask = vec![0u8; ph * pw];
        for y in 0..ph {
            for x in 0..pw {
                let on = seg[y * pw + x]
                    || (x > 0 && seg[y * pw + x - 1])
                    || (y > 0 && seg[(y - 1) * pw + x])
                    || (x > 0 && y > 0 && seg[(y - 1) * pw + x - 1]);
                mask[y * pw + x] = u8::from(on);
            }
        }
        let mut boxes = vec![];
        for contour in geom::contours(&mask, pw, ph).into_iter().take(MAX_CANDIDATES) {
            let Some((quad, side)) = geom::mini_box(&contour) else { continue };
            if side < MIN_SIZE || geom::box_score(pred, pw, ph, &quad) < BOX_THRESH {
                continue;
            }
            let Some((quad, side)) = geom::mini_box(&geom::unclip(&quad, UNCLIP_RATIO)) else { continue };
            if side < MIN_SIZE + 2.0 {
                continue;
            }
            let scale = |v: f64, from: usize, to: usize| {
                ((v as f32 / from as f32 * to as f32).round_ties_even() as f64).clamp(0.0, to as f64)
            };
            let quad = quad.map(|p| [scale(p[0], pw, w), scale(p[1], ph, h)]);
            let quad = geom::order_clockwise(&quad, w, h);
            if (geom::dist(quad[0], quad[1]) as i64) <= 3 || (geom::dist(quad[0], quad[3]) as i64) <= 3 {
                continue;
            }
            boxes.push(quad);
        }
        // sorted_boxes: por y; líneas con saltos >= 10 px; dentro de cada línea, por x.
        boxes.sort_by(|a, b| a[0][1].total_cmp(&b[0][1]));
        let mut line = 0usize;
        let mut keyed: Vec<(usize, [Pt; 4])> = vec![];
        for (i, b) in boxes.iter().enumerate() {
            if i > 0 && b[0][1] - boxes[i - 1][0][1] >= SORT_Y_THRESHOLD {
                line += 1;
            }
            keyed.push((line, *b));
        }
        keyed.sort_by(|a, b| a.0.cmp(&b.0).then(a.1[0][0].total_cmp(&b.1[0][0])));
        Ok(keyed.into_iter().map(|(_, b)| b).collect())
    }

    fn classify(&self, mut crops: Vec<Image>, run: &Run) -> Result<Vec<Image>, String> {
        let (ch, cw) = CLS_SHAPE;
        let order = by_ratio(&crops);
        for batch in order.chunks(CLS_BATCH) {
            let mut data = Vec::with_capacity(batch.len() * 3 * ch * cw);
            for &i in batch {
                let mut img = crops[i].clone();
                let keep = (img.height as f64 * cw as f64 / ch as f64).ceil() as usize;
                if img.width > keep {
                    img = img.crop_columns((img.width - keep) / 2, keep);
                }
                data.extend(resize_norm(&img, ch, cw));
            }
            let (dims, probs) = Self::infer(&self.cls, run, [batch.len(), 3, ch, cw], data)?;
            let n = dims.get(1).copied().unwrap_or(2);
            for (row, &i) in batch.iter().enumerate() {
                let p = &probs[row * n..(row + 1) * n];
                let best = argmax(p);
                if best == 1 && p[1] > CLS_THRESH {
                    crops[i] = crops[i].rot180();
                }
            }
        }
        Ok(crops)
    }

    fn recognize(&self, crops: &[Image], run: &Run) -> Result<Vec<(String, f64)>, String> {
        let (rh, rw) = REC_SHAPE;
        let order = by_ratio(crops);
        let mut out = vec![(String::new(), 0.0); crops.len()];
        for batch in order.chunks(REC_BATCH) {
            let max_ratio = batch.iter().map(|&i| ratio(&crops[i])).fold(rw as f64 / rh as f64, f64::max);
            let width = (rh as f64 * max_ratio) as usize;
            let mut data = Vec::with_capacity(batch.len() * 3 * rh * width);
            for &i in batch {
                data.extend(resize_norm(&crops[i], rh, width));
            }
            let (dims, logits) = Self::infer(&self.rec, run, [batch.len(), 3, rh, width], data)?;
            let (steps, vocab) = (dims[1], dims[2]);
            for (row, &i) in batch.iter().enumerate() {
                let mut text = String::new();
                let mut confs = vec![];
                let mut prev = usize::MAX;
                for t in 0..steps {
                    let p = &logits[(row * steps + t) * vocab..(row * steps + t + 1) * vocab];
                    let idx = argmax(p);
                    if idx != prev && idx != 0 {
                        text.push_str(self.chars.get(idx).map_or("", String::as_str));
                        confs.push((p[idx] as f64 * 1e5).round_ties_even() / 1e5);
                    }
                    prev = idx;
                }
                let score = if confs.is_empty() { 0.0 } else { confs.iter().sum::<f64>() / confs.len() as f64 };
                out[i] = (text, (score * 1e5).round_ties_even() / 1e5);
            }
        }
        Ok(out)
    }
}

fn round32(v: usize) -> usize {
    ((v as f64 / 32.0).round_ties_even() * 32.0) as usize
}

fn resize_side(img: &Image, ratio: f64) -> Image {
    let rh = round32((img.height as f64 * ratio) as usize);
    let rw = round32((img.width as f64 * ratio) as usize);
    if rh == 0 || rw == 0 {
        return Image::new(0, 0, img.channels);
    }
    img.resize_linear(rw, rh)
}

/// (x / 255 - 0.5) / 0.5 en orden CHW.
fn normalize_chw(img: &Image, out_w: usize) -> Vec<f32> {
    let (h, c) = (img.height, img.channels);
    let mut out = vec![0f32; c * h * out_w];
    for k in 0..c {
        for y in 0..h {
            for x in 0..img.width {
                let v = img.data[(y * img.width + x) * c + k] as f32;
                out[(k * h + y) * out_w + x] = (v * (1.0 / 255.0) - 0.5) / 0.5;
            }
        }
    }
    out
}

/// `resize_norm_img` de clasificación y reconocimiento: alto fijo, ancho proporcional hasta
/// `width`, relleno con ceros.
fn resize_norm(img: &Image, height: usize, width: usize) -> Vec<f32> {
    let r = img.width as f64 / img.height as f64;
    let resized_w = if (height as f64 * r).ceil() as usize > width { width } else { (height as f64 * r).ceil() as usize };
    let resized = img.resize_linear(resized_w.max(1), height);
    let (c, mut out) = (img.channels, vec![0f32; img.channels * height * width]);
    for k in 0..c {
        for y in 0..height {
            for x in 0..resized.width.min(width) {
                let v = resized.data[(y * resized.width + x) * c + k] as f32 / 255.0;
                out[(k * height + y) * width + x] = (v - 0.5) / 0.5;
            }
        }
    }
    out
}

fn ratio(img: &Image) -> f64 {
    img.width as f64 / img.height as f64
}

fn by_ratio(crops: &[Image]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..crops.len()).collect();
    order.sort_by(|&a, &b| ratio(&crops[a]).total_cmp(&ratio(&crops[b])));
    order
}

fn argmax(v: &[f32]) -> usize {
    let mut best = 0;
    for (i, &x) in v.iter().enumerate() {
        if x > v[best] {
            best = i;
        }
    }
    best
}

/// `get_rotate_crop_image`: endereza la caja con una transformación de perspectiva.
fn crop(img: &Image, quad: &[Pt; 4]) -> Image {
    let w = geom::dist(quad[0], quad[1]).max(geom::dist(quad[2], quad[3])) as usize;
    let h = geom::dist(quad[0], quad[3]).max(geom::dist(quad[1], quad[2])) as usize;
    let (w, h) = (w.max(1), h.max(1));
    let std = [[0.0, 0.0], [w as f64, 0.0], [w as f64, h as f64], [0.0, h as f64]];
    let inv = perspective(&std, quad);
    let out = img.warp_perspective_cubic(&inv, w, h);
    if out.height as f64 / out.width as f64 >= 1.5 {
        out.rot90()
    } else {
        out
    }
}
