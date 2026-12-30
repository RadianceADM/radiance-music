// The free songs: a small hand-picked shelf, so an empty library isn't a dead end. Only CC0, public
// domain or CC BY, each checked at the artist's own page (catalog.json; site/free.mjs fetches them at
// build). A song is served from our own address, fetched only when it's played or kept.
import catalog from "./catalog.json";
import { t } from "../strings";
import { coverPath } from "./cover";

export interface FreeSong {
  file: string;
  title: string;
  artist: string;
  album: string;
  genre: string;
  licence: string;
  licenceUrl: string;
  /** The artist's page for this song, where the licence is said. */
  source: string;
  download: string;
  checked: string;
  changes: string;
  seconds: number;
  size: number;
  sha256: string;
  sourceSha256: string;
}

export const FREE: readonly FreeSong[] = catalog.songs;
/** A free song's id is its file's SHA-256, as any song's. */
export const FREE_IDS = FREE.map((s) => s.sha256);
const byId = new Map(FREE.map((s) => [s.sha256, s]));
export const freeSong = (id: string | null | undefined) => (id ? byId.get(id) : undefined);

/** A free song's cover (ours, per album: covers.mjs makes them), from our own address. */
export async function fetchCover(song: FreeSong, base: URL) {
  const res = await fetch(new URL(coverPath(song.album), base)).catch(() => null);
  return res?.ok ? res.blob() : undefined;
}

/** The song's file, from our own address. Says why when it can't be had. */
export async function fetchFree(song: FreeSong, base: URL): Promise<File> {
  let res: Response;
  try {
    res = await fetch(new URL(`free/${song.file}`, base));
    if (!res.ok) throw new Error(String(res.status));
    return new File([await res.arrayBuffer()], song.file, { type: "audio/mpeg" });
  } catch {
    throw new Error(navigator.onLine ? t.freeFailed : t.freeOffline);
  }
}
