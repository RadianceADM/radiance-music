// Static output that works under any base path. After the bundle: the splitter and the player's
// worklet as they are (engine/), the models when they're in models/, and the host's headers. The text
// pages and then the service worker come after (build.sh: pages/build.mjs, sw.mjs).
import fs from "node:fs";
import path from "node:path";
import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

const here = import.meta.dirname;
const out = path.join(here, "dist");

/** While the site has no address (pages/site.json), the app says noindex, as the text pages do. */
const noindex = (): Plugin => ({
  name: "radiance-noindex",
  transformIndexHtml: () => (JSON.parse(fs.readFileSync(path.join(here, "pages/site.json"), "utf8")).url ? [] : [{ tag: "meta", attrs: { name: "robots", content: "noindex" }, injectTo: "head" }]),
});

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
      // Spleeter's MIT notice goes where its models go
      fs.copyFileSync(path.join(here, "spleeter-LICENSE.txt"), path.join(to, "models", "LICENSE.txt"));
      for (const f of ["vocals.fp16.onnx", "accompaniment.fp16.onnx"]) {
        const from = path.join(here, "models", f);
        if (fs.existsSync(from)) fs.copyFileSync(from, path.join(to, "models", f));
        else this.warn(`models/${f} is missing: this build can't split`);
      }
      // the headers a host must send (README.md). The splitter's frame is isolated on its own (threads),
      // the page isn't (ads can come later)
      fs.copyFileSync(path.join(here, "host/htaccess"), path.join(out, ".htaccess"));
      fs.copyFileSync(path.join(here, "host/engine.htaccess"), path.join(to, ".htaccess"));

    },
  };
}

export default defineConfig({
  root: path.join(here, "app"),
  base: "./",
  plugins: [react(), tailwindcss(), noindex(), engine()],
  build: { outDir: out, emptyOutDir: true, target: "es2022", assetsInlineLimit: 0 },
  server: { fs: { allow: [here] } },
});
