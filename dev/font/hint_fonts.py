#!/usr/bin/env python3
"""hint_fonts.py <folder with Selawik> <app/assets/fonts> [stem mode]

Adds hinting, so horizontal strokes land on whole pixels and small text is sharp. Relapse Mono
is changed in place (run make_font.py first). Selawik becomes "Relapse Sans": its licence keeps
the name Selawik for unchanged copies. Needs fonttools and ttfautohint-py.
"""
import io, sys
from fontTools.ttLib import TTFont
from ttfautohint import ttfautohint

source, out = sys.argv[1], sys.argv[2]
mode = {"quantized": 0, "strong": 1, "natural": -1}[sys.argv[3] if len(sys.argv) > 3 else "strong"]


def hint(font, path):
    raw = io.BytesIO()
    font.save(raw)
    data = ttfautohint(in_buffer=raw.getvalue(), gray_stem_width_mode=mode, gdi_cleartype_stem_width_mode=mode,
                       dw_cleartype_stem_width_mode=mode, hinting_range_max=24, hinting_limit=60, no_info=True)
    open(path, "wb").write(data)


# The minimap's letters are 2 pixels high: hinting turns those into blocks, so it gets a copy without.
font = TTFont(f"{out}/RelapseMono-Bold.ttf")
for index, text in {1: "Relapse Mono Tiny", 2: "Regular", 3: "RelapseMonoTiny", 4: "Relapse Mono Tiny", 6: "RelapseMonoTiny"}.items():
    font["name"].setName(text, index, 3, 1, 0x409)
font["OS/2"].usWeightClass, font["OS/2"].fsSelection, font["head"].macStyle = 400, 0x40, 0
font.save(f"{out}/RelapseMonoTiny.ttf")

for style in ("Regular", "Italic", "Bold", "BoldItalic"):
    path = f"{out}/RelapseMono-{style}.ttf"
    hint(TTFont(path), path)

for file, style, weight in (("selawk", "Regular", 400), ("selawksb", "SemiBold", 600), ("selawkb", "Bold", 700)):
    font = TTFont(f"{source}/{file}.ttf")
    names = font["name"]
    names.names = [record for record in names.names if record.nameID in (0, 13, 14)]
    family = "Relapse Sans"
    ribbi = style in ("Regular", "Bold")
    for index, text in {1: family if ribbi else f"{family} {style}", 2: style if ribbi else "Regular", 3: f"RelapseSans-{style}",
                        4: f"{family} {style}", 5: "Version 1.0", 6: f"RelapseSans-{style}", 10: "Selawik with hinting", 16: family, 17: style}.items():
        names.setName(text, index, 3, 1, 0x409)
    font["OS/2"].usWeightClass = weight
    if "DSIG" in font:
        del font["DSIG"]
    hint(font, f"{out}/RelapseSans-{style}.ttf")
