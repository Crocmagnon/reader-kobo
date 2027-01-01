import shutil
import struct
import sys
import tempfile
import tomllib
import unittest
import zipfile
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import install_dictionaries as d  # noqa: E402

SETTINGS = """selected-library = 0

[dictionary]
margin-width = 4
font-size = 11.0

[sketch]
save-path = "Sketches"
"""


class SetLanguagesTest(unittest.TestCase):
    def test_adds_the_table(self):
        out = d.set_languages(SETTINGS, {"Wiktionnaire (fr)": ["fr", "fr-FR"], "WikDict en-fr": ["en"]})
        parsed = tomllib.loads(out)
        self.assertEqual(parsed["dictionary"]["languages"],
                         {"Wiktionnaire (fr)": ["fr", "fr-FR"], "WikDict en-fr": ["en"]})
        self.assertEqual(parsed["dictionary"]["font-size"], 11.0)
        self.assertEqual(parsed["sketch"]["save-path"], "Sketches")

    def test_keeps_the_languages_already_set(self):
        settings = SETTINGS + '\n[dictionary.languages]\n"Wiktionnaire (fr)" = ["fr-BE"]\n'
        out = d.set_languages(settings, {"Wiktionnaire (fr)": ["fr"], "Wiktionary (en)": ["en"]})
        self.assertEqual(tomllib.loads(out)["dictionary"]["languages"],
                         {"Wiktionnaire (fr)": ["fr-BE"], "Wiktionary (en)": ["en"]})

    def test_unchanged_when_all_set(self):
        settings = SETTINGS + '\n[dictionary.languages]\n"Wiktionary (en)" = ["en"]\n'
        self.assertEqual(d.set_languages(settings, {"Wiktionary (en)": ["fr"]}), settings)


def stardict_archive(path):
    defs = [("chat", b"<i>cat</i>"), ("chien", b"<i>dog</i>")]
    data, idx, offset = b"", b"", 0
    for word, definition in defs:
        idx += word.encode() + b"\0" + struct.pack(">II", offset, len(definition))
        data += definition
        offset += len(definition)
    syn = "chienne".encode() + b"\0" + struct.pack(">I", 1)
    with zipfile.ZipFile(path, "w") as z:
        z.writestr("w/stardict.ifo", "StarDict's dict ifo file\nversion=3.0.0\nbookname=Long\n")
        z.writestr("w/stardict.idx", idx)
        z.writestr("w/stardict.syn", syn)
        z.writestr("w/stardict.dict", data)
    return data


def copy(index, output):
    shutil.copyfile(index, output)


class StardictTest(unittest.TestCase):
    def test_encodes_numbers_as_dictd_does(self):
        self.assertEqual([d.dictd_number(n) for n in (0, 1, 63, 64, 4096 + 2)],
                         ["A", "B", "/", "BA", "BAC"])

    def test_index_points_into_the_stardict_data(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            data = stardict_archive(tmp / "a.zip")
            source = d.Source("WikDict fr-en", "https://example.invalid/a.zip", "w/stardict", ["fr"],
                              stardict=True)
            d.check_archive(source, tmp / "a.zip")
            dictionaries = tmp / "dictionaries"
            (dictionaries / "WikDict fr-en").mkdir(parents=True)
            (dictionaries / "WikDict fr-en" / "old.ifo").write_text("old")

            d.install(source, tmp / "a.zip", dictionaries, sort=copy)

            target = dictionaries / "WikDict fr-en"
            self.assertEqual(sorted(p.name for p in target.iterdir()),
                             ["WikDict fr-en.dict", "WikDict fr-en.index"])
            self.assertEqual((target / "WikDict fr-en.dict").read_bytes(), data)
            found = {}
            for line in (target / "WikDict fr-en.index").read_text().splitlines():
                word, offset, size = line.split("\t")
                found[word] = data[decode(offset):decode(offset) + decode(size)]
            self.assertEqual(found, {"chat": b"<i>cat</i>", "chien": b"<i>dog</i>",
                                     "chienne": b"<i>dog</i>"})
            self.assertEqual(sorted(p.name for p in dictionaries.iterdir()), ["WikDict fr-en"])


def decode(number):
    n = 0
    for c in number:
        n = n * 64 + d.DICTD_DIGITS.index(c)
    return n


class InstallTest(unittest.TestCase):
    def test_installs_a_dictd_dictionary(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            with zipfile.ZipFile(tmp / "a.zip", "w") as z:
                z.writestr("reader.dict-fr.index", "chat\tA\tB\n")
                z.writestr("reader.dict-fr.dict.dz", b"dz")
            source = d.Source("Wiktionnaire (fr)", "https://example.invalid/a.zip", "reader.dict-fr", ["fr"])
            d.install(source, tmp / "a.zip", tmp, sort=copy)
            self.assertEqual(sorted(p.name for p in (tmp / "Wiktionnaire (fr)").iterdir()),
                             ["Wiktionnaire (fr).dict.dz", "Wiktionnaire (fr).index"])

    def test_refuses_an_archive_without_the_expected_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp) / "a.zip"
            with zipfile.ZipFile(archive, "w") as z:
                z.writestr("other", "x")
            source = d.Source("X", "https://example.invalid/a.zip", "x", ["fr"])
            with self.assertRaises(SystemExit):
                d.check_archive(source, archive)

    def test_leaves_the_reader_untouched_without_cargo(self):
        with tempfile.TemporaryDirectory() as tmp:
            reader = Path(tmp) / "reader"
            (reader / d.PLATO_DIR).mkdir(parents=True)
            (reader / d.PLATO_DIR / "plato").write_text("")
            argv = ["install_dictionaries.py", "--reader", str(reader), "--cache", f"{tmp}/cache"]
            with mock.patch.object(sys, "argv", argv), \
                 mock.patch.object(d.shutil, "which", return_value=None), \
                 mock.patch.object(d, "download", side_effect=AssertionError("downloaded")), \
                 self.assertRaisesRegex(SystemExit, "cargo"):
                d.main()
            self.assertEqual([p.name for p in (reader / d.PLATO_DIR).iterdir()], ["plato"])


if __name__ == "__main__":
    unittest.main()
