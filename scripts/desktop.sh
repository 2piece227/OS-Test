#!/usr/bin/env bash
# Rebuilds the desktop image and packs it for the web page.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p build
scripts/build-images.sh desktop "$@" > build/br-desktop.log 2>&1 || { tail -30 build/br-desktop.log; exit 1; }
node scripts/pack-images.mjs desktop
node scripts/record-preload.mjs
