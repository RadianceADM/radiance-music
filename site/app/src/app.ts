// The app's one object: the library, the player and what the screens share (route, dialogs, panels).
import { useSyncExternalStore } from "react";
import { toast } from "./ui/notify";
import { WebEngine, type Engine } from "./audio";
import { Db } from "./db";
import { fetchCover, fetchFree, FREE } from "./free/songs";
import { AUDIO } from "./tags";
import { bareName, Library } from "./library";
import { Player, type Splits } from "./player";
import { FrameSplitter, type SplitPort } from "./splitter";
import { saved, remove } from "../../store.js";
import { t } from "./strings";

export interface Route {
  page: string;
  a: string;
  b: string;
}

export const parseRoute = (hash: string): Route => {
  const [page = "", a = "", b = ""] = hash.replace(/^#\/?/, "").split("/").map((s) => {
    try {
      return decodeURIComponent(s);
    } catch {
      return s;
    }
  });
  return { page: page || "home", a, b };
};

export const href = (...parts: (string | number)[]) => "#/" + parts.map((p) => encodeURIComponent(p)).join("/");

export type Dialog =
  | { kind: "name"; title: string; action: string; start: string; done: (name: string) => void }
  | { kind: "confirm"; title: string; body: string; action: string; done: (ok: boolean) => void }
  | { kind: "info"; id: string }
  | { kind: "lyrics"; id: string }
  | { kind: "editLyrics"; id: string }
  | { kind: "mic" }
  | { kind: "recordings" }
  | { kind: "storage" }
  | { kind: "about" }
  | { kind: "shortcuts" };

export interface SongPlace {
  id: string;
  /** "row", "history", "queue" or "playlist:ID". */
  place: string;
  /** The song's place in the list it was opened from. */
  index: number;
  play: () => void;
}

export interface Ui {
  route: Route;
  dialog: Dialog | null;
  panel: boolean;
  panelTab: string;
  mixerOpen: boolean;
  search: string;
  adding: { done: number; of: number } | null;
  online: boolean;
  look: "black" | "stone";
  dropping: boolean;
  /** Full screen: Now Playing alone, the player bar on the pointer's move. */
  full: boolean;
}

export class App {
  version = 0;
  ui: Ui = { route: parseRoute(location.hash), dialog: null, panel: false, panelTab: "queue", mixerOpen: false, search: "", adding: null, online: navigator.onLine, look: "black", dropping: false, full: false };
  private listeners = new Set<() => void>();
  private stopAdding = false;

  private constructor(public library: Library, public player: Player, public db: Db) {}

  static async create(base: URL, engine: Engine = new WebEngine(new URL("engine/", base)), splitter: SplitPort = new FrameSplitter(new URL("engine/split.html", base))) {
    const db = await Db.open();
    const library = new Library(db, { seconds: probeSeconds, thumb: makeThumb }, undefined, FREE, (song) => fetchFree(song, base), (song) => fetchCover(song, base));
    library.onFull = () => toast(t.freeFull);
    const splits: Splits = {
      async list() {
        try {
          const root = await navigator.storage.getDirectory();
          const dir = await root.getDirectoryHandle("parts", { create: true });
          const ids: string[] = [];
          for await (const id of (dir as any).keys()) if (await saved(id)) ids.push(id);
          return ids;
        } catch {
          return [];
        }
      },
      async get(id) {
        const p = await saved(id);
        return p && { frames: p.meta.frames, music: p.music, vocals: p.vocals };
      },
      remove: (id) => remove(id).catch(() => {}),
    };
    let app: App;
    const player = new Player(library, db, engine, splitter, splits, {
      toast,
      confirmModels: () => app.confirm(t.modelsTitle, navigator.onLine ? t.modelsBody : `${t.modelsBody} ${t.offlineNote}`, t.modelsGo),
    });
    app = new App(library, player, db);
    library.onChange = player.onChange = () => app.changed();
    await library.load();
    await player.load();
    app.ui.look = (await db.get<"black" | "stone">("kv", "look")) ?? "black";
    addEventListener("hashchange", () => app.set({ route: parseRoute(location.hash) }));
    for (const on of ["online", "offline"]) addEventListener(on, () => app.set({ online: navigator.onLine }));
    addEventListener("pagehide", () => void player.save());
    document.addEventListener("fullscreenchange", () => app.set({ full: !!document.fullscreenElement }));
    setInterval(() => player.playing && void player.save(), 5000);
    return app;
  }

