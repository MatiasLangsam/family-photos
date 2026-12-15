import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { Album, Folder, ImportSummary, JobFinished, JobProgress, Media, Overview, Person, SearchResults, SmartStatus, View } from "./api";
import { api, onJobFinished, onJobProgress, overview as loadOverview, pickFolder, TRASH_DAYS } from "./api";
import { AlbumPicker, ConfirmDialog, PersonPicker, TextDialog } from "./dialogs";
import { count } from "./format";
import { Grid } from "./Grid";
import { Icon } from "./icons";
import { AlbumsPage, EmptyState, ImportPage, jobText, LibraryPage, Welcome } from "./pages";
import { FaceCircle, PeoplePage, SmartSetup } from "./people";
import { Slideshow } from "./Slideshow";
import { makeVideoThumbs } from "./videoThumbs";
import { Viewer } from "./Viewer";

type Page =
  | { name: "timeline" }
  | { name: "favorites" }
  | { name: "albums" }
  | { name: "album"; id: number }
  | { name: "people" }
  | { name: "person"; id: number }
  | { name: "tag"; tag: string }
  | { name: "search"; query: string }
  | { name: "archive" }
  | { name: "trash" }
  | { name: "import" }
  | { name: "library" };

type Toast = { id: number; text: string; undo?: () => void };

function viewOf(page: Page): View | null {
  switch (page.name) {
    case "timeline":
    case "favorites":
    case "archive":
    case "trash":
      return { view: page.name };
    case "album":
      return { view: "album", id: page.id };
    case "person":
      return { view: "person", id: page.id };
    case "tag":
      return { view: "tag", tag: page.tag };
    default:
      return null;
  }
}

const things = (n: number) => count(n, "item");

