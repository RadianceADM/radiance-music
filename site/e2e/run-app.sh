#!/bin/bash
# On ribs02 (after build.sh): makes the test songs and runs the app's end to end.
set -euo pipefail
cd "$(dirname "$0")/.."
export CHROME=${CHROME:-$(find "$HOME/.cache/ms-playwright" /home/radmin/.cache/ms-playwright -type f \( -name chrome-headless-shell -o -name headless_shell \) 2>/dev/null | head -1)}
export SONGS=${SONGS:-$PWD/e2e/out/songs}
mkdir -p e2e/out
rm -f e2e/out/fail.png
bash e2e/songs.sh "$SONGS"
node e2e/app.mjs
node e2e/sing.mjs
node e2e/free.mjs
