"""Run the remote part of contrib/ssh/restart.sh against real processes, found by a fake pidof."""
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import threading
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / "ssh" / "restart.sh"

# A Plato that says once it is ready, then waits; `catches`: it quits cleanly on SIGUSR1.
PLATO = """
import signal, sys
if sys.argv[1] == "catches":
    signal.signal(signal.SIGUSR1, lambda *_: sys.exit(0))
if sys.argv[1] == "ignores":
    signal.signal(signal.SIGUSR1, lambda *_: None)
print(flush=True)
while True:
    signal.pause()
"""


class RestartTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix="plato-restart-")
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.pid_file = self.root / "pid"
        commands = self.root / "commands"
        commands.mkdir()
        # ssh keeps the remote command to run it here; SSH_STATUS is its own exit status.
        for name, script in (("pidof", '[ -s "$TEST_ROOT/pid" ] && cat "$TEST_ROOT/pid"'),
                             ("ssh", 'for a; do :; done\nprintf %s "$a" > "$TEST_ROOT/remote"\n'
                                     'exit ${SSH_STATUS:-0}')):
            (commands / name).write_text(f"#!/bin/sh\n{script}\n")
            (commands / name).chmod(0o755)
        self.env = dict(os.environ, TEST_ROOT=str(self.root), WAIT="3",
                        PATH=str(commands) + os.pathsep + os.environ["PATH"])

    def plato(self, mode):
        process = subprocess.Popen([sys.executable, "-c", PLATO, mode], stdout=subprocess.PIPE)
        self.addCleanup(process.stdout.close)
        self.addCleanup(process.wait)
        self.addCleanup(process.kill)
        process.stdout.readline()
        self.pid_file.write_text(f"{process.pid}\n")
        return process

    def local(self, **env):
        return subprocess.run([str(SCRIPT), "e-reader"], env=dict(self.env, **env),
                              capture_output=True, text=True, timeout=30)

    def restart(self, **env):
        self.assertEqual(self.local().returncode, 0)
        return subprocess.run(["sh", "-c", (self.root / "remote").read_text()], env=dict(self.env, **env),
                              capture_output=True, text=True, timeout=30)

    def supervise(self, old):
        """Once `old` quits, starts the next Plato, as plato.sh does."""
        def run():
            old.wait()
            self.pid_file.write_text("")
            self.plato("catches")
        thread = threading.Thread(target=run)
        thread.start()
        self.addCleanup(thread.join)

    def test_restarts(self):
        old = self.plato("catches")
        self.supervise(old)
        result = self.restart()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("running again", result.stdout)
        self.assertEqual(old.returncode, 0)

    def test_refuses_a_process_that_does_not_catch_the_signal(self):
        old = self.plato("older")
        result = self.restart()
        self.assertEqual(result.returncode, 1)
        self.assertIn("would be killed without saving", result.stderr)
        self.assertIsNone(old.poll())

    def test_refuses_when_not_running(self):
        result = self.restart()
        self.assertEqual(result.returncode, 1)
        self.assertIn("is not running", result.stderr)

    def test_fails_when_plato_does_not_quit(self):
        self.plato("ignores")
        result = self.restart(WAIT="1")
        self.assertEqual(result.returncode, 1)
        self.assertIn("has not quit", result.stderr)

    def test_fails_when_nothing_starts_again(self):
        old = self.plato("catches")
        thread = threading.Thread(target=lambda: (old.wait(), self.pid_file.write_text("")))
        thread.start()
        self.addCleanup(thread.join)
        result = self.restart(WAIT="1")
        self.assertEqual(result.returncode, 1)
        self.assertIn("has not started again", result.stderr)

    def test_says_when_the_connection_is_lost(self):
        result = self.local(SSH_STATUS="255")
        self.assertEqual(result.returncode, 255)
        self.assertIn("check the Wi-Fi", result.stderr)


if __name__ == "__main__":
    unittest.main()
