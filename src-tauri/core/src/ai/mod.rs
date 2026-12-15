//! The smart features: faces, search by content, and text inside photos.
//!
//! Every model runs on this computer through ONNX Runtime. No photo, face or
//! search ever leaves the machine. The only network use is the one-time
//! download of the model files themselves (see `models.rs`).

pub mod clip;
pub mod faces;
pub mod models;
pub mod ocr;

use anyhow::{anyhow, Context, Result};
use image::RgbImage;
use ort::environment::Environment;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use std::path::Path;
use std::sync::OnceLock;

static ENVIRONMENT: OnceLock<std::result::Result<Environment, String>> = OnceLock::new();

/// Loads ONNX Runtime from the given library file (onnxruntime.dll on
/// Windows). Safe to call many times; only the first call does anything.
pub fn runtime(library: &Path) -> Result<&'static Environment> {
    let loaded = ENVIRONMENT.get_or_init(|| {
        if !library.is_file() {
            return Err(format!("The AI engine file is missing: {}", library.display()));
        }
        let builder = ort::init_from(library).map_err(|e| format!("The AI engine could not start: {e}"))?;
        builder.with_name("family-photos").build().map_err(|e| format!("The AI engine could not start: {e}"))
    });
    loaded.as_ref().map_err(|e| anyhow!(e.clone()))
}

pub(crate) fn session(env: &Environment, path: &Path, threads: usize) -> Result<Session> {
    let step = |e: ort::Error<ort::session::builder::SessionBuilder>| anyhow!(e.to_string());
    Session::builder(env)
        .map_err(|e| anyhow!(e.to_string()))?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(step)?
        .with_intra_threads(threads.max(1))
        .map_err(step)?
        .commit_from_file(path)
        .map_err(|e| anyhow!(e.to_string()))
        .with_context(|| format!("could not load {}", path.display()))
}

/// How many processor threads the models may use. One core is left free so
/// the laptop stays usable while photos are being analysed.
pub fn default_threads() -> usize {
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    (cores.saturating_sub(1)).clamp(1, 8)
}

/// Opens a photo the right way up, shrunk so its long side is at most
/// `max_side`. This is the picture all three models look at.
pub fn load_working_image(path: &Path, max_side: u32) -> Result<RgbImage> {
    use image::ImageDecoder;
    let reader = image::ImageReader::open(path)?.with_guessed_format()?;
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut img = image::DynamicImage::from_decoder(decoder)?;
    img.apply_orientation(orientation);
    if img.width().max(img.height()) > max_side {
        img = img.resize(max_side, max_side, image::imageops::FilterType::Triangle);
    }
    Ok(img.to_rgb8())
}

pub(crate) fn normalize(v: &mut [f32]) {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 1e-12 {
        v.iter_mut().for_each(|x| *x /= norm);
    }
}

pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

pub fn to_blob(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

pub fn from_blob(bytes: &[u8]) -> Vec<f32> {
    bytes.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}
