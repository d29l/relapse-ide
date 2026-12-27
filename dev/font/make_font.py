#!/usr/bin/env python3
"""make_font.py <Inconsolata variable .ttf> <app/assets/fonts>

Makes the minimap's font: Inconsolata's bold, at the width of common code fonts. It has no
hinting on purpose: that turns letters of 2 pixels into blocks. Needs fonttools.
"""
import sys
from fontTools.pens.recordingPen import DecomposingRecordingPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

source, out = sys.argv[1:3]
font = instantiateVariableFont(TTFont(source), {"wdth": 109, "wght": 700}, inplace=False)
glyphs, advance = font.getGlyphSet(), round(0.55 * font["head"].unitsPerEm)
drawn = {}
for name in font.getGlyphOrder():
    width = font["hmtx"][name][0]
    pen, record = TTGlyphPen(None), DecomposingRecordingPen(glyphs)
    glyphs[name].draw(record)
    record.replay(TransformPen(pen, (1, 0, 0, 1, (advance - width) / 2 if width else 0, 0)))
    drawn[name] = pen.glyph(), advance if width else 0
for name, (glyph, width) in drawn.items():
    font["glyf"][name] = glyph
    glyph.recalcBounds(font["glyf"])
    font["hmtx"][name] = width, getattr(glyph, "xMin", 0) or 0
for table in ("DSIG", "GPOS", "gvar", "HVAR", "MVAR", "STAT", "avar", "fvar", "fpgm", "prep", "cvt "):
    if table in font:
        del font[table]
names = font["name"]
names.names = [record for record in names.names if record.nameID in (0, 13, 14)]
for index, text in {1: "Relapse Mono Tiny", 2: "Regular", 3: "RelapseMonoTiny", 4: "Relapse Mono Tiny", 5: "Version 1.0",
                    6: "RelapseMonoTiny", 10: "Inconsolata, resized to the width of common code fonts"}.items():
    names.setName(text, index, 3, 1, 0x409)
font["OS/2"].usWeightClass, font["OS/2"].usWidthClass, font["OS/2"].fsSelection = 400, 5, 0x40
font["head"].macStyle = 0
font["OS/2"].xAvgCharWidth = font["hhea"].advanceWidthMax = advance
font["post"].isFixedPitch, font["post"].italicAngle = 1, 0
font.save(f"{out}/RelapseMonoTiny.ttf")
