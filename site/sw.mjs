// Last step of the build (after vite and pages/build.mjs): the service worker, with the list of the
// files it fetches at install (the app and the text pages) and a version made of their contents; and
// the long caching of the folders whose names are hashed.
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { MODELS } from "./store.js";

const here = import.meta.dirname;
const out = path.resolve(process.argv[2] ?? path.join(here, "dist"));
for (const d of ["assets", "pages-assets"]) fs.copyFileSync(path.join(here, "host/hashed.htaccess"), path.join(out, d, ".htaccess"));

const all = fs
  .readdirSync(out, { recursive: true, withFileTypes: true })
  .filter((e) => e.isFile())
  .map((e) => path.relative(out, path.join(e.parentPath, e.name)).split(path.sep).join("/"))
  .filter((f) => f !== "sw.js")
  .sort();
// the app's own files and the pages, fetched at install; engine/ is kept as it's first used
const shell = all
  .filter((f) => !/^(engine|free)\//.test(f) && !/(\.wasm|\.woff|\.htaccess|\.xml|robots\.txt)$/.test(f))
  // (a page is asked for by its folder)
  .map((f) => (f.endsWith("/index.html") ? f.slice(0, -"index.html".length) : f))
  // (the player's worklet is fetched past the service worker on some browsers: kept from the start;
  // the splitter's frame too, so an update can't leave an older one of it to be used offline)
  .concat(["split.html", "split.js", "split-worker.js", "store.js", "pkg/radiance_web_bg.wasm", "pkg/radiance_web.js", "app-worklet.js", "worklet.js", "polyfill.js", "sing-worklet.js", "sing-worker.js"].map((f) => `engine/${f}`));
const template = fs.readFileSync(path.join(here, "sw.template.js"), "utf8");
// (each page says which build it is, so the worker knows one that isn't its own)
const STAMP = /<meta name="radiance-build" content="[0-9a-f]*">\n/;
const pages = all.filter((f) => f.endsWith(".html")).map((f) => path.join(out, f));
for (const f of pages) fs.writeFileSync(f, fs.readFileSync(f, "utf8").replace(STAMP, ""));
const hash = createHash("sha256").update(template);
for (const f of all) if (!/(^|\/)(models|free)\//.test(f)) hash.update(f).update(fs.readFileSync(path.join(out, f)));
const version = hash.digest("hex").slice(0, 16);
for (const f of pages) {
  const html = fs.readFileSync(f, "utf8");
  if (!html.includes("</head>")) throw new Error(`${f}: no </head> to say the build in`);
  fs.writeFileSync(f, html.replace("</head>", `<meta name="radiance-build" content="${version}">\n</head>`));
}
const sw = template
  .replace("__VERSION__", version)
  .replace("__MODELS__", MODELS.slice(0, 12))
  .replace('["__SHELL__"]', JSON.stringify(["./", ...shell]));
fs.writeFileSync(path.join(out, "sw.js"), sw);
console.log(`service worker: ${shell.length + 1} files at install`);
