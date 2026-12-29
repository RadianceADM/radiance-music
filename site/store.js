// The finished parts in the browser's private storage (OPFS): parts/<the file's SHA-256>/ holds
// music.pcm and vocals.pcm (16-bit stereo, 44.1 kHz) and meta.json, written last: without it the
// folder is half done.

/** Which models made the parts (engine/src/two_part.rs' commit); others are split again. */
export const MODELS = "93ba771920ade509f8cbd6825b1a90856c797e08";

const parts = async () => (await navigator.storage.getDirectory()).getDirectoryHandle("parts", { create: true });

export const folder = async (key, create = false) => (await parts()).getDirectoryHandle(key, { create });

/** A finished song's { meta, music, vocals } (the parts as Files), or null. */
export async function saved(key) {
  try {
    const dir = await folder(key);
    const file = async (name) => (await dir.getFileHandle(name)).getFile();
    const meta = JSON.parse(await (await file("meta.json")).text());
    const [music, vocals] = [await file("music.pcm"), await file("vocals.pcm")];
    if (meta.models !== MODELS || music.size !== meta.frames * 4 || vocals.size !== meta.frames * 4) return null;
    return { meta, music, vocals };
  } catch {
    return null;
  }
}

/** Removes a song's folder; a worker just stopped may hold its files a moment longer. */
export async function remove(key) {
  for (let tries = 0; ; tries++) {
    try {
      await (await parts()).removeEntry(key, { recursive: true });
      return;
    } catch (e) {
      if (e.name === "NotFoundError") return;
      if (tries === 40) throw e;
      await new Promise((r) => setTimeout(r, 50));
    }
  }
}
