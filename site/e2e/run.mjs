// The web version end to end in headless Chromium, on ribs02 (after site/build.sh, with the models
// in site/models/):
//   CHROME=/path/to/chrome-headless-shell SONG=song.flac CLIPS=dir DESKTOP=dir node site/e2e/run.mjs
// SONG: a 3-4 minute FLAC at 44.1 kHz. CLIPS: short clips (clip.mp3 .m4a .opus .wav .ogg, a
// 48 kHz hi.flac, short.wav under a second, bad.mp3 not audio). DESKTOP: spleeter.rs' own parts of
// SONG (engine's the_real_split_dumped). ONLY=main|formats|isolation runs one suite.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { base, choose, folders, launch, metaOf, open, server } from "./lib.mjs";

const { SONG, CLIPS, DESKTOP, ONLY } = process.env;
const out = path.resolve(path.dirname(new URL(import.meta.url).pathname), "out");
fs.mkdirSync(out, { recursive: true });
const clip = (n) => path.join(CLIPS, n);
// the split takes four threads, or as many cores as this run has (taskset)
const THREADS = Math.min(4, os.availableParallelism());
let checks = 0;
const check = (ok, what) => {
  if (!ok) throw new Error(`FAIL: ${what}`);
  checks++;
  console.log(`  ok  ${what}`);
};

/** The sound now coming out against the saved parts: how alike it is (-1..1) to each. */
const listen = (page, key) =>
  page.evaluate(async (key) => {
    const { saved } = await import("./store.js");
    const song = await saved(key);
    const node = window.__node;
    const tap = node.context.createAnalyser();
    tap.fftSize = 32768;
    node.connect(tap);
    await new Promise((r) => setTimeout(r, 1300));
    const heard = new Float32Array(tap.fftSize);
    tap.getFloatTimeDomainData(heard);
    const at = Number(document.getElementById("seek").value);
    node.disconnect(tap);
    const reach = 22050;
    const from = Math.max(0, at - tap.fftSize - reach);
    const mono = async (f) => {
      const v = new Int16Array(await f.slice(from * 4, (at + reach) * 4).arrayBuffer());
      return Float32Array.from({ length: v.length / 2 }, (_, i) => (v[2 * i] + v[2 * i + 1]) / 65534);
    };
    const music = await mono(song.music);
    const vocals = await mono(song.vocals);
    const W = 4096;
    const x = heard.subarray(0, W);
    const best = (ref) => {
      let top = 0;
      let ex = 0;
      for (let i = 0; i < W; i++) ex += x[i] * x[i];
      for (let lag = 0; lag + W <= ref.length; lag++) {
        let dot = 0;
        for (let i = 0; i < W; i += 1) dot += x[i] * ref[lag + i];
        if (dot <= 0) continue;
        let e = 0;
        for (let i = 0; i < W; i++) e += ref[lag + i] * ref[lag + i];
        const c = dot / Math.sqrt(ex * e + 1e-20);
        if (c > top) top = c;
      }
      return top;
    };
    let rms = 0;
    for (const v of x) rms += v * v;
    return { music: best(music), vocals: best(vocals), both: best(music.map((m, i) => m + vocals[i])), rms: Math.sqrt(rms / W), at: at / 44100 };
  }, key);

/** How close `b` (the browser's 16-bit part) is to `a` (the desktop's floats, clipped), in dB. */
function closeness(a, b) {
  let s = 0;
  let e = 0;
  let worst = Infinity;
  const second = 2 * 44100;
  for (let w = 0; w < a.length; w += second) {
    let ws = 0;
    let we = 0;
    const end = Math.min(a.length, w + second);
    for (let i = w; i < end; i++) {
      const x = Math.max(-1, Math.min(1, a[i]));
      const d = x - b[i] / 32767;
      ws += x * x;
      we += d * d;
    }
    s += ws;
    e += we;
    if (ws / (end - w) > 1e-4) worst = Math.min(worst, 10 * Math.log10(ws / Math.max(we, 1e-30)));
  }
  return { db: 10 * Math.log10(s / Math.max(e, 1e-30)), worst };
}

