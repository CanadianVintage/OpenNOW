#!/bin/bash
# Runs inside the throwaway VM copy of the image. Installs Debian's generic
# ARM64 kernel and makes sure the visl virtual decoder module is available.
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive

apt-get update
apt-get install -y --no-install-recommends linux-image-arm64 initramfs-tools grim
kver=$(basename "$(ls -d /lib/modules/*-arm64 | sort -V | tail -n 1)")

if ! find "/lib/modules/$kver" -name 'visl.ko*' | grep -q .; then
  # Debian doesn't ship visl prebuilt, so build just that driver from the
  # matching kernel source.
  echo "Building visl for $kver"
  apt-get install -y --no-install-recommends \
    "linux-headers-$kver" linux-source build-essential bc xz-utils
  tarball=$(ls /usr/src/linux-source-*.tar.xz | sort -V | tail -n 1)
  tar -xf "$tarball" -C /tmp --wildcards '*/drivers/media/test-drivers/visl/*'
  # The trace headers name their own location relative to the full kernel
  # tree; point them at a copy instead, since only headers are installed. The
  # path is spelled into a macro, so avoid words like "linux" that the compiler
  # predefines.
  srcdir=/usr/local/src/visl
  rm -rf "$srcdir"
  cp -r "$(ls -d /tmp/linux-source-*/drivers/media/test-drivers/visl | head -n 1)" "$srcdir"
  sed -i "s|^#define TRACE_INCLUDE_PATH .*|#define TRACE_INCLUDE_PATH $srcdir|" "$srcdir"/visl-trace-*.h
  make -C "/lib/modules/$kver/build" M="$srcdir" CONFIG_VIDEO_VISL=m modules
  install -D -m 0644 "$srcdir/visl.ko" "/lib/modules/$kver/updates/visl.ko"
  depmod "$kver"
  rm -rf /tmp/linux-source-* "$srcdir"
fi

update-initramfs -c -k "$kver" 2>/dev/null || update-initramfs -u -k "$kver"
systemctl enable vm-boot-report.service
# Keep Armbian's first-login prompt off the serial console the test reads.
systemctl mask serial-getty@ttyAMA0.service
# Armbian's first-boot resize expects a real SD card; nothing to grow here.
systemctl disable armbian-resize-filesystem.service 2>/dev/null || true
apt-get clean
echo "$kver" > /tmp/vm-kernel-version
