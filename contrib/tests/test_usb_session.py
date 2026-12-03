"""Run the real usb-session.sh with stub enable/disable scripts, without touching Kobo hardware."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[2] / "scripts" / "usb-session.sh"
STAMP = r"usb-session: \d{4}-\d\d-\d\d \d\d:\d\d:\d\d "


class SessionLogTests(unittest.TestCase):
    def run_session(self, enable_status=0, enable_unmounts=True, event="usb plug remove"):
        with tempfile.TemporaryDirectory(prefix="usb-session-") as directory:
            root = Path(directory)
            mounts = root / "mounts"
            mounts.write_text("/dev/mmcblk0p12 /mnt/onboard vfat rw 0 0\n")
            fifo = root / "status"
            os.mkfifo(fifo)
            unmount = f": > {mounts}\n" if enable_unmounts else ""
            (root / "usb-enable.sh").write_text(f"#!/bin/sh\n{unmount}exit {enable_status}\n")
            (root / "usb-disable.sh").write_text(f"#!/bin/sh\necho \"disable $*\"\n")
            for name in ("usb-enable.sh", "usb-disable.sh"):
                (root / name).chmod(0o755)
            script = (SCRIPT.read_text()
                      .replace("/tmp/nickel-hardware-status", str(fifo))
                      .replace("/proc/mounts", str(mounts)))
            # Opened read-write so that writing never waits for the script to open its end.
            status = os.open(fifo, os.O_RDWR)
            try:
                if enable_status == 0:
                    os.write(status, ("usb plug add\n" + event + "\n").encode())
                session = subprocess.Popen(["sh", "-c", script], cwd=root, stdout=subprocess.PIPE,
                                           stderr=subprocess.STDOUT, text=True)
                output, _ = session.communicate(timeout=10)
            finally:
                os.close(status)
            return session.returncode, output.splitlines()

    def test_clean_session(self):
        status, lines = self.run_session()
        self.assertEqual(status, 0)
        self.assertEqual(len(lines), 4, lines)
        self.assertRegex(lines[0], "^" + STAMP + "enable: status 0$")
        self.assertRegex(lines[1], "^" + STAMP + "event: usb plug remove$")
        self.assertEqual(lines[2], "disable ")
        self.assertRegex(lines[3], "^" + STAMP + "disable: status 0$")

    def test_failed_enable_is_recovered(self):
        status, lines = self.run_session(enable_status=1)
        self.assertEqual(status, 1)
        self.assertEqual(len(lines), 3, lines)
        self.assertRegex(lines[0], "^" + STAMP + "enable: status 1$")
        self.assertEqual(lines[1], "disable --recover")
        self.assertRegex(lines[2], "^" + STAMP + "recover: status 0$")

    def test_enable_refused_before_unmounting(self):
        status, lines = self.run_session(enable_status=2, enable_unmounts=False)
        self.assertEqual(status, 1)
        self.assertEqual(len(lines), 1, lines)
        self.assertRegex(lines[0], "^" + STAMP + "enable: status 2$")


if __name__ == "__main__":
    unittest.main()
