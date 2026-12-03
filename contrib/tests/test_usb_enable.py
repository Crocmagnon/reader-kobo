"""Run the real usb-enable.sh against a fake configfs, without touching Kobo hardware."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[2] / "scripts" / "usb-enable.sh"
GADGET = "/sys/kernel/config/usb_gadget/g1"


class MtkEnableTests(unittest.TestCase):
    def run_enable(self, leftover=False):
        with tempfile.TemporaryDirectory(prefix="usb-enable-") as directory:
            root = Path(directory)
            gadget = root / "g1"
            mounts = root / "mounts"
            mounts.write_text("/dev/mmcblk0p12 /mnt/onboard vfat rw 0 0\n")
            commands = root / "commands"
            commands.mkdir()
            for command in ("sync", "umount"):
                (commands / command).write_text("#!/bin/sh\n")
                (commands / command).chmod(0o755)
            if leftover:
                # Rebuilt from the Libra Colour's info.log (2026-12-03 22:37:47) after a share under
                # Nickel: the c.1 → mass_storage.0 link exists, the gadget is unbound.
                (gadget / "functions" / "mass_storage.0" / "lun.0").mkdir(parents=True)
                (gadget / "configs" / "c.1" / "strings" / "0x409").mkdir(parents=True)
                (gadget / "configs" / "c.1" / "mass_storage.0").symlink_to(gadget / "functions" / "mass_storage.0")
                # Not from the log: an attribute to check that its value is printed.
                (gadget / "functions" / "mass_storage.0" / "lun.0" / "ro").write_text("1\n")
                (gadget / "UDC").write_text("")
            script = (SCRIPT.read_text()
                      .replace(GADGET, str(gadget))
                      .replace("/proc/mounts", str(mounts))
                      .replace("/proc/modules", "/dev/null")
                      .replace("DISK=/dev/mmcblk", "DISK=" + str(root / "mmcblk")))
            env = dict(os.environ, PLATFORM="mt8113t-ntx",
                       PATH=str(commands) + os.pathsep + os.environ["PATH"])
            result = subprocess.run(["sh", "-c", script], env=env, capture_output=True, text=True, timeout=10)
            self.assertEqual(result.returncode, 0, result.stderr)
            link = gadget / "configs" / "c.1" / "mass_storage.0"
            self.assertEqual(Path(os.readlink(link)), gadget / "functions" / "mass_storage.0")
            self.assertEqual((gadget / "functions" / "mass_storage.0" / "lun.0" / "file").read_text(),
                             str(root / "mmcblk") + "0p12\n")
            self.assertEqual((gadget / "UDC").read_text(), "11211000.usb\n")
            return result.stdout.replace(str(gadget), "G1").splitlines()

    def test_fresh_gadget(self):
        self.assertEqual(self.run_enable(), [])

    def test_unbound_gadget_left_by_nickel(self):
        lines = self.run_enable(leftover=True)
        self.assertEqual(lines[0], "Existing USB gadget:")
        self.assertIn("  UDC = ", lines)
        self.assertIn("  configs/c.1/mass_storage.0 -> G1/functions/mass_storage.0", lines)
        self.assertIn("  configs/c.1/strings/", lines)
        self.assertIn("  functions/mass_storage.0/", lines)
        self.assertIn("  functions/mass_storage.0/lun.0/ro = 1", lines)


if __name__ == "__main__":
    unittest.main()
