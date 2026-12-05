# RK3588 Beta image (HDMI 2.1 FRL + VRR)

The **Beta** image: the GameCloud kernel on an SD card image for the Orange
Pi 5 Max, for getting HDMI 2.1 FRL (4K120/4K144 at 10-bit full colour) and
VRR working, with Claude Code installed for remote board tests. (It used to
be called card B, or the FRL sandbox; the folder keeps its old name.) The
**Stable** image (`rk3588/image/`) is never touched by anything in this
folder.

Expect crashes and a blank screen while testing. Recovery is always: power
off, put the Stable card back in.

## Get the image

Open the repository's **Actions** tab, pick **RK3588 Beta image**, open the
newest green run and download **opennow-box-image-beta**. Inside is
`opennow-box-beta-orangepi5-max-<version>.img.xz` and its `.sha256` checksum.
Flash it to its own microSD card.

## Claude Code on the board (no login needed)

The Beta image comes with [Claude Code](https://code.claude.com/docs/en/setup)
installed from Anthropic's signed apt repository. It starts
[Remote Control](https://code.claude.com/docs/en/remote-control) by itself at
every boot, so Claude can run board tests while you follow along in the
Claude app. You never log in to the box, and nothing needs the TV, so it
works even when there's no picture. No account or key is in the image.

**First boot only: sign Claude in from your phone.**

1. Plug the box into your router and power it on. Give it a few minutes.
2. On your phone, on the same Wi-Fi, open **http://opennow-box.local** in the
   browser. If that doesn't load, find **opennow-box** in your router's list
   of devices and open `http://<its IP address>` instead.
3. The page shows Claude Code's screen on the box. Tap the sign-in link and
   sign in to your Claude account. If the page then shows a code, copy it,
   paste it into the box on the sign-in page and tap **Send**.
4. Tap **Yes** for each yes/no question ("Trust ...?" and "Enable Remote
   Control?").
5. The page says **All set** and switches itself off. Open the Claude app:
   the session is called **OpenNOW Beta box**.

After that, Remote Control comes back by itself on every boot. If the Claude
sign-in ever ends, the sign-in page comes back on until you sign in again.

How it works: `claude-remote.service` runs `claude remote-control` (as root,
in `/root/board-test`) inside a tmux session, signing in first when needed.
`claude-signin.service` (`/usr/local/libexec/claude-signin-page`) serves the
sign-in page on port 80 only while Claude Code isn't signed in and set up,
and lets the page type only plain text into that one terminal. Claude asks
before it runs anything on the box. Remote Control needs a Pro, Max, Team or
Enterprise plan.

**SSH.** Because nobody logs in, the box's default root password is never
changed, so Beta turns off password logins over SSH
(`/etc/ssh/sshd_config.d/50-opennow-beta.conf`). Claude Code through Remote
Control is the way in. A keyboard on the box should still be able to log in on the text
console (Ctrl+Alt+F2) if the TV shows a picture.

To update Claude Code later, ask Claude to run
`apt update && apt upgrade claude-code`.

## What's in the kernel

Beta runs the **GameCloud kernel** (`gamecloud/kernel/`, see
`gamecloud/README.md`): plain Linux 7.4 for the Orange Pi 5 Max, configured
from empty, with everything built in and no modules. Beta adds a few
features its Debian needs (`gamecloud/kernel/config/beta.config`: systemd,
the text console, debugfs for board tests). It carries the kept Armbian
fixes, the graphics-tree backports, Collabora's HDMI 2.1 FRL series and our
changes, in `gamecloud/kernel/patches/`.

Our changes (`gamecloud/kernel/patches/4-gamecloud/`):

1. **FRL only.** Every mode goes over FRL, never the older TMDS signal. If
   the TV doesn't advertise FRL, no modes are offered. If link training
   fails, the output stays off and the kernel log says so. Training may still
   step down to a lower FRL rate, but never below what the mode needs.
2. **10-bit full colour first.** On TVs that support 10-bit colour, only
   modes that fit at 10-bit RGB 4:4:4 are offered, so 4K144 steps down to
   4K120 rather than to 8-bit or 4:2:2.
3. **No 40G cap.** Collabora capped the RK3588 at 10 Gbps per lane (40G)
   because of screen flicker above it. We lifted the cap to 48G. The board
   test decides whether a cap has to come back.
4. **HDR colour space** property, the same patch the Stable image carries.
5. KUnit tests for all of the above, and Collabora's own tests ported to
   their latest code (in `gamecloud/kernel/kunit/`, run only in the tests).
6. **HDMI 2.1 VRR** (patches 0007 to 0010): the VTEM packet, the
   `vrr_capable` property sway looks at, and VOP2 front-porch stretching.
   The Beta image turns on adaptive sync in sway. See `notes/vrr.md`.
7. **Likely flicker fix** (patch 0011): the PHY is told the colour depth in
   FRL mode too, as the vendor driver does. It can be turned off at runtime
   for an A/B test (`rockchipdrm.frl_phy_bpc`). See
   `notes/link-training-review.md`.
8. **HDMI audio codec** (patch 0012): dw-hdmi-qp now pulls in the HDMI
   audio codec driver, which a trimmed kernel otherwise leaves out.

The policies are opt-in flags, set only for the RK3588, so other drivers and
the RK3576 behave as before.

`notes/link-training-review.md` compares Collabora's link training and 48G
PHY setup with Rockchip's vendor driver and lists what to look at on the
board. `notes/vrr.md` explains the VRR layer and how to check it.

## How it's built

`.github/workflows/rk3588-frl-sandbox.yml` (**RK3588 Beta image**) runs on
pull requests that touch this folder or `gamecloud/kernel/`, or by hand from
the Actions tab:

- **KUnit tests in QEMU** (`gamecloud/kernel/kunit/kunit.sh`): applies the
  GameCloud patches plus the test-only ones and runs the DRM test suites (804 tests) on
  an emulated arm64 machine. This checks the logic, not the HDMI signal.
- **Kernel** (`gamecloud/kernel/build.sh` with `config/beta.config`): plain
  Linux, no Armbian build framework. The artifact is `gamecloud-kernel-beta`.
- **Image**: a copy of the Stable `rk3588/image/` builder, given the extra
  files in `rootfs/` (sway's adaptive sync, the Claude Code services and
  sign-in page, the SSH setting), `image/claude-code.sh` (Claude Code, tmux
  and avahi for `opennow-box.local`) and `image/gamecloud-kernel.sh`, which
  removes Armbian's kernel and installs the GameCloud kernel as
  `/boot/Image`, `/boot/dtb` and `/boot/uInitrd`. Both scripts run at the end
  of the copy's chroot step. The Stable folder itself is never changed. The
  artifact is `opennow-box-image-beta` and the file is named
  `opennow-box-beta-orangepi5-max-<version>.img.xz`.

To run the tests locally:

```sh
git clone --depth 1 --branch v7.4-rc5 https://github.com/torvalds/linux
bash gamecloud/kernel/kunit/kunit.sh linux
```

## Updating Collabora's series

Collabora rebases their branch often. To move to a newer head: fetch it,
cherry-pick the new commits onto the same base, re-export with
`git format-patch --zero-commit`, replace the ones in
`gamecloud/kernel/patches/3-collabora/`, update the pin in
`gamecloud/README.md`, and check that our patches still apply and the tests
pass.
