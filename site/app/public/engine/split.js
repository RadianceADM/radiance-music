// The splitter's own frame (served isolated, so the models get threads): the page asks, the worker
// splits, the parts land in the browser's storage, which both can read.
import { remove } from "./store.js";

const RATE = 44100;
/** The longest song the browser's decoder gets: it decodes a file whole (30 min is ~640 MB). */
const BROWSER_DECODE_LIMIT = 30 * 60;

let job = null; // { key, worker }
const tell = (data) => parent.postMessage({ from: "splitter", ...data }, location.origin);

/** The browser's own decoder: the two channels at 44.1 kHz. */
async function browserDecode(file) {
  const url = URL.createObjectURL(file);
  const seconds = await new Promise((done) => {
    const probe = new Audio();
    probe.onloadedmetadata = () => done(probe.duration);
    probe.onerror = () => done(NaN);
    probe.src = url;
  });
  URL.revokeObjectURL(url);
  if (seconds > BROWSER_DECODE_LIMIT) throw new Error("This file is too long for this browser to decode (30 minutes at most).");
  let buffer;
  try {
    buffer = await new OfflineAudioContext(2, 1, RATE).decodeAudioData(await file.arrayBuffer());
  } catch {
    throw new Error("This browser can't read that file.");
  }
  const left = buffer.getChannelData(0).slice();
  const right = buffer.numberOfChannels > 1 ? buffer.getChannelData(1).slice() : left.slice();
  return [left, right];
}

function stop() {
  job?.worker.terminate();
  const key = job?.key;
  job = null;
  return key;
}

function fail(key, message) {
  stop();
  remove(key).catch(() => {}); // half-written parts go
  tell({ type: "error", key, message });
}

async function split(file, key) {
  stop();
  await remove(key).catch(() => {}); // what a split that was stopped left behind
  const worker = new Worker(new URL("./split-worker.js", import.meta.url), { type: "module" });
  const mine = (job = { key, worker });
  worker.onerror = (e) => job === mine && fail(key, e.message || "The split's worker stopped.");
  worker.onmessage = async ({ data }) => {
    if (job !== mine) return;
    if (data.type === "need-decode") {
      try {
        const pcm = await browserDecode(file);
        if (job === mine) worker.postMessage({ type: "pcm", pcm }, pcm.map((c) => c.buffer));
      } catch (e) {
        fail(key, e.message);
      }
    } else if (data.type === "error") fail(key, data.message);
    else {
      tell({ ...data, key, isolated: self.crossOriginIsolated });
      if (data.type === "done") stop();
    }
  };
  worker.postMessage({ type: "split", file, key });
}

addEventListener("message", ({ data, source, origin }) => {
  if (source !== parent || origin !== location.origin) return;
  if (data.type === "split") split(data.file, data.key);
  else if (data.type === "cancel") {
    const key = stop();
    if (key) remove(key).catch(() => {});
  }
});
tell({ type: "ready" });
