// The person's library in this browser: songs, likes, playlists, plays. In memory for the screens,
// written through to IndexedDB.
import { wasm, words } from "./core";
import type { Db } from "./db";
import type { FreeSong } from "./free/songs";
import { readTags, type Tags } from "./tags";

export interface Song {
  id: string;
  title: string;
  artist: string;
  album: string;
  genres: string[];
  track: number;
  seconds: number;
  format: string;
  size: number;
  file: string;
  added: number;
  /** When it was liked (ms), 0: it isn't. */
  liked: number;
  plays: number;
  skips: number;
  cover: boolean;
  lyrics: string;
  /** One of the free songs: known without being added, its file fetched when first needed. */
  free?: boolean;
}

export interface Shown extends Song {
  credit: string;
  byline: string;
  artists: string[];
}

export interface Playlist {
  id: number;
  name: string;
  songs: string[];
}

export interface Play {
  n?: number;
  song: string;
  at: number;
}

export interface Group {
  name: string;
  ids: string[];
}

export interface Probe {
  /** The file's length in seconds, or NaN when this browser can't play it. */
  seconds(file: File): Promise<number>;
  thumb(cover: Blob): Promise<Blob | null>;
}

const HISTORY = 1000;

/** A file's name without its extension, for pairing a song with its .lrc. */
export const bareName = (name: string) => name.replace(/\.[^.]+$/, "").toLowerCase();

export async function sha256(file: Blob) {
  const d = new wasm.WebDigest();
  for (let at = 0; at < file.size; at += 4 << 20) d.update(new Uint8Array(await file.slice(at, at + (4 << 20)).arrayBuffer()));
  return d.hex();
}

export class Library {
  songs = new Map<string, Shown>();
  playlists: Playlist[] = [];
  /** Newest first. */
  history: Play[] = [];
  /** Goes up with every change that screens show. */
  version = 0;
  onChange = () => {};
  private rules = new wasm.WebLibrary();
  private stale = true;
  private lists = new Map<string, unknown>();
  private fetching = new Map<string, Promise<File>>();
  /** Removals so far: a file that arrives after its song was removed isn't kept. */
  private removals = 0;
  /** A free song fetched with no room to keep it. */
  onFull = () => {};

  constructor(
    private db: Db,
    private probe: Probe,
    private now = () => Date.now(),
    private free: readonly FreeSong[] = [],
    private fetchFree: (song: FreeSong) => Promise<File> = () => Promise.reject(new Error("no free songs here")),
    private fetchCover: (song: FreeSong) => Promise<Blob | undefined> = async () => undefined,
  ) {}

  /** A free song as nobody touched it: playable, but not yet part of the library's lists. */
  private untouched(f: FreeSong): Song {
    return { id: f.sha256, title: f.title, artist: f.artist, album: f.album, genres: [f.genre], track: 0, seconds: f.seconds, format: "MP3", size: 0, file: f.file, added: 0, liked: 0, plays: 0, skips: 0, cover: true, lyrics: "", free: true };
  }

  private withFree(songs: Song[]) {
    const have = new Set(songs.map((s) => s.id));
    return [...songs, ...this.free.filter((f) => !have.has(f.sha256)).map((f) => this.untouched(f))];
  }

  /** Added by the person, or a free song they played, liked, listed, edited or kept. */
  private mine(s: Song) {
    return !s.free || s.added > 0;
  }

  async load() {
    const songs = await this.db.all<Song>("songs");
    this.index(this.withFree(songs));
    this.playlists = await this.db.all<Playlist>("playlists");
    this.history = (await this.db.all<Play>("plays")).reverse().slice(0, HISTORY);
    this.changed();
  }

