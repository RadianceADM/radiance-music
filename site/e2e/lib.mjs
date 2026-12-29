// What the end-to-end run and the measurement share. CHROME: Playwright's headless shell.
import fs from "node:fs";
import { chromium } from "playwright-core";
import { serve } from "../serve.mjs";

export const args = ["--autoplay-policy=no-user-gesture-required"];

export const launch = () => chromium.launch({ executablePath: process.env.CHROME, args });

/** A server of the site; PUT /__dump/NAME writes NAME under `dump` (the test reads parts out). */
export const server = (opts = {}, dump = null) =>
  serve({
    ...opts,
    extra(url, res, req) {
      if (opts.extra?.(url, res, req)) return true;
      if (dump && url.pathname.startsWith("/__dump/")) {
        const out = fs.createWriteStream(`${dump}/${url.pathname.slice(8)}`);
        req.pipe(out).on("finish", () => res.end("ok"));
        return true;
      }
      return false;
    },
  });

export const base = (s) => `http://127.0.0.1:${s.address().port}`;

/** A page with the site loaded; what it asks for and what goes wrong are kept. */
export async function open(context, url) {
  const page = await context.newPage();
  page.asked = [];
  page.errors = [];
  context.on("request", (r) => page.asked.push({ method: r.method(), url: r.url() }));
  page.on("pageerror", (e) => page.errors.push(e.message));
  page.on("console", (m) => (m.type() === "error" || m.type() === "warning") && page.errors.push(m.text()));
  // the player's node, so the test can listen to it
  await page.addInitScript(() => {
    const Node = window.AudioWorkletNode;
    window.AudioWorkletNode = class extends Node {
      constructor(...a) {
        super(...a);
        window.__node = this;
      }
    };
  });
  await page.goto(url);
  await page.waitForSelector("body[data-ready]");
  return page;
}

/** Chooses `file` and waits for its player (or its error); the status line. */
export async function choose(page, file, timeout = 900_000) {
  await page.evaluate(() => delete document.body.dataset.from);
  await page.setInputFiles("#file", file);
  await page.waitForSelector('body[data-from], #status[data-kind="error"]', { state: "attached", timeout });
  return page.textContent("#status");
}

/** The finished song's meta, read from the browser's storage (the newest, when several). */
export const metaOf = (page, name) =>
  page.evaluate(async (name) => {
    const parts = await (await navigator.storage.getDirectory()).getDirectoryHandle("parts");
    for await (const [key, dir] of parts.entries()) {
      try {
        const meta = JSON.parse(await (await (await dir.getFileHandle("meta.json")).getFile()).text());
        if (meta.name === name) return { key, ...meta };
      } catch {}
    }
    return null;
  }, name);

export const folders = (page) =>
  page.evaluate(async () => {
    const parts = await (await navigator.storage.getDirectory()).getDirectoryHandle("parts", { create: true });
    const all = [];
    for await (const k of parts.keys()) all.push(k);
    return all;
  });
