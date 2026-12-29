// A static file server for this folder, for development and the tests: no logic, only the headers
// the page needs. `node site/serve.mjs [port]`; `--no-isolation` leaves out COOP/COEP (one thread).
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const root = path.dirname(fileURLToPath(import.meta.url));
export const ISOLATED = { "Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp" };
const TYPES = { ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".mjs": "text/javascript", ".css": "text/css", ".wasm": "application/wasm", ".json": "application/json", ".onnx": "application/octet-stream", ".svg": "image/svg+xml", ".png": "image/png", ".woff2": "font/woff2", ".webmanifest": "application/manifest+json" };

/** Serves `root` on 127.0.0.1. `headers(path)` adds headers; `extra(req, res)` may answer first. */
export async function serve({ port = 0, headers = () => ISOLATED, extra, dir = root, prefix = "/" } = {}) {
  const server = http.createServer((req, res) => {
    const url = new URL(req.url, "http://x");
    if (extra?.(url, res, req)) return;
    // `prefix`: served below a base path, as a site in a folder is
    const under = url.pathname.startsWith(prefix) ? url.pathname.slice(prefix.length - 1) : null;
    const name = under?.endsWith("/") ? under + "index.html" : (under ?? "/..");
    const file = path.join(dir, path.normalize(decodeURIComponent(name)));
    if (!file.startsWith(dir + path.sep) || /[\\/](node_modules|e2e)[\\/]/.test(file) || !fs.existsSync(file) || !fs.statSync(file).isFile()) {
      res.writeHead(404);
      return res.end();
    }
    res.writeHead(200, { "Content-Type": TYPES[path.extname(file)] || "application/octet-stream", "Content-Length": fs.statSync(file).size, "Cache-Control": "no-cache", ...headers(url.pathname) });
    fs.createReadStream(file).pipe(res);
  });
  await new Promise((r) => server.listen(port, "127.0.0.1", r));
  return server;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const plain = process.argv.includes("--no-isolation");
  const server = await serve({ port: Number(process.argv[2]) || 8080, headers: () => (plain ? {} : ISOLATED) });
  console.log(`http://127.0.0.1:${server.address().port}/`);
}
