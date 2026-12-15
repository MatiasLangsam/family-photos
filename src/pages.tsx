// The screens that are not a wall of photos: albums, import, library, welcome.
import { useEffect, useState } from "react";
import type { Album, Folder, ImportSummary, JobProgress, Overview } from "./api";
import { api, pickFolder, thumbUrl } from "./api";
import { count, shortDate } from "./format";
import { Icon } from "./icons";

export function Welcome({ onAddFolder }: { onAddFolder: () => void }) {
  return (
    <div className="center-page">
      <div className="welcome">
        <div className="welcome-mark">
          <Icon.Photos size={44} />
        </div>
        <h1>Welcome to Family Photos</h1>
        <p>Choose the folder where your photos and videos are kept. The app will show them here by date.</p>
        <button className="btn primary big" onClick={onAddFolder}>
          <Icon.Folder /> Choose your photo folder
        </button>
        <ul className="promises">
          <li>Your photos stay on this laptop. Nothing is uploaded.</li>
          <li>Your original files are never changed, moved or deleted.</li>
          <li>You can add more folders later, under Library.</li>
        </ul>
      </div>
    </div>
  );
}

export function EmptyState({ icon, title, text }: { icon: React.ReactNode; title: string; text: string }) {
  return (
    <div className="center-page">
      <div className="empty">
        <div className="empty-icon">{icon}</div>
        <h2>{title}</h2>
        <p>{text}</p>
      </div>
    </div>
  );
}

export function AlbumsPage({ albums, onOpen, onNew }: { albums: Album[]; onOpen: (a: Album) => void; onNew: () => void }) {
  return (
    <div className="page-scroll">
      <div className="album-grid">
        <button className="album-card new" onClick={onNew}>
          <span className="album-cover">
            <Icon.Plus size={34} />
          </span>
          <strong>New album</strong>
        </button>
        {albums.map((album) => (
          <button key={album.id} className="album-card" onClick={() => onOpen(album)}>
            <span className="album-cover">
              {album.cover_id != null && album.cover_thumb === 1 ? <img src={thumbUrl(album.cover_id)} alt="" /> : <Icon.Album size={34} />}
            </span>
            <strong>{album.name}</strong>
            <small>
              {count(album.count, "item")}
              {album.oldest != null && album.newest != null
                ? ` · ${shortDate(album.oldest) === shortDate(album.newest) ? shortDate(album.newest) : `${shortDate(album.oldest)} to ${shortDate(album.newest)}`}`
                : ""}
            </small>
          </button>
        ))}
      </div>
    </div>
  );
}

export function jobText(job: JobProgress): string {
  const of = job.total > 0 ? ` ${job.done.toLocaleString()} of ${job.total.toLocaleString()}` : job.done > 0 ? ` ${job.done.toLocaleString()} found` : "";
  switch (job.phase) {
    case "looking":
      return `Looking for photos…${of}`;
    case "reading":
      return `Reading dates…${of}`;
    case "thumbnails":
      return `Making previews…${of}`;
    case "copying":
      return `Copying…${of}`;
    case "downloading":
      return `Downloading… ${job.done.toLocaleString()} of ${job.total.toLocaleString()} MB`;
    case "starting":
      return "Starting the recognition engine…";
    case "analyzing":
      return `Looking at photos…${of}`;
    case "grouping":
      return "Grouping faces…";
    default:
      return "Finishing…";
  }
}

