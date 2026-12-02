#!/bin/bash
# Builds Rockchip's MPP library (librockchip_mpp) for the OpenNOW box.
#
# OpenNOW decodes through MPP on Rockchip's vendor kernel, which drives the
# RK3588 video decoders through /dev/mpp_service instead of the V4L2 request
# API. Debian has no MPP package, so this builds it from rockchip-linux/mpp in
# a Debian trixie ARM64 container (the image's base release). OpenNOW loads the
# library at run time; on the mainline kernel it is installed but unused.
#
# Usage: build-mpp.sh <output dir>
# Environment: MPP_REF (rockchip-linux/mpp commit to build).
# Writes <output dir>/mpp.tar.gz (the shared library under /usr/local/lib).
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive

out=$(realpath -m "${1:?usage: build-mpp.sh <output dir>}")
ref=${MPP_REF:?set MPP_REF to a rockchip-linux/mpp commit}
mkdir -p "$out"

apt-get update
apt-get install -y --no-install-recommends ca-certificates git build-essential cmake

src=$(mktemp -d)
git init -q "$src/mpp"
git -C "$src/mpp" remote add origin https://github.com/rockchip-linux/mpp
git -C "$src/mpp" fetch -q --depth 1 origin "$ref"
git -C "$src/mpp" checkout -q FETCH_HEAD

cmake -S "$src/mpp" -B "$src/build" -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_INSTALL_PREFIX=/usr/local -DBUILD_TEST=OFF
cmake --build "$src/build" -j "$(nproc)"
DESTDIR="$src/root" cmake --install "$src/build"

# Only the decoder library is needed: drop the headers, the static library,
# the legacy VPU API and the pkg-config files.
find "$src/root" -name 'librockchip_vpu*' -delete
rm -rf "$src/root/usr/local/include" "$src/root/usr/local/lib/pkgconfig" "$src/root/usr/local/bin"
rm -f "$src/root"/usr/local/lib/*.a
ls -l "$src/root/usr/local/lib"
[[ -e "$src/root/usr/local/lib/librockchip_mpp.so.1" ]] || { echo "librockchip_mpp.so.1 was not built" >&2; exit 1; }
tar -C "$src/root" -czf "$out/mpp.tar.gz" .
ls -l "$out"
