# OpenNOW box for the Orange Pi 5 Plus (RK3588)

A small GeForce NOW box: an Orange Pi 5 Plus that boots straight into OpenNOW's
controller-friendly TV interface.

## Get the SD card image

1. Open the repository's **Actions** tab and pick **RK3588 SD card image**.
2. Open the newest green run and download **opennow-box-orangepi5plus-image**.
3. Unzip the download. Inside is `opennow-box-orangepi5plus-<version>.img.xz`
   and its `.sha256` checksum.

The image is rebuilt automatically after every successful ARM64 build on `main`.
You can also start a build by hand with **Run workflow**.

## Flash and boot

1. Write the `.img.xz` file to a microSD card (16GB or larger) with
   [balenaEtcher](https://etcher.balena.io). You don't need to unzip the `.xz`.
2. Put the card in the Orange Pi, connect HDMI to one of the TV's HDMI 2.1
   ports, plug in Ethernet and the 8BitDo receivers, then connect power.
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
| Armbian (Debian trixie, mainline kernel) | Operating system and drivers for the RK3588: AV1 video decoder, GPU, HDMI, 2.5GbE, USB |
| Mesa | Open-source GPU drivers for the Mali-G610 |
| PipeWire | Audio over HDMI |
| cage | A minimal display server that shows one app full screen |
| OpenNOW | The GeForce NOW client, from this repository's ARM64 build |
| `opennow-kiosk.service` | Logs in the locked-down `gfn` user on the TV and runs OpenNOW, restarting it if it closes |
| `70-8bitdo.rules` | Gives OpenNOW full access to 8BitDo controllers and receivers |

The image build lives in `rk3588/image/`. `build-image.sh` does the work and
`.github/workflows/rk3588-image.yml` runs it on GitHub's ARM64 machines.
