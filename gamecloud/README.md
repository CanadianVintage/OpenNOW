# GameCloud

GameCloud is a purpose-built cloud gaming system for the Orange Pi 5 Max:
power on, one game library, stream. It is built in stages, each one a box
that can be used or judged on the board. The plan:
<https://claude.ai/artifact/GtLvMUPUWNHd8LRJDqZnd7>. The stage 0 audit it
starts from: <https://claude.ai/artifact/XvtM1ydMXvfaPnMNJCjeTX>.

Nothing in this folder changes the **Stable** (`rk3588/`) or **Beta**
(`rk3588-frl-sandbox/`) images, and nothing here has run on the board yet.

## Kernel (`kernel/`)

Our own Linux kernel for one board, built straight from Linux's source with
no distribution build framework.

- **Linux 7.4** (`kernel/SOURCES`). 7.4-rc5 for now, moving to the final
  7.4 when it is released. Moving to **7.5** will be a new GameCloud
  release, installed on the board only after testing; most backports below
  go away then.
- **From an empty configuration**: `make allnoconfig` plus
  `kernel/config/gamecloud.config`, which is the stage 0 keep list and the
  basics every system needs. After configuring, `check-config.sh` fails the
  build if any requested option didn't take effect, so nothing is silently
  dropped. About 820 options end up on, against Beta's 3,429.
- **Everything built in**, no loadable modules. The 2.5GbE chip's and the
  GPU's firmware files are built into the kernel too, downloaded from
  linux-firmware at a pinned tag and checked against `SOURCES`.
- **FRL only**, as on Beta: the picture only works on an HDMI 2.1 input
  (Hisense HDMI 3 or 4, enhanced HDMI on). It only has to work on Scott's TV.
- **One device tree**: Linux's own `rk3588-orangepi-5-max.dtb`.

### Patches (`kernel/patches/`)

Applied folder by folder, then by name. A patch that doesn't apply stops the
build.

| Folder | Count | What |
| --- | --- | --- |
| `1-armbian/` | 41 + 1 | Armbian's RK3588 fixes the audit kept (watchdog across sleep, audio DMA, USB resume, decoder power, SD card, RTL8125 LEDs, ...). |
| `2-backports/` | 55 + 2 | Newer graphics-tree commits the HDMI work needs. All are in Linux 7.5. |
| `3-collabora/` | 35 + 13 | Collabora's HDMI 2.1 FRL series. |
| `4-gamecloud/` | 10 | Ours: FRL-only and 10-bit policies, HDR colour space, VRR (VTEM + VOP2 front-porch stretch), the PHY colour-depth flicker fix, and a new one-line fix so HDMI audio's codec is built. |

The "+ N" patches weren't on the keep list but are needed so the kept ones
apply cleanly: 14 only change kernel self-tests (which aren't built), 1
changes the V3D driver (not built), and 1 is a small USB 2 PHY timing change
from Armbian that the kept USB PHY clock fix is written against. Three
patches had their surrounding context refreshed so they apply without
Armbian's RK3562 display patch, which would have dragged in a whole RK3562
clock driver; each says so at its top, and the code they change is the same.

Where they came from: Armbian's `patch/kernel/archive/rockchip64-7.4` at
armbian/build `1b7b414`; drm-misc-next at `45a0af0666f5`; Collabora's
`cristicc/hdmi-frl` at `0bc93fd`; ours from `rk3588-frl-sandbox/kernel/opennow/`
(the same patches Beta carries) plus `0012`. These are copies: GameCloud's
kernel is its own fork and changes here never affect Beta.

Changes from the stage 0 lists, found while building:

- Armbian's `general-cryptov1-trng` is left out: it is for the older
  RK3288/RK3399 crypto block. The RK3588's own random number generator is
  Linux's `HW_RANDOM_ROCKCHIP`.
- `ARM64_ERRATUM_834220` is left out: it only exists with KVM.
- `STAGING_MEDIA` is left out: the rkvdec decoder isn't in staging any more.
- The K400 keyboard's receiver works as a plain USB keyboard and mouse, so
  no Logitech driver is built.

### Build

GitHub Actions builds it on every pull request that touches this folder
(**GameCloud kernel** in the Actions tab). Two artifacts come out:

- `gamecloud-kernel`: the GameCloud kernel. `Image`, the board's `.dtb`,
  the final `config`, `System.map` and `build-info.txt`.
- `gamecloud-kernel-board-test`: the same kernel plus
  `config/board-test.config`, which adds what Beta's Debian (systemd, sway,
  Claude Code) needs. GameCloud has no programs of its own yet, so this is
  how the kernel gets its first board test: on a **copy** of the Beta card.

To build locally on Linux (cross-compiling from x86 needs
`gcc-aarch64-linux-gnu`):

```sh
bash gamecloud/kernel/build.sh out/                      # GameCloud kernel
bash gamecloud/kernel/build.sh out/ gamecloud/kernel/config/board-test.config
```
