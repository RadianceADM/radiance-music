// Screenshots of every screen at 1440, 1024, 768 and 390 wide, for looking at against the desktop's.
// SONGS: openly licensed audio files (they're added to a fresh library). OUT: where they go.
// Without SONGS: only the free songs' screens (the site's own shelf).
import fs from "node:fs";
import path from "node:path";
import { serve, root } from "../serve.mjs";
import { chromium } from "playwright-core";
import { args, base } from "./lib.mjs";

const { SONGS, OUT } = process.env;
fs.mkdirSync(OUT, { recursive: true });
const server = await serve({ dir: path.join(root, "dist"), prefix: "/music/", headers: (p) => (p.startsWith("/music/engine/") ? { "Document-Isolation-Policy": "isolate-and-credentialless" } : {}) });
const url = base(server) + "/music/";
// Sing on Chromium's fake microphone: never a real one
const browser = await chromium.launch({ executablePath: process.env.CHROME, args: [...args, "--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream"] });
const errors = [];
const settle = (page, ms = 700) => page.waitForTimeout(ms);

const SIZES = [[1440, 900], [1024, 768], [768, 1024], [390, 844]];

/** A visitor with nothing and the free songs: the shelf, the pages, a song playing, Sing on it. */
async function freeShots(w, h) {
  const touch = w < 900;
  const context = await browser.newContext({ permissions: ["microphone"], viewport: { width: w, height: h }, hasTouch: touch, isMobile: touch, reducedMotion: "reduce" });
  // an output slow enough for Sing to say so
  await context.addInitScript(() => Object.defineProperty(AudioContext.prototype, "outputLatency", { configurable: true, get: () => 0.08 }));
  const page = await context.newPage();
  page.on("pageerror", (e) => errors.push(`${w}: ${e.message}`));
  const main = page.locator("main");
  const shot = async (name) => {
    await settle(page);
    const over = await page.evaluate(() => [...document.querySelectorAll("main, body, .playbar, .sidebar, .mini")].filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => e.className || e.tagName));
    if (over.length) errors.push(`${w} ${name}: wider than the screen: ${over}`);
    await page.screenshot({ path: path.join(OUT, `${w}-${name}.png`) });
  };
  const go = async (hash) => {
    await page.evaluate((h) => (location.hash = h), hash);
    await settle(page, 400);
  };
  const scroll = (to) => main.evaluate((m, to) => (m.scrollTop = to), to);
  await page.goto(url);
  await page.waitForSelector("body[data-ready]");
  await shot("60-home-shelf-empty");
  await main.getByRole("region", { name: "Free songs" }).scrollIntoViewIfNeeded();
  await shot("60-home-shelf");
  await go("#/free");
  await shot("61-free");
  await main.locator(".free-list .row-main").first().click();
  await page.waitForFunction(() => !document.querySelector(".row-sub")?.textContent.includes("Fetching"));
  await shot("62-free-playing");
  await scroll(1e6);
  await shot("62-free-end");
  await go("#/");
  await shot("63-home-after-a-song");
  await go("#/playing");
  await shot("64-now-playing-free");
  if (touch) {
    await main.locator(".np-credit").scrollIntoViewIfNeeded();
    await shot("64-now-playing-credit");
  }
  await go("#/credits");
  await shot("65-credits");
  await go("#/playing");
  await page.getByRole("button", { name: /^Sing:/ }).first().click();
  await main.getByRole("button", { name: "Headphones" }).click();
  await page.getByRole("button", { name: "Download and split" }).click();
  await main.getByText("a little late in a browser").waitFor({ timeout: 600_000 });
  await page.evaluate(() => document.querySelectorAll(".toast button").forEach((b) => b.click()));
  await shot("66-sing-late");
  await main.getByRole("button", { name: "Done Singing" }).click();
  await context.setOffline(true);
  await go("#/free");
  await scroll(0);
  await shot("67-free-offline");
  await context.close();
  console.log(w, "free done");
}
for (const [w, h] of SIZES) await freeShots(w, h);

