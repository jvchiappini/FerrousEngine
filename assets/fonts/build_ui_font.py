#!/usr/bin/env python3
"""Builds Roboto-UI.ttf: Roboto Regular plus its bold, italic and mono faces.

The GUI pass binds one glyph atlas, so emphasis inside a paragraph needs every
face in one file. The regular glyphs, metrics and kerning are copied as they
are; the other faces are appended at private-use code points, the ones
`guimaker_ferrous::emphasis` reads. Keep both tables in step.

    pip install fonttools
    python3 build_ui_font.py Regular.ttf Bold.ttf Italic.ttf Mono.ttf Roboto-UI.ttf

Sources (all Apache License 2.0, 2048 units per em):
- Roboto Regular/Bold/Italic 1.00000 (2011): aosp-mirror/platform_frameworks_base,
  tag android-4.1.1_r1, data/fonts.
- Roboto Mono (variable, default weight 400): google/fonts 90d7886d,
  apache/robotomono/RobotoMono[wght].ttf.
"""
import sys

from fontTools.pens.recordingPen import DecomposingRecordingPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont

FACES = [("bold", 0xE000), ("italic", 0xE200), ("mono", 0xE400)]
# (first, last, offset from the face's base)
RANGES = [(0x20, 0x7E, 0x00), (0xA1, 0xFF, 0x00), (0x2010, 0x203A, 0xF0)]


def kerning(font):
    """Pair adjustments of the font's `kern` feature, by glyph name."""
    pairs = {}
    if "GPOS" not in font:
        return pairs
    table = font["GPOS"].table
    wanted = {i for r in table.FeatureList.FeatureRecord if r.FeatureTag == "kern" for i in r.Feature.LookupListIndex}
    for index in sorted(wanted):
        for sub in table.LookupList.Lookup[index].SubTable:
            sub = getattr(sub, "ExtSubTable", sub)
            if sub.LookupType != 2:
                continue
            first = sub.Coverage.glyphs
            if sub.Format == 1:
                for left, group in zip(first, sub.PairSet):
                    for record in group.PairValueRecord:
                        value = getattr(record.Value1, "XAdvance", 0) if record.Value1 else 0
                        pairs.setdefault((left, record.SecondGlyph), value)
            else:
                for left in first:
                    row = sub.Class1Record[sub.ClassDef1.classDefs.get(left, 0)].Class2Record
                    for right in font.getGlyphOrder():
                        value = row[sub.ClassDef2.classDefs.get(right, 0)].Value1
                        pairs.setdefault((left, right), getattr(value, "XAdvance", 0) if value else 0)
    return {pair: value for pair, value in pairs.items() if value}


def main(regular, bold, italic, mono, out):
    font = TTFont(regular)
    order = list(font.getGlyphOrder())
    kern = font["kern"].kernTables[0].kernTable
    for (face, base), path in zip(FACES, (bold, italic, mono)):
        source = TTFont(path)
        assert source["head"].unitsPerEm == font["head"].unitsPerEm
        assert "fvar" not in source or source["fvar"].axes[0].defaultValue == 400
        cmap, glyphs, names = source.getBestCmap(), source.getGlyphSet(), {}
        for first, last, offset in RANGES:
            for code in range(first, last + 1):
                if code not in cmap or (code == 0x20 and face != "mono"):
                    continue
                target = base + offset + code - (0x2000 if code >= 0x2000 else 0)
                name = f"{face}.{code:04X}"
                recording = DecomposingRecordingPen(glyphs)
                glyphs[cmap[code]].draw(recording)
                pen = TTGlyphPen(None)
                recording.replay(pen)
                glyph = pen.glyph()
                font["glyf"][name] = glyph
                glyph.recalcBounds(font["glyf"])
                font["hmtx"][name] = (source["hmtx"][cmap[code]][0], getattr(glyph, "xMin", 0))
                names[cmap[code]] = name
                order.append(name)
                for table in font["cmap"].tables:
                    if table.isUnicode():
                        table.cmap[target] = name
        for (left, right), value in kerning(source).items():
            if left in names and right in names:
                kern[(names[left], names[right])] = value
    font.setGlyphOrder(order)
    # Hinting programs and device tables of the regular face do not apply here.
    for tag in ("hdmx", "VDMX", "LTSH", "DSIG"):
        if tag in font:
            del font[tag]
    font.save(out)


if __name__ == "__main__":
    main(*sys.argv[1:])
