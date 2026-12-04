# FRL link training: Collabora vs Rockchip's vendor driver

Review of Collabora's `cristicc/hdmi-frl` branch (head `0bc93fd`, Dec 4 2026)
against Rockchip's vendor 6.1 driver (`armbian/linux-rockchip` at `372ce58`),
done before the first board test. Both follow the HDMI 2.1 link training
states: LTS:1 (read sink), LTS:2 (set rate), LTS:3 (training patterns),
LTS:4 (lower the rate), LTS:P (passed, watch for retrain), LTS:L (give up).

## Where they match

| Step | Collabora (DRM core, `drm_hdmi_helper.c`) | Vendor (`dw-hdmi-qp.c`) |
| --- | --- | --- |
| LTS:2 wait for FLT_ready | 50 polls x 20 ms (1 s) | same idea, 20 ms polls |
| LTS:3 timeout | 2 s, or none in sink test mode | 2 s, or none in test mode |
| LTS:3 "Nyquist" pattern 3 on all lanes | ignored outside test mode | same |
| LTS:3 FFE level-up request (0xE) | raises TxFFE up to the source max (3) | same |
| LTS:P wait for FLT_start | 2 s | 2 s |
| LTS:P retrain poll | every 100 ms (spec: at most 250 ms) | every 100 ms |
| 48G PHY PLL settings | same LCPLL values as vendor (mdiv 125) | reference |

## Differences that matter for the board test

1. **Rate step-down floor.** The vendor driver never steps below 8 Gbps x 4
   lanes (32G). Collabora steps down as far as the sink asks and had a FIXME
   for "below what the mode needs". **Our patch fixes that:** LTS:4 now stops
   if the lower rate can't carry the current mode (FRL-only, so the output
   stays off with a clear log line instead of a corrupted picture).
2. **What happens when training fails.** Vendor: leaves FRL off and gives up.
   Collabora: falls back to TMDS. **Ours:** FRL only, no TMDS fallback. The
   kernel log says `FRL link training failed at RxL Gbps, output stays off`.
3. **When FRL is used at all.** Vendor and Collabora only use FRL above the
   600 MHz TMDS limit (so 4K60 8-bit uses TMDS). **Ours:** on the RK3588,
   every mode goes over FRL when the TV advertises FRL, and modes are refused
   when it doesn't. This follows the "no TMDS path at all" rule. It is the
   least-tested path in Collabora's code, so low resolutions over FRL are
   something to check.
4. **Sink version check.** Vendor fails LTS:1 straight away if the TV's SCDC
   sink version reads 0. Collabora doesn't check. Low risk: the next state
   fails within 1 s anyway.
5. **Retrain from LTS:P.** When the TV asks for a retrain after success, the
   vendor driver mutes video, waits 50 ms and restarts at LTS:2. Collabora
   goes back to LTS:3 (what the HDMI 2.1 spec describes). Worth watching if
   the picture drops out after a few seconds.
6. **TV quirk.** After FLT_start the vendor driver toggles null packets 200
   times "for compatibility with tv changhong d8k no signal issue". Not in
   Collabora. Only relevant if the Hisense shows "no signal" after training
   passes.
7. **50 ms PHY settle.** Vendor waits 50 ms after PHY init before starting
   training. Collabora doesn't add this wait. Another candidate if
   LTS:2 or LTS:3 fails on the first try but works on a replug.

## The >10 Gbps/lane flicker (why Collabora capped at 40G)

We lifted the cap, as decided. Static reading points at these candidates,
to check on the board in this order:

1. **10-bit at 12G.** The vendor glue tells the PHY/VOP about 10-bit colour
   in FRL mode (`COLOR_DEPTH_10BIT | HDMI_FRL_MODE` in its bus width). Check
   whether the flicker only happens at 10-bit, or also at 8-bit 4K120.
2. **VOP2 clocks at 48G.** Collabora scales VOP2's ACLK for FRL. A flicker
   (rather than no picture) points at the pixel pipeline running short of
   bandwidth. Compare the ACLK and DCLK rates in `/sys/kernel/debug/clk`
   with the vendor kernel at the same mode.
3. **TxFFE level.** If training settles at a high FFE level at 12G, the
   signal may be marginal for that cable. The kernel debug log prints the
   level. Try a certified Ultra High Speed cable first.

## What the board test should record

- `dmesg | grep -i -E 'frl|lts'` with `drm.debug=0x104`, at 4K60, 4K120 and
  4K144, 8-bit and 10-bit.
- The FRL rate the TV reports in its info screen.
- Whether a flicker appears, and at which rate (40G vs 48G).
