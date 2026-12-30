// The pages in headless Chromium: axe at 1440 and 390, no request leaves the site, nothing is wider
// than the screen, they read without JavaScript. SHOTS=dir also screenshots them at 1440, 768 and 390.
//   CHROME=/path/to/chrome-headless-shell node site/pages/test/browser.mjs     (after site/pages/build.mjs or build.sh)
// HOST=<address>/ runs it against a live copy instead.
import fs from "node:fs";
import path from "node:path";
import AxeBuilder from "@axe-core/playwright";
import { chromium } from "playwright-core";
import { serve, root } from "../../serve.mjs";
import { LANGS, PAGES } from "../build.mjs";

const PREFIX = "/music/";
const { SHOTS } = process.env;
const dir = process.env.DIST || path.join(root, "dist");
// HOST: an already running host of site/dist (its own headers: host/htaccess on Apache)
const server = process.env.HOST ? null : await serve({ dir, prefix: PREFIX, headers: () => ({}) });
const url = server ? `http://127.0.0.1:${server.address().port}${PREFIX}` : process.env.HOST;
const browser = await chromium.launch({ executablePath: process.env.CHROME });
const failures = [];
if (SHOTS) fs.mkdirSync(SHOTS, { recursive: true });
let checked = 0;

for (const [width, height, axe] of [[1440, 900, true], [768, 1024, false], [390, 844, true]]) {
  // (axe runs its own script in the page, so scripts stay on for it; the pages have none of their own)
  const context = await browser.newContext({ viewport: { width, height } });
  const page = await context.newPage();
  page.on("request", (r) => !r.url().startsWith(url) && failures.push(`outside request: ${r.url()}`));
  page.on("console", (m) => m.type() === "error" && failures.push(`${page.url()}: ${m.text()}`));
  page.on("response", (r) => r.status() >= 400 && failures.push(`${r.status()}: ${r.url()}`));
  for (const lang of LANGS) {
    for (const p of PAGES) {
      const at = `${width} ${lang.dir}${p}`;
      await page.goto(`${url}${lang.dir}${p}/`, { waitUntil: "networkidle" });
      // pictures load as they're scrolled to
      await page.evaluate(async () => {
        for (const img of document.images) {
          img.loading = "eager";
          await img.decode().catch(() => {});
        }
        await document.fonts.ready;
      });
      const bad = await page.evaluate(() => ({
        wide: document.documentElement.scrollWidth - innerWidth,
        broken: [...document.images].filter((i) => !i.naturalWidth).map((i) => i.src),
        font: document.fonts.check('16px Poppins'),
      }));
      if (bad.wide > 0) failures.push(`${at}: ${bad.wide}px wider than the screen`);
      if (bad.broken.length) failures.push(`${at}: pictures: ${bad.broken}`);
      if (!bad.font) failures.push(`${at}: Poppins didn't load`);
      if (axe) for (const v of (await new AxeBuilder({ page }).analyze()).violations) failures.push(`${at}: axe ${v.id}: ${v.nodes.map((n) => n.target).join(", ")}`);
      if (SHOTS) await page.screenshot({ path: path.join(SHOTS, `${width}-${lang.key}-${p.replace("/", "-")}.png`), fullPage: true });
      checked++;
    }
  }
  await context.close();
}

// without JavaScript: the text and the links are all there
const plain = await (await browser.newContext({ javaScriptEnabled: false })).newPage();
await plain.goto(`${url}guides/remove-vocals/`);
if (!(await plain.getByRole("heading", { level: 1 }).isVisible()) || (await plain.getByRole("link").count()) < 10) failures.push("without JavaScript the page is not there");

// a language's own folder leads to its guides
for (const lang of LANGS.filter((l) => l.dir)) {
  await plain.goto(url + lang.dir);
  await plain.waitForURL(`${url}${lang.dir}guides/`, { timeout: 10_000 }).catch(() => failures.push(`${lang.dir} doesn't lead to its guides: ${plain.url()}`));
}

await browser.close();
server?.close();
console.log(failures.length ? failures.join("\n") : `ok: ${checked} page views, axe clean at 1440 and 390, no outside request`);
process.exit(failures.length ? 1 : 0);
