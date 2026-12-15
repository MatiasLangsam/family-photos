//! Tries the models on a few pictures.
//!   cargo run --release -p photos-core --example ai_try -- <onnxruntime lib> <models dir> faces|clip|ocr <images...>
use photos_core::ai;
use std::path::Path;
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let env = ai::runtime(Path::new(&args[0]))?;
    let dir = Path::new(&args[1]);
    let threads = ai::default_threads();
    match args[2].as_str() {
        "faces" => {
            let mut models = ai::faces::FaceModels::load(env, dir, threads)?;
            let mut all = Vec::new();
            for path in &args[3..] {
                let img = ai::load_working_image(Path::new(path), 1600)?;
                let t = Instant::now();
                let faces = models.find(&img)?;
                println!("{} {}x{}: {} faces in {:?}", path, img.width(), img.height(), faces.len(), t.elapsed());
                for (i, f) in faces.into_iter().enumerate() {
                    println!("   #{i} score {:.2} box {:?}", f.score, f.rect.map(|v| v.round()));
                    all.push((format!("{}#{i}", Path::new(path).file_name().unwrap().to_string_lossy()), f.embedding));
                }
            }
            println!("\nsimilarity (1.00 = same face):");
            for (name, a) in &all {
                let row: Vec<String> = all.iter().map(|(_, b)| format!("{:5.2}", ai::dot(a, b))).collect();
                println!("{} {}", row.join(" "), name);
            }
        }
        "clip" => {
            let split = args.iter().position(|a| a == "--").expect("-- before queries");
            let mut image = ai::clip::ClipImage::load(env, dir, threads)?;
            let mut text = ai::clip::ClipText::load(env, dir, threads)?;
            let t = Instant::now();
            let mut embedded = Vec::new();
            for path in &args[3..split] {
                let img = ai::load_working_image(Path::new(path), 1600)?;
                embedded.push((path.clone(), image.embed(&img)?));
            }
            println!("{} images in {:?}", embedded.len(), t.elapsed());
            for query in &args[split + 1..] {
                let q = text.embed(query)?;
                let mut scored: Vec<(f32, &str)> = embedded.iter().map(|(p, e)| (ai::dot(&q, e), p.as_str())).collect();
                scored.sort_by(|a, b| b.0.total_cmp(&a.0));
                println!("\n\"{query}\"");
                for (s, p) in scored.iter().take(6) {
                    println!("   {s:.3} {}", Path::new(p).file_name().unwrap().to_string_lossy());
                }
                println!("   ... 20th {:.3}, median {:.3}", scored.get(19).map(|s| s.0).unwrap_or(0.0), scored[scored.len() / 2].0);
            }
        }
        "ocr" => {
            let mut models = ai::ocr::OcrModels::load(env, dir, threads)?;
            for path in &args[3..] {
                let img = ai::load_working_image(Path::new(path), 1600)?;
                let t = Instant::now();
                let text = models.read(&img)?;
                println!("{} ({:?}):\n{}\n", path, t.elapsed(), text.replace('\n', " | "));
            }
        }
        _ => {}
    }
    Ok(())
}
