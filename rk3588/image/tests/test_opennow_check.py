"""Unit tests for rk3588/image/rootfs/usr/local/sbin/opennow-check.

Run with: python3 -m unittest discover -s rk3588/image/tests
"""
import importlib.machinery
import importlib.util
import os
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(HERE, "..", "rootfs", "usr", "local", "sbin", "opennow-check")
loader = importlib.machinery.SourceFileLoader("opennow_check", SCRIPT)
spec = importlib.util.spec_from_loader("opennow_check", loader)
check = importlib.util.module_from_spec(spec)
loader.exec_module(check)


def dtd(clock_khz, hact, hblank, vact, vblank):
    c = clock_khz // 10
    return bytes([c & 0xFF, c >> 8, hact & 0xFF, hblank & 0xFF, ((hact >> 8) << 4) | (hblank >> 8),
                  vact & 0xFF, vblank & 0xFF, ((vact >> 8) << 4) | (vblank >> 8),
                  88, 44, 0x45, 0, 0, 0, 0, 0, 0, 0x1E])


def checksum(block):
    return bytes(block) + bytes([(-sum(block)) & 0xFF])


def tv_edid(frl=True):
    """A Hisense-style HDMI 2.1 TV: 4K60 preferred, 4K120, 1440p120, HDR10, VRR 48-120."""
    base = bytearray(127)
    base[0:8] = b"\x00\xff\xff\xff\xff\xff\xff\x00"
    word = ((ord("H") - 64) << 10) | ((ord("E") - 64) << 5) | (ord("C") - 64)
    base[8:10] = word.to_bytes(2, "big")
    base[10:12] = (0x0030).to_bytes(2, "little")
    base[18], base[19], base[20] = 1, 3, 0x80
    base[24] = 0x0A
    base[38:54] = b"\x01" * 16
    base[54:72] = dtd(594000, 3840, 560, 2160, 90)
    base[72:90] = b"\x00\x00\x00\xfc\x00" + b"HISENSE\n     "
    base[90:108] = b"\x00\x00\x00\x10\x00" + b"\x00" * 13
    base[108:126] = b"\x00\x00\x00\x10\x00" + b"\x00" * 13
    base[126] = 1

    blocks = bytearray()
    blocks += bytes([2 << 5 | 4, 16 | 0x80, 97, 118, 63])                     # video
    blocks += bytes([1 << 5 | 6, 1 << 3 | 7, 0x7F, 0x07, 10 << 3 | 5, 0x07, 0x01])  # PCM 8ch, E-AC-3 6ch Atmos
    blocks += bytes([3 << 5 | 7, 0x03, 0x0C, 0x00, 0x10, 0x00, 0xB8, 0x3C])  # HDMI 1.4 VSDB
    hf = [0x01, 120, 0x80, (6 << 4 if frl else 0), 0x02, 48, 120]
    blocks += bytes([3 << 5 | (3 + len(hf)), 0xD8, 0x5D, 0xC4] + hf)         # HF-VSDB
    blocks += bytes([7 << 5 | 3, 0x05, 0xE0, 0x00])                           # colorimetry
    blocks += bytes([7 << 5 | 5, 0x06, 0x0D, 0x01, 0x70, 0x00])               # HDR static metadata
    cta = bytearray([0x02, 0x03, 4 + len(blocks), 0x70]) + blocks
    cta += dtd(497760, 2560, 160, 1440, 85)
    cta += bytes(127 - len(cta))
    return checksum(base) + checksum(cta)


