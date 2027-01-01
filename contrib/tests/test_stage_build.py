"""Exercise contrib/ssh: a build staged over ssh beside a fake installation, then switched to by
the supervisor of plato.sh."""
import hashlib
import io
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import unittest

from test_update import CONTRIB, PROBE, Adds, pending


READY = 'ready: tap "Quitter" > "Relancer" in the main menu'

NEW_BUILD = {
    "plato": PROBE,
    "name": "new",
    "nickel.sh": '#!/bin/sh\nprintf "nickel:%s\\n" "$(cat name)" >> "$TEST_ROOT/trace"\n',
    "plato.sh": "#!/bin/sh\n",
    "css/epub.css": "new css",
}


def manifest(files):
    return "".join(f"{hashlib.sha256(text.encode()).hexdigest()}  {path}\n" for path, text in files.items())


def archive(files):
    out = io.BytesIO()
    with tarfile.open(fileobj=out, mode="w:gz", format=tarfile.GNU_FORMAT) as tar:
        for path, text in files.items():
            data = text.encode()
            info = tarfile.TarInfo("./" + path)
            info.size = len(data)
            info.mode = 0o755
            tar.addfile(info, io.BytesIO(data))
    return out.getvalue()


def build(files=NEW_BUILD):
    return archive({**files, "MANIFEST": manifest(files)})


def write(directory, files):
    for path, text in files.items():
        (directory / path).parent.mkdir(parents=True, exist_ok=True)
        (directory / path).write_text(text)


def contents(directory):
    return {str(p.relative_to(directory)): p.read_bytes() for p in directory.rglob("*") if p.is_file()}


class StageTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix="plato-stage-")
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.a = Adds(self.root)
        app = self.a.version("", "old")
        shipped = {"css/epub.css": "old css", "dropped.sh": "dropped"}
        self.user = {
            "css/reader-user.css": "mine",
            "dictionaries/Le Littré (abrégé)/été 2.dict": "dict",
            "-notes [1].*": "odd name",
            ".update-refused": "2099.1.1\n",
        }
        write(app, {**shipped, **self.user, "info.log": "log", "archive.log": "older log",
                    "MANIFEST": manifest(shipped), ".update": "version=1\nfrom=0\nstate=ok\n"})
        self.a.version(".prev", "older")
        self.a.version(".bad", "bad")

    def stage(self, data):
        return subprocess.run(["sh", str(CONTRIB / "ssh" / "stage-build.sh")], input=data, capture_output=True,
                              env=dict(self.a.env, ADDS=str(self.a.adds)), timeout=30)

    def assert_staged(self):
        new = self.a.dir(".new")
        expected = {**NEW_BUILD, **self.user, "MANIFEST": manifest(NEW_BUILD),
                    ".update": "version=dev\nfrom=dev\nstate=pending\n"}
        self.assertEqual(contents(new), {path: text.encode() for path, text in expected.items()})
        self.assertFalse(self.a.dir(".prev").exists() or self.a.dir(".bad").exists())

    def assert_refused(self, data, message):
        before = contents(self.a.dir())
        result = self.stage(data)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(message, result.stderr.decode())
        self.assertNotIn("ready", result.stdout.decode())
        self.assertEqual(contents(self.a.dir()), before)
        self.assertEqual((self.a.name(".prev"), self.a.name(".bad")), ("older", "bad"))
        self.assertFalse((self.a.dir(".new") / ".update").exists())

    def test_stages_the_build_with_the_users_files(self):
        before = contents(self.a.dir())
        # A version that an earlier update left ready.
        self.a.version(".new", "stale", pending("2099.1.1"))
        result = self.stage(build())
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.decode().splitlines()[-1], READY)
        self.assert_staged()
        self.assertEqual(contents(self.a.dir()), before)

    def test_without_an_installed_manifest_keeps_what_the_build_does_not_ship(self):
        (self.a.dir() / "MANIFEST").unlink()
        self.user["dropped.sh"] = "dropped"
        self.user["name"] = "old"
        result = self.stage(build({p: t for p, t in NEW_BUILD.items() if p != "name"}))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.a.dir(".new") / "dropped.sh").read_text(), "dropped")
        self.assertEqual((self.a.dir(".new") / "css/epub.css").read_text(), "new css")

    def test_refuses_a_corrupt_file(self):
        data = archive({**NEW_BUILD, "css/epub.css": "cut", "MANIFEST": manifest(NEW_BUILD)})
        self.assert_refused(data, "css/epub.css: FAILED")

    def test_refuses_a_missing_manifest(self):
        self.assert_refused(archive(NEW_BUILD), "no MANIFEST")

    def test_refuses_a_truncated_archive(self):
        data = build()
        self.assert_refused(data[:len(data) // 2], "FAILED")

    def test_refuses_while_the_installed_version_is_on_trial(self):
        (self.a.dir() / ".update").write_text(pending("2099.1.1"))
        self.assert_refused(build(), "still on trial")
        self.assertFalse(self.a.dir(".new").exists())

    def test_refuses_when_a_file_of_the_user_cannot_be_copied(self):
        cp = self.root / "commands" / "cp"
        cp.write_text("#!/bin/sh\nexit 1\n")
        cp.chmod(0o755)
        self.assert_refused(build(), "cannot copy")

    def test_the_supervisor_switches_to_the_staged_build(self):
        self.assertEqual(self.stage(build()).returncode, 0)
        # Staged while Plato runs: it appears before the restart, not before the start.
        self.a.dir(".new").rename(self.a.dir(".staged"))
        self.a.supervise(["install+restart", "validate"])
        self.assertEqual(self.a.trace(), ["plato:old", "plato:new", "nickel:new"])
        self.assertEqual((self.a.name(), self.a.name(".prev")), ("new", "old"))
        self.assertEqual((self.a.dir() / "css/reader-user.css").read_text(), "mine")
        self.assertIn("update: switched to dev", (self.a.dir() / "info.log").read_text())

    def test_the_supervisor_rolls_back_a_staged_build_that_crashes(self):
        self.assertEqual(self.stage(build()).returncode, 0)
        self.a.dir(".new").rename(self.a.dir(".staged"))
        self.a.supervise(["install+restart", "crash", "quit"])
        self.assertEqual(self.a.trace(), ["plato:old", "plato:new", "plato:old refused:dev", "nickel:old"])

    def test_install_build_sends_dist_from_any_directory(self):
        repo = self.root / "repo"
        shutil.copytree(CONTRIB / "ssh", repo / "contrib" / "ssh")
        write(repo / "dist", {**NEW_BUILD, "MANIFEST": manifest(NEW_BUILD)})
        computer = self.root / "computer"
        computer.mkdir()
        ssh = computer / "ssh"
        ssh.write_text('#!/bin/sh\nprintf %s "$1" > "$TEST_ROOT/host"\nprintf %s "$2" > "$TEST_ROOT/remote"\n'
                       'cat > "$TEST_ROOT/sent"\nexit 7\n')
        ssh.chmod(0o755)
        # The computer's own tar, not the BusyBox one that CI puts first in PATH.
        path = os.pathsep.join([str(computer), "/usr/bin", "/bin"])
        result = subprocess.run([str(repo / "contrib" / "ssh" / "install-build.sh"), "e-reader"], cwd="/",
                                env=dict(self.a.env, PATH=path), capture_output=True, timeout=30)
        self.assertEqual(result.returncode, 7, result.stderr)
        self.assertEqual((self.root / "host").read_text(), "root@e-reader")
        remote = subprocess.run(["sh", "-c", (self.root / "remote").read_text()],
                                input=(self.root / "sent").read_bytes(), capture_output=True,
                                env=dict(self.a.env, ADDS=str(self.a.adds)), timeout=30)
        self.assertEqual(remote.returncode, 0, remote.stderr)
        self.assert_staged()


if __name__ == "__main__":
    unittest.main()
