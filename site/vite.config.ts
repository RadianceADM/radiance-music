// Static output that works under any base path. After the bundle: the splitter and the player's
// worklet as they are (engine/), the models when they're in models/, and the service worker with the
// list of this build's files.
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { MODELS } from "./store.js";

const here = import.meta.dirname;
const out = path.join(here, "dist");

const walk = (dir: string): string[] => fs.readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(path.join(dir, e.name)) : [path.join(dir, e.name)]));

function engine(): Plugin {
  return {
    name: "radiance-engine",
    apply: "build",
    closeBundle() {
      const to = path.join(out, "engine");
      // the page passes the core's wasm itself (engine/pkg): the bundler's copy is never asked for
      for (const f of fs.readdirSync(path.join(out, "assets"))) if (f.endsWith(".wasm")) fs.rmSync(path.join(out, "assets", f));
      for (const f of ["split-worker.js", "store.js", "worklet.js", "polyfill.js"]) fs.copyFileSync(path.join(here, f), path.join(to, f));
      for (const d of ["pkg", "vendor"]) fs.cpSync(path.join(here, d), path.join(to, d), { recursive: true });
      fs.mkdirSync(path.join(to, "models"), { recursive: true });
      for (const f of ["vocals.fp16.onnx", "accompaniment.fp16.onnx"]) {
        const from = path.join(here, "models", f);
        if (fs.existsSync(from)) fs.copyFileSync(from, path.join(to, "models", f));
        else this.warn(`models/${f} is missing: this build can't split`);
      }
      // the splitter's frame is isolated on its own (threads), the page isn't (ads can come later)
      fs.writeFileSync(path.join(to, ".htaccess"), 'Header set Document-Isolation-Policy "isolate-and-credentialless"\n');

      // the app's own files, fetched at install; engine/ is kept as it's first used
      const shell = walk(out)
        .map((f) => path.relative(out, f).split(path.sep).join("/"))
        .filter((f) => !f.startsWith("engine/") && !f.startsWith("free/") && !f.endsWith(".wasm") && !/\.woff$/.test(f) && f !== "sw.js")
        // (the player's worklet is fetched past the service worker on some browsers: kept from the start)
        .concat(["pkg/radiance_web_bg.wasm", "pkg/radiance_web.js", "app-worklet.js", "worklet.js", "polyfill.js", "sing-worklet.js", "sing-worker.js"].map((f) => `engine/${f}`))
        .sort();
      const hash = createHash("sha256");
      for (const f of walk(out).filter((f) => !f.includes(`${path.sep}models${path.sep}`) && !f.includes(`${path.sep}free${path.sep}`)).sort()) hash.update(path.relative(out, f)).update(fs.readFileSync(f));
      const sw = fs
        .readFileSync(path.join(here, "sw.template.js"), "utf8")
        .replace("__VERSION__", hash.digest("hex").slice(0, 16))
        .replace("__MODELS__", MODELS.slice(0, 12))
        .replace('["__SHELL__"]', JSON.stringify(["./", ...shell]));
      fs.writeFileSync(path.join(out, "sw.js"), sw);
    },
  };
}

export default defineConfig({
  root: path.join(here, "app"),
  base: "./",
  plugins: [react(), tailwindcss(), engine()],
  build: { outDir: out, emptyOutDir: true, target: "es2022", assetsInlineLimit: 0 },
  server: { fs: { allow: [here] } },
});
