# Family Photos

A private, offline photo and video viewer for Windows, in the style of Google Photos.

- Everything stays on the laptop. Nothing is uploaded and there is no account.
- Original photos and videos are only ever read. The app never changes, moves or deletes them.
- The app keeps its own data (catalog and preview pictures) in a separate folder.

## Install

Open the [Releases page](../../releases), download the file ending in `-setup.exe`, and run it.
Windows may show a blue "Windows protected your PC" box because the app is not signed. Choose "More info", then "Run anyway".

## What works today (Phase 1: Browse)

- Timeline of every photo and video by date, with a year strip for fast jumping
- Full-size viewer with zoom, details, and video playback
- Favorites, albums, archive, and a trash with 30-day undo (trash only hides, it never deletes a file)
- Slideshow
- Import from a folder, USB drive, camera card, or an unzipped Google Photos export, skipping photos already in the library

## Smart search (Phase 2)

Open **People** and choose **Turn on**. The app downloads its models once (about 900 MB) and then looks through the library in the background. After that:

- **People** groups photos by face. Name a person, merge two groups, or take a wrong photo out.
- **Pets** gathers photos with dogs and cats.
- The **search box** finds photos by what is in them ("beach", "birthday cake"), by a person's name, and by words written in the photo (signs, documents).

All of this runs on the laptop. Photos are never sent anywhere. The face models (InsightFace) are free for personal, non-commercial use only.

Later phases add map and memories, editing and a locked folder, then collages and sharing.

## How it is built

| Part | Where | Built with |
| --- | --- | --- |
| The window | `src/` | React and TypeScript |
| The engine: catalog, scan, thumbnails, import | `src-tauri/core/` | Rust, SQLite |
| The glue between them | `src-tauri/src/` | Tauri 2 |

## Working on it

```
npm install
npm run tauri dev                              # run the app
cd src-tauri && cargo test -p photos-core      # test the engine
npm run dev                                    # open the screens in a browser with sample data
```

Every push to `main` runs the tests and builds the Windows installer with GitHub Actions.
