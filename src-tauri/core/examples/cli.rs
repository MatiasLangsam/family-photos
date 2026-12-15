//! A tiny command-line tool for trying the engine without the window.
//!
//!   cargo run -p photos-core --example cli -- <data-dir> add <folder>
//!   cargo run -p photos-core --example cli -- <data-dir> scan
//!   cargo run -p photos-core --example cli -- <data-dir> list

use photos_core::{Library, View};
use std::path::Path;
use std::sync::atomic::AtomicBool;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(data_dir), Some(command)) = (args.first(), args.get(1)) else {
        eprintln!("usage: cli <data-dir> add <folder> | scan | list");
        std::process::exit(2);
    };
    let lib = Library::open(Path::new(data_dir))?;
    match command.as_str() {
        "add" => {
            let folder = lib.add_folder(Path::new(args.get(2).expect("folder path")))?;
            println!("added {}", folder.path);
        }
        "scan" => {
            let summary = photos_core::scan::scan(&lib, &AtomicBool::new(false), &|_| {})?;
            println!("{summary:#?}");
        }
        "list" => {
            for item in lib.list_media(&View::Timeline)? {
                let d = lib.get_media(item.id)?;
                let when = chrono::DateTime::from_timestamp(d.taken_at, 0).unwrap().format("%Y-%m-%d %H:%M:%S");
                println!(
                    "{when} [{}] {}x{} thumb={} gps={:?} camera={:?} {}",
                    d.date_source,
                    d.width.unwrap_or(0),
                    d.height.unwrap_or(0),
                    d.thumb,
                    d.lat.zip(d.lon),
                    d.camera,
                    d.file_name
                );
            }
        }
        // The commands below need: FP_ORT_LIB=<onnxruntime library> FP_MODELS=<models folder>
        "download" => {
            let (_, models) = smart_paths();
            let last = std::sync::atomic::AtomicU64::new(0);
            photos_core::ai::models::download_models(&models, &AtomicBool::new(false), &|done, total| {
                let mb = done / 50_000_000;
                if last.swap(mb, std::sync::atomic::Ordering::Relaxed) != mb {
                    println!("{} / {} MB", done / 1_000_000, total / 1_000_000);
                }
            })?;
            println!("ready: {}", photos_core::ai::models::models_ready(&models));
        }
        "analyze" => {
            let (lib_path, models) = smart_paths();
            let started = std::time::Instant::now();
            let summary = photos_core::smart::analyze(&lib, &lib_path, &models, &AtomicBool::new(false), &|_| {})?;
            println!("{summary:?} in {:?}", started.elapsed());
        }
        "people" => {
            for p in photos_core::smart::people(&lib, true)? {
                let photos = lib.list_media(&View::Person { id: p.id })?;
                let names: Vec<String> = photos.iter().map(|m| lib.get_media(m.id).unwrap().file_name).collect();
                println!("person {} {:?} ({} photos): {}", p.id, p.name, p.count, names.join(", "));
            }
        }
        "name" => {
            let id: i64 = args[2].parse()?;
            println!("now person {}", photos_core::smart::rename_person(&lib, id, &args[3])?);
        }
        "tag" => {
            for m in lib.list_media(&View::Tag { tag: args[2].clone() })? {
                print!("{}  ", lib.get_media(m.id)?.file_name);
            }
            println!();
        }
        "search" => {
            let (lib_path, models) = smart_paths();
            let env = photos_core::ai::runtime(&lib_path)?;
            let mut text = photos_core::ai::clip::ClipText::load(env, &models, 4)?;
            for query in &args[2..] {
                let mut embed = |q: &str| text.embed(q);
                let found = photos_core::smart::search(&lib, query, Some(&mut embed))?;
                let names: Vec<String> = found.items.iter().take(8).map(|m| lib.get_media(m.id).unwrap().file_name).collect();
                println!("\"{query}\" -> {} results (people {:?}, text {}): {}", found.items.len(), found.people, found.text_matches, names.join(", "));
            }
        }
        other => eprintln!("unknown command: {other}"),
    }
    Ok(())
}

fn smart_paths() -> (std::path::PathBuf, std::path::PathBuf) {
    (
        std::env::var("FP_ORT_LIB").expect("set FP_ORT_LIB").into(),
        std::env::var("FP_MODELS").expect("set FP_MODELS").into(),
    )
}
