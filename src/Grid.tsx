// The scrolling wall of thumbnails. Only the rows on screen are drawn, so a
// library of 100,000 photos scrolls as smoothly as one of 100.
import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { Media } from "./api";
import { thumbUrl, TRASH_DAYS } from "./api";
import { dayKey, dayLabel, duration, monthLabel, yearOf } from "./format";
import { Icon } from "./icons";

const GAP = 4;
const HEADER = 52;
const OVERSCAN = 600;

type Row =
  | { kind: "header"; top: number; height: number; label: string; start: number; end: number; t: number }
  | { kind: "tiles"; top: number; height: number; start: number; count: number; t: number };

type Layout = { rows: Row[]; total: number; tile: number; cols: number };

function buildLayout(items: Media[], width: number, grouped: boolean, target: number): Layout {
  const cols = Math.max(2, Math.floor((width + GAP) / (target + GAP)));
  const tile = Math.floor((width - GAP * (cols - 1)) / cols);
  const rows: Row[] = [];
  let top = 0;
  let i = 0;
  while (i < items.length) {
    let end = items.length;
    if (grouped) {
      const key = dayKey(items[i].t);
      end = i + 1;
      while (end < items.length && dayKey(items[end].t) === key) end++;
      rows.push({ kind: "header", top, height: HEADER, label: dayLabel(items[i].t), start: i, end, t: items[i].t });
      top += HEADER;
    }
    for (let start = i; start < end; start += cols) {
      rows.push({ kind: "tiles", top, height: tile + GAP, start, count: Math.min(cols, end - start), t: items[start].t });
      top += tile + GAP;
    }
    i = end;
  }
  return { rows, total: top, tile, cols };
}

