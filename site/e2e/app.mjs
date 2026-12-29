// The app end to end in headless Chromium, on ribs02 (after site/build.sh, with the models in
// site/models/): add → play → split → voices → like → playlist → reload → offline → remove, an axe
// pass, 5,000 songs, and every request on our own address. The songs are made by e2e/songs.sh.
//   CHROME=/path/to/chrome-headless-shell SONGS=dir node site/e2e/app.mjs
import path from "node:path";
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
const server = await serve({ dir: path.join(root, "dist"), prefix: PREFIX, headers: (p) => (p.startsWith(PREFIX + "engine/") ? { "Document-Isolation-Policy": "isolate-and-credentialless" } : {}) });
const url = base(server) + PREFIX;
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

  const foreign = asked.filter((u) => !u.startsWith(base(server) + "/") && !/^(blob|data):/.test(u));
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
  server.close();
}
