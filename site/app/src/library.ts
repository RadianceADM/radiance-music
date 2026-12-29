// The person's library in this browser: songs, likes, playlists, plays. In memory for the screens,
// written through to IndexedDB.
import { wasm, words } from "./core";
import type { Db } from "./db";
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

  constructor(private db: Db, private probe: Probe, private now = () => Date.now()) {}

  async load() {
    const songs = await this.db.all<Song>("songs");
    this.index(songs);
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
    return [...this.songs.values()].filter(keep).sort((a, b) => by(b) - by(a)).map((s) => s.id);
  }

  /** Every song, A to Z. */
  all() {
    return this.memo("all", () => this.rules.az([...this.songs.keys()]));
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
  bytes() {
    return [...this.songs.values()].reduce((n, s) => n + s.size, 0);
  }

  /** Keeps one file. The same file again is the same song. */
  async add(file: File, lrc?: string): Promise<{ id: string; added: boolean }> {
    const id = await sha256(file);
    const have = this.songs.get(id);
    if (have) {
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
      cover: !!tags.cover,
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

  file(id: string) {
    return this.db.get<File>("files", id);
  }
  cover(id: string, small: boolean) {
    return small ? this.db.get<Blob>("thumbs", id).then((t) => t ?? this.db.get<Blob>("covers", id)) : this.db.get<Blob>("covers", id);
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
    const { credit: _c, byline: _b, artists: _a, ...plain } = s;
    await this.db.put("songs", plain);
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
    const plays = this.history.filter((p) => p.song === id);
    const lists = this.playlists.filter((p) => p.songs.includes(id));
    for (const p of lists) p.songs = p.songs.filter((s) => s !== id);
    await this.db.write(["songs", "files", "covers", "thumbs", "plays", "playlists"], (of) => {
      for (const s of ["songs", "files", "covers", "thumbs"] as const) of(s).delete(id);
      for (const p of plays) of("plays").delete(p.n!);
      for (const p of lists) of("playlists").put(p);
    });
    this.history = this.history.filter((p) => p.song !== id);
    this.songs.delete(id);
    this.stale = true;
    this.changed();
  }

  async removeAll() {
    await this.db.clear();
    this.songs.clear();
    this.playlists = [];
    this.history = [];
    this.stale = true;
    this.changed();
  }

  async newPlaylist(name: string, songs: string[] = []) {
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