function firstVisible(rows: Row[], y: number): number {
  let lo = 0;
  let hi = rows.length - 1;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (rows[mid].top + rows[mid].height < y) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

type TileProps = {
  item: Media;
  index: number;
  size: number;
  selected: boolean;
  selecting: boolean;
  trashView: boolean;
  onOpen: (index: number) => void;
  onSelect: (index: number, shift: boolean) => void;
};

const Tile = memo(function Tile({ item, index, size, selected, selecting, trashView, onOpen, onSelect }: TileProps) {
  const [broken, setBroken] = useState(false);
  const showImage = item.th === 1 && !broken;
  const daysLeft = item.tr != null ? Math.max(1, Math.ceil(TRASH_DAYS - item.tr / 86400)) : null;
  return (
    <div
      className={`tile${selected ? " selected" : ""}${selecting ? " selecting" : ""}`}
      style={{ width: size, height: size }}
      onClick={(e) => (selecting || e.ctrlKey || e.shiftKey ? onSelect(index, e.shiftKey) : onOpen(index))}
    >
      {showImage ? (
        <img src={thumbUrl(item.id)} loading="lazy" decoding="async" draggable={false} alt="" onError={() => setBroken(true)} />
      ) : (
        <div className={`tile-empty${item.th === 0 && item.k === 0 ? " pending" : ""}`}>
          {item.k === 1 ? <Icon.Film size={30} /> : item.th === 0 ? null : <Icon.NoPreview size={30} />}
        </div>
      )}
      {item.k === 1 && (
        <span className="badge video">
          <Icon.Play size={12} />
          {duration(item.d)}
        </span>
      )}
      {item.f && !trashView && (
        <span className="badge fav">
          <Icon.Heart size={14} filled />
        </span>
      )}
      {daysLeft != null && <span className="badge days">{daysLeft === 1 ? "1 day left" : `${daysLeft} days left`}</span>}
      <button
        className="tile-check"
        title={selected ? "Unselect" : "Select"}
        onClick={(e) => {
          e.stopPropagation();
          onSelect(index, e.shiftKey);
        }}
      >
        <Icon.Check size={14} />
      </button>
    </div>
  );
});

type Props = {
  items: Media[];
  grouped: boolean;
  trashView?: boolean;
  selection: Set<number>;
  /** Bumped whenever thumbnails may have changed on disk. */
  onOpen: (index: number) => void;
  onSelectionChange: (next: Set<number>) => void;
};

export function Grid({ items, grouped, trashView = false, selection, onOpen, onSelectionChange }: Props) {
  const scroller = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  const [scrollTop, setScrollTop] = useState(0);
  const lastClicked = useRef<number | null>(null);
  const [scrubLabel, setScrubLabel] = useState<{ y: number; text: string } | null>(null);

  useLayoutEffect(() => {
    const el = scroller.current!;
    const measure = () => setSize({ width: el.clientWidth - 56, height: el.clientHeight });
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const layout = useMemo(
    () => buildLayout(items, Math.max(size.width, 200), grouped, size.width < 700 ? 130 : 176),
    [items, size.width, grouped],
  );

  const frame = useRef(0);
  const onScroll = useCallback(() => {
    cancelAnimationFrame(frame.current);
    frame.current = requestAnimationFrame(() => setScrollTop(scroller.current?.scrollTop ?? 0));
  }, []);
  useEffect(() => () => cancelAnimationFrame(frame.current), []);

  const selectionRef = useRef(selection);
  selectionRef.current = selection;
  const itemsRef = useRef(items);
  itemsRef.current = items;

  const onSelect = useCallback(
    (index: number, shift: boolean) => {
      const list = itemsRef.current;
      const next = new Set(selectionRef.current);
      if (shift && lastClicked.current != null && lastClicked.current < list.length) {
        const [a, b] = [Math.min(lastClicked.current, index), Math.max(lastClicked.current, index)];
        for (let i = a; i <= b; i++) next.add(list[i].id);
      } else if (next.has(list[index].id)) next.delete(list[index].id);
      else next.add(list[index].id);
      lastClicked.current = index;
      onSelectionChange(next);
    },
    [onSelectionChange],
  );

  const toggleDay = (start: number, end: number) => {
    const next = new Set(selection);
    const all = items.slice(start, end).every((m) => next.has(m.id));
    for (let i = start; i < end; i++) all ? next.delete(items[i].id) : next.add(items[i].id);
    onSelectionChange(next);
  };

  const selecting = selection.size > 0;
  const { rows, total, tile } = layout;
  const visible: Row[] = [];
  if (rows.length) {
    for (let i = firstVisible(rows, scrollTop - OVERSCAN); i < rows.length; i++) {
      if (rows[i].top > scrollTop + size.height + OVERSCAN) break;
      visible.push(rows[i]);
    }
  }

  // The year strip on the right, for jumping through a big library quickly.
  const years = useMemo(() => {
    if (!grouped || total < size.height * 3) return [];
    const marks: { year: number; frac: number }[] = [];
    let last = -1;
    let lastPx = -100;
    for (const row of rows) {
      if (row.kind !== "header") continue;
      const year = yearOf(row.t);
      if (year === last) continue;
      last = year;
      const frac = row.top / total;
      if (frac * size.height - lastPx < 22) continue;
      lastPx = frac * size.height;
      marks.push({ year, frac });
    }
    return marks;
  }, [rows, total, size.height, grouped]);

  const scrubTo = (e: React.PointerEvent<HTMLDivElement>, jump: boolean) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const frac = Math.min(1, Math.max(0, (e.clientY - rect.top) / rect.height));
    const y = frac * total;
    const row = rows[firstVisible(rows, y)];
    if (row) setScrubLabel({ y: e.clientY - rect.top, text: monthLabel(row.t) });
    if (jump && scroller.current) scroller.current.scrollTop = y - 8;
  };

  return (
    <div className="grid-wrap">
      <div className="grid-scroll" ref={scroller} onScroll={onScroll}>
        <div className="grid-inner" style={{ height: total + 40 }}>
          {visible.map((row) =>
            row.kind === "header" ? (
              <div key={`h${row.start}`} className="day-header" style={{ transform: `translateY(${row.top}px)`, height: row.height }}>
                <button
                  className={`day-check${items.slice(row.start, row.end).every((m) => selection.has(m.id)) ? " on" : ""}`}
                  title="Select this day"
                  onClick={() => toggleDay(row.start, row.end)}
                >
                  <Icon.Check size={13} />
                </button>
                <span>{row.label}</span>
              </div>
            ) : (
              <div key={`r${row.start}`} className="tile-row" style={{ transform: `translateY(${row.top}px)`, gap: GAP }}>
                {items.slice(row.start, row.start + row.count).map((item, offset) => (
                  <Tile
                    key={item.id}
                    item={item}
                    index={row.start + offset}
                    size={tile}
                    selected={selection.has(item.id)}
                    selecting={selecting}
                    trashView={trashView}
                    onOpen={onOpen}
                    onSelect={onSelect}
                  />
                ))}
              </div>
            ),
          )}
        </div>
      </div>
      {years.length > 1 && (
        <div
          className="scrubber"
          onPointerDown={(e) => {
            e.currentTarget.setPointerCapture(e.pointerId);
            scrubTo(e, true);
          }}
          onPointerMove={(e) => scrubTo(e, e.buttons === 1)}
          onPointerLeave={() => setScrubLabel(null)}
          onPointerUp={() => setScrubLabel(null)}
        >
          {years.map((mark) => (
            <span key={mark.year} className="scrub-year" style={{ top: `${mark.frac * 100}%` }}>
              {mark.year}
            </span>
          ))}
          <span className="scrub-thumb" style={{ top: `${(scrollTop / Math.max(1, total)) * 100}%` }} />
          {scrubLabel && (
            <span className="scrub-label" style={{ top: scrubLabel.y }}>
              {scrubLabel.text}
            </span>
          )}
        </div>
      )}
    </div>
  );
}
