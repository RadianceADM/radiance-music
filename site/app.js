// The test page: a local file, split in a worker, played from the browser's storage through the
// mixer in an AudioWorklet. Nothing is uploaded: the only requests are for the page's own files.
import init, { WebDigest, WebSliders } from "./pkg/radiance_web.js";
import { folder, remove, saved } from "./store.js";

const RATE = 44100;
const PARTS = ["music", "vocals"];
/** The longest song the browser's decoder gets: it decodes a file whole (30 min is ~640 MB). */
const BROWSER_DECODE_LIMIT = 30 * 60;

const $ = (id) => document.getElementById(id);
const query = new URLSearchParams(location.search);
const ready = init();
let sliders;
let worker = null;
let current = null; // { key, meta, music, vocals }
let audio = null; // { context, node }
let gen = 0;
let playing = false;
let seeking = false;
let turn = 0; // the file being opened; an older one gives up

const time = (s) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")}`;

function status(text, kind = "") {
  $("status").textContent = text;
  $("status").dataset.kind = kind;
}

function working(on) {
  $("work").hidden = !on;
}

function stopWorker() {
  worker?.terminate();
  worker = null;
  working(false);
}

async function digest(file, mine) {
  const d = new WebDigest();
  for (let at = 0; at < file.size && mine === turn; at += 4 << 20) {
    d.update(new Uint8Array(await file.slice(at, at + (4 << 20)).arrayBuffer()));
  }
  return d.hex();
}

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

function splitFile(file, key, mine) {
  return new Promise((done, fail) => {
    worker = new Worker(new URL("./split-worker.js", import.meta.url), { type: "module" });
    worker.cancel = () => done(null);
    worker.onerror = (e) => fail(new Error(e.message || "The split's worker stopped."));
    worker.onmessage = async ({ data }) => {
      if (mine !== turn) return;
      const bar = $("progress");
      if (data.type === "loading") {
        status(`Loading the models (40 MB)... ${Math.round(data.done * 100)}%`);
        bar.value = data.done;
      } else if (data.type === "splitting") {
        worker.engine = `${data.provider === "webgpu" ? "WebGPU" : "WASM"}, ${data.threads} thread${data.threads > 1 ? "s" : ""}`;
        status(`Splitting on ${worker.engine}...`);
        bar.value = 0;
      } else if (data.type === "progress") {
        if (Number.isNaN(data.done)) bar.removeAttribute("value");
        else {
          bar.value = data.done;
          status(`Splitting on ${worker.engine}... ${Math.round(data.done * 100)}%`);
        }
      } else if (data.type === "need-decode") {
        status("Reading the file with this browser's decoder...");
        try {
          const pcm = await browserDecode(file);
          if (mine === turn) worker.postMessage({ type: "pcm", pcm }, pcm.map((c) => c.buffer));
        } catch (e) {
          fail(e);
        }
      } else if (data.type === "done") done(data.meta);
      else if (data.type === "error") fail(new Error(data.message));
    };
    worker.postMessage({ type: "split", file, key, ep: query.get("ep"), threads: Number(query.get("threads")) || 0 });
  });
}

async function open(file) {
  const mine = ++turn;
  cancelSplit();
  pause();
  current = null;
  $("player").hidden = true;
  status(`Opening ${file.name}...`);
  let key = null;
  try {
    await ready;
    key = await digest(file, mine);
    if (mine !== turn) return;
    let song = await saved(key);
    const from = song ? "storage" : "split";
    if (!song) {
      navigator.storage.persist?.().catch(() => {}); // not waited for: a browser may ask first
      await remove(key); // what a split that was stopped left behind
      working(true);
      $("cancel").dataset.key = key;
      const meta = await splitFile(file, key, mine);
      stopWorker();
      if (!meta || mine !== turn) return;
      song = await saved(key);
      if (!song) throw new Error("The parts weren't kept.");
    }
    current = { key, ...song };
    await load();
    status(from === "storage" ? "Opened from this browser's storage: no split needed." : `Split in ${song.meta.seconds.toFixed(0)} s. The parts are kept in this browser.`, "done");
    document.body.dataset.from = from;
  } catch (e) {
    if (mine !== turn) return;
    stopWorker();
    // half-written parts go; finished ones stay, whatever failed after them
    if (key && !(await saved(key))) await remove(key).catch(() => {});
    status(e.message, "error");
  }
}

