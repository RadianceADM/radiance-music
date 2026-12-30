// The free songs end to end in headless Chromium, on ribs02 (after site/build.sh with the models, and
// e2e/songs.sh): the catalogue (allowed licences, every field, the files' sha256), then a visitor with
// nothing: play, like, playlist, queue, split, Sing, lyrics, offline, a song that can't be fetched, a
// full storage, credits, axe on the new screens, and every request on our own address. Sing runs on
// Chromium's fake microphone: no real mic is opened, nothing is played out loud.
//   CHROME=/path/to/chrome-headless-shell SONGS=dir node site/e2e/free.mjs
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";
import AxeBuilder from "@axe-core/playwright";
import { chromium } from "playwright-core";
import { serve, root } from "../serve.mjs";
import { args, base } from "./lib.mjs";

const { SONGS } = process.env;
let checks = 0;
const check = (ok, what) => {
  if (!ok) throw new Error(`FAIL: ${what}`);
  checks++;
  console.log(`  ok  ${what}`);
};

console.log("the catalogue");
const { songs } = JSON.parse(fs.readFileSync(path.join(root, "app/src/free/catalog.json"), "utf8"));
const allowed = /^https:\/\/creativecommons\.org\/(publicdomain\/(zero|mark)\/1\.0|licenses\/by\/[1-4]\.\d)\/$/;
check(songs.length >= 20 && songs.every((s) => allowed.test(s.licenceUrl)), `${songs.length} songs, all CC0, public domain or CC BY`);
check(songs.every((s) => Object.values(s).every(Boolean)), "every field filled");
const sha = (f) => createHash("sha256").update(fs.readFileSync(f)).digest("hex");
const built = path.join(root, "dist/free");
check(songs.every((s) => sha(path.join(built, s.file)) === s.sha256), "every built file's sha256 is the catalogue's");
check(fs.readdirSync(built).length === songs.length, "no other file among them");
const total = songs.reduce((n, s) => n + fs.statSync(path.join(built, s.file)).size, 0);
check(total <= 100e6, `${(total / 1e6).toFixed(1)} MB in all`);
const sw = fs.readFileSync(path.join(root, "dist/sw.js"), "utf8");
check(!/free\/[a-z0-9-]+\.mp3/.test(sw), "the service worker doesn't fetch them at install");

const PREFIX = "/music/";
let broken = "";
// HOST: an already running host of site/dist (its own headers); the failing song is then faked here
const server = process.env.HOST ? null : await serve({
  dir: path.join(root, "dist"),
  prefix: PREFIX,
  headers: (p) => (p.startsWith(PREFIX + "engine/") ? { "Document-Isolation-Policy": "isolate-and-credentialless" } : {}),
  extra(url, res) {
    if (!broken || url.pathname !== `${PREFIX}free/${broken}`) return false;
    res.writeHead(500);
    res.end();
    return true;
  },
});
const url = server ? base(server) + PREFIX : process.env.HOST;
const origin = new URL(url).origin;
const mic = path.join(SONGS, "mic.wav");
const browser = await chromium.launch({ executablePath: process.env.CHROME, args: [...args, "--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream", ...(fs.existsSync(mic) ? [`--use-file-for-fake-audio-capture=${mic}`] : [])] });
const errors = [];
const asked = [];

