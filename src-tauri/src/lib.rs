//! The window side of Family Photos. It only passes requests from the screen
//! to `photos-core` and reports progress back. All the real work is in core.

use photos_core::import::ImportSummary;
use photos_core::ai::clip::ClipText;
use photos_core::scan::{Progress, ScanSummary};
use photos_core::smart::{AnalyzeSummary, FaceInPhoto, Person, SearchResults, SmartStatus};
use photos_core::{Album, Counts, Folder, Library, MediaDetail, MediaLite, View};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

struct AppState {
    lib: Arc<Library>,
    /// True while a scan or import is running. Only one runs at a time.
    busy: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    /// Where the downloaded model files live.
    models_dir: PathBuf,
    /// The ONNX Runtime library that runs the models.
    runtime_lib: PathBuf,
    /// The model that understands typed search words. Loaded on first search.
    words: Arc<Mutex<Option<ClipText>>>,
}

type CmdResult<T> = Result<T, String>;

fn text<E: std::fmt::Display>(error: E) -> String {
    error.to_string()
}

#[derive(Serialize)]
struct Overview {
    folders: Vec<Folder>,
    counts: Counts,
    thumbs_dir: String,
    busy: bool,
}

#[derive(Clone, Serialize)]
struct JobProgress {
    job: &'static str,
    phase: &'static str,
    done: usize,
    total: usize,
}

#[derive(Clone, Serialize)]
struct JobFinished {
    job: &'static str,
    error: Option<String>,
    scan: Option<ScanSummary>,
    import: Option<ImportSummary>,
    analyze: Option<AnalyzeSummary>,
}

/// Lets the window load files from this folder (photos, videos, thumbnails).
fn allow_folder(app: &AppHandle, path: &Path) {
    let _ = app.asset_protocol_scope().allow_directory(path, true);
}

/// Sends progress to the window, but not more than a few times a second.
fn progress_sender(app: AppHandle, job: &'static str) -> impl Fn(Progress) + Sync {
    let last: Mutex<(Instant, &'static str)> = Mutex::new((Instant::now() - Duration::from_secs(1), ""));
    move |p: Progress| {
        let mut guard = last.lock().unwrap_or_else(|e| e.into_inner());
        let due = guard.0.elapsed() >= Duration::from_millis(150);
        if due || guard.1 != p.phase || (p.total > 0 && p.done == p.total) {
            *guard = (Instant::now(), p.phase);
            let _ = app.emit("job-progress", JobProgress { job, phase: p.phase, done: p.done, total: p.total });
        }
    }
}

fn start_job<F>(app: AppHandle, state: &AppState, job: &'static str, work: F) -> CmdResult<()>
where
    F: FnOnce(&Library, &AtomicBool, &AppHandle) -> JobFinished + Send + 'static,
{
    if state.busy.swap(true, Ordering::SeqCst) {
        return Err("The app is still busy with the last scan or import. Try again when it finishes.".into());
    }
    state.cancel.store(false, Ordering::SeqCst);
    let lib = state.lib.clone();
    let busy = state.busy.clone();
    let cancel = state.cancel.clone();
    std::thread::Builder::new()
        .name(format!("job-{job}"))
        .spawn(move || {
            let finished = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&lib, &cancel, &app)))
                .unwrap_or(JobFinished {
                    job,
                    error: Some("Something went wrong. Your photos were not touched.".into()),
                    scan: None,
                    import: None,
                    analyze: None,
                });
            busy.store(false, Ordering::SeqCst);
            let _ = app.emit("job-finished", finished);
        })
        .map_err(text)?;
    Ok(())
}

fn scan_job(lib: &Library, cancel: &AtomicBool, app: &AppHandle) -> JobFinished {
    let result = photos_core::scan::scan(lib, cancel, &progress_sender(app.clone(), "scan"));
    match result {
        Ok(summary) => JobFinished { job: "scan", error: None, scan: Some(summary), import: None, analyze: None },
        Err(e) => JobFinished { job: "scan", error: Some(text(e)), scan: None, import: None, analyze: None },
    }
}

#[tauri::command]
fn overview(state: State<AppState>) -> CmdResult<Overview> {
    Ok(Overview {
        folders: state.lib.folders().map_err(text)?,
        counts: state.lib.counts().map_err(text)?,
        thumbs_dir: state.lib.thumbs_dir().to_string_lossy().to_string(),
        busy: state.busy.load(Ordering::SeqCst),
    })
}

