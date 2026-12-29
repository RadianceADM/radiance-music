# The public web version (card #1816), stage 1

Static files, no server logic. Open a song from this device, split it into Music and Vocals in the
browser, mix the two, and find it again in the browser's storage. Nothing is uploaded.

## Build and run (on ribs02, never a laptop)

    export CARGO_TARGET_DIR=$PWD/target
    bash site/build.sh        # site/pkg/ (our WASM) and site/vendor/ort/ (onnxruntime-web)
    node site/serve.mjs 8080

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

A page isolated this way can't show AdSense's frames. See card #1816 for how ads and threads can share a site.

## How it is made

| File | What |
|---|---|
| `split-worker.js` | decodes (radiance-web; the browser's decoder for what it can't read), splits (`core/src/spleeter.rs`, the desktop's own), runs the models in onnxruntime-web (WebGPU, else WASM), writes the parts |
| `worklet.js` | radiance-web's mixer in an AudioWorklet |
| `store.js` | the parts in OPFS: `parts/<SHA-256 of the file>/`, 16-bit PCM |
| `app.js` | the test page |

## Tests

`e2e/run.mjs` (end to end) and `e2e/measure.mjs` (split time, peak memory); what they need is at
the top of each. The Rust: `cargo test -p radiance-core -p radiance-web -p radiance-engine`.
