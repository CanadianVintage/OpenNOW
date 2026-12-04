# HDMI 2.1 VRR on the RK3588 (Beta image)

Variable Refresh Rate lets the TV show each frame as soon as it arrives,
instead of on a fixed 120 Hz beat. For OpenNOW that is what Cloud G-SYNC
needs on the client side. Neither mainline nor Rockchip's vendor kernel has
HDMI VRR for the RK3588; this is our own work, in the Beta image only.

## How it works

HDMI 2.1 VRR keeps the normal video timing (for example 4K120) and only
stretches the **vertical front porch**, the blank lines after each picture.
A longer front porch means a longer frame, so the refresh rate drops, down
to the TV's minimum (VRRmin, 48 Hz on most TVs).

Three pieces make that work:

1. **The TV says it can do VRR.** Its EDID (HF-VSDB) lists VRRmin and VRRmax.
   The kernel already read these. Patch 0008 turns them into the
   `vrr_capable` connector property, which is what sway looks at.
2. **The source tells the TV VRR is on.** Every frame carries a VTEM packet
   (Video Timing Extended Metadata) with `VRR_EN` set. Patch 0007 adds a
   generic packer for it; patch 0009 loads it into the HDMI controller's VTEM
   packet slot (registers `0xD00`..`0xD1C`, enable bit 9 of `0xAA8`, from the
   RK3588 TRM). The TV then accepts frames of varying length.
3. **The display controller stretches the frame.** Patch 0010. The VOP2 puts
   the front porch at the end of the frame, and its `vtotal` register can
   take effect at once. At each frame start it sets the longest frame the TV
   accepts. When a new picture is committed, it cuts the current frame short
   right away (never shorter than the normal timing). With no new picture,
   the frame repeats at the TV's minimum rate.

The Beta image turns on `adaptive_sync` in sway
(`rootfs/etc/opennow/sway-kiosk.d/50-frl-sandbox-vrr.conf`). sway only uses
it when the TV reports VRR; otherwise it keeps a fixed refresh rate. The Stable
image keeps adaptive sync off.

## What is tested before the board

- KUnit in QEMU: the VTEM bytes (VIC and non-VIC timings, MD0..MD3 fields,
  length 0 with no feature), the VRR range check, and `vrr_capable` on
  hotplug and unplug, for HDMI connectors and bridge connectors.
- A line-by-line timing model of the VOP2 scheme (not in the repo) with a
  game running at 30 to 144 fps on a 4K120, 48 Hz minimum TV: the frames
  come out at the game's own rate, down to the 48 Hz floor, with the
  interrupt arriving up to 220 us late.

What can only be checked on the board: whether the HDMI controller and the
TV accept the stretched frames, and the TV's own VRR indicator.

## On the board

1. Use HDMI 3 or 4 on the Hisense with enhanced HDMI on, and turn on the
   TV's VRR / FreeSync / Game mode setting if it has one.
2. Check the kernel saw the range and turned the packet on:
   `dmesg | grep -i 'vrr'` should show `HDMI VRR on: 120 Hz base, sink
   range 48-120 Hz` (or the TV's own range).
3. Check sway turned adaptive sync on: `swaymsg -t get_outputs` shows
   `"adaptive_sync_status": "enabled"`.
4. With `drm.debug=0x4` the kernel logs `vp0: VRR on, vtotal 2250..5625`.
5. On the TV, look at its info screen (or Game Bar) for a VRR indicator and
   a changing refresh rate while a stream runs at less than 120 fps.

If the picture breaks up or blanks when VRR is on, turn it off without
rebuilding: put `output * adaptive_sync off` in a file in
`/etc/opennow/sway-kiosk.d/` and reboot.