  private index(songs: Song[]) {
    const described = JSON.parse(
      this.rules.set(JSON.stringify(songs.map((s) => ({ source: "archive", id: s.id, title: s.title, artist: s.artist, album: s.album, seconds: Math.round(s.seconds), format: s.format, genres: s.genres })))),
    ) as { id: string; credit: string; byline: string; artists: string[] }[];
    this.songs = new Map(songs.map((s, i) => [s.id, { ...s, credit: described[i].credit, byline: described[i].byline, artists: described[i].artists }]));
    this.stale = false;
  }

  /** Call after songs come or go: core's copy of them is made again, once. */
  private fresh() {
    if (this.stale) this.index([...this.songs.values()].map(({ credit: _c, byline: _b, artists: _a, ...s }) => s));
  }

  changed() {
    this.version++;
    this.lists.clear();
    this.onChange();
  }

  private memo<T>(key: string, make: () => T): T {
    this.fresh();
    if (!this.lists.has(key)) this.lists.set(key, make());
    return this.lists.get(key) as T;
  }

  get(id: string) {
    this.fresh();
    return this.songs.get(id);
  }

  private where(keep: (s: Shown) => boolean, by: (s: Shown) => number) {
    return [...this.songs.values()].filter((s) => this.mine(s) && keep(s)).sort((a, b) => by(b) - by(a)).map((s) => s.id);
  }

  /** Every song, A to Z. */
  all() {
    return this.memo("all", () => this.rules.az([...this.songs.values()].filter((s) => this.mine(s)).map((s) => s.id)));
  }
  /** Liked, newest first. */
  liked() {
    return this.memo("liked", () => this.where((s) => s.liked > 0, (s) => s.liked));
  }
  likedAz() {
    return this.memo("likedAz", () => this.rules.az(this.liked()));
  }
  recentlyAdded() {
    return this.memo("added", () => this.where(() => true, (s) => s.added));
  }
  /** Played lately, each once, newest first. */
  recentlyPlayed() {
    return this.memo("played", () => [...new Set(this.history.map((p) => p.song))].filter((i) => this.songs.has(i)));
  }
  mix() {
    return this.memo("mix", () => wasm.mixIds(this.liked(), this.history.map((p) => p.song), this.counts()).slice(0, 40));
  }
  groups(kind: "albums" | "artists" | "genres") {
    return this.memo(`groups:${kind}`, () => {
      const groups = JSON.parse(this.rules.groups(this.all(), kind)) as Group[];
      // the desktop looks genres up online; here a file without one is "Other"
      return groups;
    });
  }
  search(ids: string[], q: string) {
    this.fresh();
    return q.trim() ? this.rules.search(ids, q) : ids;
  }
  letters(ids: string[]) {
    this.fresh();
    return JSON.parse(this.rules.letters(ids)) as [string, number | null][];
  }
  suggest(typed: string) {
    this.fresh();
    return this.rules.suggest(this.liked(), typed);
  }
  menu(id: string, place: string, parts: number, busy: boolean) {
    this.fresh();
    const lists = JSON.stringify(this.playlists.map((p) => [p.id, p.name]));
    return JSON.parse(this.rules.menu(id, place, !!this.songs.get(id)?.liked, lists, parts, busy)) as { label: string; action: string; arg: string | number | null }[][];
  }
  counts() {
    return JSON.stringify(Object.fromEntries([...this.songs.values()].filter((s) => s.plays || s.skips).map((s) => [s.id, [s.plays, s.skips]])));
  }
  /** How many songs the library holds (an untouched free song isn't one). */
  count() {
    return this.all().length;
  }
  bytes() {
    return [...this.songs.values()].reduce((n, s) => n + s.size, 0);
  }

