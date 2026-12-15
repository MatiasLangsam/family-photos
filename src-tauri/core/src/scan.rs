//! Finds photos and videos in the user's folders, records them in the
//! catalog and makes thumbnails. Read-only on the photo folders.

use crate::meta::{self, Kind};
use crate::{now_secs, Library};
use anyhow::Result;
use image::DynamicImage;
use rayon::prelude::*;
use rusqlite::params;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use walkdir::WalkDir;

pub const THUMB_SIZE: u32 = 512;

#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    /// "looking", "reading", "thumbnails", "copying", "downloading", "starting",
    /// "analyzing", "grouping" or "done".
    pub phase: &'static str,
    pub done: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ScanSummary {
    pub found: usize,
    pub added: usize,
    pub updated: usize,
    pub missing: usize,
    pub thumbnails: usize,
    pub thumbnail_failures: usize,
    pub unavailable_folders: Vec<String>,
    pub cancelled: bool,
}

pub(crate) struct FoundFile {
    pub path: PathBuf,
    pub size: u64,
    pub mtime: SystemTime,
}

fn skip_dir(name: &str) -> bool {
    name.starts_with('.')
        || name.eq_ignore_ascii_case("$RECYCLE.BIN")
        || name.eq_ignore_ascii_case("System Volume Information")
        || name.eq_ignore_ascii_case("node_modules")
}

/// Lists every photo and video under `root`.
pub(crate) fn find_media(root: &Path, cancel: &AtomicBool) -> Vec<FoundFile> {
    let mut found = Vec::new();
    let walker = WalkDir::new(root).follow_links(false).into_iter().filter_entry(|entry| {
        entry.depth() == 0
            || !(entry.file_type().is_dir() && entry.file_name().to_str().is_some_and(skip_dir))
    });
    for entry in walker.flatten() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if !entry.file_type().is_file() || meta::kind_of(entry.path()).is_none() {
            continue;
        }
        let Ok(md) = entry.metadata() else { continue };
        if md.len() == 0 {
            continue;
        }
        found.push(FoundFile {
            path: entry.into_path(),
            size: md.len(),
            mtime: md.modified().unwrap_or(UNIX_EPOCH),
        });
    }
    found
}

fn mtime_secs(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Makes a small JPEG copy of a photo for the grid, turned the right way up.
pub fn make_thumb(src: &Path, dst: &Path) -> Result<()> {
    use image::ImageDecoder;
    let reader = image::ImageReader::open(src)?.with_guessed_format()?;
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut img = DynamicImage::from_decoder(decoder)?;
    img.apply_orientation(orientation);
    let small = img.thumbnail(THUMB_SIZE, THUMB_SIZE).to_rgb8();
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = dst.with_extension("part");
    {
        let file = std::fs::File::create(&tmp)?;
        let mut out = std::io::BufWriter::new(file);
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82);
        small.write_with_encoder(encoder)?;
    }
    std::fs::rename(&tmp, dst)?;
    Ok(())
}

struct Existing {
    id: i64,
    size: i64,
    mtime: i64,
    missing: bool,
    folder_id: i64,
}

