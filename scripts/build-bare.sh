#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p build/bare
riscv64-unknown-elf-gcc -march=rv64gc_zicsr -mabi=lp64d -mcmodel=medany -O2 -ffreestanding \
  -nostdlib -nostartfiles -static -Wl,--no-warn-rwx-segments -T tests/bare/link.ld \
  tests/bare/start.S tests/bare/devices.c -o build/bare/devices.elf
riscv64-unknown-elf-gcc -march=rv64gc_zicsr -mabi=lp64d -mcmodel=medany -O2 -ffreestanding -fno-tree-loop-distribute-patterns \
  -nostdlib -nostartfiles -static -Wl,--no-warn-rwx-segments -T tests/bare/link.ld \
  tests/bare/start.S tests/bench/bench.c -o build/bare/bench.elf
