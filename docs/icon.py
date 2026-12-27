"""Draws RustyMix's icons: `python3 docs/icon.py` (needs Pillow).

`icon.ico` and `icon.png` are the tile for the program, `tray-dark.ico` and `tray-light.ico` the bare faders for a dark and a light
taskbar. Small sizes are drawn on whole pixels, so that the thin lines stay sharp.
"""
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw

HERE = Path(__file__).parent
FINE = 16  # how much larger things are drawn before they are made small
# where each handle stands, on a grid of 16, and whether it has the colour
FADERS = [(3, 10.5, False), (8, 5, True), (13, 8.5, False)]
WHITE, BLACK = (255, 255, 255), (27, 27, 27)
ORANGE, DEEP_ORANGE = (255, 144, 104), (196, 67, 26)


def bars(size, left, top, mark, stroke):
    """The rounded bars of the faders in a mark of `mark` pixels: x, y, width, height, kind."""
    u = mark / 16
    wide, high, line, gap, step = 4.2 * u, 2.4 * u, stroke * u, 0.25 * u, 5 * u
    first, start, end = left + 3 * u, top + (1.8 - stroke / 2) * u, top + (14.2 + stroke / 2) * u
    whole = size < 64
    if whole:
        line, high, gap, step = max(1, round(line)), max(2, round(high)), max(1, round(gap)), round(step)
        wide = round(wide)
        wide += (wide - line) % 2
        first = round(first - wide / 2) + wide / 2
        start, end = round(start), round(end)
    for i, (_, y, colour) in enumerate(FADERS):
        x, y = first + i * step, top + y * u - high / 2
        y = round(y) if whole else y
        yield x - line / 2, start, line, y - gap - start, "above"
        yield x - line / 2, y + high + gap, line, end - y - high - gap, "below"
        yield x - wide / 2, y, wide, high, "colour" if colour else "handle"


def shape(size, box, radius):
    x, y, w, h = (v * FINE for v in box)
    mask = Image.new("L", (size * FINE, size * FINE))
    ImageDraw.Draw(mask).rounded_rectangle((round(x), round(y), round(x + w) - 1, round(y + h) - 1), radius * FINE, fill=255)
    return mask.resize((size, size), Image.BOX)


def faders(picture, left, top, mark, stroke, ink, colour):
    size = picture.width
    for x, y, w, h, kind in bars(size, left, top, mark, stroke):
        mask = shape(size, (x, y, w, h), min(w, h) / 2)
        if kind == "above":
            mask = mask.point(lambda v: v // 2)
        layer = Image.new("RGBA", picture.size, (colour if kind == "colour" else ink) + (0,))
        layer.putalpha(mask)
        picture = Image.alpha_composite(picture, layer)
    return picture


def tray(size, ink, colour):
    return faders(Image.new("RGBA", (size, size), ink + (0,)), 0, 0, size, 1.3, ink, colour)


def tile(size):
    radius = size * 0.23
    outer = shape(size, (0, 0, size, size), radius)
    rim = max(1, size / 220)
    inner = shape(size, (rim, rim, size - 2 * rim, size - 2 * rim), radius - rim)
    picture = Image.new("RGBA", (size, size))
    for y in range(size):
        t = y / (size - 1)
        picture.paste(tuple(round(a + (b - a) * t) for a, b in zip((52, 52, 58), (34, 34, 38))) + (255,), (0, y, size, y + 1))
    edge = Image.new("RGBA", picture.size, WHITE + (0,))
    edge.putalpha(ImageChops.subtract(outer, inner).point(lambda v: round(v * 0.16)))
    picture = Image.alpha_composite(picture, edge)
    mark = round(size * (0.6 if size > 40 else 0.68 if size > 20 else 0.8))
    picture = faders(picture, (size - mark) / 2, (size - mark) / 2, mark, 1.15 if size > 64 else 1.3, WHITE, ORANGE)
    picture.putalpha(ImageChops.multiply(picture.getchannel("A"), outer))
    return picture


def save(name, pictures):
    pictures[0].save(HERE / name, append_images=pictures[1:], sizes=[p.size for p in pictures])


if __name__ == "__main__":
    save("icon.ico", [tile(s) for s in (256, 128, 64, 48, 40, 32, 24, 20, 16)])
    tile(256).save(HERE / "icon.png")
    small = (64, 48, 40, 32, 28, 24, 20, 16)
    save("tray-dark.ico", [tray(s, WHITE, ORANGE) for s in small])
    save("tray-light.ico", [tray(s, BLACK, DEEP_ORANGE) for s in small])
