"""Exercise the update's switch and rollback, by the supervisor of plato.sh and by the launcher,
on a fake .adds directory."""
import json
import os
from pathlib import Path
import shlex
import subprocess
import tempfile
import unittest


CONTRIB = Path(__file__).resolve().parents[1]

PROBE = "#!" + os.sys.executable + "\n" + '''
import json, os
from pathlib import Path
root = Path(os.environ["TEST_ROOT"])
count_file = root / "count"
count = int(count_file.read_text()) if count_file.exists() else 0
count_file.write_text(str(count + 1))
line = "plato:" + (Path.cwd() / "name").read_text()
if os.environ.get("PLATO_UPDATE_REFUSED"):
    line += " refused:" + os.environ["PLATO_UPDATE_REFUSED"]
with (root / "trace").open("a") as trace:
    trace.write(line + "\\n")
with open("Settings.toml", "a") as settings:
    settings.write("saved by " + (Path.cwd() / "name").read_text() + "\\n")
status = 0
for part in json.loads(os.environ["TEST_ACTIONS"])[count].split("+"):
    if part == "validate":
        update = Path(".update")
        update.write_text(update.read_text().replace("state=pending", "state=ok"))
    elif part == "install":
        adds = Path.cwd().parent
        (adds / "reader-kobo.staged").rename(adds / "reader-kobo.new")
    elif part == "breakmv":
        (root / "breakmv").touch()
    elif part == "restart":
        (root / "restart").touch()
    elif part == "crash":
        status = 1
    elif part == "killed":
        status = 137
raise SystemExit(status)
'''


def pending(version):
    return f"version={version}\nfrom=2026.12.1\nstate=pending\n"


class Adds:
    """A fake /mnt/onboard/.adds."""

    def __init__(self, root):
        self.root = root
        self.adds = root / ".adds"
        self.adds.mkdir()
        commands = root / "commands"
        commands.mkdir()
        for command in ("reboot", "poweroff", "sync"):
            path = commands / command
            path.write_text("#!/bin/sh\n")
            path.chmod(0o755)
        # Once the probe asks for it, a move to reader-kobo fails.
        mv = commands / "mv"
        mv.write_text('#!/bin/sh\n[ -e "$TEST_ROOT/breakmv" ] && [ "${2##*/}" = reader-kobo ] && exit 1\n'
                      'PATH=${PATH#*:} exec mv "$@"\n')
        mv.chmod(0o755)
        self.env = dict(os.environ, TEST_ROOT=str(root), PATH=str(commands) + os.pathsep + os.environ["PATH"])

    def dir(self, suffix=""):
        return self.adds / ("reader-kobo" + suffix)

    def version(self, suffix, name, update=None, plato_sh="#!/bin/sh\n"):
        app = self.dir(suffix)
        app.mkdir()
        (app / "name").write_text(name)
        (app / "plato").write_text(PROBE)
        (app / "plato").chmod(0o755)
        (app / "nickel.sh").write_text('#!/bin/sh\nprintf "nickel:%s\\n" "$(cat name)" >> "$TEST_ROOT/trace"\n')
        (app / "nickel.sh").chmod(0o755)
        (app / "plato.sh").write_text(plato_sh)
        (app / "Settings.toml").write_text(f"settings of {name}\n")
        if update is not None:
            (app / ".update").write_text(update)
        return app

    def name(self, suffix=""):
        path = self.dir(suffix) / "name"
        return path.read_text() if path.exists() else None

    def trace(self):
        path = self.root / "trace"
        return path.read_text().splitlines() if path.exists() else []

    def supervise(self, actions):
        """Runs the supervisor of plato.sh from reader-kobo, as plato.sh does."""
        supervisor = (CONTRIB / "plato.sh").read_text().split("exec /bin/sh -c ", 1)[1]
        script = shlex.split(supervisor)[0]
        for marker, filename in (("plato_restart", "restart"), ("reboot", "reboot"),
                                 ("power_off", "power_off"), ("plato_usb_share", "share")):
            script = script.replace("/tmp/" + marker, shlex.quote(str(self.root / filename)))
        script += "\nwait\n"
        env = dict(self.env, WORKDIR=str(self.dir()), TEST_ACTIONS=json.dumps(actions))
        launch = 'cd / && exec sh -c ' + shlex.quote(script) + ' plato-supervisor "$WORKDIR" ""'
        subprocess.run(["sh", "-c", launch], env=env, check=True, timeout=10)

    def launch(self):
        """Runs the launcher installed in .adds, as NickelMenu does."""
        launcher = self.adds / "reader-kobo-launch.sh"
        launcher.write_text((CONTRIB / "reader-kobo-launch.sh").read_text())
        subprocess.run(["sh", str(launcher)], env=self.env, check=True, timeout=10)


SHOW_LAUNCH = '#!/bin/sh\nprintf "plato.sh:%s refused:%s\\n" "$(cat "$(dirname "$0")/name")" ' \
              '"$PLATO_UPDATE_REFUSED" >> "$TEST_ROOT/trace"\n'


class SupervisorTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix="plato-update-")
        self.addCleanup(directory.cleanup)
        self.a = Adds(Path(directory.name))
        self.a.version("", "old")

    def test_switches_to_the_prepared_version_on_restart(self):
        self.a.version(".staged", "new", pending("2099.1.1"))
        self.a.supervise(["install+restart", "validate"])
        self.assertEqual(self.a.trace(), ["plato:old", "plato:new", "nickel:new"])
        self.assertEqual((self.a.name(), self.a.name(".prev"), self.a.name(".new")), ("new", "old", None))
        # The settings and the log as the old version left them when it quit.
        settings = (self.a.dir() / "Settings.toml").read_text()
        self.assertEqual(settings, "settings of old\nsaved by old\nsaved by new\n")
        log = (self.a.dir() / "info.log").read_text()
        self.assertIn("starting Plato", log.splitlines()[0])
        self.assertIn("update: switched to 2099.1.1", log)
        self.assertIn("state=ok", (self.a.dir() / ".update").read_text())

    def test_rolls_back_a_version_that_crashes_before_validating(self):
        self.a.version(".staged", "new", pending("2099.1.1"))
        self.a.supervise(["install+restart", "crash", "restart", "quit"])
        self.assertEqual(self.a.trace(), ["plato:old", "plato:new", "plato:old refused:2099.1.1",
                                          "plato:old", "nickel:old"])
        self.assertEqual((self.a.name(), self.a.name(".bad"), self.a.name(".prev")), ("old", "new", None))
        self.assertEqual((self.a.dir() / ".update-refused").read_text(), "2099.1.1\n")
        self.assertIn("2099.1.1 refused", (self.a.dir() / "info.log").read_text())

    def test_rolls_back_whatever_the_exit_status(self):
        for action in ("quit", "killed", "restart"):
            with self.subTest(action):
                directory = tempfile.TemporaryDirectory(prefix="plato-update-")
                self.addCleanup(directory.cleanup)
                a = Adds(Path(directory.name))
                a.version("", "old")
                a.version(".staged", "new", pending("2099.1.1"))
                a.supervise(["install+restart", action, "quit"])
                self.assertEqual(a.trace(), ["plato:old", "plato:new", "plato:old refused:2099.1.1", "nickel:old"])

    def test_a_validated_version_restarts_as_is(self):
        self.a.version(".staged", "new", pending("2099.1.1"))
        self.a.supervise(["install+restart", "validate+restart", "crash"])
        self.assertEqual(self.a.trace(), ["plato:old", "plato:new", "plato:new", "nickel:new"])
        self.assertEqual(self.a.name(".prev"), "old")

    def test_does_not_switch_while_prev_exists(self):
        self.a.version(".staged", "new", pending("2099.1.1"))
        self.a.version(".prev", "older")
        self.a.supervise(["install+restart", "quit"])
        self.assertEqual(self.a.trace(), ["plato:old", "plato:old", "nickel:old"])
        self.assertEqual((self.a.name(".new"), self.a.name(".prev")), ("new", "older"))
        self.assertIn("not switching to 2099.1.1", (self.a.dir() / "info.log").read_text())

    def test_ignores_a_new_version_left_without_update(self):
        self.a.version(".new", "new")
        self.a.supervise(["restart", "quit"])
        self.assertEqual(self.a.trace(), ["plato:old", "plato:old", "nickel:old"])
        self.assertEqual(self.a.name(".new"), "new")

    def test_switches_at_launch_when_the_device_went_off_before_the_restart(self):
        self.a.version(".new", "new", pending("2099.1.1"))
        self.a.supervise(["validate"])
        self.assertEqual(self.a.trace(), ["plato:new", "nickel:new"])
        self.assertEqual(self.a.name(".prev"), "old")

    def test_keeps_a_pending_version_with_nowhere_to_go_back(self):
        (self.a.dir() / ".update").write_text(pending("2099.1.1"))
        self.a.supervise(["crash"])
        self.assertEqual(self.a.trace(), ["plato:old", "nickel:old"])
        self.assertIn("2099.1.1 did not start", (self.a.dir() / "info.log").read_text())

    def test_keeps_a_pending_version_when_bad_exists(self):
        self.a.version(".staged", "new", pending("2099.1.1"))
        self.a.version(".bad", "older")
        self.a.supervise(["install+restart", "crash"])
        self.assertEqual(self.a.trace(), ["plato:old", "plato:new", "nickel:new"])
        self.assertEqual((self.a.name(".prev"), self.a.name(".bad")), ("old", "older"))

    def test_does_not_switch_to_an_update_cut_while_written(self):
        self.a.version(".new", "new", "version=2099.1.1\n")
        self.a.supervise(["quit"])
        self.assertEqual(self.a.trace(), ["plato:old", "nickel:old"])
        self.assertEqual(self.a.name(".new"), "new")

    def test_nickel_starts_even_when_reader_kobo_cannot_be_put_back(self):
        self.a.version(".staged", "new", pending("2099.1.1"))
        # Moving to reader-kobo fails from the rollback on: neither .prev nor .bad comes back.
        self.a.supervise(["install+restart", "crash+breakmv"])
        self.assertEqual(self.a.trace(), ["plato:old", "plato:new", "nickel:old"])
        self.assertEqual((self.a.name(), self.a.name(".prev"), self.a.name(".bad")), (None, "old", "new"))


class LauncherTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix="plato-launch-")
        self.addCleanup(directory.cleanup)
        self.a = Adds(Path(directory.name))

    def test_starts_the_installed_version(self):
        self.a.version("", "current", "version=2099.1.1\nfrom=2026.12.1\nstate=ok\n", plato_sh=SHOW_LAUNCH)
        self.a.version(".prev", "old", plato_sh=SHOW_LAUNCH)
        self.a.launch()
        self.assertEqual(self.a.trace(), ["plato.sh:current refused:"])
        self.assertEqual(self.a.name(".prev"), "old")

    def test_rolls_back_a_version_on_trial_when_the_device_restarted(self):
        self.a.version("", "new", pending("2099.1.1"), plato_sh=SHOW_LAUNCH)
        self.a.version(".prev", "old", plato_sh=SHOW_LAUNCH)
        self.a.launch()
        self.assertEqual(self.a.trace(), ["plato.sh:old refused:2099.1.1"])
        self.assertEqual((self.a.name(), self.a.name(".bad"), self.a.name(".prev")), ("old", "new", None))
        self.assertEqual((self.a.dir() / ".update-refused").read_text(), "2099.1.1\n")
        self.assertIn("still on trial", (self.a.dir() / "info.log").read_text())

    def test_completes_a_rollback_cut_between_its_renames(self):
        self.a.version(".bad", "new", pending("2099.1.1"), plato_sh=SHOW_LAUNCH)
        self.a.version(".prev", "old", plato_sh=SHOW_LAUNCH)
        self.a.launch()
        self.assertEqual(self.a.trace(), ["plato.sh:old refused:2099.1.1"])
        self.assertEqual((self.a.dir() / ".update-refused").read_text(), "2099.1.1\n")

    def test_undoes_a_switch_cut_between_its_renames(self):
        # The supervisor then switches again: the version is not refused.
        self.a.version(".new", "new", pending("2099.1.1"), plato_sh=SHOW_LAUNCH)
        self.a.version(".prev", "old", plato_sh=SHOW_LAUNCH)
        self.a.launch()
        self.assertEqual(self.a.trace(), ["plato.sh:old refused:"])
        self.assertEqual((self.a.name(), self.a.name(".new"), self.a.name(".prev")), ("old", "new", None))
        self.assertFalse((self.a.dir() / ".update-refused").exists())

    def test_rolls_back_a_launcher_that_does_not_parse(self):
        self.a.version("", "new", "version=2099.1.1\nfrom=2026.12.1\nstate=ok\n", plato_sh="if then fi\n")
        self.a.version(".prev", "old", plato_sh=SHOW_LAUNCH)
        self.a.launch()
        self.assertEqual(self.a.trace(), ["plato.sh:old refused:2099.1.1"])
        self.assertIn("does not parse", (self.a.dir() / "info.log").read_text())

    def test_rolls_back_a_nickel_launcher_that_does_not_parse(self):
        # Plato's exit would otherwise leave a frozen screen, without Nickel.
        self.a.version("", "new", "version=2099.1.1\nfrom=2026.12.1\nstate=ok\n", plato_sh=SHOW_LAUNCH)
        (self.a.dir() / "nickel.sh").write_text("if then fi\n")
        self.a.version(".prev", "old", plato_sh=SHOW_LAUNCH)
        self.a.launch()
        self.assertEqual(self.a.trace(), ["plato.sh:old refused:2099.1.1"])

    def test_starts_a_pending_version_when_bad_exists(self):
        self.a.version("", "new", pending("2099.1.1"), plato_sh=SHOW_LAUNCH)
        self.a.version(".prev", "old", plato_sh=SHOW_LAUNCH)
        self.a.version(".bad", "older", plato_sh=SHOW_LAUNCH)
        self.a.launch()
        self.assertEqual(self.a.trace(), ["plato.sh:new refused:"])
        self.assertEqual((self.a.name(".prev"), self.a.name(".bad")), ("old", "older"))
        self.assertIn("starting it anyway", (self.a.dir() / "info.log").read_text())

    def test_starts_a_pending_version_with_nowhere_to_go_back(self):
        self.a.version("", "new", pending("2099.1.1"), plato_sh=SHOW_LAUNCH)
        self.a.launch()
        self.assertEqual(self.a.trace(), ["plato.sh:new refused:"])
        self.assertIn("starting it anyway", (self.a.dir() / "info.log").read_text())

    def test_then_the_supervisor_switches_again(self):
        """A switch cut between its renames, then the launcher and the real plato.sh supervisor."""
        self.a.version(".new", "new", pending("2099.1.1"))
        self.a.version(".prev", "old")
        self.a.launch()
        # The fake plato.sh did nothing: run the supervisor it would have started.
        self.a.supervise(["validate"])
        self.assertEqual(self.a.trace(), ["plato:new", "nickel:new"])
        self.assertEqual((self.a.name(), self.a.name(".prev")), ("new", "old"))


if __name__ == "__main__":
    unittest.main()
