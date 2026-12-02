#!/usr/bin/env python3
"""Check the virtual boot test's serial log and write a Markdown summary.

Usage: check-report.py <report.txt> <summary.md>
Exits non-zero if any required check fails.
"""
import json
import re
import sys


def field(report, name):
    match = re.search(rf"^{name}: (.*)$", report, re.MULTILINE)
    return match.group(1).strip() if match else ""


def main():
    try:
        log = open(sys.argv[1], encoding="utf-8", errors="replace").read()
    except FileNotFoundError:
        log = ""
    start = log.rfind("=== BOOT-TEST REPORT ===")
    report = log[start:] if start >= 0 else ""

    av1 = None
    probe_line = field(report, "probe_json")
    try:
        ready = json.loads(probe_line)
        for backend in ready.get("capabilities", {}).get("videoBackends", []):
            if backend.get("backend") == "v4l2":
                av1 = next((c for c in backend.get("codecs", []) if c.get("codec") == "av1"), None)
    except (json.JSONDecodeError, AttributeError):
        ready = None

    # OpenNOW marks AV1 usable only when both the V4L2 request decoder and
    # Vulkan presentation work. QEMU has no real GPU, so presentation may fail;
    # what this test checks is that the decoder itself was found.
    reason = (av1 or {}).get("reason") or ""
    decoder_problem = re.search(r"stateless|request discovery|/dev/video|ffmpeg", reason, re.I)
    av1_ok = bool(av1) and (av1.get("available") or not decoder_problem)
    if not av1:
        av1_detail = "streamer did not answer" if ready is None else "AV1 not listed for the v4l2 backend"
    elif av1.get("available"):
        av1_detail = "decoder found and usable"
    else:
        av1_detail = ("decoder found; unusable only because: " if av1_ok else "decoder not found: ") + reason

    check_status = field(report, "opennow_check_status")
    check_ran = check_status in ("0", "1") and "== Summary ==" in report \
        and not re.search(r"check_\w+ crashed|Summary crashed", report)
    check_detail = f"exit status {check_status or 'missing'}" + ("" if check_ran else "; see the serial log")

    checks = [
        ("Boot report written", bool(report), "the VM reached the report service"),
        ("Kiosk service active", field(report, "kiosk_state") == "active", field(report, "kiosk_state") or "no report"),
        ("sway compositor running", field(report, "sway_running") == "yes", field(report, "sway_running") or "no report"),
        ("OpenNOW running", field(report, "opennow_running") == "yes", field(report, "opennow_running") or "no report"),
        ("Screenshot taken", field(report, "screenshot") == "saved", field(report, "screenshot") or "no report"),
        ("Fake AV1 decoder (visl) loaded", field(report, "visl_loaded") == "yes", field(report, "visl_loaded") or "no report"),
        ("OpenNOW finds the V4L2 request AV1 decoder", av1_ok, av1_detail),
        # The VM has no HDMI or real decoders, so failed hardware checks are
        # expected (status 1); status 2 or no summary means the tool broke.
        ("Arrival-day check (opennow-check) runs", check_ran, check_detail),
    ]

    lines = ["## Virtual boot test", "", "| Check | Result | Detail |", "| --- | --- | --- |"]
    for name, ok, detail in checks:
        lines.append(f"| {name} | {'✅' if ok else '❌'} | {str(detail).replace('|', '/')} |")
    lines += ["", f"Board kernel in the image: `{field(report, 'board_kernel') or 'unknown'}`",
              "", f"Generic kernel used by the VM: `{field(report, 'kernel') or 'unknown'}`",
              "", "The screenshot and full serial log are in the run's artifacts."]
    summary = "\n".join(lines) + "\n"
    open(sys.argv[2], "w", encoding="utf-8").write(summary)
    print(summary)
    sys.exit(0 if all(ok for _, ok, _ in checks) else 1)


if __name__ == "__main__":
    main()
