//! Ties the models to the catalog: analysing photos, grouping faces into
//! people, and searching.

use crate::ai::{self, clip::ClipImage, clip::ClipText, faces::FaceModels, ocr::OcrModels};
use crate::scan::Progress;
use crate::{now_secs, Library, MediaLite};
use anyhow::{anyhow, Result};
use rayon::prelude::*;
use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Raise this to make every photo be analysed again after a model change.
pub const AI_VERSION: i64 = 1;
const WORK_SIDE: u32 = 1600;
/// Faces smaller than this (in pixels of the working image) are ignored.
const FACE_MIN_SIDE: f32 = 36.0;
const FACE_MIN_SCORE: f32 = 0.55;
/// How alike two faces must be (1.0 = identical) to count as the same person.
const SAME_PERSON: f32 = 0.45;
const SAME_PERSON_SMALL: f32 = 0.55;
const NEW_PERSON: f32 = 0.5;
/// A new person appears once this many matching faces have been seen.
const NEW_PERSON_FACES: usize = 3;

pub const SMART_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS persons (
    id            INTEGER PRIMARY KEY,
    name          TEXT,
    hidden        INTEGER NOT NULL DEFAULT 0,
    cover_face_id INTEGER,
    created_at    INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS faces (
    id        INTEGER PRIMARY KEY,
    media_id  INTEGER NOT NULL REFERENCES media(id) ON DELETE CASCADE,
    x REAL NOT NULL, y REAL NOT NULL, w REAL NOT NULL, h REAL NOT NULL,
    score     REAL NOT NULL,
    side      REAL NOT NULL,
    embedding BLOB NOT NULL,
    person_id INTEGER REFERENCES persons(id) ON DELETE SET NULL,
    excluded  INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS faces_media ON faces(media_id);
CREATE INDEX IF NOT EXISTS faces_person ON faces(person_id);
CREATE TABLE IF NOT EXISTS clip (
    media_id  INTEGER PRIMARY KEY REFERENCES media(id) ON DELETE CASCADE,
    embedding BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS ocr (
    media_id INTEGER PRIMARY KEY REFERENCES media(id) ON DELETE CASCADE,
    text     TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS tags (
    media_id INTEGER NOT NULL REFERENCES media(id) ON DELETE CASCADE,
    tag      TEXT NOT NULL,
    PRIMARY KEY (media_id, tag)
);
CREATE INDEX IF NOT EXISTS tags_tag ON tags(tag);
";

/// Things the app can spot by itself. Pets are found this way.
const LABELS: &[(&str, &str)] = &[
    ("dog", "a photo of a dog"),
    ("cat", "a photo of a cat"),
    ("", "a photo of a person"),
    ("", "a photo of a group of people"),
    ("", "a photo of a baby"),
    ("", "a photo of a landscape"),
    ("", "a photo of food"),
    ("", "a photo of a building"),
    ("", "a photo of a room"),
    ("", "a photo of an object"),
    ("", "a photo of a toy"),
    ("", "a screenshot"),
    ("", "a photo of a document"),
    ("", "a photo of a bird"),
    ("", "a photo of a wild animal"),
    ("", "a photo of a farm animal"),
];
const LABEL_SURE: f32 = 0.6;

#[derive(Debug, Clone, Default, Serialize)]
pub struct AnalyzeSummary {
    pub analyzed: usize,
    pub faces: usize,
    pub failed: usize,
    pub cancelled: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SmartStatus {
    pub models_ready: bool,
    pub download_bytes: u64,
    pub pending: i64,
    pub analyzed: i64,
    pub people: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Person {
    pub id: i64,
    pub name: Option<String>,
    pub hidden: bool,
    pub count: i64,
    pub cover_media: Option<i64>,
    pub cover_thumb: Option<u8>,
    /// Face box inside the cover photo, as fractions: x, y, width, height.
    pub cover_box: Option<[f64; 4]>,
    /// Width and height of the cover photo, to cut the face out as a square.
    pub cover_size: Option<[i64; 2]>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FaceInPhoto {
    pub id: i64,
    pub person_id: Option<i64>,
    pub name: Option<String>,
    pub rect: [f64; 4],
}

const PENDING: &str =
    "missing = 0 AND ai < ?1 AND ((kind = 'photo' AND thumb != 0) OR (kind = 'video' AND thumb = 1))";

pub fn status(lib: &Library, models_dir: &Path) -> Result<SmartStatus> {
    let db = lib.db();
    let pending: i64 =
        db.query_row(&format!("SELECT COUNT(*) FROM media WHERE {PENDING}"), params![AI_VERSION], |r| r.get(0))?;
    let analyzed: i64 =
        db.query_row("SELECT COUNT(*) FROM media WHERE missing = 0 AND ai >= ?1", params![AI_VERSION], |r| r.get(0))?;
    let people: i64 = db.query_row("SELECT COUNT(*) FROM persons WHERE hidden = 0", [], |r| r.get(0))?;
    Ok(SmartStatus {
        models_ready: ai::models::models_ready(models_dir),
        download_bytes: ai::models::total_download_bytes(),
        pending,
        analyzed,
        people,
    })
}

struct Analyzer {
    faces: FaceModels,
    clip: ClipImage,
    ocr: OcrModels,
    labels: Vec<(&'static str, Vec<f32>)>,
}

struct Found {
    faces: Vec<ai::faces::Face>,
    clip: Vec<f32>,
    text: String,
    tags: Vec<&'static str>,
    width: u32,
    height: u32,
}

impl Analyzer {
    fn load(runtime_lib: &Path, models_dir: &Path) -> Result<Self> {
        let env = ai::runtime(runtime_lib)?;
        let threads = ai::default_threads();
        // The word model is only needed briefly, to describe the labels.
        let labels = {
            let mut text = ClipText::load(env, models_dir, threads)?;
            LABELS.iter().map(|(tag, prompt)| Ok((*tag, text.embed(prompt)?))).collect::<Result<Vec<_>>>()?
        };
        Ok(Analyzer {
            faces: FaceModels::load(env, models_dir, threads)?,
            clip: ClipImage::load(env, models_dir, threads)?,
            ocr: OcrModels::load(env, models_dir, threads)?,
            labels,
        })
    }

    fn look(&mut self, img: &image::RgbImage, read_text: bool) -> Result<Found> {
        let faces = self
            .faces
            .find(img)?
            .into_iter()
            .filter(|f| f.score >= FACE_MIN_SCORE && (f.rect[2] - f.rect[0]).min(f.rect[3] - f.rect[1]) >= FACE_MIN_SIDE)
            .collect();
        let clip = self.clip.embed(img)?;
        let text = if read_text { self.ocr.read(img).unwrap_or_default() } else { String::new() };
        // Which label fits best, and how sure are we?
        let scores: Vec<f32> = self.labels.iter().map(|(_, e)| 100.0 * ai::dot(&clip, e)).collect();
        let top = scores.iter().cloned().fold(f32::MIN, f32::max);
        let sum: f32 = scores.iter().map(|s| (s - top).exp()).sum();
        let tags = self
            .labels
            .iter()
            .zip(&scores)
            .filter(|((tag, _), s)| !tag.is_empty() && ((**s - top).exp() / sum) >= LABEL_SURE)
            .map(|((tag, _), _)| *tag)
            .collect();
        Ok(Found { faces, clip, text, tags, width: img.width(), height: img.height() })
    }
}

fn save(lib: &Library, media_id: i64, found: Option<&Found>) -> Result<usize> {
    let mut db = lib.db();
    let tx = db.transaction()?;
    tx.execute("DELETE FROM faces WHERE media_id = ?1", params![media_id])?;
    tx.execute("DELETE FROM clip WHERE media_id = ?1", params![media_id])?;
    tx.execute("DELETE FROM ocr WHERE media_id = ?1", params![media_id])?;
    tx.execute("DELETE FROM tags WHERE media_id = ?1", params![media_id])?;
    let mut count = 0;
    if let Some(found) = found {
        let (w, h) = (found.width as f64, found.height as f64);
        for face in &found.faces {
            let r = face.rect;
            tx.execute(
                "INSERT INTO faces(media_id, x, y, w, h, score, side, embedding) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                params![
                    media_id,
                    r[0] as f64 / w,
                    r[1] as f64 / h,
                    (r[2] - r[0]) as f64 / w,
                    (r[3] - r[1]) as f64 / h,
                    face.score,
                    (r[2] - r[0]).min(r[3] - r[1]),
                    ai::to_blob(&face.embedding)
                ],
            )?;
            count += 1;
        }
        tx.execute("INSERT INTO clip(media_id, embedding) VALUES (?1, ?2)", params![media_id, ai::to_blob(&found.clip)])?;
        if !found.text.is_empty() {
            tx.execute("INSERT INTO ocr(media_id, text) VALUES (?1, ?2)", params![media_id, found.text])?;
        }
        for tag in &found.tags {
            tx.execute("INSERT OR IGNORE INTO tags(media_id, tag) VALUES (?1, ?2)", params![media_id, tag])?;
        }
    }
    tx.execute("UPDATE media SET ai = ?1 WHERE id = ?2", params![AI_VERSION, media_id])?;
    tx.commit()?;
    Ok(count)
}

/// Looks at every photo that has not been analysed yet. Can be stopped at
/// any time; it carries on from where it stopped.
pub fn analyze(
    lib: &Library,
    runtime_lib: &Path,
    models_dir: &Path,
    cancel: &AtomicBool,
    on: &(dyn Fn(Progress) + Sync),
) -> Result<AnalyzeSummary> {
    let mut summary = AnalyzeSummary::default();
    let pending: Vec<(i64, String, bool)> = {
        let db = lib.db();
        let mut stmt = db.prepare(&format!(
            "SELECT id, path, kind = 'video' FROM media WHERE {PENDING} ORDER BY taken_at DESC"
        ))?;
        let rows = stmt.query_map(params![AI_VERSION], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let total = pending.len();
    if total == 0 {
        cluster(lib)?;
        return Ok(summary);
    }
    on(Progress { phase: "starting", done: 0, total });
    let mut analyzer = Analyzer::load(runtime_lib, models_dir)?;
    on(Progress { phase: "analyzing", done: 0, total });

    let mut since_cluster = 0;
    for group in pending.chunks(6) {
        if cancel.load(Ordering::Relaxed) {
            summary.cancelled = true;
            break;
        }
        // Opening the pictures is done side by side; the models then take turns.
        let images: Vec<_> = group
            .par_iter()
            .map(|(id, path, is_video)| {
                // For a video we look at its preview picture.
                let source = if *is_video { lib.thumb_path(*id) } else { PathBuf::from(path) };
                ai::load_working_image(&source, WORK_SIDE).ok()
            })
            .collect();
        for ((id, _, is_video), image) in group.iter().zip(images) {
            let found = image.and_then(|img| analyzer.look(&img, !*is_video).ok());
            if found.is_none() {
                summary.failed += 1;
            }
            summary.faces += save(lib, *id, found.as_ref())?;
            summary.analyzed += 1;
        }
        since_cluster += group.len();
        if since_cluster >= 300 {
            since_cluster = 0;
            cluster(lib)?;
        }
        on(Progress { phase: "analyzing", done: summary.analyzed, total });
    }
    on(Progress { phase: "grouping", done: 0, total: 0 });
    cluster(lib)?;
    Ok(summary)
}

// ---- people ----------------------------------------------------------------

struct FaceRow {
    id: i64,
    person: Option<i64>,
    side: f32,
    score: f32,
    embedding: Vec<f32>,
}

/// Puts faces that have no person yet into the right person, and starts a
/// new person when enough matching faces have turned up.
pub fn cluster(lib: &Library) -> Result<usize> {
    let mut faces: Vec<FaceRow> = {
        let db = lib.db();
        let mut stmt = db.prepare(
            "SELECT f.id, f.person_id, f.side, f.score, f.embedding FROM faces f
             JOIN media m ON m.id = f.media_id WHERE f.excluded = 0 AND m.missing = 0",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(FaceRow {
                id: r.get(0)?,
                person: r.get(1)?,
                side: r.get::<_, f64>(2)? as f32,
                score: r.get::<_, f64>(3)? as f32,
                embedding: ai::from_blob(&r.get::<_, Vec<u8>>(4)?),
            })
        })?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut todo: Vec<usize> = (0..faces.len()).filter(|i| faces[*i].person.is_none()).collect();
    if todo.is_empty() {
        return Ok(0);
    }
    // Clearest faces first: they make the most reliable starting points.
    todo.sort_by(|a, b| (faces[*b].side * faces[*b].score).total_cmp(&(faces[*a].side * faces[*a].score)));

    let mut changes: Vec<(i64, i64)> = Vec::new();
    for &i in &todo {
        if faces[i].person.is_some() {
            continue;
        }
        let me = &faces[i].embedding;
        let sims: Vec<f32> = faces.par_iter().map(|other| ai::dot(me, &other.embedding)).collect();
        let small = faces[i].side < 60.0;
        let need = if small { SAME_PERSON_SMALL } else { SAME_PERSON };
        // Is there a known person this face clearly belongs to?
        let best = sims
            .iter()
            .enumerate()
            .filter(|(j, s)| *j != i && **s >= need && faces[*j].person.is_some())
            .max_by(|a, b| a.1.total_cmp(b.1));
        if let Some((j, _)) = best {
            let person = faces[j].person.unwrap();
            faces[i].person = Some(person);
            changes.push((faces[i].id, person));
            continue;
        }
        // Otherwise: enough look-alikes to start a new person?
        let alike: Vec<usize> = sims
            .iter()
            .enumerate()
            .filter(|(j, s)| *j != i && **s >= NEW_PERSON && faces[*j].person.is_none())
            .map(|(j, _)| j)
            .collect();
        if !small && alike.len() + 1 >= NEW_PERSON_FACES {
            let person = {
                let db = lib.db();
                db.execute("INSERT INTO persons(created_at) VALUES (?1)", params![now_secs()])?;
                db.last_insert_rowid()
            };
            for j in std::iter::once(i).chain(alike) {
                faces[j].person = Some(person);
                changes.push((faces[j].id, person));
            }
        }
    }
    {
        let mut db = lib.db();
        let tx = db.transaction()?;
        for (face, person) in &changes {
            tx.execute("UPDATE faces SET person_id = ?1 WHERE id = ?2 AND excluded = 0", params![person, face])?;
        }
        tx.commit()?;
    }
    tidy_people(lib)?;
    Ok(changes.len())
}

/// Picks a cover face for each person and removes people with no faces left.
fn tidy_people(lib: &Library) -> Result<()> {
    let db = lib.db();
    db.execute("DELETE FROM persons WHERE id NOT IN (SELECT DISTINCT person_id FROM faces WHERE person_id IS NOT NULL)", [])?;
    db.execute(
        "UPDATE persons SET cover_face_id = (
             SELECT f.id FROM faces f JOIN media m ON m.id = f.media_id
             WHERE f.person_id = persons.id AND m.missing = 0 AND m.trashed_at IS NULL AND m.thumb = 1
             ORDER BY f.side * f.score DESC LIMIT 1)
         WHERE cover_face_id IS NULL
            OR cover_face_id NOT IN (SELECT id FROM faces WHERE person_id = persons.id)",
        [],
    )?;
    Ok(())
}

pub fn people(lib: &Library, include_hidden: bool) -> Result<Vec<Person>> {
    let db = lib.db();
    let mut stmt = db.prepare(
        "SELECT p.id, p.name, p.hidden,
                (SELECT COUNT(DISTINCT f.media_id) FROM faces f JOIN media m ON m.id = f.media_id
                  WHERE f.person_id = p.id AND m.missing = 0 AND m.trashed_at IS NULL),
                c.media_id, cm.thumb, c.x, c.y, c.w, c.h, cm.width, cm.height
         FROM persons p
         LEFT JOIN faces c ON c.id = p.cover_face_id
         LEFT JOIN media cm ON cm.id = c.media_id
         WHERE (?1 OR p.hidden = 0)",
    )?;
    let rows = stmt.query_map(params![include_hidden], |r| {
        let cover_media: Option<i64> = r.get(4)?;
        Ok(Person {
            id: r.get(0)?,
            name: r.get(1)?,
            hidden: r.get::<_, i64>(2)? != 0,
            count: r.get(3)?,
            cover_media,
            cover_thumb: r.get(5)?,
            cover_box: match cover_media {
                Some(_) => Some([r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?]),
                None => None,
            },
            cover_size: match (r.get::<_, Option<i64>>(10)?, r.get::<_, Option<i64>>(11)?) {
                (Some(w), Some(h)) if w > 0 && h > 0 => Some([w, h]),
                _ => None,
            },
        })
    })?;
    let mut list: Vec<Person> = rows.collect::<rusqlite::Result<Vec<_>>>()?.into_iter().filter(|p| p.count > 0).collect();
    // Named people first, then whoever appears in the most photos.
    list.sort_by(|a, b| b.name.is_some().cmp(&a.name.is_some()).then(b.count.cmp(&a.count)).then(a.id.cmp(&b.id)));
    Ok(list)
}

/// Moves every face of `from` into `into`, then removes `from`.
pub fn merge_people(lib: &Library, from: i64, into: i64) -> Result<()> {
    if from == into {
        return Ok(());
    }
    let db = lib.db();
    db.execute("UPDATE faces SET person_id = ?1 WHERE person_id = ?2", params![into, from])?;
    db.execute("DELETE FROM persons WHERE id = ?1", params![from])?;
    Ok(())
}

/// Names a person. If someone already has that name, the two are joined,
/// because that is how you tell the app "these are the same person".
/// Returns the id the person has afterwards.
pub fn rename_person(lib: &Library, id: i64, name: &str) -> Result<i64> {
    let name = name.trim();
    if name.is_empty() {
        lib.db().execute("UPDATE persons SET name = NULL WHERE id = ?1", params![id])?;
        return Ok(id);
    }
    let twin: Option<i64> = lib
        .db()
        .query_row("SELECT id FROM persons WHERE id != ?1 AND name = ?2 COLLATE NOCASE", params![id, name], |r| r.get(0))
        .optional()?;
    if let Some(twin) = twin {
        merge_people(lib, id, twin)?;
        lib.db().execute("UPDATE persons SET hidden = 0 WHERE id = ?1", params![twin])?;
        return Ok(twin);
    }
    lib.db().execute("UPDATE persons SET name = ?1 WHERE id = ?2", params![name, id])?;
    Ok(id)
}

pub fn set_person_hidden(lib: &Library, id: i64, hidden: bool) -> Result<()> {
    lib.db().execute("UPDATE persons SET hidden = ?1 WHERE id = ?2", params![hidden, id])?;
    Ok(())
}

/// "This is not them": takes these photos out of a person for good.
pub fn remove_from_person(lib: &Library, person: i64, media_ids: &[i64]) -> Result<usize> {
    let mut removed = 0;
    {
        let db = lib.db();
        for id in media_ids {
            removed += db.execute(
                "UPDATE faces SET person_id = NULL, excluded = 1 WHERE person_id = ?1 AND media_id = ?2",
                params![person, id],
            )?;
        }
    }
    tidy_people(lib)?;
    Ok(removed)
}

pub fn faces_in(lib: &Library, media_id: i64) -> Result<Vec<FaceInPhoto>> {
    let db = lib.db();
    let mut stmt = db.prepare(
        "SELECT f.id, f.person_id, p.name, f.x, f.y, f.w, f.h FROM faces f
         LEFT JOIN persons p ON p.id = f.person_id WHERE f.media_id = ?1 ORDER BY f.x",
    )?;
    let rows = stmt.query_map(params![media_id], |r| {
        Ok(FaceInPhoto { id: r.get(0)?, person_id: r.get(1)?, name: r.get(2)?, rect: [r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?] })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn text_in(lib: &Library, media_id: i64) -> Result<Option<String>> {
    Ok(lib.db().query_row("SELECT text FROM ocr WHERE media_id = ?1", params![media_id], |r| r.get(0)).optional()?)
}

// ---- search ------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct SearchResults {
    pub items: Vec<MediaLite>,
    /// People whose name was recognised in the search words.
    pub people: Vec<String>,
    /// How many results came from words read inside photos.
    pub text_matches: usize,
    /// False when the smart features are off, so only names and text were searched.
    pub by_content: bool,
}

fn live_items(lib: &Library) -> Result<HashMap<i64, MediaLite>> {
    let db = lib.db();
    let mut stmt = db.prepare(
        "SELECT id, taken_at, kind, thumb, favorite, duration_ms FROM media WHERE missing = 0 AND trashed_at IS NULL",
    )?;
    let rows = stmt.query_map([], |r| {
        let kind: String = r.get(2)?;
        Ok(MediaLite {
            id: r.get(0)?,
            t: r.get(1)?,
            k: if kind == "video" { 1 } else { 0 },
            th: r.get(3)?,
            f: r.get::<_, i64>(4)? != 0,
            d: r.get(5)?,
            tr: None,
        })
    })?;
    Ok(rows.map(|r| r.map(|m| (m.id, m))).collect::<rusqlite::Result<_>>()?)
}

fn contains_word(haystack: &str, needle: &str) -> bool {
    find_word(haystack, needle).is_some()
}

fn find_word(haystack: &str, needle: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(pos) = haystack[from..].find(needle) {
        let start = from + pos;
        let end = start + needle.len();
        let before = haystack[..start].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        let after = haystack[end..].chars().next().is_none_or(|c| !c.is_alphanumeric());
        if before && after {
            return Some(start);
        }
        from = end;
    }
    None
}

/// Finds photos for some typed words. `embed` turns words into CLIP numbers;
/// pass `None` when the models are not installed.
pub fn search(lib: &Library, query: &str, embed: Option<&mut dyn FnMut(&str) -> Result<Vec<f32>>>) -> Result<SearchResults> {
    let query = query.trim();
    if query.is_empty() {
        return Err(anyhow!("Type something to search for."));
    }
    let live = live_items(lib)?;
    let mut rest = query.to_lowercase();

    // 1. Names of people in the search words.
    let named: Vec<(i64, String)> = {
        let db = lib.db();
        let mut stmt = db.prepare("SELECT id, name FROM persons WHERE name IS NOT NULL ORDER BY LENGTH(name) DESC")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut people = Vec::new();
    let mut person_sets: Vec<HashSet<i64>> = Vec::new();
    for (id, name) in named {
        let lower = name.to_lowercase();
        if let Some(at) = find_word(&rest, &lower) {
            rest.replace_range(at..at + lower.len(), " ");
            let db = lib.db();
            let mut stmt = db.prepare("SELECT DISTINCT media_id FROM faces WHERE person_id = ?1")?;
            let ids = stmt.query_map(params![id], |r| r.get(0))?.collect::<rusqlite::Result<HashSet<i64>>>()?;
            person_sets.push(ids);
            people.push(name);
        }
    }
    let rest = rest.split_whitespace().filter(|w| !matches!(*w, "and" | "with" | "&")).collect::<Vec<_>>().join(" ");
    // Photos that have every named person in them.
    let with_people: Option<HashSet<i64>> = person_sets.into_iter().reduce(|a, b| a.intersection(&b).copied().collect());

    let mut order: Vec<i64> = Vec::new();
    let mut seen: HashSet<i64> = HashSet::new();
    let allowed = |id: &i64| live.contains_key(id) && with_people.as_ref().is_none_or(|set| set.contains(id));
    let newest_first = |ids: &mut Vec<i64>| ids.sort_by_key(|id| std::cmp::Reverse(live.get(id).map(|m| m.t).unwrap_or(0)));
    let mut text_matches = 0;
    let mut by_content = false;

    if rest.is_empty() {
        let mut ids: Vec<i64> = with_people.clone().unwrap_or_default().into_iter().filter(|id| live.contains_key(id)).collect();
        newest_first(&mut ids);
        order = ids;
    } else {
        // 2. Words read inside photos, and file names.
        let like = format!("%{}%", rest.replace('%', "").replace('_', " "));
        let mut ids: Vec<i64> = {
            let db = lib.db();
            let mut stmt = db.prepare(
                "SELECT media_id, text FROM ocr WHERE text LIKE ?1
                 UNION SELECT id, path FROM media WHERE path LIKE ?1",
            )?;
            let rows = stmt.query_map(params![like], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
            let mut out = Vec::new();
            for row in rows {
                let (id, text) = row?;
                // Whole words only, so "car" does not find "carousel".
                let text = text.to_lowercase().replace(['_', '\n'], " ");
                let name_only = text.rsplit(['/', '\\']).next().unwrap_or("").to_string();
                let haystack = if text.contains(['/', '\\']) && !text.contains(' ') { name_only } else { text };
                if contains_word(&haystack, &rest) {
                    out.push(id);
                }
            }
            out.sort_unstable();
            out.dedup();
            out
        };
        ids.retain(|id| allowed(id));
        newest_first(&mut ids);
        text_matches = ids.len();
        for id in ids {
            if seen.insert(id) {
                order.push(id);
            }
        }
        // 3. What the photo shows.
        if let Some(embed) = embed {
            let q = embed(&format!("a photo of {rest}"))?;
            by_content = true;
            let mut scored: Vec<(f32, i64)> = {
                let db = lib.db();
                let mut stmt = db.prepare("SELECT media_id, embedding FROM clip")?;
                let mut rows = stmt.query([])?;
                let mut out = Vec::new();
                while let Some(r) = rows.next()? {
                    let id: i64 = r.get(0)?;
                    if allowed(&id) {
                        let blob = r.get_ref(1)?.as_blob()?;
                        out.push((ai::dot(&q, &ai::from_blob(blob)), id));
                    }
                }
                out
            };
            scored.sort_by(|a, b| b.0.total_cmp(&a.0));
            if let Some(top) = scored.first().map(|s| s.0) {
                // A real match stands well clear of the typical photo. A named
                // person already narrows the pool, so there we just rank.
                let typical = scored[scored.len() / 2].0;
                let floor = if with_people.is_some() {
                    top - 0.06
                } else {
                    (typical + 0.06).max(top - 0.05).max(0.24)
                };
                for (score, id) in scored.into_iter().take(400) {
                    if score < floor {
                        break;
                    }
                    if seen.insert(id) {
                        order.push(id);
                    }
                }
            }
        }
    }
    let items = order.into_iter().filter_map(|id| live.get(&id).cloned()).collect();
    Ok(SearchResults { items, people, text_matches, by_content })
}
