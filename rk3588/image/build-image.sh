#!/usr/bin/env bash
# Build a ready-to-flash SD card image for an RK3588 board (the Orange Pi 5 Max
# by default) that boots straight into OpenNOW.
#
# Starts from an official Armbian minimal image (Debian trixie; the mainline
# "current" kernel where the board has one, else the image for the kernel
# branch being built), switches it to Armbian's newer "edge" kernel (Linux 7.0
# or later, for the RK3588 H.265 decoder), adds the OpenNOW .deb, the sway kiosk
# compositor, Mesa GPU drivers, PipeWire audio and the files under rootfs/, then
# compresses the result. Set KERNEL_BRANCH=current to keep the original kernel.
#
# SWAY_DIR must hold build-sway.sh's output and MPP_DIR build-mpp.sh's.
# KERNEL_DIR, if set, holds build-kernel.sh's patched kernel packages, which
# then replace Armbian's packaged edge kernel (needed for HDR). Set
# KERNEL_BRANCH=vendor for Rockchip's own kernel (HDMI 2.1, for 4K120).
#
# Must run as root on an ARM64 Linux host (the chroot runs natively, no QEMU).
# Set BOARD to another Armbian board name (such as orangepi5 or orangepi5-plus)
# to build for a different board.
#
# Usage: build-image.sh <opennow.deb> <output-dir> [armbian-image-url]
set -euo pipefail

deb=$(realpath "$1")
out=$(realpath -m "$2")
image_url=${3:-}
sway_dir=$(realpath "${SWAY_DIR:?set SWAY_DIR to build-sway.sh output}")
mpp_dir=$(realpath "${MPP_DIR:?set MPP_DIR to build-mpp.sh output}")
kernel_dir=${KERNEL_DIR:+$(realpath "$KERNEL_DIR")}
here=$(cd "$(dirname "$0")" && pwd)
board=${BOARD:-orangepi5-max}
kernel_branch=${KERNEL_BRANCH:-edge}
# Armbian image branches to start from, best first. The edge image keeps the
# "current" image first, as before; the Orange Pi 5 Max has no "current"
# image, only "edge" and "vendor". The vendor image starts from Armbian's own
# vendor image where there is one, so its boot loader matches the kernel.
case "$kernel_branch" in
  vendor) image_branches=(vendor current edge) ;;
  *) image_branches=(current "$kernel_branch") ;;
esac
work=$(mktemp -d)
mnt="$work/mnt"
loop=""

cleanup() {
  set +e
  for m in dev/pts dev proc sys run; do
    mountpoint -q "$mnt/$m" && umount -l "$mnt/$m"
  done
  mountpoint -q "$mnt" && umount -l "$mnt"
  [[ -n "$loop" ]] && losetup -d "$loop"
}
trap cleanup EXIT

[[ "$(id -u)" == 0 ]] || { echo "run as root" >&2; exit 1; }
[[ "$(uname -m)" == aarch64 ]] || { echo "run on an ARM64 host" >&2; exit 1; }
[[ -f "$deb" ]] || { echo "missing OpenNOW .deb: $deb" >&2; exit 1; }
[[ -f "$sway_dir/sway-hdr.tar.gz" ]] || { echo "missing sway build in $sway_dir" >&2; exit 1; }
[[ -f "$mpp_dir/mpp.tar.gz" ]] || { echo "missing MPP build in $mpp_dir" >&2; exit 1; }
mkdir -p "$out" "$mnt"

# 1. Find the newest Armbian trixie minimal image for the board.
if [[ -n "$image_url" ]]; then
  urls=("$image_url")
else
  curl -fsSL --retry 3 https://github.armbian.com/all-images.json -o "$work/all-images.json"
  mapfile -t urls < <(python3 "$here/pick-armbian-image.py" "$work/all-images.json" "$board" \
    "$(IFS=,; echo "${image_branches[*]}")" || true)
  # Armbian's own "latest image" redirects, as a last resort.
  for branch in "${image_branches[@]}"; do
    urls+=("https://dl.armbian.com/$board/Trixie_${branch}_minimal")
  done
