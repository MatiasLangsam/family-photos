//! Reads words inside photos (signs, documents, screenshots) so they can be
//! searched. Two PP-OCR models: one finds where text is, one reads it.

use super::session;
use anyhow::{anyhow, Result};
use image::RgbImage;
use ndarray::Array4;
use ort::environment::Environment;
use ort::session::Session;
use ort::value::TensorRef;
use std::path::Path;

const DET_MAX_SIDE: u32 = 960;
const PIXEL_MIN: f32 = 0.3;
const BOX_MIN: f32 = 0.55;
const TEXT_MIN: f32 = 0.6;
const MAX_LINES: usize = 60;
const REC_HEIGHT: u32 = 48;
const REC_MAX_WIDTH: u32 = 1200;

pub struct OcrModels {
    detector: Session,
    reader: Session,
    /// Index 0 is "nothing here"; the rest are the characters the reader knows.
    characters: Vec<String>,
}

#[derive(Debug, Clone, Copy)]
struct TextBox {
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
}

impl OcrModels {
    pub fn load(env: &Environment, dir: &Path, threads: usize) -> Result<Self> {
        let detector = session(env, &dir.join("ocr_det.onnx"), threads)?;
        let reader = session(env, &dir.join("ocr_rec.onnx"), threads)?;
        let listed = reader
            .metadata()
            .map_err(|e| anyhow!(e.to_string()))?
            .custom("character")
            .ok_or_else(|| anyhow!("the text reader has no character list"))?;
        let mut characters = vec![String::new()];
        characters.extend(listed.lines().map(|line| line.to_string()));
        characters.push(" ".to_string());
        Ok(OcrModels { detector, reader, characters })
    }

    /// The text found in the picture, one line per piece of text, top to bottom.
    pub fn read(&mut self, img: &RgbImage) -> Result<String> {
        let boxes = self.find_text(img)?;
        let mut lines = Vec::new();
        for b in boxes.into_iter().take(MAX_LINES) {
            let crop = image::imageops::crop_imm(img, b.left, b.top, b.right - b.left, b.bottom - b.top).to_image();
            if let Some(text) = self.read_line(&crop)? {
                lines.push(text);
            }
        }
        Ok(lines.join("\n"))
    }

