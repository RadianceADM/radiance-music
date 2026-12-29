// Sing's slow work, off the page: the song's key and guide melody from its parts (core's own), and a
// take written as FLAC.
import "./polyfill.js";
import init, { flacEncode, singPrepare } from "./pkg/radiance_web.js";

const ready = init({ module_or_path: new URL("pkg/radiance_web_bg.wasm", import.meta.url) });

/** A part (16-bit interleaved stereo), in mono. */
async function mono(part) {
  const pcm = new Int16Array(await part.arrayBuffer());
  const out = new Float32Array(pcm.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = (pcm[2 * i] + pcm[2 * i + 1]) / 65534;
  return out;
}

self.onmessage = async ({ data }) => {
  const { id, type } = data;
  try {
    await ready;
    if (type === "prepare") {
      const [music, vocals] = await Promise.all([mono(data.music), mono(data.vocals)]);
      self.postMessage({ id, result: JSON.parse(singPrepare(music, vocals, data.rate)) });
    } else {
      const pcm = new Int16Array(data.pieces.reduce((n, p) => n + p.length, 0));
      let at = 0;
      for (const p of data.pieces) {
        pcm.set(p, at);
        at += p.length;
      }
      self.postMessage({ id, result: new Blob([flacEncode(pcm, data.rate)], { type: "audio/flac" }) });
    }
  } catch (e) {
    self.postMessage({ id, error: String(e?.message ?? e) });
  }
};
