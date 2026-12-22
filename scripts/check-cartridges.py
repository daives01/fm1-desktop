"""Replay the firmware tests recorded with FM-1 Desktop at 0b9c577.

Use --hub DIR for a read-only folder of ID.fwsc files. Otherwise the test
downloads missing, pinned packages into target/test-firmware.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile

from fm1_outputs import lcd_pixels, observable, run


ROOT = Path(__file__).resolve().parents[1]
REFERENCE = json.loads((ROOT / "tests/cartridges.json").read_text())
PLAY = [
    {"at": 3, "key": 12, "velocity": 0.85, "for": 0.45},
    {"at": 3.1, "encoder": 0, "steps": 3},
    {"at": 3.5, "button": 23, "for": 0.1},
    {"at": 3.8, "note": 63, "for": 0.1},
    {"at": 4.2, "key": 19, "velocity": 1, "for": 0.25},
]
KEYS = [{"at": (1500 + 4*i) / 100, "key": i, "for": 0.36} for i in range(27)] + [
    {"at": 16.7, "button": 23, "for": 0.15},
    {"at": 16.9, "note": 60, "for": 0.4},
    {"at": 17.1, "encoder": 0, "steps": 3},
]


def verify(data, expected, label):
    digest = hashlib.sha256(data).hexdigest()
    if digest != expected:
        raise ValueError(f"{label} differs. Expected {expected}, got {digest}")


def package(hub, name, record):
    path = hub / f"{name}.fwsc" if hub else ROOT / "target/test-firmware" / record["file"]
    if not hub and not path.exists():
        path.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=path.parent) as work:
            tmp = Path(work) / "download"
            subprocess.run([
                "curl", "-q", "-fLSs", "--proto", "=https", "--proto-redir", "=https",
                "--retry", "2", "--max-time", "90", "--max-filesize", "67108864",
                "-o", tmp, f"https://thefirmwarehub.com/fw/{path.name}",
            ], check=True)
            verify(tmp.read_bytes(), record["sha256"], name)
            tmp.replace(path)
    verify(path.read_bytes(), record["sha256"], str(path))
    return path


def check(binary, folder, firmware, script, first, last, expected):
    folder.mkdir()
    play = folder / "play.json"
    play.write_text(json.dumps(script))
    run(binary, "run", firmware, "--script", play, "--for", str(last),
        "--out", folder, "--screen-at", f"{first},end", "--timeout", "120")
    trace = json.dumps(list(observable(folder)), sort_keys=True).encode()
    verify(trace, expected["events"], "screen, LED, input and exit events")
    verify((folder / "audio.wav").read_bytes(), expected["wav"], "stereo WAV")
    for label, seconds in (("first", first), ("last", last)):
        image = folder / f"screen-{seconds}.000.png"
        verify(lcd_pixels(image), expected[label], image.name)


def main():
    if not __debug__:
        raise SystemExit("Run validation with Python assertions enabled")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("ids", nargs="*", help="firmware IDs, default all")
    parser.add_argument("--hub", type=Path, help="existing folder of ID.fwsc files")
    parser.add_argument("--bin", type=Path, default=ROOT / "blood/.native/fm1-desktop")
    args = parser.parse_args()
    if not args.bin.is_file():
        parser.error("Build the executable first with scripts/build-blood.sh")
    ids = args.ids or list(REFERENCE)
    for name in ids:
        if name not in REFERENCE:
            parser.error(f"Unknown firmware {name}. Choose from {', '.join(REFERENCE)}")
    os.environ.pop("FM1_DEV", None)
    os.environ.update(FM1_NO_AU_INSTALL="1", FM1_NO_UPDATE_CHECK="1", FM1_AU_NO_LAUNCH="1")
    for name in ids:
        print(f"Checking {name}", flush=True)
        gold = REFERENCE[name]
        firmware = package(args.hub, name, gold)
        with tempfile.TemporaryDirectory() as work:
            os.environ["FM1_HOME"] = work
            check(args.bin, Path(work) / "play", firmware, PLAY, 3, 5, gold["play"])
            if "keys" in gold:
                check(args.bin, Path(work) / "keys", firmware, KEYS, 14, 18, gold["keys"])
    print(f"All {len(ids)} cartridges matched the reference.")


if __name__ == "__main__":
    main()
