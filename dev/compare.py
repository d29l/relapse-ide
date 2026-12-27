#!/usr/bin/env python3
"""compare.py <reference.png> <ours.png> <out.png>: both windows side by side, and where the
same labels sit (ours minus reference, in pixels)."""
import statistics, sys
from PIL import Image

ref = Image.open(sys.argv[1]).convert("RGB").crop((28, 16, 1588, 1067))
ours = Image.open(sys.argv[2]).convert("RGB")
both = Image.new("RGB", (ref.width * 2 + 20, ref.height), "white")
both.paste(ref, (0, 0)); both.paste(ours, (ref.width + 20, 0)); both.save(sys.argv[3])

BOXES = {  # window coordinates in the reference, with room around the label
    "Home": (39, 52, 82, 72), "Editor": (117, 52, 160, 72), "Online": (194, 52, 240, 72), "tab name": (264, 52, 300, 72),
    "plus": (330, 52, 346, 72), "Search files": (38, 98, 115, 118), "RECENTS": (30, 134, 85, 147), "recent name": (33, 162, 70, 178),
    "recent path": (33, 180, 100, 191), "New File": (33, 492, 95, 511), "PLUGINS": (10, 531, 64, 544), "Showcase": (45, 594, 104, 612),
    "scripts": (10, 640, 46, 656), "dex-full": (32, 668, 80, 686), "etherion.lua": (31, 727, 100, 744), "iy.lua row": (31, 811, 64, 828),
    "line 1": (250, 118, 272, 132), "line 1 code": (293, 118, 308, 132), "line 38": (250, 784, 272, 796), "Lua": (242, 800, 264, 816), "UTF-8": (275, 800, 309, 816), "LF": (320, 800, 336, 816),
    "Problems": (262, 827, 318, 845), "Output": (385, 827, 429, 845), "Clear output": (1510, 827, 1544, 844),
    "Save": (879, 995, 908, 1015), "Copy": (944, 995, 976, 1015), "Clear": (1012, 995, 1044, 1015), "Git": (1090, 995, 1111, 1015),
    "Showcase action": (1147, 995, 1204, 1015), "No clients": (1256, 995, 1312, 1015), "Click to refresh": (1314, 995, 1394, 1015), "Execute": (1489, 995, 1537, 1015),
}


def ink(image, box, slack=0):
    x0, y0, x1, y1 = box[0] - slack, box[1] - slack, box[2] + slack, box[3] + slack
    part = image.crop((x0, y0, x1, y1)).convert("L")
    data = list(part.tobytes())
    back = statistics.mode(data)
    points = [(i % part.width, i // part.width) for i, value in enumerate(data) if abs(value - back) > 25]
    xs, ys = [p[0] for p in points], [p[1] for p in points]
    return (min(xs) + x0, max(xs) + 1 + x0, min(ys) + y0, max(ys) + 1 + y0) if points else None


def best(image, patch, box, reach=9):
    """Where the reference's label fits best in ours."""
    want = patch.convert("L").tobytes()
    found = None
    for dy in range(-reach, reach + 1):
        for dx in range(-reach, reach + 1):
            part = image.crop((box[0] + dx, box[1] + dy, box[2] + dx, box[3] + dy)).convert("L").tobytes()
            cost = sum(abs(a - b) for a, b in zip(want, part))
            if found is None or (cost, abs(dx) + abs(dy)) < found[:2]:
                found = (cost, abs(dx) + abs(dy), dx, dy)
    return found[2], found[3], found[0] / len(want)


for name, box in BOXES.items():
    dx, dy, cost = best(ours, ref.crop(box), box)
    if dx or dy or cost > 14:
        print(f"{name:18} x {dx:+d}  y {dy:+d}   difference {cost:.0f}")
