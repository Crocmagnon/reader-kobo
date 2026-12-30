"""tools/kobo/drive.py without an e-reader: what would break without an error.

The values of the three models are read from the table that cargo test checks in device.rs.
"""
import re
import struct
import subprocess
import sys
import tempfile
import unittest
import zlib
from pathlib import Path
from unittest import mock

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


SETTINGS = """selected-library = 1
wifi = "on-demand"
auto-suspend = 5.0

[last-book]
library = "/mnt/onboard/.reader-hub"
path = "mine.epub"

[frontlight-levels]
intensity = 3.0
"""
# The test book, already in the library.
METADATA = """{
  "0123456789ABCDEF": {
    "file": {
      "path": "pilot-test-book.epub"
    }
  }
}
"""
# reader-kobo is process 11, its supervisor 10: they stay, and nothing is signalled.
FAKES = """pidof() { echo 11; }
kill() { echo "kill $*"; }
sleep() { :; }
sync() { :; }
"""


class DeviceScript(unittest.TestCase):
    """device.sh on fake files, with the computer's shell: every path moves into a directory."""

    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix="kobo-")
        self.addCleanup(directory.cleanup)
        self.root = root = Path(directory.name)
        self.app = root / "mnt/onboard/.adds/reader-kobo"
        self.saved = root / "mnt/onboard/.adds/pilot-Settings.toml"
        library = root / "mnt/onboard/.reader-hub"
        for folder in (self.app, library, root / "proc/10", root / "proc/11", root / "tmp"):
            folder.mkdir(parents=True)
        (root / "proc/11/status").write_text(
            "PPid:\t10\nSigCgt:\t0000000000000200\nState:\tZ\n")
        (root / "proc/10/cmdline").write_text("sh plato-supervisor")
        (self.app / "Settings.toml").write_text(SETTINGS)
        (library / ".metadata.json").write_text(METADATA)
        (root / "tmp/pilot-test-book.epub").write_text("book")

    def run_script(self, command, fakes=""):
        # In one pass: the directory is itself under /tmp.
        script = re.sub("/(mnt|proc|tmp)/", lambda m: f"{self.root}{m[0]}",
                        drive.DEVICE_SH.read_text())
        return subprocess.run(["sh", "-s", command], input=FAKES + fakes + script, text=True,
                              capture_output=True, timeout=30)

    def settings(self):
        return (self.app / "Settings.toml").read_text()

    def test_clean_puts_the_settings_back(self):
        done = self.run_script("open")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertIn("auto-suspend = 0.0", self.settings())
        self.assertIn('wifi = "always"', self.settings())
        self.assertNotIn("on-demand", self.settings())
        self.assertIn('path = "pilot-test-book.epub"', self.settings())
        done = self.run_script("clean")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(self.settings(), SETTINGS)
        self.assertFalse(self.saved.exists())

    def test_no_partial_copy_of_the_settings_is_left(self):
        full = 'cp() { echo part > "$2"; return 1; }\n'
        done = self.run_script("open", full)
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("kill -CONT 10", done.stdout)
        self.assertEqual(list(self.saved.parent.glob("pilot-*")), [])
        self.assertEqual(self.settings(), SETTINGS)

    def test_one_at_a_time(self):
        lock = self.root / "tmp/pilot.lock"
        lock.symlink_to("11")  # alive
        for command in ("open", "clean", "nickel"):
            done = self.run_script(command)
            self.assertIn("still running", done.stderr, command)
        self.assertEqual(self.settings(), SETTINGS)
        self.assertTrue(lock.is_symlink())

    def test_the_lock_of_a_dead_process_is_taken_over(self):
        lock = self.root / "tmp/pilot.lock"
        lock.symlink_to("999")
        done = self.run_script("open")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertFalse(lock.is_symlink())

    def test_open_refuses_a_build_waiting_for_its_restart(self):
        new = self.app.with_name("reader-kobo.new")
        new.mkdir()
        (new / ".update").write_text("state=pending\n")
        done = self.run_script("open")
        self.assertIn("a new build is waiting", done.stderr)
        self.assertEqual(self.settings(), SETTINGS)
        self.assertFalse(self.saved.exists())

    def test_a_signal_stops_the_script(self):
        # The signal comes while the supervisor is held, as the copy is made.
        done = self.run_script("open", 'cp() { command kill -TERM $$; command cp "$@"; }\n')
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("kill -CONT 10", done.stdout)
        self.assertEqual(self.settings(), SETTINGS)


class Nickel(unittest.TestCase):
    def test_refused_steps_stop_the_watcher(self):
        with mock.patch.object(drive, "ssh") as ssh, mock.patch.object(drive, "play", return_value=3):
            with self.assertRaises(SystemExit) as exit:
                drive.nickel_round_trip("ip", drive.MODELS["384"], Path("unused"), None)
        self.assertEqual(exit.exception.code, 3)
        self.assertEqual([c.args[1] for c in ssh.call_args_list], ["sh -s nickel", "sh -s unwatch"])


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
