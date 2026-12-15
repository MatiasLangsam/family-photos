//! Search by what is in a photo. CLIP turns a picture, or a few typed words,
//! into 512 numbers; pictures and words that mean the same thing land close
//! together.

use super::{normalize, session};
use anyhow::{anyhow, Result};
use image::RgbImage;
use instant_clip_tokenizer::{Token, Tokenizer};
use ndarray::{Array2, Array4};
use ort::environment::Environment;
use ort::session::Session;
use ort::value::TensorRef;
use std::path::Path;

const SIZE: u32 = 224;
const MEAN: [f32; 3] = [0.481_454_66, 0.457_827_5, 0.408_210_73];
const STD: [f32; 3] = [0.268_629_54, 0.261_302_58, 0.275_777_11];
const CONTEXT: usize = 77;

pub struct ClipImage {
    model: Session,
}

impl ClipImage {
    pub fn load(env: &Environment, dir: &Path, threads: usize) -> Result<Self> {
        Ok(ClipImage { model: session(env, &dir.join("clip_visual.onnx"), threads)? })
    }

    pub fn embed(&mut self, img: &RgbImage) -> Result<Vec<f32>> {
        // Shrink so the short side is 224, then take the middle square.
        let scale = SIZE as f32 / img.width().min(img.height()).max(1) as f32;
        let w = ((img.width() as f32 * scale).round() as u32).max(SIZE);
        let h = ((img.height() as f32 * scale).round() as u32).max(SIZE);
        let small = image::imageops::resize(img, w, h, image::imageops::FilterType::CatmullRom);
        let (left, top) = ((w - SIZE) / 2, (h - SIZE) / 2);
        let mut input = Array4::<f32>::zeros((1, 3, SIZE as usize, SIZE as usize));
        for y in 0..SIZE {
            for x in 0..SIZE {
                let p = small.get_pixel(left + x, top + y);
                for c in 0..3 {
                    input[[0, c, y as usize, x as usize]] = (p[c] as f32 / 255.0 - MEAN[c]) / STD[c];
                }
            }
        }
        let outputs = self
            .model
            .run(ort::inputs![TensorRef::from_array_view(&input).map_err(|e| anyhow!(e.to_string()))?])
            .map_err(|e| anyhow!(e.to_string()))?;
        let (_, data) = outputs[0].try_extract_tensor::<f32>().map_err(|e| anyhow!(e.to_string()))?;
        let mut v = data.to_vec();
        normalize(&mut v);
        Ok(v)
    }
}

pub struct ClipText {
    model: Session,
    tokenizer: Tokenizer,
    wants_mask: bool,
}

impl ClipText {
    pub fn load(env: &Environment, dir: &Path, threads: usize) -> Result<Self> {
        let model = session(env, &dir.join("clip_textual.onnx"), threads)?;
        let wants_mask = model.inputs().len() > 1;
        Ok(ClipText { model, tokenizer: Tokenizer::new(), wants_mask })
    }

    pub fn embed(&mut self, text: &str) -> Result<Vec<f32>> {
        let mut tokens = vec![self.tokenizer.start_of_text()];
        self.tokenizer.encode(&text.to_lowercase(), &mut tokens);
        tokens.truncate(CONTEXT - 1);
        tokens.push(self.tokenizer.end_of_text());
        let mut ids = Array2::<i32>::zeros((1, CONTEXT));
        let mut mask = Array2::<i32>::zeros((1, CONTEXT));
        for (i, token) in tokens.iter().enumerate() {
            ids[[0, i]] = Token::to_u16(*token) as i32;
            mask[[0, i]] = 1;
        }
        let ids_ref = TensorRef::from_array_view(&ids).map_err(|e| anyhow!(e.to_string()))?;
        let outputs = if self.wants_mask {
            let mask_ref = TensorRef::from_array_view(&mask).map_err(|e| anyhow!(e.to_string()))?;
            self.model.run(ort::inputs![ids_ref, mask_ref])
        } else {
            self.model.run(ort::inputs![ids_ref])
        }
        .map_err(|e| anyhow!(e.to_string()))?;
        let (_, data) = outputs[0].try_extract_tensor::<f32>().map_err(|e| anyhow!(e.to_string()))?;
        let mut v = data.to_vec();
        normalize(&mut v);
        Ok(v)
    }
}