#[tauri::command]
fn add_folder(app: AppHandle, state: State<AppState>, path: String) -> CmdResult<Folder> {
    let folder = state.lib.add_folder(Path::new(&path)).map_err(text)?;
    allow_folder(&app, Path::new(&folder.path));
    Ok(folder)
}

#[tauri::command]
fn remove_folder(state: State<AppState>, id: i64) -> CmdResult<()> {
    if state.busy.load(Ordering::SeqCst) {
        return Err("Wait for the scan to finish before removing a folder.".into());
    }
    state.lib.remove_folder(id).map_err(text)
}

#[tauri::command]
fn start_scan(app: AppHandle, state: State<AppState>) -> CmdResult<()> {
    start_job(app, &state, "scan", scan_job)
}

#[tauri::command]
fn start_import(app: AppHandle, state: State<AppState>, source: String, dest: String) -> CmdResult<()> {
    let (source, dest) = (PathBuf::from(source), PathBuf::from(dest));
    start_job(app, &state, "import", move |lib, cancel, app| {
        let failed = |e: String| JobFinished { job: "import", error: Some(e), scan: None, import: None, analyze: None };
        let summary = match photos_core::import::import(lib, &source, &dest, cancel, &progress_sender(app.clone(), "import")) {
            Ok(summary) => summary,
            Err(e) => return failed(text(e)),
        };
        // Make sure the copies are inside a folder the library watches.
        let folders = match lib.folders() {
            Ok(folders) => folders,
            Err(e) => return failed(text(e)),
        };
        if !folders.iter().any(|f| dest.starts_with(&f.path)) {
            match lib.add_folder(&dest) {
                Ok(folder) => allow_folder(app, Path::new(&folder.path)),
                Err(e) => return failed(text(e)),
            }
        }
        let scan = photos_core::scan::scan(lib, cancel, &progress_sender(app.clone(), "import"));
        match scan {
            Ok(scan) => JobFinished { job: "import", error: None, scan: Some(scan), import: Some(summary), analyze: None },
            Err(e) => JobFinished { job: "import", error: Some(text(e)), scan: None, import: Some(summary), analyze: None },
        }
    })
}

#[tauri::command]
fn cancel_job(state: State<AppState>) {
    state.cancel.store(true, Ordering::SeqCst);
}

#[tauri::command]
fn list_media(state: State<AppState>, view: View) -> CmdResult<Vec<MediaLite>> {
    state.lib.list_media(&view).map_err(text)
}

#[tauri::command]
fn get_media(state: State<AppState>, id: i64) -> CmdResult<MediaDetail> {
    state.lib.get_media(id).map_err(text)
}

#[tauri::command]
fn set_favorite(state: State<AppState>, ids: Vec<i64>, on: bool) -> CmdResult<usize> {
    state.lib.set_favorite(&ids, on).map_err(text)
}

#[tauri::command]
fn set_archived(state: State<AppState>, ids: Vec<i64>, on: bool) -> CmdResult<usize> {
    state.lib.set_archived(&ids, on).map_err(text)
}

#[tauri::command]
fn set_trashed(state: State<AppState>, ids: Vec<i64>, on: bool) -> CmdResult<usize> {
    state.lib.set_trashed(&ids, on).map_err(text)
}

#[tauri::command]
fn albums(state: State<AppState>) -> CmdResult<Vec<Album>> {
    state.lib.albums().map_err(text)
}

#[tauri::command]
fn create_album(state: State<AppState>, name: String) -> CmdResult<i64> {
    state.lib.create_album(&name).map_err(text)
}

#[tauri::command]
fn rename_album(state: State<AppState>, id: i64, name: String) -> CmdResult<()> {
    state.lib.rename_album(id, &name).map_err(text)
}

#[tauri::command]
fn delete_album(state: State<AppState>, id: i64) -> CmdResult<()> {
    state.lib.delete_album(id).map_err(text)
}

#[tauri::command]
fn add_to_album(state: State<AppState>, album_id: i64, ids: Vec<i64>) -> CmdResult<usize> {
    state.lib.add_to_album(album_id, &ids).map_err(text)
}

#[tauri::command]
fn remove_from_album(state: State<AppState>, album_id: i64, ids: Vec<i64>) -> CmdResult<usize> {
    state.lib.remove_from_album(album_id, &ids).map_err(text)
}

