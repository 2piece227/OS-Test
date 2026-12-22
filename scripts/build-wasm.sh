#!/usr/bin/env bash
# Compiles the Rust core to web/emulator.wasm, used by browser and Node alike.
set -euo pipefail
cd "$(dirname "$0")/../core"
cargo build -q --release --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/rvweb_core.wasm ../web/emulator.wasm
echo "web/emulator.wasm: $(stat -c %s ../web/emulator.wasm) bytes"