/// Brings the catalog up to date with what is on disk.
pub fn scan(lib: &Library, cancel: &AtomicBool, on: &(dyn Fn(Progress) + Sync)) -> Result<ScanSummary> {
    let mut summary = ScanSummary::default();
    on(Progress { phase: "looking", done: 0, total: 0 });

    // 1. Walk every folder that can be reached right now.
    let folders = lib.folders()?;
    let mut files: Vec<(i64, FoundFile)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut reachable: HashSet<i64> = HashSet::new();
    for folder in &folders {
        let root = Path::new(&folder.path);
        if !root.is_dir() {
            // An unplugged drive must not make its photos look deleted.
            summary.unavailable_folders.push(folder.path.clone());
            continue;
        }
        reachable.insert(folder.id);
        for file in find_media(root, cancel) {
            if seen.insert(file.path.to_string_lossy().to_string()) {
                files.push((folder.id, file));
            }
        }
        on(Progress { phase: "looking", done: files.len(), total: 0 });
    }
    if cancel.load(Ordering::Relaxed) {
        summary.cancelled = true;
        return Ok(summary);
    }
    summary.found = files.len();

    // 2. Compare with the catalog.
    let existing: HashMap<String, Existing> = {
        let db = lib.db();
        let mut stmt = db.prepare("SELECT path, id, size, mtime, missing, folder_id FROM media")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                Existing {
                    id: r.get(1)?,
                    size: r.get(2)?,
                    mtime: r.get(3)?,
                    missing: r.get::<_, i64>(4)? != 0,
                    folder_id: r.get(5)?,
                },
            ))
        })?;
        rows.collect::<rusqlite::Result<_>>()?
    };

    let mut back_again: Vec<i64> = Vec::new();
    let mut todo: Vec<(i64, FoundFile, Option<i64>)> = Vec::new();
    for (folder_id, file) in files {
        let key = file.path.to_string_lossy().to_string();
        match existing.get(&key) {
            Some(row) if row.size == file.size as i64 && row.mtime == mtime_secs(file.mtime) => {
                if row.missing {
                    back_again.push(row.id);
                }
            }
            Some(row) => todo.push((folder_id, file, Some(row.id))),
            None => todo.push((folder_id, file, None)),
        }
    }
    let gone: Vec<i64> = existing
        .iter()
        .filter(|(path, row)| !row.missing && reachable.contains(&row.folder_id) && !seen.contains(*path))
        .map(|(_, row)| row.id)
        .collect();
    summary.missing = gone.len();

    {
        let mut db = lib.db();
        let tx = db.transaction()?;
        for id in &back_again {
            tx.execute("UPDATE media SET missing = 0 WHERE id = ?1", params![id])?;
        }
        for id in &gone {
            tx.execute("UPDATE media SET missing = 1 WHERE id = ?1", params![id])?;
        }
        tx.commit()?;
    }

    // 3. Read dates and sizes for new and changed files, a batch at a time.
    let total = todo.len();
    let mut done = 0;
    on(Progress { phase: "reading", done, total });
    for batch in todo.chunks(200) {
        if cancel.load(Ordering::Relaxed) {
            summary.cancelled = true;
            return Ok(summary);
        }
        let metas: Vec<_> = batch
            .par_iter()
            .map(|(folder_id, file, id)| (*folder_id, file, *id, meta::read_meta(&file.path, file.mtime)))
            .collect();
        let now = now_secs();
        let mut changed_ids = Vec::new();
        {
            let mut db = lib.db();
            let tx = db.transaction()?;
            for (folder_id, file, id, meta) in metas {
                let Some(meta) = meta else { continue };
                let path = file.path.to_string_lossy().to_string();
                match id {
                    Some(id) => {
                        // The file was replaced: refresh what we know, keep
                        // favorites and albums.
                        tx.execute(
                            "UPDATE media SET kind=?1, taken_at=?2, date_source=?3, width=?4, height=?5,
                                    size=?6, mtime=?7, hash=NULL, lat=?8, lon=?9, camera=?10,
                                    thumb=0, missing=0, duration_ms=NULL, ai=0
                             WHERE id=?11",
                            params![
                                meta.kind.as_str(), meta.taken_at, meta.date_source.as_str(),
                                meta.width, meta.height, file.size as i64, mtime_secs(file.mtime),
                                meta.lat, meta.lon, meta.camera, id
                            ],
                        )?;
                        changed_ids.push(id);
                        summary.updated += 1;
                    }
                    None => {
                        tx.execute(
                            "INSERT OR IGNORE INTO media
                               (folder_id, path, kind, taken_at, date_source, width, height, size, mtime,
                                lat, lon, camera, added_at)
                             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                            params![
                                folder_id, path, meta.kind.as_str(), meta.taken_at, meta.date_source.as_str(),
                                meta.width, meta.height, file.size as i64, mtime_secs(file.mtime),
                                meta.lat, meta.lon, meta.camera, now
                            ],
                        )?;
                        summary.added += 1;
                    }
                }
            }
            tx.commit()?;
        }
        for id in changed_ids {
            let _ = std::fs::remove_file(lib.thumb_path(id));
        }
        done += batch.len();
        on(Progress { phase: "reading", done, total });
    }

    // 4. Thumbnails for photos that do not have one yet.
    let (made, failed, cancelled) = make_missing_thumbs(lib, cancel, on)?;
    summary.thumbnails = made;
    summary.thumbnail_failures = failed;
    summary.cancelled = cancelled;
    on(Progress { phase: "done", done: 0, total: 0 });
    Ok(summary)
}

fn make_missing_thumbs(
    lib: &Library,
    cancel: &AtomicBool,
    on: &(dyn Fn(Progress) + Sync),
) -> Result<(usize, usize, bool)> {
    let pending: Vec<(i64, String)> = {
        let db = lib.db();
        let mut stmt = db.prepare(
            "SELECT id, path FROM media WHERE kind = ?1 AND thumb = 0 AND missing = 0 ORDER BY taken_at DESC",
        )?;
        let rows = stmt.query_map(params![Kind::Photo.as_str()], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let total = pending.len();
    let done = AtomicUsize::new(0);
    let made = AtomicUsize::new(0);
    let failed = AtomicUsize::new(0);
    on(Progress { phase: "thumbnails", done: 0, total });

    // Newest photos first, in small groups, so the top of the timeline fills
    // in early and results are saved as we go.
    for group in pending.chunks(64) {
        if cancel.load(Ordering::Relaxed) {
            return Ok((made.into_inner(), failed.into_inner(), true));
        }
        let results: Vec<(i64, bool)> = group
            .par_iter()
            .map(|(id, path)| {
                let ok = make_thumb(Path::new(path), &lib.thumb_path(*id)).is_ok();
                (*id, ok)
            })
            .collect();
        {
            let mut db = lib.db();
            let tx = db.transaction()?;
            for (id, ok) in &results {
                tx.execute("UPDATE media SET thumb = ?1 WHERE id = ?2", params![if *ok { 1 } else { 2 }, id])?;
                if *ok {
                    made.fetch_add(1, Ordering::Relaxed);
                } else {
                    failed.fetch_add(1, Ordering::Relaxed);
                }
            }
            tx.commit()?;
        }
        let so_far = done.fetch_add(group.len(), Ordering::Relaxed) + group.len();
        on(Progress { phase: "thumbnails", done: so_far, total });
    }
    Ok((made.into_inner(), failed.into_inner(), false))
}