MODETEST = """\
Connectors:
id\tencoder\tstatus\t\tname\t\tsize (mm)\tmodes\tencoders
215\t214\tconnected\tHDMI-A-1       \t1210x680\t\t3\t214
  modes:
\tindex name refresh (Hz) hdisp hss hse htot vdisp vss vse vtot
  #0 3840x2160 60.00 3840 4016 4104 4400 2160 2168 2178 2250 594000 flags: phsync, pvsync; type: preferred, driver
  #1 2560x1440 120.00 2560 2608 2640 2720 1440 1443 1448 1525 497760 flags: phsync, nvsync; type: driver
  #2 1920x1080i 60.00 1920 2008 2052 2200 1080 1084 1094 1125 74250 flags: phsync, pvsync, interlace; type: driver
  props:
\t1 EDID:
\t\tflags: immutable blob
\t\tblobs:

\t\tvalue:
\t\t\t00ffffffffffff00
\t2 DPMS:
\t\tflags: enum
\t\tenums: On=0 Standby=1 Suspend=2 Off=3
\t\tvalue: 0
\t30 Colorspace:
\t\tflags: enum
\t\tenums: Default=0 BT2020_RGB=9
\t\tvalue: 0
\t31 HDR_OUTPUT_METADATA:
\t\tflags: blob
\t\tblobs:

\t\tvalue:
\t32 max bpc:
\t\tflags: range
\t\tvalues: 8 12
\t\tvalue: 10
\t33 vrr_capable:
\t\tflags: immutable range
\t\tvalues: 0 1
\t\tvalue: 0
216\t0\tdisconnected\tHDMI-A-2       \t0x0\t\t0\t217
  props:
CRTCs:
"""

INPUT_DEVICES = """\
I: Bus=0003 Vendor=2dc8 Product=3106 Version=0111
N: Name="8BitDo Ultimate 2.4G Wireless  Controller"
P: Phys=usb-xhci-hcd.0.auto-1/input0
H: Handlers=event2 js0
B: EV=1b

I: Bus=0019 Vendor=0000 Product=0000 Version=0000
N: Name="adc-keys"
H: Handlers=kbd event0
"""


class EdidTests(unittest.TestCase):
    def test_hdmi21_tv(self):
        e = check.parse_edid(tv_edid())
        self.assertEqual(e["manufacturer"], "HEC")
        self.assertEqual(e["name"], "HISENSE")
        self.assertEqual(e["max_frl"], "48 Gbps (4 lanes x 12)")
        self.assertEqual(e["max_tmds_mhz"], 600)
        self.assertEqual(e["vrr"], (48, 120))
        self.assertTrue(e["allm"])
        self.assertIn("HDR10 (PQ)", e["eotfs"])
        self.assertIn("HLG", e["eotfs"])
        self.assertIn("BT2020RGB", e["colorimetry"])
        self.assertEqual(e["vics"], [16, 97, 118, 63])
        for mode in ((3840, 2160, 60), (3840, 2160, 120), (2560, 1440, 120), (1920, 1080, 120)):
            self.assertTrue(check.has_mode(e["modes"], *mode), mode)
        pcm = [a for a in e["audio"] if a["format"] == "PCM"]
        self.assertEqual(pcm[0]["channels"], 8)
        self.assertTrue(any(a.get("atmos") for a in e["audio"]))

    def test_hdmi20_port(self):
        e = check.parse_edid(tv_edid(frl=False))
        self.assertIsNone(e["max_frl"])

    def test_garbage(self):
        self.assertIsNone(check.parse_edid(b""))
        self.assertIsNone(check.parse_edid(b"\x01" * 256))


class ModetestTests(unittest.TestCase):
    def test_connectors(self):
        conns = check.parse_modetest(MODETEST)
        self.assertEqual([c["name"] for c in conns], ["HDMI-A-1", "HDMI-A-2"])
        hdmi = conns[0]
        self.assertEqual(hdmi["status"], "connected")
        self.assertEqual(len(hdmi["modes"]), 3)
        self.assertTrue(hdmi["modes"][2]["interlaced"])
        self.assertEqual(hdmi["modes"][1]["hz"], 120.0)
        self.assertIn("preferred", hdmi["modes"][0]["type"])
        self.assertEqual(hdmi["props"]["Colorspace"], "0")
        self.assertEqual(hdmi["props"]["HDR_OUTPUT_METADATA"], "blob")
        self.assertEqual(hdmi["props"]["max bpc"], "10")
        self.assertEqual(hdmi["props"]["vrr_capable"], "0")
        self.assertEqual(conns[1]["modes"], [])


ENCODERS = """\
Encoders:
id\tcrtc\ttype\tpossible crtcs\tpossible clones\t
214\t71\tTMDS\t0x00000001\t0x00000001
217\t0\tTMDS\t0x00000002\t0x00000002

"""


