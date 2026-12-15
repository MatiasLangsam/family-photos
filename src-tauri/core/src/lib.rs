//! The engine behind Family Photos: the catalog (one SQLite file), the folder
//! scan, thumbnails and import. It has no window code, so it can be tested on
//! its own.
//!
//! Safety rule for this whole crate: files inside the user's photo folders are
//! only ever read. The only writes are to the app's own data folder, and
//! copies made by import into the folder the user chose.

pub mod ai;
pub mod import;
pub mod meta;
pub mod scan;
pub mod smart;

use anyhow::{anyhow, Context, Result};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// How long a photo stays in Trash before it drops out of the Trash list.
pub const TRASH_DAYS: i64 = 30;

pub struct Library {
    conn: Mutex<Connection>,
    data_dir: PathBuf,
}

#[derive(Debug, Clone, Serialize)]
pub struct Folder {
    pub id: i64,
    pub path: String,
    pub available: bool,
    pub count: i64,
}

/// One tile in a grid. Field names are short because a big library sends
/// tens of thousands of these at once.
#[derive(Debug, Clone, Serialize)]
pub struct MediaLite {
    pub id: i64,
    /// Wall-clock time taken, in seconds.
    pub t: i64,
    /// 0 = photo, 1 = video.
    pub k: u8,
    /// Thumbnail state: 0 = not made yet, 1 = ready, 2 = could not be made.
    pub th: u8,
    /// Favorite.
    pub f: bool,
    /// Video length in milliseconds, when known.
    pub d: Option<i64>,
    /// Seconds since the item was put in Trash (Trash view only).
    pub tr: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MediaDetail {
    pub id: i64,
    pub path: String,
    pub file_name: String,
    pub kind: String,
    pub taken_at: i64,
    pub date_source: String,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub duration_ms: Option<i64>,
    pub size: i64,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub camera: Option<String>,
    pub favorite: bool,
    pub archived: bool,
    pub trashed: bool,
    pub thumb: u8,
    pub albums: Vec<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Album {
    pub id: i64,
    pub name: String,
    pub count: i64,
    pub cover_id: Option<i64>,
    pub cover_thumb: Option<u8>,
    pub newest: Option<i64>,
    pub oldest: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "view", rename_all = "lowercase")]
pub enum View {
    Timeline,
    Favorites,
    Archive,
    Trash,
    Album { id: i64 },
    Person { id: i64 },
    Tag { tag: String },
}

#[derive(Debug, Clone, Serialize)]
pub struct Counts {
    pub photos: i64,
    pub videos: i64,
    pub favorites: i64,
    pub archived: i64,
    pub trashed: i64,
    pub missing: i64,
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS folders (
    id   INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE
);
CREATE TABLE IF NOT EXISTS media (
    id          INTEGER PRIMARY KEY,
    folder_id   INTEGER NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
    path        TEXT NOT NULL UNIQUE,
    kind        TEXT NOT NULL,
    taken_at    INTEGER NOT NULL,
    date_source TEXT NOT NULL,
    width       INTEGER,
    height      INTEGER,
    duration_ms INTEGER,
    size        INTEGER NOT NULL,
    mtime       INTEGER NOT NULL,
    hash        TEXT,
    lat         REAL,
    lon         REAL,
    camera      TEXT,
    favorite    INTEGER NOT NULL DEFAULT 0,
    archived    INTEGER NOT NULL DEFAULT 0,
    trashed_at  INTEGER,
    thumb       INTEGER NOT NULL DEFAULT 0,
    missing     INTEGER NOT NULL DEFAULT 0,
    added_at    INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS media_taken ON media(taken_at DESC);
CREATE INDEX IF NOT EXISTS media_size ON media(size);
CREATE TABLE IF NOT EXISTS albums (
    id         INTEGER PRIMARY KEY,
    name       TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS album_items (
    album_id INTEGER NOT NULL REFERENCES albums(id) ON DELETE CASCADE,
    media_id INTEGER NOT NULL REFERENCES media(id) ON DELETE CASCADE,
    added_at INTEGER NOT NULL,
    PRIMARY KEY (album_id, media_id)
);
CREATE INDEX IF NOT EXISTS album_items_media ON album_items(media_id);
CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
";

fn id_list(ids: &[i64]) -> String {
    let marks = vec!["?"; ids.len()].join(",");
    format!("({marks})")
}

impl Library {
    /// Opens (or creates) the catalog inside the app's own data folder.
    pub fn open(data_dir: &Path) -> Result<Library> {
        std::fs::create_dir_all(data_dir.join("thumbs"))
            .with_context(|| format!("cannot create {}", data_dir.display()))?;
        let conn = Connection::open(data_dir.join("catalog.db"))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        conn.execute_batch(SCHEMA)?;
        conn.execute_batch(smart::SMART_SCHEMA)?;
        // Added in Phase 2: which photos the smart features have looked at.
        let has_ai: bool = conn.prepare("SELECT 1 FROM pragma_table_info('media') WHERE name = 'ai'")?.exists([])?;
        if !has_ai {
            conn.execute_batch("ALTER TABLE media ADD COLUMN ai INTEGER NOT NULL DEFAULT 0")?;
        }
        Ok(Library { conn: Mutex::new(conn), data_dir: data_dir.to_path_buf() })
    }

    pub(crate) fn db(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn thumbs_dir(&self) -> PathBuf {
        self.data_dir.join("thumbs")
    }

    pub fn thumb_path(&self, id: i64) -> PathBuf {
        self.thumbs_dir().join(format!("{:02x}", id.rem_euclid(256))).join(format!("{id}.jpg"))
    }

    // ---- folders -------------------------------------------------------

    pub fn folders(&self) -> Result<Vec<Folder>> {
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT f.id, f.path,
                    (SELECT COUNT(*) FROM media m WHERE m.folder_id = f.id AND m.missing = 0)
             FROM folders f ORDER BY f.path",
        )?;
        let rows = stmt.query_map([], |r| {
            let path: String = r.get(1)?;
            Ok(Folder { id: r.get(0)?, available: Path::new(&path).is_dir(), path, count: r.get(2)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn add_folder(&self, path: &Path) -> Result<Folder> {
        if !path.is_dir() {
            return Err(anyhow!("That folder could not be opened: {}", path.display()));
        }
        if path.starts_with(&self.data_dir) {
            return Err(anyhow!("That is the app's own data folder. Pick the folder where your photos are."));
        }
        let text = path.to_string_lossy().to_string();
        let db = self.db();
        db.execute("INSERT OR IGNORE INTO folders(path) VALUES (?1)", params![text])?;
        let id: i64 = db.query_row("SELECT id FROM folders WHERE path = ?1", params![text], |r| r.get(0))?;
        Ok(Folder { id, path: text, available: true, count: 0 })
    }

    /// Forgets a folder. The photos inside it stay on disk, untouched.
    pub fn remove_folder(&self, id: i64) -> Result<()> {
        let ids: Vec<i64> = {
            let db = self.db();
            let mut stmt = db.prepare("SELECT id FROM media WHERE folder_id = ?1")?;
            let rows = stmt.query_map(params![id], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for media_id in &ids {
            let _ = std::fs::remove_file(self.thumb_path(*media_id));
        }
        self.db().execute("DELETE FROM folders WHERE id = ?1", params![id])?;
        Ok(())
    }

    // ---- browsing ------------------------------------------------------

    pub fn list_media(&self, view: &View) -> Result<Vec<MediaLite>> {
        let now = now_secs();
        let cutoff = now - TRASH_DAYS * 86_400;
        let (filter, order) = match view {
            View::Timeline => ("m.trashed_at IS NULL AND m.archived = 0".to_string(), "m.taken_at DESC, m.id DESC"),
            View::Favorites => ("m.trashed_at IS NULL AND m.favorite = 1".to_string(), "m.taken_at DESC, m.id DESC"),
            View::Archive => ("m.trashed_at IS NULL AND m.archived = 1".to_string(), "m.taken_at DESC, m.id DESC"),
            View::Trash => (format!("m.trashed_at IS NOT NULL AND m.trashed_at > {cutoff}"), "m.trashed_at DESC, m.id DESC"),
            View::Album { id } => (
                format!("m.trashed_at IS NULL AND m.id IN (SELECT media_id FROM album_items WHERE album_id = {id})"),
                "m.taken_at DESC, m.id DESC",
            ),
            View::Person { id } => (
                format!("m.trashed_at IS NULL AND m.id IN (SELECT media_id FROM faces WHERE person_id = {id})"),
                "m.taken_at DESC, m.id DESC",
            ),
            View::Tag { tag } => {
                let safe: String = tag.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
                (
                    format!("m.trashed_at IS NULL AND m.id IN (SELECT media_id FROM tags WHERE tag = '{safe}')"),
                    "m.taken_at DESC, m.id DESC",
                )
            }
        };
        let sql = format!(
            "SELECT m.id, m.taken_at, m.kind, m.thumb, m.favorite, m.duration_ms, m.trashed_at
             FROM media m WHERE m.missing = 0 AND {filter} ORDER BY {order}"
        );
        let db = self.db();
        let mut stmt = db.prepare(&sql)?;
        let rows = stmt.query_map([], |r| {
            let kind: String = r.get(2)?;
            let trashed_at: Option<i64> = r.get(6)?;
            Ok(MediaLite {
                id: r.get(0)?,
                t: r.get(1)?,
                k: if kind == "video" { 1 } else { 0 },
                th: r.get(3)?,
                f: r.get::<_, i64>(4)? != 0,
                d: r.get(5)?,
                tr: trashed_at.map(|at| now - at),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn get_media(&self, id: i64) -> Result<MediaDetail> {
        let db = self.db();
        let mut detail = db
            .query_row(
                "SELECT id, path, kind, taken_at, date_source, width, height, duration_ms, size,
                        lat, lon, camera, favorite, archived, trashed_at, thumb
                 FROM media WHERE id = ?1",
                params![id],
                |r| {
                    let path: String = r.get(1)?;
                    let file_name = Path::new(&path)
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    Ok(MediaDetail {
                        id: r.get(0)?,
                        file_name,
                        path,
                        kind: r.get(2)?,
                        taken_at: r.get(3)?,
                        date_source: r.get(4)?,
                        width: r.get(5)?,
                        height: r.get(6)?,
                        duration_ms: r.get(7)?,
                        size: r.get(8)?,
                        lat: r.get(9)?,
                        lon: r.get(10)?,
                        camera: r.get(11)?,
                        favorite: r.get::<_, i64>(12)? != 0,
                        archived: r.get::<_, i64>(13)? != 0,
                        trashed: r.get::<_, Option<i64>>(14)?.is_some(),
                        thumb: r.get(15)?,
                        albums: Vec::new(),
                    })
                },
            )
            .optional()?
            .ok_or_else(|| anyhow!("That photo is no longer in the library."))?;
        let mut stmt = db.prepare("SELECT album_id FROM album_items WHERE media_id = ?1")?;
        let rows = stmt.query_map(params![id], |r| r.get(0))?;
        detail.albums = rows.collect::<rusqlite::Result<_>>()?;
        Ok(detail)
    }

    pub fn counts(&self) -> Result<Counts> {
        let cutoff = now_secs() - TRASH_DAYS * 86_400;
        let db = self.db();
        Ok(db.query_row(
            "SELECT
               COALESCE(SUM(missing = 0 AND trashed_at IS NULL AND archived = 0 AND kind = 'photo'), 0),
               COALESCE(SUM(missing = 0 AND trashed_at IS NULL AND archived = 0 AND kind = 'video'), 0),
               COALESCE(SUM(missing = 0 AND trashed_at IS NULL AND favorite = 1), 0),
               COALESCE(SUM(missing = 0 AND trashed_at IS NULL AND archived = 1), 0),
               COALESCE(SUM(missing = 0 AND trashed_at IS NOT NULL AND trashed_at > ?1), 0),
               COALESCE(SUM(missing = 1), 0)
             FROM media",
            params![cutoff],
            |r| {
                Ok(Counts {
                    photos: r.get(0)?,
                    videos: r.get(1)?,
                    favorites: r.get(2)?,
                    archived: r.get(3)?,
                    trashed: r.get(4)?,
                    missing: r.get(5)?,
                })
            },
        )?)
    }

    // ---- flags ---------------------------------------------------------

    fn update_ids(&self, set: &str, ids: &[i64]) -> Result<usize> {
        if ids.is_empty() {
            return Ok(0);
        }
        let mut changed = 0;
        let db = self.db();
        for chunk in ids.chunks(500) {
            let sql = format!("UPDATE media SET {set} WHERE id IN {}", id_list(chunk));
            changed += db.execute(&sql, params_from_iter(chunk.iter()))?;
        }
        Ok(changed)
    }

    pub fn set_favorite(&self, ids: &[i64], on: bool) -> Result<usize> {
        self.update_ids(&format!("favorite = {}", on as i32), ids)
    }

    pub fn set_archived(&self, ids: &[i64], on: bool) -> Result<usize> {
        self.update_ids(&format!("archived = {}", on as i32), ids)
    }

    /// Trash only hides a photo inside the app. The file on disk is never
    /// deleted, moved or changed.
    pub fn set_trashed(&self, ids: &[i64], on: bool) -> Result<usize> {
        if on {
            self.update_ids(&format!("trashed_at = {}", now_secs()), ids)
        } else {
            self.update_ids("trashed_at = NULL", ids)
        }
    }

    // ---- albums --------------------------------------------------------

    pub fn albums(&self) -> Result<Vec<Album>> {
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT a.id, a.name,
                    COUNT(m.id), MAX(m.taken_at), MIN(m.taken_at),
                    (SELECT m2.id FROM album_items i2 JOIN media m2 ON m2.id = i2.media_id
                      WHERE i2.album_id = a.id AND m2.missing = 0 AND m2.trashed_at IS NULL
                      ORDER BY m2.taken_at DESC LIMIT 1)
             FROM albums a
             LEFT JOIN album_items i ON i.album_id = a.id
             LEFT JOIN media m ON m.id = i.media_id AND m.missing = 0 AND m.trashed_at IS NULL
             GROUP BY a.id ORDER BY a.created_at DESC, a.id DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Album {
                id: r.get(0)?,
                name: r.get(1)?,
                count: r.get(2)?,
                newest: r.get(3)?,
                oldest: r.get(4)?,
                cover_id: r.get(5)?,
                cover_thumb: None,
            })
        })?;
        let mut albums: Vec<Album> = rows.collect::<rusqlite::Result<_>>()?;
        for album in &mut albums {
            if let Some(cover) = album.cover_id {
                album.cover_thumb =
                    db.query_row("SELECT thumb FROM media WHERE id = ?1", params![cover], |r| r.get(0)).optional()?;
            }
        }
        Ok(albums)
    }

    pub fn create_album(&self, name: &str) -> Result<i64> {
        let name = name.trim();
        if name.is_empty() {
            return Err(anyhow!("Give the album a name."));
        }
        let db = self.db();
        db.execute("INSERT INTO albums(name, created_at) VALUES (?1, ?2)", params![name, now_secs()])?;
        Ok(db.last_insert_rowid())
    }

    pub fn rename_album(&self, id: i64, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(anyhow!("Give the album a name."));
        }
        self.db().execute("UPDATE albums SET name = ?1 WHERE id = ?2", params![name, id])?;
        Ok(())
    }

    /// Deletes the album only. The photos in it stay in the library.
    pub fn delete_album(&self, id: i64) -> Result<()> {
        self.db().execute("DELETE FROM albums WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn add_to_album(&self, album_id: i64, ids: &[i64]) -> Result<usize> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let mut added = 0;
        {
            let mut stmt =
                tx.prepare("INSERT OR IGNORE INTO album_items(album_id, media_id, added_at) VALUES (?1, ?2, ?3)")?;
            let now = now_secs();
            for id in ids {
                added += stmt.execute(params![album_id, id, now])?;
            }
        }
        tx.commit()?;
        Ok(added)
    }

    pub fn remove_from_album(&self, album_id: i64, ids: &[i64]) -> Result<usize> {
        let db = self.db();
        let mut removed = 0;
        for chunk in ids.chunks(500) {
            let sql = format!("DELETE FROM album_items WHERE album_id = {album_id} AND media_id IN {}", id_list(chunk));
            removed += db.execute(&sql, params_from_iter(chunk.iter()))?;
        }
        Ok(removed)
    }

    // ---- video thumbnails ----------------------------------------------

    /// Videos that still need a thumbnail. The window makes these, because
    /// it already knows how to play video.
    pub fn videos_needing_thumbs(&self, limit: i64) -> Result<Vec<(i64, String)>> {
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT id, path FROM media WHERE kind = 'video' AND thumb = 0 AND missing = 0
             ORDER BY taken_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Stores a video thumbnail made by the window. `jpeg` of `None` records
    /// that this video cannot be previewed, so we stop retrying.
    pub fn save_video_thumb(
        &self,
        id: i64,
        jpeg: Option<&[u8]>,
        duration_ms: Option<i64>,
        width: Option<i64>,
        height: Option<i64>,
    ) -> Result<()> {
        let state = match jpeg {
            Some(bytes) if bytes.len() > 100 => {
                let path = self.thumb_path(id);
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&path, bytes)?;
                1
            }
            _ => 2,
        };
        self.db().execute(
            "UPDATE media SET thumb = ?1,
                    duration_ms = COALESCE(?2, duration_ms),
                    width = COALESCE(?3, width),
                    height = COALESCE(?4, height)
             WHERE id = ?5",
            params![state, duration_ms, width, height, id],
        )?;
        Ok(())
    }

    // ---- settings ------------------------------------------------------

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .db()
            .query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0))
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.db().execute(
            "INSERT INTO settings(key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}
