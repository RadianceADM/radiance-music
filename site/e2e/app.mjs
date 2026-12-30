// The app end to end in headless Chromium, on ribs02 (after site/build.sh, with the models in
// site/models/): add → play → split → voices → like → playlist → reload → offline → remove, an axe
// pass, 5,000 songs, and every request on our own address. The songs are made by e2e/songs.sh.
//   CHROME=/path/to/chrome-headless-shell SONGS=dir node site/e2e/app.mjs
import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";
import AxeBuilder from "@axe-core/playwright";
import { serve, root } from "../serve.mjs";
import { base, launch } from "./lib.mjs";

const { SONGS } = process.env;
const song = (n) => path.join(SONGS, n);
let checks = 0;
const check = (ok, what) => {
  if (!ok) throw new Error(`FAIL: ${what}`);
  checks++;
  console.log(`  ok  ${what}`);
};

// below a base path, as it would be in a folder of a site; only engine/ is isolated
const PREFIX = "/music/";
// HOST: an already running host of site/dist under /music/ (its own headers: host/htaccess on Apache)
const server = process.env.HOST ? null : await serve({ dir: path.join(root, "dist"), prefix: PREFIX, headers: (p) => (p.startsWith(PREFIX + "engine/") ? { "Document-Isolation-Policy": "isolate-and-credentialless" } : {}) });
const url = server ? base(server) + PREFIX : process.env.HOST;
const origin = new URL(url).origin;
const browser = await launch();
const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, reducedMotion: "reduce" });
const asked = [];
const errors = [];
context.on("request", (r) => asked.push(r.url()));
const page = await context.newPage();
page.on("pageerror", (e) => errors.push(e.message));
page.on("console", (m) => m.type() === "error" && errors.push(m.text()));
page.setDefaultTimeout(30_000);

const ready = () => page.waitForSelector("body[data-ready]");
const main = page.locator("main");
const nav = async (name) => {
  await page.locator(".sidebar nav").getByRole("link", { name, exact: true }).click();
  await main.getByRole("heading", { level: 1, name, exact: true }).waitFor({ state: "attached" });
};
const bar = () => page.locator(".playbar .bar-song .row-title").textContent();
const rows = () => main.locator(".row .row-title").allTextContents();
const menuFor = (title) => main.getByRole("button", { name: `More for “${title}”` }).first().click();
const pick = (name) => page.getByRole("menuitem", { name, exact: true }).click();
const heard = () => page.evaluate(() => document.documentElement.dataset.heard);
const time = () => page.locator(".playbar .seek .num").first().textContent();
const axe = async (what) => {
  const r = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21aa"]).analyze();
  const bad = r.violations.map((v) => `${v.id} (${v.nodes.length}): ${v.nodes.slice(0, 3).map((n) => n.target.join(" ")).join(" | ")}`);
  check(bad.length === 0, `axe: ${what}${bad.length ? "\n      " + bad.join("\n      ") : ""}`);
};

