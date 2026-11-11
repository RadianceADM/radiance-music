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
import init, { WebDecoder, WebMixer, WebQueue, WebSliders, WebLyrics, mixParts } from "/radiance_web.js";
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
  const mixer = new WebMixer(["drums", "bass", "other", "vocals"], 44100);
  mixer.setGains(new Float64Array([1, 1, 0.5, 0]));
  const out = new Float32Array(2048);
  const first = blocks[0].subarray(0, 2048);
  // the limiter's look-ahead delays the sound, so run a few blocks
  for (let i = 0; i < 4; i++) mixer.process([first, first, first, first], out);
  let energy = 0; for (const x of out) { if (!Number.isFinite(x)) throw new Error("not finite"); energy += x * x; }
  const q = new WebQueue();
  q.set(JSON.stringify([{server:"s",id:"a",title:"A",artist:"x",seconds:1},{server:"s",id:"b",title:"B",artist:"x",seconds:1}]), 0);
  const s = new WebSliders(); s.setVoice("novocals");
  return { frames, duration: dec.duration(), energy, out: out.length, ids: q.ids(), voice: s.voice(), parts: mixParts(["drums","bass","other","vocals"]), lines: new WebLyrics("[00:01.00]hello world", "lrc").lines() };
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
  if (!(r.energy > 0) || r.out !== 2048) throw new Error("mixer gave no block");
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
