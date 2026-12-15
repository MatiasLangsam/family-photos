// Sample data so the screens can be opened in a plain browser while
// developing. The real app never loads this file.
import type { Album, Media, MediaDetail, Overview, View } from "./api";

type Row = Media & { archived: boolean; trashedAt: number | null; albums: Set<number> };
type Handler = (payload: unknown) => void;

function swatch(id: number, big: boolean): string {
  const hue = (id * 47) % 360;
  const w = big ? (id % 3 === 0 ? 900 : 1600) : 320;
  const h = big ? (id % 3 === 0 ? 1400 : 1000) : 320;
  const svg =
    `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}">` +
    `<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1">` +
    `<stop offset="0" stop-color="hsl(${hue} 70% 62%)"/><stop offset="1" stop-color="hsl(${(hue + 60) % 360} 65% 38%)"/>` +
    `</linearGradient></defs><rect width="100%" height="100%" fill="url(#g)"/>` +
    `<circle cx="${w * 0.7}" cy="${h * 0.3}" r="${w * 0.09}" fill="rgba(255,255,255,.75)"/>` +
    `<text x="50%" y="56%" font-family="sans-serif" font-size="${w / 7}" fill="rgba(255,255,255,.9)" text-anchor="middle">${id}</text></svg>`;
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}

