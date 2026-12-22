"""Decode headless FM-1 outputs independently of the application."""

import json
import struct
import subprocess
import zlib


def paeth(a, b, c):
    p = a + b - c
    da, db, dc = abs(p - a), abs(p - b), abs(p - c)
    if da <= db and da <= dc:
        return a
    return b if db <= dc else c


def lcd_pixels(path):
    """Decode the emulator's 8-bit RGB PNG, independent of filtering and compression."""
    png = path.read_bytes()
    assert png[:8] == b"\x89PNG\r\n\x1a\n", path
    pos = 8
    data = bytearray()
    while True:
        assert pos + 12 <= len(png), path
        length, tag = struct.unpack_from(">I4s", png, pos)
        end = pos + 8 + length
        assert end + 4 <= len(png), path
        assert zlib.crc32(png[pos + 4:end]) == struct.unpack_from(">I", png, end)[0], (path, tag)
        if pos == 8:
            assert tag == b"IHDR" and struct.unpack(">IIBBBBB", png[pos + 8:end]) == (240, 240, 8, 2, 0, 0, 0)
        elif tag == b"IDAT":
            data.extend(png[pos + 8:end])
        elif tag == b"IEND":
            assert not length and end + 4 == len(png), path
            break
        pos = end + 4
    row = 240 * 3
    decoder = zlib.decompressobj()
    raw = decoder.decompress(data, 240 * (row + 1) + 1)
    assert decoder.eof and not decoder.unused_data and len(raw) == 240 * (row + 1), path
    pixels = bytearray()
    previous = bytes(row)
    for start in range(0, len(raw), row + 1):
        mode = raw[start]
        assert mode in range(5), (path, mode)
        line = bytearray(raw[start + 1:start + 1 + row])
        if mode:
            for i, value in enumerate(line):
                left = line[i - 3] if i >= 3 else 0
                above = previous[i]
                if mode == 1:
                    predict = left
                elif mode == 2:
                    predict = above
                elif mode == 3:
                    predict = (left + above) // 2
                else:
                    predict = paeth(left, above, previous[i - 3] if i >= 3 else 0)
                line[i] = (value + predict) & 255
        pixels.extend(line)
        previous = line
    return pixels


def run(binary, *args, succeeds=True):
    result = subprocess.run([binary, *args], capture_output=True, text=True, timeout=300)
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
