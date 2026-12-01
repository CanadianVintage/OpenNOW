#!/usr/bin/env bash
# Turn a copy of the Orange Pi 5 Plus SD image into something QEMU can boot.
#
# QEMU can't emulate the RK3588 itself, so this keeps the image's root
# filesystem (OpenNOW, kiosk service, packages, users) and swaps in Debian's
# generic ARM64 kernel. It also adds:
#   - visl, Linux's virtual stateless video decoder, which accepts AV1 through
#     the same V4L2 request interface as the RK3588's hardware decoder
#   - software rendering for the kiosk, since QEMU's GPU has no 3D
#   - a report service that prints the results to the serial console
# None of this touches the real SD image; it works on a throwaway copy.
#
# Must run as root on an ARM64 Linux host.
#
# Usage: prepare-vm-image.sh <opennow-box.img.xz> <work-dir>
# Writes <work-dir>/disk.img, vmlinuz, initrd.img and root-part.
set -euo pipefail

src=$(realpath "$1")
work=$(realpath -m "$2")
here=$(cd "$(dirname "$0")" && pwd)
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
mkdir -p "$work" "$mnt"

xz -dc -T0 "$src" > "$work/disk.img"
# Room for the generic kernel, its modules and, if needed, the visl build tools.
truncate -s +3G "$work/disk.img"
table=$(sfdisk -J "$work/disk.img")
label=$(python3 -c 'import json,sys; print(json.load(sys.stdin)["partitiontable"]["label"])' <<<"$table")
root_part=$(python3 -c 'import json,sys; print(len(json.load(sys.stdin)["partitiontable"]["partitions"]))' <<<"$table")
[[ "$label" == gpt ]] && sfdisk --relocate gpt-bak-std "$work/disk.img"
echo ", +" | sfdisk --no-reread -N "$root_part" "$work/disk.img"
loop=$(losetup -fP --show "$work/disk.img")
e2fsck -fy "${loop}p${root_part}" || [[ $? -le 1 ]]
resize2fs "${loop}p${root_part}"
echo "$root_part" > "$work/root-part"

mount "${loop}p${root_part}" "$mnt"
for m in dev dev/pts proc sys run; do mount --bind "/$m" "$mnt/$m"; done
mv "$mnt/etc/resolv.conf" "$mnt/etc/resolv.conf.image" 2>/dev/null || true
cp -L /etc/resolv.conf "$mnt/etc/resolv.conf"

cp -r "$here/rootfs/." "$mnt/"
cp "$here/configure-vm-rootfs.sh" "$mnt/tmp/configure-vm-rootfs.sh"
chroot "$mnt" /bin/bash /tmp/configure-vm-rootfs.sh
rm -f "$mnt/tmp/configure-vm-rootfs.sh"

kver=$(cat "$mnt/tmp/vm-kernel-version")
cp "$mnt/boot/vmlinuz-$kver" "$work/vmlinuz"
cp "$mnt/boot/initrd.img-$kver" "$work/initrd.img"
rm -f "$mnt/tmp/vm-kernel-version" "$mnt/etc/resolv.conf"
mv "$mnt/etc/resolv.conf.image" "$mnt/etc/resolv.conf" 2>/dev/null || true
echo "Prepared VM disk with generic kernel $kver (root partition $root_part)"
