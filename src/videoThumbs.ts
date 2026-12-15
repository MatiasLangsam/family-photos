// Makes thumbnails for videos by loading each one quietly and saving a frame.
import { api, canMakeVideoThumbs, videoSrc } from "./api";

type Shot = { jpeg: number[]; durationMs: number | null; width: number; height: number };
type Outcome = Shot | "unplayable" | "blocked";

function load(src: string, withCors: boolean): Promise<HTMLVideoElement | null> {
  return new Promise((resolve) => {
    const video = document.createElement("video");
    if (withCors) video.crossOrigin = "anonymous";
    video.muted = true;
    video.preload = "auto";
    video.playsInline = true;
    let settled = false;
    const finish = (ok: boolean) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      if (ok) resolve(video);
      else {
        release(video);
        resolve(null);
      }
    };
    const timer = setTimeout(() => finish(false), 20000);
    video.addEventListener("loadeddata", () => finish(true), { once: true });
    video.addEventListener("error", () => finish(false), { once: true });
    video.src = src;
  });
}

function release(video: HTMLVideoElement) {
  video.removeAttribute("src");
  video.load();
}

function seek(video: HTMLVideoElement, time: number): Promise<boolean> {
  return new Promise((resolve) => {
    const timer = setTimeout(() => resolve(false), 10000);
    video.addEventListener(
      "seeked",
      () => {
        clearTimeout(timer);
        resolve(true);
      },
      { once: true },
    );
    video.currentTime = time;
  });
}

async function capture(src: string): Promise<Outcome> {
  const video = await load(src, true);
  if (!video) {
    // Tell "this video cannot play here" apart from "we may not read frames".
    const plain = await load(src, false);
    if (plain) {
      release(plain);
      return "blocked";
    }
    return "unplayable";
  }
  try {
    const length = isFinite(video.duration) ? video.duration : 0;
    const target = Math.max(0.05, Math.min(1, length / 4));
    await seek(video, target);
    const w = video.videoWidth;
    const h = video.videoHeight;
    if (!w || !h) return "unplayable";
    const scale = Math.min(1, 512 / Math.max(w, h));
    const canvas = document.createElement("canvas");
    canvas.width = Math.max(1, Math.round(w * scale));
    canvas.height = Math.max(1, Math.round(h * scale));
    canvas.getContext("2d")!.drawImage(video, 0, 0, canvas.width, canvas.height);
    const blob = await new Promise<Blob | null>((resolve, reject) => {
      try {
        canvas.toBlob(resolve, "image/jpeg", 0.82);
      } catch (e) {
        reject(e);
      }
    });
    if (!blob) return "unplayable";
    const bytes = new Uint8Array(await blob.arrayBuffer());
    return { jpeg: Array.from(bytes), durationMs: length ? Math.round(length * 1000) : null, width: w, height: h };
  } catch {
    return "blocked";
  } finally {
    release(video);
  }
}

let running = false;

/** Works through videos without thumbnails. Calls `onBatch` as they appear. */
export async function makeVideoThumbs(onBatch: () => void): Promise<void> {
  if (!canMakeVideoThumbs || running) return;
  running = true;
  try {
    for (;;) {
      const todo = await api.videosNeedingThumbs(6);
      if (todo.length === 0) return;
      for (const item of todo) {
        const result = await capture(videoSrc(item.path));
        if (result === "blocked") return; // leave them for another time
        if (result === "unplayable") await api.saveVideoThumb(item.id, null, null, null, null);
        else await api.saveVideoThumb(item.id, result.jpeg, result.durationMs, result.width, result.height);
      }
      onBatch();
    }
  } catch {
    // Thumbnails are a nicety. Never interrupt the person over them.
  } finally {
    running = false;
  }
}
