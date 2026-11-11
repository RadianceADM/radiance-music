// Smoke test of the built WASM in headless Chromium (run on ribs02, from the repo root):
//   PW=/path/to/playwright-core CHROME=/path/to/chrome-headless-shell node web/e2e/smoke.mjs
// Serves the committed files on 127.0.0.1, decodes the FLAC fixture through WebDecoder with an
// in-memory source, runs WebMixer over 4 inputs, and prints `ok`.
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";

const { chromium } = createRequire(import.meta.url)(process.env.PW);
const root = path.resolve(path.dirname(new URL(import.meta.url).pathname), "../..");
const files = {
  "/radiance_web.js": ["rms/web/player/radiance_web.js", "text/javascript"],
  "/radiance_web_bg.wasm": ["rms/web/player/radiance_web_bg.wasm", "application/wasm"],
  "/tone.flac": ["web/tests/fixtures/tone.flac", "audio/flac"],
};
const pageHtml = `<!doctype html><meta charset=utf-8><script type=module>
import init, { wasmMemory, WebDecoder, WebMixer, WebQueue, WebSliders, WebLyrics, mixParts } from "/radiance_web.js";
window.result = (async () => {
  await init();
  const bytes = new Uint8Array(await (await fetch("/tone.flac")).arrayBuffer());
  const src = { len: () => bytes.length, read: (at, into) => { const n = Math.min(into.length, bytes.length - at); into.set(bytes.subarray(at, at + n)); return n; } };
  const dec = new WebDecoder(src, "flac");
  const blocks = []; let frames = 0;
  for (;;) {
    const b = dec.fill(4096);
    if (b === "end") break;
    if (b === "wait") throw new Error("unexpected wait");
    blocks.push(b); frames += b.length / 2;
  }
  // the mixer, through wasm memory: gains [1,1,1,0] over four known sines
  const BLOCK = 128, N = 128 * 1000, LOOK = 352;
  // the apps keep loudness: a muted part is made up for, so the sum is raised by sqrt(whole / left) = sqrt(4/3), reached after its 0.25 s glide has settled
  const MAKEUP = Math.sqrt(4 / 3);
  const mem = wasmMemory();
  const mixer = new WebMixer(["drums", "bass", "other", "vocals"], 44100, BLOCK);
  mixer.setGains(new Float64Array([1, 1, 1, 0]));
  // whole cycles per block, so every part has the same power in every block
  const sig = (k, n, c) => 0.1 * Math.sin(2 * Math.PI * (k + 1) * n / BLOCK) * (c ? 0.9 : 1);
  const mixed = new Float32Array(N * 2);
  for (let b0 = 0; b0 < N; b0 += BLOCK) {
    for (let k = 0; k < 4; k++) {
      const v = new Float32Array(mem.buffer, mixer.inputPtr(k), BLOCK * 2);
      for (let f = 0; f < BLOCK; f++) { v[2 * f] = sig(k, b0 + f, 0); v[2 * f + 1] = sig(k, b0 + f, 1); }
    }
    mixer.process(BLOCK);
    mixed.set(new Float32Array(mem.buffer, mixer.outPtr(), BLOCK * 2), b0 * 2);
  }
  let maxDiff = 0;
  for (let n = 100000; n < N - LOOK; n++) for (let c = 0; c < 2; c++) {
    const want = MAKEUP * (sig(0, n, c) + sig(1, n, c) + sig(2, n, c));
    maxDiff = Math.max(maxDiff, Math.abs(mixed[2 * (n + LOOK) + c] - want));
  }
  const energy = mixed.reduce((a, x) => a + x * x, 0);
  // sources that misbehave
  const mk = (bad) => { let armed = false, used = false; const src = { len: () => bytes.length, read: (at, into) => {
    if (armed && (bad !== "once" || !used)) { used = true; if (bad === "throw") throw new Error("boom"); if (bad === "undef") return undefined; if (bad === "gone") return -2; if (bad === "once") return -1; }
    const n = Math.min(into.length, bytes.length - at); into.set(bytes.subarray(at, at + n)); return n; } };
    return { src, arm: () => { armed = true; } }; };
  const run = (bad) => {
    const m = mk(bad); const d = new WebDecoder(m.src, "flac"); m.arm();
    let got = 0, waits = 0;
    for (let i = 0; i < 2000; i++) {
      const b = d.fill(4096);
      if (b === "end") return { got, waits, ended: true };
      if (b === "wait") { waits++; if (bad === "once") m.src.read = ((r) => r)(m.src.read); if (waits > 50) break; continue; }
      got += b.length / 2;
    }
    return { got, waits, ended: false };
  };
  const once = run("once"), gone = run("gone"), thrown = run("throw"), undef = run("undef");
  const q = new WebQueue();
  q.set(JSON.stringify([{server:"s",id:"a",title:"A",artist:"x",seconds:1},{server:"s",id:"b",title:"B",artist:"x",seconds:1}]), 0);
  const s = new WebSliders(); s.setVoice("novocals");
  return { frames, duration: dec.duration(), energy, maxDiff, once, gone, thrown, undef, ids: q.ids(), voice: s.voice(), parts: mixParts(["drums","bass","other","vocals"]), lines: new WebLyrics("[00:01.00]hello world", "lrc").lines() };
})().then(r => r, e => ({ error: String(e) }));
</script>`;

const server = http.createServer((req, res) => {
  const f = files[req.url];
  if (req.url === "/") { res.setHeader("content-type", "text/html"); return res.end(pageHtml); }
  if (!f) { res.statusCode = 404; return res.end(); }
  res.setHeader("content-type", f[1]);
  res.end(fs.readFileSync(path.join(root, f[0])));
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const browser = await chromium.launch({ executablePath: process.env.CHROME });
let code = 1;
try {
  const page = await browser.newPage();
  page.on("pageerror", (e) => console.log("pageerror:", e.message));
  await page.goto(`http://127.0.0.1:${server.address().port}/`);
  const r = await page.evaluate(() => window.result);
  console.log(JSON.stringify(r));
  if (r.error) throw new Error(r.error);
  if (Math.abs(r.frames - 88200) > 2048) throw new Error(`frames ${r.frames}`);
  if (!(r.energy > 0) || !(r.maxDiff < 5e-4)) throw new Error(`mixer off by ${r.maxDiff}`);
  if (r.once.waits < 1 || !r.once.ended || Math.abs(r.once.got - 88200) > 2048) throw new Error("retry once");
  for (const k of ["gone", "thrown", "undef"]) if (!r[k].ended || r[k].got >= 80000) throw new Error(`${k} source: ${JSON.stringify(r[k])}`);
  if (r.ids.join() !== "s/a,s/b" || r.voice !== "novocals" || r.parts.length !== 4 || r.lines.length !== 1) throw new Error("bindings");
  console.log("ok");
  code = 0;
} catch (e) {
  console.log("FAIL:", e.message);
} finally {
  await browser.close();
  server.close();
}
process.exit(code);
