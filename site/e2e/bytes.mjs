// What a first visit costs: the host's own count of what it sent (Apache's %O), until the offline copy
// is made. LOG: a file its access log goes to, as "%O %>s %U".
//   HOST=... LOG=... CHROME=... node site/e2e/bytes.mjs
import fs from "node:fs";
import { launch } from "./lib.mjs";

const { HOST, LOG } = process.env;
const browser = await launch();
const from = fs.statSync(LOG).size;
const page = await (await browser.newContext({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true })).newPage();
await page.goto(HOST);
await page.waitForSelector("body[data-ready]");
await page.evaluate(() => navigator.serviceWorker.ready);
await page.waitForLoadState("networkidle");
await page.waitForTimeout(3000);
await browser.close();
const lines = fs.readFileSync(LOG).subarray(from).toString().trim().split("\n").map((l) => l.split(" "));
const sum = (of) => of.reduce((n, l) => n + Number(l[0]), 0);
const wasm = lines.filter((l) => l[2].endsWith("radiance_web_bg.wasm"));
console.log(`first visit: ${lines.length} requests, ${(sum(lines) / 1024).toFixed(0)} KiB sent; 304s: ${lines.filter((l) => l[1] === "304").length}`);
console.log(`core wasm: ${wasm.map((l) => `${l[1]} ${l[0]} bytes`).join(", ")}`);
