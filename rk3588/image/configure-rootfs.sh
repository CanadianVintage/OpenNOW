#!/bin/bash
# Runs inside the Armbian image chroot. Installs OpenNOW and the kiosk stack.
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive

apt-get update
apt-get install -y --no-install-recommends \
  cage \
  libegl1 libgles2 libgl1-mesa-dri mesa-vulkan-drivers \
  pipewire pipewire-pulse pipewire-alsa wireplumber \
  fonts-dejavu-core \
  /tmp/opennow.deb

# Switch to Armbian's "edge" kernel branch. Linux 7.0 added the RK3588's H.265
# decoder (needed for 4K120 streams) and the HDMI PHY's FRL support; Armbian's
# "current" branch is still 6.x. This mirrors what armbian-config does when you
# switch kernels: install the new branch's kernel, device trees and board
# support package, then remove the old branch's packages.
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
BOARD=${BOARD:-orangepi5-plus}
echo "Installed kernel branch $BRANCH, family $LINUXFAMILY, board $BOARD"
if [[ "$BRANCH" != "$kernel_branch" ]]; then
  echo "Switching kernel branch from $BRANCH to $kernel_branch"
  new_pkgs=("linux-image-$kernel_branch-$LINUXFAMILY" "linux-dtb-$kernel_branch-$LINUXFAMILY")
  bsp="armbian-bsp-cli-$BOARD-$kernel_branch"
  apt-cache show "$bsp" >/dev/null 2>&1 && new_pkgs+=("$bsp")
  apt-get install -y --no-install-recommends "${new_pkgs[@]}"
  # Only packages still installed (the new board package may already have replaced the old one).
  mapfile -t old_pkgs < <(dpkg-query -W -f='${db:Status-Abbrev} ${Package}\n' \
    "linux-image-$BRANCH-$LINUXFAMILY" "linux-dtb-$BRANCH-$LINUXFAMILY" "armbian-bsp-cli-$BOARD-$BRANCH" 2>/dev/null \
    | awk '$1 == "ii" {print $2}' || true)
  [[ ${#old_pkgs[@]} -gt 0 ]] && apt-get purge -y "${old_pkgs[@]}"
  sed -i "s/^BRANCH=.*/BRANCH=$kernel_branch/" /etc/armbian-release /etc/armbian-image-release 2>/dev/null || true
fi
kver=$(dpkg-query -W -f='${Version}' "linux-image-$kernel_branch-$LINUXFAMILY")
kernel_release=$(ls /lib/modules | sort -V | tail -n 1)
echo "Kernel package $kver, kernel $kernel_release"
if [[ "$kernel_branch" == edge ]] && ! printf '7.0\n%s\n' "$kernel_release" | sort -C -V; then
  echo "The edge kernel ($kernel_release) is older than 7.0" >&2
  exit 1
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
