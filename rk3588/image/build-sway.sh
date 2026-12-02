#!/bin/bash
# Builds the sway Wayland compositor with HDR support for the OpenNOW box.
#
# Runs inside a Debian trixie ARM64 container (the image's base release). Debian
# trixie ships sway 1.10, and HDR output arrived in sway 1.12 with wlroots 0.20,
# so this builds those from source. wlroots and the libraries trixie has too old
# a version of (wayland, wayland-protocols, libdrm, libxkbcommon, pixman) are
# linked statically into sway, so nothing else on the system changes.
#
# Usage: build-sway.sh <output dir>
# Writes <output dir>/sway-hdr.tar.gz (files under /usr/local) and
# <output dir>/sway-runtime-packages.txt (Debian packages sway needs at run time).
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive

out=$(realpath -m "${1:?usage: build-sway.sh <output dir>}")
sway_ref=${SWAY_REF:-1.12}
wlroots_ref=${WLROOTS_REF:-0.20.1}
mkdir -p "$out"

apt-get update
apt-get install -y --no-install-recommends \
  ca-certificates git build-essential meson ninja-build pkg-config cmake \
  bison flex python3 hwdata glslang-tools \
  libffi-dev libexpat1-dev libxml2-dev libwayland-dev \
  libegl-dev libgles-dev libgbm-dev libvulkan-dev libdisplay-info-dev \
  libinput-dev libudev-dev libseat-dev liblcms2-dev libpixman-1-dev \
  libjson-c-dev libpcre2-dev libcairo2-dev libpango1.0-dev libevdev-dev \
  xkb-data

# libwayland-dev is only for its headers: sway's common library includes
# wayland-client-protocol.h without taking the include path of meson's wayland
# fallback, so it needs a system copy. Everything links against the newer
# wayland that meson builds for wlroots.
src=$(mktemp -d)
git clone -q --depth 1 --branch "$sway_ref" https://github.com/swaywm/sway "$src/sway"
git clone -q --depth 1 --branch "$wlroots_ref" \
  https://gitlab.freedesktop.org/wlroots/wlroots.git "$src/sway/subprojects/wlroots"

cd "$src/sway"
# Linked statically, libxkbcommon's internal expand_path() clashes with sway's
# own function of that name. Rename sway's (its sources only, not the
# subprojects).
grep -rlw expand_path --include='*.[ch]' --exclude-dir=subprojects . |
  xargs sed -i 's/\bexpand_path\b/sway_expand_path/g'
# wlroots 0.20 needs pixman 0.46 and trixie has 0.44. wlroots brings no wrap
# for it, so add one for the newest 0.46 release.
pixman_tag=$(git ls-remote --tags --refs https://gitlab.freedesktop.org/pixman/pixman.git 'pixman-0.46.*' |
  sed 's|.*refs/tags/||' | sort -V | tail -n 1)
[[ -n "$pixman_tag" ]] || { echo "Could not find a pixman 0.46 release" >&2; exit 1; }
cat > subprojects/pixman.wrap <<WRAP
[wrap-git]
url = https://gitlab.freedesktop.org/pixman/pixman.git
revision = $pixman_tag
depth = 1

[provide]
pixman-1 = idep_pixman
WRAP
# default_library=static applies to the subprojects too: wlroots and any
# library meson has to fetch end up inside the sway binary. sway turns
# warnings into errors for every subproject, which newer GCC trips over in
# libdrm, so that is off; libdrm's desktop GPU helpers aren't needed at all.
meson setup build \
  --prefix=/usr/local --buildtype=release --wrap-mode=default \
  --force-fallback-for=pixman-1 \
  -Ddefault_library=static \
  -Dwerror=false \
  -Dlibdrm:intel=disabled -Dlibdrm:radeon=disabled -Dlibdrm:amdgpu=disabled -Dlibdrm:nouveau=disabled \
  -Dman-pages=disabled -Dtray=disabled -Dgdk-pixbuf=disabled \
  -Dswaybar=false -Dswaynag=true -Ddefault-wallpaper=false \
  -Dzsh-completions=false -Dbash-completions=false -Dfish-completions=false \
  -Dwlroots:xwayland=disabled -Dwlroots:examples=false \
  -Dwlroots:backends=drm,libinput -Dwlroots:renderers=gles2,vulkan \
  -Dwlroots:allocators=gbm -Dwlroots:session=enabled \
  -Dwlroots:color-management=enabled \
  -Dlibxkbcommon:xkb-config-root=/usr/share/X11/xkb \
  -Dlibxkbcommon:x-locale-root=/usr/share/X11/locale
grep -E "^\s*(vulkan-renderer|color-management|drm-backend|session)\s*:" build/meson-logs/meson-log.txt || true
ninja -C build
DESTDIR="$src/root" meson install -C build --skip-subprojects

# Only sway itself and swaymsg are needed; drop headers and packaging bits.
rm -rf "$src/root/usr/local/include" "$src/root/usr/local/lib" "$src/root/usr/local/share/wayland-sessions"
"$src/root/usr/local/bin/sway" --version
tar -C "$src/root" -czf "$out/sway-hdr.tar.gz" .

# The Debian packages providing the shared libraries sway links against, so
# the image can install exactly those.
for binary in "$src"/root/usr/local/bin/*; do
  ldd "$binary" | awk '/=> \//{print $3}'
done | sort -u | while read -r lib; do
  dpkg -S "$(realpath "$lib")" 2>/dev/null || dpkg -S "$lib" 2>/dev/null || true
done | cut -d: -f1 | sort -u | grep -v -- '-dev$' > "$out/sway-runtime-packages.txt"
echo "Runtime packages:"
cat "$out/sway-runtime-packages.txt"
ls -l "$out"
