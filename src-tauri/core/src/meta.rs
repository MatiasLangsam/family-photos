//! Reads dates, sizes and locations out of photo and video files.
//! Everything here only reads files. Nothing is ever written to an original.

use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const PHOTO_EXT: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "webp", "bmp", "tif", "tiff", "heic", "heif", "avif",
];
pub const VIDEO_EXT: &[&str] = &[
    "mp4", "mov", "m4v", "webm", "mkv", "avi", "3gp", "mts", "m2ts", "wmv", "mpg", "mpeg",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Photo,
    Video,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Photo => "photo",
            Kind::Video => "video",
        }
    }
}

pub fn kind_of(path: &Path) -> Option<Kind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if PHOTO_EXT.contains(&ext.as_str()) {
        Some(Kind::Photo)
    } else if VIDEO_EXT.contains(&ext.as_str()) {
        Some(Kind::Video)
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateSource {
    Exif,
    Sidecar,
    FileName,
    FileTime,
}

impl DateSource {
    pub fn as_str(self) -> &'static str {
        match self {
            DateSource::Exif => "exif",
            DateSource::Sidecar => "sidecar",
            DateSource::FileName => "filename",
            DateSource::FileTime => "filetime",
        }
    }
}

/// What we learn about one file. `taken_at` is the wall-clock time the photo
/// was taken, stored as seconds as if that wall clock were UTC, so the app
/// shows the time the camera showed no matter where the laptop is.
#[derive(Debug, Clone)]
pub struct FileMeta {
    pub kind: Kind,
    pub taken_at: i64,
    pub date_source: DateSource,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub camera: Option<String>,
}

fn naive_to_ts(dt: NaiveDateTime) -> i64 {
    dt.and_utc().timestamp()
}

pub fn system_time_to_wall(t: SystemTime) -> i64 {
    let local: DateTime<Local> = t.into();
    naive_to_ts(local.naive_local())
}

/// Turns a wall-clock timestamp back into a real point in time on this laptop.
pub fn wall_to_system_time(ts: i64) -> Option<SystemTime> {
    let naive = DateTime::from_timestamp(ts, 0)?.naive_utc();
    let local = Local.from_local_datetime(&naive).earliest()?;
    Some(local.into())
}

fn parse_exif_datetime(s: &str) -> Option<i64> {
    let s = s.trim().trim_matches('\0');
    let dt = NaiveDateTime::parse_from_str(s, "%Y:%m:%d %H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S"))
        .ok()?;
    let year = dt.date().format("%Y").to_string().parse::<i32>().ok()?;
    if !(1900..=2100).contains(&year) {
        return None;
    }
    Some(naive_to_ts(dt))
}

struct ExifInfo {
    taken_at: Option<i64>,
    orientation: u32,
    lat: Option<f64>,
    lon: Option<f64>,
    camera: Option<String>,
}

fn gps_coord(exif: &exif::Exif, tag: exif::Tag, ref_tag: exif::Tag) -> Option<f64> {
    let field = exif.get_field(tag, exif::In::PRIMARY)?;
    let exif::Value::Rational(ref parts) = field.value else {
        return None;
    };
    if parts.len() < 3 {
        return None;
    }
    let mut value = parts[0].to_f64() + parts[1].to_f64() / 60.0 + parts[2].to_f64() / 3600.0;
    if !value.is_finite() {
        return None;
    }
    if let Some(r) = exif.get_field(ref_tag, exif::In::PRIMARY) {
        let text = r.display_value().to_string();
        if text.starts_with('S') || text.starts_with('W') {
            value = -value;
        }
    }
    Some(value)
}

fn ascii_field(exif: &exif::Exif, tag: exif::Tag) -> Option<String> {
    let field = exif.get_field(tag, exif::In::PRIMARY)?;
    if let exif::Value::Ascii(ref parts) = field.value {
        let bytes = parts.first()?;
        let text = String::from_utf8_lossy(bytes).trim().trim_matches('\0').to_string();
        if text.is_empty() {
            None
        } else {
            Some(text)
        }
    } else {
        None
    }
}

