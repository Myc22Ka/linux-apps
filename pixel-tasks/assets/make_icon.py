"""Draws icon.png: a pixel monitor with a bar graph."""
import cairo
from pathlib import Path
ROWS = ["................", ".oooooooooooooo.", ".ovvvvvvvvvvvvo.", ".ovddddddddddvo.", ".ovdddddddaddvo.", ".ovdddddddaddvo.", ".ovdddaddaaddvo.", ".ovdddaddaaadvo.", ".ovdaaadaaaadvo.", ".ovdaaaaaaaadvo.", ".ovvvvvvvvvvvvo.", ".oooooooooooooo.", "......ovvo......", "....oovvvvoo....", "....oooooooo....", "................"]
RGB = {"o": 0x07071A, "v": 0xBD94D1, "d": 0x241C47, "a": 0xFFBE5C}
s = cairo.ImageSurface(cairo.FORMAT_ARGB32, 256, 256); c = cairo.Context(s); c.set_antialias(cairo.ANTIALIAS_NONE)
for y, r in enumerate(ROWS):
    for x, k in enumerate(r):
        if k in RGB: c.set_source_rgb(*((RGB[k] >> n & 255) / 255 for n in (16, 8, 0))); c.rectangle(x * 16, y * 16, 16, 16); c.fill()
s.write_to_png(str(Path(__file__).with_name("icon.png")))
