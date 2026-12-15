// Everything the screen asks the engine for goes through this file.
import type { Mock } from "./mock";

export type Media = {
  id: number;
  /** Wall-clock time taken, seconds. Format with the UTC time zone. */
  t: number;
  /** 0 photo, 1 video */
  k: 0 | 1;
  /** Thumbnail: 0 not made yet, 1 ready, 2 cannot be made */
  th: 0 | 1 | 2;
  f: boolean;
  d: number | null;
  /** Seconds since it was put in Trash (Trash view only) */
  tr: number | null;
};

export type MediaDetail = {
  id: number;
  path: string;
  file_name: string;
  kind: "photo" | "video";
  taken_at: number;
  date_source: "exif" | "sidecar" | "filename" | "filetime";
  width: number | null;
  height: number | null;
  duration_ms: number | null;
  size: number;
  lat: number | null;
  lon: number | null;
  camera: string | null;
  favorite: boolean;
  archived: boolean;
  trashed: boolean;
  thumb: 0 | 1 | 2;
  albums: number[];
};

export type Folder = { id: number; path: string; available: boolean; count: number };
export type Counts = {
  photos: number;
  videos: number;
  favorites: number;
  archived: number;
  trashed: number;
  missing: number;
};
export type Overview = { folders: Folder[]; counts: Counts; thumbs_dir: string; busy: boolean };
export type Album = {
  id: number;
  name: string;
  count: number;
  cover_id: number | null;
  cover_thumb: number | null;
  newest: number | null;
  oldest: number | null;
};
export type View =
  | { view: "timeline" }
  | { view: "favorites" }
  | { view: "archive" }
  | { view: "trash" }
  | { view: "album"; id: number }
  | { view: "person"; id: number }
  | { view: "tag"; tag: string };

export type Person = {
  id: number;
  name: string | null;
  hidden: boolean;
  count: number;
  cover_media: number | null;
  cover_thumb: number | null;
  /** Face box inside the cover photo, as fractions: x, y, width, height. */
  cover_box: [number, number, number, number] | null;
  cover_size: [number, number] | null;
};
export type SmartStatus = {
  models_ready: boolean;
  download_bytes: number;
  pending: number;
  analyzed: number;
  people: number;
  enabled: boolean;
  engine_present: boolean;
};
export type SearchResults = { items: Media[]; people: string[]; text_matches: number; by_content: boolean };
export type FaceInPhoto = { id: number; person_id: number | null; name: string | null; rect: [number, number, number, number] };
export type MediaExtras = { faces: FaceInPhoto[]; text: string | null };
export type AnalyzeSummary = { analyzed: number; faces: number; failed: number; cancelled: boolean };

export type JobProgress = {
  job: "scan" | "import" | "smart";
  phase: "looking" | "reading" | "thumbnails" | "copying" | "downloading" | "starting" | "analyzing" | "grouping" | "done";
  done: number;
  total: number;
};
export type ScanSummary = {
  found: number;
  added: number;
  updated: number;
  missing: number;
  thumbnails: number;
  thumbnail_failures: number;
  unavailable_folders: string[];
  cancelled: boolean;
};
export type ImportSummary = {
  found: number;
  copied: number;
  duplicates: number;
  failed: string[];
  cancelled: boolean;
};
export type JobFinished = {
  job: "scan" | "import" | "smart";
  error: string | null;
  scan: ScanSummary | null;
  import: ImportSummary | null;
  analyze: AnalyzeSummary | null;
};

export const TRASH_DAYS = 30;

const inApp = "__TAURI_INTERNALS__" in window;
let mock: Mock | null = null;
let thumbsDir = "";

type Invoke = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;
let invokeImpl: Invoke | null = null;
let toUrl: (path: string) => string = (p) => p;

/** Call once before anything else. */
export async function initBackend(): Promise<void> {
  if (inApp) {
    const core = await import("@tauri-apps/api/core");
    invokeImpl = core.invoke as Invoke;
    toUrl = (path) => core.convertFileSrc(path);
  } else {
    // Opened in a plain browser (development only): use sample data.
    mock = (await import("./mock")).createMock();
  }
}

function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (mock) return mock.call(cmd, args ?? {}) as Promise<T>;
  return invokeImpl!<T>(cmd, args);
}

export async function overview(): Promise<Overview> {
  const o = await call<Overview>("overview");
  thumbsDir = o.thumbs_dir;
  return o;
}

