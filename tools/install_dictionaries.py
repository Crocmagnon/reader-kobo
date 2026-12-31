#!/usr/bin/env python3
"""Install the French and English dictionaries on a Kobo mounted over USB.

Downloads, into a cache on the computer, the monolingual dictionaries of reader.dict
(Wiktionnaire, Wiktionary) in the dictd format Plato reads, and WikDict's bilingual
French-English dictionaries in the StarDict format, given a dictd index here.
They replace those already installed in `.adds/reader-kobo/dictionaries/`, and each
dictionary is tied to its language in `Settings.toml`, so that a book only loads the
dictionaries of its language.

Each index is written sorted, by the code Plato reads it with, so that Plato searches it on
the e-reader without loading it: building that code needs the repository's Rust toolchain.

All are licensed under CC BY-SA 4.0. See doc/MANUAL.md, "Dictionary".

Run it while Plato is stopped, the e-reader shared over USB:
    tools/install_dictionaries.py [--reader /run/media/$USER/KOBOeReader]
"""

import argparse
import getpass
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import tomllib
import urllib.request
import zipfile
from dataclasses import dataclass
from pathlib import Path

PLATO_DIR = Path(".adds/reader-kobo")
ROOT = Path(__file__).resolve().parents[1]
CARGO = ["cargo", "run", "--quiet", "--release", "--locked", "-p", "plato-core",
         "--example", "sort_index", "--"]
USER_AGENT = "reader-kobo-install-dictionaries"

FRENCH = ["fr", "fr-FR", "fr-BE", "fr-CA", "fr-CH"]
ENGLISH = ["en", "en-US", "en-GB", "en-AU", "en-CA"]


@dataclass(frozen=True)
class Source:
    # The name Plato shows, and the key of the dictionary in Settings.toml.
    name: str
    url: str
    # Path of the dictionary's files in the archive, without their extension.
    prefix: str
    languages: list
    stardict: bool = False

    def required(self):
        extensions = ("ifo", "idx", "dict") if self.stardict else ("index", "dict.dz")
        return [f"{self.prefix}.{ext}" for ext in extensions]


SOURCES = [
    Source("Wiktionnaire (fr)", "https://www.reader-dict.com/file/fr/dictorg-fr-fr-noetym.zip",
           "reader.dict-fr", FRENCH),
    Source("Wiktionary (en)", "https://www.reader-dict.com/file/en/dictorg-en-en-noetym.zip",
           "reader.dict-en", ENGLISH),
    Source("WikDict fr-en", "https://download.wikdict.com/dictionaries/stardict/wikdict-fr-en.zip",
           "wikdict-fr-en/stardict", FRENCH, stardict=True),
    Source("WikDict en-fr", "https://download.wikdict.com/dictionaries/stardict/wikdict-en-fr.zip",
           "wikdict-en-fr/stardict", ENGLISH, stardict=True),
]

DICTD_DIGITS = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"


def dictd_number(n):
    digits = ""
    while True:
        n, digit = divmod(n, 64)
        digits = DICTD_DIGITS[digit] + digits
        if n == 0:
            return digits


def stardict_entries(data, with_location):
    """Yields (word, rest) of a StarDict .idx (rest: offset, size) or .syn (rest: entry number)."""
    fmt = ">II" if with_location else ">I"
    width = struct.calcsize(fmt)
    i = 0
    while i < len(data):
        end = data.index(b"\0", i)
        word = data[i:end].decode()
        yield word, struct.unpack_from(fmt, data, end + 1)
        i = end + 1 + width


def stardict_to_dictd_index(ifo, idx, syn):
    """The dictd index of a StarDict dictionary, pointing into its unchanged .dict file.

    Plato sorts the index itself (it lacks dictfmt's marker)."""
    if "idxoffsetbits=64" in ifo:
        raise SystemExit("64-bit StarDict offsets are not supported")
    lines = [(word, *location) for word, location in stardict_entries(idx, True)]
    for word, (number,) in stardict_entries(syn, False) if syn else ():
        lines.append((word, *lines[number][1:]))
    return "".join(f"{' '.join(word.split())}\t{dictd_number(offset)}\t{dictd_number(size)}\n"
                   for word, offset, size in lines)


def download(source, cache, refresh):
    path = cache / source.url.rsplit("/", 1)[1]
    if path.exists() and not refresh:
        print(f"{source.name}: {path} (cache)")
        return path
    print(f"{source.name}: downloading {source.url}")
    partial = path.with_suffix(".part")
    request = urllib.request.Request(source.url, headers={"User-Agent": USER_AGENT})
    with urllib.request.urlopen(request, timeout=60) as response, open(partial, "wb") as out:
        shutil.copyfileobj(response, out)
    partial.replace(path)
    return path


