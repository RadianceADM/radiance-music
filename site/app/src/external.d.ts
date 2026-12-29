// The plain-JS modules shared with the splitter's frame, and radiance-web's WASM glue
// (wasm-bindgen runs with --no-typescript).

declare module "*/store.js" {
  export const MODELS: string;
  export function saved(key: string): Promise<{ meta: { frames: number; name: string }; music: File; vocals: File } | null>;
  export function folder(key: string, create?: boolean): Promise<FileSystemDirectoryHandle>;
  export function remove(key: string): Promise<void>;
}

declare module "*/radiance_web.js" {
  const init: (input?: unknown) => Promise<unknown>;
  export default init;
  export function initSync(input: { module: BufferSource }): unknown;
  export class WebDigest {
    update(piece: Uint8Array): void;
    hex(): string;
  }
  export class WebSliders {
    set(part: string, gain: number): void;
    setVoice(voice: string): void;
    voice(): string;
    gainsFor(parts: string[]): Float64Array;
  }
  export class WebLyrics {
    constructor(text: string, kind: string);
    lines(): [string, number][];
    heads(): (string | undefined)[];
    plain(): string | undefined;
    lit(at: number): [number, number][];
  }
  export class WebSiteQueue {
    static fromJson(text: string, have: string[]): WebSiteQueue;
    playList(ids: string[], i: number, counts: string, seed: number): void;
    setShuffle(on: boolean, counts: string, seed: number): void;
    insertNext(id: string): void;
    push(id: string): void;
    remove(i: number): string;
    forget(id: string): string;
    moveItem(from: number, to: number, playing: boolean): boolean;
    skip(by: number, at: number): "restart" | "play" | "end";
    setIndex(i: number): void;
    current(): string | undefined;
    next(): string | undefined;
    canNext(): boolean;
    ids(): string[];
    index(): number;
    shuffle(): boolean;
    repeat(): "off" | "all" | "one";
    cycleRepeat(): "off" | "all" | "one";
    toJson(): string;
  }
  export class WebLibrary {
    set(tracks: string): string;
    search(ids: string[], q: string): string[];
    az(ids: string[]): string[];
    letters(ids: string[]): string;
    groups(ids: string[], kind: string): string;
    suggest(liked: string[], typed: string): string[];
    menu(id: string, place: string, liked: boolean, playlists: string, parts: number, busy: boolean): string;
  }
  export class WebSplitQueue {
    ask(id: string, first: boolean): boolean;
    takeNext(): string | undefined;
    finish(): void;
    place(id: string): number | undefined;
    drop(id: string): void;
    now(): string | undefined;
    waiting(): string[];
  }
  export class WebSung {
    ready(guide: string, root: number, minor: boolean): void;
    keyText(): string;
    key(): Int32Array;
    pickKey(root: number, minor: boolean): Int32Array;
    transposeBy(d: number): number;
    heard(t: number, midi: number): void;
    tick(at: number): void;
    score(): number;
    sang(): boolean;
    lastAt(): number;
    sungThrough(): boolean;
    startedOver(at: number): boolean;
    lane(from: number, to: number): string;
  }
  export function lyricsRows(text: string): string;
  export function lyricsSave(rows: string, track: string): string;
  export function noteNames(): string[];
  export function singSay(howl: boolean, noMic: boolean, lost: boolean, late: boolean): string;
  export function recordingName(artist: string, title: string, stamp: string): string;
  export function transposeDelay(rate: number): number;
  export function wordsJson(): string;
  export function say(name: string, text: string, n: number, m: number): string;
  export function shuffleIds(ids: string[], counts: string, seed: number): string[];
  export function mixIds(liked: string[], history: string[], counts: string): string[];
  export function isEarlySkip(at: number, length: number): boolean;
  export function letterOf(title: string): string;
  export function shownVoice(wanted: string, ready: boolean, splitting: boolean): [string, string];
  export function meterValue(power: number): number;
  export function meterTip(name: string, power?: number): string;
}
