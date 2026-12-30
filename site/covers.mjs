// The free songs' covers: ours, one per album, made at build time (never committed). Soft colours,
// round shapes and the album's name in Poppins. The artist's album art isn't used: his site doesn't
// say it is under the songs' licence.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const here = import.meta.dirname;
const out = path.join(here, "app/public/covers");
const font = path.join(here, "node_modules/@fontsource/poppins/files/poppins-latin-700-normal.woff2");
const { songs } = JSON.parse(fs.readFileSync(path.join(here, "app/src/free/catalog.json"), "utf8"));
// (the same rule as app/src/free/cover.ts)
const name = (album) => `${album.toLowerCase().replace(/[^a-z0-9]+/g, "-")}.webp`;
// two soft colours each, dark enough for white words
const COLOURS = [["b4643c", "5a2f4e"], ["3f6f8f", "27355c"], ["5d7a52", "24484a"], ["8a5a86", "33305e"], ["a8803a", "6b3a2e"], ["4a7f7a", "2c3f66"], ["a35a63", "4b2f55"], ["59649a", "2a4257"], ["7d7048", "34503d"]];

/** The name in lines of at most about 13 letters. */
const lines = (words) => words.split(" ").reduce((all, w) => (all.length && `${all.at(-1)} ${w}`.length <= 13 ? [...all.slice(0, -1), `${all.at(-1)} ${w}`] : [...all, w]), []);

fs.rmSync(out, { recursive: true, force: true });
fs.mkdirSync(out, { recursive: true });
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "covers-"));
const albums = [...new Set(songs.map((s) => s.album))];
albums.forEach((album, i) => {
  const [a, b] = COLOURS[i % COLOURS.length].map((c) => [0, 2, 4].map((at) => parseInt(c.slice(at, at + 2), 16)));
  // two faint round glows, placed by the album's turn
  const glow = (x, y, r, k) => `${k}*exp(-((X-${x})*(X-${x})+(Y-${y})*(Y-${y}))/${2 * r * r})`;
  const glows = `${glow(90 + ((i * 137) % 330), 80 + ((i * 71) % 90), 95, 46)}+${glow(420 - ((i * 97) % 300), 430 - ((i * 53) % 80), 130, 30)}`;
  const channel = (n) => `'${a[n]}+(${b[n] - a[n]})*(X+Y)/1022+${glows}'`;
  const words = lines(album);
  const size = Math.min(58, Math.floor(820 / Math.max(...words.map((w) => w.length))));
  const text = words.map((w, n) => {
    const file = path.join(tmp, `${i}-${n}.txt`);
    fs.writeFileSync(file, w);
    return `drawtext=fontfile=${font}:textfile=${file}:fontsize=${size}:fontcolor=white:x=(w-text_w)/2:y=${256 - (words.length * 72) / 2 + n * 72}+(72-${size})/2`;
  });
  execFileSync("ffmpeg", [
    "-nostdin", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=black:s=512x512:d=1",
    "-vf", [`format=gbrp`, `geq=r=${channel(0)}:g=${channel(1)}:b=${channel(2)}`, ...text].join(","),
    "-frames:v", "1", "-c:v", "libwebp", "-quality", "82", path.join(out, name(album)),
  ]);
});
fs.rmSync(tmp, { recursive: true, force: true });
console.log(`${albums.length} covers, ${(albums.reduce((n, a) => n + fs.statSync(path.join(out, name(a))).size, 0) / 1024).toFixed(0)} KB`);
