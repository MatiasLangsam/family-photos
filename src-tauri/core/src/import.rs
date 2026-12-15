//! Copies photos and videos from another place (a phone folder, a USB drive,
//! an SD card or an unzipped Google Photos export) into the library.
//!
//! Import only ever copies. The source is never changed, and nothing already
//! in the library is overwritten.

use crate::meta::{self, DateSource};
use crate::scan::{find_media, Progress};
use crate::Library;
use anyhow::{anyhow, Result};
use chrono::{DateTime, Datelike};
use rusqlite::params;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Default, Serialize)]
pub struct ImportSummary {
    pub found: usize,
    pub copied: usize,
    pub duplicates: usize,
    pub failed: Vec<String>,
    pub cancelled: bool,
}

pub fn hash_file(path: &Path) -> Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

struct Known {
    id: i64,
    path: String,
    hash: Option<String>,
}

/// Answers "is this exact file already in the library?". Existing files are
/// only hashed when a new file has the same size, so this stays fast.
struct DuplicateCheck<'a> {
    lib: &'a Library,
    by_size: HashMap<i64, Vec<Known>>,
    copied_this_run: HashSet<String>,
}

impl<'a> DuplicateCheck<'a> {
    fn new(lib: &'a Library) -> Result<Self> {
        let mut by_size: HashMap<i64, Vec<Known>> = HashMap::new();
        let db = lib.db();
        let mut stmt = db.prepare("SELECT id, path, size, hash FROM media WHERE missing = 0")?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            by_size.entry(r.get(2)?).or_default().push(Known { id: r.get(0)?, path: r.get(1)?, hash: r.get(3)? });
        }
        drop(rows);
        drop(stmt);
        drop(db);
        Ok(DuplicateCheck { lib, by_size, copied_this_run: HashSet::new() })
    }

    fn is_duplicate(&mut self, size: u64, hash: &str) -> bool {
        if self.copied_this_run.contains(hash) {
            return true;
        }
        let Some(candidates) = self.by_size.get_mut(&(size as i64)) else { return false };
        for known in candidates.iter_mut() {
            if known.hash.is_none() {
                if let Ok(h) = hash_file(Path::new(&known.path)) {
                    let _ = self.lib.db().execute("UPDATE media SET hash = ?1 WHERE id = ?2", params![h, known.id]);
                    known.hash = Some(h);
                }
            }
            if known.hash.as_deref() == Some(hash) {
                return true;
            }
        }
        false
    }
}

/// Picks a name in `dir` that is not taken: "IMG_1.jpg", then "IMG_1 (2).jpg".
fn free_name(dir: &Path, file_name: &str) -> PathBuf {
    let first = dir.join(file_name);
    if !first.exists() {
        return first;
    }
    let as_path = Path::new(file_name);
    let stem = as_path.file_stem().and_then(|s| s.to_str()).unwrap_or("photo");
    let ext = as_path.extension().and_then(|s| s.to_str());
    for n in 2..10_000 {
        let name = match ext {
            Some(ext) => format!("{stem} ({n}).{ext}"),
            None => format!("{stem} ({n})"),
        };
        let candidate = dir.join(name);
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{}-{file_name}", crate::now_secs()))
}

/// Copies new photos from `source` into `dest/<year>/<month>/`.
/// The caller should run a scan afterwards so the copies show up.
pub fn import(
    lib: &Library,
    source: &Path,
    dest: &Path,
    cancel: &AtomicBool,
    on: &(dyn Fn(Progress) + Sync),
) -> Result<ImportSummary> {
    if !source.is_dir() {
        return Err(anyhow!("The folder to import from could not be opened."));
    }
    std::fs::create_dir_all(dest).map_err(|e| anyhow!("The folder to copy into could not be used: {e}"))?;
    let source_real = source.canonicalize()?;
    let dest_real = dest.canonicalize()?;
    if dest_real.starts_with(&source_real) {
        return Err(anyhow!(
            "The folder to copy into is inside the folder you are importing from. Pick a different place."
        ));
    }
    let data_real = lib.data_dir().canonicalize().unwrap_or_else(|_| lib.data_dir().to_path_buf());
    if dest_real.starts_with(&data_real) {
        return Err(anyhow!("That is the app's own data folder. Pick a folder for your photos."));
    }

    on(Progress { phase: "looking", done: 0, total: 0 });
    let files = find_media(source, cancel);
    let mut summary = ImportSummary { found: files.len(), ..Default::default() };
    let mut check = DuplicateCheck::new(lib)?;
    let total = files.len();

    for (index, file) in files.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            summary.cancelled = true;
            break;
        }
        on(Progress { phase: "copying", done: index, total });
        let label = file.path.to_string_lossy().to_string();
        // A source file that already sits inside the destination is done.
        if file.path.canonicalize().map(|p| p.starts_with(&dest_real)).unwrap_or(false) {
            summary.duplicates += 1;
            continue;
        }
        let hash = match hash_file(&file.path) {
            Ok(h) => h,
            Err(e) => {
                summary.failed.push(format!("{label}: {e}"));
                continue;
            }
        };
        if check.is_duplicate(file.size, &hash) {
            summary.duplicates += 1;
            continue;
        }
        let Some(meta) = meta::read_meta(&file.path, file.mtime) else { continue };
        let date = DateTime::from_timestamp(meta.taken_at, 0).map(|d| d.naive_utc());
        let (year, month) = date.map(|d| (d.year(), d.month())).unwrap_or((1970, 1));
        let dir = dest.join(format!("{year:04}")).join(format!("{month:02}"));
        let name = file.path.file_name().and_then(|n| n.to_str()).unwrap_or("photo");

        let result = (|| -> Result<()> {
            std::fs::create_dir_all(&dir)?;
            let target = free_name(&dir, name);
            let part = target.with_file_name(format!(
                "{}.importing",
                target.file_name().and_then(|n| n.to_str()).unwrap_or("photo")
            ));
            std::fs::copy(&file.path, &part)?;
            // Check the copy before trusting it.
            if hash_file(&part)? != hash {
                let _ = std::fs::remove_file(&part);
                return Err(anyhow!("the copy did not match the original"));
            }
            // Keep the photo's date on the copy. For Google Photos exports the
            // real date lives in a side file, so stamp it on the copy.
            let stamp = if meta.date_source == DateSource::Sidecar {
                meta::wall_to_system_time(meta.taken_at).unwrap_or(file.mtime)
            } else {
                file.mtime
            };
            let _ = filetime::set_file_mtime(&part, filetime::FileTime::from_system_time(stamp));
            std::fs::rename(&part, &target)?;
            Ok(())
        })();
        match result {
            Ok(()) => {
                summary.copied += 1;
                check.copied_this_run.insert(hash);
            }
            Err(e) => summary.failed.push(format!("{label}: {e}")),
        }
    }
    on(Progress { phase: "copying", done: total, total });
    Ok(summary)
}
