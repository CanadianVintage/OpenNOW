#!/bin/bash
# Builds the GameCloud kernel for the Orange Pi 5 Max.
#
# Plain Linux, no distribution build framework: download the pinned source
# (SOURCES), apply our patch folders in order, configure from an EMPTY
# configuration plus config/gamecloud.config, check that every requested
# option took effect, and build one kernel image with its firmware built in
# and the board's device tree. There are no modules.
#
# Usage: build.sh <output dir> [extra config fragment]...
# Environment: WORK_DIR (optional, reused between runs),
#              CROSS_COMPILE (default aarch64-linux-gnu- when not on arm64).
set -euo pipefail

out=$(realpath -m "${1:?usage: build.sh <output dir> [extra config fragment]...}")
shift
here=$(cd "$(dirname "$0")" && pwd)
fragments=("$here/config/gamecloud.config")
for extra in "$@"; do fragments+=("$(realpath "$extra")"); done
work=${WORK_DIR:-$(mktemp -d)}
mkdir -p "$out" "$work"

# shellcheck source=SOURCES
source "$here/SOURCES"

if [[ $(uname -m) != aarch64 ]]; then
  export CROSS_COMPILE=${CROSS_COMPILE:-aarch64-linux-gnu-}
fi
# LOCALVERSION= keeps "+" or "-dirty" out of the version (our patches are
# applied without committing them); the rest makes the build reproducible.
make_args=(-C "$work/linux" O="$work/build" ARCH=arm64 -j"$(nproc)" LOCALVERSION=
  KBUILD_BUILD_USER=gamecloud KBUILD_BUILD_HOST=gamecloud)

# 1. Linux source at the pinned commit, reset to a clean tree every run.
if [[ ! -d "$work/linux/.git" ]]; then
  git init -q "$work/linux"
  git -C "$work/linux" remote add origin "$LINUX_REPO"
fi
git -C "$work/linux" fetch -q --depth 1 origin "refs/tags/$LINUX_TAG:refs/tags/$LINUX_TAG"
git -C "$work/linux" checkout -q --force "$LINUX_TAG^{commit}"
git -C "$work/linux" clean -qfdx
got=$(git -C "$work/linux" rev-parse HEAD)
[[ "$got" == "$LINUX_COMMIT" ]] || { echo "$LINUX_TAG is $got, expected $LINUX_COMMIT" >&2; exit 1; }
export KBUILD_BUILD_TIMESTAMP=$(git -C "$work/linux" log -1 --format=%cd --date=rfc2822)

# 2. Patches, folder by folder, then by name. Any patch that doesn't apply
#    stops the build: nothing is applied with fuzz or skipped.
count=0
for dir in "$here"/patches/*/; do
  while IFS= read -r patch; do
    git -C "$work/linux" apply --index "$patch" \
      || { echo "Patch does not apply: ${patch#"$here"/}" >&2; exit 1; }
    count=$((count + 1))
  done < <(find "$dir" -maxdepth 1 -name '*.patch' | LC_ALL=C sort)
done
echo "Applied $count patches to Linux $LINUX_TAG"

# 3. Firmware to build in, checked against SOURCES.
fw="$work/firmware"
rm -rf "$fw"
extra_firmware=()
for n in 1 2 3 4 5 6 7 8 9; do
  name_var=FIRMWARE_$n sum_var=FIRMWARE_${n}_SHA256
  [[ -n "${!name_var:-}" ]] || continue
  file=${!name_var}
  mkdir -p "$fw/$(dirname "$file")"
  curl -fsSL --retry 4 -o "$fw/$file" "$FIRMWARE_REPO/-/raw/$FIRMWARE_TAG/$file"
  echo "${!sum_var}  $fw/$file" | sha256sum -c --quiet - \
    || { echo "Firmware $file does not match its checksum" >&2; exit 1; }
  extra_firmware+=("$file")
done

# 4. Configure from empty, then check every requested option took effect.
allconfig="$work/allconfig"
cat "${fragments[@]}" > "$allconfig"
cat >> "$allconfig" <<EOF
CONFIG_EXTRA_FIRMWARE="${extra_firmware[*]}"
CONFIG_EXTRA_FIRMWARE_DIR="$fw"
EOF
rm -rf "$work/build"
make "${make_args[@]}" KCONFIG_ALLCONFIG="$allconfig" allnoconfig
"$here/check-config.sh" "$work/build/.config" "$allconfig"

# 5. Build the kernel image and the board's device tree.
make "${make_args[@]}" Image "$BOARD_DTB"

release=$(cat "$work/build/include/config/kernel.release")
cp "$work/build/arch/arm64/boot/Image" "$out/Image"
cp "$work/build/arch/arm64/boot/dts/$BOARD_DTB" "$out/"
cp "$work/build/.config" "$out/config"
cp "$work/build/System.map" "$work/build/modules.builtin" "$work/build/modules.builtin.modinfo" "$out/"
echo "$release" > "$out/kernel.release"
{
  echo "GameCloud kernel $release"
  echo "Linux $LINUX_TAG ($LINUX_COMMIT) + $count patches"
  echo "Firmware built in: ${extra_firmware[*]} (linux-firmware $FIRMWARE_TAG)"
  echo "Config fragments: ${fragments[*]#"$here"/}"
  echo "Options on: $(grep -c '=[ym]$' "$work/build/.config")"
  echo "Image size: $(stat -c %s "$out/Image") bytes"
} | tee "$out/build-info.txt"
