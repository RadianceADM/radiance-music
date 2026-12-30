// Lyrics and Sing end to end in headless Chromium, on ribs02 (after site/build.sh with the models,
// and e2e/songs.sh): the person's own lyrics (edit, a .lrc later, tap to jump, full screen), then Sing
// with Chromium's fake microphone (a file of tones: no real mic is opened, nothing is played out loud):
// permission, split, the level, a take with the mic and the song in it, the mic let go on close, the
// ways it can fail, axe on each screen.
//   CHROME=/path/to/chrome-headless-shell SONGS=dir node site/e2e/sing.mjs
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import AxeBuilder from "@axe-core/playwright";
import { chromium } from "playwright-core";
import { serve, root } from "../serve.mjs";
import { args, base } from "./lib.mjs";

const { SONGS } = process.env;
const song = (n) => path.join(SONGS, n);
let checks = 0;
const check = (ok, what) => {
  if (!ok) throw new Error(`FAIL: ${what}`);
  checks++;
  console.log(`  ok  ${what}`);
};

// the singer: three notes in turn (a held tone would look like a howl to the guard)
const MIC = [700, 880, 1000];
const mic = song("mic.wav");
execFileSync("ffmpeg", ["-loglevel", "error", "-y", ...MIC.flatMap((f) => ["-f", "lavfi", "-i", `sine=frequency=${f}:duration=0.4:sample_rate=48000`]), "-filter_complex", "[0][1][2]concat=n=3:v=0:a=1,volume=4", "-ac", "1", "-c:a", "pcm_s16le", mic]);
fs.copyFileSync(song("Amber Morning.lrc"), song("Cedar Road.lrc"));

const PREFIX = "/music/";
// HOST: an already running host of site/dist (its own headers: host/htaccess on Apache)
const server = process.env.HOST ? null : await serve({ dir: path.join(root, "dist"), prefix: PREFIX, headers: (p) => (p.startsWith(PREFIX + "engine/") ? { "Document-Isolation-Policy": "isolate-and-credentialless" } : {}) });
const url = server ? base(server) + PREFIX : process.env.HOST;
const origin = new URL(url).origin;
const browser = await chromium.launch({ executablePath: process.env.CHROME, args: [...args, "--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream", `--use-file-for-fake-audio-capture=${mic}`] });
const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, reducedMotion: "reduce", acceptDownloads: true });
const asked = [];
const errors = [];
context.on("request", (r) => asked.push(r.url()));
// what the page asks of the microphone, and every stream it was given
await context.addInitScript(() => {
  window.__asked = [];
  window.__streams = [];
  const media = navigator.mediaDevices;
  if (!media) return;
  const real = media.getUserMedia.bind(media);
  media.getUserMedia = async (c) => {
    window.__asked.push(c);
    // (headless has nobody to answer the browser's prompt: the "no" is given here)
    if (window.__deny) throw new DOMException("no", "NotAllowedError");
    if (window.__noMic) throw new DOMException("none", "NotFoundError");
    const s = await real(c);
    window.__streams.push(s);
    return s;
  };
});
const page = await context.newPage();
page.on("pageerror", (e) => errors.push(e.message));
page.on("console", (m) => m.type() === "error" && errors.push(m.text()));
page.setDefaultTimeout(30_000);

const ready = () => page.waitForSelector("body[data-ready]");
const main = page.locator("main");
const axe = async (what) => {
  const r = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21aa"]).analyze();
  const bad = r.violations.map((v) => `${v.id} (${v.nodes.length}): ${v.nodes.slice(0, 3).map((n) => n.target.join(" ")).join(" | ")}`);
  check(bad.length === 0, `axe: ${what}${bad.length ? "\n      " + bad.join("\n      ") : ""}`);
};
const nav = (name) => page.locator(".sidebar nav").getByRole("link", { name, exact: true }).click();
const playSong = async (title) => {
  await nav("Search");
  await main.getByRole("button", { name: new RegExp(`^${title}`) }).first().click();
  await page.waitForFunction((title) => document.querySelector(".playbar .bar-song .row-title")?.textContent === title, title);
};
const released = () => page.evaluate(() => !document.documentElement.dataset.mic && window.__streams.every((s) => s.getTracks().every((t) => t.readyState === "ended")));
const singButton = () => page.locator(".playbar").getByRole("button", { name: /^Sing/ });
const menu = async (name) => {
  await page.getByRole("button", { name: "Main menu" }).click();
  await page.getByRole("menuitem", { name, exact: true }).click();
};
const level = () => page.getByRole("meter", { name: "Your mic's level" }).getAttribute("aria-valuenow").then(Number);
const popover = (name) => page.locator(".sing-bar").getByRole("button", { name, exact: true }).click();

