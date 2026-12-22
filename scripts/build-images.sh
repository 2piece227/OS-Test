#!/usr/bin/env bash
# Builds firmware, kernel and root filesystems with Buildroot.
# usage: scripts/build-images.sh base|desktop [make-target...]
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
VARIANT=${1:?base or desktop}; shift || true
BR=$ROOT/build/buildroot
OUT=$ROOT/build/br-out
if [ ! -d "$BR" ]; then
  git clone -q --depth 1 -b 2026.11 https://gitlab.com/buildroot.org/buildroot.git "$BR"
fi
export FORCE_UNSAFE_CONFIGURE=1            # allow building as root in a container
export BR2_DL_DIR=$ROOT/build/dl
mkdir -p "$OUT"
cat "$ROOT/buildroot/configs/rvweb_base_defconfig" > "$OUT/merged_defconfig"
if [ "$VARIANT" = desktop ]; then
  cat "$ROOT/buildroot/configs/rvweb_desktop.fragment" >> "$OUT/merged_defconfig"
fi
make -C "$BR" O="$OUT" BR2_EXTERNAL="$ROOT/buildroot" BR2_DEFCONFIG="$OUT/merged_defconfig" defconfig
make -C "$BR" O="$OUT" "${@:-all}"
