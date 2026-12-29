// The split, off the page's thread: the file decoded a piece at a time (radiance-web), its spectra
// a block at a time (core's Splitter, the desktop's own), the two Spleeter models in
// onnxruntime-web, the parts written to the browser's storage as they finish.
import init, { blocksFor, WebDecoder, WebSplitter } from "./pkg/radiance_web.js";
import { folder, MODELS } from "./store.js";

const RATE = 44100;
const HINTS = { flac: "flac", ogg: "ogg", oga: "ogg", m4a: "m4a", mp4: "m4a" };

let job;
onmessage = async ({ data }) => {
  if (data.type === "split") job = data;
  else if (data.type === "pcm") job.pcm = data.pcm;
  try {
    await split(job);
  } catch (e) {
    postMessage({ type: "error", message: e?.name === "QuotaExceededError" ? "This browser's storage is full." : String(e?.message || e) });
  }
};

/** The song as pieces of interleaved stereo at 44.1 kHz, or null when radiance-web can't read it. */
function reader({ file, pcm }) {
  if (pcm) {
    const [left, right] = pcm;
    let at = 0;
    return {
      samples: left.length,
      next() {
        const n = Math.min(RATE, left.length - at);
        if (!n) return null;
        const piece = new Float32Array(2 * n);
        for (let i = 0; i < n; i++) {
          piece[2 * i] = left[at + i];
          piece[2 * i + 1] = right[at + i];
        }
        at += n;
        return piece;
      },
    };
  }
  const hint = HINTS[file.name.split(".").pop().toLowerCase()];
  if (!hint) return null;
  const sync = new FileReaderSync();
  const source = {
    len: () => file.size,
    read(at, into) {
      const bytes = new Uint8Array(sync.readAsArrayBuffer(file.slice(at, at + into.length)));
      into.set(bytes);
      return bytes.length;
    },
  };
  let decoder;
  try {
    decoder = new WebDecoder(source, hint);
  } catch {
    return null; // Opus in Ogg, ALAC in MP4, ...: the browser's decoder
  }
  // another rate (48 kHz, or HE-AAC's half rate) is resampled better by the browser
  if (decoder.sourceHz() !== RATE) return null;
  return {
    samples: Math.round(decoder.duration() * RATE), // NaN when the file doesn't say
    next() {
      const piece = decoder.fill(8192);
      return piece === "end" || piece === "wait" ? null : piece;
    },
  };
}

async function model(name, progress) {
  const res = await fetch(new URL(`./models/${name}`, self.location));
  if (!res.ok) throw new Error(`The model ${name} isn't on this site (${res.status}).`);
  const size = Number(res.headers.get("Content-Length")) || 19681024;
  const bytes = new Uint8Array(size);
  let at = 0;
  for (const r = res.body.getReader(); ; ) {
    const { done, value } = await r.read();
    if (done) break;
    bytes.set(value, at);
    at += value.length;
    progress(at / size);
  }
  return bytes.subarray(0, at);
}

/** onnxruntime-web on WebGPU when there is one, else on WASM, with threads when isolated. */
async function models({ ep, threads }) {
  let gpu = null;
  if (ep !== "wasm") gpu = await navigator.gpu?.requestAdapter().catch(() => null);
  const ort = await import(gpu ? "./vendor/ort/ort.webgpu.bundle.min.mjs" : "./vendor/ort/ort.wasm.bundle.min.mjs");
  ort.env.wasm.wasmPaths = new URL("./vendor/ort/", self.location).href;
  const used = self.crossOriginIsolated ? threads || Math.min(4, navigator.hardwareConcurrency || 1) : 1;
  ort.env.wasm.numThreads = used;
  const bytes = [];
  for (const [i, name] of ["vocals.fp16.onnx", "accompaniment.fp16.onnx"].entries()) {
    bytes.push(await model(name, (p) => postMessage({ type: "loading", done: (i + p) / 2 })));
  }
  const open = async (provider) => {
    const sessions = [];
    for (const b of bytes) sessions.push(await ort.InferenceSession.create(b, { executionProviders: [provider], graphOptimizationLevel: "all", enableMemPattern: false }));
    return sessions;
  };
  if (gpu) {
    try {
      return { ort, sessions: await open("webgpu"), provider: "webgpu", threads: used, open };
    } catch (e) {
      console.warn("WebGPU didn't take the models, using WASM:", e);
    }
  }
  return { ort, sessions: await open("wasm"), provider: "wasm", threads: used, open };
}

async function split(j) {
  const started = performance.now();
  await init();
  const song = reader(j);
  if (!song) return postMessage({ type: "need-decode" });
  const m = await models(j);
  const loaded = performance.now();
  postMessage({ type: "splitting", provider: m.provider, threads: m.threads });

  const dir = await folder(j.key, true);
  const create = async (name) => {
    const h = await (await dir.getFileHandle(name, { create: true })).createSyncAccessHandle();
    h.truncate(0);
    return h;
  };
  const out = [await create("vocals.pcm"), await create("music.pcm")];
  const splitter = new WebSplitter();
  const total = song.samples > 0 ? blocksFor(song.samples) : 0;
  let block = 0;
  let written = 0;
  const say = (part) => postMessage({ type: "progress", done: total ? Math.min(1, (block + part) / total) : NaN });
  const run = async (i, mag) => {
    const session = m.sessions[i];
    const input = new m.ort.Tensor("float32", mag, [2, 1, 512, 1024]);
    const result = await session.run({ [session.inputNames[0]]: input });
    const y = result[session.outputNames[0]];
    const data = await y.getData();
    y.dispose?.();
    return data;
  };
  say(0);
  for (;;) {
    while (splitter.needsMore()) {
      const piece = song.next();
      if (piece) splitter.push(piece);
      else splitter.end();
    }
    const mag = splitter.block();
    if (!mag) break;
    let yv;
    try {
      yv = await run(0, mag);
    } catch (e) {
      if (m.provider !== "webgpu" || block) throw e;
      console.warn("WebGPU couldn't run the model, using WASM:", e);
      m.sessions = await m.open("wasm");
      m.provider = "wasm";
      postMessage({ type: "splitting", provider: m.provider, threads: m.threads });
      yv = await run(0, mag);
    }
    say(0.5);
    const ya = await run(1, mag);
    const [vocals, music] = splitter.answer(yv, ya);
    out[0].write(vocals, { at: written });
    out[1].write(music, { at: written });
    written += vocals.length;
    block++;
    say(0);
    if (splitter.done()) break;
  }
  for (const h of out) {
    h.flush();
    h.close();
  }
  const frames = splitter.length();
  if (frames < RATE) throw new Error("The song is shorter than a second.");
  const meta = {
    name: j.file.name,
    frames,
    models: MODELS,
    provider: m.provider,
    threads: m.threads,
    seconds: (performance.now() - started) / 1000,
    loadSeconds: (loaded - started) / 1000,
    decoder: j.pcm ? "browser" : "radiance-web",
  };
  const h = await create("meta.json");
  h.write(new TextEncoder().encode(JSON.stringify(meta)), { at: 0 });
  h.flush();
  h.close();
  postMessage({ type: "done", meta });
}
