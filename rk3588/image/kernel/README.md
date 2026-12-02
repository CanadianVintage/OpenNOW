# Kernel patches for the OpenNOW box

`build-kernel.sh` builds Armbian's "edge" kernel with Armbian's build framework
and adds every `*.patch` here after Armbian's own patches. The image then
installs that kernel instead of Armbian's packaged edge kernel, and holds it so
`apt upgrade` doesn't swap it back.

## 0001: HDMI Colorspace property

HDR10 on HDMI needs two things from the kernel: the HDR metadata InfoFrame
(`HDR_OUTPUT_METADATA`) and BT.2020 colorimetry in the AVI InfoFrame
(`Colorspace`). The RK3588's HDMI driver (dw-hdmi-qp) already has the first but
not the second. Compositors only turn HDR on when both exist; wlroots, which
sway uses, checks for both. This patch adds the property in the Rockchip HDMI
glue; the kernel's HDMI helpers already fill in the AVI InfoFrame from it.

The patch is written against Armbian's patched source for its edge kernel, and
`build-kernel.sh` fails if it no longer applies. Drop it once the RK3588 HDMI
driver offers `Colorspace` upstream.

## Updating

The Armbian framework version is pinned by `ARMBIAN_BUILD_REF` in
`.github/workflows/rk3588-image.yml`. The kernel is cached and only rebuilt
when that commit, these patches or `build-kernel.sh` change, which takes a
couple of hours on GitHub's ARM64 runners.