#[derive(Serialize)]
struct VideoTodo {
    id: i64,
    path: String,
}

#[tauri::command]
fn videos_needing_thumbs(state: State<AppState>, limit: i64) -> CmdResult<Vec<VideoTodo>> {
    let rows = state.lib.videos_needing_thumbs(limit).map_err(text)?;
    Ok(rows.into_iter().map(|(id, path)| VideoTodo { id, path }).collect())
}

#[tauri::command]
fn save_video_thumb(
    state: State<AppState>,
    id: i64,
    jpeg: Option<Vec<u8>>,
    duration_ms: Option<i64>,
    width: Option<i64>,
    height: Option<i64>,
) -> CmdResult<()> {
    state.lib.save_video_thumb(id, jpeg.as_deref(), duration_ms, width, height).map_err(text)
}

#[tauri::command]
fn get_setting(state: State<AppState>, key: String) -> CmdResult<Option<String>> {
    state.lib.get_setting(&key).map_err(text)
}

#[tauri::command]
fn set_setting(state: State<AppState>, key: String, value: String) -> CmdResult<()> {
    state.lib.set_setting(&key, &value).map_err(text)
}

/// Shows the original file in File Explorer.
#[tauri::command]
fn show_in_folder(state: State<AppState>, id: i64) -> CmdResult<()> {
    let media = state.lib.get_media(id).map_err(text)?;
    tauri_plugin_opener::reveal_item_in_dir(&media.path).map_err(text)
}

/// Opens the original file in the Windows app for that kind of file.
#[tauri::command]
fn open_with_default_app(state: State<AppState>, id: i64) -> CmdResult<()> {
    let media = state.lib.get_media(id).map_err(text)?;
    tauri_plugin_opener::open_path(&media.path, None::<&str>).map_err(text)
}


// ---- smart features: people, search ------------------------------------------

#[derive(Serialize)]
struct SmartOverview {
    #[serde(flatten)]
    status: SmartStatus,
    /// The person has switched the smart features on.
    enabled: bool,
    /// The AI engine file shipped with the app is present.
    engine_present: bool,
}

#[tauri::command]
fn smart_status(state: State<AppState>) -> CmdResult<SmartOverview> {
    Ok(SmartOverview {
        status: photos_core::smart::status(&state.lib, &state.models_dir).map_err(text)?,
        enabled: state.lib.get_setting("smart_on").map_err(text)?.as_deref() == Some("1"),
        engine_present: state.runtime_lib.is_file(),
    })
}

/// Downloads the models if needed, then looks at every photo not yet analysed.
#[tauri::command]
fn start_smart(app: AppHandle, state: State<AppState>) -> CmdResult<()> {
    let models_dir = state.models_dir.clone();
    let runtime_lib = state.runtime_lib.clone();
    if !runtime_lib.is_file() {
        return Err("The AI engine file is missing from this installation. Install the app again.".into());
    }
    start_job(app, &state, "smart", move |lib, cancel, app| {
        let failed = |e: String| JobFinished { job: "smart", error: Some(e), scan: None, import: None, analyze: None };
        if !photos_core::ai::models::models_ready(&models_dir) {
            let send = progress_sender(app.clone(), "smart");
            let report = |done: u64, total: u64| {
                send(Progress { phase: "downloading", done: (done >> 20) as usize, total: (total >> 20) as usize })
            };
            if let Err(e) = photos_core::ai::models::download_models(&models_dir, cancel, &report) {
                if cancel.load(Ordering::SeqCst) {
                    return JobFinished {
                        job: "smart",
                        error: None,
                        scan: None,
                        import: None,
                        analyze: Some(AnalyzeSummary { cancelled: true, ..Default::default() }),
                    };
                }
                return failed(format!("The download did not finish: {e:#}"));
            }
        }
        if let Err(e) = lib.set_setting("smart_on", "1") {
            return failed(text(e));
        }
        match photos_core::smart::analyze(lib, &runtime_lib, &models_dir, cancel, &progress_sender(app.clone(), "smart")) {
            Ok(summary) => JobFinished { job: "smart", error: None, scan: None, import: None, analyze: Some(summary) },
            Err(e) => failed(format!("{e:#}")),
        }
    })
}

#[tauri::command]
fn people(state: State<AppState>, include_hidden: bool) -> CmdResult<Vec<Person>> {
    photos_core::smart::people(&state.lib, include_hidden).map_err(text)
}

