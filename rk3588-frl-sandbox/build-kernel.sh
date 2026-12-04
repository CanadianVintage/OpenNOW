#!/bin/bash
# Builds the FRL sandbox kernel: Armbian's Linux 7.4 kernel for the RK3588,
# plus the newer graphics-tree commits it needs (kernel/backports/),
# Collabora's unreleased HDMI 2.1 FRL work (kernel/collabora/) and our own
# changes on top (kernel/opennow/), using Armbian's build framework.
#
# The packages come out named like Armbian's "edge" kernel
# (linux-image-edge-rockchip64, linux-dtb-edge-rockchip64), so the existing
# image builder can install them unchanged. They hold a 7.4 kernel, not the
# 7.3 one the beta image ships. This script never touches rk3588/image/.
#
# Usage: build-kernel.sh <output dir>
# Environment: BOARD (default orangepi5-max), ARMBIAN_BUILD_REF (armbian/build
# commit; it must have the "bleedingedge" 7.4 kernel), WORK_DIR (optional).
set -euo pipefail

out=$(realpath -m "${1:?usage: build-kernel.sh <output dir>}")
here=$(cd "$(dirname "$0")" && pwd)
board=${BOARD:-orangepi5-max}
ref=${ARMBIAN_BUILD_REF:?set ARMBIAN_BUILD_REF to an armbian/build commit}
work=${WORK_DIR:-$(mktemp -d)}

mkdir -p "$out"
if [[ ! -d "$work/build/.git" ]]; then
  git init -q "$work/build"
  git -C "$work/build" remote add origin https://github.com/armbian/build
fi
git -C "$work/build" fetch -q --depth 1 origin "$ref"
git -C "$work/build" checkout -q --force FETCH_HEAD

# Armbian only builds 7.4 as its "bleedingedge" branch, which the Orange Pi 5
# Max doesn't list. Point the "edge" branch at the bleedingedge kernel
# instead (version, kernel config and patch directory), so the board accepts
# it and the packages keep the edge names the image builder expects.
family_inc="$work/build/config/sources/families/include/rockchip64_common.inc"
bleeding=$(sed -n '/^\s*bleedingedge)/,/;;/s/.*KERNEL_MAJOR_MINOR="\([0-9.]*\)".*/\1/p' "$family_inc" | head -n 1)
[[ "$bleeding" == 7.4 ]] || { echo "armbian/build $ref has no 7.4 bleedingedge kernel (found '$bleeding')" >&2; exit 1; }
sed -i '/^\s*edge)/,/;;/{
  s/KERNEL_MAJOR_MINOR="[0-9.]*"/KERNEL_MAJOR_MINOR="7.4"/
  s/LINUXCONFIG=.*/LINUXCONFIG="linux-rockchip64-bleedingedge"/
}' "$family_inc"
sed -n '/^\s*edge)/,/;;/p' "$family_inc"
# The 7.4 config file is named after bleedingedge; keep that name for edge.
[[ -f "$work/build/config/kernel/linux-rockchip64-bleedingedge.config" ]] \
  || { echo "Missing Armbian's 7.4 kernel config" >&2; exit 1; }

# Armbian applies userpatches/kernel/archive/<family>-<version>/*.patch after
# its own, in name order: the graphics-tree backports Collabora's branch sits
# on, then Collabora's series, then ours.
patch_dir="$work/build/userpatches/kernel/archive/rockchip64-7.4"
rm -rf "$patch_dir"
mkdir -p "$patch_dir"
for patch in "$here"/kernel/backports/*.patch; do
  cp "$patch" "$patch_dir/zz-0-backport-$(basename "$patch")"
done
for patch in "$here"/kernel/collabora/*.patch; do
  cp "$patch" "$patch_dir/zz-1-collabora-$(basename "$patch")"
done
for patch in "$here"/kernel/opennow/*.patch; do
  cp "$patch" "$patch_dir/zz-2-opennow-$(basename "$patch")"
done
echo "Building the FRL sandbox kernel (Armbian 7.4) for $board at armbian/build $ref with:"
ls "$patch_dir"

cd "$work/build"
./compile.sh kernel \
  BOARD="$board" BRANCH=edge \
  KERNEL_CONFIGURE=no KERNEL_GIT=shallow \
  SHARE_LOG=no

found=0
while IFS= read -r -d '' deb; do
  cp "$deb" "$out/"
  found=$((found + 1))
done < <(find output -name 'linux-image-edge-*.deb' -print0 -o -name 'linux-dtb-edge-*.deb' -print0)
[[ $found -ge 2 ]] || { echo "Armbian produced no kernel packages" >&2; find output -name '*.deb' >&2; exit 1; }
ls -l "$out"
