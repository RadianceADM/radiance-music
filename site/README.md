# The public web version (card #1816)

Static files, no server logic: the desktop's screens in the browser. Add songs from this device, play,
split and mix them; the library stays in the browser and nothing is uploaded. It also has a shelf of free songs (below).

## Build and run (on ribs02, never a laptop)

    export CARGO_TARGET_DIR=$PWD/target
    bash site/build.sh        # site/pkg/ (our WASM) and site/vendor/ort/ (onnxruntime-web)
    node site/serve.mjs 8080   # the stage 1 test page (site/index.html)

build.sh ends with the app in `site/dist/`: static files that work under any base path.

## The models

Not committed. Put the two files of
[csukuangfj/sherpa-onnx-spleeter-2stems-fp16](https://huggingface.co/csukuangfj/sherpa-onnx-spleeter-2stems-fp16/tree/93ba771920ade509f8cbd6825b1a90856c797e08)
(commit `93ba771`, the desktop's: `engine/src/two_part.rs` has their SHA-256) in `site/models/`:

    site/models/vocals.fp16.onnx
    site/models/accompaniment.fp16.onnx

On ribs02 a copy is in `/srv/build/split-bench/models/sherpa-onnx-spleeter-2stems-fp16/`.

## Headers

Without headers the page works, on one WASM thread. Threads need cross-origin isolation:

    Cross-Origin-Opener-Policy: same-origin
    Cross-Origin-Embedder-Policy: require-corp

A page isolated this way can't show AdSense's frames, so the app's page carries neither: only `engine/`
(the splitter's frame) is served with `Document-Isolation-Policy: isolate-and-credentialless`
(`dist/engine/.htaccess`). Without it the split runs on one thread.

## The app (`app/`)

React, TypeScript, Vite, Tailwind, UI SDK. The words and rules the desktop has (queue, song menu,
library lists, mix, effects) come from `core/` through WASM (`web/src/site.rs`), not rewritten here.

| Where | What |
|---|---|
| `app/src/library.ts`, `db.ts`, `tags.ts` | the library in IndexedDB; a song is the SHA-256 of its file |
| `app/src/player.ts`, `audio.ts` | the queue, the voices, the split queue; the sound |
| `app/src/splitter.ts`, `app/public/engine/` | the splitter's own frame and the player's worklet |
| `app/src/ui/`, `app/src/pages/` | the screens |
| `app/src/sing/`, `app/public/engine/sing-worklet.js`, `sing-worker.js` | Sing: the desktop's page on the browser's mic; the voice chain, key, guide, score and FLAC are `core/`'s through WASM (`web/src/sing.rs`, `flac.rs`) |
| `app/src/strings.ts` | every string the desktop's core doesn't have |
| `sw.template.js`, `vite.config.ts` | the service worker (this site's own files, by version) |

`[data-ad-slot]` marks where an ad may go later (Home and library pages only). They are empty and
hidden, and nothing is loaded.

## Free songs

A hand-picked shelf (Home, `#/free`, credits at `#/credits`), so an empty library isn't a dead end.
The site will carry ads, so only **CC0, public domain by the maker, or CC BY**: never NC, ND, SA or
"personal use", no covers, and only from the artist's or label's own page. No lyrics are bundled.

The catalogue is `app/src/free/catalog.json` (title, artist, licence, the artist's page, date checked,
what was changed, sha256). The audio is never committed: `free.mjs` (run by `build.sh`) fetches what
isn't in `/srv/build/kept/web-free-songs` on ribs02, converts to 128 kbit/s MP3 with ffmpeg, checks
every sha256 and puts the files in `app/public/free/`. To change the songs: check each licence at its
source, edit the catalogue, run `node site/free.mjs --update`.

A free song is in the library's map but in none of its lists until it's played, liked, listed, given
lyrics or kept; its file is fetched from our own address when first needed and kept in IndexedDB (the
service worker leaves `free/` alone).

## Lyrics

Only the person's own: the file's tags, a `.lrc` with the same name (with the song or added later), or
Edit Lyrics. No online lookup: lyrics are copyrighted and the site will carry ads.

## Sing

The mic is asked for only when Sing is pressed, with echo cancellation, noise suppression and auto gain
off, and every track is stopped when Sing closes. Recordings are FLAC in IndexedDB (`takes`).
Where a browser differs from the desktop: the delay is what the browser reports (not measured), an
output can be chosen only where `AudioContext.setSinkId` exists, a recording is saved as a download
and deleted for good (no Trash), and lyrics have line times only (no per-word timing).

## First load

The first visit (an empty library) fetches under 130 KB of JavaScript, gzipped (`e2e/sing.mjs` checks
it). UI SDK parts, the other pages, menus, dialogs and Sing come when first needed: keep them out of
what `main.tsx` imports. The free songs' shelf and catalogue are part of it. A visit to Home with songs
fetches about 204 KB (the other pages and UI SDK parts come at once then).

## Stage 1's parts

| File | What |
|---|---|
| `split-worker.js` | decodes (radiance-web; the browser's decoder for what it can't read), splits (`core/src/spleeter.rs`, the desktop's own), runs the models in onnxruntime-web (WebGPU, else WASM), writes the parts |
| `worklet.js` | radiance-web's mixer in an AudioWorklet |
| `store.js` | the parts in OPFS: `parts/<SHA-256 of the file>/`, 16-bit PCM |
| `app.js` | the test page |

## Tests

All on ribs02, after build.sh:

    (cd site && bun run typecheck && bun run test)   # store, tags, queue wiring (the real core)
    site/e2e/run-app.sh                              # the app, lyrics and Sing (fake mic), the free songs; axe included
    node site/e2e/run.mjs                            # the splitter against the desktop's parts

`e2e/shots.mjs` screenshots every screen at four widths; `e2e/measure.mjs` measures split time and
memory. What each needs is at its top. The Rust: `cargo test -p radiance-core -p radiance-web -p radiance-engine`.
