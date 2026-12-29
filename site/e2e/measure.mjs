// Split time and peak memory of SONG on WASM with each of THREADS (default "1 4"), one fresh
// browser each:  CHROME=... SONG=song.flac node site/e2e/measure.mjs
// Memory is the kernel's own high-water mark (VmHWM) of the tab's renderer process, which holds
// the page, the split's worker and ONNX Runtime's threads. Linux only.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { base, choose, launch, metaOf, open, server } from "./lib.mjs";

/** Every Chromium renderer started by this process: its pid and VmHWM in MB. */
function renderers() {
  const procs = fs.readdirSync("/proc").filter((p) => /^\d+$/.test(p)).map((pid) => {
    try {
      const status = fs.readFileSync(`/proc/${pid}/status`, "utf8");
      return { pid, parent: /PPid:\s+(\d+)/.exec(status)[1], peak: Number(/VmHWM:\s+(\d+)/.exec(status)?.[1] || 0) / 1024, cmd: fs.readFileSync(`/proc/${pid}/cmdline`, "utf8") };
    } catch {
      return null;
    }
  }).filter(Boolean);
  const mine = new Set([String(process.pid)]);
  for (let grew = true; grew; ) {
    grew = false;
    for (const p of procs) if (!mine.has(p.pid) && mine.has(p.parent)) grew = !!mine.add(p.pid);
  }
  return procs.filter((p) => mine.has(p.pid) && p.cmd.includes("--type=renderer"));
}

console.log(`${os.cpus()[0].model}, ${os.cpus().length} cores, ${(os.totalmem() / 2 ** 30).toFixed(0)} GB; load ${os.loadavg().map((l) => l.toFixed(1))}`);
for (const threads of (process.env.THREADS || "1 4").split(" ").map(Number)) {
  const s = await server();
  const browser = await launch();
  const context = await browser.newContext();
  const page = await open(context, `${base(s)}/?threads=${threads}`);
  const before = Math.max(...renderers().map((p) => p.peak));
  await choose(page, process.env.SONG);
  const meta = await metaOf(page, path.basename(process.env.SONG));
  const peak = Math.max(...renderers().map((p) => p.peak));
  console.log(`threads ${meta.threads} (${meta.provider}, Chromium ${browser.version()}): ${(meta.frames / 44100).toFixed(1)} s song split in ${meta.seconds.toFixed(1)} s (${meta.loadSeconds.toFixed(1)} s of it loading); renderer peak ${peak.toFixed(0)} MB (${before.toFixed(0)} MB before the split); gpu ${await page.evaluate(async () => !!(await navigator.gpu?.requestAdapter().catch(() => null)))}; load ${os.loadavg()[0].toFixed(1)}`);
  await browser.close();
  s.close();
}
