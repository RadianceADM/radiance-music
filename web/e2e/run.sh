#!/bin/bash
# Runs smoke.mjs on ribs02 from the repo root, with Playwright's headless shell.
set -euo pipefail
export PW=${PW:-$(ls -d /srv/build/*/pw/node_modules/playwright-core $PWD/pwtmp/node_modules/playwright-core 2>/dev/null | head -1)}  # else: npm i playwright-core in pwtmp/
export CHROME=$(ls -d /home/radmin/.cache/ms-playwright/chromium_headless_shell-*/chrome-headless-shell-linux64/chrome-headless-shell | tail -1)
echo "$CHROME"
node web/e2e/smoke.mjs
