
# ---------------------------------------------------------------------------
# Beta image only: the GameCloud kernel (gamecloud/kernel/).
# The Beta workflow appends this to its own copy of configure-rootfs.sh and
# puts the kernel build in /tmp/gamecloud-kernel, so the Stable builder never
# sees either.
#
# The GameCloud kernel is one file with everything built in (no modules), so
# instead of Armbian's kernel packages it is installed by hand, in the same
# places Armbian's boot script looks: /boot/Image, /boot/dtb and
# /boot/uInitrd.
# ---------------------------------------------------------------------------
gc=/tmp/gamecloud-kernel
gc_release=$(cat "$gc/kernel.release")
echo "Installing the GameCloud kernel $gc_release"

# Remove Armbian's kernel and device tree packages first, so apt can never
# put them back over ours and their removal scripts can't touch our files.
armbian_kernel=$(dpkg-query -W -f='${db:Status-Abbrev} ${Package}\n' 'linux-image-*' 'linux-dtb-*' \
  | awk '$1 == "ii" && $2 ~ /^linux-(image|dtb)-(current|edge|legacy|vendor)-/ {print $2}')
[[ -z "$armbian_kernel" ]] || apt-get purge -y $armbian_kernel
rm -rf /lib/modules/*

install -m 0644 "$gc/Image" "/boot/vmlinuz-$gc_release"
install -m 0644 "$gc/config" "/boot/config-$gc_release"
install -m 0644 "$gc/System.map" "/boot/System.map-$gc_release"
install -D -m 0644 "$gc/rk3588-orangepi-5-max.dtb" "/boot/dtb-$gc_release/rockchip/rk3588-orangepi-5-max.dtb"
ln -sfn "vmlinuz-$gc_release" /boot/Image
ln -sfn "dtb-$gc_release" /boot/dtb
# No modules, but the initramfs tools and depmod expect the folder.
install -D -m 0644 "$gc/modules.builtin" "/lib/modules/$gc_release/modules.builtin"
install -m 0644 "$gc/modules.builtin.modinfo" "/lib/modules/$gc_release/modules.builtin.modinfo"
depmod "$gc_release"

# The initramfs finds the root filesystem by its UUID, as Armbian set it up.
# The kernel only reads zstd-compressed ones (beta.config).
echo COMPRESS=zstd > /etc/initramfs-tools/conf.d/gamecloud-compress
rm -f /boot/initrd.img-* /boot/uInitrd-*
update-initramfs -c -k "$gc_release"
# Armbian's initramfs hook normally wraps it for U-Boot; do it if it didn't.
if [[ ! -e "/boot/uInitrd-$gc_release" ]]; then
  mkimage -A arm64 -O linux -T ramdisk -C gzip -n uInitrd \
    -d "/boot/initrd.img-$gc_release" "/boot/uInitrd-$gc_release"
fi
ln -sfn "uInitrd-$gc_release" /boot/uInitrd

# armbianEnv.txt may name Armbian's device-tree overlays, which this kernel
# doesn't ship; the boot script skips missing ones, but say so.
grep '^overlays=' /boot/armbianEnv.txt 2>/dev/null && echo "note: overlays above are not in the GameCloud kernel" || true
for f in Image uInitrd dtb/rockchip/rk3588-orangepi-5-max.dtb; do
  [[ -e "/boot/$f" ]] || { echo "/boot/$f is missing after installing the GameCloud kernel" >&2; exit 1; }
done
ls -l /boot
rm -rf "$gc"
