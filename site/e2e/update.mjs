// An update reaches a returning visitor whole, never a mix of two builds: build A is visited, then B
// replaces it (A's sw.js held back a while, as on the first visit after a deploy), then B's sw.js.
// Both are copies of site/dist with marks in the fixed-name files, stamped by sw.mjs.
//   CHROME=... node site/e2e/update.mjs                 (served from a temporary folder)
//   HOST=<address>/ DIR=<the folder it serves> CHROME=... node site/e2e/update.mjs      (e.g. Apache)
// OLD=<a finished build> visits that one first, with its own sw.js (the build that is live now).
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { serve, root } from "../serve.mjs";
import { base, launch } from "./lib.mjs";

const { OLD, HOST } = process.env;
let checks = 0;
const check = (ok, what) => {
  if (!ok) throw new Error(`FAIL: ${what}`);
  checks++;
  console.log(`  ok  ${what}`);
};

const work = fs.mkdtempSync(path.join(os.tmpdir(), "update-"));
const dist = path.join(root, "dist");
/** A copy of the build, `change`d, with its service worker made again. */
function variant(name, change) {
  const dir = path.join(work, name);
  fs.cpSync(dist, dir, { recursive: true });
  change(dir);
  execFileSync(process.execPath, [path.join(root, "sw.mjs"), dir]);
  return dir;
}
const add = (dir, f, data) => fs.appendFileSync(path.join(dir, f), data);
// the fixed names the page and the splitter load
const FIXED = ["", "about/", "engine/split.html", "engine/split.js", "engine/split-worker.js", "engine/sing-worker.js", "engine/app-worklet.js", "engine/pkg/radiance_web.js", "engine/pkg/radiance_web_bg.wasm", "icon.svg"];
const fileOf = (f) => (f === "" || f.endsWith("/") ? f + "index.html" : f);
const WASM = "engine/pkg/radiance_web_bg.wasm";

// (a file only A has, under a hashed name: a tab still open on A may ask for it)
const a = OLD ?? variant("a", (d) => fs.writeFileSync(path.join(d, "assets/only-a.js"), "// A\n"));
const b = variant("b", (d) => {
  for (const f of FIXED.map(fileOf).filter((f) => f.endsWith(".js"))) add(d, f, "\n// build B\n");
  for (const f of FIXED.map(fileOf).filter((f) => f.endsWith(".html") || f.endsWith(".svg"))) add(d, f, "<!-- build B -->\n");
  add(d, WASM, Buffer.from([0, 2, 1, 98])); // (a custom section named "b": still a module)
});

const serving = process.env.DIR ?? path.join(work, "served");
const put = (from) => {
  fs.mkdirSync(serving, { recursive: true });
  for (const f of fs.readdirSync(serving)) fs.rmSync(path.join(serving, f), { recursive: true, force: true });
  fs.cpSync(from, serving, { recursive: true });
};
put(a);
const PREFIX = "/music/";
const server = HOST ? null : await serve({ dir: serving, prefix: PREFIX, headers: (p) => (p.startsWith(PREFIX + "engine/") ? { "Document-Isolation-Policy": "isolate-and-credentialless" } : {}) });
const url = server ? base(server) + PREFIX : HOST;

const sha = (data) => createHash("sha256").update(data).digest("hex").slice(0, 16);
const of = (dir, f) => sha(fs.readFileSync(path.join(dir, fileOf(f))));
const browser = await launch();
const context = await browser.newContext({ reducedMotion: "reduce" });
const page = await context.newPage();
const errors = [];
page.on("pageerror", (e) => errors.push(e.message));
page.setDefaultTimeout(60_000);

/** What the page gets for `files`, by their sha256. */
const got = (files) =>
  page.evaluate(async (files) => {
    const out = {};
    for (const f of files) {
      const hash = await crypto.subtle.digest("SHA-256", await (await fetch(f || "./")).arrayBuffer());
      out[f] = [...new Uint8Array(hash)].map((v) => v.toString(16).padStart(2, "0")).join("").slice(0, 16);
    }
    return out;
  }, files);