async function main(browser) {
  console.log("main: split, compare, play, switch voices, seek, reload from storage, cancel, remove");
  const dump = fs.mkdtempSync(path.join(out, "dump-"));
  const s = await server({}, dump);
  const context = await browser.newContext();
  const page = await open(context, base(s));
  check(await page.evaluate(() => crossOriginIsolated), "the page is cross-origin isolated");
  for (const b of await page.$$("button")) check(await b.$("svg"), `button "${(await b.textContent()).trim()}" has an icon`);

  // cancel part way: nothing is left
  await page.setInputFiles("#file", SONG);
  await page.waitForFunction(() => /Splitting on .*\d+%/.test(document.getElementById("status").textContent) && document.getElementById("progress").value > 0.05, null, { timeout: 600_000 });
  await page.click("#cancel");
  await page.waitForTimeout(3000);
  check((await page.textContent("#status")) === "Split cancelled.", "cancel stops the split");
  check((await folders(page)).length === 0, "a cancelled split leaves nothing in storage");
  check(await page.isHidden("#player"), "and no player");

  // the whole song; the page stays responsive (the longest gap between two frames)
  await page.evaluate(() => {
    window.__gap = 0;
    let last = performance.now();
    const tick = (t) => {
      window.__gap = Math.max(window.__gap, t - last);
      last = t;
      if (!document.body.dataset.from) requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
  const seen = [];
  const watch = setInterval(async () => seen.push(await page.evaluate(() => document.getElementById("progress").value).catch(() => 0)), 1000);
  const line = await choose(page, SONG);
  clearInterval(watch);
  console.log(`     ${line}`);
  const meta = await metaOf(page, path.basename(SONG));
  console.log(`     ${JSON.stringify(meta)}`);
  check(meta && meta.decoder === "radiance-web", "FLAC is read by radiance-web, a piece at a time");
  check(meta.provider === "wasm" && meta.threads === THREADS, `WASM with ${THREADS} threads here`);
  check(new Set(seen.filter((v) => v > 0 && v < 1)).size > 5, "progress moves as it goes");
  const gap = await page.evaluate(() => window.__gap);
  check(gap < 500, `the page stays responsive (longest frame gap ${gap.toFixed(0)} ms)`);

  // the parts against the desktop's (the pass mark, set before measuring: 40 dB over the song,
  // 30 dB in every second that isn't near silence)
  for (const part of ["vocals", "music"]) {
    await page.evaluate(async ([key, part]) => {
      const { saved } = await import("./store.js");
      await fetch(`/__dump/${part}.pcm`, { method: "PUT", body: (await saved(key))[part] });
    }, [meta.key, part]);
    const mine = new Int16Array(new Uint8Array(fs.readFileSync(path.join(dump, `${part}.pcm`))).buffer);
    const theirs = new Float32Array(new Uint8Array(fs.readFileSync(path.join(DESKTOP, `${part}.f32`))).buffer);
    check(mine.length === theirs.length, `${part}: as long as the desktop's (${mine.length / 2} samples)`);
    const d = closeness(theirs, mine);
    check(d.db >= 40 && d.worst >= 30, `${part}: ${d.db.toFixed(1)} dB from the desktop's, worst second ${d.worst.toFixed(1)} dB`);
  }

  // play, switch voices, sliders, seek
  await page.evaluate(() => {
    const seek = document.getElementById("seek");
    seek.value = 60 * 44100;
    seek.dispatchEvent(new Event("change"));
  });
  await page.click("#play");
  await page.waitForTimeout(2500);
  const a = Number(await page.inputValue("#seek"));
  await page.waitForTimeout(2000);
  const b = Number(await page.inputValue("#seek"));
  check(b - a > 1.5 * 44100 && b - a < 2.6 * 44100, `plays, in real time (${((b - a) / 44100).toFixed(2)} s in 2 s) from the seek at 60 s (${(a / 44100).toFixed(1)} s)`);
  // a stretch of 4 s where both parts are loud all the way through, so each can be told apart
  const spot = await page.evaluate(async (key) => {
    const { saved } = await import("./store.js");
    const song = await saved(key);
    const loud = async (f) => {
      const v = new Int16Array(await f.arrayBuffer());
      return Array.from({ length: Math.floor(v.length / 8820) }, (_, w) => {
        let e = 0;
        for (let i = w * 8820; i < (w + 1) * 8820; i++) e += (v[i] / 32767) ** 2;
        return Math.sqrt(e / 8820);
      });
    };
    const [m, v] = [await loud(song.music), await loud(song.vocals)];
    let best = [0, 0];
    for (let s = 0; s + 40 < m.length; s++) {
      const least = Math.min(...m.slice(s, s + 40), ...v.slice(s, s + 40));
      if (least > best[1]) best = [s / 10, least];
    }
    return { at: best[0], least: best[1] };
  }, meta.key);
  console.log(`     listening at ${spot.at} s (both parts at least ${spot.least.toFixed(3)} rms)`);
  const hear = async (what, want) => {
    await page.evaluate((s) => {
      const seek = document.getElementById("seek");
      seek.value = s * 44100;
      seek.dispatchEvent(new Event("change"));
    }, spot.at);
    await page.waitForTimeout(500);
    const h = await listen(page, meta.key);
    console.log(`     ${what}: ${JSON.stringify(h, (k, v) => (typeof v === "number" ? +v.toFixed(3) : v))}`);
    check(h.rms > 0.005 && h[want] > 0.97 && ["music", "vocals", "both"].every((k) => k === want || h[k] < h[want] - 0.005), `${what}: what is heard is the ${want === "both" ? "two parts together" : `${want} part`}`);
    check(h.at > spot.at && h.at < spot.at + 4, `${what}: the position follows the seek (${h.at.toFixed(1)} s)`);
  };
  await hear("Song", "both");
  await page.click('[data-voice="novocals"]');
  check((await page.inputValue("#vocals")) === "0" && (await page.inputValue("#music")) === "100", "No vocals sets the sliders");
  await hear("No vocals", "music");
  await page.click('[data-voice="vocals"]');
  await hear("Vocals only", "vocals");
  await page.fill("#vocals", "0");
  await page.fill("#music", "60");
  await hear("sliders: music 60, vocals 0", "music");
  await page.click('[data-voice="song"]');
  await hear("Song again", "both");
  await page.click("#play");
  await page.waitForTimeout(500);
  const p1 = await page.inputValue("#seek");
  await page.waitForTimeout(800);
  check(p1 === (await page.inputValue("#seek")), "Pause holds the place");
  await page.screenshot({ path: path.join(out, "player-laptop.png"), fullPage: true });
  await page.setViewportSize({ width: 390, height: 844 });
  await page.screenshot({ path: path.join(out, "player-phone.png"), fullPage: true });

  // reload: from storage, no models fetched
  await page.reload();
  await page.waitForSelector("body[data-ready]");
  page.asked.length = 0;
  const again = await choose(page, SONG, 30_000);
  check(again.startsWith("Opened from this browser's storage"), "the same file opens from storage after a reload");
  check(!page.asked.some((r) => r.url.includes("/models/") || r.url.includes("/vendor/")), "without the models or the runtime");
  await page.click("#play");
  await page.waitForTimeout(1500);
  check(Number(await page.inputValue("#seek")) > 44100 * 0.8, "and plays");

  check(page.asked.every((r) => r.url.startsWith(base(s)) || r.url.startsWith("blob:")), "every request is for the page's own files");
  check(!page.asked.some((r) => r.method !== "GET" && !r.url.includes("/__dump/")), "nothing is sent anywhere");

  await page.click("#forget");
  await page.waitForFunction(() => document.getElementById("status").textContent === "Removed from this browser.");
  check((await folders(page)).length === 0, "Remove from this browser removes it");
  check(page.errors.length === 0, `no errors on the page ${JSON.stringify(page.errors)}`);
  await context.close();
  s.close();
  fs.rmSync(dump, { recursive: true });
}

async function formats(browser) {
  console.log("formats: each kind of file, what can't be read, and a page without isolation (one thread)");
  const s = await server({ headers: () => ({}) });
  const context = await browser.newContext();
  const page = await open(context, base(s));
  check(!(await page.evaluate(() => crossOriginIsolated)), "no COOP/COEP: not isolated");
  for (const [name, decoder] of [["clip.wav", "browser"], ["clip.mp3", "browser"], ["clip.m4a", "radiance-web"], ["clip.opus", "browser"], ["clip.ogg", "radiance-web"], ["hi.flac", "browser"]]) {
    const line = await choose(page, clip(name));
    const meta = await metaOf(page, name);
    check(meta?.decoder === decoder && meta.threads === 1 && Math.abs(meta.frames / 44100 - 20) < 0.2, `${name}: split by one thread, read by ${decoder} (${(meta?.frames / 44100).toFixed(2)} s) ${meta ? "" : line}`);
  }
  for (const [name, say] of [["bad.mp3", "This browser can't read that file."], ["short.wav", "The song is shorter than a second."]]) {
    const before = (await folders(page)).length;
    const line = await choose(page, clip(name));
    check(line === say && (await folders(page)).length === before, `${name}: "${line}", nothing kept`);
  }
  await context.close();
  s.close();
}

// Ads and threads on one page (Chromium only): the page that holds the ads has no isolation
// headers; the split's page sits in a same-origin frame with Document-Isolation-Policy.
async function isolation(browser) {
  console.log("isolation: a plain host page with a cross-origin frame, the split isolated inside it");
  const other = await server({ headers: () => ({}), extra: (url, res) => url.pathname === "/ad.html" && (res.writeHead(200, { "Content-Type": "text/html" }), res.end("<p id=ad>a stand-in for an ad</p>"), true) });
  const s = await server({
    headers: (p) => (p === "/host.html" ? {} : { "Document-Isolation-Policy": "isolate-and-credentialless" }),
    extra: (url, res) => url.pathname === "/host.html" && (res.writeHead(200, { "Content-Type": "text/html" }), res.end(`<iframe id=ad src="${base(other)}/ad.html"></iframe><iframe id=app src="/index.html" width=800 height=600></iframe>`), true),
  });
  const context = await browser.newContext();
  const page = await context.newPage();
  await page.goto(`${base(s)}/host.html`);
  const app = await (await page.waitForSelector("#app")).contentFrame();
  await app.waitForSelector("body[data-ready]");
  const ad = await (await page.$("#ad")).contentFrame();
  check((await ad.textContent("#ad")).includes("stand-in"), "the cross-origin frame (no headers of its own) loads in the host page");
  check(!(await page.evaluate(() => crossOriginIsolated)), "the host page is not isolated");
  check(await app.evaluate(() => crossOriginIsolated), "the split's frame is");
  await app.setInputFiles("#file", clip("clip.wav"));
  await app.waitForSelector("body[data-from]", { state: "attached", timeout: 600_000 });
  const meta = await metaOf(app, "clip.wav");
  check(meta.threads === THREADS, `and splits there on ${meta.threads} threads`);
  await context.close();
  s.close();
  other.close();
}

const browser = await launch();
let code = 0;
try {
  console.log(`Chromium ${browser.version()}`);
  for (const [name, run] of Object.entries({ main, formats, isolation })) if (!ONLY || ONLY === name) await run(browser);
  console.log(`${checks} checks passed`);
} catch (e) {
  console.log(e.message);
  code = 1;
} finally {
  await browser.close();
}
process.exit(code);
