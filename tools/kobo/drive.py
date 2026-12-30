#!/usr/bin/env python3
"""Drives reader-kobo on a Kobo over ssh: injects touches and buttons, reads the screen.

doc/SSH.md, "Driving it". Ask the e-reader's owner before each session.

    drive.py <ip> open                  put the test book in and open it
    drive.py <ip> run <dir> step...     play the steps; the screenshots go to <dir>
    drive.py <ip> nickel <dir> step...  the steps quit to Nickel; then start reader-kobo again
    drive.py <ip> clean                 remove the test book, restore the settings

Steps, in pixels of the upright screen (portrait, logo at the bottom):
    tap:x,y  hold:x,y,ms  swipe:x1,y1,x2,y2[,ms]  drag:x1,y1,x2,y2 (hold, then move)
    two:x1,y1,x2,y2/x1,y1,x2,y2 (two fingers)  poly:x,y/x,y[/x,y...] (one finger)
    turn:cx,cy,radius,degrees (two-finger rotation, clockwise if positive)
    btn:code (193 backward, 194 forward)  wait:seconds  shot:name  sh:command
"""
import gzip
import io
import math
import re
import shlex
import struct
import subprocess
import sys
import tarfile
import time
import zipfile
import zlib
from pathlib import Path
from typing import NamedTuple

DEVICE_SH = Path(__file__).with_name("device.sh")


class Model(NamedTuple):
    name: str
    width: int
    height: int
    upright: int  # the rotation of the upright screen, as device.rs writes it
    mirror: tuple  # the raw axes mirrored at that rotation; all three models also swap x and y
    pressure_up: bool  # a finger lifts with pressure 0 (MultiC) rather than tracking id -1
    framebuffer: bool  # /dev/fb0 holds the image; else only the app's screenshot does
    colour: bool


# By the last digits of .kobo/version.
MODELS = {
    "383": Model("Sage", 1440, 1920, 1, (True, False), True, False, False),
    "384": Model("Libra H₂O", 1264, 1680, 0, (True, False), False, True, False),
    "390": Model("Libra Colour", 1264, 1680, 1, (False, True), False, True, True),
}

# As in crates/plato/src/kobo.rs: the first that exists.
TOUCH_INPUTS = [
    "/dev/input/by-path/platform-2-0010-event",
    "/dev/input/by-path/platform-1-0038-event",
    "/dev/input/by-path/platform-1-0010-event",
    "/dev/input/by-path/platform-0-0010-event",
    "/dev/input/event1",
]
BUTTON_INPUTS = [
    "/dev/input/by-path/platform-gpio-keys-event",
    "/dev/input/by-path/platform-ntx_event0-event",
    "/dev/input/by-path/platform-mxckpd-event",
    "/dev/input/event0",
]

# Numbers each step takes: (fewest, most).
ARITY = {"tap": (2, 2), "hold": (3, 3), "swipe": (4, 5), "drag": (4, 4), "turn": (4, 4),
         "btn": (1, 1), "wait": (1, 1)}


def parse(step):
    """(kind, argument) of a step: numbers, lists of numbers, or text."""
    kind, _, arg = step.partition(":")
    try:
        if kind == "sh" and arg:
            return kind, arg
        if kind == "shot" and re.fullmatch(r"[\w-]+", arg):
            return kind, arg
        if kind in ("two", "poly"):
            points = [[float(v) for v in part.split(",")] for part in arg.split("/")]
            size, count = (4, len(points) == 2) if kind == "two" else (2, len(points) >= 2)
            if count and all(len(p) == size for p in points):
                return kind, points
        if kind in ARITY:
            values = [float(v) for v in arg.split(",")]
            fewest, most = ARITY[kind]
            if fewest <= len(values) <= most:
                return kind, values
    except ValueError:
        pass
    raise ValueError(f"bad step: {step}")


def event(kind, code, value):
    """A struct input_event of the 32-bit e-reader."""
    return struct.pack("<iiHHi", 0, 0, kind, code, value)


SYN = event(0, 0, 0)


def frame(model, fingers):
    """One report of the touch screen; fingers are (id, x, y, pressure)."""
    data = b""
    for finger, x, y, pressure in fingers:
        x, y = int(x), int(y)
        if not (0 <= x < model.width and 0 <= y < model.height):
            raise ValueError(f"off the screen: {x},{y}")
        raw_x = model.width - 1 - x if model.mirror[0] else x
        raw_y = model.height - 1 - y if model.mirror[1] else y
        data += event(3, 0x39, finger)
        data += event(3, 0x35, raw_y) + event(3, 0x36, raw_x)
        data += event(3, 0x3A, pressure) + event(3, 0x30, 8 if pressure else 0)
        if model.pressure_up:
            data += event(0, 2, 0)
    return data + SYN