fn read_exif(path: &Path) -> Option<ExifInfo> {
    let file = File::open(path).ok()?;
    let mut reader = BufReader::new(file);
    let exif = exif::Reader::new().read_from_container(&mut reader).ok()?;
    let taken_at = [exif::Tag::DateTimeOriginal, exif::Tag::DateTimeDigitized, exif::Tag::DateTime]
        .iter()
        .find_map(|tag| ascii_field(&exif, *tag).and_then(|s| parse_exif_datetime(&s)));
    let orientation = exif
        .get_field(exif::Tag::Orientation, exif::In::PRIMARY)
        .and_then(|f| f.value.get_uint(0))
        .unwrap_or(1);
    let lat = gps_coord(&exif, exif::Tag::GPSLatitude, exif::Tag::GPSLatitudeRef);
    let lon = gps_coord(&exif, exif::Tag::GPSLongitude, exif::Tag::GPSLongitudeRef);
    let (lat, lon) = match (lat, lon) {
        (Some(a), Some(b)) if !(a == 0.0 && b == 0.0) && a.abs() <= 90.0 && b.abs() <= 180.0 => {
            (Some(a), Some(b))
        }
        _ => (None, None),
    };
    let camera = match (ascii_field(&exif, exif::Tag::Make), ascii_field(&exif, exif::Tag::Model)) {
        (Some(make), Some(model)) if !model.to_lowercase().starts_with(&make.to_lowercase()) => {
            Some(format!("{make} {model}"))
        }
        (_, Some(model)) => Some(model),
        (Some(make), None) => Some(make),
        _ => None,
    };
    Some(ExifInfo { taken_at, orientation, lat, lon, camera })
}

/// Google Photos exports put the real date in a small .json file next to
/// each photo. This finds that file, whatever Google named it that year.
pub fn find_takeout_sidecar(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    let dir = path.parent()?;
    for suffix in [".json", ".supplemental-metadata.json"] {
        let candidate = dir.join(format!("{name}{suffix}"));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    // Long names get cut off, for example "IMG_1234.jpg.supplemental-me.json".
    let prefix = format!("{name}.");
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let other = entry.file_name();
        let Some(other) = other.to_str() else { continue };
        if other.len() > prefix.len() && other.starts_with(&prefix) && other.ends_with(".json") {
            return Some(entry.path());
        }
    }
    None
}

fn sidecar_date(path: &Path) -> Option<i64> {
    let sidecar = find_takeout_sidecar(path)?;
    let text = std::fs::read_to_string(sidecar).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    let stamp = &json.get("photoTakenTime")?.get("timestamp")?;
    let secs = match stamp {
        serde_json::Value::String(s) => s.parse::<i64>().ok()?,
        serde_json::Value::Number(n) => n.as_i64()?,
        _ => return None,
    };
    if secs <= 0 {
        return None;
    }
    let utc = DateTime::from_timestamp(secs, 0)?;
    Some(naive_to_ts(utc.with_timezone(&Local).naive_local()))
}

fn digits(bytes: &[u8], at: usize, count: usize) -> Option<u32> {
    let slice = bytes.get(at..at + count)?;
    let mut value = 0u32;
    for b in slice {
        if !b.is_ascii_digit() {
            return None;
        }
        value = value * 10 + (b - b'0') as u32;
    }
    Some(value)
}

/// Finds a date in names like IMG_20190704_153000.jpg, PXL_20201231_235959123.mp4,
/// "2019-07-04 15.30.00.jpg" or "Screenshot 2021-03-05 at 10.11.12.png".
pub fn date_from_file_name(name: &str) -> Option<i64> {
    let b = name.as_bytes();
    for start in 0..b.len() {
        if start > 0 && b[start - 1].is_ascii_digit() {
            continue;
        }
        let Some(year) = digits(b, start, 4) else { continue };
        if !(1990..=2100).contains(&year) {
            continue;
        }
        let mut i = start + 4;
        let separated = matches!(b.get(i), Some(b'-' | b'_' | b'.'));
        if separated {
            i += 1;
        }
        let Some(month) = digits(b, i, 2) else { continue };
        i += 2;
        if separated {
            if !matches!(b.get(i), Some(b'-' | b'_' | b'.')) {
                continue;
            }
            i += 1;
        }
        let Some(day) = digits(b, i, 2) else { continue };
        i += 2;
        let Some(date) = NaiveDate::from_ymd_opt(year as i32, month, day) else { continue };

        // Optional time right after the date.
        let mut time = None;
        let mut j = i;
        if name[j.min(name.len())..].starts_with(" at ") {
            j += 4;
        } else if matches!(b.get(j), Some(b'_' | b'-' | b' ' | b'T')) {
            j += 1;
        } else if !separated && b.get(j).is_some_and(|c| c.is_ascii_digit()) {
            // Eight digits followed by more digits is not a date we trust.
            continue;
        }
        if let Some(h) = digits(b, j, 2) {
            let mut k = j + 2;
            let time_sep = matches!(b.get(k), Some(b'.' | b':' | b'-' | b'_'));
            if time_sep {
                k += 1;
            }
            if let Some(m) = digits(b, k, 2) {
                k += 2;
                if time_sep && matches!(b.get(k), Some(b'.' | b':' | b'-' | b'_')) {
                    k += 1;
                }
                if let Some(s) = digits(b, k, 2) {
                    time = date.and_hms_opt(h, m, s);
                }
            }
        }
        let dt = time.unwrap_or_else(|| date.and_hms_opt(12, 0, 0).unwrap());
        return Some(naive_to_ts(dt));
    }
    None
}

