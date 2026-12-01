"""Pre-renders the two-colour Quartz Phase mark PNGs used inside the UI.

GPUI's `svg()` tints a whole SVG with one colour and `img()` rasterizes SVGs at their intrinsic
24 px size, so the duo mark ships as PNGs drawn at twice the largest logical size it is shown at.
Geometry matches `crates/quartz/src/tray_mark.rs` and `docs/design/redesign/src/quartz/brand.tsx`;
colours match `crates/quartz/assets/quartz-mark-duo-{light,dark}.svg`.

Usage: python3 scripts/brand-marks.py   (needs Pillow)
"""

import math
import pathlib

from PIL import Image

GRID = 24.0
CENTER = 12.0
RADIUS = 7.5
OFFSET = RADIUS * math.sqrt(0.5) / 2
LOWER_LEFT = (CENTER - OFFSET, CENTER + OFFSET)
UPPER_RIGHT = (CENTER + OFFSET, CENTER - OFFSET)
SUPERSAMPLE = 16

# (ink for the lower-left crescent, amethyst for the upper-right crescent) per theme.
THEMES = {
    "light": ((0x0E, 0x10, 0x14), (0x7A, 0x5C, 0xFA)),
    "dark": ((0xFF, 0xFF, 0xFF), (0xB4, 0xA2, 0xFF)),
}
# name: (pixel side at 2x, optical channel width `g` from brand.tsx `opticalGap`)
SIZES = {"small": (32, 1.8), "display": (96, 0.8)}

OUT = pathlib.Path(__file__).resolve().parent.parent / "crates/quartz-ui/assets/brand"


def render(side: int, gap: float, ink, accent) -> Image.Image:
    cut = RADIUS + gap / 2
    step = GRID / side
    image = Image.new("RGBA", (side, side))
    for py in range(side):
        for px in range(side):
            hits = [0, 0]
            for sy in range(SUPERSAMPLE):
                y = (py + (sy + 0.5) / SUPERSAMPLE) * step
                for sx in range(SUPERSAMPLE):
                    x = (px + (sx + 0.5) / SUPERSAMPLE) * step
                    d1 = math.dist((x, y), LOWER_LEFT)
                    d2 = math.dist((x, y), UPPER_RIGHT)
                    if d1 <= RADIUS and d2 > cut:
                        hits[0] += 1
                    elif d2 <= RADIUS and d1 > cut:
                        hits[1] += 1
            covered = hits[0] + hits[1]
            if covered:
                rgb = tuple(
                    round((a * hits[0] + b * hits[1]) / covered) for a, b in zip(ink, accent)
                )
                alpha = round(covered * 255 / SUPERSAMPLE**2)
                image.putpixel((px, py), (*rgb, alpha))
    return image


for theme, (ink, accent) in THEMES.items():
    for name, (side, gap) in SIZES.items():
        render(side, gap, ink, accent).save(OUT / f"QuartzMark-{name}-{theme}.png", optimize=True)
