// The People page, the faces themselves, and the card that switches the
// smart features on.
import { useEffect } from "react";
import type { JobProgress, Person, SmartStatus } from "./api";
import { thumbUrl } from "./api";
import { count } from "./format";
import { Icon } from "./icons";
import { jobText } from "./pages";

/** A round picture of one face, cut out of the photo it was found in. */
export function FaceCircle({ person, size }: { person: Person; size: number }) {
  const box = person.cover_box;
  if (person.cover_media == null || person.cover_thumb !== 1 || !box) {
    return (
      <span className="face empty" style={{ width: size, height: size }}>
        <Icon.Person size={size * 0.5} />
      </span>
    );
  }
  // Take a square around the face, a little bigger than the face itself.
  const [w, h] = person.cover_size ?? [1, 1];
  const side = Math.min(Math.max(box[2] * w, box[3] * h) * 1.6, w, h);
  const sw = side / w;
  const sh = side / h;
  const left = Math.min(Math.max(box[0] + box[2] / 2 - sw / 2, 0), 1 - sw);
  const top = Math.min(Math.max(box[1] + box[3] / 2 - sh / 2, 0), 1 - sh);
  const pos = (start: number, part: number) => (part >= 1 ? 50 : (start / (1 - part)) * 100);
  return (
    <span
      className="face"
      style={{
        width: size,
        height: size,
        backgroundImage: `url("${thumbUrl(person.cover_media)}")`,
        backgroundSize: `${100 / sw}% ${100 / sh}%`,
        backgroundPosition: `${pos(left, sw)}% ${pos(top, sh)}%`,
      }}
    />
  );
}

export function megabytes(bytes: number): string {
  return `${Math.round(bytes / 1_000_000).toLocaleString()} MB`;
}

/** Shown until the smart features are switched on. */
export function SmartSetup({ status, job, onStart }: { status: SmartStatus; job: JobProgress | null; onStart: () => void }) {
  const running = job?.job === "smart";
  return (
    <div className="center-page">
      <div className="welcome">
        <div className="welcome-mark">
          <Icon.Sparkle size={44} />
        </div>
        <h1>Turn on faces and smart search</h1>
        <p>
          The app can group photos by who is in them, and find photos when you type what is in them, like "beach", "birthday cake" or the words on a sign.
        </p>
        {status.engine_present ? (
          <button className="btn primary big" onClick={onStart} disabled={!!job}>
            <Icon.Sparkle /> {status.models_ready ? "Turn on" : `Turn on (downloads ${megabytes(status.download_bytes)} once)`}
          </button>
        ) : (
          <p className="warn">A file this needs is missing from the installation. Install the newest version of the app again.</p>
        )}
        {running && job && <p className="muted">{jobText(job)}</p>}
        {job && !running && <p className="muted">Waiting for the current job to finish first.</p>}
        <ul className="promises">
          <li>It all runs on this laptop. No photo or face is ever sent anywhere.</li>
          <li>The one download is the recognition software itself. After that it works offline.</li>
          <li>The first pass over your photos is slow, about 2 photos a second. It runs in the background, you can stop it, and it carries on where it left off.</li>
        </ul>
      </div>
    </div>
  );
}

type Props = {
  people: Person[];
  pets: { tag: string; label: string; count: number; cover: number | null }[];
  showHidden: boolean;
  pending: number;
  onToggleHidden: () => void;
  onOpen: (p: Person) => void;
  onOpenTag: (tag: string) => void;
  onRefresh: () => void;
};

export function PeoplePage(props: Props) {
  const { people, pets } = props;
  useEffect(props.onRefresh, []); // eslint-disable-line react-hooks/exhaustive-deps
  const named = people.filter((p) => p.name);
  const unnamed = people.filter((p) => !p.name);
  const card = (p: Person) => (
    <button key={p.id} className={`person-card${p.hidden ? " hidden-person" : ""}`} onClick={() => props.onOpen(p)}>
      <FaceCircle person={p} size={124} />
      <strong className={p.name ? "" : "muted"}>{p.name ?? "Add a name"}</strong>
      <small>{count(p.count, "photo")}</small>
    </button>
  );
  return (
    <div className="page-scroll">
      {props.pending > 0 && <p className="note">{count(props.pending, "photo")} still to look at. More people will appear as the app works through them.</p>}
      {people.length === 0 && pets.length === 0 && (
        <p className="note">No people found yet. A person appears here once the app has seen their face in at least 3 photos.</p>
      )}
      {named.length > 0 && <div className="people-grid">{named.map(card)}</div>}
      {unnamed.length > 0 && (
        <>
          <h2 className="section-title">{named.length > 0 ? "Who are these?" : "Click a face to add a name"}</h2>
          <div className="people-grid">{unnamed.map(card)}</div>
        </>
      )}
      {pets.length > 0 && (
        <>
          <h2 className="section-title">Pets</h2>
          <div className="people-grid">
            {pets.map((pet) => (
              <button key={pet.tag} className="person-card" onClick={() => props.onOpenTag(pet.tag)}>
                <span className="face" style={{ width: 124, height: 124, backgroundImage: pet.cover != null ? `url("${thumbUrl(pet.cover)}")` : undefined, backgroundSize: "cover", backgroundPosition: "center" }} />
                <strong>{pet.label}</strong>
                <small>{count(pet.count, "photo")}</small>
              </button>
            ))}
          </div>
        </>
      )}
      <p className="note">
        <button className="link" onClick={props.onToggleHidden}>
          {props.showHidden ? "Stop showing hidden people" : "Show hidden people"}
        </button>
      </p>
    </div>
  );
}