def check_archive(source, archive):
    with zipfile.ZipFile(archive) as z:
        missing = set(source.required()) - set(z.namelist())
        if missing:
            raise SystemExit(f"{source.name}: {archive} lacks {', '.join(sorted(missing))}")
        bad = z.testzip()
        if bad:
            raise SystemExit(f"{source.name}: {archive} is corrupted ({bad})")


def build_sorter():
    """Builds the sorting tool, so that a failure leaves the e-reader as it was."""
    if not shutil.which("cargo"):
        sys.exit("cargo not found: install the repository's Rust toolchain (doc/BUILD.md)")
    build = ["cargo", "build", *CARGO[2:CARGO.index("--")]]
    if subprocess.run(build, cwd=ROOT).returncode:
        sys.exit("The index sorting tool does not build: nothing changed on the e-reader")


def sort_index(index, output):
    subprocess.run([*CARGO, index, output], cwd=ROOT, check=True)


def install(source, archive, dictionaries, sort=sort_index):
    target = dictionaries / source.name
    staging = dictionaries / f".{source.name}.part"
    shutil.rmtree(staging, ignore_errors=True)
    staging.mkdir()
    base = staging / source.name
    with zipfile.ZipFile(archive) as z, tempfile.TemporaryDirectory() as tmp:
        unsorted = Path(tmp) / "index"
        if source.stardict:
            syn = f"{source.prefix}.syn"
            index = stardict_to_dictd_index(z.read(f"{source.prefix}.ifo").decode(),
                                            z.read(f"{source.prefix}.idx"),
                                            z.read(syn) if syn in z.namelist() else None)
            unsorted.write_text(index)
            with z.open(f"{source.prefix}.dict") as src, \
                 open(base.with_name(f"{source.name}.dict"), "wb") as dst:
                shutil.copyfileobj(src, dst)
        else:
            unsorted.write_bytes(z.read(f"{source.prefix}.index"))
            with z.open(f"{source.prefix}.dict.dz") as src, \
                 open(base.with_name(f"{source.name}.dict.dz"), "wb") as dst:
                shutil.copyfileobj(src, dst)
        sort(unsorted, base.with_name(f"{source.name}.index").resolve())
    shutil.rmtree(target, ignore_errors=True)
    staging.rename(target)
    size = sum(f.stat().st_size for f in target.iterdir()) / 1e6
    print(f"{source.name}: installed in {target} ({size:.0f} MB)")


def toml_key(name):
    return '"' + name.replace("\\", "\\\\").replace('"', '\\"') + '"'


def set_languages(settings, languages):
    """Returns Settings.toml with each dictionary tied to its languages, unless already set."""
    current = tomllib.loads(settings).get("dictionary", {}).get("languages", {})
    lines = [f"{toml_key(name)} = [{', '.join(toml_key(l) for l in langs)}]"
             for name, langs in languages.items() if name not in current]
    if not lines:
        return settings
    header = "[dictionary.languages]"
    text = settings.split("\n")
    if header in (line.strip() for line in text):
        i = next(i for i, line in enumerate(text) if line.strip() == header)
        return "\n".join(text[:i + 1] + lines + text[i + 1:])
    return settings.rstrip("\n") + "\n\n" + header + "\n" + "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--reader", type=Path,
                        default=Path("/run/media") / getpass.getuser() / "KOBOeReader",
                        help="mount point of the e-reader (default: %(default)s)")
    parser.add_argument("--cache", type=Path,
                        default=Path(os.environ.get("XDG_CACHE_HOME", Path.home() / ".cache"))
                        / "reader-kobo" / "dictionaries",
                        help="where downloads are kept (default: %(default)s)")
    parser.add_argument("--refresh", action="store_true",
                        help="download again the dictionaries already in the cache")
    args = parser.parse_args()

    plato = args.reader / PLATO_DIR
    if not (plato / "plato").is_file():
        sys.exit(f"No reader-kobo in {plato}: is the e-reader mounted?")
    build_sorter()
    dictionaries = plato / "dictionaries"
    dictionaries.mkdir(exist_ok=True)
    args.cache.mkdir(parents=True, exist_ok=True)

    archives = []
    for source in SOURCES:
        archive = download(source, args.cache, args.refresh)
        check_archive(source, archive)
        archives.append(archive)
    for source, archive in zip(SOURCES, archives):
        install(source, archive, dictionaries)

    settings = plato / "Settings.toml"
    if settings.exists():
        text = settings.read_text()
        updated = set_languages(text, {s.name: s.languages for s in SOURCES})
        if updated != text:
            settings.write_text(updated)
            print(f"Languages set in {settings}.")
    else:
        print(f"No {settings}: set each dictionary's languages in Plato, by tapping and holding "
              "its label in the dictionary's bottom bar.")

    os.sync()
    print("Done: eject the e-reader.")


if __name__ == "__main__":
    main()
