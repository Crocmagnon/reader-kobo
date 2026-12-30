"""tools/kobo/drive.py without an e-reader: what would break without an error.

The values of the three models are read from the table that cargo test checks in device.rs.
"""
import re
import struct
import sys
import unittest
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "kobo"))

import drive  # noqa: E402

DEVICE_RS = (ROOT / "crates/core/src/device.rs").read_text()
CODENAMES = {"Sage": "cadmus", "Libra H₂O": "storm", "Libra Colour": "monza"}


def device_rs(codename):
    """dims, touch protocol, swapping scheme, startup rotation and mirrored axes of a model."""
    values = re.search(
        rf'\(Device::new\("{codename}"\), "[^"]+", TouchProto::(\w+), \((\d+), (\d+)\), \d+, \d+, '
        r"\w+, \w+, \(\d, \d\), (\d), (\d)\)", DEVICE_RS)
    proto, width, height, swapping, startup = values.groups()
    mirrored = re.search(rf'\(Device::new\("{codename}"\), \[((?:\([TF], [TF]\)(?:, )?){{4}})\]',
                         DEVICE_RS)
    axes = re.findall(r"\(([TF]), ([TF])\)", mirrored.group(1))[int(startup)]
    return ((int(width), int(height)), proto, int(swapping), int(startup),
            tuple(a == "T" for a in axes))


def read_fingers(data, size, mirror, fingers):
    """What parse_device_events (crates/core/src/input.rs) makes of the events, at startup."""
    packets, current, reports = {}, None, []
    for offset in range(0, len(data), 16):
        _, _, kind, code, value = struct.unpack_from("<iiHHi", data, offset)
        if kind == 3 and code == 0x39:
            if value >= 0:
                current = value
                packets[current] = {}
        elif kind == 3 and code in (0x35, 0x36):
            # The axes are swapped: x comes on 0x36.
            axis = 0 if code == 0x36 else 1
            packets[current][axis] = size[axis] - 1 - value if mirror[axis] else value
        elif kind == 3 and code == 0x3A:
            packets[current]["pressure"] = value
        elif (kind, code) == (0, 0):
            for finger, packet in packets.items():
                if packet["pressure"] > 0:
                    fingers[finger] = (packet[0], packet[1])
                else:
                    fingers.pop(finger, None)
            reports.append(dict(fingers))
            packets = {}
    return reports


class Touch(unittest.TestCase):
    def test_models_match_device_rs(self):
        self.assertEqual({m.name for m in drive.MODELS.values()}, set(CODENAMES))
        for model in drive.MODELS.values():
            with self.subTest(model.name):
                dims, proto, swapping, startup, mirror = device_rs(CODENAMES[model.name])
                self.assertEqual((model.width, model.height), dims)
                self.assertEqual(model.pressure_up, proto == "MultiC")
                self.assertEqual(startup % 2, swapping, "the axes are not swapped at startup")
                self.assertEqual(model.upright, startup)
                self.assertEqual(model.mirror, mirror)

    def test_reader_kobo_reads_the_points_where_they_were_put(self):
        for model in drive.MODELS.values():
            with self.subTest(model.name):
                points = [(0, 10, 20), (1, model.width - 1, model.height - 3)]
                data = drive.frame(model, [(*p, 60) for p in points])
                reports = read_fingers(data, (model.width, model.height), model.mirror, {})
                self.assertEqual(reports, [{i: (x, y) for i, x, y in points}])

    def test_fingers_lift(self):
        for model in drive.MODELS.values():
            with self.subTest(model.name):
                points = [(0, 10, 20), (1, 30, 40)]
                data = drive.lift(model, points)
                down = {i: (x, y) for i, x, y in points}
                if model.pressure_up:
                    size = (model.width, model.height)
                    self.assertEqual(read_fingers(data, size, model.mirror, down), [{}])
                else:
                    # MultiB: the pressure says nothing, a report without the finger lifts it.
                    self.assertEqual(data, struct.pack("<iiHHi", 0, 0, 3, 0x39, -1) + bytes(16))

    def test_a_point_off_the_screen_is_refused(self):
        with self.assertRaises(ValueError):
            drive.frame(drive.MODELS["384"], [(0, 1264, 0, 60)])

    def test_inputs_are_those_of_the_app(self):
        kobo_rs = (ROOT / "crates/plato/src/kobo.rs").read_text()
        for name, inputs in (("TOUCH_INPUTS", drive.TOUCH_INPUTS),
                             ("BUTTON_INPUTS", drive.BUTTON_INPUTS)):
            table = re.search(rf"const {name}.*?= \[(.*?)\];", kobo_rs, re.S).group(1)
            self.assertEqual(inputs, re.findall(r'"(.*?)"', table))


class Steps(unittest.TestCase):
    def test_parsing(self):
        for step, parsed in {
            "tap:10,20": ("tap", [10, 20]),
            "swipe:1,2,3,4": ("swipe", [1, 2, 3, 4]),
            "swipe:1,2,3,4,500": ("swipe", [1, 2, 3, 4, 500]),
            "two:1,2,3,4/5,6,7,8": ("two", [[1, 2, 3, 4], [5, 6, 7, 8]]),
            "poly:1,2/3,4/5,6": ("poly", [[1, 2], [3, 4], [5, 6]]),
            "turn:600,800,300,-110": ("turn", [600, 800, 300, -110]),
            "shot:after-tap": ("shot", "after-tap"),
            "sh:tail -n 2 info.log": ("sh", "tail -n 2 info.log"),
        }.items():
            self.assertEqual(drive.parse(step), parsed, step)

    def test_bad_steps_are_refused(self):
        for step in ("tap:10", "tap:10,20,30", "tap:a,b", "swipe:1,2,3", "two:1,2,3,4",
                     "poly:1,2", "shot:../x", "shot:", "sh:", "press:1,2", "tap"):
            with self.assertRaises(ValueError, msg=step):
                drive.parse(step)

    def test_the_rotation_is_checked_before_every_touch(self):
        for model in drive.MODELS.values():
            check = "fb0/rotate" if model.framebuffer else "pilot-turned"
            for step in ("tap:100,100", "hold:100,100,900", "swipe:1,1,200,200", "drag:1,1,200,200",
                         "two:1,1,2,2/3,3,4,4", "poly:1,1/50,50"):
                script = drive.Script(model)
                before = len(script.lines)
                script.step(*drive.parse(step))
                self.assertIn(check, script.lines[before], f"{model.name} {step}")


class Screen(unittest.TestCase):
    def test_colours_and_rotation_of_the_framebuffer(self):
        model = drive.MODELS["390"]._replace(width=2, height=3)
        stride = 16  # wider than the screen
        data = bytearray(stride * 3)
        data[:4] = bytes((1, 2, 3, 0))  # blue, green, red
        for rotate, size in ((model.upright, (2, 3)), (0, (3, 2))):
            image = drive.framebuffer_png(model, bytes(data), rotate, stride, 32)
            self.assertEqual(struct.unpack(">II", image[16:24]), size)
            length = struct.unpack(">I", image[33:37])[0]
            self.assertEqual(zlib.decompress(image[41:41 + length])[:4], b"\0\3\2\1")


if __name__ == "__main__":
    unittest.main()