  /** Keeps one file. The same file again is the same song. */
  async add(file: File, lrc?: string): Promise<{ id: string; added: boolean }> {
    const id = await sha256(file);
    const have = this.songs.get(id);
    if (have && this.mine(have)) {
      if (lrc && !have.lyrics) await this.save(id, { lyrics: lrc });
      return { id, added: false };
    }
    const tags: Tags = await readTags(file);
    const seconds = tags.seconds || (await this.probe.seconds(file));
    if (!Number.isFinite(seconds) || seconds <= 0) throw new Error("unreadable");
    const thumb = tags.cover ? await this.probe.thumb(tags.cover) : null;
    const song: Song = {
      id,
      title: tags.title,
      artist: tags.artist,
      album: tags.album,
      genres: tags.genres,
      track: tags.track,
      seconds,
      format: tags.format,
      size: file.size + (tags.cover?.size ?? 0),
      file: file.name,
      added: this.now(),
      liked: 0,
      plays: 0,
      skips: 0,
      cover: !!tags.cover || this.free.some((f) => f.sha256 === id),
      lyrics: lrc || tags.lyrics,
    };
    await this.db.write(["songs", "files", "covers", "thumbs"], (of) => {
      of("songs").put(song);
      of("files").put(file, id);
      if (tags.cover) of("covers").put(tags.cover, id);
      if (thumb) of("thumbs").put(thumb, id);
    });
    this.songs.set(id, { ...song, credit: "", byline: "", artists: [] });
    this.stale = true;
    return { id, added: true };
  }

  /** The song's file; a free song's is fetched the first time and kept when there's room. */
  async file(id: string): Promise<File | undefined> {
    const before = this.removals;
    const kept = await this.db.get<File>("files", id);
    if (kept) return kept;
    const s = this.songs.get(id);
    const free = s?.free ? this.free.find((f) => f.sha256 === id) : undefined;
    if (!free) return undefined;
    let got = this.fetching.get(id);
    if (!got) {
      got = this.fetchAndKeep(free, before).finally(() => {
        this.fetching.delete(id);
        this.changed();
      });
      this.fetching.set(id, got);
      this.changed();
    }
    return got;
  }

  private async fetchAndKeep(free: FreeSong, before: number) {
    const id = free.sha256;
    const blob = await this.fetchFree(free);
    if ((await sha256(blob)) !== id) throw new Error("It arrived damaged. Try again.");
    // removed while it was on its way: play it if still asked for, keep nothing
    const s = this.songs.get(id);
    if (!s || (this.removals !== before && !this.mine(s))) return blob;
    try {
      const { credit: _c, byline: _b, artists: _a, ...plain } = s;
      const added = s.added || this.now();
      await this.db.write(["songs", "files"], (of) => {
        of("songs").put({ ...plain, added, size: blob.size });
        of("files").put(blob, id);
      });
      Object.assign(this.songs.get(id)!, { added, size: blob.size });
    } catch (e) {
      if ((e as Error).name !== "QuotaExceededError") throw e;
      this.onFull();
    }
    return blob;
  }

  /** Whether the file is on this device (every added song's is). */
  isKept(id: string) {
    return !!this.songs.get(id)?.size;
  }
  isFetching(id: string) {
    return this.fetching.has(id);
  }
  async cover(id: string, small: boolean) {
    const kept = (small ? await this.db.get<Blob>("thumbs", id) : undefined) ?? (await this.db.get<Blob>("covers", id));
    const free = kept ? undefined : this.free.find((f) => f.sha256 === id);
    return free ? this.fetchCover(free) : kept;
  }

  /** The person's own lyrics for a song (Edit Lyrics, or a .lrc added later). */
  async setLyrics(id: string, lyrics: string) {
    await this.save(id, { lyrics });
    this.changed();
  }

  /** .lrc files added on their own: each goes to the songs whose file has its name. Lyrics typed
   * by hand are never replaced. Answers how many songs took one. */
  async addLyrics(files: Map<string, File>) {
    let took = 0;
    for (const s of this.songs.values()) {
      const lrc = files.get(bareName(s.file));
      if (!lrc || s.lyrics.startsWith("version:")) continue;
      await this.save(s.id, { lyrics: await lrc.text() });
      took++;
    }
    if (took) this.changed();
    return took;
  }