def lift(model, fingers):
    """The report that lifts the fingers, given as (id, x, y)."""
    if model.pressure_up:
        return frame(model, [(i, x, y, 0) for i, x, y in fingers])
    return event(3, 0x39, -1) + SYN


class Script:
    """The shell script that plays the steps on the e-reader."""

    def __init__(self, model):
        self.model = model
        self.lines = [
            "cd /mnt/onboard/.adds/reader-kobo || exit 1",
            '[ -f /mnt/onboard/.adds/pilot-Settings.toml ] || { echo "run open first" >&2; exit 3; }',
            'pidof plato >/dev/null || { echo "reader-kobo is not running" >&2; exit 3; }',
            f'for TOUCH in {" ".join(TOUCH_INPUTS)}; do [ -e "$TOUCH" ] && break; done',
            f'for BUTTONS in {" ".join(BUTTON_INPUTS)}; do [ -e "$BUTTONS" ] && break; done',
            "mkdir -p /tmp/pilot-shots; rm -f /tmp/pilot-shots/*",
        ]

    def write(self, data, device="TOUCH"):
        escaped = "".join(f"\\{byte:03o}" for byte in data)
        self.lines.append(f"printf '{escaped}' > \"${device}\" || exit 1")

    def pause(self, ms):
        self.lines.append(f"usleep {int(ms * 1000)}")

    def check_upright(self):
        """Stops the script rather than tap in the wrong place."""
        if self.model.framebuffer:
            self.lines.append(
                f'R=$(cat /sys/class/graphics/fb0/rotate); [ "$R" = {self.model.upright} ] || '
                f'{{ echo "screen rotated (rotate=$R): turn it upright" >&2; exit 3; }}')
        else:
            # The Sage's rotation cannot be read; a restart puts it upright.
            self.lines.append(
                '[ "$(cat /tmp/pilot-turned 2>/dev/null)" != "$(pidof plato)" ] || '
                '{ echo "turned since reader-kobo started: run contrib/ssh/restart.sh" >&2; exit 3; }')

    def touch(self, fingers):
        self.write(frame(self.model, fingers))

    def release(self, fingers):
        self.write(lift(self.model, fingers))

    def press(self, points, ms):
        fingers = [(i, x, y, 60) for i, (x, y) in enumerate(points)]
        self.touch(fingers)
        self.pause(ms)
        self.release([f[:3] for f in fingers])

    def move(self, tracks, ms=300, parts=12):
        """Moves one finger per track (x1, y1, x2, y2)."""
        for k in range(parts + 1):
            self.touch([(i, x1 + (x2 - x1) * k / parts, y1 + (y2 - y1) * k / parts, 60)
                        for i, (x1, y1, x2, y2) in enumerate(tracks)])
            self.pause(ms / parts)
        self.release([(i, t[2], t[3]) for i, t in enumerate(tracks)])

    def screenshot(self, name):
        if self.model.framebuffer:
            self.lines += [
                "F=/sys/class/graphics/fb0",
                f'echo "$(cat $F/rotate) $(cat $F/stride) $(cat $F/bits_per_pixel)" > /tmp/pilot-shots/{name}.geo',
                f"dd if=/dev/fb0 bs=$(cat $F/stride) count={self.model.height} 2>/dev/null | "
                f"gzip -1 > /tmp/pilot-shots/{name}.fb",
            ]
            return
        # The app's gesture: two fingers, bottom left and top right. Turned by a quarter, those
        # are the other two corners, which upright only redraw the screen.
        margin, w, h = 60, self.model.width, self.model.height
        self.lines.append('OLD=$(ls screenshot-*.png 2>/dev/null); NEW=')
        for corners in ([(margin, h - margin), (w - margin, margin)],
                        [(margin, margin), (w - margin, h - margin)]):
            self.lines.append('if [ -z "$NEW" ]; then')
            self.press(corners, 80)
            self.lines += [
                "usleep 1500000",
                'for f in screenshot-*.png; do [ -e "$f" ] || continue; '
                'case "$OLD" in *"$f"*) ;; *) NEW=$f ;; esac; done',
                "fi",
            ]
        self.lines.append(f'if [ -n "$NEW" ]; then mv "$NEW" /tmp/pilot-shots/{name}.png; '
                          f'else echo "no screenshot {name}" >&2; fi')

    def step(self, kind, arg):
        if kind == "wait":
            self.pause(arg[0] * 1000)
            return
        if kind == "sh":
            self.lines += [f"echo {shlex.quote('# ' + arg)}", arg]
            return
        if kind == "shot":
            self.screenshot(arg)
            return
        if kind == "btn":
            for value, ms in ((1, 80), (0, 0)):
                self.write(event(1, int(arg[0]), value) + SYN, "BUTTONS")
                self.pause(ms)
        elif kind == "turn":
            # Coordinates stay those of the upright screen, to turn it back.
            cx, cy, radius, degrees = arg
            if not self.model.framebuffer:
                self.lines.append("pidof plato > /tmp/pilot-turned")

            def around(t):
                return (cx + radius * math.cos(math.radians(t)),
                        cy + radius * math.sin(math.radians(t)))

            for k in range(15):
                self.touch([(0, cx, cy, 60), (1, *around(degrees * k / 14), 60)])
                self.pause(30)
            self.release([(0, cx, cy), (1, *around(degrees))])
        else:
            self.check_upright()
            if kind in ("tap", "hold"):
                self.press([arg[:2]], arg[2] if kind == "hold" else 80)
            elif kind == "swipe":
                self.move([arg[:4]], arg[4] if len(arg) > 4 else 250)
            elif kind == "drag":
                self.touch([(0, arg[0], arg[1], 60)])
                self.pause(1000)
                self.move([arg], 900)
            elif kind == "two":
                self.move(arg)
            elif kind == "poly":
                for (x1, y1), (x2, y2) in zip(arg, arg[1:]):
                    for k in range(8):
                        self.touch([(0, x1 + (x2 - x1) * k / 8, y1 + (y2 - y1) * k / 8, 60)])
                        self.pause(20)
                self.touch([(0, *arg[-1], 60)])
                self.pause(20)
                self.release([(0, *arg[-1])])
        self.pause(900)

    def text(self):
        return "\n".join(self.lines) + "\n"