export function thumbUrl(id: number): string {
  if (mock) return mock.thumbUrl(id);
  const sep = thumbsDir.includes("\\") ? "\\" : "/";
  const bucket = (((id % 256) + 256) % 256).toString(16).padStart(2, "0");
  return toUrl(`${thumbsDir}${sep}${bucket}${sep}${id}.jpg`);
}

export function fileUrl(detail: MediaDetail): string {
  if (mock) return mock.fileUrl(detail);
  return toUrl(detail.path);
}

export const api = {
  addFolder: (path: string) => call<Folder>("add_folder", { path }),
  removeFolder: (id: number) => call<void>("remove_folder", { id }),
  startScan: () => call<void>("start_scan"),
  startImport: (source: string, dest: string) => call<void>("start_import", { source, dest }),
  cancelJob: () => call<void>("cancel_job"),
  listMedia: (view: View) => call<Media[]>("list_media", { view }),
  getMedia: (id: number) => call<MediaDetail>("get_media", { id }),
  setFavorite: (ids: number[], on: boolean) => call<number>("set_favorite", { ids, on }),
  setArchived: (ids: number[], on: boolean) => call<number>("set_archived", { ids, on }),
  setTrashed: (ids: number[], on: boolean) => call<number>("set_trashed", { ids, on }),
  albums: () => call<Album[]>("albums"),
  createAlbum: (name: string) => call<number>("create_album", { name }),
  renameAlbum: (id: number, name: string) => call<void>("rename_album", { id, name }),
  deleteAlbum: (id: number) => call<void>("delete_album", { id }),
  addToAlbum: (albumId: number, ids: number[]) => call<number>("add_to_album", { albumId, ids }),
  removeFromAlbum: (albumId: number, ids: number[]) => call<number>("remove_from_album", { albumId, ids }),
  videosNeedingThumbs: (limit: number) => call<{ id: number; path: string }[]>("videos_needing_thumbs", { limit }),
  saveVideoThumb: (
    id: number,
    jpeg: number[] | null,
    durationMs: number | null,
    width: number | null,
    height: number | null,
  ) => call<void>("save_video_thumb", { id, jpeg, durationMs, width, height }),
  getSetting: (key: string) => call<string | null>("get_setting", { key }),
  setSetting: (key: string, value: string) => call<void>("set_setting", { key, value }),
  smartStatus: () => call<SmartStatus>("smart_status"),
  startSmart: () => call<void>("start_smart"),
  people: (includeHidden: boolean) => call<Person[]>("people", { includeHidden }),
  renamePerson: (id: number, name: string) => call<number>("rename_person", { id, name }),
  mergePeople: (from: number, into: number) => call<void>("merge_people", { from, into }),
  setPersonHidden: (id: number, hidden: boolean) => call<void>("set_person_hidden", { id, hidden }),
  removeFromPerson: (person: number, ids: number[]) => call<number>("remove_from_person", { person, ids }),
  mediaExtras: (id: number) => call<MediaExtras>("media_extras", { id }),
  search: (query: string) => call<SearchResults>("search", { query }),
  showInFolder: (id: number) => call<void>("show_in_folder", { id }),
  openWithDefaultApp: (id: number) => call<void>("open_with_default_app", { id }),
};

/** Asks Windows for a folder. Returns null if the person cancels. */
export async function pickFolder(title: string): Promise<string | null> {
  if (mock) return mock.pickFolder(title);
  const { open } = await import("@tauri-apps/plugin-dialog");
  const picked = await open({ directory: true, multiple: false, title });
  return typeof picked === "string" ? picked : null;
}

export async function onJobProgress(handler: (p: JobProgress) => void): Promise<() => void> {
  if (mock) return mock.on("job-progress", handler as (p: unknown) => void);
  const { listen } = await import("@tauri-apps/api/event");
  return listen<JobProgress>("job-progress", (e) => handler(e.payload));
}

export async function onJobFinished(handler: (f: JobFinished) => void): Promise<() => void> {
  if (mock) return mock.on("job-finished", handler as (p: unknown) => void);
  const { listen } = await import("@tauri-apps/api/event");
  return listen<JobFinished>("job-finished", (e) => handler(e.payload));
}

export async function setFullscreen(on: boolean): Promise<void> {
  if (mock) return;
  try {
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    await getCurrentWindow().setFullscreen(on);
  } catch {
    // Not being able to go full screen is not worth an error message.
  }
}

/** Video thumbnails can only be made inside the real app. */
export const canMakeVideoThumbs = inApp;
export function videoSrc(path: string): string {
  return toUrl(path);
}
