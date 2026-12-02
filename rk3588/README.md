# OpenNOW box for the Orange Pi 5 (RK3588S)

A small GeForce NOW box: an Orange Pi 5 that boots straight into OpenNOW's
controller-friendly TV interface. The 4GB model is enough; OpenNOW needs well
under that.

## Get the SD card image

1. Open the repository's **Actions** tab and pick **RK3588 SD card image**.
2. Open the newest green run and download **opennow-box-image**.
3. Unzip the download. Inside is `opennow-box-orangepi5-<version>.img.xz`
   and its `.sha256` checksum.

The image is rebuilt automatically after every successful ARM64 build on `main`.
You can also start a build by hand with **Run workflow**.

## Flash and boot

1. Write the `.img.xz` file to a microSD card (16GB or larger) with
   [balenaEtcher](https://etcher.balena.io). You don't need to unzip the `.xz`.
2. Put the card in the Orange Pi, connect HDMI to one of the TV's HDMI 2.1
   ports, plug in Ethernet and the 8BitDo receivers, then connect a 5V 4A USB-C
   power supply. The board has three USB-A ports; a fourth receiver needs a
   USB-C to USB-A adapter in the USB-C port.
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

Armbian's "current" kernel is still Linux 6.x, so the build switches the image
to Armbian's "edge" kernel. Linux 7.0 added the RK3588's H.265 decoder, which can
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

The image build lives in `rk3588/image/`. `build-kernel.sh` builds the patched
kernel, `build-sway.sh` builds sway, `build-image.sh` puts the image together,
and `.github/workflows/rk3588-image.yml` runs them on GitHub's ARM64 machines.
The kernel and sway builds are cached between runs.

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

It can't test the real AV1 decoder, the Mali GPU, HDMI 2.1 output, the Ethernet
chip or the 8BitDo receivers. Those need the board. The files are in
`rk3588/vm-test/`, and none of the test-only changes go into the real image.

## Other boards

The image targets the Orange Pi 5 by default. Any RK3588 or RK3588S board that
Armbian publishes a Debian trixie "current" minimal image for should work: run
the **RK3588 SD card image** workflow by hand and set **board** to its Armbian
name (for example `orangepi5-plus`), or pass `BOARD=<name>` to `build-image.sh`.