def png(width, height, pixels, colour):
    """A PNG from 8-bit grey or RGB rows."""
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    row = width * (3 if colour else 1)
    lines = b"".join(b"\0" + pixels[y * row:(y + 1) * row] for y in range(height))
    header = struct.pack(">IIBBBBB", width, height, 8, 2 if colour else 0, 0, 0, 0)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(lines))
            + chunk(b"IEND", b""))


def framebuffer_png(model, data, rotate, stride, bpp):
    if bpp != 32:
        raise ValueError(f"framebuffer of {bpp} bits per pixel: only 32 is read")
    width, height = model.width, model.height
    if (rotate - model.upright) % 2:
        width, height = height, width
    channels = 3 if model.colour else 1
    pixels = bytearray(width * height * channels)
    for y in range(height):
        line = data[y * stride:y * stride + width * 4]
        start, end = y * width * channels, (y + 1) * width * channels
        if model.colour:  # BGRX
            for channel in range(3):
                pixels[start + channel:end:3] = line[2 - channel::4]
        else:
            pixels[start:end] = line[1::4]
    return png(width, height, bytes(pixels), model.colour)


def test_book():
    """An EPUB long enough to turn pages, highlight and select words in."""
    words = ("Le chat noir traverse la cour pendant que la pluie tombe doucement sur les toits "
             "du village endormi et que personne ne regarde").split()
    text = "".join(
        f"<p>Paragraphe {i}. {' '.join(words[(i + k) % len(words)] for k in range(70))}.</p>"
        for i in range(1, 161))
    files = {
        "mimetype": "application/epub+zip",
        "META-INF/container.xml":
            '<?xml version="1.0"?><container version="1.0" '
            'xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile '
            'full-path="c.opf" media-type="application/oebps-package+xml"/></rootfiles></container>',
        "c.opf":
            '<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="2.0" '
            'unique-identifier="i"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/">'
            '<dc:identifier id="i">pilot-test-book</dc:identifier>'
            '<dc:title>TEST BOOK - DELETE ME</dc:title><dc:creator>Test</dc:creator>'
            '<dc:language>fr</dc:language></metadata><manifest><item id="a" href="a.xhtml" '
            'media-type="application/xhtml+xml"/></manifest><spine><itemref idref="a"/></spine>'
            '</package>',
        "a.xhtml":
            '<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Test</title></head><body>'
            f'<h1>Test</h1>{text}</body></html>',
    }
    book = io.BytesIO()
    with zipfile.ZipFile(book, "w") as archive:
        for name, content in files.items():
            archive.writestr(zipfile.ZipInfo(name), content)
    return book.getvalue()


