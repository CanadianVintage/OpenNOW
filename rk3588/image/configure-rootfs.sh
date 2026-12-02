#!/bin/bash
# Runs inside the Armbian image chroot. Installs OpenNOW and the kiosk stack.
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive

apt-get update
# python3, edid-decode and libdrm-tests (modetest) are for opennow-check, the
# arrival-day hardware report in /usr/local/sbin.
apt-get install -y --no-install-recommends \
  libegl1 libgles2 libgl1-mesa-dri mesa-vulkan-drivers \
  pipewire pipewire-pulse pipewire-alsa wireplumber \
  fonts-dejavu-core \
  python3 edid-decode libdrm-tests \
  /tmp/opennow.deb

# The kiosk compositor: sway 1.12 with HDR, built by build-sway.sh (Debian
# trixie's sway is too old for HDR). Install the libraries it links against,
# then the binaries under /usr/local.
mapfile -t sway_packages < <(grep -v '^\s*$' /tmp/sway/sway-runtime-packages.txt)
apt-get install -y --no-install-recommends xkb-data "${sway_packages[@]}"
tar -xzf /tmp/sway/sway-hdr.tar.gz -C /
/usr/local/bin/sway --version

# Rockchip's MPP library, which OpenNOW decodes through on the vendor kernel.
tar -xzf /tmp/mpp/mpp.tar.gz -C /
ldconfig

# Switch to Armbian's "edge" kernel branch. Linux 7.0 added the RK3588's H.265
# decoder (needed for 4K120 streams) and the HDMI PHY's FRL support; Armbian's
# "current" branch is still 6.x. This mirrors what armbian-config does when you
# switch kernels: install the new branch's kernel and device trees, then remove
# the old branch's.
#
# KERNEL_BRANCH=vendor installs Rockchip's own kernel (Linux 6.1) instead. It
# has the HDMI 2.1 link training that 4K120 needs and that mainline lacks; its
# video decoders are reached through MPP rather than V4L2.
kernel_branch=${KERNEL_BRANCH:-edge}
# Work out the installed branch and kernel family from the kernel package name
# (linux-image-<branch>-<family>), since the release files don't always name them.
echo "Armbian release info:"; cat /etc/armbian-release /etc/armbian-image-release 2>/dev/null || true
installed_kernel=$(dpkg-query -W -f='${db:Status-Abbrev} ${Package}\n' 'linux-image-*' \
  | awk '$1 == "ii" && $2 ~ /^linux-image-(current|edge|legacy|vendor)-/ {print $2}' | head -n 1)
[[ -n "$installed_kernel" ]] || { echo "No Armbian kernel package installed" >&2; exit 1; }
BRANCH=$(cut -d- -f3 <<<"$installed_kernel")
LINUXFAMILY=$(cut -d- -f4- <<<"$installed_kernel")
BOARD=$(sed -n 's/^BOARD=//p' /etc/armbian-release /etc/armbian-image-release 2>/dev/null | head -n 1 | tr -d '"')
BOARD=${BOARD:-unknown}
echo "Installed kernel branch $BRANCH, family $LINUXFAMILY, board $BOARD"
# The vendor kernel is packaged under the board family's own name (rk35xx for
# the RK3588), the mainline branches under rockchip64.
new_family=$LINUXFAMILY
if [[ "$kernel_branch" == vendor ]]; then
  new_family=${VENDOR_FAMILY:-rk35xx}
fi
# A kernel built by build-kernel.sh (Armbian's edge kernel plus the patches in
# rk3588/image/kernel/, which HDR needs) replaces Armbian's packaged one when
# the build provides it.
custom_kernel=(/tmp/kernel/linux-image-"$kernel_branch"-*.deb)
if [[ -e "${custom_kernel[0]}" ]]; then
  echo "Installing the patched $kernel_branch kernel:"; ls /tmp/kernel
  apt-get install -y --no-install-recommends --allow-downgrades /tmp/kernel/linux-*.deb
  if [[ "$BRANCH" != "$kernel_branch" ]]; then
    apt-get purge -y "linux-image-$BRANCH-$LINUXFAMILY" "linux-dtb-$BRANCH-$LINUXFAMILY"
  fi
  # Keep apt from replacing it with Armbian's unpatched build of the same branch.
  apt-mark hold "linux-image-$kernel_branch-$new_family" "linux-dtb-$kernel_branch-$new_family"
