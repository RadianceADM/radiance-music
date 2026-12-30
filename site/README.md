# The public web version (card #1816)

Static files, no server logic: the desktop's screens in the browser. Add songs from this device, play,
split and mix them; the library stays in the browser and nothing is uploaded. It also has a shelf of free songs (below).

## Build and run (on ribs02, never a laptop)

    export CARGO_TARGET_DIR=$PWD/target
    bash site/build.sh        # site/pkg/ (our WASM) and site/vendor/ort/ (onnxruntime-web)
    node site/serve.mjs 8080   # the stage 1 test page (site/index.html)

build.sh ends with the whole site in `site/dist/` (static files that work under any base path): the app,
then the text pages (`pages/build.mjs`), then the service worker (`sw.mjs`), which keeps both for offline.
While `pages/site.json`'s `url` is empty, the app and every page say `noindex`.

## The models

Not committed. Put the two files of
[csukuangfj/sherpa-onnx-spleeter-2stems-fp16](https://huggingface.co/csukuangfj/sherpa-onnx-spleeter-2stems-fp16/tree/93ba771920ade509f8cbd6825b1a90856c797e08)
(commit `93ba771`, the desktop's: `engine/src/two_part.rs` has their SHA-256) in `site/models/`:

    site/models/vocals.fp16.onnx
    site/models/accompaniment.fp16.onnx

On ribs02 a copy is in `/srv/build/split-bench/models/sherpa-onnx-spleeter-2stems-fp16/`.

## What a host must support

A preview or live host needs all of this. The files that ask for it are `host/*htaccess`, copied into
`dist/` by the build (Apache or LiteSpeed; elsewhere, set the same headers by hand).

1. **HTTPS** on its own name. The service worker, the mic, `crypto` and storage need a secure page.
2. **Static files only**, with `index.html` served for a folder and `folder` redirected to `folder/`.
3. **`.htaccess`** read (`AllowOverride`) with `mod_headers`. No rewrite rules are used.
4. **Types**: `.js` `.mjs` `text/javascript`, `.wasm` `application/wasm` (required for the WASM),
   `.webmanifest`, `.svg`, `.webp`, `.woff2`, `.mp3` `audio/mpeg`, `.onnx` `application/octet-stream`.
5. **Headers**, per folder:
   | Where | Header |
   |---|---|
   | everything | `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `Permissions-Policy: microphone=(self)`, `Cache-Control: no-cache` |
   | `*.html`, `*.js`, `*.mjs` | `Content-Security-Policy` as in `host/htaccess` (a worker takes its own response's, not its page's) |
   | `assets/`, `pages-assets/` | `Cache-Control: public, max-age=31536000, immutable` |
   | `*.mp3` | `Cache-Control: public, max-age=86400` |
   | `engine/` | `Document-Isolation-Policy: isolate-and-credentialless`, `X-Robots-Tag: noindex` |
6. **No COOP/COEP on the whole site** (an isolated page can't show AdSense's frames). Only `engine/`, the
   splitter's frame, is isolated; without its header the split runs on one thread.
7. **Files up to 29 MB** (onnxruntime's `.wasm`; each model is 20 MB), and `.onnx`, `.wasm` and `.mp3`
   not blocked or rewritten. Gzip or Brotli for `.js`, `.wasm`, `.css` and `.html` is worth having.
8. **Room and traffic**: the build is about 152 MB (free songs 72 MB, models 39 MB, onnxruntime 44 MB),
   about 210 files. A first visit is small; a first split downloads about 40 MB of models plus the runtime.
9. A CDN or host must not inject scripts or change the files (the CSP allows this site's own only).

`node site/serve.mjs` sends none of these by itself; the tests pass their own. To test a real host's
headers, see [Against a real host](#against-a-real-host).

## Updates and offline

The service worker (`sw.template.js`, made by `sw.mjs`) is registered once the app is up. At install it
takes hashed names (`assets/`, `pages-assets/`) from the browser's cache and asks the host about every
other file (a 304 when unchanged). `sw.mjs` stamps each page with the build's version
(`<meta name="radiance-build">`); a worker that receives a page with another version stops answering
fixed names from its own copy, so the first visit after a deploy gets the new build whole.

Limits: a tab left open across an update gets the new fixed-name files (`engine/`) with its old code
until it's reloaded. A worker older than this rule serves its old fixed-name files to the new page once.

## Ads and the library (design note; no ad code exists)

The library (songs, lyrics, recordings) is in this origin's IndexedDB and OPFS. Browsers separate that
storage [by origin](https://developer.mozilla.org/en-US/docs/Web/Security/Same-origin_policy), not by
script: an AdSense script placed in the app's page runs as this origin and could technically read all of
it. Hiding it is not possible from inside that page. The options:

| Option | Keeps ads from the library | AdSense rules | Cost and risk |
|---|---|---|---|
| A. Ads in the app's page (the `data-ad-slot` places) | No: trust in Google's code and policies only | Allowed, subject to the content and placement rules | Simplest. The Privacy draft has to say what it now says |
| B. App on one origin, ads in an iframe of another origin | Yes | **Not allowed.** The [policy FAQ](https://support.google.com/adsense/answer/3394713?hl=en): "you're not allowed to place ads in a frame within another page" | Rules it out; don't build it |
| C. A page with ads on one origin that frames the whole app from another | Yes | Unclear, ask Google first. The [program policies](https://support.google.com/adsense/answer/48182?hl=en) forbid ads on pages that frame others' content without permission (ours would be permitted); [the code rules](https://support.google.com/adsense/answer/1354736) forbid using IFRAMEs to manipulate targeting, and the outer page would have little content of its own | The app's storage in a frame is [partitioned by the top-level site](https://developer.mozilla.org/en-US/docs/Web/Privacy/Guides/State_Partitioning); the mic, isolation and offline would all need re-testing |
| D. Ads only on the text pages, which move to another origin (the app stays ad-free) | Yes | Allowed, as ordinary content pages | Ad income from the pages only. Links between app and pages become cross-origin; each needs its own host name |

Recommended: **D**. It is the only one that is both certainly allowed and keeps the promise "ad code
can't read your library". Ads only on the text pages **on the same origin** would not do it: a script on
any page of an origin can read that origin's storage. Sources read on 2026-12-30.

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

Their covers are our own plain ones, one per album, made by `covers.mjs` at build time (the artist's
album art isn't used: nothing seen says it is under the same licence).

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

Both a first visit (about 101 KB) and a return with songs (about 103 KB) fetch under 130 KB of
JavaScript, gzipped, until the person does something (`e2e/sing.mjs`, `e2e/app.mjs` check it). With
their first move, touch or key, a library with songs gets the UI SDK's tooltips, sliders and song menu
(`ui/extras.ts`; about 180 KB then, from the service worker's copy). The other pages, the main menu,
dialogs and Sing come when opened: keep them out of what `main.tsx` imports.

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

The pages' own: `node --test site/pages/test/pages.test.mjs` and `node site/pages/test/browser.mjs`
(`bun install` in `site/pages` first). The update from one build to the next: `node site/e2e/update.mjs`
(`OLD=<a finished build>` starts from that one).

### Against a real host

`app.mjs`, `sing.mjs`, `free.mjs` and `pages/test/browser.mjs` take `HOST=<address>/`, a running host of
this build of `site/dist` with its own headers; they then start no server of their own (`free.mjs` fakes
its failing song in the browser). Two more need one, an Apache with the `.htaccess` files (on ribs02:
the `httpd:2.4` image with `podman`, `AllowOverride All`, the build in a folder under a parent
`.htaccess` like the live site's):

    HOST=<address>/ node site/e2e/csp.mjs                     # workers can't reach another origin
    HOST=<address>/ DIR=<the folder it serves> node site/e2e/update.mjs    # (it replaces DIR's files)
    HOST=<address>/ LOG=<access log, "%O %>s %U"> node site/e2e/bytes.mjs  # what a first visit costs

`e2e/shots.mjs` screenshots every screen at four widths; `e2e/measure.mjs` measures split time and
memory. What each needs is at its top. The Rust: `cargo test -p radiance-core -p radiance-web -p radiance-engine`.
