#!/usr/bin/env python3
"""Compare the desktop with the web: compare.py OUT_DIR [scene filter].

OUT_DIR holds desktop.json and one PNG per scene. Every element of the web must
be there, in the same place and with the same style, and nothing else. The
limits below only cover what two text renderers draw differently. They are not
a budget: do not raise them, skip a scene or rename an element to pass.
"""
from collections import Counter
import json
from pathlib import Path
import sys

import numpy as np
from PIL import Image

PLACE = 2.0  # px, for x, y, w and h
COLOR = 3  # of 255, per channel
RADIUS = 1.0
PIXELS = 3.0  # % of the picture that may differ clearly, mostly glyph edges

here = Path(__file__).parent
out = Path(sys.argv[1])
wanted = sys.argv[2] if len(sys.argv) > 2 else ""
web = json.loads((here / "web.json").read_text())
desktop = json.loads((out / "desktop.json").read_text())


def differs(field, a, b):
    if a is None or b is None:
        return a != b
    if field in "xywh":
        return abs(a - b) > PLACE
    if field in ("color", "background"):
        return any(abs(p - q) > COLOR for p, q in zip(a, b, strict=True))
    if field == "border":
        return abs(a[0] - b[0]) > 0.5 or differs("color", a[1:], b[1:])
    if field == "radius":
        return any(abs(p - q) > RADIUS for p, q in zip(a, b, strict=True))
    return a != b


FIELDS = ["x", "y", "w", "h", "text", "lines", "size", "weight", "line", "mono",
          "color", "background", "border", "radius"]
bad = 0
kinds = Counter()
for name in sorted(web):
    if wanted not in name:
        continue
    found = []
    ours = {e["key"]: e for e in desktop.get(name, [])}
    theirs = {e["key"]: e for e in web[name]}
    if len(ours) != len(desktop.get(name, [])):
        found.append("the same key twice")
    for key in theirs.keys() - ours.keys():
        found.append(f"missing {key} {theirs[key].get('text', '')[:40]!r}")
    for key in ours.keys() - theirs.keys():
        found.append(f"extra {key}")
    for key in theirs:
        if key not in ours:
            continue
        for field in FIELDS:
            a, b = theirs[key].get(field), ours[key].get(field)
            if differs(field, a, b):
                found.append(f"{key} {field}: web {a}, desktop {b}")
                kinds[field] += 1
    picture = out / f"{name}.png"
    if not picture.exists():
        found.append("no picture")
    else:
        a = np.asarray(Image.open(here / "shots" / f"{name}.png").convert("RGB")).astype(int)
        b = np.asarray(Image.open(picture).convert("RGB")).astype(int)
        if a.shape != b.shape:
            found.append(f"picture size: web {a.shape[1::-1]}, desktop {b.shape[1::-1]}")
        else:
            off = np.abs(a - b).max(axis=2) > 40
            share = 100 * off.mean()
            if share > PIXELS:
                found.append(f"{share:.1f}% of the pixels differ")
            both = np.concatenate([a, b, np.where(off[..., None], [255, 0, 80], b // 3)], axis=1)
            (out / "diff").mkdir(exist_ok=True)
            Image.fromarray(both.astype("uint8")).save(out / "diff" / f"{name}.png")
    bad += bool(found)
    print(("FAIL " if found else "ok   ") + name + (f" ({len(found)})" if found else ""))
    for line in sorted(found)[:12]:
        print("      " + line)
total = sum(wanted in name for name in web)
print(f"{total - bad} of {total} scenes match. Differences by field: {dict(kinds)}")
if not total:
    sys.exit("No scene matches the filter")
sys.exit(bool(bad))
