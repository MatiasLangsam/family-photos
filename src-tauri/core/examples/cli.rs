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
        other => eprintln!("unknown command: {other}"),
    }
    Ok(())
}
