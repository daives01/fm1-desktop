import sys
from PIL import Image, ImageDraw, ImageFilter, ImageFont

raw = Image.open(sys.argv[1]).convert("RGBA")
assets = sys.argv[2]
s = raw.size[0] / 2000


def R(x0, y0, x1, y1):
    return tuple(int(round(v * s)) for v in (x0, y0, x1, y1))


GLYPHS = {
    "F": ["11111", "10000", "10000", "11110", "10000", "10000", "10000"],
    "M": ["10001", "11011", "10101", "10101", "10001", "10001", "10001"],
    "1": ["00100", "01100", "00100", "00100", "00100", "00100", "01110"],
}
INK, GLASS = (120, 255, 150), (8, 14, 10)

device = raw.copy()
mark = R(762, 686, 904, 728)
device.paste(device.crop((mark[2] + 4, mark[1], 2 * mark[2] + 4 - mark[0], mark[3])), (mark[0], mark[1]))

x0, y0, x1, y1 = R(698, 367, 970, 638)
n = 24
screen = Image.new("RGB", (n, n), GLASS)
draw = ImageDraw.Draw(screen)
left, top = (n - 17) // 2, (n - 7) // 2
for i, ch in enumerate("FM1"):
    for r, row in enumerate(GLYPHS[ch]):
        for c, bit in enumerate(row):
            if bit == "1":
                draw.point((left + i * 6 + c, top + r), fill=INK)
sharp = screen.resize((x1 - x0, y1 - y0), Image.NEAREST)
device.paste(Image.blend(sharp.filter(ImageFilter.GaussianBlur(10)), sharp, 0.75), (x0, y0))

body = R(333, 292, 1667, 1088)
mask = Image.new("L", device.size, 0)
ImageDraw.Draw(mask).rounded_rectangle(body, int(48 * s), fill=255)
device.putalpha(mask)
device = device.crop(body)


def place(canvas, width, x, y):
    part = device.resize((width, int(device.height * width / device.width)), Image.LANCZOS)
    shadow = Image.new("RGBA", canvas.size, (0, 0, 0, 0))
    inset = width // 60
    ImageDraw.Draw(shadow).rounded_rectangle(
        (x + inset, y + part.height // 10, x + width - inset, y + part.height + width // 44),
        width // 19,
        fill=(0, 0, 0, 150),
    )
    canvas.alpha_composite(shadow.filter(ImageFilter.GaussianBlur(width // 53)))
    canvas.alpha_composite(part, (x, y))
    return part.height


icon = Image.new("RGBA", (1024, 1024), (0, 0, 0, 0))
height = int(device.height * 960 / device.width)
place(icon, 960, 32, (1024 - height) // 2 - 12)
icon.save(f"{assets}/icon.png")

preview = Image.new("RGBA", (1280, 640), (22, 22, 26, 255))
place(preview, 620, 70, (640 - int(device.height * 620 / device.width)) // 2 - 6)
draw = ImageDraw.Draw(preview)
font = "/System/Library/Fonts/SFNS.ttf"
title = ImageFont.truetype(font, 76)
title.set_variation_by_name("Bold")
body_font = ImageFont.truetype(font, 30)
draw.text((750, 210), "FM-1 Desktop", font=title, fill=(245, 245, 247))
for i, line in enumerate(["Run FM-1 firmware on your Mac.", "Mirror it to the device.", "Play it in your DAW."]):
    draw.text((754, 320 + i * 44), line, font=body_font, fill=(160, 164, 172))
preview.convert("RGB").save(f"{assets}/social-preview.png")
