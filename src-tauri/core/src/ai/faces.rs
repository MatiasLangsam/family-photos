//! Finds faces in a photo and turns each into a 512-number "fingerprint".
//! Detector: SCRFD (det_10g). Fingerprint: ArcFace (w600k_r50).

use super::{normalize, session};
use anyhow::{anyhow, Result};
use image::RgbImage;
use ndarray::Array4;
use ort::environment::Environment;
use ort::session::Session;
use ort::value::TensorRef;
use std::path::Path;

const DET_SIZE: u32 = 640;
const SCORE_MIN: f32 = 0.5;
const NMS_IOU: f32 = 0.4;
/// Where the eyes, nose and mouth corners sit in a straightened 112x112 face.
const TEMPLATE: [[f32; 2]; 5] =
    [[38.2946, 51.6963], [73.5318, 51.5014], [56.0252, 71.7366], [41.5493, 92.3655], [70.7299, 92.2041]];

#[derive(Debug, Clone)]
pub struct Face {
    /// Box in pixels of the working image: left, top, right, bottom.
    pub rect: [f32; 4],
    pub score: f32,
    pub landmarks: [[f32; 2]; 5],
    pub embedding: Vec<f32>,
}

pub struct FaceModels {
    detector: Session,
    embedder: Session,
}

impl FaceModels {
    pub fn load(env: &Environment, dir: &Path, threads: usize) -> Result<Self> {
        Ok(FaceModels {
            detector: session(env, &dir.join("det_10g.onnx"), threads)?,
            embedder: session(env, &dir.join("w600k_r50.onnx"), threads)?,
        })
    }

    /// All faces in the picture, biggest first, each with its fingerprint.
    pub fn find(&mut self, img: &RgbImage) -> Result<Vec<Face>> {
        let mut faces = self.detect(img)?;
        for face in &mut faces {
            let crop = align(img, &face.landmarks);
            face.embedding = self.embed(&crop)?;
        }
        faces.sort_by(|a, b| area(&b.rect).total_cmp(&area(&a.rect)));
        Ok(faces)
    }

    fn detect(&mut self, img: &RgbImage) -> Result<Vec<Face>> {
        // Fit the picture into a 640x640 square, top-left, keeping its shape.
        let scale = (DET_SIZE as f32 / img.width() as f32).min(DET_SIZE as f32 / img.height() as f32);
        let (w, h) = (
            ((img.width() as f32 * scale).round() as u32).clamp(1, DET_SIZE),
            ((img.height() as f32 * scale).round() as u32).clamp(1, DET_SIZE),
        );
        let small = image::imageops::resize(img, w, h, image::imageops::FilterType::Triangle);
        let size = DET_SIZE as usize;
        let mut input = Array4::<f32>::zeros((1, 3, size, size));
        for (x, y, p) in small.enumerate_pixels() {
            for c in 0..3 {
                input[[0, c, y as usize, x as usize]] = (p[c] as f32 - 127.5) / 128.0;
            }
        }
        let outputs = self
            .detector
            .run(ort::inputs![TensorRef::from_array_view(&input).map_err(|e| anyhow!(e.to_string()))?])
            .map_err(|e| anyhow!(e.to_string()))?;
        if outputs.len() < 9 {
            return Err(anyhow!("unexpected face detector output"));
        }
        let mut found = Vec::new();
        for (level, stride) in [8usize, 16, 32].into_iter().enumerate() {
            let (_, scores) = outputs[level].try_extract_tensor::<f32>().map_err(|e| anyhow!(e.to_string()))?;
            let (_, boxes) = outputs[level + 3].try_extract_tensor::<f32>().map_err(|e| anyhow!(e.to_string()))?;
            let (_, points) = outputs[level + 6].try_extract_tensor::<f32>().map_err(|e| anyhow!(e.to_string()))?;
            let cells = size / stride;
            if scores.len() != cells * cells * 2 {
                return Err(anyhow!("unexpected face detector output size"));
            }
            for (i, score) in scores.iter().enumerate() {
                if *score < SCORE_MIN {
                    continue;
                }
                let cell = i / 2;
                let cx = ((cell % cells) * stride) as f32;
                let cy = ((cell / cells) * stride) as f32;
                let s = stride as f32;
                let b = &boxes[i * 4..i * 4 + 4];
                let k = &points[i * 10..i * 10 + 10];
                let mut landmarks = [[0f32; 2]; 5];
                for (j, mark) in landmarks.iter_mut().enumerate() {
                    *mark = [(cx + k[j * 2] * s) / scale, (cy + k[j * 2 + 1] * s) / scale];
                }
                found.push(Face {
                    rect: [
                        ((cx - b[0] * s) / scale).max(0.0),
                        ((cy - b[1] * s) / scale).max(0.0),
                        ((cx + b[2] * s) / scale).min(img.width() as f32),
                        ((cy + b[3] * s) / scale).min(img.height() as f32),
                    ],
                    score: *score,
                    landmarks,
                    embedding: Vec::new(),
                });
            }
        }
        // Keep the best box of each overlapping group.
        found.sort_by(|a, b| b.score.total_cmp(&a.score));
        let mut kept: Vec<Face> = Vec::new();
        for face in found {
            if kept.iter().all(|k| iou(&k.rect, &face.rect) <= NMS_IOU) {
                kept.push(face);
            }
        }
        Ok(kept)
    }