fi
# Try each link in turn; the final URL after redirects names the image file.
name=""
for url in "${urls[@]}"; do
  echo "Trying Armbian image: $url"
  if final=$(curl -fL --retry 3 -o "$work/download.img.xz" -w '%{url_effective}' "$url"); then
    name=$(basename "${final%%\?*}")
    # GitHub release downloads (Armbian's community builds) end on a signed
    # storage URL that carries the file name only in its query string.
    if [[ "$name" != *.img.xz && "$final" =~ filename%3D([^&]+\.img\.xz) ]]; then
      name=${BASH_REMATCH[1]}
    fi
    image_url=$url
    break
  fi
done
[[ -n "$name" ]] || { echo "Could not download any Armbian image" >&2; exit 1; }
[[ "$name" == *.img.xz ]] || name="armbian-$board.img.xz"
mv "$work/download.img.xz" "$work/$name"
echo "Downloaded $name from $image_url"
# Armbian publishes the checksum next to the link we asked for (the .sha of a
# release asset, or of the dl.armbian.com redirect).
if curl -fsSL --retry 3 -o "$work/$name.sha" "$image_url.sha" && grep -Eq '^[0-9a-fA-F]{64}\b' "$work/$name.sha"; then
  (cd "$work" && awk -v f="$name" '{print $1"  "f}' "$name.sha" | sha256sum --check --strict)
else
  echo "warning: no .sha checksum published for $name" >&2
fi
xz -d -T0 "$work/$name"
img="$work/${name%.xz}"

# 2. Grow the image so there is room for the new packages. Armbian expands the
#    filesystem to fill the SD card on first boot anyway.
truncate -s +2G "$img"
table=$(sfdisk -J "$img")
label=$(python3 -c 'import json,sys; print(json.load(sys.stdin)["partitiontable"]["label"])' <<<"$table")
root_part=$(python3 -c 'import json,sys; print(len(json.load(sys.stdin)["partitiontable"]["partitions"]))' <<<"$table")
# A GPT disk keeps a backup header at the very end; move it to the new end first.
[[ "$label" == gpt ]] && sfdisk --relocate gpt-bak-std "$img"
echo ", +" | sfdisk --no-reread -N "$root_part" "$img"
loop=$(losetup -fP --show "$img")
e2fsck -fy "${loop}p${root_part}" || [[ $? -le 1 ]]
resize2fs "${loop}p${root_part}"

# 3. Mount and chroot.
mount "${loop}p${root_part}" "$mnt"
for m in dev dev/pts proc sys run; do mount --bind "/$m" "$mnt/$m"; done
mv "$mnt/etc/resolv.conf" "$mnt/etc/resolv.conf.image" 2>/dev/null || true
cp -L /etc/resolv.conf "$mnt/etc/resolv.conf"

cp "$deb" "$mnt/tmp/opennow.deb"
mkdir -p "$mnt/tmp/sway" "$mnt/tmp/kernel" "$mnt/tmp/mpp"
cp "$sway_dir/sway-hdr.tar.gz" "$sway_dir/sway-runtime-packages.txt" "$mnt/tmp/sway/"
cp "$mpp_dir/mpp.tar.gz" "$mnt/tmp/mpp/"
if [[ -n "$kernel_dir" ]]; then
  cp "$kernel_dir"/linux-*.deb "$mnt/tmp/kernel/"
fi
cp -r "$here/rootfs/." "$mnt/"
cp "$here/configure-rootfs.sh" "$mnt/tmp/configure-rootfs.sh"
chroot "$mnt" /usr/bin/env KERNEL_BRANCH="$kernel_branch" BOARD="$board" /bin/bash /tmp/configure-rootfs.sh
rm -rf "$mnt/tmp/opennow.deb" "$mnt/tmp/configure-rootfs.sh" "$mnt/tmp/sway" "$mnt/tmp/kernel" "$mnt/tmp/mpp"

rm -f "$mnt/etc/resolv.conf"
mv "$mnt/etc/resolv.conf.image" "$mnt/etc/resolv.conf" 2>/dev/null || true
cleanup
loop=""
trap - EXIT

# 4. Compress.
version=$(dpkg-deb -f "$deb" Version)
variant=""
[[ "$kernel_branch" == edge ]] || variant="-${kernel_branch}"
final="$out/opennow-box-${board}${variant}-${version}.img"
mv "$img" "$final"
xz -T0 -6 "$final"
(cd "$out" && sha256sum "$(basename "$final").xz" > "$(basename "$final").xz.sha256")
echo "Built $final.xz"