try {
  console.log("lyrics");
  await page.goto(url);
  await ready();
  const js = await page.evaluate(() => performance.getEntriesByType("resource").map((e) => e.name).filter((n) => /\/assets\/.*\.js$/.test(n)).map((n) => n.split("/assets/")[1]));
  const zlib = await import("node:zlib");
  const html = fs.readFileSync(path.join(root, "dist/index.html"), "utf8");
  const first = new Set([...[...html.matchAll(/(?:src|href)="\.\/assets\/([^"]+\.js)"/g)].map((m) => m[1]), ...js]);
  const kb = [...first].reduce((n, f) => n + zlib.gzipSync(fs.readFileSync(path.join(root, "dist/assets", f))).length, 0) / 1024;
  check(kb <= 130, `first visit: ${kb.toFixed(1)} KB of JavaScript, gzipped (${[...first].join(" ")})`);
  await page.setInputFiles("#add-files", ["Amber Morning.mp3", "Blue Hour.mp3", "Cedar Road.flac"].map(song));
  await page.getByText("3 songs added").first().waitFor();

  await playSong("Blue Hour");
  await page.locator(".playbar .bar-song").click();
  await main.getByText("No lyrics for this song.").waitFor();
  check(await main.getByText("doesn't look lyrics up online").isVisible(), "no lyrics says this site looks nothing up");
  await main.getByRole("button", { name: "Edit Lyrics…" }).click();
  const editor = page.getByRole("dialog");
  for (const line of ["A line written for the test", "and a second one", "then the last"]) {
    await editor.getByRole("button", { name: "Add Line" }).click();
    await page.keyboard.type(line);
  }
  check((await editor.locator(".edit-row").count()) === 3, "three lines typed, each after the one before");
  for (const i of [0, 1, 2]) {
    await editor.getByRole("button", { name: new RegExp(`^Line ${i + 1} starts`) }).click();
    await page.waitForTimeout(1500);
  }
  const stamps = await editor.locator(".edit-row .num").allTextContents();
  check(stamps.every((s) => /\d:\d\d\.\d\d/.test(s)) && new Set(stamps).size >= 2, `the time buttons take the song's place: ${stamps}`);
  await axe("Edit Lyrics");
  await editor.getByRole("button", { name: "Save", exact: true }).click();
  await page.getByText("Lyrics saved").first().waitFor();
  await main.locator(".lyric").nth(2).waitFor();
  check(true, "saved: the lines show");
  await page.reload();
  await ready();
  await main.locator(".lyric").nth(2).waitFor();
  check((await main.locator(".lyric").allTextContents()).join("|").includes("and a second one"), "after a reload the edited lyrics are still there");
  await page.locator(".playbar").getByRole("button", { name: "Play", exact: true }).click();
  await main.locator(".lyric", { hasText: "then the last" }).click();
  await page.waitForFunction(() => document.querySelector("main .lyric.now")?.textContent.includes("then the last"));
  check(true, "a tap on a line jumps there, and it lights");

  await page.setInputFiles("#add-files", [song("Cedar Road.lrc")]);
  await page.getByText("Lyrics added to 1 song").first().waitFor();
  await playSong("Cedar Road");
  await page.locator(".playbar .bar-song").click();
  await main.locator(".lyric", { hasText: "Second line" }).click();
  await page.waitForFunction(() => document.querySelector("main .lyric.now")?.textContent.includes("Second"));
  check(true, "a .lrc added later goes to its song and follows it");

  await main.getByRole("button", { name: /^Full ?screen/i }).click();
  await page.waitForSelector(".shell.full");
  check(!(await page.locator(".sidebar").isVisible()), "full screen: Now Playing alone");
  await page.waitForSelector(".shell.full.idle", { timeout: 6000 });
  await page.waitForFunction(() => getComputedStyle(document.querySelector(".playbar")).visibility === "hidden");
  await page.mouse.move(300, 300);
  await page.locator(".playbar").waitFor({ state: "visible" });
  check(true, "the player bar hides after 3 s still and comes back with the pointer");
  await page.evaluate(() => document.exitFullscreen());
  await page.waitForSelector(".shell:not(.full)");

  console.log("sing");
  await playSong("Amber Morning");
  check((await page.evaluate(() => window.__asked.length)) === 0, "the mic isn't asked for before Sing");
  await singButton().click();
  await main.getByText("Headphones or Speakers?").waitFor();
  check((await page.evaluate(() => window.__asked.length)) === 0, "the question comes before the mic");
  await axe("Headphones or Speakers");
  await page.evaluate(() => (window.__deny = true));
  await main.getByRole("button", { name: "Headphones" }).click();
  await page.getByRole("button", { name: "Download and split" }).click();
  await main.getByText("The microphone is blocked.").waitFor({ timeout: 600_000 });
  check(await released(), "permission denied: said, nothing held");
  await axe("Sing, permission denied");
  await context.grantPermissions(["microphone"], { origin });
  await page.evaluate(() => (window.__deny = false));
  await main.getByRole("button", { name: "Try Again" }).click();
  await page.waitForFunction(() => document.documentElement.dataset.mic === "on");
  const c = await page.evaluate(() => window.__asked.at(-1).audio);
  check(c.echoCancellation === false && c.noiseSuppression === false && c.autoGainControl === false, "the mic as it is: no echo, noise or gain processing");
  await page.waitForFunction(() => Number(document.querySelector('[role="meter"]')?.getAttribute("aria-valuenow")) > 10);
  check(true, `the mic's level moves: ${await level()}`);
  if (await page.locator(".playbar").getByRole("button", { name: "Play", exact: true }).count()) await page.locator(".playbar").getByRole("button", { name: "Play", exact: true }).click();
  await popover("Guide Voice");
  await page.getByRole("slider", { name: "Guide voice (the song's singer)" }).press("End");
  await page.keyboard.press("Escape");
  await popover("Auto-tune");
  await page.getByRole("switch").click();
  await page.keyboard.press("Escape");
  await main.getByRole("button", { name: "Transpose up a semitone" }).click();
  await main.getByText("Transpose +1").waitFor();
  await main.getByRole("button", { name: "Transpose down a semitone" }).click();
  await axe("Sing");
  // a phone: the buttons on one row, the title on one line under them, a very long one cut short
  const title = await page.locator(".sing-title").textContent();
  for (const width of [390, 360]) {
    await page.setViewportSize({ width, height: 740 });
    for (const [what, text] of [["the title", title], ["a very long title", title.repeat(5)]]) {
      const [back, name, mic, cut] = await page.locator(".sing-top").evaluate((el, text) => {
        const h = el.querySelector(".sing-title");
        h.textContent = text;
        return [...[...el.children].map((c) => c.getBoundingClientRect().toJSON()), h.scrollWidth > h.clientWidth];
      }, text);
      const row = Math.abs(back.y - mic.y) < 2 && back.right < mic.x;
      const under = name.y >= back.bottom && name.height < 30 && Math.abs(name.x + name.width / 2 - width / 2) < 2;
      check(row && under && mic.right <= width && cut === (what === "a very long title"), `at ${width}, ${what}: the buttons one row, the title centred on one line under them${cut ? ", cut short" : ""}`);
    }
    await page.locator(".sing-title").evaluate((h, title) => (h.textContent = title), title);
  }
  await page.setViewportSize({ width: 1440, height: 900 });
  await main.getByRole("button", { name: "Record", exact: true }).click();
  await page.waitForFunction(() => document.documentElement.dataset.recording === "on");
  await page.waitForTimeout(6000);
  await main.getByRole("button", { name: "Recording", exact: true }).click();
  await page.getByText("Recording kept:").first().waitFor();
  check(true, "a take is recorded and kept");

  await main.getByRole("button", { name: "Microphone…" }).click();
  await page.getByRole("dialog").getByText("Line Up My Voice").waitFor();
  await axe("Microphone");
  await page.keyboard.press("Escape");

  await main.getByRole("button", { name: "Done Singing" }).click();
  await main.getByRole("heading", { name: "Now Playing" }).waitFor({ state: "attached" });
  check(await released(), "Done Singing: every track of the mic is stopped");

  await menu("Karaoke Recordings");
  const takes = page.getByRole("dialog");
  await takes.locator(".take").first().waitFor();
  check((await takes.locator(".take").count()) === 1 && /^Test Tones - Amber Morning .*\.flac$/.test(await takes.locator(".take .row-title").textContent()), "it's listed by its name");
  await axe("Karaoke Recordings");
  await takes.getByRole("button", { name: /^Play “/ }).click();
  await takes.getByRole("button", { name: /^Stop “/ }).click();
  check(true, "it plays back");
  const [download] = await Promise.all([page.waitForEvent("download"), takes.getByRole("button", { name: /to a file$/ }).click()]);
  const flac = fs.readFileSync(await download.path());
  check(flac.subarray(0, 4).toString() === "fLaC" && download.suggestedFilename().endsWith(".flac"), `saved to a file: ${flac.length} bytes of FLAC`);
  // what's in it: the strength of a few pitches (Goertzel), over the whole take
  const heard = await page.evaluate(async ({ b64, freqs }) => {
    const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
    const audio = await new OfflineAudioContext(2, 1, 44100).decodeAudioData(bytes.buffer);
    const x = audio.getChannelData(0);
    const power = (f) => {
      // by tenths of a second: the singer's notes take turns
      let best = 0;
      for (let at = 0; at + 4410 <= x.length; at += 4410) {
        const k = 2 * Math.cos((2 * Math.PI * f) / 44100);
        let a = 0, b = 0;
        for (let i = at; i < at + 4410; i++) [a, b] = [x[i] + k * a - b, a];
        best = Math.max(best, Math.sqrt(a * a + b * b - k * a * b) / 2205);
      }
      return best;
    };
    return { seconds: audio.duration, at: Object.fromEntries(freqs.map((f) => [f, power(f)])) };
  }, { b64: flac.toString("base64"), freqs: [220, ...MIC, 1500] });
  const floor = heard.at[1500];
  check(heard.seconds > 4 && heard.seconds < 9, `about as long as it was recorded: ${heard.seconds.toFixed(1)} s`);
  check(heard.at[220] > 0.02 && heard.at[220] > floor * 3, `the song is in it (220 Hz ${heard.at[220].toFixed(3)}, floor ${floor.toFixed(3)})`);
  check(MIC.every((f) => heard.at[f] > 0.05 && heard.at[f] > floor * 3), `the mic is in it (${MIC.map((f) => `${f} Hz ${heard.at[f].toFixed(3)}`)})`);
  await takes.getByRole("button", { name: /^Delete “/ }).click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Delete" }).click();
  await takes.getByText("No recordings yet").waitFor();
  check(true, "deleted");
  await page.keyboard.press("Escape");

  // again: not asked about headphones twice; leaving by the sidebar lets the mic go too
  await page.locator(".playbar").getByRole("button", { name: "Play", exact: true }).click().catch(() => {});
  await singButton().click();
  await page.waitForFunction(() => document.documentElement.dataset.mic === "on");
  check(!(await main.getByText("Headphones or Speakers?").isVisible()), "headphones are asked once");
  // unplugged: said, and taken up again when it's back
  await page.evaluate(() => {
    window.__noMic = true;
    window.__streams.at(-1).getAudioTracks()[0].dispatchEvent(new Event("ended"));
  });
  await main.getByRole("alert").waitFor();
  const lost = await main.getByRole("alert").textContent();
  await page.evaluate(() => (window.__noMic = false));
  await page.waitForFunction(() => document.documentElement.dataset.mic === "on");
  check(/mic/i.test(lost), `unplugged: “${lost}”, and back when it returns`);
  // storage full: the take is offered as a file
  await page.evaluate(() => {
    const add = IDBObjectStore.prototype.add;
    IDBObjectStore.prototype.add = function (...a) {
      if (this.name === "takes") throw new DOMException("full", "QuotaExceededError");
      return add.apply(this, a);
    };
    window.__add = add;
  });
  await main.getByRole("button", { name: "Record", exact: true }).click();
  await page.waitForTimeout(1500);
  await main.getByRole("button", { name: "Recording", exact: true }).click();
  await main.getByText("storage is full").waitFor();
  const [kept] = await Promise.all([page.waitForEvent("download"), main.getByRole("button", { name: "Save to a file" }).click()]);
  check(fs.statSync(await kept.path()).size > 1000, "storage full: the take can still be saved to a file");
  await page.evaluate(() => (IDBObjectStore.prototype.add = window.__add));
  await nav("Home");
  await page.waitForFunction(() => !document.documentElement.dataset.mic);
  check(await released(), "leaving the page lets the mic go");
  // no microphone at all
  await page.evaluate(() => (window.__noMic = true));
  await singButton().click();
  await main.getByRole("alert").waitFor();
  check(/no mic|microphone/i.test(await main.getByRole("alert").textContent()), `no microphone: “${await main.getByRole("alert").textContent()}”`);
  await axe("Sing, no microphone");
  await main.getByRole("button", { name: "Done Singing" }).click();
  // a song not split: Sing offers it (the download said no to earlier stays a button)
  await page.evaluate(() => (window.__noMic = false));

  // not a secure page: no mediaDevices there
  const bare = await context.newPage();
  await bare.addInitScript(() => Object.defineProperty(navigator, "mediaDevices", { value: undefined }));
  await bare.goto(url);
  await bare.waitForSelector("body[data-ready]");
  await bare.locator(".playbar").getByRole("button", { name: /^Sing/ }).click();
  await bare.locator("main").getByText("only on a secure page").waitFor({ timeout: 600_000 });
  check(true, "not a secure page: said");
  await bare.close();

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