/** Stops a split under way and drops what it had written. */
function cancelSplit() {
  if (!worker) return false;
  const key = $("cancel").dataset.key;
  worker.cancel();
  stopWorker();
  remove(key).catch(() => {});
  return true;
}

async function load() {
  if (!audio) {
    const context = new AudioContext({ sampleRate: RATE });
    await context.audioWorklet.addModule(new URL("./worklet.js", import.meta.url));
    const wasm = await (await fetch(new URL("./pkg/radiance_web_bg.wasm", import.meta.url))).arrayBuffer();
    const node = new AudioWorkletNode(context, "parts", { numberOfInputs: 0, outputChannelCount: [2], processorOptions: { wasm } });
    node.connect(context.destination);
    node.port.onmessage = heard;
    audio = { context, node };
  }
  audio.node.port.postMessage({ type: "load", frames: current.meta.frames, gen: ++gen });
  gains();
  $("seek").max = current.meta.frames;
  $("seek").value = 0;
  $("length").textContent = time(current.meta.frames / RATE);
  $("at").textContent = time(0);
  $("name").textContent = current.meta.name;
  $("player").hidden = false;
}

const floats = async (file, from, frames) => {
  const pcm = new Int16Array(await file.slice(from * 4, (from + frames) * 4).arrayBuffer());
  return Float32Array.from(pcm, (v) => v / 32767);
};

async function heard({ data }) {
  if (!current) return;
  if (data.type === "need" && data.gen === gen) {
    const song = current;
    const [music, vocals] = await Promise.all(PARTS.map((p) => floats(song[p], data.from, RATE)));
    if (data.gen === gen) audio.node.port.postMessage({ type: "chunk", gen: data.gen, music, vocals }, [music.buffer, vocals.buffer]);
  } else if (data.type === "at" && data.gen === gen && !seeking) {
    $("seek").value = data.frame;
    $("at").textContent = time(data.frame / RATE);
  } else if (data.type === "ended") {
    pause();
    seek(0);
  }
}

function seek(frame) {
  audio.node.port.postMessage({ type: "seek", frame, gen: ++gen });
  $("seek").value = frame;
  $("at").textContent = time(frame / RATE);
}

function setPlaying(on) {
  playing = on;
  audio?.node.port.postMessage({ type: "playing", on });
  $("play").setAttribute("aria-label", on ? "Pause" : "Play");
  $("play").querySelector("span").textContent = on ? "Pause" : "Play";
  $("play").querySelector("use").setAttribute("href", on ? "#i-pause" : "#i-play");
}

function pause() {
  setPlaying(false);
}

function gains() {
  const g = Array.from(sliders.gainsFor(PARTS));
  audio?.node.port.postMessage({ type: "gains", gains: g });
  PARTS.forEach((p, i) => {
    $(p).value = Math.round(g[i] * 100);
    $(`${p}-value`).textContent = `${Math.round(g[i] * 100)}%`;
  });
  for (const b of document.querySelectorAll("[data-voice]")) b.setAttribute("aria-pressed", String(b.dataset.voice === sliders.voice()));
}

$("choose").onclick = () => $("file").click();
$("file").onchange = () => {
  const [file] = $("file").files;
  $("file").value = "";
  if (file) open(file);
};
for (const [name, on] of [["dragover", true], ["dragleave", false], ["drop", false]]) {
  addEventListener(name, (e) => {
    e.preventDefault();
    $("drop").classList.toggle("over", on);
    if (name === "drop" && e.dataTransfer.files[0]) open(e.dataTransfer.files[0]);
  });
}
$("cancel").onclick = () => {
  if (cancelSplit()) {
    turn++;
    status("Split cancelled.");
  }
};
$("play").onclick = async () => {
  await audio.context.resume();
  setPlaying(!playing);
};
$("seek").oninput = () => {
  seeking = true;
  $("at").textContent = time($("seek").value / RATE);
};
$("seek").onchange = () => {
  seeking = false;
  seek(Number($("seek").value));
};
for (const b of document.querySelectorAll("[data-voice]")) {
  b.onclick = () => {
    sliders.setVoice(b.dataset.voice);
    gains();
  };
}
for (const p of PARTS) {
  $(p).oninput = () => {
    sliders.set(p, $(p).value / 100);
    gains();
  };
}
$("forget").onclick = async () => {
  const { key } = current;
  pause();
  current = null;
  $("player").hidden = true;
  await remove(key);
  status("Removed from this browser.");
};

await ready;
sliders = new WebSliders();
document.body.dataset.ready = "1";
