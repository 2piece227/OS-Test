#!/usr/bin/env bash
# Builds the pinned riscv-tests ISA suite for the extensions this CPU has.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
T=$ROOT/build/riscv-tests
COMMIT=d11abcf43810c3f3abcb3e033d4b7de165cd07e7
if [ ! -d "$T" ]; then
  git clone -q https://github.com/riscv-software-src/riscv-tests.git "$T"
  git -C "$T" checkout -q "$COMMIT"
  git -C "$T" submodule update -q --init --recursive
fi
[ "$(git -C "$T" rev-parse HEAD)" = "$COMMIT" ] || { echo "wrong riscv-tests commit"; exit 1; }
cd "$T/isa"
names() { make -s -f - <<MK
include rv64$1/Makefrag
all:; @echo \$(rv64$1_sc_tests)
MK
}
list=()
for s in ui um ua uf ud uc mi si; do
  for t in $(names $s); do
    list+=("rv64$s-p-$t")
    case $s in u*) list+=("rv64$s-v-$t");; esac
  done
done
# headers only (string.h for the -v- environment); nothing is linked from it
INC=$(dirname "$(dpkg -L picolibc-riscv64-unknown-elf | grep -m1 'include/string.h')")
OPTS="-static -mcmodel=medany -fvisibility=hidden -nostdlib -nostartfiles -isystem $INC"
make -s -j"$(nproc)" XLEN=64 RISCV_GCC_OPTS="$OPTS" "${list[@]}"
printf '%s\n' "${list[@]}" > "$ROOT/build/riscv-tests.list"
echo "built ${#list[@]} tests"
