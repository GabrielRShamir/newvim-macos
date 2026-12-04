#!/usr/bin/env python3
"""Build the NewVim app icon from the concept art in docs/design/brand/concepts/.

Light (default) appearance: Cream. Dark appearance: Graphite.
Each concept sits on a flat backdrop (the graphite one also has a label), so the body is cut out
with a hand-measured box, clipped to a rounded rect, and fitted to the macOS icon grid:
an 824px body centred on a transparent 1024 canvas.
Writes brand/app-icon-1024.png, brand/app-icon-dark-1024.png and brand/AppIcon.icns (light only;
.icns has no appearance variants, see docs/design/README.md "Shipping flow").
Run: uv run --with pillow python scripts/make_app_icon.py
"""
import subprocess
import tempfile
from pathlib import Path
from PIL import Image, ImageDraw

BRAND = Path(__file__).resolve().parent.parent / "docs/design/brand"
CANVAS, BODY, RADIUS = 1024, 824, 0.22  # radius as a fraction of the body, macOS-like squircle

# output: (concept file, body box in source pixels). shortcut: boxes are hand-measured; re-measure
# if a concept image is replaced.
ICONS = {
    "app-icon-1024.png": ("concepts/icon-cream.png", (122, 116, 1132, 1128)),
    "app-icon-dark-1024.png": ("concepts/icon-graphite.png", (146, 118, 1108, 1058)),
}


def build(src_name, box):
    src = Image.open(BRAND / src_name).convert("RGBA")
    assert src.size == (1254, 1254), f"{src_name} changed size {src.size}; re-measure its box"
    body = src.crop(box).resize((BODY, BODY), Image.LANCZOS)
    mask = Image.new("L", (BODY, BODY), 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, BODY - 1, BODY - 1), round(BODY * RADIUS), fill=255)
    body.putalpha(mask)
    icon = Image.new("RGBA", (CANVAS, CANVAS), (0, 0, 0, 0))
    icon.paste(body, ((CANVAS - BODY) // 2,) * 2, body)
    return icon


icons = {out: build(*spec) for out, spec in ICONS.items()}
for out, icon in icons.items():
    icon.save(BRAND / out)

light = icons["app-icon-1024.png"]
with tempfile.TemporaryDirectory() as tmp:
    iconset = Path(tmp) / "AppIcon.iconset"
    iconset.mkdir()
    for s in (16, 32, 128, 256, 512):
        light.resize((s, s), Image.LANCZOS).save(iconset / f"icon_{s}x{s}.png")
        light.resize((s * 2, s * 2), Image.LANCZOS).save(iconset / f"icon_{s}x{s}@2x.png")
    subprocess.run(["iconutil", "-c", "icns", iconset, "-o", BRAND / "AppIcon.icns"], check=True)
print("wrote", ", ".join(icons), "and AppIcon.icns in", BRAND)
