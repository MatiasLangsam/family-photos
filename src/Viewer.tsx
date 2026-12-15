// One photo or video, full size, with arrows to move to the next.
import { useCallback, useEffect, useRef, useState } from "react";
import type { Album, Media, MediaDetail, MediaExtras } from "./api";
import { api, fileUrl, thumbUrl } from "./api";
import { duration, fileSize, fullDate } from "./format";
import { Icon } from "./icons";

type Props = {
  items: Media[];
  index: number;
  trashView: boolean;
  albums: Album[];
  onIndex: (index: number) => void;
  onClose: () => void;
  onFavorite: (ids: number[], on: boolean) => void;
  onArchive: (ids: number[], on: boolean) => void;
  onTrash: (ids: number[], on: boolean) => void;
  onAddToAlbum: (ids: number[]) => void;
  onSlideshow: (index: number) => void;
  onError: (message: string) => void;
};

const DATE_SOURCES: Record<MediaDetail["date_source"], string> = {
  exif: "Date saved by the camera",
  sidecar: "Date from the Google Photos export",
  filename: "Date read from the file name",
  filetime: "No date inside the file, so this is when the file was last changed",
};

export function Viewer(props: Props) {
  const { items, index, trashView, albums, onIndex, onClose } = props;
  const item = items[index];
  const [detail, setDetail] = useState<MediaDetail | null>(null);
  const [failed, setFailed] = useState(false);
  const [extras, setExtras] = useState<MediaExtras | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [showInfo, setShowInfo] = useState(false);
  const [zoom, setZoom] = useState({ scale: 1, x: 0, y: 0 });
  const drag = useRef<{ x: number; y: number; ox: number; oy: number } | null>(null);
  const id = item?.id;

  useEffect(() => {
    setDetail(null);
    setExtras(null);
    setFailed(false);
    setLoaded(false);
    setZoom({ scale: 1, x: 0, y: 0 });
    if (id == null) return;
    let current = true;
    api
      .getMedia(id)
      .then((d) => current && setDetail(d))
      .catch(() => current && setFailed(true));
    api
      .mediaExtras(id)
      .then((x) => current && setExtras(x))
      .catch(() => {});
    return () => {
      current = false;
    };
  }, [id]);

  const go = useCallback(
    (step: number) => {
      const next = index + step;
      if (next >= 0 && next < items.length) onIndex(next);
    },
    [index, items.length, onIndex],
  );

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.target as HTMLElement).tagName === "INPUT") return;
      if (e.key === "Escape") onClose();
      else if (e.key === "ArrowLeft") go(-1);
      else if (e.key === "ArrowRight") go(1);
      else if (!item) return;
      else if (e.key === "f" && !trashView) props.onFavorite([item.id], !item.f);
      else if (e.key === "i") setShowInfo((v) => !v);
      else if (e.key === "Delete" && !trashView) props.onTrash([item.id], true);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  if (!item) return null;
  const isVideo = item.k === 1;
  const inAlbums = detail ? albums.filter((a) => detail.albums.includes(a.id)) : [];

  const onWheel = (e: React.WheelEvent) => {
    if (isVideo) return;
    setZoom((z) => {
      const scale = Math.min(8, Math.max(1, z.scale * (e.deltaY < 0 ? 1.2 : 1 / 1.2)));
      return scale === 1 ? { scale: 1, x: 0, y: 0 } : { ...z, scale };
    });
  };

  return (
    <div className="viewer">
      <div className="viewer-bar">
        <button className="icon-btn" title="Back (Esc)" onClick={onClose}>
          <Icon.Back />
        </button>
        <div className="viewer-title">
          <strong>{fullDate(item.t)}</strong>
          <span>{detail?.file_name ?? ""}</span>
        </div>
        <span className="viewer-count">
          {index + 1} of {items.length.toLocaleString()}
        </span>
        {trashView ? (
          <button className="bar-btn" onClick={() => props.onTrash([item.id], false)}>
            <Icon.Restore /> Restore
          </button>
        ) : (
          <>
            <button className={`icon-btn${item.f ? " fav-on" : ""}`} title={item.f ? "Remove from favorites (F)" : "Add to favorites (F)"} onClick={() => props.onFavorite([item.id], !item.f)}>
              <Icon.Heart filled={item.f} />
            </button>
            <button className="icon-btn" title="Add to album" onClick={() => props.onAddToAlbum([item.id])}>
              <Icon.Album />
            </button>
            <button className="icon-btn" title="Play slideshow from here" onClick={() => props.onSlideshow(index)}>
              <Icon.Slideshow />
            </button>
            {detail && (
              <button className="icon-btn" title={detail.archived ? "Move back to the timeline" : "Archive (hide from the timeline)"} onClick={() => props.onArchive([item.id], !detail.archived)}>
                {detail.archived ? <Icon.Unarchive /> : <Icon.Archive />}
              </button>
            )}
            <button className="icon-btn" title="Move to Trash (Delete)" onClick={() => props.onTrash([item.id], true)}>
              <Icon.Trash />
            </button>
          </>
        )}
        <button className={`icon-btn${showInfo ? " active" : ""}`} title="Details (I)" onClick={() => setShowInfo((v) => !v)}>
          <Icon.Info />
        </button>
      </div>

      <div className="viewer-body">
        <div
          className="viewer-stage"
          onWheel={onWheel}
          onDoubleClick={() => !isVideo && setZoom((z) => (z.scale > 1 ? { scale: 1, x: 0, y: 0 } : { scale: 2.5, x: 0, y: 0 }))}
          onPointerDown={(e) => {
            if (zoom.scale > 1) {
              drag.current = { x: e.clientX, y: e.clientY, ox: zoom.x, oy: zoom.y };
              e.currentTarget.setPointerCapture(e.pointerId);
            }
          }}
          onPointerMove={(e) => {
            const d = drag.current;
            if (d) setZoom((z) => ({ ...z, x: d.ox + e.clientX - d.x, y: d.oy + e.clientY - d.y }));
          }}
          onPointerUp={() => (drag.current = null)}
        >
          {failed ? (
            <div className="viewer-message">
              <p>This {isVideo ? "video" : "photo"} cannot be shown inside the app.</p>
              <button className="btn" onClick={() => api.openWithDefaultApp(item.id).catch((e) => props.onError(String(e)))}>
                <Icon.Open /> Open it with Windows
              </button>
            </div>
          ) : !detail ? null : isVideo ? (
            <video key={detail.id} src={fileUrl(detail)} controls autoPlay onError={() => setFailed(true)} />
          ) : (
            <>
              {!loaded && item.th === 1 && <img className="viewer-preview" src={thumbUrl(item.id)} alt="" />}
              <img
                key={detail.id}
                className={`viewer-photo${zoom.scale > 1 ? " zoomed" : ""}`}
                src={fileUrl(detail)}
                alt={detail.file_name}
                draggable={false}
                style={{ transform: `translate(${zoom.x}px, ${zoom.y}px) scale(${zoom.scale})`, opacity: loaded ? 1 : 0 }}
                onLoad={() => setLoaded(true)}
                onError={() => setFailed(true)}
              />
            </>
          )}
          {index > 0 && (
            <button className="nav-arrow left" title="Previous" onClick={() => go(-1)} onDoubleClick={(e) => e.stopPropagation()}>
              <Icon.Prev size={28} />
            </button>
          )}
          {index < items.length - 1 && (
            <button className="nav-arrow right" title="Next" onClick={() => go(1)} onDoubleClick={(e) => e.stopPropagation()}>
              <Icon.Next size={28} />
            </button>
          )}
        </div>

        {showInfo && (
          <aside className="info">
            <h3>Details</h3>
            {detail ? (
              <dl>
                <dt>Date</dt>
                <dd>
                  {fullDate(detail.taken_at)}
                  <small>{DATE_SOURCES[detail.date_source]}</small>
                </dd>
                <dt>File</dt>
                <dd>
                  {detail.file_name}
                  <small>
                    {fileSize(detail.size)}
                    {detail.width && detail.height ? ` · ${detail.width} × ${detail.height}` : ""}
                    {detail.duration_ms ? ` · ${duration(detail.duration_ms)}` : ""}
                  </small>
                </dd>
                {detail.camera && (
                  <>
                    <dt>Camera</dt>
                    <dd>{detail.camera}</dd>
                  </>
                )}
                {detail.lat != null && detail.lon != null && (
                  <>
                    <dt>Place</dt>
                    <dd>
                      {detail.lat.toFixed(5)}, {detail.lon.toFixed(5)}
                      <small>The map comes in a later phase.</small>
                    </dd>
                  </>
                )}
                {extras && extras.faces.length > 0 && (
                  <>
                    <dt>People</dt>
                    <dd>
                      {[...new Set(extras.faces.map((f) => f.name).filter(Boolean))].join(", ") || "Nobody named yet"}
                      {extras.faces.some((f) => !f.name) && extras.faces.some((f) => f.name) && <small>and {extras.faces.filter((f) => !f.name).length} without a name</small>}
                    </dd>
                  </>
                )}
                {extras?.text && (
                  <>
                    <dt>Words in this photo</dt>
                    <dd className="found-text">{extras.text}</dd>
                  </>
                )}
                {inAlbums.length > 0 && (
                  <>
                    <dt>Albums</dt>
                    <dd>{inAlbums.map((a) => a.name).join(", ")}</dd>
                  </>
                )}
                <dt>Where it is saved</dt>
                <dd className="path">{detail.path}</dd>
              </dl>
            ) : (
              <p className="muted">Loading…</p>
            )}
            <button className="btn" onClick={() => api.showInFolder(item.id).catch((e) => props.onError(String(e)))}>
              <Icon.Folder /> Show in File Explorer
            </button>
          </aside>
        )}
      </div>
    </div>
  );
}
