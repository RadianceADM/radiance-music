// The free songs (app/src/free/catalog.json): fetched from the artist's own site, checked, converted
// and put in app/public/free/ for the build. Never committed. Originals and converted copies are kept
// in FREE_KEPT (ribs02: /srv/build/kept/web-free-songs), so a build asks the artist's site only for
// what isn't there, and nothing kept is ever deleted.
//   node site/free.mjs            what build.sh runs: every sha256 must match the catalogue
//   node site/free.mjs --update   after picking songs: writes sha256, size and length into it
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const CATALOG = path.join(here, "app/src/free/catalog.json");
const out = path.join(here, "app/public/free");
const kept = process.env.FREE_KEPT || (fs.existsSync("/srv/build/kept") ? "/srv/build/kept/web-free-songs" : path.join(here, ".free-kept"));
const update = process.argv.includes("--update");

const catalog = JSON.parse(fs.readFileSync(CATALOG, "utf8"));
const sha = (f) => createHash("sha256").update(fs.readFileSync(f)).digest("hex");
const is = (f, want) => !!want && fs.existsSync(f) && sha(f) === want;
for (const d of [out, path.join(kept, "originals"), path.join(kept, "served")]) fs.mkdirSync(d, { recursive: true });

async function original(song) {
  const file = path.join(kept, "originals", song.file);
  if (fs.existsSync(file)) {
    if (song.sourceSha256 && !is(file, song.sourceSha256)) throw new Error(`${file} isn't the file the catalogue names (sha256)`);
    return file;
  }
  console.log(`fetching ${song.download}`);
  const res = await fetch(song.download, { headers: { "User-Agent": "radiance-music-site-build" } });
  if (!res.ok) throw new Error(`${song.download}: ${res.status}`);
  const bytes = Buffer.from(await res.arrayBuffer());
  const got = createHash("sha256").update(bytes).digest("hex");
  if (song.sourceSha256 && got !== song.sourceSha256) throw new Error(`${song.download} has changed (sha256 ${got}): check the song and its licence again`);
  fs.writeFileSync(file, bytes);
  return file;
}

function convert(song, from, to) {
  const tag = (k, v) => ["-metadata", `${k}=${v}`];
  execFileSync("ffmpeg", [
    "-nostdin", "-loglevel", "error", "-y", "-i", from, "-map", "0:a:0", "-map_metadata", "-1", "-threads", "1",
    "-c:a", "libmp3lame", "-b:a", "128k", "-fflags", "+bitexact", "-flags:a", "+bitexact", "-id3v2_version", "3",
    ...tag("title", song.title), ...tag("artist", song.artist), ...tag("album", song.album), ...tag("genre", song.genre),
    ...tag("comment", `${song.licence} ${song.licenceUrl} Source: ${song.source}`), "-f", "mp3", to,
  ]);
}

for (const song of catalog.songs) {
  const served = path.join(out, song.file);
  if (!update && is(served, song.sha256)) continue;
  const cached = path.join(kept, "served", song.file);
  if (!update && is(cached, song.sha256)) {
    fs.copyFileSync(cached, served);
    continue;
  }
  const from = await original(song);
  convert(song, from, served);
  if (update) {
    song.sourceSha256 = sha(from);
    song.sha256 = sha(served);
    song.size = fs.statSync(served).size;
    song.seconds = Math.round(Number(execFileSync("ffprobe", ["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", served])));
  } else if (!is(served, song.sha256)) {
    throw new Error(`${song.file}: converting gave another file than the catalogue's (another ffmpeg?). Bring back ${cached}, or run free.mjs --update`);
  }
  fs.copyFileSync(served, cached);
}
// only the catalogue's songs go into the build
for (const f of fs.readdirSync(out)) if (!catalog.songs.some((s) => s.file === f)) fs.rmSync(path.join(out, f));
if (update) fs.writeFileSync(CATALOG, JSON.stringify(catalog, null, 1) + "\n");
const total = catalog.songs.reduce((n, s) => n + s.size, 0);
console.log(`${catalog.songs.length} free songs, ${(total / 1e6).toFixed(1)} MB (kept in ${kept})`);
if (total > 100e6) throw new Error("the free songs are over 100 MB");