    fn embed(&mut self, crop: &RgbImage) -> Result<Vec<f32>> {
        let mut input = Array4::<f32>::zeros((1, 3, 112, 112));
        for (x, y, p) in crop.enumerate_pixels() {
            for c in 0..3 {
                input[[0, c, y as usize, x as usize]] = (p[c] as f32 - 127.5) / 127.5;
            }
        }
        let outputs = self
            .embedder
            .run(ort::inputs![TensorRef::from_array_view(&input).map_err(|e| anyhow!(e.to_string()))?])
            .map_err(|e| anyhow!(e.to_string()))?;
        let (_, data) = outputs[0].try_extract_tensor::<f32>().map_err(|e| anyhow!(e.to_string()))?;
        let mut v = data.to_vec();
        normalize(&mut v);
        Ok(v)
    }
}

fn area(r: &[f32; 4]) -> f32 {
    (r[2] - r[0]).max(0.0) * (r[3] - r[1]).max(0.0)
}

fn iou(a: &[f32; 4], b: &[f32; 4]) -> f32 {
    let inter = [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])];
    let overlap = area(&inter);
    overlap / (area(a) + area(b) - overlap).max(1e-6)
}

/// Works out the turn, zoom and shift that best moves the face's five
/// landmarks onto the template, then cuts out the straightened 112x112 face.
fn align(img: &RgbImage, landmarks: &[[f32; 2]; 5]) -> RgbImage {
    // Least-squares similarity transform: dst = s*R*src + t, with
    // R = [[a, -b], [b, a]] (scale folded into a and b).
    let n = 5.0;
    let (mut sx, mut sy, mut dx, mut dy) = (0.0, 0.0, 0.0, 0.0);
    for i in 0..5 {
        sx += landmarks[i][0];
        sy += landmarks[i][1];
        dx += TEMPLATE[i][0];
        dy += TEMPLATE[i][1];
    }
    let (sx, sy, dx, dy) = (sx / n, sy / n, dx / n, dy / n);
    let (mut num_a, mut num_b, mut den) = (0.0, 0.0, 0.0);
    for i in 0..5 {
        let (px, py) = (landmarks[i][0] - sx, landmarks[i][1] - sy);
        let (qx, qy) = (TEMPLATE[i][0] - dx, TEMPLATE[i][1] - dy);
        num_a += px * qx + py * qy;
        num_b += px * qy - py * qx;
        den += px * px + py * py;
    }
    let den = den.max(1e-6);
    let (a, b) = (num_a / den, num_b / den);
    let (tx, ty) = (dx - (a * sx - b * sy), dy - (b * sx + a * sy));
    // Invert it to ask, for each output pixel, where it comes from.
    let det = (a * a + b * b).max(1e-12);
    let (ia, ib) = (a / det, -b / det);
    let mut out = RgbImage::new(112, 112);
    let (w, h) = (img.width() as i64, img.height() as i64);
    for y in 0..112u32 {
        for x in 0..112u32 {
            let (ux, uy) = (x as f32 - tx, y as f32 - ty);
            let (fx, fy) = (ia * ux - ib * uy, ib * ux + ia * uy);
            let (x0, y0) = (fx.floor(), fy.floor());
            let (wx, wy) = (fx - x0, fy - y0);
            let mut rgb = [0f32; 3];
            for (ox, oy, weight) in
                [(0, 0, (1.0 - wx) * (1.0 - wy)), (1, 0, wx * (1.0 - wy)), (0, 1, (1.0 - wx) * wy), (1, 1, wx * wy)]
            {
                let (px, py) = (x0 as i64 + ox, y0 as i64 + oy);
                if px >= 0 && py >= 0 && px < w && py < h {
                    let p = img.get_pixel(px as u32, py as u32);
                    for c in 0..3 {
                        rgb[c] += p[c] as f32 * weight;
                    }
                }
            }
            out.put_pixel(x, y, image::Rgb([rgb[0].round() as u8, rgb[1].round() as u8, rgb[2].round() as u8]));
        }
    }
    out
}
