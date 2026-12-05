# RK3588 Beta image (HDMI 2.1 FRL + VRR)

The **Beta** image: an experimental kernel and SD card image for the Orange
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

Armbian's Linux 7.4-rc5 kernel for the RK3588, plus three layers of patches,
applied in this order:

| Folder | What | Pinned to |
| --- | --- | --- |
| `kernel/backports/` | 260 newer graphics-tree commits Collabora's work depends on | drm-misc-next `45a0af0666f5` |
| `kernel/collabora/` | Collabora's unreleased HDMI 2.1 FRL series (56 commits) | `cristicc/hdmi-frl` at `0bc93fd` |
| `kernel/opennow/` | Our changes (below) | this repository |

Each folder's `SOURCE` file says exactly where its patches came from and what
was left out. We never write to Collabora's repository; their commits are
copied here as patch files.

Our changes (`kernel/opennow/`):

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
   their latest code (some no longer compiled after their Dec 4 rebase).
6. **HDMI 2.1 VRR** (patches 0007 to 0010): the VTEM packet, the
   `vrr_capable` property sway looks at, and VOP2 front-porch stretching.
   The Beta image turns on adaptive sync in sway. See `notes/vrr.md`.
7. **Likely flicker fix** (patch 0011): the PHY is told the colour depth in
   FRL mode too, as the vendor driver does. It can be turned off at runtime
   for an A/B test (`rockchipdrm.frl_phy_bpc`). See
   `notes/link-training-review.md`.

The policies are opt-in flags, set only for the RK3588, so other drivers and
the RK3576 behave as before.

`notes/link-training-review.md` compares Collabora's link training and 48G
PHY setup with Rockchip's vendor driver and lists what to look at on the
board. `notes/vrr.md` explains the VRR layer and how to check it.

## How it's built

`.github/workflows/rk3588-frl-sandbox.yml` (**RK3588 Beta image**) runs on
pull requests that touch this folder, or by hand from the Actions tab:

- **KUnit tests in QEMU** (`kunit.sh`): applies the same patch stack to
  Linux v7.4-rc5 and runs the DRM test suites (809 tests) on an emulated
  arm64 machine. This checks the logic, not the HDMI signal.
- **Kernel** (`build-kernel.sh`): Armbian's build framework, with the three
  patch folders as user patches. The packages keep Armbian's "edge" names so
  the Stable image builder installs them unchanged.
- **Image**: a copy of the Stable `rk3588/image/` builder, given the Beta
  kernel, the extra files in `rootfs/` (sway's adaptive sync, the Claude
  Code services and sign-in page, the SSH setting) and
  `image/claude-code.sh`, which the copy runs at the end of its chroot step
  to install Claude Code, tmux and avahi (for `opennow-box.local`). The Stable folder
  itself is never changed. The artifact is `opennow-box-image-beta` and the
  file is named `opennow-box-beta-orangepi5-max-<version>.img.xz`.

To run the tests locally:

```sh
git clone --depth 1 --branch v7.4-rc5 https://github.com/torvalds/linux
git clone --depth 1 https://github.com/armbian/build   # then check out 1b7b414
bash rk3588-frl-sandbox/kunit.sh linux build
```

## Updating Collabora's series

Collabora rebases their branch often. To move to a newer head: fetch it,
cherry-pick the new commits onto the same base, re-export with
`git format-patch --zero-commit`, update `kernel/collabora/SOURCE`, and check
that our patches still apply and the tests pass.
