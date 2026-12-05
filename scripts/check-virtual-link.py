"""Verify the timed stock Link receiver, using its virtual USB and LCD output."""
import math
from pathlib import Path
import re

log = Path("trace.log").read_text()
sent = [int(value) for value in re.findall(r"\[\s*(\d+) ms\] usb out: f0 7d 56 4c 02 ", log)]
acked = [int(value) for value in re.findall(r"\[\s*(\d+) ms\] usb in:\s+f0 7d 56 4c 03 f7", log)]
assert len(sent) == len(acked) and len(sent) > 100, (len(sent), len(acked))
samples = [ack - send for send, ack in zip(sent, acked)]
assert all(delay > 0 for delay in samples), samples
assert all(ack < following for ack, following in zip(acked, sent[1:])), "Packets overlapped"
header, geometry, depth, rgb = Path("work/lcd.ppm").read_bytes().split(b"\n", 3)
assert (header, geometry, depth, len(rgb)) == (b"P6", b"240 240", b"255", 240 * 240 * 3)
wrong = 0
for i in range(240 * 240):
    y, x = divmod(i, 240)
    p = i * 73 % 65536 if 82 <= y < 108 and 20 <= x < 180 and (x + 2 * y) % 13 < 10 else 0
    r, g, b = rgb[i * 3 : i * 3 + 3]
    wrong += (r >> 3, g >> 2, b >> 3) != (p >> 11, (p >> 5) & 63, p & 31)
assert wrong == 0, wrong
samples.sort()
p95 = samples[math.ceil(len(samples) * 0.95) - 1]
print(f"Stock Link {len(acked)}/{len(sent)} ACKs, first {acked[0]-sent[0]} ms, "
      f"p50 {samples[len(samples)//2]} ms, p95 {p95} ms, worst {samples[-1]} ms, {wrong} wrong pixels")
