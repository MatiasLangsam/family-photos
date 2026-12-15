// Small pop-up windows: type a name, confirm something, pick an album.
import { useEffect, useRef, useState, type ReactNode } from "react";
import type { Album, Person } from "./api";
import { thumbUrl } from "./api";
import { count } from "./format";
import { Icon } from "./icons";

function Shell({ title, onCancel, children }: { title: string; onCancel: () => void; children: ReactNode }) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onCancel();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onCancel]);
  return (
    <div className="dialog-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onCancel()}>
      <div className="dialog" role="dialog" aria-label={title}>
        <h2>{title}</h2>
        {children}
      </div>
    </div>
  );
}

export function TextDialog(props: {
  title: string;
  label: string;
  initial?: string;
  confirmLabel: string;
  onSubmit: (value: string) => void;
  onCancel: () => void;
}) {
  const [value, setValue] = useState(props.initial ?? "");
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => input.current?.select(), []);
  const ok = value.trim().length > 0;
  return (
    <Shell title={props.title} onCancel={props.onCancel}>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (ok) props.onSubmit(value.trim());
        }}
      >
        <label className="field">
          {props.label}
          <input ref={input} value={value} maxLength={80} onChange={(e) => setValue(e.target.value)} autoFocus />
        </label>
        <div className="dialog-actions">
          <button type="button" className="btn ghost" onClick={props.onCancel}>
            Cancel
          </button>
          <button type="submit" className="btn primary" disabled={!ok}>
            {props.confirmLabel}
          </button>
        </div>
      </form>
    </Shell>
  );
}

export function ConfirmDialog(props: {
  title: string;
  body: ReactNode;
  confirmLabel: string;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  return (
    <Shell title={props.title} onCancel={props.onCancel}>
      <div className="dialog-body">{props.body}</div>
      <div className="dialog-actions">
        <button className="btn ghost" onClick={props.onCancel}>
          Cancel
        </button>
        <button className="btn primary" onClick={props.onConfirm} autoFocus>
          {props.confirmLabel}
        </button>
      </div>
    </Shell>
  );
}

export function AlbumPicker(props: {
  albums: Album[];
  howMany: number;
  onPick: (album: Album) => void;
  onCreate: (name: string) => void;
  onCancel: () => void;
}) {
  const [creating, setCreating] = useState(props.albums.length === 0);
  const [name, setName] = useState("");
  return (
    <Shell title={`Add ${count(props.howMany, "item")} to an album`} onCancel={props.onCancel}>
      {creating ? (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            if (name.trim()) props.onCreate(name.trim());
          }}
        >
          <label className="field">
            Name of the new album
            <input value={name} maxLength={80} onChange={(e) => setName(e.target.value)} autoFocus />
          </label>
          <div className="dialog-actions">
            <button type="button" className="btn ghost" onClick={props.albums.length ? () => setCreating(false) : props.onCancel}>
              {props.albums.length ? "Back" : "Cancel"}
            </button>
            <button type="submit" className="btn primary" disabled={!name.trim()}>
              Create and add
            </button>
          </div>
        </form>
      ) : (
        <>
          <div className="album-pick-list">
            <button className="album-pick" onClick={() => setCreating(true)}>
              <span className="album-pick-cover new">
                <Icon.Plus />
              </span>
              <span>New album</span>
            </button>
            {props.albums.map((album) => (
              <button key={album.id} className="album-pick" onClick={() => props.onPick(album)}>
                <span className="album-pick-cover">
                  {album.cover_id != null && album.cover_thumb === 1 && <img src={thumbUrl(album.cover_id)} alt="" />}
                </span>
                <span>
                  {album.name}
                  <small>{count(album.count, "item")}</small>
                </span>
              </button>
            ))}
          </div>
          <div className="dialog-actions">
            <button className="btn ghost" onClick={props.onCancel}>
              Cancel
            </button>
          </div>
        </>
      )}
    </Shell>
  );
}

export function PersonPicker(props: {
  title: string;
  people: Person[];
  face: (p: Person) => ReactNode;
  onPick: (p: Person) => void;
  onCancel: () => void;
}) {
  return (
    <Shell title={props.title} onCancel={props.onCancel}>
      <div className="album-pick-list">
        {props.people.length === 0 && <p className="muted">There is nobody else yet.</p>}
        {props.people.map((p) => (
          <button key={p.id} className="album-pick" onClick={() => props.onPick(p)}>
            {props.face(p)}
            <span>
              {p.name ?? <span className="muted">No name yet</span>}
              <small>{count(p.count, "photo")}</small>
            </span>
          </button>
        ))}
      </div>
      <div className="dialog-actions">
        <button className="btn ghost" onClick={props.onCancel}>
          Cancel
        </button>
      </div>
    </Shell>
  );
}
