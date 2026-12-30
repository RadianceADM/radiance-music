// The workers' own policy, on a real Apache with host/htaccess (HOST=<address>/): a worker loaded from
// an address takes its Content-Security-Policy from its own response, so each of ours must be refused
// another origin, and still reach this one. That split, Sing and the worklet work under it: app.mjs and
// sing.mjs with the same HOST.
//   HOST=... CHROME=... node site/e2e/csp.mjs
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { root } from "../serve.mjs";
import { launch } from "./lib.mjs";

const url = process.env.HOST;
if (!url) throw new Error("HOST=<the address of a host that sends host/htaccess>");
let checks = 0;
let failed = 0;
const check = (ok, what) => {
  checks++;
  if (!ok) failed++;
  console.log(`  ${ok ? "ok " : "FAIL"} ${what}`);
};

// another origin, which lets anyone read it: only our policy can stop a worker
let reached = 0;
const other = http.createServer((req, res) => {
  reached++;
  res.writeHead(200, { "Access-Control-Allow-Origin": "*", "Cross-Origin-Resource-Policy": "cross-origin" });
  res.end("elsewhere");
});
await new Promise((r) => other.listen(0, "127.0.0.1", r));
const elsewhere = `http://127.0.0.1:${other.address().port}/`;
const tries = async ({ elsewhere, own }) => {
  const get = (u) => fetch(u).then((r) => (r.ok ? "got" : String(r.status)), () => "refused");
  return { elsewhere: await get(elsewhere), own: await get(own) };
};

const browser = await launch();
const context = await browser.newContext();
const page = await context.newPage();
try {
  await page.goto(url);
  await page.waitForSelector("body[data-ready]");
  await page.evaluate(() => navigator.serviceWorker.ready);
  const args = { elsewhere, own: url + "manifest.webmanifest" };
  for (const round of ["from the host", "from the service worker's copy"]) {
    for (const script of ["engine/split-worker.js", "engine/sing-worker.js"]) {
      const [worker] = await Promise.all([page.waitForEvent("worker"), page.evaluate((s) => void (window.__w = new Worker(s, { type: "module" })), script)]);
      const r = await worker.evaluate(tries, args);
      check(r.elsewhere === "refused" && r.own === "got", `${script}, ${round}: another origin ${r.elsewhere}, ours ${r.own}`);
      await page.evaluate(() => window.__w.terminate());
    }
    await page.reload();
    await page.waitForSelector("body[data-ready]");
  }
  const [sw] = context.serviceWorkers();
  const r = await sw.evaluate(tries, args);
  check(r.elsewhere === "refused" && r.own === "got", `sw.js: another origin ${r.elsewhere}, ours ${r.own}`);
  check(reached === 0, `the other origin was asked ${reached} times`);

  // every script, onnxruntime's thread workers among them, says the page's policy
  const policy = async (f) => (await context.request.get(url + f)).headers()["content-security-policy"];
  const pages = await policy("index.html");
  const scripts = fs.readdirSync(path.join(root, "dist"), { recursive: true }).map(String).filter((f) => /\.m?js$/.test(f));
  const bare = [];
  for (const f of scripts) if ((await policy(f.split(path.sep).join("/"))) !== pages) bare.push(f);
  check(pages.includes("connect-src 'self' blob:") && bare.length === 0, `all ${scripts.length} scripts send the page's policy ${bare.slice(0, 3).join(" ")}`);
  console.log(failed ? `${failed} of ${checks} checks FAILED` : `${checks} checks passed`);
  process.exitCode = failed ? 1 : 0;
} finally {
  await browser.close();
  other.close();
}