class BoardPortTests(unittest.TestCase):
    def test_encoders_and_connector_encoders(self):
        conns = check.parse_modetest(ENCODERS + MODETEST)
        self.assertEqual([c["encoders"] for c in conns], [[214], [217]])
        self.assertEqual(check.parse_encoders(ENCODERS + MODETEST), {214: 0x1, 217: 0x2})

    def test_port_from_video_port(self):
        encoders = check.parse_encoders(ENCODERS)
        missing = os.path.join(HERE, "no-such-connector")
        self.assertEqual(check.board_port(missing, [214], encoders), "HDMI0")
        self.assertEqual(check.board_port(missing, [217], encoders), "HDMI1")
        self.assertIsNone(check.board_port(missing, [], encoders))
        self.assertIsNone(check.board_port(missing, [214], {214: 0x3}))

    def test_port_from_ddc_bus(self):
        import tempfile
        with tempfile.TemporaryDirectory() as tmp:
            bus = os.path.join(tmp, "devices", "platform", "fdea0000.hdmi", "i2c-7")
            os.makedirs(bus)
            conn = os.path.join(tmp, "card0-HDMI-A-2")
            os.makedirs(conn)
            os.symlink(bus, os.path.join(conn, "ddc"))
            # The DDC bus wins over the encoder's video ports.
            self.assertEqual(check.board_port(conn, [214], check.parse_encoders(ENCODERS)), "HDMI1")


class InputTests(unittest.TestCase):
    def test_joysticks(self):
        devs = check.parse_input_devices(INPUT_DEVICES)
        pads = [d for d in devs if any(h.startswith("js") for h in d["handlers"])]
        self.assertEqual(len(pads), 1)
        self.assertEqual(pads[0]["vendor"], "2dc8")


class VerdictTests(unittest.TestCase):
    def verdicts(self, vendor, kernel_modes, props, codecs, port="HDMI0"):
        conn = check.parse_modetest(MODETEST)[0]
        tv = {"name": "HDMI-A-1", "status": "connected", "edid": check.parse_edid(tv_edid()),
              "kernel_modes": kernel_modes, "props": props if props is not None else conn["props"], "port": port}
        r = check.Report(False)
        state = {"vendor_kernel": vendor, "codecs": codecs, "renderer": "vulkan"}
        original = check.find_hdmi
        check.find_hdmi = lambda r, state: [tv]
        try:
            check.check_hdmi(r, state)
            check.check_audio(r, state)
            check.summarise(r, state)
        finally:
            check.find_hdmi = original
        return {label: (status, detail) for status, label, detail in r.verdicts}, r

    def test_mainline_image_on_hdmi21_tv(self):
        conn = check.parse_modetest(MODETEST)[0]
        modes = [(m["w"], m["h"], m["hz"]) for m in conn["modes"] if not m["interlaced"]]
        codecs = {"h265": {"available": True, "hdr": True, "backends": ["v4l2"]},
                  "av1": {"available": True, "hdr": False, "backends": ["v4l2"]},
                  "h264": {"available": True, "hdr": False, "backends": ["v4l2"]}}
        v, r = self.verdicts(False, modes, None, codecs)
        self.assertEqual(v["4K60 output"][0], check.OK)
        self.assertEqual(v["1440p120 output"][0], check.OK)
        self.assertEqual(v["4K120 output"], (check.WARN, "needs the vendor (4K120) image"))
        self.assertEqual(v["Board HDMI port"][0], check.OK)
        self.assertEqual(v["HDR10"][0], check.OK)
        self.assertEqual(v["VRR"][0], check.INFO)
        self.assertEqual(v["Surround audio"][0], check.OK)
        self.assertEqual(v["H.265 hardware decode"], (check.OK, "via v4l2, 10-bit HDR"))
        self.assertFalse(r.failed)
        text = r.render(False)
        self.assertIn("TV HDMI 2.1 FRL (on this TV port): up to 48 Gbps", text)
        self.assertLess(text.index("H.265 hardware decode"), text.index("4K60 output"))

    def test_vendor_image_with_4k120(self):
        modes = [(3840, 2160, 60.0), (3840, 2160, 120.0), (2560, 1440, 120.0)]
        codecs = {"h265": {"available": True, "hdr": True, "backends": ["v4l2"]}}
        v, r = self.verdicts(True, modes, {"Colorspace": "0", "HDR_OUTPUT_METADATA": "blob", "vrr_capable": "1"}, codecs)
        self.assertEqual(v["4K120 output"][0], check.OK)
        self.assertEqual(v["VRR"][0], check.OK)
        self.assertEqual(v["AV1 hardware decode"][0], check.WARN)
        self.assertEqual(v["H.264 hardware decode"][0], check.FAIL)

    def test_vendor_image_on_hdmi1(self):
        modes = [(3840, 2160, 60.0), (2560, 1440, 120.0)]
        codecs = {"h265": {"available": True, "hdr": True, "backends": ["mpp"]}}
        v, r = self.verdicts(True, modes, {}, codecs, port="HDMI1")
        self.assertEqual(v["Board HDMI port"][0], check.WARN)
        self.assertIn("move the cable to HDMI0", v["4K120 output"][1])

    def test_no_modes_known(self):
        v, r = self.verdicts(False, [], {}, {})
        self.assertEqual(v["4K60 output"][0], check.FAIL)
        self.assertIn("the kernel lacks", v["HDR10"][1])