    fn find_text(&mut self, img: &RgbImage) -> Result<Vec<TextBox>> {
        let scale = (DET_MAX_SIDE as f32 / img.width().max(img.height()) as f32).min(1.5);
        let round32 = |v: f32| (((v / 32.0).round() as u32).max(1)) * 32;
        let (w, h) = (round32(img.width() as f32 * scale), round32(img.height() as f32 * scale));
        let small = image::imageops::resize(img, w, h, image::imageops::FilterType::Triangle);
        const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
        const STD: [f32; 3] = [0.229, 0.224, 0.225];
        let mut input = Array4::<f32>::zeros((1, 3, h as usize, w as usize));
        for (x, y, p) in small.enumerate_pixels() {
            for c in 0..3 {
                input[[0, c, y as usize, x as usize]] = (p[c] as f32 / 255.0 - MEAN[c]) / STD[c];
            }
        }
        let outputs = self
            .detector
            .run(ort::inputs![TensorRef::from_array_view(&input).map_err(|e| anyhow!(e.to_string()))?])
            .map_err(|e| anyhow!(e.to_string()))?;
        let (_, map) = outputs[0].try_extract_tensor::<f32>().map_err(|e| anyhow!(e.to_string()))?;
        let (w, h) = (w as usize, h as usize);
        if map.len() != w * h {
            return Err(anyhow!("unexpected text detector output"));
        }

        // Group touching "this is text" pixels into blobs; each blob is a line.
        let mut seen = vec![false; w * h];
        let mut stack = Vec::new();
        let mut boxes = Vec::new();
        let (sx, sy) = (img.width() as f32 / w as f32, img.height() as f32 / h as f32);
        for start in 0..w * h {
            if seen[start] || map[start] < PIXEL_MIN {
                continue;
            }
            seen[start] = true;
            stack.push(start);
            let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0usize, 0usize);
            let (mut sum, mut count) = (0f32, 0usize);
            while let Some(i) = stack.pop() {
                let (x, y) = (i % w, i / w);
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
                sum += map[i];
                count += 1;
                let mut visit = |j: usize| {
                    if !seen[j] && map[j] >= PIXEL_MIN {
                        seen[j] = true;
                        stack.push(j);
                    }
                };
                if x > 0 {
                    visit(i - 1);
                }
                if x + 1 < w {
                    visit(i + 1);
                }
                if y > 0 {
                    visit(i - w);
                }
                if y + 1 < h {
                    visit(i + w);
                }
            }
            let (bw, bh) = ((x1 - x0 + 1) as f32, (y1 - y0 + 1) as f32);
            if bw < 6.0 || bh < 6.0 || sum / (count as f32) < BOX_MIN {
                continue;
            }
            // The model marks a shrunken core of each line; grow it back.
            let grow = bw * bh * 1.6 / (2.0 * (bw + bh));
            let left = ((x0 as f32 - grow) * sx).max(0.0) as u32;
            let top = ((y0 as f32 - grow) * sy).max(0.0) as u32;
            let right = (((x1 as f32 + 1.0 + grow) * sx) as u32).min(img.width());
            let bottom = (((y1 as f32 + 1.0 + grow) * sy) as u32).min(img.height());
            if right > left + 4 && bottom > top + 4 {
                boxes.push(TextBox { left, top, right, bottom });
            }
        }
        // Reading order: top to bottom, then left to right within a row.
        boxes.sort_by(|a, b| {
            let row_height = ((a.bottom - a.top).min(b.bottom - b.top) / 2).max(1);
            if a.top.abs_diff(b.top) < row_height {
                a.left.cmp(&b.left)
            } else {
                a.top.cmp(&b.top)
            }
        });
        Ok(boxes)
    }

    fn read_line(&mut self, crop: &RgbImage) -> Result<Option<String>> {
        let tall = crop.height() as f32 > crop.width() as f32 * 1.5;
        let crop = if tall { image::imageops::rotate270(crop) } else { crop.clone() };
        let w = ((crop.width() as f32 * REC_HEIGHT as f32 / crop.height() as f32).round() as u32).clamp(16, REC_MAX_WIDTH);
        let line = image::imageops::resize(&crop, w, REC_HEIGHT, image::imageops::FilterType::Triangle);
        let mut input = Array4::<f32>::zeros((1, 3, REC_HEIGHT as usize, w as usize));
        for (x, y, p) in line.enumerate_pixels() {
            for c in 0..3 {
                // This model was trained on blue-green-red pictures.
                input[[0, c, y as usize, x as usize]] = (p[2 - c] as f32 / 255.0 - 0.5) / 0.5;
            }
        }
        let outputs = self
            .reader
            .run(ort::inputs![TensorRef::from_array_view(&input).map_err(|e| anyhow!(e.to_string()))?])
            .map_err(|e| anyhow!(e.to_string()))?;
        let (shape, data) = outputs[0].try_extract_tensor::<f32>().map_err(|e| anyhow!(e.to_string()))?;
        let classes = *shape.last().ok_or_else(|| anyhow!("unexpected text reader output"))? as usize;
        if classes == 0 {
            return Ok(None);
        }
        let mut text = String::new();
        let (mut previous, mut total, mut letters) = (0usize, 0f32, 0usize);
        for step in data.chunks_exact(classes) {
            let (best, confidence) =
                step.iter().enumerate().fold((0, f32::MIN), |acc, (i, v)| if *v > acc.1 { (i, *v) } else { acc });
            if best != 0 && best != previous {
                if let Some(ch) = self.characters.get(best) {
                    text.push_str(ch);
                    total += confidence;
                    letters += 1;
                }
            }
            previous = best;
        }
        let text = text.trim().to_string();
        if letters < 2 || total / (letters as f32) < TEXT_MIN || !text.chars().any(|c| c.is_alphanumeric()) {
            return Ok(None);
        }
        Ok(Some(text))
    }
}