try {
  console.log("app");
  await page.goto(url);
  await ready();
  check(await main.getByRole("button", { name: "Add songs" }).isVisible(), "an empty library offers Add songs");
  check((await page.evaluate(() => crossOriginIsolated)) === false, "the page itself is not isolated");
  await axe("empty Home");
  check((await page.locator('meta[name="robots"]').getAttribute("content")) === "noindex", "while the site has no address the app says noindex");
  await page.waitForFunction(() => [...document.querySelectorAll(".free-art img")].slice(0, 2).every((i) => i.complete && i.naturalWidth === 512));
  check(true, "the free songs show their covers");

  const files = ["Amber Morning.mp3", "Amber Morning.lrc", "Blue Hour.mp3", "Cedar Road.flac", "Dawn Signal.m4a", "broken.mp3"].map(song);
  await page.setInputFiles("#add-files", files);
  await page.getByText("4 songs added").first().waitFor();
  check(await page.getByText("1 file couldn't be read by this browser").first().isVisible(), "4 songs added, the broken one is said");
  await page.setInputFiles("#add-files", [song("Blue Hour.mp3")]);
  await page.getByText("1 was already here").first().waitFor();
  check(true, "the same file again is one song");

  await nav("Search");
  check((await rows()).join() === "Amber Morning,Blue Hour,Cedar Road,Dawn Signal", `the tags name the songs, A to Z: ${await rows()}`);
  await page.fill("#search", "cedar");
  await page.waitForFunction(() => document.querySelectorAll("main .row").length === 1);
  check((await rows())[0] === "Cedar Road", "search finds it");
  await page.fill("#search", "zzzz");
  await main.getByText("Nothing in your library matches “zzzz”.").waitFor();
  check(true, "no results says so");
  await page.fill("#search", "");
  await axe("Search");

  await main.getByRole("button", { name: /^Amber Morning/ }).first().click();
  await page.waitForFunction(() => document.querySelector('.playbar .seek .num').textContent >= "0:02");
  check((await bar()) === "Amber Morning", "it plays, from its file");
  check(await page.evaluate(() => navigator.mediaSession.metadata?.title === "Amber Morning" && navigator.mediaSession.playbackState === "playing"), "the media keys know the song");

  // the budget: what a returning visitor's Home fetches before touching anything
  const back = await context.newPage();
  await back.goto(url);
  await back.waitForSelector("body[data-ready]");
  await back.waitForTimeout(1500);
  const loaded = () => back.evaluate(() => [...new Set(performance.getEntriesByType("resource").map((e) => e.name).filter((n) => /\/assets\/.*\.js$/.test(n)).map((n) => n.split("/assets/")[1]))]);
  const gz = (names) => names.reduce((n, f) => n + zlib.gzipSync(fs.readFileSync(path.join(root, "dist/assets", f))).length, 0) / 1024;
  const at0 = await loaded();
  check(gz(at0) <= 130, `returning with songs: ${gz(at0).toFixed(1)} KB of JavaScript on Home, gzipped (${at0.join(" ")})`);
  await back.mouse.move(700, 400);
  await back.mouse.move(720, 420);
  await back.locator(".sidebar .mixer-title").waitFor();
  await back.getByRole("slider", { name: "Volume" }).waitFor();
  console.log(`      after the first move: ${gz(await loaded()).toFixed(1)} KB`);
  await back.locator(".card", { hasText: "Blue Hour" }).first().click({ button: "right" });
  await back.getByRole("menuitem", { name: "Play Next" }).waitFor();
  check(true, "a card's menu opens");
  await back.close();

  // the keyboard only: the focus stays where it was when the controls become the SDK's
  const keys = await context.newPage();
  await keys.goto(url);
  await keys.waitForSelector("body[data-ready]");
  await keys.getByRole("button", { name: "Add songs" }).first().focus();
  await keys.getByRole("slider", { name: "Volume" }).waitFor();
  await keys.waitForTimeout(200);
  check((await keys.evaluate(() => document.activeElement?.getAttribute("aria-label"))) === "Add songs", "the focus stays on its button");
  await keys.close();

  // like, then the Liked page
  await main.getByRole("button", { name: "Like: Cedar Road" }).click();
  await nav("Liked Songs");
  check((await rows()).join() === "Cedar Road", "the liked song is on Liked Songs");
  await axe("Liked Songs");

  // a playlist: made from the sidebar, filled from a song's menu
  await page.locator(".sidebar").getByRole("button", { name: "New Playlist" }).click();
  await page.fill("#name", "Road trip");
  await page.getByRole("button", { name: "Create" }).click();
  await main.getByRole("heading", { name: "Road trip" }).waitFor();
  await nav("Search");
  for (const title of ["Dawn Signal", "Blue Hour"]) {
    await menuFor(title);
    await page.getByRole("menuitem", { name: "Add to Playlist" }).hover();
    await page.getByRole("menuitem", { name: "Road trip", exact: true }).click();
  }
  await page.locator(".sidebar nav").getByRole("link", { name: "Road trip" }).click();
  await page.waitForFunction(() => document.querySelectorAll("main .row").length === 2);
  check((await rows()).join() === "Dawn Signal,Blue Hour", "two songs in the playlist, in the order added");
  await main.locator("[data-grip]").nth(1).focus();
  await page.keyboard.press("ArrowUp");
  await page.waitForFunction(() => document.querySelector("main .row .row-title").textContent === "Blue Hour");
  check(true, "a song moves up with the arrow keys");
  await axe("a playlist");

  // the queue
  await nav("Search");
  await menuFor("Cedar Road");
  await pick("Play Next");
  await page.locator(".playbar").getByRole("button", { name: "Queue" }).click();
  const panel = page.locator(".panel, .sheet");
  await panel.getByRole("list", { name: "Queue" }).waitFor();
  check((await panel.getByRole("list", { name: "Queue" }).locator(".row-title").allTextContents()).slice(0, 2).join() === "Amber Morning,Cedar Road", "Play Next puts it after the song playing");
  await axe("the queue");
  await panel.getByRole("button", { name: "Close" }).click();

  // split, then the voices
  await page.locator(".sidebar .mixer-title").click();
  await page.locator(".sidebar").getByRole("button", { name: "Split this song" }).click();
  await page.getByRole("alertdialog").getByText("about 40 MB").waitFor();
  check(!asked.some((u) => u.endsWith(".onnx")), "the models are not fetched before the size is said and agreed");
  await page.getByRole("button", { name: "Download and split" }).click();
  await page.locator('.sidebar [data-voice="song"]').waitFor();
  await page.locator(".sidebar").getByRole("slider", { name: "Vocals" }).waitFor({ timeout: 600_000 });
  check(true, "split in the browser: the parts' sliders show");
  check((await heard()) !== "parts", "with both parts full, the file itself plays");
  const splitter = await page.evaluate(() => document.documentElement.dataset.splitter);
  check(splitter === "isolated", `the splitter's frame is isolated (threads): ${splitter}`);
  if ((await time()) >= "0:30") await page.keyboard.press("Tab");
  await page.locator('.sidebar [data-voice="novocals"]').click();
  await page.waitForFunction(() => document.documentElement.dataset.heard === "parts");
  check((await page.locator(".sidebar").getByRole("slider", { name: "Vocals" }).inputValue()) === "0", "No vocals: the parts play, Vocals at 0");
  await page.waitForFunction(() => /scaleX\(0\.[1-9]/.test(document.querySelector(".sidebar .meter span")?.style.transform ?? ""));
  check(true, "the Music meter moves: the parts are heard");
  await page.locator('.sidebar [data-voice="vocals"]').click();
  check((await page.locator(".sidebar").getByRole("slider", { name: "Music" }).inputValue()) === "0", "Vocals only: Music at 0");
  await page.locator(".sidebar").getByRole("slider", { name: "Reverb" }).press("End");
  await page.locator(".sidebar").getByRole("slider", { name: "Low cut" }).press("ArrowRight");
  check(true, "low cut and reverb move");
  await axe("the Mixer");
  await page.locator(".sidebar").getByRole("button", { name: /^Reset/ }).click();
  await page.waitForFunction(() => document.documentElement.dataset.heard === "file");
  check(true, "Reset: the song as it is");

  // the browser's decoder stops at 30 minutes (MP3, WAV); paused, so the queue stays where it is
  await page.locator(".playbar").getByRole("button", { name: "Pause" }).click();
  await page.setInputFiles("#add-files", [song("long.mp3")]);
  await page.getByText("1 song added").first().waitFor();
  await nav("Search");
  await menuFor("Thirty One Minutes");
  await page.getByRole("menuitem", { name: /Split/ }).click();
  await page.getByText("30 minutes at most").first().waitFor({ timeout: 120_000 });
  check(true, "splitting an MP3 over 30 minutes is refused, and said");
  await menuFor("Thirty One Minutes");
  await pick("Remove from library");
  await page.getByRole("alertdialog").getByRole("button", { name: "Remove" }).click();

  // (on a busy machine the queue may have moved on: Amber Morning again, for its lyrics)
  await nav("Search");
  await main.getByRole("button", { name: /^Amber Morning/ }).first().click();

  // Now Playing and its lyrics
  await page.locator(".playbar .bar-song").click();
  await main.locator(".lyrics .lyric").first().waitFor();
  await main.locator(".lyric", { hasText: "Second line" }).click();
  await page.waitForFunction(() => document.querySelector("main .lyric.now")?.textContent.includes("Second"));
  check(true, "the .lrc beside it lights as it's sung; a click goes to the line");
  check((await page.locator("[data-ad-slot]").count()) === 0, "no ad slot on Now Playing");
  await axe("Now Playing");

  // the collections
  for (const [name, has] of [["Albums", "Field Notes"], ["Artists", "Sine Waves"], ["Genres", "Folk"], ["History", "Amber Morning"]]) {
    await nav(name);
    await main.getByText(has).first().waitFor();
    await axe(name);
  }
  await nav("Home");
  await main.getByRole("region", { name: "Recently added" }).waitFor();
  await axe("Home");

  // where you left off, after a reload
  await main.getByRole("button", { name: /^Blue Hour/ }).first().click();
  await page.locator(".playbar").getByRole("slider", { name: "Seek" }).press("PageUp");
  await page.waitForTimeout(1500);
  await page.locator(".playbar").getByRole("button", { name: "Pause" }).click();
  await page.waitForTimeout(500);
  const [was, at] = [await bar(), await time()];
  await page.reload();
  await ready();
  check((await bar()) === was && (await time()) === at, `after a reload: ${was} at ${at}`);
  await page.locator(".playbar").getByRole("button", { name: "Play", exact: true }).click();
  await page.waitForFunction((at) => document.querySelector(".playbar .seek .num").textContent > at, at);
  check(true, "and it goes on from there");
  await page.locator(".playbar").getByRole("button", { name: "Pause" }).click();

  // offline: the app opens and the songs play
  await page.evaluate(() => navigator.serviceWorker.ready);
  await context.setOffline(true);
  await page.reload();
  await ready();
  await nav("Search");
  check((await rows()).length === 4, "offline: the app opens with the library");
  await main.getByRole("button", { name: /^Amber Morning/ }).first().click();
  await page.waitForFunction(() => document.querySelector(".playbar .seek .num").textContent >= "0:02");
  check(true, "offline: it plays");
  await page.locator('.sidebar .mixer-title').click();
  await page.locator('.sidebar [data-voice="novocals"]').click();
  await page.waitForFunction(() => document.documentElement.dataset.heard === "parts");
  check(true, "offline: the split parts play");
  await menuFor("Blue Hour");
  await page.getByRole("menuitem", { name: "Play Next" }).waitFor();
  await page.keyboard.press("Escape");
  // the next song was split ahead (a voice is picked); another one by its menu, all offline
  await main.locator('.row:has-text("Blue Hour") .split-mark').waitFor({ timeout: 600_000 });
  check(true, "offline: the next song is split ahead, the models kept");
  await menuFor("Dawn Signal");
  await page.getByRole("menuitem", { name: /Split/ }).click();
  await main.locator('.row:has-text("Dawn Signal") .split-mark').waitFor({ timeout: 600_000 });
  check(true, "offline: a song is split from its menu");
  await context.setOffline(false);

  // remove one, then everything
  await menuFor("Blue Hour");
  await pick("Remove from library");
  await page.getByRole("alertdialog").getByRole("button", { name: "Remove" }).click();
  await page.waitForFunction(() => document.querySelectorAll("main .row").length === 3);
  check(!(await rows()).includes("Blue Hour"), "one song removed");
  // a recording (Sing's own store): Remove everything takes it too
  const takes = (put) =>
    page.evaluate(async (put) => {
      const db = await new Promise((done) => (indexedDB.open("radiance-music").onsuccess = (e) => done(e.target.result)));
      const tx = db.transaction("takes", "readwrite");
      if (put) tx.objectStore("takes").add({ name: "a take.flac", at: 1, score: null, song: "x", blob: new Blob(["x"]) });
      const n = await new Promise((done) => (tx.objectStore("takes").count().onsuccess = (e) => done(e.target.result)));
      db.close();
      return n;
    }, put);
  check((await takes(true)) === 1, "there is a recording");
  await page.getByRole("button", { name: "Main menu" }).click();
  await pick("Storage");
  await axe("the storage dialog");
  await page.getByRole("button", { name: "Remove everything" }).click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Remove everything" }).click();
  await main.getByText("No songs yet.").waitFor();
  const left = await page.evaluate(async () => {
    const parts = await (await navigator.storage.getDirectory()).getDirectoryHandle("parts", { create: true });
    let n = 0;
    for await (const _ of parts.keys()) n++;
    return n;
  });
  check(left === 0, "everything removed, the split parts too");
  check((await takes(false)) === 0, "and the recordings");

  // 5,000 songs: only what's on screen is drawn
  await page.evaluate(async () => {
    const db = await new Promise((done) => (indexedDB.open("radiance-music").onsuccess = (e) => done(e.target.result)));
    const tx = db.transaction("songs", "readwrite");
    for (let i = 0; i < 5000; i++) {
      const n = String(i).padStart(4, "0");
      tx.objectStore("songs").put({ id: "x" + n, title: "Song " + n, artist: "Artist " + (i % 300), album: "Album " + (i % 500), genres: ["Genre " + (i % 20)], track: 1, seconds: 200, format: "MP3", size: 1000, file: n + ".mp3", cover: false, lyrics: "", added: i, liked: i % 2 ? i : 0, plays: 0, skips: 0 });
    }
    await new Promise((done) => (tx.oncomplete = done));
    db.close();
  });
  let t0 = Date.now();
  await page.reload();
  await ready();
  console.log(`      5,000 songs: open ${Date.now() - t0} ms`);
  for (const name of ["Home", "Search", "Liked Songs", "Albums", "Artists"]) {
    t0 = Date.now();
    await nav(name);
    await main.getByRole("heading").first().waitFor();
    await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
    const ms = Date.now() - t0;
    const drawn = await main.locator("*").count();
    check(drawn < 2000 && ms < 3000, `5,000 songs, ${name}: ${ms} ms, ${drawn} elements`);
    await page.locator("main").evaluate((m) => (m.scrollTop = m.scrollHeight));
    await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  }
  await nav("Liked Songs");
  await main.locator(".rail").getByRole("button", { name: "S", exact: true }).click();
  await main.getByText("Song 0001", { exact: true }).waitFor();
  check(true, "the A to Z rail goes to a letter");

  // Add a folder: the folders inside it too
  await page.goto(url);
  await ready();
  await page.setInputFiles("#add-folder", path.join(SONGS, "folder"));
  await page.getByText("3 songs added").first().waitFor();
  check(true, "a folder's subfolders are added");

  // the text pages: from the menu and back, from About, in Filipino for a Filipino browser
  await page.getByRole("button", { name: "Main menu" }).click();
  await page.getByRole("menuitem", { name: "Guides", exact: true }).click();
  await page.waitForURL(url + "guides/");
  await page.getByRole("heading", { level: 1, name: "Guides" }).waitFor();
  check(true, "main menu: the guides");
  await page.getByRole("link", { name: "Open the app" }).click();
  await ready();
  check(page.url() === url, "and back to the app");
  await page.getByRole("button", { name: "Main menu" }).click();
  await pick("About Radiance Music");
  const about = page.getByRole("navigation", { name: "Pages about Radiance Music" });
  await about.waitFor();
  check((await about.getByRole("link").allTextContents()).join() === "Guides,FAQ,About,Contact,Terms,Licences and credits,Privacy", "About links the pages");
  check(await about.getByRole("link").evaluateAll((all) => all.every((a) => a.querySelector("svg"))), "each with an icon");
  await axe("About, with its links");
  await about.getByRole("link", { name: "Privacy" }).click();
  await page.waitForURL(url + "privacy/");
  check(true, "About: Privacy");

  // a first visit only, then no connection: the app opens, songs play, the pages open
  const first = await browser.newContext({ viewport: { width: 1440, height: 900 }, reducedMotion: "reduce" });
  const fresh = await first.newPage();
  fresh.on("pageerror", (e) => errors.push(e.message));
  await fresh.goto(url);
  await fresh.waitForSelector("body[data-ready]");
  await fresh.evaluate(() => navigator.serviceWorker.ready);
  await first.setOffline(true);
  await fresh.reload();
  await fresh.waitForSelector("body[data-ready]");
  await fresh.setInputFiles("#add-files", [song("Amber Morning.mp3")]);
  await fresh.getByText("1 song added").first().waitFor();
  await fresh.locator(".card", { hasText: "Amber Morning" }).first().getByRole("button").first().click();
  await fresh.waitForFunction(() => document.querySelector(".playbar .seek .num").textContent >= "0:02");
  check(true, "offline after one visit: the app opens and an added song plays");
  await fresh.goto(url + "guides/lyrics/");
  check((await fresh.getByRole("heading", { level: 1 }).textContent()).startsWith("Make or time") && (await fresh.locator("figure img").first().evaluate((i) => i.decode().then(() => i.naturalWidth > 0))), "offline: a page never visited opens, pictures and all");
  await fresh.goto(url + "fil/faq");
  check(fresh.url() === url + "fil/faq/" && (await fresh.getByRole("heading", { level: 1 }).textContent()) === "Mga madalas itanong", "offline: without its slash too, in Filipino");
  await fresh.goto(url + "no-such-page/").then(
    async () => check((await fresh.locator("#root").count()) === 0, "offline: an unknown address doesn't get the app"),
    () => check(true, "offline: an unknown address doesn't get the app"),
  );
  const again = await first.newPage();
  await again.goto(url + "?from=a-link");
  await again.waitForSelector("body[data-ready]");
  check(true, "offline: the app's own address with a query still opens it");
  await first.close();

  const filipino = await browser.newContext({ locale: "fil-PH", serviceWorkers: "block" });
  const tl = await filipino.newPage();
  await tl.goto(url);
  await tl.waitForSelector("body[data-ready]");
  await tl.getByRole("link", { name: "How to add songs" }).click();
  await tl.waitForURL(url + "fil/guides/files-and-folders/");
  check(true, "a browser set to Filipino: the empty library's guide opens in Filipino");
  await filipino.close();

  const foreign = asked.filter((u) => !u.startsWith(origin + "/") && !/^(blob|data):/.test(u));
  check(foreign.length === 0, `every one of ${asked.length} requests stayed on our own address ${foreign.slice(0, 3).join(" ")}`);
  check(errors.length === 0, `no errors in the console ${errors.slice(0, 5).join(" | ")}`);
  console.log(`${checks} checks passed`);
} catch (e) {
  console.error(e.message);
  console.error("console:", errors.slice(0, 10));
  await page.screenshot({ path: path.join(root, "e2e/out/fail.png") }).catch(() => {});
  process.exitCode = 1;
} finally {
  await browser.close();
  server?.close();
}