def ssh(ip, command, data=b"", check=True):
    done = subprocess.run(
        ["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10", "-o", "ServerAliveInterval=5",
         "-o", "ServerAliveCountMax=3", f"root@{ip}", command],
        input=data, capture_output=True)
    if check and done.returncode:
        sys.stderr.write((done.stdout + done.stderr).decode(errors="replace")[-2000:])
        sys.exit(done.returncode)
    return done


def identify(ip):
    version = ssh(ip, "cat /mnt/onboard/.kobo/version").stdout.decode().strip()
    model = MODELS.get(version[-3:])
    if not model:
        sys.exit(f"not a Sage, Libra H₂O or Libra Colour (.kobo/version ends with {version[-3:]!r})")
    return model


def fetch_shots(ip, model, folder):
    archive = ssh(ip, "cd /tmp/pilot-shots && tar cf - . && rm -f /tmp/pilot-shots/*").stdout
    with tarfile.open(fileobj=io.BytesIO(archive)) as tar:
        files = {Path(m.name).name: tar.extractfile(m).read() for m in tar if m.isfile()}
    for name, data in sorted(files.items()):
        stem, _, kind = name.rpartition(".")
        if kind == "png":
            image = data
        elif kind == "fb":
            rotate, stride, bpp = map(int, files[f"{stem}.geo"].split())
            image = framebuffer_png(model, gzip.decompress(data), rotate, stride, bpp)
        else:
            continue
        (folder / f"{stem}.png").write_bytes(image)
        print(folder / f"{stem}.png")


def play(ip, script, check=True):
    done = ssh(ip, "sh -s", script.text().encode(), check=False)
    sys.stdout.write(done.stdout.decode(errors="replace"))
    sys.stderr.write(done.stderr.decode(errors="replace")[-2000:])
    if check and done.returncode:
        sys.exit(done.returncode)
    return done.returncode


def nickel_round_trip(ip, model, folder, script):
    ssh(ip, "sh -s nickel", DEVICE_SH.read_bytes())
    # Nickel turns the Wi-Fi off, which may cut the steps' own connection.
    if play(ip, script, check=False) == 3:  # refused: Nickel will not come
        ssh(ip, "sh -s unwatch", DEVICE_SH.read_bytes())
        sys.exit(3)
    print("waiting for reader-kobo to start again (about 3 minutes)", flush=True)
    end = time.monotonic() + 360
    while ssh(ip, "grep -q ^launch /tmp/pilot-nickel.log && pidof plato", check=False).returncode:
        if time.monotonic() > end:
            sys.exit("no answer after 6 minutes: wake the e-reader, then read /tmp/pilot-nickel.log")
        time.sleep(10)
    log = ssh(ip, "cat /tmp/pilot-nickel.log").stdout.decode(errors="replace")
    print(log)
    geometry = re.search(r"fb stride=(\d+) bpp=(\d+) rotate=(\d+)", log)
    if model.framebuffer and geometry:
        stride, bpp, rotate = map(int, geometry.groups())
        data = gzip.decompress(ssh(ip, "cat /tmp/pilot-nickel.gz").stdout)
        (folder / "nickel.png").write_bytes(framebuffer_png(model, data, rotate, stride, bpp))
        print(folder / "nickel.png")
    fetch_shots(ip, model, folder)


def main(argv):
    command = argv[1] if len(argv) > 1 else None
    alone = command in ("open", "clean") and len(argv) == 2
    if not (alone or command in ("run", "nickel") and len(argv) > 2):
        sys.exit(__doc__)
    ip = argv[0]
    script_steps = []
    if not alone:
        try:
            script_steps = [parse(s) for s in argv[3:]]
        except ValueError as error:
            sys.exit(str(error))
    model = identify(ip)
    print(model.name)
    if alone:
        if command == "open":
            ssh(ip, "cat > /tmp/pilot-test-book.epub", test_book())
        done = ssh(ip, f"sh -s {command}", DEVICE_SH.read_bytes())
        sys.stdout.write(done.stdout.decode(errors="replace"))
        return
    script = Script(model)
    try:
        for step in script_steps:
            script.step(*step)
    except ValueError as error:
        sys.exit(str(error))
    folder = Path(argv[2])
    folder.mkdir(parents=True, exist_ok=True)
    if command == "nickel":
        nickel_round_trip(ip, model, folder, script)
    else:
        play(ip, script)
        fetch_shots(ip, model, folder)


if __name__ == "__main__":
    main(sys.argv[1:])
