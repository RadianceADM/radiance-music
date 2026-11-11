#!/bin/bash
# The web player's WASM, built on ribs02 (never the laptop): run from the repo root.
#   export CARGO_TARGET_DIR=$PWD/target; bash web/build.sh
# Needs the wasm32 target and a wasm-bindgen-cli matching the wasm-bindgen crate in Cargo.lock
# (cargo install wasm-bindgen-cli --version <it> --locked --root /srv/build/tools/wasm-bindgen).
set -euo pipefail
cd "$(dirname "$0")/.."
TARGET=${CARGO_TARGET_DIR:-target}
WB=${WASM_BINDGEN:-$(command -v wasm-bindgen || echo /srv/build/tools/wasm-bindgen/bin/wasm-bindgen)}
want=$(awk '/^name = "wasm-bindgen"$/ {getline; gsub(/version = |"/, ""); print; exit}' Cargo.lock)
have=$("$WB" --version | awk '{print $2}')
[ "$want" = "$have" ] || { echo "wasm-bindgen-cli $have does not match the crate $want" >&2; exit 1; }
cargo build -p radiance-web --release --target wasm32-unknown-unknown
mkdir -p rms/web/player
"$WB" --target web --no-typescript --out-dir rms/web/player "$TARGET/wasm32-unknown-unknown/release/radiance_web.wasm"
if command -v wasm-opt >/dev/null; then
    wasm-opt -Oz -o rms/web/player/radiance_web_bg.wasm rms/web/player/radiance_web_bg.wasm
else
    echo "wasm-opt not found: skipped"
fi
echo "gzipped .wasm bytes (limit 2097152):"
gzip -c rms/web/player/radiance_web_bg.wasm | wc -c
