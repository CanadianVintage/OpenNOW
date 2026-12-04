#!/bin/bash
# Runs the kernel's HDMI/DRM KUnit tests for the FRL sandbox in QEMU (arm64).
#
# Takes a plain Linux v7.4-rc5 checkout (the tag Armbian's 7.4 kernel uses) and
# an armbian/build checkout, then applies the same patch stack the sandbox
# kernel gets: Armbian's rockchip64-7.4 patches, the graphics-tree backports
# (kernel/backports/), Collabora's FRL series (kernel/collabora/) and our own
# patches (kernel/opennow/). It then runs the DRM test suites, which cover the
# FRL helpers, link-rate choice, mode validation and our own policies. No
# RK3588 hardware is emulated: this proves the logic, not the HDMI signal.
#
# Usage: kunit.sh <linux v7.4-rc5 dir> <armbian/build dir> [extra kunit.py args]
# Needs: gcc for arm64 (native or aarch64-linux-gnu-), qemu-system-aarch64,
# python3, flex, bison, bc, patch.
set -euo pipefail

src=$(realpath "${1:?usage: kunit.sh <linux dir> <armbian/build dir>}")
armbian=$(realpath "${2:?usage: kunit.sh <linux dir> <armbian/build dir>}")
shift 2
here=$(cd "$(dirname "$0")" && pwd)

if [[ $(uname -m) == aarch64 ]]; then
  cross=${CROSS_COMPILE:-}
else
  cross=${CROSS_COMPILE:-aarch64-linux-gnu-}
fi

git_c=(git -c user.name=sandbox -c user.email=sandbox@localhost)

cd "$src"
if [[ ! -e .opennow-sandbox-patched ]]; then
  # Armbian's own patches: applied like its patcher does (git apply, falling
  # back to patch with fuzz), then committed as one commit.
  fail=0
  for p in $(ls "$armbian"/patch/kernel/archive/rockchip64-7.4/*.patch | sort); do
    git apply -q "$p" 2>/dev/null \
      || patch -p1 -s -N --no-backup-if-mismatch -F3 < "$p" >/dev/null \
      || { echo "Armbian patch failed: $p" >&2; fail=1; }
  done
  [[ $fail -eq 0 ]] || exit 1
  git add -A
  "${git_c[@]}" commit -q -m "Armbian rockchip64-7.4 patches"

  "${git_c[@]}" am -q --keep-cr \
    "$here"/kernel/backports/*.patch \
    "$here"/kernel/collabora/*.patch \
    "$here"/kernel/opennow/*.patch
  touch .opennow-sandbox-patched
fi

# drivers/gpu/drm/tests/.kunitconfig builds the DRM core tests, which include
# the HDMI state helper, FRL helper, connector, bridge and EDID suites.
./tools/testing/kunit/kunit.py run \
  --arch=arm64 ${cross:+--cross_compile="$cross"} \
  --kunitconfig=drivers/gpu/drm/tests \
  --build_dir=.kunit-arm64 --jobs="$(nproc)" --timeout=1800 \
  "$@"
