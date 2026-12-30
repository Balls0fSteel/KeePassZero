"""Make packaging/windows/KeePassZero.ico and setup-side.bmp, the picture on the last page of the
setup program, from the Mac app icon (needs Pillow).

The small sizes are bitmaps and 256 is a PNG, as Windows' own icons are.
"""
import io
import struct
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[2]
SET = ROOT / "apple/App-macOS/Assets.xcassets/AppIcon.appiconset"
OUT = ROOT / "packaging/windows/KeePassZero.ico"
# 20, 24, 40 and 64 are what 125 to 200 % scaling asks for.
SIZES = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]


def picture_of(size):
    """The tile without the wide margin of Mac icons, which Windows icons do not have."""
    whole = Image.open(SET / "Vault-512x512-2x.png").convert("RGBA")
    solid = whole.getchannel("A").point(lambda a: 255 if a > 200 else 0)
    return whole.crop(solid.getbbox()).resize((size, size), Image.LANCZOS)


def small_tile(size):
    """Draw on a 16-unit grid. Give the zero the space of the dial ticks at small sizes."""
    scale = 32
    side = 16 * scale
    tile = Image.new("RGBA", (side, side))

    def face(x, y, width, height, radius, top, bottom):
        w, h = width * scale, height * scale
        mask = Image.new("L", (w, h))
        ImageDraw.Draw(mask).rounded_rectangle((0, 0, w - 1, h - 1), radius * scale, fill=255)
        gradient = Image.new("RGB", (1, 2))
        gradient.putdata([top, bottom])
        tile.paste(gradient.resize((w, h), Image.Resampling.BILINEAR), (x * scale, y * scale), mask)

    face(0, 0, 16, 16, 4, (17, 127, 145), (7, 27, 54))
    face(3, 2, 10, 12, 5, (255, 255, 255), (112, 255, 221))
    face(5, 4, 6, 8, 3, (5, 30, 55), (10, 50, 72))
    draw = ImageDraw.Draw(tile)
    mint = "#8fffe1"
    draw.ellipse((200, 176, 311, 287), fill=mint)
    draw.polygon([(236, 256), (275, 256), (295, 335), (216, 335)], fill=mint)
    return tile.resize((size, size), Image.Resampling.LANCZOS)


def entry(size):
    picture = small_tile(size) if size <= 48 else picture_of(size)
    if size == 256:
        data = io.BytesIO()
        picture.save(data, "PNG", optimize=True)
        return data.getvalue()
    # BITMAPINFOHEADER with twice the height, bottom-up BGRA, then an empty 1-bit mask.
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    pixels = picture.transpose(Image.FLIP_TOP_BOTTOM).tobytes("raw", "BGRA")
    return header + pixels + bytes((size + 31) // 32 * 4 * size)


entries = [entry(s) for s in SIZES]
offset = 6 + 16 * len(entries)
table = b""
for size, data in zip(SIZES, entries):
    table += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(data), offset)
    offset += len(data)
OUT.write_bytes(struct.pack("<HHH", 0, 1, len(entries)) + table + b"".join(entries))
print(f"{OUT.name}: {offset} bytes, {SIZES}")

# Twice the 164 x 314 of the page, which shrinks it to fit; the dark colours are the icon's.
side = Image.new("RGB", (1, 628))
top, bottom = (10, 74, 84), (6, 26, 46)
for y in range(628):
    side.putpixel((0, y), tuple(a + (b - a) * y // 627 for a, b in zip(top, bottom)))
side = side.resize((328, 628))
tile = picture_of(168)
side.paste(tile, (80, 96), tile)
side = side.quantize(128, dither=Image.Dither.NONE)
side.save(OUT.with_name("setup-side.bmp"), "BMP")
