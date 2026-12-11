#!/usr/bin/env python3
"""Install the French and English dictionaries on a Kobo mounted over USB.

Downloads, into a cache on the computer, the monolingual dictionaries of reader.dict
(Wiktionnaire, Wiktionary) in the dictd format Plato reads, and WikDict's bilingual
French-English dictionaries in the StarDict format, which Plato converts at its next start.
They replace those already installed in `.adds/reader-kobo/dictionaries/`, and each
dictionary is tied to its language in `Settings.toml`, so that a book only loads the
dictionaries of its language.

All are licensed under CC BY-SA 4.0. See doc/MANUAL.md, "Dictionary".

Run it while Plato is stopped, the e-reader shared over USB:
    tools/install_dictionaries.py [--reader /run/media/$USER/KOBOeReader]
"""

import argparse
import getpass
import os
import shutil
import sys
import tomllib
import urllib.request
import zipfile
from dataclasses import dataclass
from pathlib import Path

PLATO_DIR = Path(".adds/reader-kobo")
USER_AGENT = "reader-kobo-install-dictionaries"

FRENCH = ["fr", "fr-FR", "fr-BE", "fr-CA", "fr-CH"]
ENGLISH = ["en", "en-US", "en-GB", "en-AU", "en-CA"]


@dataclass(frozen=True)
class Source:
    # The name Plato shows, and the key of the dictionary in Settings.toml.
    name: str
    url: str
    # Member of the archive -> file name in the dictionary's directory.
    members: dict
    languages: list
    # For a StarDict dictionary: Plato names the converted dictionary after its bookname.
    stardict: bool = False


SOURCES = [
    Source("Wiktionnaire (fr)", "https://www.reader-dict.com/file/fr/dictorg-fr-fr-noetym.zip",
           {"reader.dict-fr.index": "Wiktionnaire (fr).index",
            "reader.dict-fr.dict.dz": "Wiktionnaire (fr).dict.dz"},
           FRENCH),
    Source("Wiktionary (en)", "https://www.reader-dict.com/file/en/dictorg-en-en-noetym.zip",
           {"reader.dict-en.index": "Wiktionary (en).index",
            "reader.dict-en.dict.dz": "Wiktionary (en).dict.dz"},
           ENGLISH),
    Source("WikDict fr-en", "https://download.wikdict.com/dictionaries/stardict/wikdict-fr-en.zip",
           {f"wikdict-fr-en/stardict.{ext}": f"wikdict-fr-en.{ext}"
            for ext in ("ifo", "idx", "syn", "dict")},
           FRENCH, stardict=True),
    Source("WikDict en-fr", "https://download.wikdict.com/dictionaries/stardict/wikdict-en-fr.zip",
           {f"wikdict-en-fr/stardict.{ext}": f"wikdict-en-fr.{ext}"
            for ext in ("ifo", "idx", "dict")},
           ENGLISH, stardict=True),
]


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
        missing = set(source.members) - set(z.namelist())
        if missing:
            raise SystemExit(f"{source.name}: {archive} lacks {', '.join(sorted(missing))}")
        bad = z.testzip()
        if bad:
            raise SystemExit(f"{source.name}: {archive} is corrupted ({bad})")


def set_bookname(ifo, name):
    lines = ifo.split("\n")
    return "\n".join(f"bookname={name}" if line.startswith("bookname=") else line
                     for line in lines)


def install(source, archive, dictionaries):
    target = dictionaries / source.name
    staging = dictionaries / f".{source.name}.part"
    shutil.rmtree(staging, ignore_errors=True)
    staging.mkdir()
    with zipfile.ZipFile(archive) as z:
        for member, name in source.members.items():
            data = z.read(member)
            if name.endswith(".ifo"):
                data = set_bookname(data.decode(), source.name).encode()
            (staging / name).write_bytes(data)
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

    if any(s.stardict for s in SOURCES):
        print("Plato converts the WikDict dictionaries at its next start, which takes longer.")
    os.sync()
    print("Done: eject the e-reader.")


if __name__ == "__main__":
    main()
