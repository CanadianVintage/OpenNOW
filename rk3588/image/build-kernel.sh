#!/bin/bash
# Builds Armbian's "edge" kernel for the RK3588 with this repository's kernel
# patches (rk3588/image/kernel/*.patch) added on top of Armbian's own, using
# Armbian's build framework. The result is the same set of .deb packages
# Armbian publishes (linux-image, linux-dtb, ...), so the image installs them
# in place of the stock edge kernel.
#
# Usage: build-kernel.sh <output dir>
# Environment: BOARD (default orangepi5-max), ARMBIAN_BUILD_REF (Armbian build
# framework commit to use).
#
# Why: HDR needs the HDMI "Colorspace" connector property, which the RK3588
# HDMI driver doesn't offer yet. See kernel/README.md.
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

# Armbian applies userpatches/kernel/archive/<family>-<version>/*.patch after
# its own patches, in name order. Work out which directory the edge branch
# uses for this board's family from the framework itself.
major_minor=$(sed -n '/^\s*edge)/,/;;/s/.*KERNEL_MAJOR_MINOR="\([0-9.]*\)".*/\1/p' \
  "$work/build/config/sources/families/include/rockchip64_common.inc" | head -n 1)
[[ -n "$major_minor" ]] || { echo "Could not find the edge kernel version in Armbian's config" >&2; exit 1; }
patch_dir="$work/build/userpatches/kernel/archive/rockchip64-$major_minor"
mkdir -p "$patch_dir"
for patch in "$here"/kernel/*.patch; do
  cp "$patch" "$patch_dir/zz-opennow-$(basename "$patch")"
done
# Armbian follows the newest point release, and its pinned patches stop applying
# once a newer one contains the same fixes. Hold the release Stable was built
# with; bump it together with ARMBIAN_BUILD_REF.
kernel_tag=v7.3.6
[[ "$kernel_tag" == "v$major_minor".* ]] || { echo "$kernel_tag is not a $major_minor release" >&2; exit 1; }
mkdir -p "$work/build/userpatches/extensions"
cat > "$work/build/userpatches/extensions/opennow-kernel-tag.sh" <<EOF
function post_family_config__opennow_kernel_tag() {
	declare -g KERNELBRANCH="tag:$kernel_tag"
}
EOF
echo "Building Armbian edge kernel $kernel_tag for $board at armbian/build $ref with:"
ls "$patch_dir"

cd "$work/build"
./compile.sh kernel \
  BOARD="$board" BRANCH=edge \
  KERNEL_CONFIGURE=no KERNEL_GIT=shallow \
  SHARE_LOG=no ENABLE_EXTENSIONS=opennow-kernel-tag

# Armbian writes kernel packages under output/debs (and, in newer versions,
# output/packages-hashed). Keep the image and device tree packages.
found=0
while IFS= read -r -d '' deb; do
  cp "$deb" "$out/"
  found=$((found + 1))
done < <(find output -name 'linux-image-edge-*.deb' -print0 -o -name 'linux-dtb-edge-*.deb' -print0)
[[ $found -ge 2 ]] || { echo "Armbian produced no edge kernel packages" >&2; find output -name '*.deb' >&2; exit 1; }
ls -l "$out"
