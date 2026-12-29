// The apps' own rules (radiance-web's WASM): loaded once, before anything draws.
import init, * as wasm from "../../pkg/radiance_web.js";

export { wasm };

export interface Words {
  historyEmpty: string; historyRows: number; playedBeforeNote: string; recentRows: number; rowCards: number;
  playlistEmpty: string; playlistDeleteBody: string; playlistDeleteTip: string; playlistNameHint: string;
  removeFromLibrary: string; removeFromLibraryBody: string; addToPlaylist: string; splitWaiting: string; splittingNow: string;
  splitDoneTitle: string; splitDoneBody: string; splittingTwo: string; fullUntilSplit: string; splitsTab: string;
  splittingNowHeading: string; nothingToSplit: string; showLyrics: string; tryAgain: string;
  editLyrics: string; lyricsSaved: string; lyricsNotSaved: string;
}

export let words: Words;

export function ready() {
  words = JSON.parse(wasm.wordsJson()) as Words;
}

export async function loadCore(wasmUrl: URL | string) {
  await init({ module_or_path: wasmUrl });
  ready();
}

export const say = (name: string, text = "", n = 0, m = 0) => wasm.say(name, text, n, m);
