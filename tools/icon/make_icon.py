"""Draws Woodshed's app icon and writes every size the installers need.

A piece of fretboard in the app's own colours, with the note to play marked in the accent red.
Run: python3 -I tools/icon/make_icon.py crates/woodshed-app/assets/icon   (needs Pillow)
"""
import sys
from pathlib import Path
from PIL import Image, ImageDraw, ImageFilter

S = 4096  # drawn at 4x, then scaled down
BG_TOP, BG_BOTTOM = (0x2a, 0x24, 0x20), (0x16, 0x13, 0x11)
WOOD, WOOD_SIDE = (0x3d, 0x24, 0x16), (0x5b, 0x3a, 0x24)
BONE, FRET, ACCENT = (0xef, 0xe3, 0xcd), (0xb8, 0xab, 0x9b), (0xe0, 0x4a, 0x3f)


def k(v):
    return int(v * S / 1024)


def draw():
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    # the tile: Apple's grid (824 of 1024), a soft shadow under it
    shadow = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    ImageDraw.Draw(shadow).rounded_rectangle([k(100), k(118), k(924), k(942)], k(185), fill=(0, 0, 0, 110))
    img.alpha_composite(shadow.filter(ImageFilter.GaussianBlur(k(18))))
    grad = Image.new("RGBA", (S, S))
    gd = ImageDraw.Draw(grad)
    for y in range(S):
        t = y / S
        gd.line([(0, y), (S, y)], fill=tuple(int(a + (b - a) * t) for a, b in zip(BG_TOP, BG_BOTTOM)) + (255,))
    mask = Image.new("L", (S, S), 0)
    ImageDraw.Draw(mask).rounded_rectangle([k(100), k(100), k(924), k(924)], k(185), fill=255)
    img.paste(grad, (0, 0), mask)
    d = ImageDraw.Draw(img)
    # the neck, the way the app draws it: binding, wood, frets that close up toward the body
    top, bot = k(318), k(706)
    d.rectangle([k(100), top - k(14), k(924), bot + k(14)], fill=WOOD_SIDE)
    d.rectangle([k(100), top, k(924), bot], fill=WOOD)
    # clip the neck to the tile
    neck = img.copy()
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    img.alpha_composite(shadow.filter(ImageFilter.GaussianBlur(k(18))))
    img.paste(grad, (0, 0), mask)
    nm = Image.new("L", (S, S), 0)
    ImageDraw.Draw(nm).rectangle([0, top - k(14), S, bot + k(14)], fill=255)
    nm = Image.composite(nm, Image.new("L", (S, S), 0), mask)
    img.paste(neck, (0, 0), nm)
    d = ImageDraw.Draw(img)
    for x in (k(250), k(520), k(760)):
        d.rectangle([x - k(9), top, x + k(9), bot], fill=FRET)
    for i in range(6):
        y = top + k(34) + i * (bot - top - k(68)) / 5
        w = k(5 + i * 1.6)
        d.rectangle([k(100), y - w / 2, k(924), y + w / 2], fill=BONE + (230,))
    # the note to play, and its ring
    cx, cy, r = k(640), top + k(34) + 2 * (bot - top - k(68)) / 5, k(86)
    d.ellipse([cx - r - k(16), cy - r - k(16), cx + r + k(16), cy + r + k(16)], fill=(0x16, 0x13, 0x11, 255))
    d.ellipse([cx - r, cy - r, cx + r, cy + r], fill=ACCENT)
    r2 = k(58)
    cx2, cy2 = k(385), top + k(34) + 4 * (bot - top - k(68)) / 5
    d.ellipse([cx2 - r2 - k(10), cy2 - r2 - k(10), cx2 + r2 + k(10), cy2 + r2 + k(10)], fill=BONE)
    d.ellipse([cx2 - r2 + k(10), cy2 - r2 + k(10), cx2 + r2 - k(10), cy2 + r2 - k(10)], fill=WOOD)
    return img.resize((1024, 1024), Image.LANCZOS)


def main(out):
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    big = draw()
    big.save(out / "icon.png")
    for n in (32, 64, 128, 256, 512):
        big.resize((n, n), Image.LANCZOS).save(out / f"{n}x{n}.png")
    big.save(out / "icon.ico", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
    big.save(out / "icon.icns")


if __name__ == "__main__":
    main(sys.argv[1])
