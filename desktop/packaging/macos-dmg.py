"""Artwork and Finder layout for the Sputnik disk image."""

import math
from pathlib import Path
import sys

from PIL import Image, ImageDraw, ImageFont

DESKTOP = Path(__file__).resolve().parents[1]
FONTS = DESKTOP / "assets" / "fonts"
WIDTH, HEIGHT = 660, 350
APP_CENTER = (166, 196)
APPLICATIONS_CENTER = (494, 196)


def background(path):
    scale = 2
    image = Image.new("RGB", (WIDTH * scale, HEIGHT * scale))
    draw = ImageDraw.Draw(image)
    for y in range(image.height):
        t = y / (image.height - 1)
        color = tuple(round(top + (bottom - top) * t)
                      for top, bottom in zip((249, 250, 255), (219, 228, 249)))
        draw.line((0, y, image.width, y), fill=color)

    def xy(*coords):
        return tuple(round(value * scale) for value in coords)

    for x, y, radius in [(48, 23, 88), (629, 49, 66), (650, 348, 120), (24, 344, 78)]:
        draw.ellipse(xy(x - radius, y - radius, x + radius, y + radius),
                     outline="#d1dcf3", width=scale)
        angle = math.radians(35 if x < WIDTH / 2 else 145)
        dot_x, dot_y = x + radius * math.cos(angle), y + radius * math.sin(angle)
        draw.ellipse(xy(dot_x - 2, dot_y - 2, dot_x + 2, dot_y + 2), fill="#a3b7e0")

    draw.rounded_rectangle(xy(59, 117, 601, 283), radius=25 * scale,
                           fill="#f3f6fe", outline="#ffffff", width=2 * scale)
    draw.rounded_rectangle(xy(305, 171, 355, 221), radius=25 * scale, fill="#e1e9fa")
    draw.line(xy(318, 196, 342, 196), fill="#4263a6", width=3 * scale)
    draw.line(xy(334, 188, 342, 196, 334, 204), fill="#4263a6", width=3 * scale,
              joint="curve")

    def label(y, text, file, size, color):
        font = ImageFont.truetype(FONTS / file, size * scale)
        draw.text(xy(WIDTH / 2, y), text, font=font, anchor="mm", fill=color)

    label(52, "Sputnik", "Lexend-SemiBold.ttf", 33, "#1c2946")
    label(87, "Przeciągnij Sputnika do folderu Aplikacje",
          "InterDisplay-Medium.ttf", 15, "#3d5075")
    # Finder uses the native app and Applications icons over this background.
    image.save(path.with_stem(f"{path.stem}@2x"))
    image.resize((WIDTH, HEIGHT), Image.Resampling.LANCZOS).save(path)


def app_icon(path):
    size = 1024
    mark = Image.open(DESKTOP.parent / "mobile" / "assets" / "mark.png").convert("RGBA")
    mark.thumbnail((740, 740), Image.Resampling.LANCZOS)
    mask = Image.new("L", (size, size))
    inset = 64
    ImageDraw.Draw(mask).rounded_rectangle((inset, inset, size - inset, size - inset),
                                          radius=201, fill=255)
    icon = Image.new("RGBA", (size, size), "#4263a6")
    icon.putalpha(mask)
    icon.alpha_composite(mark, ((size - mark.width) // 2, (size - mark.height) // 2))
    icon.save(path)


def build(app, output, artwork):
    from dmgbuild import build_dmg

    background(artwork)
    build_dmg(str(output), "Sputnik", settings={
        "format": "UDZO",
        "files": [str(app)],
        "symlinks": {"Applications": "/Applications"},
        "hide_extensions": [app.name],
        "background": str(artwork),
        "window_rect": ((120, 120), (WIDTH, HEIGHT)),
        "icon_size": 96,
        "text_size": 14,
        "icon_locations": {app.name: APP_CENTER, "Applications": APPLICATIONS_CENTER},
    })


if __name__ == "__main__":
    command, *args = sys.argv[1:]
    if command == "icon":
        app_icon(Path(args[0]))
    elif command == "build":
        build(*map(Path, args))
    else:
        sys.exit(f"Unknown packaging command: {command}")