export default function App() {
  const [overview, setOverview] = useState<Overview | null>(null);
  const [page, setPage] = useState<Page>({ name: "timeline" });
  const [items, setItems] = useState<Media[]>([]);
  const [loadingItems, setLoadingItems] = useState(true);
  const [albums, setAlbums] = useState<Album[]>([]);
  const [selection, setSelection] = useState<Set<number>>(new Set());
  const [viewerIndex, setViewerIndex] = useState<number | null>(null);
  const [slideshow, setSlideshow] = useState<{ items: Media[]; start: number } | null>(null);
  const [job, setJob] = useState<JobProgress | null>(null);
  const [lastImport, setLastImport] = useState<ImportSummary | null>(null);
  const [toast, setToast] = useState<Toast | null>(null);
  const [dialog, setDialog] = useState<ReactNode>(null);
  const [smart, setSmart] = useState<SmartStatus | null>(null);
  const [people, setPeople] = useState<Person[]>([]);
  const [showHidden, setShowHidden] = useState(false);
  const [pets, setPets] = useState<{ tag: string; label: string; count: number; cover: number | null }[]>([]);
  const [searchText, setSearchText] = useState("");
  const [searchInfo, setSearchInfo] = useState<SearchResults | null>(null);
  const showHiddenRef = useRef(showHidden);
  showHiddenRef.current = showHidden;

  const pageRef = useRef(page);
  pageRef.current = page;
  const loadCounter = useRef(0);
  const toastTimer = useRef(0);

  const say = useCallback((text: string, undo?: () => void) => {
    clearTimeout(toastTimer.current);
    setToast({ id: Date.now(), text, undo });
    toastTimer.current = window.setTimeout(() => setToast(null), undo ? 8000 : 4500);
  }, []);
  const fail = useCallback((e: unknown) => say(typeof e === "string" ? e : "Something went wrong. Your photos were not touched."), [say]);

  const reloadItems = useCallback(async () => {
    const current = pageRef.current;
    const view = viewOf(current);
    const ticket = ++loadCounter.current;
    if (current.name === "search") {
      try {
        const found = await api.search(current.query);
        if (ticket === loadCounter.current) {
          setItems(found.items);
          setSearchInfo(found);
          setLoadingItems(false);
        }
      } catch (e) {
        if (ticket === loadCounter.current) {
          setItems([]);
          setLoadingItems(false);
        }
        fail(e);
      }
      return;
    }
    if (!view) {
      setItems([]);
      setLoadingItems(false);
      return;
    }
    try {
      const list = await api.listMedia(view);
      if (ticket === loadCounter.current) {
        setItems(list);
        setLoadingItems(false);
      }
    } catch (e) {
      fail(e);
    }
  }, [fail]);

  const loadPeople = useCallback(async (): Promise<SmartStatus | null> => {
    try {
      const status = await api.smartStatus();
      setSmart(status);
      if (!status.enabled) return status;
      setPeople(await api.people(showHiddenRef.current));
      const [dogs, cats] = await Promise.all([api.listMedia({ view: "tag", tag: "dog" }), api.listMedia({ view: "tag", tag: "cat" })]);
      const cover = (list: Media[]) => list.find((m) => m.th === 1)?.id ?? null;
      setPets(
        [
          { tag: "dog", label: "Dogs", count: dogs.length, cover: cover(dogs) },
          { tag: "cat", label: "Cats", count: cats.length, cover: cover(cats) },
        ].filter((pet) => pet.count > 0),
      );
      return status;
    } catch (e) {
      fail(e);
      return null;
    }
  }, [fail]);

  const refresh = useCallback(async () => {
    try {
      const [o, a] = await Promise.all([loadOverview(), api.albums()]);
      setOverview(o);
      setAlbums(a);
      await reloadItems();
      return await loadPeople();
    } catch (e) {
      fail(e);
      return null;
    }
  }, [reloadItems, loadPeople, fail]);

  const startSmart = useCallback(async () => {
    try {
      setJob({ job: "smart", phase: "starting", done: 0, total: 0 });
      await api.startSmart();
    } catch (e) {
      setJob(null);
      fail(e);
    }
  }, [fail]);

  const startScan = useCallback(async () => {
    try {
      setJob({ job: "scan", phase: "looking", done: 0, total: 0 });
      await api.startScan();
    } catch (e) {
      setJob(null);
      fail(e);
    }
  }, [fail]);

  // Start-up: load everything, then quietly check the folders for new photos.
  useEffect(() => {
    let lastReload = 0;
    const stops: Promise<() => void>[] = [
      onJobProgress((p) => {
        setJob(p);
        // Let new photos trickle into view while a long scan runs.
        if (Date.now() - lastReload > 3000) {
          lastReload = Date.now();
          reloadItems();
        }
      }),
      onJobFinished((f: JobFinished) => {
        setJob(null);
        if (f.import) setLastImport(f.import);
        if (f.error) say(f.error);
        else if (f.job === "import" && f.import) say(`Import finished. ${things(f.import.copied)} copied in.`);
        else if (f.scan?.cancelled) say("Stopped. It will carry on from here next time.");
        else if (f.job === "smart" && f.analyze?.cancelled) say("Stopped. It will carry on from here next time.");
        else if (f.job === "smart" && f.analyze && f.analyze.analyzed > 0) say(`Finished looking at ${count(f.analyze.analyzed, "photo")}.`);
        else if (f.scan?.cancelled) say("Stopped. It will carry on from here next time.");
        else if (f.scan && f.scan.added > 0) say(`${things(f.scan.added)} added to your library.`);
        refresh().then(async (status) => {
          await makeVideoThumbs(reloadItems);
          // New photos arrived: let the smart features look at them too.
          const stopped = f.scan?.cancelled || f.import?.cancelled || f.error;
          if (f.job !== "smart" && !stopped && status?.enabled && status.models_ready && status.engine_present && status.pending > 0) startSmart();
        });
      }),
    ];
    (async () => {
      try {
        const o = await loadOverview();
        setOverview(o);
        setAlbums(await api.albums());
        await reloadItems();
        const status = await loadPeople();
        if (o.folders.length > 0 && !o.busy) startScan();
        else if (o.folders.length === 0 && status?.enabled && status.pending > 0) startSmart();
      } catch (e) {
        fail(e);
      }
    })();
    return () => {
      stops.forEach((s) => s.then((stop) => stop()));
    };
    // Runs once on purpose.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const go = useCallback(
    (next: Page) => {
      setPage(next);
      pageRef.current = next;
      setSelection(new Set());
      setViewerIndex(null);
      setItems([]);
      setLoadingItems(true);
      reloadItems();
      loadOverview().then(setOverview).catch(() => {});
      if (next.name === "albums") api.albums().then(setAlbums).catch(() => {});
      if (next.name !== "search") {
        setSearchInfo(null);
        setSearchText("");
      }
    },
    [reloadItems],
  );

  // If the open photo left the list (trashed, archived), show its neighbour.
  useEffect(() => {
    if (viewerIndex == null) return;
    if (items.length === 0) {
      if (!loadingItems) setViewerIndex(null);
    } else if (viewerIndex >= items.length) setViewerIndex(items.length - 1);
  }, [items.length, viewerIndex, loadingItems]);

  // ---- actions -----------------------------------------------------------

  const afterChange = useCallback(async () => {
    setSelection(new Set());
    await refresh();
  }, [refresh]);

  const setFavorite = useCallback(
    async (ids: number[], on: boolean) => {
      const set = new Set(ids);
      setItems((list) => list.map((m) => (set.has(m.id) ? { ...m, f: on } : m)));
      try {
        await api.setFavorite(ids, on);
        if (ids.length > 1) say(on ? `${things(ids.length)} added to favorites.` : `${things(ids.length)} removed from favorites.`);
        await afterChange();
      } catch (e) {
        fail(e);
      }
    },
    [afterChange, fail, say],
  );

  const setArchived = useCallback(
    async (ids: number[], on: boolean) => {
      try {
        await api.setArchived(ids, on);
        say(on ? `${things(ids.length)} archived.` : `${things(ids.length)} moved back to the timeline.`, async () => {
          await api.setArchived(ids, !on);
          refresh();
        });
        await afterChange();
      } catch (e) {
        fail(e);
      }
    },
    [afterChange, fail, say, refresh],
  );

  const setTrashed = useCallback(
    async (ids: number[], on: boolean) => {
      try {
        await api.setTrashed(ids, on);
        say(on ? `${things(ids.length)} moved to Trash.` : `${things(ids.length)} restored.`, async () => {
          await api.setTrashed(ids, !on);
          refresh();
        });
        await afterChange();
      } catch (e) {
        fail(e);
      }
    },
    [afterChange, fail, say, refresh],
  );

  const addToAlbum = useCallback(
    (ids: number[]) => {
      const finish = async (albumId: number, name: string) => {
        setDialog(null);
        try {
          const added = await api.addToAlbum(albumId, ids);
          say(added === 0 ? `Already in "${name}".` : `${things(added)} added to "${name}".`);
          await afterChange();
        } catch (e) {
          fail(e);
        }
      };
      setDialog(
        <AlbumPicker
          albums={albums}
          howMany={ids.length}
          onCancel={() => setDialog(null)}
          onPick={(album) => finish(album.id, album.name)}
          onCreate={async (name) => {
            try {
              finish(await api.createAlbum(name), name);
            } catch (e) {
              fail(e);
            }
          }}
        />,
      );
    },
    [albums, afterChange, fail, say],
  );

  const newAlbum = () =>
    setDialog(
      <TextDialog
        title="New album"
        label="Name"
        confirmLabel="Create"
        onCancel={() => setDialog(null)}
        onSubmit={async (name) => {
          setDialog(null);
          try {
            const id = await api.createAlbum(name);
            setAlbums(await api.albums());
            go({ name: "album", id });
          } catch (e) {
            fail(e);
          }
        }}
      />,
    );

  const addFolder = async () => {
    const path = await pickFolder("Choose the folder where your photos are");
    if (!path) return;
    try {
      await api.addFolder(path);
      setOverview(await loadOverview());
      await startScan();
    } catch (e) {
      fail(e);
    }
  };

  const removeFolder = (folder: Folder) =>
    setDialog(
      <ConfirmDialog
        title="Remove this folder from the app?"
        confirmLabel="Remove from the app"
        onCancel={() => setDialog(null)}
        onConfirm={async () => {
          setDialog(null);
          try {
            await api.removeFolder(folder.id);
            await refresh();
          } catch (e) {
            fail(e);
          }
        }}
        body={
          <>
            <p className="path">{folder.path}</p>
            <p>Its photos will no longer show in the app, and they will drop out of your albums and favorites. The files themselves stay on disk, untouched.</p>
          </>
        }
      />,
    );

  const startImport = async (source: string, dest: string) => {
    try {
      setLastImport(null);
      setJob({ job: "import", phase: "looking", done: 0, total: 0 });
      await api.startImport(source, dest);
    } catch (e) {
      setJob(null);
      fail(e);
    }
  };

  const person = page.name === "person" ? people.find((p) => p.id === page.id) : undefined;

  const namePerson = (who: Person) =>
    setDialog(
      <TextDialog
        title={who.name ? "Change name" : "Who is this?"}
        label="Name"
        initial={who.name ?? ""}
        confirmLabel="Save"
        onCancel={() => setDialog(null)}
        onSubmit={async (name) => {
          setDialog(null);
          try {
            const id = await api.renamePerson(who.id, name);
            if (id !== who.id) say(`Joined with the other photos of ${name}.`);
            await loadPeople();
            if (id !== who.id) go({ name: "person", id });
          } catch (e) {
            fail(e);
          }
        }}
      />,
    );

  const mergePerson = (who: Person) =>
    setDialog(
      <PersonPicker
        title={`${who.name ?? "This person"} is the same person as…`}
        people={people.filter((p) => p.id !== who.id)}
        face={(p) => <FaceCircle person={p} size={46} />}
        onCancel={() => setDialog(null)}
        onPick={async (target) => {
          setDialog(null);
          try {
            // Keep the one that already has a name.
            const [from, into] = !target.name && who.name ? [target.id, who.id] : [who.id, target.id];
            await api.mergePeople(from, into);
            say("Joined into one person.");
            await loadPeople();
            go({ name: "person", id: into });
          } catch (e) {
            fail(e);
          }
        }}
      />,
    );

  const hidePerson = async (who: Person) => {
    try {
      await api.setPersonHidden(who.id, !who.hidden);
      say(who.hidden ? "Showing this person again." : "Hidden from the People page.");
      await loadPeople();
      if (!who.hidden) go({ name: "people" });
    } catch (e) {
      fail(e);
    }
  };

  const runSearch = (text: string) => {
    const query = text.trim();
    if (query) go({ name: "search", query });
  };

  const playSlideshow = (list: Media[], start: number) => {
    if (list.length === 0) return;
    setViewerIndex(null);
    setSlideshow({ items: list, start });
  };

  // ---- what to show --------------------------------------------------------

  const album = page.name === "album" ? albums.find((a) => a.id === page.id) : undefined;
  const selectedIds = useMemo(() => items.filter((m) => selection.has(m.id)).map((m) => m.id), [items, selection]);
  const view = viewOf(page);
  const noFolders = overview != null && overview.folders.length === 0;
  const counts = overview?.counts;

  const titles: Record<Page["name"], string> = {
    timeline: "Photos",
    favorites: "Favorites",
    albums: "Albums",
    album: album?.name ?? "Album",
    people: "People",
    person: person?.name ?? "Unnamed person",
    tag: page.name === "tag" ? (page.tag === "dog" ? "Dogs" : page.tag === "cat" ? "Cats" : page.tag) : "",
    search: page.name === "search" ? `Results for "${page.query}"` : "",
    archive: "Archive",
    trash: "Trash",
    import: "Import",
    library: "Library",
  };

  const nav = (target: Page, label: string, icon: ReactNode, badge?: number) => (
    <button
      className={`nav-item${
        page.name === target.name || (target.name === "albums" && page.name === "album") || (target.name === "people" && (page.name === "person" || page.name === "tag")) ? " active" : ""
      }`}
      onClick={() => go(target)}
    >
      {icon}
      <span>{label}</span>
      {badge ? <em>{badge.toLocaleString()}</em> : null}
    </button>
  );

  let body: ReactNode;
  if (!overview) body = null;
  else if (page.name === "library") body = <LibraryPage overview={overview} job={job} onAddFolder={addFolder} onRemoveFolder={removeFolder} onScan={startScan} />;
  else if (page.name === "import") body = <ImportPage overview={overview} job={job} lastImport={lastImport} onStart={startImport} />;
  else if (noFolders) body = <Welcome onAddFolder={addFolder} />;
  else if (page.name === "people" && smart && !smart.enabled) body = <SmartSetup status={smart} job={job} onStart={startSmart} />;
  else if (page.name === "people")
    body = (
      <PeoplePage
        people={people}
        pets={pets}
        showHidden={showHidden}
        pending={smart?.pending ?? 0}
        onToggleHidden={() => {
          showHiddenRef.current = !showHidden;
          setShowHidden(!showHidden);
          loadPeople();
        }}
        onOpen={(p) => go({ name: "person", id: p.id })}
        onOpenTag={(tag) => go({ name: "tag", tag })}
        onRefresh={() => void loadPeople()}
      />
    );
  else if (page.name === "albums") body = <AlbumsPage albums={albums} onNew={newAlbum} onOpen={(a) => go({ name: "album", id: a.id })} />;
  else if (items.length === 0 && !loadingItems) {
    const empty: Record<string, [ReactNode, string, string]> = {
      timeline: [<Icon.Photos size={40} />, job ? "Looking for your photos…" : "No photos yet", job ? "They will appear here as they are found." : "Add a folder under Library, or bring photos in with Import."],
      favorites: [<Icon.Heart size={40} />, "No favorites yet", "Open a photo and press the heart to keep it here."],
      archive: [<Icon.Archive size={40} />, "Nothing archived", "Archive photos you want to keep but not see in the timeline, like screenshots and receipts."],
      trash: [<Icon.Trash size={40} />, "Trash is empty", `Photos you move to Trash wait here for ${TRASH_DAYS} days so you can change your mind.`],
      album: [<Icon.Album size={40} />, "This album is empty", "Go to Photos, select some, and choose Add to album."],
      person: [<Icon.Person size={40} />, "No photos of this person", "They may have been moved to Trash or joined with someone else."],
      tag: [<Icon.Photos size={40} />, "Nothing here yet", "Photos show up here as the app works through your library."],
      search: [
        <Icon.Search size={40} />,
        "No close matches",
        smart?.enabled
          ? "Try different words, such as a place, a thing, or a name you gave on the People page."
          : "Right now only names and file names are searched. Turn on smart search on the People page to search by what is in a photo.",
      ],
    };
    const [icon, title, text] = empty[page.name];
    body = <EmptyState icon={icon} title={title} text={text} />;
  } else
    body = (
      <Grid
        key={JSON.stringify(view)}
        items={items}
        grouped={page.name !== "trash" && page.name !== "search"}
        trashView={page.name === "trash"}
        selection={selection}
        onOpen={setViewerIndex}
        onSelectionChange={setSelection}
      />
    );

  const showingGrid = (view != null || page.name === "search") && items.length > 0;

  return (
    <div className="app">
      <aside className="sidebar">
        <div className="brand">
          <span className="brand-mark">
            <Icon.Photos size={20} />
          </span>
          Family Photos
        </div>
        {nav({ name: "timeline" }, "Photos", <Icon.Photos />)}
        {nav({ name: "favorites" }, "Favorites", <Icon.Heart />, counts?.favorites)}
        {nav({ name: "albums" }, "Albums", <Icon.Album />, albums.length)}
        {nav({ name: "people" }, "People", <Icon.People />, smart?.enabled ? people.filter((p) => !p.hidden).length : undefined)}
        <div className="nav-gap" />
        {nav({ name: "archive" }, "Archive", <Icon.Archive />, counts?.archived)}
        {nav({ name: "trash" }, "Trash", <Icon.Trash />, counts?.trashed)}
        <div className="nav-gap" />
        {nav({ name: "import" }, "Import", <Icon.Import />)}
        {nav({ name: "library" }, "Library", <Icon.Folder />)}
        <div className="spacer" />
        {job && (
          <div className="job">
            <span>{jobText(job)}</span>
            <div className="bar">
              <div className={job.total ? "" : "unknown"} style={job.total ? { width: `${(job.done / job.total) * 100}%` } : undefined} />
            </div>
            <button className="link" onClick={() => api.cancelJob()}>
              Stop
            </button>
          </div>
        )}
        {counts && !job && (
          <div className="sidebar-foot">
            {count(counts.photos, "photo")} · {count(counts.videos, "video")}
          </div>
        )}
      </aside>

      <main className="main">
        {selectedIds.length > 0 ? (
          <header className="topbar selecting">
            <button className="icon-btn" title="Clear selection" onClick={() => setSelection(new Set())}>
              <Icon.Close />
            </button>
            <h1>{count(selectedIds.length, "selected", "selected")}</h1>
            <span className="spacer" />
            {page.name === "trash" ? (
              <button className="bar-btn" onClick={() => setTrashed(selectedIds, false)}>
                <Icon.Restore /> Restore
              </button>
            ) : (
              <>
                <button className="bar-btn" onClick={() => setFavorite(selectedIds, !items.filter((m) => selection.has(m.id)).every((m) => m.f))}>
                  <Icon.Heart /> Favorite
                </button>
                <button className="bar-btn" onClick={() => addToAlbum(selectedIds)}>
                  <Icon.Album /> Add to album
                </button>
                {page.name === "person" && (
                  <button
                    className="bar-btn"
                    onClick={async () => {
                      await api.removeFromPerson(page.id, selectedIds).catch(fail);
                      say(`Removed from ${person?.name ?? "this person"}. The app will not put them back.`);
                      afterChange();
                    }}
                  >
                    <Icon.Remove /> Not this person
                  </button>
                )}
                {page.name === "album" && (
                  <button
                    className="bar-btn"
                    onClick={async () => {
                      await api.removeFromAlbum(page.id, selectedIds).catch(fail);
                      say(`${things(selectedIds.length)} removed from the album.`);
                      afterChange();
                    }}
                  >
                    <Icon.Remove /> Remove from album
                  </button>
                )}
                <button className="bar-btn" onClick={() => playSlideshow(items.filter((m) => selection.has(m.id)), 0)}>
                  <Icon.Slideshow /> Slideshow
                </button>
                <button className="bar-btn" onClick={() => setArchived(selectedIds, page.name !== "archive")}>
                  {page.name === "archive" ? <Icon.Unarchive /> : <Icon.Archive />} {page.name === "archive" ? "Unarchive" : "Archive"}
                </button>
                <button className="bar-btn" onClick={() => setTrashed(selectedIds, true)}>
                  <Icon.Trash /> Trash
                </button>
              </>
            )}
          </header>
        ) : (
          <header className="topbar">
            {page.name === "album" && (
              <button className="icon-btn" title="All albums" onClick={() => go({ name: "albums" })}>
                <Icon.Back />
              </button>
            )}
            {(page.name === "person" || page.name === "tag") && (
              <button className="icon-btn" title="All people" onClick={() => go({ name: "people" })}>
                <Icon.Back />
              </button>
            )}
            {person && <FaceCircle person={person} size={38} />}
            <h1 className={person && !person.name ? "muted" : ""}>{titles[page.name]}</h1>
            {showingGrid && <span className="muted">{things(items.length)}</span>}
            {page.name === "trash" && <span className="muted">Trash only hides photos in this app. The files stay on your laptop.</span>}
            {page.name === "search" && searchInfo && items.length > 0 && (
              <span className="muted">
                {searchInfo.people.length > 0 ? `Photos of ${searchInfo.people.join(" and ")}. ` : ""}
                {searchInfo.by_content ? "Closest matches first." : "Names and words only. Turn on smart search under People for more."}
              </span>
            )}
            <span className="spacer" />
            {!noFolders && page.name !== "library" && page.name !== "import" && (
              <form
                className="search"
                onSubmit={(e) => {
                  e.preventDefault();
                  runSearch(searchText);
                }}
              >
                <Icon.Search size={17} />
                <input value={searchText} onChange={(e) => setSearchText(e.target.value)} placeholder={smart?.enabled ? "Search: beach, birthday cake, a name…" : "Search"} spellCheck={false} />
              </form>
            )}
            {person && (
              <>
                <button className="bar-btn" onClick={() => namePerson(person)}>
                  <Icon.Edit /> {person.name ? "Rename" : "Add a name"}
                </button>
                <button className="bar-btn" title="Join with another person" onClick={() => mergePerson(person)}>
                  <Icon.Merge /> Same as…
                </button>
                <button className="bar-btn" onClick={() => hidePerson(person)}>
                  <Icon.Hide /> {person.hidden ? "Unhide" : "Hide"}
                </button>
              </>
            )}
            {page.name === "album" && album && (
              <>
                <button
                  className="bar-btn"
                  onClick={() =>
                    setDialog(
                      <TextDialog
                        title="Rename album"
                        label="Name"
                        initial={album.name}
                        confirmLabel="Save"
                        onCancel={() => setDialog(null)}
                        onSubmit={async (name) => {
                          setDialog(null);
                          await api.renameAlbum(album.id, name).catch(fail);
                          setAlbums(await api.albums());
                        }}
                      />,
                    )
                  }
                >
                  <Icon.Edit /> Rename
                </button>
                <button
                  className="bar-btn"
                  onClick={() =>
                    setDialog(
                      <ConfirmDialog
                        title={`Delete the album "${album.name}"?`}
                        confirmLabel="Delete album"
                        onCancel={() => setDialog(null)}
                        onConfirm={async () => {
                          setDialog(null);
                          await api.deleteAlbum(album.id).catch(fail);
                          setAlbums(await api.albums());
                          go({ name: "albums" });
                        }}
                        body={<p>Only the album goes away. The photos in it stay in your library.</p>}
                      />,
                    )
                  }
                >
                  <Icon.Trash /> Delete album
                </button>
              </>
            )}
            {showingGrid && page.name !== "trash" && (
              <button className="bar-btn" onClick={() => playSlideshow(items, 0)}>
                <Icon.Slideshow /> Slideshow
              </button>
            )}
          </header>
        )}
        <div className="content">{body}</div>
      </main>

      {viewerIndex != null && items[viewerIndex] && (
        <Viewer
          items={items}
          index={viewerIndex}
          trashView={page.name === "trash"}
          albums={albums}
          onIndex={setViewerIndex}
          onClose={() => setViewerIndex(null)}
          onFavorite={setFavorite}
          onArchive={setArchived}
          onTrash={setTrashed}
          onAddToAlbum={addToAlbum}
          onSlideshow={(index) => playSlideshow(items, index)}
          onError={fail}
        />
      )}
      {slideshow && <Slideshow items={slideshow.items} startIndex={slideshow.start} onClose={() => setSlideshow(null)} />}
      {dialog}
      {toast && (
        <div className="toast" key={toast.id}>
          <span>{toast.text}</span>
          {toast.undo && (
            <button
              className="link"
              onClick={() => {
                toast.undo!();
                setToast(null);
              }}
            >
              Undo
            </button>
          )}
        </div>
      )}
    </div>
  );
}
