"""Check a timed emulator run of the Link frames receiver against the host's schedule."""
from pathlib import Path
import re
import statistics
import struct
import sys

run = Path(sys.argv[1])
log = (run / "trace.log").read_text()
line = r"\[\s*(\d+) ms\] usb {}:\s+f0 7d 56 4c {} ([\da-f]{{2}}) ([\da-f]{{2}})"
sent = [(int(t), int(a, 16) << 7 | int(b, 16)) for t, a, b in re.findall(line.format("out", "0a"), log)]
acks = re.findall(line.format("in", "0b") + r" ([\da-f]{2})", log)
shown = [(int(t), int(a, 16) << 7 | int(b, 16)) for t, a, b in re.findall(line.format("in", "0d"), log)]
assert sent and len(acks) == len(sent), (len(sent), len(acks))
refused = [a for a in acks if a[3] != "00"]
assert not refused, refused

header, geometry, depth, rgb = (run / "work/lcd.ppm").read_bytes().split(b"\n", 3)
expected = (run / "expected.rgb565").read_bytes()
assert (header, geometry, depth, len(rgb)) == (b"P6", b"240 240", b"255", 172800)
lcd = ((r >> 3) << 11 | (g >> 2) << 5 | b >> 3 for r, g, b in zip(rgb[::3], rgb[1::3], rgb[2::3]))
wrong = sum(a != e for a, (e,) in zip(lcd, struct.iter_unpack("<H", expected)))
assert wrong == 0, f"{wrong} wrong pixels"

marks = [int(t) for t in (run / "frames.txt").read_text().split()]
latencies = []
for mark in marks:
    last = max(seq for t, seq in sent if t == mark)
    latencies.append(next(t for t, seq in shown if t >= mark and seq >= last) - mark)
wire = sum(len(m.split()) for m in re.findall(r"usb out: (f0 7d 56 4c 0a[^\n]*)", log))
print(f"{len(sent)} updates acknowledged, LCD exact. Test card {latencies[0]} ms; "
      f"next frames median {statistics.median(latencies[1:])} ms, worst {max(latencies[1:])} ms; {wire} bytes")

counters = [
    [int("".join(f"{int(d, 16):07b}" for d in digits[i:i + 5]), 2) for i in range(0, 50, 5)]
    for digits in (m.split() for m in re.findall(r"usb in:\s+f0 7d 56 4c 0e ((?:[\da-f]{2} ){50})f7", log))
]
if len(counters) == 2:
    presents, windows, transfers, pixels, updates, size, held, present_us, decode_us, clock = (
        b - a for a, b in zip(*counters))
    print(f"Receiver: {presents} presents of {present_us / presents / 1000:.1f} ms ({windows / presents:.0f} windows, "
          f"{transfers / presents:.0f} transfers, {pixels / presents:.0f} px), {updates} updates decoded in "
          f"{decode_us / 1000:.0f} ms, USB held {held / 10:.0f} ms, over {clock} ms")