#[tauri::command]
fn rename_person(state: State<AppState>, id: i64, name: String) -> CmdResult<i64> {
    photos_core::smart::rename_person(&state.lib, id, &name).map_err(text)
}

#[tauri::command]
fn merge_people(state: State<AppState>, from: i64, into: i64) -> CmdResult<()> {
    photos_core::smart::merge_people(&state.lib, from, into).map_err(text)
}

#[tauri::command]
fn set_person_hidden(state: State<AppState>, id: i64, hidden: bool) -> CmdResult<()> {
    photos_core::smart::set_person_hidden(&state.lib, id, hidden).map_err(text)
}

#[tauri::command]
fn remove_from_person(state: State<AppState>, person: i64, ids: Vec<i64>) -> CmdResult<usize> {
    photos_core::smart::remove_from_person(&state.lib, person, &ids).map_err(text)
}

#[derive(Serialize)]
struct MediaExtras {
    faces: Vec<FaceInPhoto>,
    text: Option<String>,
}

#[tauri::command]
fn media_extras(state: State<AppState>, id: i64) -> CmdResult<MediaExtras> {
    Ok(MediaExtras {
        faces: photos_core::smart::faces_in(&state.lib, id).map_err(text)?,
        text: photos_core::smart::text_in(&state.lib, id).map_err(text)?,
    })
}

#[tauri::command(async)]
fn search(state: State<AppState>, query: String) -> CmdResult<SearchResults> {
    let ready = state.runtime_lib.is_file() && photos_core::ai::models::models_ready(&state.models_dir);
    if !ready {
        return photos_core::smart::search(&state.lib, &query, None).map_err(text);
    }
    let mut words = state.words.lock().unwrap_or_else(|e| e.into_inner());
    if words.is_none() {
        let env = photos_core::ai::runtime(&state.runtime_lib).map_err(text)?;
        *words = Some(ClipText::load(env, &state.models_dir, photos_core::ai::default_threads()).map_err(text)?);
    }
    let model = words.as_mut().expect("just loaded");
    let mut embed = |q: &str| model.embed(q);
    photos_core::smart::search(&state.lib, &query, Some(&mut embed)).map_err(text)
}

/// Where the AI engine library is: next to the app's resources when
/// installed, or wherever FP_ORT_LIB points while developing.
fn find_runtime(app: &AppHandle) -> PathBuf {
    if let Ok(path) = std::env::var("FP_ORT_LIB") {
        return PathBuf::from(path);
    }
    let name = if cfg!(windows) { "onnxruntime.dll" } else { "libonnxruntime.so" };
    let base = app.path().resource_dir().unwrap_or_default();
    // Let Windows find the helper files that sit next to the engine.
    if cfg!(windows) {
        let mut paths = vec![base.join("resources")];
        paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
        if let Ok(joined) = std::env::join_paths(paths) {
            std::env::set_var("PATH", joined);
        }
    }
    [base.join("resources").join(name), base.join(name)]
        .into_iter()
        .find(|p| p.is_file())
        .unwrap_or_else(|| base.join("resources").join(name))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            let lib = Library::open(&data_dir).map_err(|e| e.to_string())?;
            allow_folder(app.handle(), &lib.thumbs_dir());
            for folder in lib.folders().map_err(|e| e.to_string())? {
                allow_folder(app.handle(), Path::new(&folder.path));
            }
            app.manage(AppState {
                lib: Arc::new(lib),
                busy: Arc::new(AtomicBool::new(false)),
                cancel: Arc::new(AtomicBool::new(false)),
                models_dir: std::env::var("FP_MODELS").map(PathBuf::from).unwrap_or_else(|_| data_dir.join("models")),
                runtime_lib: find_runtime(app.handle()),
                words: Arc::new(Mutex::new(None)),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            overview,
            add_folder,
            remove_folder,
            start_scan,
            start_import,
            cancel_job,
            list_media,
            get_media,
            set_favorite,
            set_archived,
            set_trashed,
            albums,
            create_album,
            rename_album,
            delete_album,
            add_to_album,
            remove_from_album,
            videos_needing_thumbs,
            save_video_thumb,
            get_setting,
            set_setting,
            show_in_folder,
            open_with_default_app,
            smart_status,
            start_smart,
            people,
            rename_person,
            merge_people,
            set_person_hidden,
            remove_from_person,
            media_extras,
            search
        ])
        .run(tauri::generate_context!())
        .expect("error while running Family Photos");
}
