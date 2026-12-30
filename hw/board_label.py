#!/usr/bin/env python3
"""Print the board name, revision and FRONT on the side that faces the front.

The front is the component side (F.Cu) on MSX and the label side (B.Cu) on
Famicom. The text block goes to the spot inside the window that touches no
pad, silkscreen or other text and covers the fewest via holes. A second run
replaces the block. Copper is never touched.

Usage (from hw): python3 board_label.py
"""

import math
import re
import sys
import uuid
from pathlib import Path

HW = Path(__file__).resolve().parent
sys.path.insert(0, str(HW / "fc-cartridge/tools"))
from kpcb import rot  # noqa: E402
from sexpr import find, find_all, parse  # noqa: E402

# board, layer, lines (text, height mm), search window in KiCad mm
LABELS = [
    ("msx-cartridge/board.kicad_pcb", "F", [("TSC-16 MSX Rev 2", 2.0), ("FRONT", 2.0)], "msx"),
    ("msx-cartridge/board_opus.kicad_pcb", "F", [("TSC-16 MSX Rev 2", 2.0), ("FRONT", 2.0)], "msx"),
    ("fc-cartridge/board.kicad_pcb", "B", [("TSC-16 Famicom Rev 2", 2.0), ("FRONT", 2.0)], "fc"),
]
# (u0, v0, u1, v1) from the lower left corner of the board, seen from F.Cu
WINDOWS = {"msx": (17, 50, 52, 62.5), "fc": (1, 38, 62, 56)}
PITCH = 1.5         # line spacing / text height
THICK = 0.15        # stroke width / text height
GAP = 0.3
NAMESPACE = uuid.UUID("8f0c3a52-0d4e-4d5e-9a53-5a0b6d0f7e11")


def text_w(text, size):
    return len(text) * size * 0.98


def num(node, key):
    return [float(x) for x in find(node, key)[1:3]]


def hits(box, x, y, r):
    return box[0] - r < x < box[2] + r and box[1] - r < y < box[3] + r


def obstacles(board, side):
    """(blocking points with radius, via holes with radius)"""
    solid, holes = [], []
    for v in find_all(board, "via"):
        holes.append((*num(v, "at"), float(find(v, "drill")[1]) / 2))
    for fp in find_all(board, "footprint"):
        at = [float(a) for a in find(fp, "at")[1:]]
        fr = at[2] if len(at) > 2 else 0.0

        def place(x, y, at=at, fr=fr):
            dx, dy = rot(x, y, fr)
            return at[0] + dx, at[1] + dy

        for p in find_all(fp, "pad"):
            if any(str(x) in (f"{side}.Cu", "*.Cu", f"{side}.Mask", "*.Mask") for x in find(p, "layers")[1:]):
                solid.append((*place(*num(p, "at")), math.hypot(*num(p, "size")) / 2))
        for g in fp:
            if not (isinstance(g, list) and g and find(g, "layer")) or str(find(g, "layer")[1]) != f"{side}.SilkS":
                continue
            if g[0] in ("property", "fp_text"):
                if find(g, "hide") and str(find(g, "hide")[1]) == "yes":
                    continue
                size = num(find(find(g, "effects"), "font"), "size")[0]
                solid.append((*place(*num(g, "at")), text_w(str(g[2]), size) / 2))
            elif find(g, "start") and find(g, "end"):
                (ax, ay), (bx, by) = num(g, "start"), num(g, "end")
                n = max(1, int(math.dist((ax, ay), (bx, by)) / 0.2))
                solid += [(*place(ax + (bx - ax) * i / n, ay + (by - ay) * i / n), 0.1) for i in range(n + 1)]
    return solid, holes


def label(path, side, lines, window):
    src = path.read_text()
    ids = [str(uuid.uuid5(NAMESPACE, str(i))) for i in range(len(lines))]
    for i in ids:
        src = re.sub(r'\n\t\(gr_text (?:(?!\n\t\)).)*?%s.*?\n\t\)' % i, "", src, flags=re.S)
    board = parse(src)
    solid, holes = obstacles(board, side)
    xs, ys = [], []
    for g in board:
        if isinstance(g, list) and g and str(g[0]) in ("gr_line", "gr_arc") and str(find(g, "layer")[1]) == "Edge.Cuts":
            for k in ("start", "end"):
                x, y = num(g, k)
                xs.append(x)
                ys.append(y)
    x0, y0 = min(xs), max(ys)
    u0, v0, u1, v1 = window
    width = max(text_w(t, s) for t, s in lines)
    best = None
    for i in range(int((u1 - u0 - width) / 0.25) + 1):
        for j in range(int((v1 - v0) / 0.25) + 1):
            cx, y = x0 + u0 + width / 2 + i * 0.25, y0 - v1 + lines[0][1] / 2 + j * 0.25
            spots = []
            for k, (t, s) in enumerate(lines):
                ty = y + sum(z * PITCH for _, z in lines[:k])
                w = text_w(t, s)
                spots.append((cx, ty, (cx - w / 2 - GAP, ty - s / 2 - GAP, cx + w / 2 + GAP, ty + s / 2 + GAP)))
            if spots[-1][2][3] > y0 - v0:
                break
            if any(hits(b, *o) for _, _, b in spots for o in solid):
                continue
            n = sum(hits(b, hx, hy, hr - GAP) for _, _, b in spots for hx, hy, hr in holes)
            if best is None or n < best[0]:
                best = (n, spots)
    if best is None:
        raise SystemExit(f"{path}: no room for the label")
    out = ""
    for (t, s), (x, y, _), i in zip(lines, best[1], ids):
        mirror = "\n\t\t\t(justify mirror)" if side == "B" else ""
        out += (f'\n\t(gr_text "{t}"\n\t\t(at {x:g} {y:g} 0)\n\t\t(layer "{side}.SilkS")\n\t\t(uuid "{i}")'
                f"\n\t\t(effects\n\t\t\t(font\n\t\t\t\t(size {s:g} {s:g})\n\t\t\t\t(thickness {s * THICK:g})\n\t\t\t){mirror}\n\t\t)\n\t)")
    end = src.rstrip().rindex(")")
    path.write_text(src[:end].rstrip() + out + "\n)\n")
    print(f"{path.relative_to(HW)}: {side}.SilkS, {best[0]} via holes under text, at", [(round(x - x0, 2), round(y0 - y, 2)) for x, y, _ in best[1]])


if __name__ == "__main__":
    for name, side, lines, window in LABELS:
        label(HW / name, side, lines, WINDOWS[window])
