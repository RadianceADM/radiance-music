#!/bin/bash
# The public web version's build, on ribs02 (never a laptop). From anywhere:
#   export CARGO_TARGET_DIR=$PWD/target; bash site/build.sh
# Makes site/dist/ (the app), from site/pkg/ (radiance-web as WASM, with the split) and site/vendor/ort/ (onnxruntime-web's
# files, from bun.lock), and the free songs (free.mjs). Needs what web/build.sh needs, and bun. The models go in site/models/.
set -euo pipefail
cd "$(dirname "$0")/.."
TARGET=${CARGO_TARGET_DIR:-target}
BUN=${BUN:-$(command -v bun || echo /srv/build/tools/bun-1.5.0/bun)}
WB=${WASM_BINDGEN:-$(command -v wasm-bindgen || echo /srv/build/tools/wasm-bindgen/bin/wasm-bindgen)}
want=$(awk '/^name = "wasm-bindgen"$/ {getline; gsub(/version = |"/, ""); print; exit}' Cargo.lock)
have=$("$WB" --version | awk '{print $2}')
[ "$want" = "$have" ] || { echo "wasm-bindgen-cli $have does not match the crate $want" >&2; exit 1; }
# simd128 makes the FFTs several times faster; every browser with AudioWorklet and OPFS has it
RUSTFLAGS="${RUSTFLAGS:-} -C target-feature=+simd128" cargo build -p radiance-web --release --features split --target wasm32-unknown-unknown
rm -rf site/pkg site/vendor && mkdir -p site/pkg site/vendor/ort
"$WB" --target web --no-typescript --remove-name-section --remove-producers-section --out-dir site/pkg "$TARGET/wasm32-unknown-unknown/release/radiance_web.wasm"
if command -v wasm-opt >/dev/null; then
    wasm-opt -O3 -o site/pkg/radiance_web_bg.wasm site/pkg/radiance_web_bg.wasm
else
    echo "wasm-opt not found: skipped"
fi
(cd site && "$BUN" install --frozen-lockfile)
ORT=site/node_modules/onnxruntime-web
# (each bundle loads its own .mjs glue and .wasm from wasmPaths)
cp $ORT/dist/{ort.wasm.bundle.min.mjs,ort-wasm-simd-threaded.mjs,ort-wasm-simd-threaded.wasm} site/vendor/ort/
cp $ORT/dist/{ort.webgpu.bundle.min.mjs,ort-wasm-simd-threaded.asyncify.mjs,ort-wasm-simd-threaded.asyncify.wasm} site/vendor/ort/
echo "gzipped bytes of our .wasm:"; gzip -c site/pkg/radiance_web_bg.wasm | wc -c
# the free songs: fetched once, checked by sha256, never in git
"$BUN" site/free.mjs
# our own plain covers for the free songs' albums
"$BUN" site/covers.mjs
# the app (site/dist): static files, any base path
(cd site && "$BUN" run typecheck && "$BUN" run build)
# the text pages into dist, then the service worker that keeps the app and them
(cd site && node pages/build.mjs && node sw.mjs)
