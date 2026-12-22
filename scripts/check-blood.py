import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import wave


work, rust, blood, sloop = map(Path, sys.argv[1:])
os.environ.update(FM1_HOME=str(work.resolve() / "data"), FM1_NO_AU_INSTALL="1", FM1_NO_UPDATE_CHECK="1")
os.environ.pop("FM1_DEV", None)
assert hashlib.sha256(sloop.read_bytes()).hexdigest() == "b0446effb840740a3aa5c386ce004e79334e4f833d48d82a9eb5edbfde92ae67"


def run(binary, *args, succeeds=True):
    result = subprocess.run([binary, *args], capture_output=True, text=True, timeout=120)
    assert (result.returncode == 0) == succeeds, (args, result.returncode, result.stderr)
    if not succeeds:
        assert result.returncode == 1 and result.stderr, result
    return result.stdout


def events(folder):
    return [json.loads(line) for line in (folder / "events.ndjson").read_text().splitlines()]


def observable(folder):
    for event in events(folder):
        if event["kind"] in {"frame", "leds", "input", "exit"}:
            event.pop("wall")
            if event["kind"] == "input" and "velocity" in event["input"]:
                event["input"]["velocity"] = round(event["input"]["velocity"], 5)
            yield event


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
render(rust, work / "rust", sloop, play)
render(blood, work / "blood", sloop, play)
for name in ("audio.wav", "screen-3.000.png", "screen-4.000.png"):
    assert (work / "blood" / name).read_bytes() == (work / "rust" / name).read_bytes(), name
assert list(observable(work / "blood")) == list(observable(work / "rust"))
print("SLOOP audio, LCD, input, LED and frame events match")

for binary, name in [(rust, "reference"), (blood, "rewrite")]:
    run(binary, "link-trace", work / name)
for name in ("usb.txt", "frames.txt", "expected.rgb565"):
    assert (work / "rewrite" / name).read_bytes() == (work / "reference" / name).read_bytes(), name
assert run(blood, "link-bench").splitlines()[-1] == run(rust, "link-bench").splitlines()[-1]
print("Mirror schedule, MIDI packets, final frame and byte count match")

scenes = run(blood, "--list-scenes").splitlines()
assert {"fixture", "library", "hub", "recording", "menu", "screen"} <= set(scenes)
for name in scenes:
    dest = work / f"{name}.png"
    run(blood, "--scene", name, "--snap", dest, "--width", "900", "--height", "600", "--scale", "1")
    assert dest.read_bytes()[:8] == b"\x89PNG\r\n\x1a\n"
run(blood, "--scene", "fixture", "--script", "scripts/switch.json", "--snap", work / "scene.png",
    "--tree", work / "scene.json", "--tree-at", "0.12,0.26,0.45", "--frames", "30")
run(blood, "--scene", "fixture", "--firmware", sloop, "--snap", work / "sloop.png", "--tree", work / "sloop.json")
real_scene = json.loads((work / "sloop.json").read_text())
assert real_scene["selected"] == str(sloop) and real_scene["text"] == "Firmware loaded"
print(f"{len(scenes)} fixture scenes and a SLOOP cartridge rendered")

fixture = work / "synth.fwsc"
fixture.write_text("FM-1 Desktop fixture\nTest Synth")
assert run(blood, "import", fixture).strip() == run(rust, "import", fixture).strip()
assert run(blood, "import", fixture).strip().endswith(".fwsc")
bad = work / "bad.fwsc"
bad.write_bytes(b"invalid")
run(blood, "import", bad, succeeds=False)
run(blood, "run", bad, "--out", work / "bad", succeeds=False)
assert events(work / "bad")[-1]["reason"] == "error"
crash = work / "crash.json"
crash.write_text('[{"at":0.01,"button":31}]')
run(blood, "run", fixture, "--script", crash, "--out", work / "crash", succeeds=False)
assert events(work / "crash")[-1]["ok"] is False
with wave.open(str(work / "crash/audio.wav")) as partial:
    assert partial.getnframes() > 0
print("Import, malformed firmware and interrupted WAV finalization verified")
