use photos_core::import::{hash_file, import};
use photos_core::scan::scan;
use photos_core::{Library, View};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

fn write_photo(path: &Path, seed: u8) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let img = image::RgbImage::from_fn(640, 480, |x, y| {
        image::Rgb([(x % 256) as u8 ^ seed, (y % 256) as u8, seed.wrapping_mul(7)])
    });
    img.save(path).unwrap();
}

fn snapshot(root: &Path) -> BTreeMap<PathBuf, String> {
    walkdir::WalkDir::new(root)
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file())
        .map(|e| (e.path().to_path_buf(), hash_file(e.path()).unwrap()))
        .collect()
}

fn run_scan(lib: &Library) -> photos_core::scan::ScanSummary {
    scan(lib, &AtomicBool::new(false), &|_| {}).unwrap()
}

fn year_of(ts: i64) -> String {
    chrono::DateTime::from_timestamp(ts, 0).unwrap().format("%Y-%m-%d").to_string()
}

#[test]
fn scan_browse_and_flags() {
    let tmp = tempfile::tempdir().unwrap();
    let photos = tmp.path().join("Photos");
    let data = tmp.path().join("appdata");
    write_photo(&photos.join("IMG_20190704_153000.jpg"), 1);
    write_photo(&photos.join("trip/IMG_20210102_080000.png"), 2);
    write_photo(&photos.join("trip/2020-05-06 07.08.09.jpg"), 3);
    std::fs::write(photos.join("trip/VID_20220303_101010.mp4"), b"not really a video").unwrap();
    std::fs::write(photos.join("notes.txt"), b"ignore me").unwrap();
    std::fs::write(photos.join("broken_20180101_000000.jpg"), b"this is not a jpeg").unwrap();
    write_photo(&photos.join(".hidden/IMG_20100101_000000.jpg"), 4);
    let before = snapshot(&photos);

    let lib = Library::open(&data).unwrap();
    let folder = lib.add_folder(&photos).unwrap();
    let first = run_scan(&lib);
    assert_eq!(first.found, 5);
    assert_eq!(first.added, 5);
    assert_eq!(first.thumbnails, 3);
    assert_eq!(first.thumbnail_failures, 1);

    // Newest first, dates read from the file names.
    let all = lib.list_media(&View::Timeline).unwrap();
    let days: Vec<String> = all.iter().map(|m| year_of(m.t)).collect();
    assert_eq!(days, ["2022-03-03", "2021-01-02", "2020-05-06", "2019-07-04", "2018-01-01"]);
    assert_eq!(all[0].k, 1);
    assert_eq!(all[0].th, 0, "video thumbnails are made by the window");
    assert_eq!(all[1].th, 1);
    assert_eq!(all[4].th, 2, "a broken photo is marked, not retried forever");
    for item in &all[1..4] {
        let thumb = lib.thumb_path(item.id);
        let (w, h) = image::image_dimensions(&thumb).unwrap();
        assert!(w <= 512 && h <= 512 && w.max(h) == 512, "{w}x{h}");
    }
    let detail = lib.get_media(all[1].id).unwrap();
    assert_eq!((detail.width, detail.height), (Some(640), Some(480)));
    assert_eq!(detail.date_source, "filename");
    assert_eq!(detail.file_name, "IMG_20210102_080000.png");

    // A second scan finds nothing new.
    let second = run_scan(&lib);
    assert_eq!((second.added, second.updated, second.thumbnails, second.missing), (0, 0, 0, 0));

    // Favorites, archive and trash only change the catalog.
    let (a, b, c) = (all[1].id, all[2].id, all[3].id);
    lib.set_favorite(&[a, b], true).unwrap();
    lib.set_archived(&[b], true).unwrap();
    lib.set_trashed(&[c], true).unwrap();
    let ids = |v: View| lib.list_media(&v).unwrap().iter().map(|m| m.id).collect::<Vec<_>>();
    assert_eq!(ids(View::Favorites), [a, b]);
    assert_eq!(ids(View::Archive), [b]);
    assert_eq!(ids(View::Trash), [c]);
    assert!(!ids(View::Timeline).contains(&b) && !ids(View::Timeline).contains(&c));
    let counts = lib.counts().unwrap();
    assert_eq!((counts.photos, counts.videos, counts.favorites, counts.archived, counts.trashed), (2, 1, 2, 1, 1));
    lib.set_trashed(&[c], false).unwrap();
    assert!(ids(View::Timeline).contains(&c));

    // Albums.
    let album = lib.create_album("  Summer  ").unwrap();
    assert!(lib.create_album("   ").is_err());
    assert_eq!(lib.add_to_album(album, &[a, c, c]).unwrap(), 2);
    assert_eq!(lib.add_to_album(album, &[a]).unwrap(), 0);
    let albums = lib.albums().unwrap();
    assert_eq!((albums[0].name.as_str(), albums[0].count, albums[0].cover_id), ("Summer", 2, Some(a)));
    assert_eq!(ids(View::Album { id: album }), [a, c]);
    assert_eq!(lib.get_media(a).unwrap().albums, [album]);
    lib.remove_from_album(album, &[a]).unwrap();
    assert_eq!(ids(View::Album { id: album }), [c]);
    lib.rename_album(album, "Winter").unwrap();
    lib.delete_album(album).unwrap();
    assert!(lib.albums().unwrap().is_empty());
    assert!(ids(View::Timeline).contains(&c), "deleting an album keeps its photos");

    // A file removed outside the app disappears; favorites survive its return.
    let moved = tmp.path().join("moved.png");
    let original = photos.join("trip/IMG_20210102_080000.png");
    std::fs::rename(&original, &moved).unwrap();
    assert_eq!(run_scan(&lib).missing, 1);
    assert!(!ids(View::Timeline).contains(&a));
    std::fs::rename(&moved, &original).unwrap();
    run_scan(&lib);
    assert_eq!(ids(View::Favorites), [a, b]);

    // An unplugged drive must not wipe the catalog.
    let parked = tmp.path().join("Parked");
    std::fs::rename(&photos, &parked).unwrap();
    let offline = run_scan(&lib);
    assert_eq!(offline.unavailable_folders.len(), 1);
    assert_eq!(offline.missing, 0);
    assert_eq!(lib.list_media(&View::Timeline).unwrap().len(), 4);
    assert!(!lib.folders().unwrap()[0].available);
    std::fs::rename(&parked, &photos).unwrap();

    // Nothing in the photo folder was created, changed or removed.
    assert_eq!(snapshot(&photos), before);

    // Forgetting a folder clears the catalog and thumbnails, not the photos.
    lib.remove_folder(folder.id).unwrap();
    assert!(lib.list_media(&View::Timeline).unwrap().is_empty());
    assert!(!lib.thumb_path(a).exists());
    assert_eq!(snapshot(&photos), before);
}