  subscribe = (f: () => void) => {
    this.listeners.add(f);
    return () => void this.listeners.delete(f);
  };

  changed() {
    this.version++;
    for (const f of this.listeners) f();
  }

  set(change: Partial<Ui>) {
    Object.assign(this.ui, change);
    this.changed();
  }

  go(...parts: (string | number)[]) {
    location.hash = href(...parts);
  }

  confirm(title: string, body: string, action: string) {
    return new Promise<boolean>((done) => {
      this.set({ dialog: { kind: "confirm", title, body, action, done: (ok) => (this.set({ dialog: null }), done(ok)) } });
    });
  }

  askName(title: string, action: string, start: string, done: (name: string) => void) {
    this.set({ dialog: { kind: "name", title, action, start, done } });
  }

  setLook(look: "black" | "stone") {
    this.set({ look });
    void this.db.put("kv", look, "look");
  }

  cancelAdding() {
    this.stopAdding = true;
  }

  /** Keeps every audio file of `files`; a .lrc beside one with the same name is its lyrics. */
  async add(files: File[]) {
    const lrc = new Map<string, File>();
    const bare = (f: File) => bareName(f.name);
    for (const f of files) if (/\.lrc$/i.test(f.name)) lrc.set(bare(f), f);
    const audio = files.filter((f) => AUDIO.test(f.name) || f.type.startsWith("audio/"));
    if (!audio.length) {
      if (!lrc.size) return void (files.length && toast(t.noAudio));
      const took = await this.library.addLyrics(lrc);
      return void toast(took ? t.lyricsAdded(took) : t.lyricsNoSong);
    }
    if (this.ui.adding) return void toast(t.adding(this.ui.adding.done + 1, this.ui.adding.of));
    this.stopAdding = false;
    void navigator.storage.persist?.().catch(() => false); // not waited for: a browser may ask first
    let added = 0, had = 0, bad = 0, full = false;
    let shown = 0;
    for (let i = 0; i < audio.length && !this.stopAdding; i++) {
      if (performance.now() - shown > 200) {
        // the screens follow a few times a second, not once a file
        shown = performance.now();
        this.ui.adding = { done: i, of: audio.length };
        this.library.changed();
      }
      try {
        const sidecar = lrc.get(bare(audio[i]));
        const r = await this.library.add(audio[i], sidecar && (await sidecar.text()));
        r.added ? added++ : had++;
      } catch (e) {
        if ((e as Error).name === "QuotaExceededError") {
          full = true;
          break;
        }
        bad++;
      }
    }
    this.ui.adding = null;
    this.library.changed();
    const said = [added ? t.added(added) : "", had ? t.alreadyHere(had) : "", bad ? t.unreadable(bad) : ""].filter(Boolean).join(" · ");
    if (said) toast(said);
    if (full) toast(t.diskFull, { duration: Infinity });
  }
}

/** The file's length in seconds, as this browser hears it (NaN: it can't play it). */
function probeSeconds(file: File) {
  return new Promise<number>((done) => {
    const url = URL.createObjectURL(file);
    const audio = new Audio();
    const end = (s: number) => {
      URL.revokeObjectURL(url);
      done(s);
    };
    audio.onloadedmetadata = () => end(audio.duration);
    audio.onerror = () => end(NaN);
    audio.preload = "metadata";
    audio.src = url;
  });
}

/** A small copy of a cover for the lists, so thousands of rows stay smooth. */
async function makeThumb(cover: Blob) {
  try {
    const image = await createImageBitmap(cover, { resizeWidth: 384, resizeQuality: "high" });
    const canvas = new OffscreenCanvas(image.width, image.height);
    canvas.getContext("2d")!.drawImage(image, 0, 0);
    image.close();
    return await canvas.convertToBlob({ type: "image/webp", quality: 0.85 });
  } catch {
    return null;
  }
}

let app: App;
export const setApp = (a: App) => (app = a);

/** The app, drawn again whenever something in it changes. */
export function useApp() {
  useSyncExternalStore(app.subscribe, () => app.version);
  return app;
}