export function LibraryPage(props: {
  overview: Overview;
  job: JobProgress | null;
  onAddFolder: () => void;
  onRemoveFolder: (f: Folder) => void;
  onScan: () => void;
}) {
  const { overview, job } = props;
  const c = overview.counts;
  return (
    <div className="page-scroll">
      <div className="panel-page">
        <section className="panel">
          <h2>Your photo folders</h2>
          <p className="muted">The app shows every photo and video inside these folders. It only reads them. It never changes, moves or deletes your files.</p>
          <ul className="folder-list">
            {overview.folders.map((folder) => (
              <li key={folder.id}>
                <Icon.Folder />
                <div>
                  <strong>{folder.path}</strong>
                  <small className={folder.available ? "" : "warn"}>
                    {folder.available
                      ? count(folder.count, "photo or video", "photos and videos")
                      : "Not reachable right now. If it is on an external drive, plug the drive in and scan again. Nothing has been lost."}
                  </small>
                </div>
                <button className="btn ghost" disabled={!!job} onClick={() => props.onRemoveFolder(folder)}>
                  Remove
                </button>
              </li>
            ))}
            {overview.folders.length === 0 && <li className="muted">No folders yet.</li>}
          </ul>
          <div className="row">
            <button className="btn primary" onClick={props.onAddFolder} disabled={!!job}>
              <Icon.Plus /> Add a folder
            </button>
            <button className="btn" onClick={props.onScan} disabled={!!job || overview.folders.length === 0}>
              Look for new photos now
            </button>
          </div>
        </section>
        <section className="panel">
          <h2>In your library</h2>
          <div className="stats">
            <div><strong>{c.photos.toLocaleString()}</strong>photos</div>
            <div><strong>{c.videos.toLocaleString()}</strong>videos</div>
            <div><strong>{c.favorites.toLocaleString()}</strong>favorites</div>
            <div><strong>{c.archived.toLocaleString()}</strong>archived</div>
            <div><strong>{c.trashed.toLocaleString()}</strong>in Trash</div>
          </div>
          {c.missing > 0 && (
            <p className="muted">{count(c.missing, "file")} that used to be here can no longer be found on disk, so they are hidden. They come back by themselves if the files return.</p>
          )}
        </section>
        <section className="panel">
          <h2>Where the app keeps its own data</h2>
          <p className="muted">The catalog and the small preview pictures are kept apart from your photos, here:</p>
          <p className="path">{overview.thumbs_dir.replace(/[\\/]thumbs$/, "") || "(sample data)"}</p>
          <p className="muted">The app is a viewer, not a backup. Keep a second copy of your photo folders on another drive.</p>
        </section>
      </div>
    </div>
  );
}

export function ImportPage(props: {
  overview: Overview;
  job: JobProgress | null;
  lastImport: ImportSummary | null;
  onStart: (source: string, dest: string) => void;
}) {
  const [source, setSource] = useState("");
  const [dest, setDest] = useState("");
  const firstFolder = props.overview.folders[0]?.path ?? "";
  useEffect(() => {
    api.getSetting("import_dest").then((saved) => setDest((d) => d || saved || firstFolder));
  }, [firstFolder]);
  const busy = !!props.job;
  const result = props.lastImport;
  return (
    <div className="page-scroll">
      <div className="panel-page">
        <section className="panel">
          <h2>Bring in photos</h2>
          <p className="muted">
            Copies new photos and videos into your library, sorted into folders by year and month. Photos you already have are skipped, and the place you import from is left exactly as it was.
          </p>
          <div className="pick-row">
            <div>
              <strong>1. Import from</strong>
              <span className={source ? "path" : "muted"}>{source || "A USB drive, camera card, phone folder, or an unzipped Google Photos export"}</span>
            </div>
            <button className="btn" disabled={busy} onClick={async () => setSource((await pickFolder("Choose the folder to import from")) ?? source)}>
              Choose…
            </button>
          </div>
          <div className="pick-row">
            <div>
              <strong>2. Copy into</strong>
              <span className={dest ? "path" : "muted"}>{dest || "The folder where your photos should live"}</span>
            </div>
            <button className="btn" disabled={busy} onClick={async () => setDest((await pickFolder("Choose the folder to copy into")) ?? dest)}>
              Choose…
            </button>
          </div>
          <div className="row">
            <button
              className="btn primary"
              disabled={busy || !source || !dest}
              onClick={() => {
                api.setSetting("import_dest", dest);
                props.onStart(source, dest);
              }}
            >
              <Icon.Import /> Start import
            </button>
            {props.job?.job === "import" && <span className="muted">{jobText(props.job)}</span>}
          </div>
        </section>

        {result && !busy && (
          <section className="panel">
            <h2>{result.cancelled ? "Import stopped" : "Import finished"}</h2>
            <div className="stats">
              <div><strong>{result.copied.toLocaleString()}</strong>copied in</div>
              <div><strong>{result.duplicates.toLocaleString()}</strong>already in your library</div>
              <div><strong>{result.failed.length.toLocaleString()}</strong>could not be copied</div>
            </div>
            {result.failed.length > 0 && (
              <details>
                <summary>Show the files that could not be copied</summary>
                <ul className="fail-list">
                  {result.failed.slice(0, 200).map((line) => (
                    <li key={line}>{line}</li>
                  ))}
                </ul>
              </details>
            )}
          </section>
        )}

        <section className="panel">
          <h2>Tips</h2>
          <ul className="tips">
            <li><strong>Google Photos:</strong> download your photos from takeout.google.com, unzip the download, then choose the unzipped folder above. The original dates are kept.</li>
            <li><strong>Phone:</strong> plug the phone in, copy its camera folder (usually called DCIM) to the laptop with File Explorer, then choose that copy above. Phones do not let apps read them directly.</li>
            <li><strong>Camera card or USB drive:</strong> plug it in and choose it above.</li>
          </ul>
        </section>
      </div>
    </div>
  );
}
