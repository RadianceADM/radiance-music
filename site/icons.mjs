// The installable app's PNG icons, drawn from app/public/icon.svg by the browser the tests use.
import fs from "node:fs";
import { chromium } from "playwright-core";

const svg = fs.readFileSync(new URL("app/public/icon.svg", import.meta.url), "base64");
const browser = await chromium.launch({ executablePath: process.env.CHROME });
const page = await browser.newPage();
for (const size of [192, 512]) {
  await page.setViewportSize({ width: size, height: size });
  await page.setContent(`<style>body{margin:0;background:#000}img{display:block;width:${size}px;height:${size}px}</style><img src="data:image/svg+xml;base64,${svg}">`);
  await page.screenshot({ path: new URL(`app/public/icon-${size}.png`, import.meta.url).pathname });
}
await browser.close();
