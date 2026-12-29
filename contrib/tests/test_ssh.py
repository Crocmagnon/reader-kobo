"""Run scripts/ssh.sh and contrib/ssh/setup-ssh.sh against fake files and processes.

Nothing of this computer is touched: every path is moved into a temporary directory, and the
commands that would act on it (passwd, pidof, killall, kill, sync, sleep) are shell functions.
"""
import os
from pathlib import Path
import re
import shlex
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[2]
SSH = ROOT / "scripts" / "ssh.sh"
SETUP = ROOT / "contrib" / "ssh" / "setup-ssh.sh"

STOCK = """PermitRootLogin yes
PermitEmptyPasswords yes
Match User root
    ForceCommand /etc/ssh/first_login.sh
"""

# A process is a directory of $PROC: its comm and its cmdline.
FAKES = r"""
note() { echo "$*" >> "$LOG"; }
pidof() {
	found=
	for p in "$PROC"/*; do
		for name in "$@"; do
			[ "$(cat "$p/comm" 2>/dev/null)" != "$name" ] || { echo "${p##*/}"; found=1; }
		done
	done
	[ -n "$found" ]
}
state() { [ -e "$KOBO_FAKE/ssh-enabled" ] && printf enabled; [ -e "$KOBO_FAKE/ssh-disabled" ] && printf disabled; }
killall() {
	note "killall $* (boot: $(state))"
	sig=TERM
	[ "$1" != -KILL ] || { sig=KILL; shift; }
	for pid in $(pidof "$@"); do
		[ -e "$PROC/$pid/deaf-$sig" ] || rm -r "${PROC:?}/$pid"
	done
}
kill() { note "kill $*"; }
passwd() { note passwd; cat > /dev/null; }
sync() { note "sync (boot: $(state))"; }
sleep() { :; }
"""

INIT = """#! /bin/sh
echo "init $1 secured=$(grep -c '^PasswordAuthentication no$' "$CONF_FAKE") cwd=$(pwd)\\
 libs=${LD_LIBRARY_PATH-unset}" >> "$LOG"
[ -e "$FAKE_ROOT/init-fails" ] && { echo "could not load host key"; exit 1; }
mkdir "$PROC/100"
echo sshd > "$PROC/100/comm"
echo "sshd: /usr/sbin/sshd [listener] 0 of 10-100 startups" > "$PROC/100/cmdline"
"""


class SshScriptTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix="ssh-")
        self.addCleanup(directory.cleanup)
        self.root = root = Path(directory.name)
        for folder in ("proc", "kobo", "adds", "home", "scripts", "tmp"):
            (root / folder).mkdir()
        self.conf = root / "sshd_config"
        self.conf.write_text(STOCK)
        self.keys = root / "adds" / "id.pub"
        self.keys.write_text("ssh-ed25519 AAAA fixe\nssh-ed25519 BBBB portable\n")
        self.boot("disabled")
        (root / "passwd").write_text(f"root:x:0:0:root:{root}/home:/bin/sh\n")
        (root / "init-ssh").write_text(INIT)
        (root / "init-ssh").chmod(0o755)
        (root / "sshd").write_text("")
        (root / "sshd").chmod(0o755)

        paths = {
            "/etc/init.d/ssh": root / "init-ssh",
            "/etc/ssh/sshd_config": self.conf,
            "/etc/passwd": root / "passwd",
            "/usr/sbin/sshd": root / "sshd",
            "/mnt/onboard/.adds/ssh/id.pub": self.keys,
            "/mnt/onboard/.kobo": root / "kobo",
            "/.login_pass_set": root / "login_pass_set",
            "/proc/": root / "proc",
            "/tmp/": root / "tmp",
        }
        exports = {"PROC": root / "proc", "LOG": root / "log", "KOBO_FAKE": root / "kobo",
                   "CONF_FAKE": self.conf, "FAKE_ROOT": root}
        preamble = "".join(f"export {k}={shlex.quote(str(v))}\n" for k, v in exports.items()) + FAKES
        pattern = re.compile("|".join(map(re.escape, paths)))
        for source in (SSH, SETUP):
            script = pattern.sub(lambda m: str(paths[m[0]]) + ("/" if m[0].endswith("/") else ""),
                                 source.read_text())
            (root / "scripts" / source.name).write_text(preamble + script)

    def boot(self, state):
        for name in ("ssh-enabled", "ssh-disabled"):
            (self.root / "kobo" / name).unlink(missing_ok=True)
        (self.root / "kobo" / f"ssh-{state}").write_text("")

    def process(self, pid, cmdline, comm="sshd", deaf=()):
        folder = self.root / "proc" / str(pid)
        folder.mkdir()
        (folder / "comm").write_text(comm + "\n")
        (folder / "cmdline").write_text(cmdline)
        for signal in deaf:
            (folder / f"deaf-{signal}").write_text("")

    def run_ssh(self, action):
        env = {"PATH": os.environ["PATH"], "LD_LIBRARY_PATH": "libs:"}
        result = subprocess.run(["sh", str(self.root / "scripts" / "ssh.sh"), action], env=env,
                                capture_output=True, text=True, timeout=20)
        lines = result.stdout.strip().splitlines()
        return result.returncode, lines[-1] if lines else result.stderr

    def log(self):
        log = self.root / "log"
        return log.read_text().splitlines() if log.exists() else []

    def running(self):
        return sorted(int(p.name) for p in (self.root / "proc").iterdir())

    def assert_boot(self, state):
        self.assertEqual([p.name for p in (self.root / "kobo").iterdir()], [f"ssh-{state}"])

    def test_on_sets_up_then_starts(self):
        self.assertEqual(self.run_ssh("on"), (0, "SSH activé, par clé seulement."))
        inits = [line for line in self.log() if line.startswith("init")]
        self.assertEqual(inits, ["init start secured=1 cwd=/ libs=unset"])
        log = self.log()
        self.assertLess(log.index("passwd"), log.index(inits[0]))
        self.assert_boot("enabled")
        self.assertEqual((self.root / "home" / ".ssh" / "authorized_keys").read_text(), self.keys.read_text())

    def test_on_reloads_a_running_server_and_spares_its_sessions(self):
        self.process(100, "sshd: /usr/sbin/sshd [listener] 0 of 10-100 startups")
        self.process(101, "sshd: root@notty")
        self.assertEqual(self.run_ssh("on")[0], 0)
        self.assertIn("kill -HUP 100", self.log())
        self.assertFalse([line for line in self.log() if line.startswith(("init", "killall"))])
        self.assertEqual(self.running(), [100, 101])

    def test_on_starts_a_server_beside_a_session_left_open(self):
        self.process(101, "sshd: root@notty")
        self.assertEqual(self.run_ssh("on")[0], 0)
        self.assertEqual(self.running(), [100, 101])

    def test_without_keys_nothing_starts(self):
        self.keys.unlink()
        code, message = self.run_ssh("on")
        self.assertEqual((code, message), (1, "ÉCHEC : clé absente. SSH est désactivé."))
        self.assertFalse([line for line in self.log() if line.startswith("init")])
        self.assert_boot("disabled")
        self.assertEqual(self.conf.read_text(), STOCK)

    def test_a_failed_setup_stops_a_server_on_the_stock_configuration(self):
        self.boot("enabled")
        self.process(100, "sshd: /usr/sbin/sshd [listener]")
        self.process(101, "sshd: root@notty")
        self.conf.write_text("PermitRootLogin yes\n")  # no Match block: the script refuses it
        code, message = self.run_ssh("on")
        self.assertEqual((code, message), (1, "ÉCHEC : configuration inattendue. SSH est désactivé."))
        self.assertEqual(self.running(), [])
        self.assert_boot("disabled")

    def test_a_failed_setup_stops_the_server_even_if_reader_kobo_is_gone(self):
        self.boot("enabled")
        self.process(100, "sshd: /usr/sbin/sshd [listener]")
        self.keys.unlink()
        reader, writer = os.pipe()
        os.close(reader)
        self.addCleanup(os.close, writer)
        subprocess.run(["sh", str(self.root / "scripts" / "ssh.sh"), "on"], stdout=writer, stderr=writer, timeout=20)
        self.assertEqual(self.running(), [])
        self.assert_boot("disabled")

    def test_a_server_that_does_not_start_is_not_left_for_the_next_boot(self):
        (self.root / "init-fails").write_text("")
        self.assertEqual(self.run_ssh("on"), (1, "ÉCHEC : sshd ne démarre pas. SSH est désactivé."))
        self.assert_boot("disabled")

    def test_off_renames_and_syncs_before_stopping_server_and_sessions(self):
        self.boot("enabled")
        self.process(100, "sshd: /usr/sbin/sshd [listener]")
        self.process(101, "sshd: root@notty")
        self.process(102, "sshd-session: root@pts/0", comm="sshd-session")
        self.process(200, "-ash", comm="ash")
        self.assertEqual(self.run_ssh("off"), (0, "SSH désactivé."))
        self.assertEqual(self.log(), ["sync (boot: disabled)", "killall sshd sshd-session (boot: disabled)"])
        self.assertEqual(self.running(), [200])
        self.assert_boot("disabled")

    def test_off_kills_a_server_that_ignores_the_first_signal(self):
        self.process(100, "sshd: /usr/sbin/sshd [listener]", deaf=["TERM"])
        self.assertEqual(self.run_ssh("off"), (0, "SSH désactivé."))
        self.assertEqual(self.running(), [])

    def test_off_says_so_when_the_server_survives(self):
        self.boot("enabled")
        self.process(100, "sshd: /usr/sbin/sshd [listener]", deaf=["TERM", "KILL"])
        self.assertEqual(self.run_ssh("off"), (1, "ÉCHEC : sshd tourne encore. Redémarre la liseuse."))
        self.assert_boot("disabled")

    def test_repair_throws_out_whoever_came_in_on_the_stock_configuration(self):
        self.boot("enabled")
        self.process(100, "sshd: /usr/sbin/sshd [listener]")
        self.process(101, "sshd: root@pts/0")
        self.assertEqual(self.run_ssh("repair"), (0, "SSH réparé : de nouveau par clé seulement."))
        inits = [line for line in self.log() if line.startswith("init")]
        self.assertEqual(inits, ["init start secured=1 cwd=/ libs=unset"])
        self.assertEqual(self.running(), [100])
        self.assert_boot("enabled")

    def test_repair_leaves_a_repaired_server_alone(self):
        self.boot("enabled")
        self.process(100, "sshd: /usr/sbin/sshd [listener]")
        self.assertEqual(self.run_ssh("repair")[0], 0)
        (self.root / "log").unlink()
        self.process(101, "sshd: root@notty")
        self.assertEqual(self.run_ssh("repair"), (0, ""))
        self.assertEqual(self.log(), [])
        self.assertEqual(self.running(), [100, 101])

    def test_repair_does_not_turn_on_a_server_that_is_off(self):
        self.assertEqual(self.run_ssh("repair"), (0, ""))
        self.assertEqual(self.log(), [])
        self.assertEqual(self.conf.read_text(), STOCK)
        self.assert_boot("disabled")

    def test_a_failed_repair_turns_the_server_off(self):
        self.boot("enabled")
        self.process(100, "sshd: /usr/sbin/sshd [listener]")
        self.keys.unlink()
        self.assertEqual(self.run_ssh("repair"), (1, "ÉCHEC : clé absente. SSH est désactivé."))
        self.assertEqual(self.running(), [])
        self.assert_boot("disabled")

    def test_setup_alone_takes_the_keys_next_to_it(self):
        (self.root / "scripts" / "id.pub").write_text("ssh-ed25519 CCCC nickel\n")
        result = subprocess.run(["sh", str(self.root / "scripts" / "setup-ssh.sh")], capture_output=True,
                                text=True, timeout=20)
        self.assertEqual(result.returncode, 0, result.stdout)
        self.assertEqual((self.root / "home" / ".ssh" / "authorized_keys").read_text(), "ssh-ed25519 CCCC nickel\n")


if __name__ == "__main__":
    unittest.main()
