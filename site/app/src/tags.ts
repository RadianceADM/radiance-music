// What a music file says about itself: title, artists, album, genre, track, length, cover and
// lyrics (music-metadata, loaded when the first file is added).

export interface Tags {
  title: string;
  artist: string;
  album: string;
  genres: string[];
  track: number;
  seconds: number;
  format: string;
  cover: Blob | null;
  /** LRC (timed or plain text), or "". */
  lyrics: string;
}

const stamp = (ms: number) => {
  const s = ms / 1000;
  return `[${String(Math.floor(s / 60)).padStart(2, "0")}:${(s % 60).toFixed(2).padStart(5, "0")}]`;
};

interface LyricsTag {
  text?: string;
  syncText?: { text: string; timestamp?: number }[];
  timeStampFormat?: number;
}

/** The file's lyrics as LRC: its timed lines (milliseconds), else its text as it is. */
export function lyricsOf(tags: LyricsTag[] | undefined): string {
  for (const l of tags ?? []) {
    const timed = l.syncText?.filter((s) => s.timestamp !== undefined) ?? [];
    if (timed.length && l.timeStampFormat !== 1) return timed.map((s) => stamp(s.timestamp!) + s.text.trim()).join("\n");
  }
  return tags?.find((l) => l.text?.trim())?.text?.trim() ?? "";
}

/** "Artist - Title.mp3" when a file carries no tags: the name is all there is. */
export function fromName(name: string): { title: string; artist: string } {
  const bare = name.replace(/\.[^.]+$/, "").replace(/_/g, " ").trim();
  const [a, ...rest] = bare.split(" - ");
  return rest.length ? { artist: a.trim(), title: rest.join(" - ").trim() } : { artist: "", title: bare };
}

export async function readTags(file: File): Promise<Tags> {
  const fallback = fromName(file.name);
  const ext = file.name.split(".").pop()?.toUpperCase() ?? "";
  try {
    const { parseBlob, selectCover } = await import("music-metadata");
    const { common, format } = await parseBlob(file, { duration: true });
    const picture = selectCover(common.picture);
    return {
      title: common.title?.trim() || fallback.title,
      artist: (common.artists?.length ? common.artists.join(", ") : common.artist)?.trim() || fallback.artist,
      album: common.album?.trim() ?? "",
      genres: [...new Set((common.genres ?? []).map((g) => g.trim()).filter(Boolean))],
      track: common.trackNumber ?? 0,
      seconds: format.duration ?? 0,
      format: format.codec?.toUpperCase().includes("FLAC") ? "FLAC" : ext,
      cover: picture ? new Blob([new Uint8Array(picture.data)], { type: picture.format }) : null,
      lyrics: lyricsOf(common.lyrics as LyricsTag[] | undefined),
    };
  } catch {
    return { ...fallback, album: "", genres: [], track: 0, seconds: 0, format: ext, cover: null, lyrics: "" };
  }
}

export const AUDIO = /\.(mp3|m4a|aac|flac|wav|ogg|oga|opus|weba|mp4)$/i;