#[test]
fn import_copies_once_and_leaves_the_source_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let library = tmp.path().join("Photos");
    let source = tmp.path().join("Takeout/Google Photos");
    let data = tmp.path().join("appdata");

    write_photo(&library.join("already.jpg"), 9);
    write_photo(&source.join("Photos from 2016/copy of already.jpg"), 9);
    write_photo(&source.join("Photos from 2016/IMG_0001.jpg"), 10);
    std::fs::write(
        source.join("Photos from 2016/IMG_0001.jpg.supplemental-metadata.json"),
        r#"{"title":"IMG_0001.jpg","photoTakenTime":{"timestamp":"1466164800","formatted":"Jun 17, 2016"}}"#,
    )
    .unwrap();
    write_photo(&source.join("Album/IMG_0001.jpg"), 11);
    std::fs::write(source.join("Album/IMG_0001.jpg.json"), r#"{"photoTakenTime":{"timestamp":"1466164800"}}"#)
        .unwrap();
    write_photo(&source.join("Album/same again.jpg"), 11);
    write_photo(&source.join("IMG_20230809_101112.jpg"), 12);
    let source_before = snapshot(&source);
    let library_before = snapshot(&library);

    let lib = Library::open(&data).unwrap();
    lib.add_folder(&library).unwrap();
    run_scan(&lib);

    let cancel = AtomicBool::new(false);
    let result = import(&lib, &source, &library, &cancel, &|_| {}).unwrap();
    assert_eq!(result.found, 5);
    assert_eq!(result.copied, 3, "{:?}", result.failed);
    assert_eq!(result.duplicates, 2);
    assert!(result.failed.is_empty());

    // Sorted into year and month folders; a clashing name gets a number.
    assert!(library.join("2023/08/IMG_20230809_101112.jpg").is_file());
    let june: Vec<String> = std::fs::read_dir(library.join("2016/06"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    assert_eq!(june, ["IMG_0001 (2).jpg", "IMG_0001.jpg"]);

    // The source is untouched and nothing already in the library changed.
    assert_eq!(snapshot(&source), source_before);
    let library_after = snapshot(&library);
    for (path, hash) in &library_before {
        assert_eq!(library_after.get(path), Some(hash));
    }

    // After a scan the Google date sticks, even without the side file.
    run_scan(&lib);
    let all = lib.list_media(&View::Timeline).unwrap();
    assert_eq!(all.len(), 4);
    let in_2016 = all.iter().filter(|m| year_of(m.t).starts_with("2016-06-1")).count();
    assert_eq!(in_2016, 2);

    // Importing the same folder again copies nothing.
    let again = import(&lib, &source, &library, &cancel, &|_| {}).unwrap();
    assert_eq!((again.copied, again.duplicates), (0, 5));

    // Refuses to copy into the folder it is reading from.
    assert!(import(&lib, &source, &source.join("Album"), &cancel, &|_| {}).is_err());
}