/// Reads everything the catalog wants to know about one file.
pub fn read_meta(path: &Path, mtime: SystemTime) -> Option<FileMeta> {
    let kind = kind_of(path)?;
    let exif = if kind == Kind::Photo { read_exif(path) } else { None };

    let (mut width, mut height) = (None, None);
    if kind == Kind::Photo {
        if let Ok((w, h)) = image::image_dimensions(path) {
            let rotated = exif.as_ref().is_some_and(|e| (5..=8).contains(&e.orientation));
            if rotated {
                width = Some(h);
                height = Some(w);
            } else {
                width = Some(w);
                height = Some(h);
            }
        }
    }

    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let (taken_at, date_source) = if let Some(ts) = exif.as_ref().and_then(|e| e.taken_at) {
        (ts, DateSource::Exif)
    } else if let Some(ts) = sidecar_date(path) {
        (ts, DateSource::Sidecar)
    } else if let Some(ts) = date_from_file_name(name) {
        (ts, DateSource::FileName)
    } else {
        (system_time_to_wall(mtime), DateSource::FileTime)
    };

    Some(FileMeta {
        kind,
        taken_at,
        date_source,
        width,
        height,
        lat: exif.as_ref().and_then(|e| e.lat),
        lon: exif.as_ref().and_then(|e| e.lon),
        camera: exif.and_then(|e| e.camera),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ymd_hms(ts: i64) -> String {
        DateTime::from_timestamp(ts, 0).unwrap().format("%Y-%m-%d %H:%M:%S").to_string()
    }

    #[test]
    fn file_name_dates() {
        let cases = [
            ("IMG_20190704_153000.jpg", "2019-07-04 15:30:00"),
            ("PXL_20201231_235959123.mp4", "2020-12-31 23:59:59"),
            ("2019-07-04 15.30.00.jpg", "2019-07-04 15:30:00"),
            ("Screenshot 2021-03-05 at 10.11.12.png", "2021-03-05 10:11:12"),
            ("VID-20180102-WA0003.mp4", "2018-01-02 12:00:00"),
            ("20170809_101112.jpg", "2017-08-09 10:11:12"),
            ("Screenshot_2022-05-06-07-08-09.png", "2022-05-06 07:08:09"),
        ];
        for (name, want) in cases {
            let got = date_from_file_name(name).map(ymd_hms);
            assert_eq!(got.as_deref(), Some(want), "{name}");
        }
        for name in ["IMG_1234.jpg", "DSC00012.JPG", "1609459200000.jpg", "20201399_000000.jpg", "family.png"] {
            assert_eq!(date_from_file_name(name), None, "{name}");
        }
    }

    #[test]
    fn exif_dates() {
        assert_eq!(parse_exif_datetime("2015:06:07 08:09:10").map(ymd_hms).as_deref(), Some("2015-06-07 08:09:10"));
        assert_eq!(parse_exif_datetime("0000:00:00 00:00:00"), None);
        assert_eq!(parse_exif_datetime("garbage"), None);
    }

    #[test]
    fn kinds() {
        assert_eq!(kind_of(Path::new("a/b/C.JPG")), Some(Kind::Photo));
        assert_eq!(kind_of(Path::new("clip.MOV")), Some(Kind::Video));
        assert_eq!(kind_of(Path::new("notes.txt")), None);
        assert_eq!(kind_of(Path::new("noext")), None);
    }
}