/** Loads the app; the build every fixed-name file is from, the page and its core as loaded included. */
async function load(what) {
  const loaded = [];
  const hear = (r) => (r.url() === url || r.url() === url + WASM) && loaded.push(r.body().then((body) => [r.url().slice(url.length), sha(body)]));
  page.on("response", hear);
  await page.goto(url);
  await page.waitForSelector("body[data-ready]");
  page.off("response", hear);
  const all = [...(await Promise.all(loaded)), ...Object.entries(await got(FIXED))];
  if (loaded.length < 2) throw new Error(`FAIL: ${what}: the page and its core weren't seen loading`);
  const from = (dir) => all.filter(([f, h]) => of(dir, f) === h).length;
  const [inA, inB] = [from(a), from(b)];
  const builds = inB === all.length ? "B" : inA === all.length ? "A" : "mix";
  if (builds === "mix") console.log(`      ${what}: ${all.filter(([f, h]) => of(b, f) !== h).map(([f]) => f || "./").join(" ")} not from B`);
  return builds;
}
const controlled = () => page.waitForFunction(() => navigator.serviceWorker.controller && navigator.serviceWorker.ready);
/** Waits for the worker of the build now served to take over. */
const takeOver = () =>
  page.evaluate(async () => {
    const changed = new Promise((done) => navigator.serviceWorker.addEventListener("controllerchange", done, { once: true }));
    await (await navigator.serviceWorker.ready).update();
    await changed;
  });
const offline = async (on) => context.setOffline(on);

try {
  console.log(`update${OLD ? " from " + OLD : ""}`);
  await page.goto(url);
  await page.waitForSelector("body[data-ready]");
  await page.evaluate(() => navigator.serviceWorker.ready);
  await controlled();
  check((await load("first visit")) === "A", "a visit to A: all A, and kept");

  put(b);
  if (!OLD) {
    // the worker of A still in charge, the host already on B
    fs.copyFileSync(path.join(a, "sw.js"), path.join(serving, "sw.js"));
    check((await load("A's worker, B on the host")) === "B", "B deployed, A's worker still in charge: all B");
    await offline(true);
    check((await load("A's worker, offline")) === "A", "and offline at that moment: A, whole");
    await offline(false);
    fs.copyFileSync(path.join(b, "sw.js"), path.join(serving, "sw.js"));
  }
  // (with OLD, the live worker answers until the new one is in: the visit after that is what's asked)
  await page.goto(url);
  await page.waitForSelector("body[data-ready]");
  const version = /const VERSION = "([0-9a-f]+)"/.exec(fs.readFileSync(path.join(b, "sw.js"), "utf8"))[1];
  if (!(await page.evaluate((v) => caches.has(`app-${v}`), version))) await takeOver().catch(() => {});
  // (polled here: waitForFunction takes an async predicate's promise for a yes)
  for (const until = Date.now() + 60_000; ; await page.waitForTimeout(250)) {
    const ready = await page.evaluate(async (v) => {
      const r = await navigator.serviceWorker.getRegistration();
      return (await caches.has(`app-${v}`)) && r.active?.state === "activated" && !r.installing && !r.waiting;
    }, version);
    if (ready) break;
    if (Date.now() > until) throw new Error("FAIL: the new worker didn't take over");
  }
  check((await load("after B's worker")) === "B", "with B's worker: all B");
  await offline(true);
  check((await load("B's worker, offline")) === "B", "offline: all B (the version before is still kept, and isn't preferred)");
  await offline(false);

  const stale = await page.evaluate(async (v) => {
    const out = [];
    const cache = await caches.open(`app-${v}`);
    for (const r of await cache.keys()) {
      const hash = await crypto.subtle.digest("SHA-256", await (await cache.match(r)).arrayBuffer());
      out.push([r.url, [...new Uint8Array(hash)].map((x) => x.toString(16).padStart(2, "0")).join("").slice(0, 16)]);
    }
    return out;
  }, version);
  const wrong = stale.filter(([u, h]) => !u.includes("?") && of(b, u.slice(url.length)) !== h).map(([u]) => u.slice(url.length));
  check(wrong.length === 0, `all ${stale.length} files B's worker keeps are B's ${wrong.join(" ")}`);
  if (!OLD) check((await page.evaluate(async () => (await fetch("assets/only-a.js")).text())) === "// A\n", "a tab still open on A gets A's hashed file, kept one round");
  check(errors.length === 0, `no errors in the page ${errors.slice(0, 3).join(" | ")}`);
  console.log(`${checks} checks passed`);
} catch (e) {
  console.error(e.message);
  console.error("errors:", errors.slice(0, 10));
  process.exitCode = 1;
} finally {
  await browser.close();
  server?.close();
  fs.rmSync(work, { recursive: true, force: true });
}