elif [[ "$BRANCH" != "$kernel_branch" ]]; then
  echo "Switching kernel branch from $BRANCH to $kernel_branch"
  apt-get install -y --no-install-recommends \
    "linux-image-$kernel_branch-$new_family" "linux-dtb-$kernel_branch-$new_family"
  apt-get purge -y "linux-image-$BRANCH-$LINUXFAMILY" "linux-dtb-$BRANCH-$LINUXFAMILY"
fi
# The board support package (armbian-bsp-cli-$BOARD-$BRANCH) is left as it
# is: it holds board settings, not the kernel, and the edge variant ships the
# same files, so dpkg refuses to install it alongside.
kver=$(dpkg-query -W -f='${Version}' "linux-image-$kernel_branch-$new_family")
kernel_release=$(ls /lib/modules | sort -V | tail -n 1)
echo "Kernel package $kver, kernel $kernel_release"
ls -l /boot
# The boot script loads /boot/Image, /boot/uInitrd and /boot/dtb; all must point at the new kernel.
for f in Image uInitrd dtb; do
  [[ -e "/boot/$f" ]] || { echo "/boot/$f is missing after the kernel switch" >&2; exit 1; }
done
# The boot loader loads the board's device tree from /boot/dtb: the one named
# in armbianEnv.txt, or (with mainline U-Boot, as on the Orange Pi 5 Max's edge
# image) the one built into U-Boot. Make sure the installed kernel ships it.
case "$BOARD" in
  orangepi5-max) board_dtb=rockchip/rk3588-orangepi-5-max.dtb ;;
  orangepi5) board_dtb=rockchip/rk3588s-orangepi-5.dtb ;;
  *) board_dtb="" ;;
esac
env_dtb=$(sed -n 's/^fdtfile=//p' /boot/armbianEnv.txt 2>/dev/null | head -n 1)
for dtb in $board_dtb $env_dtb; do
  [[ -e "/boot/dtb/$dtb" ]] || { echo "The $kernel_branch kernel has no device tree $dtb for $BOARD" >&2; exit 1; }
  echo "Device tree: /boot/dtb/$dtb"
done
if [[ "$kernel_branch" == edge ]] && ! printf '7.0\n%s\n' "$kernel_release" | sort -C -V; then
  echo "The edge kernel ($kernel_release) is older than 7.0" >&2
  exit 1
fi
if [[ "$kernel_branch" == vendor ]]; then
  # The vendor device tree drives the GPU with Arm's closed kbase driver by
  # default. Mesa (and so sway's Vulkan renderer and OpenNOW's presenter)
  # needs the open Panthor driver, which Armbian enables with an overlay.
  # The full overlay name works whatever overlay_prefix the board sets: the
  # boot script falls back to it when no prefixed name matches.
  env_file=/boot/armbianEnv.txt
  overlay=rockchip-rk3588-panthor-gpu
  ls "/boot/dtb/rockchip/overlay/$overlay.dtbo"
  if grep -q '^overlays=' "$env_file"; then
    grep -q "^overlays=.*\b$overlay\b" "$env_file" || sed -i "s/^overlays=\(.*\)/overlays=\1 $overlay/" "$env_file"
  else
    echo "overlays=$overlay" >> "$env_file"
  fi
  echo "Boot environment:"; cat "$env_file"
fi
apt-get clean
rm -rf /var/lib/apt/lists/*

# Kiosk user: no password, so it can't be used to log in. It only runs OpenNOW.
if ! id gfn >/dev/null 2>&1; then
  useradd --create-home --shell /bin/bash --groups video,render,input,audio gfn
fi
passwd --lock gfn

# Start in graphical mode with the kiosk on tty1.
systemctl set-default graphical.target
systemctl enable opennow-kiosk.service

echo opennow-box > /etc/hostname
sed -i 's/^\(127\.0\.1\.1\s\+\).*/\1opennow-box/' /etc/hosts
