// Full-screen slideshow. Photos stay up for a few seconds, videos play through.
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { Media, MediaDetail } from "./api";
import { api, fileUrl, setFullscreen } from "./api";
import { shortDate } from "./format";
import { Icon } from "./icons";

type Props = { items: Media[]; startIndex: number; onClose: () => void };

const SPEEDS = [3, 5, 8, 15];

export function Slideshow({ items, startIndex, onClose }: Props) {
  const [shuffle, setShuffle] = useState(false);
  const order = useMemo(() => {
    const indexes = items.map((_, i) => i);
    if (!shuffle) return indexes;
    for (let i = indexes.length - 1; i > 0; i--) {
      const j = Math.floor(Math.random() * (i + 1));
      [indexes[i], indexes[j]] = [indexes[j], indexes[i]];
    }
    return indexes;
  }, [items, shuffle]);
  const [pos, setPos] = useState(() => Math.max(0, Math.min(startIndex, items.length - 1)));
  const [playing, setPlaying] = useState(true);
  const [seconds, setSeconds] = useState(5);
  const [detail, setDetail] = useState<MediaDetail | null>(null);
  const [controls, setControls] = useState(true);
  const hideTimer = useRef(0);
  const item = items[order[pos]];

  useEffect(() => {
    api.getSetting("slideshow_seconds").then((v) => v && SPEEDS.includes(Number(v)) && setSeconds(Number(v)));
    setFullscreen(true);
    return () => {
      setFullscreen(false);
    };
  }, []);

  const step = useCallback(
    (by: number) => setPos((p) => (items.length ? (p + by + items.length) % items.length : 0)),
    [items.length],
  );

  useEffect(() => {
    if (!item) return;
    let current = true;
    setDetail(null);
    api
      .getMedia(item.id)
      .then((d) => current && setDetail(d))
      .catch(() => current && step(1));
    return () => {
      current = false;
    };
  }, [item?.id, step]);

  // Photos move on by timer. Videos move on when they end.
  useEffect(() => {
    if (!playing || !detail || detail.kind === "video") return;
    const timer = setTimeout(() => step(1), seconds * 1000);
    return () => clearTimeout(timer);
  }, [playing, detail, seconds, step]);

  // Load the next photo ahead of time so the change is instant.
  useEffect(() => {
    const next = items[order[(pos + 1) % Math.max(1, items.length)]];
    if (!next || next.k === 1) return;
    let current = true;
    api
      .getMedia(next.id)
      .then((d) => {
        if (current) new Image().src = fileUrl(d);
      })
      .catch(() => {});
    return () => {
      current = false;
    };
  }, [pos, order, items]);

  const wake = useCallback(() => {
    setControls(true);
    clearTimeout(hideTimer.current);
    hideTimer.current = window.setTimeout(() => setControls(false), 2500);
  }, []);
  useEffect(() => {
    wake();
    return () => clearTimeout(hideTimer.current);
  }, [wake]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
      else if (e.key === " ") {
        e.preventDefault();
        setPlaying((p) => !p);
      } else if (e.key === "ArrowRight") step(1);
      else if (e.key === "ArrowLeft") step(-1);
      wake();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose, step, wake]);

  if (!item) return null;
  return (
    <div className={`slideshow${controls ? "" : " idle"}`} onMouseMove={wake}>
      {detail &&
        (detail.kind === "video" ? (
          <video key={detail.id} className="slide" src={fileUrl(detail)} autoPlay onEnded={() => step(1)} onError={() => step(1)} />
        ) : (
          <img key={detail.id} className="slide" src={fileUrl(detail)} alt="" onError={() => step(1)} />
        ))}
      <div className="slide-bar">
        <button className="icon-btn" title="Close (Esc)" onClick={onClose}>
          <Icon.Close />
        </button>
        <span className="slide-date">{shortDate(item.t)}</span>
        <span className="spacer" />
        <button className="icon-btn" title="Previous" onClick={() => step(-1)}>
          <Icon.Prev />
        </button>
        <button className="icon-btn" title={playing ? "Pause (Space)" : "Play (Space)"} onClick={() => setPlaying((p) => !p)}>
          {playing ? <Icon.Pause /> : <Icon.Play />}
        </button>
        <button className="icon-btn" title="Next" onClick={() => step(1)}>
          <Icon.Next />
        </button>
        <button className={`icon-btn${shuffle ? " active" : ""}`} title="Shuffle" onClick={() => setShuffle((s) => !s)}>
          <Icon.Shuffle />
        </button>
        <label className="slide-speed">
          Each photo
          <select
            value={seconds}
            onChange={(e) => {
              setSeconds(Number(e.target.value));
              api.setSetting("slideshow_seconds", e.target.value);
            }}
          >
            {SPEEDS.map((s) => (
              <option key={s} value={s}>
                {s} seconds
              </option>
            ))}
          </select>
        </label>
      </div>
    </div>
  );
}