  private async save(id: string, change: Partial<Song>) {
    const s = this.songs.get(id);
    if (!s) return;
    Object.assign(s, change);
    if (s.free) s.added ||= this.now();
    const { credit: _c, byline: _b, artists: _a, ...plain } = s;
    await this.db.put("songs", plain);
  }

  /** An untouched free song put somewhere of the person's own joins the library. */
  private async touch(id: string) {
    const s = this.songs.get(id);
    if (s?.free && !s.added) {
      await this.save(id, {});
      this.lists.clear();
    }
  }

  async setLiked(id: string, on: boolean) {
    await this.save(id, { liked: on ? this.now() : 0 });
    this.changed();
  }

  /** A song started: into the history, and a play counted (not for the same one right again). */
  async played(id: string) {
    const s = this.songs.get(id);
    if (!s || this.history[0]?.song === id) return;
    const play: Play = { song: id, at: this.now() };
    play.n = await this.db.add("plays", play);
    this.history.unshift(play);
    for (const old of this.history.splice(HISTORY)) await this.db.delete("plays", old.n!);
    await this.save(id, { plays: s.plays + 1 });
    this.changed();
  }

  async skipped(id: string) {
    const s = this.songs.get(id);
    if (s) await this.save(id, { skips: s.skips + 1 });
  }

  async remove(id: string) {
    this.removals++;
    const plays = this.history.filter((p) => p.song === id);
    const lists = this.playlists.filter((p) => p.songs.includes(id));
    for (const p of lists) p.songs = p.songs.filter((s) => s !== id);
    await this.db.write(["songs", "files", "covers", "thumbs", "plays", "playlists"], (of) => {
      for (const s of ["songs", "files", "covers", "thumbs"] as const) of(s).delete(id);
      for (const p of plays) of("plays").delete(p.n!);
      for (const p of lists) of("playlists").put(p);
    });
    this.history = this.history.filter((p) => p.song !== id);
    const free = this.free.find((f) => f.sha256 === id);
    this.songs.delete(id);
    // a free song stays on the shelf, as new
    if (free) this.songs.set(id, { ...this.untouched(free), credit: "", byline: "", artists: [] });
    this.stale = true;
    this.changed();
  }

  async removeAll() {
    this.removals++;
    await this.db.clear();
    this.index(this.withFree([]));
    this.playlists = [];
    this.history = [];
    this.changed();
  }

  async newPlaylist(name: string, songs: string[] = []) {
    for (const song of songs) await this.touch(song);
    const list = { name: name.trim(), songs };
    const id = await this.db.add("playlists", list);
    this.playlists.push({ id, ...list });
    this.changed();
    return id;
  }

  private async keep(id: number, change: (p: Playlist) => void) {
    const p = this.playlists.find((p) => p.id === id);
    if (!p) return;
    change(p);
    await this.db.put("playlists", p);
    this.changed();
  }

  async addToPlaylist(id: number, song: string) {
    const p = this.playlists.find((p) => p.id === id);
    if (!p || p.songs.includes(song)) return false;
    await this.touch(song);
    await this.keep(id, (p) => (p.songs = [...p.songs, song]));
    return true;
  }
  removeFromPlaylist(id: number, song: string) {
    return this.keep(id, (p) => (p.songs = p.songs.filter((s) => s !== song)));
  }
  renamePlaylist(id: number, name: string) {
    return this.keep(id, (p) => (p.name = name.trim() || p.name));
  }
  /** The song at `from` to before `to`. */
  movePlaylist(id: number, from: number, to: number) {
    return this.keep(id, (p) => {
      const songs = [...p.songs];
      const [s] = songs.splice(from, 1);
      songs.splice(to > from ? to - 1 : to, 0, s);
      p.songs = songs;
    });
  }
  async deletePlaylist(id: number) {
    await this.db.delete("playlists", id);
    this.playlists = this.playlists.filter((p) => p.id !== id);
    this.changed();
  }

  get historyRows() {
    return words.historyRows;
  }
}