PROFILE_LOG = """\
1764670000000 [streamer] prepare_profile: {"codec":"H265","finalizedStreamingFeatures":{"bitDepth":1}}
1764679000000 [shell] something: else
1764679200000 [streamer] prepare_profile: {"codec":"H265","requestedStreamingFeatures":{"codec":2,"cloudGsync":true,"reflex":true},"finalizedStreamingFeatures":{"cloudGsync":true}}
"""


class CloudGsyncTests(unittest.TestCase):
    def test_profile_log_keeps_the_newest_session(self):
        at, evidence = check.parse_profile_log(PROFILE_LOG)
        self.assertEqual(at, 1764679200000)
        self.assertTrue(evidence["finalizedStreamingFeatures"]["cloudGsync"])
        self.assertIsNone(check.parse_profile_log("no profile here"))

    def test_pacing_log(self):
        text = ("Sender frame pacing: metadata=correlated sender_paced=0 clock=capture-us; at most one unrecorded frame.\n"
                "Sender frame pacing: metadata=correlated sender_paced=1 clock=capture-us; at most one unrecorded frame.")
        self.assertEqual(check.parse_pacing_log(text), [0, 1])

    def test_setting_follows_openNOW_rule(self):
        self.assertFalse(check.gsync_setting({}))
        self.assertTrue(check.gsync_setting({"enableCloudGsync": True}))
        self.assertFalse(check.gsync_setting({"enableCloudGsync": True, "nativeCloudGsyncMode": "disabled"}))
        self.assertTrue(check.gsync_setting({"enableCloudGsync": False, "nativeCloudGsyncMode": "forced"}))

    def test_verdicts(self):
        def profile(req, fin):
            ev = {"requestedStreamingFeatures": {}, "finalizedStreamingFeatures": {}}
            if req is not None:
                ev["requestedStreamingFeatures"]["cloudGsync"] = req
            if fin is not None:
                ev["finalizedStreamingFeatures"]["cloudGsync"] = fin
            return (0, ev)
        self.assertEqual(check.gsync_verdict(True, profile(True, True), [])[0], check.OK)
        status, detail = check.gsync_verdict(True, profile(True, None), [0, 1])
        self.assertEqual(status, check.OK)
        self.assertIn("sender_paced=1", detail)
        self.assertEqual(check.gsync_verdict(True, profile(True, False), [0])[0], check.WARN)
        self.assertEqual(check.gsync_verdict(True, profile(True, None), [0])[0], check.WARN)
        self.assertEqual(check.gsync_verdict(True, profile(True, None), [])[0], check.INFO)
        status, detail = check.gsync_verdict(False, None, [])
        self.assertEqual(status, check.INFO)
        self.assertIn("turn on Cloud G-Sync", detail)


class SmokeTest(unittest.TestCase):
    def test_runs_anywhere(self):
        """On a machine with no board, every check reports instead of crashing."""
        import contextlib
        import io
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            status = check.main(["--no-save", "--no-color"])
        self.assertIn(status, (0, 1))
        text = out.getvalue()
        self.assertIn("== Summary ==", text)
        self.assertNotIn("crashed", text)


if __name__ == "__main__":
    unittest.main()
