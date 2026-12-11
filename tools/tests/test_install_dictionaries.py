import sys
import tempfile
import tomllib
import unittest
import zipfile
from pathlib import Path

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


class InstallTest(unittest.TestCase):
    def test_installs_and_renames_the_stardict_book(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            archive = tmp / "a.zip"
            with zipfile.ZipFile(archive, "w") as z:
                z.writestr("w/stardict.ifo", "StarDict's dict ifo file\nversion=3.0.0\nbookname=Long name\n")
                z.writestr("w/stardict.idx", b"idx")
            source = d.Source("WikDict fr-en", "https://example.invalid/a.zip",
                              {"w/stardict.ifo": "w.ifo", "w/stardict.idx": "w.idx"}, ["fr"], stardict=True)
            d.check_archive(source, archive)
            dictionaries = tmp / "dictionaries"
            (dictionaries / "WikDict fr-en").mkdir(parents=True)
            (dictionaries / "WikDict fr-en" / "old.index").write_text("old")

            d.install(source, archive, dictionaries)

            target = dictionaries / "WikDict fr-en"
            self.assertEqual(sorted(p.name for p in target.iterdir()), ["w.idx", "w.ifo"])
            self.assertIn("bookname=WikDict fr-en\n", (target / "w.ifo").read_text())
            self.assertEqual(sorted(p.name for p in dictionaries.iterdir()), ["WikDict fr-en"])

    def test_refuses_an_archive_without_the_expected_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp) / "a.zip"
            with zipfile.ZipFile(archive, "w") as z:
                z.writestr("other", "x")
            source = d.Source("X", "https://example.invalid/a.zip", {"x.index": "x.index"}, ["fr"])
            with self.assertRaises(SystemExit):
                d.check_archive(source, archive)


if __name__ == "__main__":
    unittest.main()