export function createMock() {
  const now = Math.floor(Date.now() / 1000);
  const rows: Row[] = [];
  const total = Number(new URLSearchParams(location.search).get("n") ?? 2400);
  let t = now - 3600;
  for (let id = total; id >= 1; id--) {
    const gap = id % 9 === 0 ? 86400 * (1 + (id % 23)) : 60 * (5 + (id % 240));
    t -= gap;
    const video = id % 13 === 0;
    rows.push({
      id,
      t,
      k: video ? 1 : 0,
      th: id % 57 === 0 ? 2 : id % 41 === 0 ? 0 : 1,
      f: id % 17 === 0,
      d: video ? 4000 + ((id * 977) % 200000) : null,
      tr: null,
      archived: id % 29 === 0,
      trashedAt: id % 97 === 0 ? now - 86400 * (id % 28) : null,
      albums: new Set(id % 5 === 0 ? [1] : id % 7 === 0 ? [2] : []),
    });
  }
  const albums: { id: number; name: string }[] = [
    { id: 1, name: "Summer at the lake" },
    { id: 2, name: "Grandma's 80th birthday" },
  ];
  const settings = new Map<string, string>();
  const folders = total > 0 ? [{ id: 1, path: "D:\\Family Photos", available: true, count: total }] : [];
  const handlers = new Map<string, Set<Handler>>();
  const emit = (event: string, payload: unknown) => handlers.get(event)?.forEach((h) => h(payload));
  const byId = (id: number) => rows.find((r) => r.id === id)!;
  const live = (r: Row) => r.trashedAt === null;

  function list(view: View): Media[] {
    let out: Row[];
    if (view.view === "timeline") out = rows.filter((r) => live(r) && !r.archived);
    else if (view.view === "favorites") out = rows.filter((r) => live(r) && r.f);
    else if (view.view === "archive") out = rows.filter((r) => live(r) && r.archived);
    else if (view.view === "trash") out = rows.filter((r) => !live(r)).sort((a, b) => b.trashedAt! - a.trashedAt!);
    else if (view.view === "person") out = rows.filter((r) => live(r) && r.k === 0 && r.id % (view.id + 3) === 0);
    else if (view.view === "tag") out = rows.filter((r) => live(r) && r.id % (view.tag === "dog" ? 31 : 53) === 0);
    else out = rows.filter((r) => live(r) && r.albums.has(view.id));
    return out.map((r) => ({ id: r.id, t: r.t, k: r.k, th: r.th, f: r.f, d: r.d, tr: r.trashedAt ? now - r.trashedAt : null }));
  }

  const persons = [
    { id: 1, name: "Sarah" as string | null, hidden: false },
    { id: 2, name: "David", hidden: false },
    { id: 3, name: null, hidden: false },
    { id: 4, name: null, hidden: false },
    { id: 5, name: null, hidden: false },
  ];
  let smartOn = new URLSearchParams(location.search).get("smart") !== "off";

  function fakeJob(job: "scan" | "import" | "smart") {
    let done = 0;
    const timer = setInterval(() => {
      done += 40;
      emit("job-progress", { job, phase: job === "scan" ? "thumbnails" : job === "smart" ? (done < 200 ? "downloading" : "analyzing") : "copying", done, total: 400 });
      if (done >= 400) {
        clearInterval(timer);
        emit("job-finished", {
          job,
          error: null,
          scan: { found: total, added: 0, updated: 0, missing: 0, thumbnails: 0, thumbnail_failures: 0, unavailable_folders: [], cancelled: false },
          import: job === "import" ? { found: 412, copied: 380, duplicates: 32, failed: [], cancelled: false } : null,
          analyze: job === "smart" ? { analyzed: 400, faces: 520, failed: 0, cancelled: false } : null,
        });
      }
    }, 250);
  }

  async function call(cmd: string, a: Record<string, unknown>): Promise<unknown> {
    const ids = (a.ids as number[]) ?? [];
    switch (cmd) {
      case "overview": {
        const o: Overview = {
          folders,
          counts: {
            photos: rows.filter((r) => live(r) && !r.archived && r.k === 0).length,
            videos: rows.filter((r) => live(r) && !r.archived && r.k === 1).length,
            favorites: rows.filter((r) => live(r) && r.f).length,
            archived: rows.filter((r) => live(r) && r.archived).length,
            trashed: rows.filter((r) => !live(r)).length,
            missing: 0,
          },
          thumbs_dir: "",
          busy: false,
        };
        return o;
      }
      case "list_media":
        return list(a.view as View);
      case "get_media": {
        const r = byId(a.id as number);
        const d: MediaDetail = {
          id: r.id,
          path: `D:\\Family Photos\\2019\\IMG_${String(r.id).padStart(4, "0")}.${r.k ? "mp4" : "jpg"}`,
          file_name: `IMG_${String(r.id).padStart(4, "0")}.${r.k ? "mp4" : "jpg"}`,
          kind: r.k ? "video" : "photo",
          taken_at: r.t,
          date_source: "exif",
          width: 4032,
          height: 3024,
          duration_ms: r.d,
          size: 3_400_000 + r.id * 1000,
          lat: r.id % 2 ? 40.6782 : null,
          lon: r.id % 2 ? -73.9442 : null,
          camera: "Apple iPhone 12",
          favorite: r.f,
          archived: r.archived,
          trashed: !live(r),
          thumb: r.th,
          albums: [...r.albums],
        };
        return d;
      }
      case "set_favorite":
        ids.forEach((id) => (byId(id).f = a.on as boolean));
        return ids.length;
      case "set_archived":
        ids.forEach((id) => (byId(id).archived = a.on as boolean));
        return ids.length;
      case "set_trashed":
        ids.forEach((id) => (byId(id).trashedAt = a.on ? now : null));
        return ids.length;
      case "albums":
        return albums.map((al): Album => {
          const inside = rows.filter((r) => live(r) && r.albums.has(al.id));
          return {
            id: al.id,
            name: al.name,
            count: inside.length,
            cover_id: inside[0]?.id ?? null,
            cover_thumb: inside[0] ? 1 : null,
            newest: inside[0]?.t ?? null,
            oldest: inside[inside.length - 1]?.t ?? null,
          };
        });
      case "create_album": {
        const id = Math.max(0, ...albums.map((x) => x.id)) + 1;
        albums.unshift({ id, name: (a.name as string).trim() });
        return id;
      }
      case "rename_album":
        albums.find((x) => x.id === a.id)!.name = a.name as string;
        return;
      case "delete_album":
        albums.splice(albums.findIndex((x) => x.id === a.id), 1);
        return;
      case "add_to_album":
        ids.forEach((id) => byId(id).albums.add(a.albumId as number));
        return ids.length;
      case "remove_from_album":
        ids.forEach((id) => byId(id).albums.delete(a.albumId as number));
        return ids.length;
      case "videos_needing_thumbs":
        return [];
      case "get_setting":
        return settings.get(a.key as string) ?? null;
      case "set_setting":
        settings.set(a.key as string, a.value as string);
        return;
      case "add_folder": {
        const f = { id: folders.length + 1, path: a.path as string, available: true, count: 0 };
        folders.push(f);
        return f;
      }
      case "remove_folder":
        folders.splice(folders.findIndex((f) => f.id === a.id), 1);
        return;
      case "smart_status":
        return { models_ready: smartOn, download_bytes: 906_588_605, pending: smartOn ? 0 : total, analyzed: smartOn ? total : 0, people: persons.length, enabled: smartOn, engine_present: true };
      case "start_smart":
        smartOn = true;
        fakeJob("smart");
        return;
      case "people":
        return (smartOn ? persons : [])
          .filter((p) => a.includeHidden || !p.hidden)
          .map((p) => {
            const mine = rows.filter((r) => live(r) && r.k === 0 && r.id % (p.id + 3) === 0);
            return { ...p, count: mine.length, cover_media: mine[0]?.id ?? null, cover_thumb: 1, cover_box: [0.56, 0.16, 0.22, 0.22], cover_size: [320, 320] };
          });
      case "rename_person": {
        const me = persons.find((p) => p.id === a.id)!;
        const twin = persons.find((p) => p.id !== a.id && p.name?.toLowerCase() === (a.name as string).toLowerCase());
        if (twin) {
          persons.splice(persons.indexOf(me), 1);
          return twin.id;
        }
        me.name = (a.name as string) || null;
        return me.id;
      }
      case "merge_people":
        persons.splice(persons.findIndex((p) => p.id === a.from), 1);
        return;
      case "set_person_hidden":
        persons.find((p) => p.id === a.id)!.hidden = a.hidden as boolean;
        return;
      case "remove_from_person":
        return ids.length;
      case "media_extras":
        return { faces: (a.id as number) % 2 ? [{ id: 1, person_id: 1, name: "Sarah", rect: [0.2, 0.2, 0.2, 0.2] }, { id: 2, person_id: 3, name: null, rect: [0.6, 0.2, 0.2, 0.2] }] : [], text: (a.id as number) % 3 === 0 ? "Happy Birthday\nGrandma" : null };
      case "search": {
        const q = (a.query as string).toLowerCase();
        const items = q.includes("nothing") ? [] : list({ view: "timeline" }).filter((m) => m.id % 11 === q.length % 11).slice(0, 60);
        return { items, people: q.includes("sarah") ? ["Sarah"] : [], text_matches: 2, by_content: smartOn };
      }
      case "start_scan":
        fakeJob("scan");
        return;
      case "start_import":
        fakeJob("import");
        return;
      default:
        return;
    }
  }

  return {
    call,
    thumbUrl: (id: number) => swatch(id, false),
    fileUrl: (d: MediaDetail) => swatch(d.id, true),
    pickFolder: async (title: string) => (title.includes("from") ? "E:\\DCIM" : "D:\\Family Photos"),
    on(event: string, handler: Handler) {
      if (!handlers.has(event)) handlers.set(event, new Set());
      handlers.get(event)!.add(handler);
      return () => handlers.get(event)!.delete(handler);
    },
  };
}

export type Mock = ReturnType<typeof createMock>;