async function visit(width = 1440, height = 900, extra = {}) {
  const context = await browser.newContext({ viewport: { width, height }, reducedMotion: "reduce", permissions: ["microphone"], ...extra });
  context.on("request", (r) => asked.push(r.url()));
  // a full storage, and an output slow enough for Sing to say so, when the test asks
  await context.addInitScript(() => {
    const put = IDBObjectStore.prototype.put;
    IDBObjectStore.prototype.put = function (...a) {
      if (window.__full && this.name === "files") throw new DOMException("full", "QuotaExceededError");
      return put.apply(this, a);
    };
    Object.defineProperty(AudioContext.prototype, "outputLatency", { configurable: true, get: () => 0.08 });
  });
  if (!server) await context.route(url + "free/*", (route) => (broken && route.request().url() === url + "free/" + broken ? route.fulfill({ status: 500 }) : route.continue()));
  const page = await context.newPage();
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (m) => m.type() === "error" && !/Failed to load resource/.test(m.text()) && errors.push(m.text()));
  page.setDefaultTimeout(30_000);
  await page.goto(url);
  await page.waitForSelector("body[data-ready]");
  return { context, page, main: page.locator("main") };
}
const fetched = () => asked.filter((u) => u.includes("/free/") && u.endsWith(".mp3")).map((u) => u.split("/free/")[1]);
const axe = async (page, what) => {
  const r = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21aa"]).analyze();
  const bad = r.violations.map((v) => `${v.id} (${v.nodes.length}): ${v.nodes.slice(0, 3).map((n) => n.target.join(" ")).join(" | ")}`);
  check(bad.length === 0, `axe: ${what}${bad.length ? "\n      " + bad.join("\n      ") : ""}`);
};
const jsOf = async (page) => {
  const names = await page.evaluate(() => performance.getEntriesByType("resource").map((e) => e.name).filter((n) => /\/assets\/.*\.js$/.test(n)).map((n) => n.split("/assets/")[1]));
  const html = fs.readFileSync(path.join(root, "dist/index.html"), "utf8");
  const all = new Set([...[...html.matchAll(/(?:src|href)="\.\/assets\/([^"]+\.js)"/g)].map((m) => m[1]), ...names]);
  return [...all].reduce((n, f) => n + zlib.gzipSync(fs.readFileSync(path.join(root, "dist/assets", f))).length, 0) / 1024;
};
const playing = (page, from = "0:02") => page.waitForFunction((from) => document.querySelector(".playbar .seek .num").textContent >= from, from);
const bar = (page) => page.locator(".playbar .bar-song .row-title").textContent();
const [first, second, third, fourth] = songs;
let page, main, context;

try {
  console.log("a visitor with nothing");
  ({ context, page, main } = await visit());
  const shelf = main.getByRole("region", { name: "Free songs" });
  check((await shelf.locator(".card").count()) === 8, "Home shows a shelf of 8 free songs");
  check((await shelf.getByRole("link", { name: `CC BY 4.0 licence of “${first.title}”` }).getAttribute("href")) === first.licenceUrl, "each with its artist and licence link");
  await page.waitForLoadState("networkidle");
  check(fetched().length === 0, "no song is fetched before a press");
  const empty = await jsOf(page);
  check(empty <= 130, `first visit, the shelf included: ${empty.toFixed(1)} KB of JavaScript, gzipped`);
  await axe(page, "empty Home with the shelf");

  await shelf.getByRole("button", { name: new RegExp(`^${first.title}`) }).click();
  await playing(page);
  check((await bar(page)) === first.title, "a press plays it");
  check(fetched().join() === first.file, `only that song was fetched: ${fetched()}`);
  check((await page.locator(".playbar").getByRole("link", { name: `CC BY 4.0 licence of “${first.title}”` }).count()) === 1, "its licence is beside the controls");
  await page.locator(".playbar").getByRole("button", { name: "Pause" }).click();
  await main.getByRole("region", { name: "Recently played" }).waitFor();
  check(true, "played, it's part of the library");

  console.log("like, playlist, queue");
  await page.locator(".sidebar nav").getByRole("link", { name: "Free songs" }).click();
  await main.getByRole("heading", { level: 1, name: "Free songs" }).waitFor();
  check((await main.locator(".free-list li").count()) === songs.length, `the page lists all ${songs.length}`);
  await axe(page, "Free songs");
  await main.getByRole("button", { name: `Like: ${second.title}` }).click();
  const menu = (title) => main.getByRole("button", { name: `More for “${title}”` }).click();
  await menu(third.title);
  await page.getByRole("menuitem", { name: "Add to Queue" }).click();
  await menu(third.title);
  await page.getByRole("menuitem", { name: "Add to Playlist" }).hover();
  await page.getByRole("menuitem", { name: /New/ }).click();
  await page.fill("#name", "Mine");
  await page.getByRole("button", { name: "Create" }).click();
  await main.getByRole("heading", { name: "Mine" }).waitFor();
  check((await main.locator(".row .row-title").allTextContents()).join() === third.title, "a new playlist holds it");
  await page.locator(".sidebar nav").getByRole("link", { name: "Liked Songs" }).click();
  await main.locator(".row .row-title", { hasText: second.title }).waitFor();
  check(true, "liked, it's on Liked Songs");
  check(fetched().join() === first.file, "liking and listing fetch nothing");

  console.log("lyrics, split, Sing");
  await page.locator(".playbar .bar-song").click();
  await main.getByText("No lyrics for this song.").waitFor();
  check((await main.locator(".np-credit").textContent()).includes(first.artist), "Now Playing credits the artist and licence; no lyrics are bundled");
  await axe(page, "Now Playing, a free song");
  await main.getByRole("button", { name: "Edit Lyrics…" }).click();
  const editor = page.getByRole("dialog");
  await editor.getByRole("button", { name: "Add Line" }).click();
  await page.keyboard.type("my own line");
  await editor.getByRole("button", { name: "Save", exact: true }).click();
  await main.getByText("my own line").first().waitFor();
  check(true, "the lyrics editor works on it");

  await page.locator(".playbar").getByRole("button", { name: /^Sing/ }).click();
  await main.getByRole("button", { name: "Headphones" }).click();
  await page.getByRole("button", { name: "Download and split" }).click();
  await page.waitForFunction(() => document.documentElement.dataset.mic === "on", null, { timeout: 600_000 });
  check(true, "split in the browser, then Sing on the fake mic");
  await main.getByText("Your voice comes back a little late in a browser.").waitFor();
  check((await main.getByText("Direct Monitor").count()) === 0, "late output, in a browser's words: nothing about an interface");
  await axe(page, "Sing, late output");
  await main.getByRole("button", { name: "Turn Hear Myself Off" }).click();
  await page.getByText("Hear Myself is off. Your voice still goes into recordings.").waitFor();
  check((await page.locator(".sing-bar").getByRole("button", { name: "Hear Myself" }).getAttribute("aria-pressed")) === "false", "the button turns Hear Myself off");
  await main.getByRole("button", { name: "Done Singing" }).click();
  await main.locator(".np-credit").waitFor();
  const full = await jsOf(page);

  console.log("offline");
  await page.locator(".sidebar nav").getByRole("link", { name: "Free songs" }).click();
  await main.getByRole("button", { name: `Keep “${second.title}” offline` }).click();
  await main.locator(".free-list li").nth(1).getByText("Kept on this device").waitFor();
  check(fetched().includes(second.file), "Keep offline fetches it without playing");
  await page.evaluate(() => navigator.serviceWorker.ready);
  await context.setOffline(true);
  await page.reload();
  await page.waitForSelector("body[data-ready]");
  await main.getByText("only the songs kept on this device play").waitFor();
  await main.locator(".free-list li").nth(1).locator(".row-main").click();
  await page.waitForFunction((t) => document.querySelector(".playbar .bar-song .row-title")?.textContent === t, second.title);
  await playing(page);
  check(true, "offline: a kept song plays");
  await page.locator(".playbar").getByRole("button", { name: "Pause" }).click();
  await main.locator(".free-list li").nth(3).locator(".row-main").click();
  await page.getByText("You're offline and this free song isn't kept on this device yet.").first().waitFor();
  check(!(await page.locator(".playbar").getByRole("button", { name: "Pause" }).count()), "offline: one not kept says so, and nothing plays");
  await axe(page, "Free songs, offline");
  await context.setOffline(false);

  console.log("can't be fetched, no room, removed");
  broken = fourth.file;
  await main.locator(".free-list li").nth(3).locator(".row-main").click();
  await page.getByText("It couldn't be fetched. Check your connection and try again.").first().waitFor();
  check(true, "a song that can't be fetched says so");
  broken = "";
  await page.locator(".playbar").getByRole("button", { name: "Play", exact: true }).click();
  await playing(page);
  check((await bar(page)) === fourth.title, "Play tries again");
  await page.evaluate(() => (window.__full = true));
  await main.locator(".free-list li").nth(4).locator(".row-main").click();
  await page.getByText("This browser's storage is full: the song plays, but it isn't kept for offline.").first().waitFor();
  await page.waitForFunction((t) => document.querySelector(".playbar .bar-song .row-title")?.textContent === t, songs[4].title);
  await playing(page);
  check((await main.locator(".free-list li").nth(4).getByRole("button", { name: /offline$/ }).count()) === 1, "storage full: it plays and isn't marked kept");
  await page.evaluate(() => (window.__full = false));
  await menu(second.title);
  await page.getByRole("menuitem", { name: "Remove from library" }).click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Remove" }).click();
  await main.getByRole("button", { name: `Keep “${second.title}” offline` }).waitFor();
  check((await main.locator(".free-list li").count()) === songs.length, "removed from the library, it stays on the shelf");

  console.log("credits");
  await main.getByRole("link", { name: "Credits" }).click();
  await main.getByRole("heading", { level: 1, name: "Credits" }).waitFor();
  const items = main.locator(".credit-list li");
  check((await items.count()) === songs.length, "Credits lists every song");
  const links = await items.evaluateAll((l) => l.map((li) => [...li.querySelectorAll("a")].map((a) => a.href)));
  check(links.every((l, i) => l[0] === songs[i].licenceUrl && l[1] === songs[i].source), "each with its licence and source links");
  check((await items.first().textContent()).includes("Converted to MP3"), "and what was changed");
  await axe(page, "Credits");

  console.log("a visitor with songs, and a phone");
  await page.locator(".sidebar nav").getByRole("link", { name: "Home" }).click();
  await page.reload();
  await page.waitForSelector("body[data-ready]");
  await main.getByRole("region", { name: "Recently played" }).waitFor();
  await page.waitForLoadState("networkidle");
  const home = await jsOf(page);
  check(true, `Home with songs: ${home.toFixed(1)} KB of JavaScript, gzipped (after Sing, in one visit: ${full.toFixed(1)} KB)`);
  await axe(page, "Home with songs and the shelf");
  await context.close();

  ({ context, page, main } = await visit(390, 844, { hasTouch: true, isMobile: true }));
  await page.goto(url + "#/free");
  await main.locator(".free-list li").first().waitFor();
  check(await main.locator(".free-credit .licence").first().isVisible(), "on a phone each song's licence shows");
  await axe(page, "Free songs on a phone");
  await main.locator(".free-list li").first().locator(".row-main").click();
  check(await page.locator(".mini .licence").isVisible(), "and in the mini player");

  const foreign = asked.filter((u) => !u.startsWith(origin + "/") && !/^(blob|data):/.test(u));
  check(foreign.length === 0, `every one of ${asked.length} requests stayed on our own address ${foreign.slice(0, 3).join(" ")}`);
  check(errors.length === 0, `no errors in the console ${errors.slice(0, 5).join(" | ")}`);
  console.log(`${checks} checks passed`);
} catch (e) {
  console.error(e.message);
  console.error("console:", errors.slice(0, 10));
  await page?.screenshot({ path: path.join(root, "e2e/out/fail.png") }).catch(() => {});
  process.exitCode = 1;
} finally {
  await browser.close();
  server?.close();
}
