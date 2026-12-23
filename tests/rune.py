"""Exercise the packaged Rune/Blood protocol without audio, MIDI or network access."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


def action(op, text="", id=0, value=0):
    return dict(op=op, text=text, id=id, value=value)


with tempfile.TemporaryDirectory() as home:
    root = Path(home)
    (root / "Hub").mkdir()
    (root / "Hub/catalog.json").write_text('{"firmwares":[]}')
    (root / "Interface.json").write_text('{"starterOffered":true}')
    env = dict(os.environ, FM1_HOME=home, FM1_RUNE_SILENT="1",
               FM1_NO_AU_INSTALL="1", FM1_NO_UPDATE_CHECK="1")
    with subprocess.Popen([sys.argv[1], "--rune-engine"], env=env,
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE) as engine:
        def exchange(*actions):
            engine.stdin.write((json.dumps(actions) + "\n").encode())
            engine.stdin.flush()
            data = json.loads(engine.stdout.readline())
            assert not data.get("error"), data
            if data.get("frame"):
                rgb = engine.stdout.read(240 * 240 * 3)
                assert len(rgb) == 240 * 240 * 3
                assert len(data["leds"]) == 82
            return data

        assert exchange()["entries"] == []
        result = exchange(action("import", str(Path(sys.argv[2]).resolve())))
        assert result["entries"][0]["key"] == result["selected"]
        for _ in range(500):
            if exchange().get("frame"):
                break
            time.sleep(0.01)
        else:
            raise AssertionError("No LCD frame from Blood")
        exchange(action("input", "12", 0, 1))
        exchange(action("input", "12", 0, 0))
        assert exchange(action("eject"))["clear"]
        engine.stdin.close()
        assert engine.wait(timeout=10) == 0
print("Rune engine import, LCD, controls and eject passed")
