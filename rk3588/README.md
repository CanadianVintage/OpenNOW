# OpenNOW box for the Orange Pi 5 Max (RK3588)

A small GeForce NOW box: an Orange Pi 5 Max that boots straight into OpenNOW's
controller-friendly TV interface. The 4GB or 6GB model is enough; OpenNOW
needs well under that. The 5 Max has the full RK3588, two HDMI 2.1 ports,
2.5 Gb Ethernet and four USB-A ports. The original Orange Pi 5 still builds
too (see [Other boards](#other-boards)).

## Get the SD card image

There are two images:

- **Stable** (this folder): Linux 7.3, the one to use day to day.
- **Beta** ([`rk3588-frl-sandbox/`](../rk3588-frl-sandbox/README.md)): the
  experimental HDMI 2.1 FRL + VRR kernel, with Claude Code for remote board
  tests. Keep it on its own microSD card.

To get Stable:

1. Open the repository's **Actions** tab and pick **RK3588 Stable image**.
2. Open the newest green run and download **opennow-box-image-stable**.
3. Unzip the download. Inside is
   `opennow-box-stable-orangepi5-max-<version>.img.xz` and its `.sha256`
   checksum.

The same run also builds **opennow-box-image-vendor**
(`opennow-box-orangepi5-max-vendor-<version>.img.xz`), the experimental 4K120
image described in [4K120 image](#4k120-image-rockchips-kernel).

The image is rebuilt automatically after every successful ARM64 build on `main`.
You can also start a build by hand with **Run workflow**.

## Flash and boot

1. Write the `.img.xz` file to a microSD card (16GB or larger) with
   [balenaEtcher](https://etcher.balena.io). You don't need to unzip the `.xz`.
2. Put the card in the Orange Pi. Connect the board's **HDMI0** port to one of
   the TV's HDMI 2.1 ports. Both board ports are HDMI 2.1, but only HDMI0 is
   wired to the RK3588 video output that can drive 4K120; HDMI1 stops at 4K60.
   If you can't tell the two apart, use either one and run `opennow-check`
   (below): it says which port the TV is on. Plug in
   Ethernet and up to four 8BitDo receivers (the board has four USB-A ports),
   then connect a 5V 5A USB-C power supply. The 5 Max needs 5A; a weaker
   supply can make it reset under load.
3. The first boot takes a few minutes while the system expands to fill the card.
   OpenNOW then opens full screen. Sign in to GeForce NOW once and you're set.

## Admin access (SSH)

The TV screen is reserved for OpenNOW. To manage the box, connect over SSH from
another computer on your network:

```
ssh root@opennow-box.local
```

The first login uses Armbian's default password `1234` and immediately asks you
to choose a new one. **Do this right after the first boot**, because anyone on
your network could use the default password until you change it.

Useful commands once logged in:

- `systemctl restart opennow-kiosk` restarts OpenNOW
- `journalctl -u opennow-kiosk -b` shows OpenNOW's log for this boot
- Edit `/etc/default/opennow-kiosk` to change OpenNOW's start-up options

## Arrival-day check

The first time the box boots on the TV, log in over SSH (above) and run:

```
opennow-check
```

It takes under a minute, changes nothing, and reports:

- **Video decoders**: which of H.264, H.265 and AV1 OpenNOW can decode in
  hardware, and whether H.265 does 10-bit HDR. On the vendor image it also
  checks for Rockchip's MPP decoder service.
- **HDMI and the TV**: which board port the TV is on (it warns if that's
  HDMI1 rather than HDMI0), the modes the driver offers (a pass or warning each for
  4K60, 1440p120 and 4K120), what the TV's EDID says about HDMI 2.1 FRL, HDR10,
  BT.2020 colour and its VRR range, and whether the kernel has the HDR and VRR
  display properties.
- **Kiosk and GPU**: that the kiosk is running, that the open Panthor GPU
  driver is loaded, and whether sway kept the Vulkan renderer (needed for HDR).
- **Network**: the Ethernet link speed and a DNS lookup of GeForce NOW.
- **Audio**: the HDMI sound card and how many PCM channels the TV accepts
  (GeForce NOW sends at most 7.1 PCM).
- **Controllers**: 8BitDo receivers and every game controller Linux sees.
- **Cloud G-SYNC**: whether the GeForce NOW server accepted Cloud G-SYNC in
  the last session, and whether it paced frames for VRR (`sender_paced=1` in
  OpenNOW's log). The box can't switch the TV to VRR yet, so this only shows
  what the server does. To try it, turn on **Cloud G-Sync** in OpenNOW's
  settings (or the quick menu during a stream), play any game for a minute,
  quit, and run `opennow-check` again.

It ends with a short summary. A copy, with the raw details behind it (the TV's
EDID decoded, the display connector properties, the decoder probe and the
relevant kernel log lines), is saved in `/var/log/opennow-check/`. The last
lines of the output show the `scp` command to copy it off the box.

Run it on both images if you try the 4K120 one: the HDMI section shows whether
Rockchip's kernel offers 4K120 on your TV. If no HDMI 2.1 FRL shows up for the
TV, move the cable to one of the TV's HDMI 2.1 ports and turn on its enhanced
HDMI format setting for that input.

## What's in the image

| Part | What it does |
| --- | --- |
| Armbian (Debian trixie) with the "edge" kernel (Linux 7.0 or newer), plus one HDR patch | Operating system and drivers for the RK3588: AV1 and H.265 video decoders, GPU, HDMI, Ethernet, USB |
| Mesa | Open-source GPU drivers for the Mali-G610 |
| PipeWire | Audio over HDMI |
| sway 1.12 | The display server. It shows OpenNOW full screen and switches the TV to HDR |
| OpenNOW | The GeForce NOW client, from this repository's ARM64 build |
| `opennow-kiosk.service` | Logs in the locked-down `gfn` user on the TV and runs OpenNOW, restarting it if it closes |
| `70-8bitdo.rules` | Gives OpenNOW full access to 8BitDo controllers and receivers |
| `60-rockchip-media.rules` | On the vendor kernel, lets OpenNOW use the MPP video decoder |
| `opennow-check` | The arrival-day hardware report (see above), with `edid-decode` and `modetest` for its raw details |

Armbian publishes the Orange Pi 5 Max with its "edge" kernel (and "vendor"),
so the build starts from that image and replaces the kernel with the patched
edge build. For boards that also have a "current" image (still Linux 6.x, like
the Orange Pi 5), the build starts from it and switches to "edge". Linux 7.0 added the RK3588's H.265 decoder, which can
handle 4K120 streams (the AV1 decoder stops at 4K60). To build with the
"current" kernel instead, run the build with `KERNEL_BRANCH=current`.

## HDR

The box streams in HDR when the TV supports it and HDR is on in OpenNOW's
settings. Three parts make that work:

- OpenNOW decodes 10-bit H.265 on the RK3588's hardware decoder.
- sway 1.12, built from source because Debian trixie's sway is too old,
  switches the HDMI output to HDR10 at start-up (`output * hdr on` in
  `/etc/opennow/sway-kiosk.conf`). Everything else on screen is shown in HDR
  too.
- The kernel carries one extra patch: the HDMI Colorspace setting, which tells
  the TV the picture uses BT.2020 colours. See `image/kernel/README.md`.

sway leaves HDR off, and logs why in `journalctl -u opennow-kiosk -b`, when
the TV doesn't report HDR support or the GPU's Vulkan driver can't be used.
If sway can't start with Vulkan at all, the kiosk restarts it with OpenGL ES in
SDR.

Over HDMI 2.0, 4K at 60Hz and 1440p at 120Hz only fit 8 bits per colour in
RGB, so HDR there can show some banding. HDMI 2.1 (FRL) support in the kernel
will lift that.

## 4K120 image (Rockchip's kernel)

Mainline Linux can't yet use the RK3588's HDMI 2.1 mode (FRL), so the main
image tops out at 4K60 and 1440p120. Rockchip's own kernel (Linux 6.1, Armbian's
"vendor" branch) can, and others have run 4K120 H.265 game streams on it. The
vendor image is the main image built with `KERNEL_BRANCH=vendor`, which:

- installs the vendor kernel instead of the edge one, and turns on the open
  Panthor GPU driver (the `rockchip-rk3588-panthor-gpu` overlay in
  `/boot/armbianEnv.txt`), which Mesa needs;
- decodes through Rockchip's MPP library, built from source by `build-mpp.sh`,
  because that kernel reaches the video decoders through `/dev/mpp_service`
  rather than V4L2. OpenNOW picks MPP automatically when that device exists;
- needs no HDR patch: the vendor HDMI driver already has the Colorspace
  setting.

On the Orange Pi 5 Max the vendor image starts from Armbian's own vendor
image, so the boot loader and kernel come as a matched pair.

4K120 is H.265 only (the AV1 decoder stops at 4K60), and it needs the board's
HDMI0 port and one of the TV's HDMI 2.1 ports. This image is untested on a
real board so far.

The image build lives in `rk3588/image/`. `build-kernel.sh` builds the patched
kernel, `build-sway.sh` builds sway, `build-mpp.sh` builds Rockchip's MPP
library, `build-image.sh` puts the image together,
and `.github/workflows/rk3588-image.yml` runs them on GitHub's ARM64 machines.
The kernel, sway and MPP builds are cached between runs.

## Virtual boot test

After each image build, GitHub boots a throwaway copy of the image in QEMU, a
virtual ARM64 computer, to catch setup mistakes before you flash a card. The
results appear on the workflow run's summary page, and a screenshot and serial
log are saved under **virtual-boot-test-results**.

QEMU can't emulate the RK3588 itself, so the test copy swaps in Debian's generic
ARM64 kernel and adds `visl`, Linux's virtual video decoder. visl accepts AV1
through the same interface as the RK3588's hardware decoder (but outputs test
patterns), so the test checks that:

- the kiosk service starts, and `sway` and OpenNOW are running
- OpenNOW finds a V4L2 request AV1 decoder
- `opennow-check` runs to the end (its hardware checks fail in the VM, which
  is expected)

It can't test the real AV1 decoder, the Mali GPU, HDMI 2.1 output, the Ethernet
chip or the 8BitDo receivers. Those need the board. The files are in
`rk3588/vm-test/`, and none of the test-only changes go into the real image.

## Other boards

The image targets the Orange Pi 5 Max by default. Any RK3588 or RK3588S board
that Armbian publishes a Debian trixie minimal image for should work: run the
**RK3588 Stable image** workflow by hand and set **board** to its Armbian
name, or pass `BOARD=<name>` to `build-image.sh`. For the original Orange Pi 5,
use `orangepi5`: connect it with a 5V 4A supply, and use a USB-C to USB-A
adapter for a fourth receiver, since it has three USB-A ports.