for (const [w, h] of SONGS ? SIZES : []) {
  const touch = w < 900;
  const context = await browser.newContext({ permissions: ["microphone"], viewport: { width: w, height: h }, hasTouch: touch, isMobile: touch, reducedMotion: "reduce", deviceScaleFactor: 1 });
  const page = await context.newPage();
  page.on("pageerror", (e) => errors.push(`${w}: ${e.message}`));
  const shot = async (name) => {
    await settle(page);
    const over = await page.evaluate(() => [...document.querySelectorAll("main, body, .playbar, .sidebar")].filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => e.className || e.tagName));
    if (over.length) errors.push(`${w} ${name}: wider than the screen: ${over}`);
    await page.screenshot({ path: path.join(OUT, `${w}-${name}.png`) });
  };
  const go = async (hash) => {
    await page.evaluate((h) => (location.hash = h), hash);
    await settle(page, 400);
  };
  const toasts = () => page.evaluate(() => document.querySelectorAll(".toast button").forEach((b) => b.click()));
  await page.goto(url);
  await page.waitForSelector("body[data-ready]");
  await shot("00-home-empty");
  await go("#/liked");
  await shot("00-liked-empty");
  await page.setInputFiles("#add-files", fs.readdirSync(SONGS).sort().map((f) => path.join(SONGS, f)));
  await page.getByText(/songs added/).first().waitFor({ timeout: 60_000 });
  await toasts();
  await go("#/search");
  const main = page.locator("main");
  // some likes, a few plays, a playlist
  const hearts = async () => {
    for (let i = 0; i < 6; i++) {
      if (w < 600) {
        await main.locator(".row .more").nth(i).click();
        await page.getByRole("menuitem", { name: /^Like/ }).click();
      } else await main.locator(".row .heart").nth(i).click();
    }
  };
  await hearts();
  for (const i of [3, 1, 5, 0]) {
    await main.locator(".row-main").nth(i).click();
    await settle(page, 900);
  }
  await main.locator(".row .more").nth(2).click();
  await shot("10-song-menu");
  await page.getByRole("menuitem", { name: "Add to Playlist" }).click();
  await page.getByRole("menuitem", { name: "New playlist…" }).or(page.getByRole("menuitem", { name: /New/ })).first().click();
  await page.fill("#name", "Road trip");
  await shot("11-new-playlist");
  await page.getByRole("button", { name: "Create" }).click();
  await settle(page);
  await toasts();
  await shot("12-playlist");
  await go("#/");
  await shot("01-home");
  await page.locator("main").evaluate((m) => (m.scrollTop = 700));
  await shot("01-home-more");
  await go("#/search");
  await shot("02-search");
  await page.fill("#search", "be");
  await shot("02-search-typed");
  await page.fill("#search", "");
  await go("#/liked");
  await shot("03-liked");
  for (const [n, p] of [["04-history", "history"], ["05-albums", "albums"], ["06-artists", "artists"], ["07-genres", "genres"], ["08-group", "group/artists/Josh%20Woodward"]]) {
    await go("#/" + p);
    await shot(n);
  }
  if (w < 900) {
    await go("#/library");
    await shot("09-library");
  }
  await go("#/playing");
  await shot("20-now-playing");
  if (w < 900) {
    await page.locator("main").evaluate((m) => (m.scrollTop = m.scrollHeight));
    await shot("20-now-playing-more");
  }
  // the queue
  await go("#/");
  if (w < 600) await go("#/playing");
  await page.getByRole("button", { name: "Queue", exact: true }).first().click();
  await shot("21-queue");
  await page.getByRole("button", { name: "Close", exact: true }).first().click();
  // the Mixer, splitting, and split
  await go(w < 900 ? "#/playing" : "#/");
  if (w >= 900) await page.locator(".sidebar .mixer-title").click();
  else await page.locator(".np .mixer-title").click();
  await page.locator('[data-voice="novocals"]').click();
  await page.getByRole("alertdialog").waitFor();
  await shot("22-models-dialog");
  await page.getByRole("button", { name: "Download and split" }).click();
  await settle(page, 2500);
  if (w < 900) await page.locator(".np .mixer").scrollIntoViewIfNeeded();
  await shot("23-splitting");
  await page.getByRole("slider", { name: "Vocals", exact: true }).waitFor({ timeout: 600_000 });
  await settle(page, 1500);
  await toasts();
  if (w < 900) await page.locator(".np .mixer").scrollIntoViewIfNeeded();
  await shot("24-mixer-split");
  await page.getByRole("button", { name: "Main menu" }).click();
  await shot("30-main-menu");
  await page.getByRole("menuitem", { name: "Storage" }).click();
  await shot("31-storage");
  await page.keyboard.press("Escape");
  // lyrics (the test's own words, beside one of the songs) and Edit Lyrics
  await go("#/search");
  await main.getByRole("button", { name: /^Better Days/ }).first().click();
  await go("#/playing");
  await main.locator(".lyric").nth(1).waitFor();
  await main.locator(".lyric").nth(1).click();
  await shot("40-lyrics");
  if (w < 900) {
    await main.locator(".lyrics").scrollIntoViewIfNeeded();
    await shot("40-lyrics-scrolled");
  } else {
    await main.getByRole("button", { name: "Full screen" }).click();
    await shot("41-full-screen");
    await page.evaluate(() => document.exitFullscreen());
  }
  await go("#/search");
  await main.locator('.row:has-text("Better Days") .more').click();
  await page.getByRole("menuitem", { name: "Edit Lyrics…" }).click();
  await page.locator(".edit-row").first().waitFor();
  await shot("42-edit-lyrics");
  await page.keyboard.press("Escape");
  // Sing
  await go("#/playing");
  await page.getByRole("button", { name: /^Sing:/ }).first().click();
  await main.getByText("Headphones or Speakers?").waitFor();
  await shot("50-sing-ask");
  await main.getByRole("button", { name: "Headphones" }).click();
  await page.waitForFunction(() => document.documentElement.dataset.mic === "on", null, { timeout: 600_000 });
  await settle(page, 4000);
  await toasts();
  await shot("51-sing");
  await main.getByRole("button", { name: "Record", exact: true }).click();
  await settle(page, 2500);
  await shot("52-sing-recording");
  await page.locator(".sing-bar").getByRole("button", { name: "Auto-tune", exact: true }).click();
  await shot("53-sing-autotune");
  await page.keyboard.press("Escape");
  await page.locator(".sing-bar button").first().click();
  await shot("54-sing-key");
  await page.keyboard.press("Escape");
  await main.getByRole("button", { name: "Record", exact: true }).or(main.getByRole("button", { name: "Recording", exact: true })).click();
  await page.getByText("Recording kept:").waitFor();
  await toasts();
  await main.getByRole("button", { name: "Microphone…" }).click();
  await shot("55-microphone");
  await page.keyboard.press("Escape");
  await main.getByRole("button", { name: "Done Singing" }).click();
  await page.getByRole("button", { name: "Main menu" }).click();
  await page.getByRole("menuitem", { name: "Karaoke Recordings" }).click();
  await page.locator(".take").waitFor();
  await shot("56-recordings");
  await page.keyboard.press("Escape");
  await context.setOffline(true);
  await go("#/");
  await shot("32-offline");
  await context.close();
  console.log(w, "done");
}
await browser.close();
server.close();
console.log(errors.length ? errors.join("\n") : "no errors, nothing wider than the screen");
