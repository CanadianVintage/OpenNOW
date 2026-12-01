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
