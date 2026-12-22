"""Verify the Blood app against outputs recorded with FM-1 Desktop at 0b9c577.

PNG entries cover row-major RGB bytes. The event hash excludes wall-clock timing.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import struct
import wave

from fm1_outputs import events, lcd_pixels, observable, run


if not __debug__:
    raise SystemExit("Run validation with Python assertions enabled")

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("work", type=Path)
parser.add_argument("blood", type=Path)
parser.add_argument("sloop", type=Path)
args = parser.parse_args()
work, blood, sloop = args.work.resolve(), args.blood.resolve(), args.sloop.resolve()
work.mkdir(parents=True, exist_ok=True)
os.environ.update(FM1_HOME=str(work / "data"), FM1_NO_AU_INSTALL="1", FM1_NO_UPDATE_CHECK="1")
os.environ.pop("FM1_DEV", None)
assert hashlib.sha256(sloop.read_bytes()).hexdigest() == "b0446effb840740a3aa5c386ce004e79334e4f833d48d82a9eb5edbfde92ae67"


REFERENCE = {
    "audio.wav": "95edf33656645650ef81224f4eea08d58df4d760ffec08e9528390d4d9ac5fc5",
    "screen-3.000.png": "f86f1b1a65ce880a14ebe3d926712fdb334bb35982ed36862915d2ae25126855",
    "screen-4.000.png": "3dca337cf6c44778c8aaf24fae76f4fdbe450ca3ac28f3a18e994c25aa3dddda",
    "events": "cbb7aaf4b5660d9f9db3b3acdca4c5cb6e2fbff562e839b9d735d717f486f20a",
    "usb.txt": "5bc29cb5443291ce68a2332525acd33067d2f9d2fa28abed1c00186fe52fccf4",
    "frames.txt": "eac5127d6aefa7b8a2c5cf8d373d54161d6ce38f604395115a374014741c4aaa",
    "expected.rgb565": "1132a0e8ab5aa663614d14f3c79817fc97333c6f64e38fa861a6285c74ae04ca",
}


def verify(name, data):
    actual = hashlib.sha256(data).hexdigest()
    assert actual == REFERENCE[name], (name, actual, REFERENCE[name])


def render(binary, folder, firmware, script):
    run(binary, "run", firmware, "--script", script, "--for", "4", "--out", folder, "--screen-at", "3,end")
    with wave.open(str(folder / "audio.wav")) as wav:
        assert (wav.getnchannels(), wav.getframerate(), wav.getnframes()) == (2, 48000, 192000)
    last = events(folder)[-1]
    assert last["kind"] == "exit" and last["ok"] and last["blocks"] == 1500 and last["inputs"] == 7


play = work / "play.json"
play.write_text(json.dumps([
    {"at": 3, "key": 12, "velocity": 0.85, "for": 0.45},
    {"at": 3.1, "encoder": 0, "steps": 3},
    {"at": 3.5, "button": 23, "for": 0.1},
    {"at": 3.8, "note": 63, "for": 0.1},
]))
assert "(Blood)" in run(blood, "--version")
folder = work / "blood"
render(blood, folder, sloop, play)
verify("audio.wav", (folder / "audio.wav").read_bytes())
for image in ("screen-3.000.png", "screen-4.000.png"):
    verify(image, lcd_pixels(folder / image))
trace = json.dumps(list(observable(folder)), sort_keys=True, separators=(",", ":")).encode()
verify("events", trace)
print("SLOOP audio, LCD, input, LED and frame events match")

mirror = work / "rewrite"
run(blood, "link-trace", mirror)
for output in ("usb.txt", "frames.txt", "expected.rgb565"):
    verify(output, (mirror / output).read_bytes())
assert run(blood, "link-bench").splitlines()[-1] == "121 transitions: 256483 B"
print("Mirror schedule, MIDI packets, final frame and byte count match")

scenes = run(blood, "--list-scenes").splitlines()
assert {"fixture", "keylit", "calm", "empty", "recording", "saved", "white-blue", "screen",
        "menu", "finishes", "library", "hub", "icon", "folded"} <= set(scenes)
for name in scenes:
    dest = work / f"{name}.png"
    run(blood, "--scene", name, "--snap", dest, "--width", "900", "--height", "600", "--scale", "1")
    image = dest.read_bytes()
    assert image[:8] == b"\x89PNG\r\n\x1a\n"
    assert struct.unpack_from(">II", image, 16) == (900, 600), name
run(blood, "--scene", "fixture", "--script", "scripts/switch.json", "--snap", work / "scene.png",
    "--tree", work / "scene.json", "--tree-at", "0.12,0.26,0.45", "--frames", "30")
run(blood, "--scene", "fixture", "--firmware", sloop, "--snap", work / "sloop.png", "--tree", work / "sloop.json")
real_scene = json.loads((work / "sloop.json").read_text())
assert real_scene["selected"] == str(sloop) and real_scene["text"] == "Firmware loaded"
print(f"{len(scenes)} fixture scenes and a SLOOP cartridge rendered")

fixture = work / "synth.fwsc"
fixture.write_text("FM-1 Desktop fixture\nTest Synth")
expected = work / "data" / "Firmware" / "synth-2541eb527739.fwsc"
assert run(blood, "import", fixture).strip() == str(expected)
assert expected.read_bytes() == fixture.read_bytes()
assert run(blood, "import", fixture).strip() == str(expected)
bad = work / "bad.fwsc"
bad.write_bytes(b"invalid")
run(blood, "import", bad, succeeds=False)
run(blood, "run", bad, "--out", work / "bad", succeeds=False)
assert events(work / "bad")[-1]["reason"] == "error"
crash = work / "crash.json"
crash.write_text('[{"at":0.01,"button":31}]')
run(blood, "run", fixture, "--script", crash, "--out", work / "crash", succeeds=False)
failure = events(work / "crash")
assert failure[-1]["ok"] is False and failure[-2]["kind"] == "error"
assert any(e["kind"] == "halt" and "crash button" in e["reason"] for e in failure)
with wave.open(str(work / "crash/audio.wav")) as partial:
    assert partial.getnframes() > 0
print("Import, malformed firmware and interrupted WAV finalization verified")
