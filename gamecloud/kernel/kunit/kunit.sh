#!/bin/bash
# Runs the kernel's DRM self-tests (KUnit) on the GameCloud kernel's source,
# in an emulated arm64 machine. This checks the HDMI 2.1 FRL, VRR and colour
# logic, not the HDMI signal itself.
#
# It applies the same patches as build.sh, then the test-only patches in this
# folder: the tests that go with the kept patches but aren't needed to build
# the kernel. They are applied here only, never in the real build.
#
# Usage: kunit.sh <linux source at the SOURCES tag> [kunit.py options]...
set -euo pipefail

src=$(realpath "${1:?usage: kunit.sh <linux source dir> [kunit.py options]...}")
shift
here=$(cd "$(dirname "$0")" && pwd)
kernel=$(dirname "$here")

if [[ $(uname -m) == aarch64 ]]; then
  cross=${CROSS_COMPILE:-}
else
  cross=${CROSS_COMPILE:-aarch64-linux-gnu-}
fi

cd "$src"
if [[ ! -e .gamecloud-kunit-patched ]]; then
  for dir in "$kernel"/patches/*/ "$here"/; do
    while IFS= read -r patch; do
      git apply --index "$patch" || { echo "Patch does not apply: $patch" >&2; exit 1; }
    done < <(find "$dir" -maxdepth 1 -name '*.patch' | LC_ALL=C sort)
  done
  touch .gamecloud-kunit-patched
fi

./tools/testing/kunit/kunit.py run \
  --arch=arm64 ${cross:+--cross_compile="$cross"} \
  --kunitconfig=drivers/gpu/drm/tests \
  --build_dir=.kunit-arm64 --jobs="$(nproc)" --timeout=1800 \
  "$@"
