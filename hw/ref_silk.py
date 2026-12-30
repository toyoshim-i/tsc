#!/usr/bin/env python3
"""Place reference designators so that each one clearly belongs to its part.

A label has to be nearer to its own part than to any other part, and must
stay clear of pads, silkscreen, other labels and the board edge. All labels
are solved together: a label that finds no free spot pushes others away, and
spots that keep causing conflicts become more expensive. Text is 1.0 mm high,
or 0.8 mm (normal, then narrow) where that is the only fit. A label without any clear spot goes
to F.Fab, because a misleading one is worse than none.

Only parts on F.Cu are handled, and only text positions change.

Usage (from hw): python3 ref_silk.py [--check] BOARD.kicad_pcb...
"""

import math
import random
import subprocess
import sys
from pathlib import Path

HW = Path(__file__).resolve().parent
sys.path.insert(0, str(HW / "fc-cartridge/tools"))
from kpcb import rot  # noqa: E402
from sexpr import Q, dump, find, find_all, parse  # noqa: E402
from silk import graphic_pts, inside, layer_of, rect_pts  # noqa: E402

SIZES = [((1.0, 1.0), 0.15, 0.0), ((0.8, 0.8), 0.12, 0.9), ((0.8, 0.65), 0.1, 1.6)]   # (height, width), stroke, extra cost
STEP = 0.25
REACH = 1.6           # label box to its part
MARGIN = 0.25         # how much nearer the own part has to be than any other
PAD_GAP, SILK_GAP, REF_GAP, EDGE_GAP = 0.15, 0.12, 0.25, 0.35
FINGERS = 13.5        # mm above the lower board edge kept free
SKIP = {"J1"}         # the edge connector is the board itself


def text_box(x, y, text, size, th, ang):
    w, h = len(text) * 0.95 * size[1] + th, size[0] + th
    if round(ang) % 180 == 90:
        w, h = h, w
    return x - w / 2, y - h / 2, x + w / 2, y + h / 2


def gap(a, b):
    return math.hypot(max(b[0] - a[2], a[0] - b[2], 0), max(b[1] - a[3], a[1] - b[3], 0))


class Points:
    def __init__(self):
        self.cells = {}

    def add(self, pts):
        for x, y in pts:
            self.cells.setdefault((int(x // 1), int(y // 1)), []).append((x, y))

    def hit(self, b, g):
        for cx in range(int((b[0] - g) // 1), int((b[2] + g) // 1) + 1):
            for cy in range(int((b[1] - g) // 1), int((b[3] + g) // 1) + 1):
                for x, y in self.cells.get((cx, cy), ()):
                    if b[0] - g < x < b[2] + g and b[1] - g < y < b[3] + g:
                        return True
        return False


class Board:
    def __init__(self, path):
        self.path = Path(path)
        self.tree = parse(self.path.read_text())
        self.pads, self.silk, self.edge = Points(), Points(), Points()
        self.parts, self.refs, self.now = {}, {}, {}
        self.outline = []
        ys = []
        for g in self.tree:
            if not (isinstance(g, list) and g and str(g[0]).startswith("gr_")):
                continue
            if layer_of(g) == "Edge.Cuts":
                pts = graphic_pts(g, lambda x, y: (x, y))
                pts = pts[:-1:5] + pts[-1:]     # 0.05 mm steps are finer than needed
                self.edge.add(pts)
                self.outline += [(pts[0], pts[-1])] if g[0] == "gr_line" else list(zip(pts, pts[1:]))
                ys += [y for _, y in pts]
            elif layer_of(g) == "F.SilkS":
                if g[0] == "gr_text":
                    self.add_text(g, 0, 0, 0)
                else:
                    self.silk.add(graphic_pts(g, lambda x, y: (x, y)))
        self.floor = max(ys) - FINGERS
        self.vias = Points()
        self.vias.add((float(find(v, "at")[1]), float(find(v, "at")[2])) for v in find_all(self.tree, "via"))
        for fp in find_all(self.tree, "footprint"):
            if layer_of(fp) == "F.Cu":
                self.add_part(fp)

    def add_text(self, g, fx, fy, fr):
        at = [float(v) for v in find(g, "at")[1:]]
        dx, dy = rot(at[0], at[1], fr)
        font = find(find(g, "effects"), "font")
        size = [float(v) for v in find(font, "size")[1:3]]
        # KiCad stores text angles as absolute board angles
        b = text_box(fx + dx, fy + dy, str(g[2]), size, float(find(font, "thickness")[1]), at[2] if len(at) > 2 else 0)
        self.silk.add(rect_pts(*b, step=0.25))
        return b

    def add_part(self, fp):
        at = [float(v) for v in find(fp, "at")[1:]]
        fx, fy, fr = at[0], at[1], at[2] if len(at) > 2 else 0.0

        def xf(x, y):
            dx, dy = rot(x, y, fr)
            return fx + dx, fy + dy

        prop = next(c for c in find_all(fp, "property") if c[1] == "Reference")
        ref = str(prop[2])
        body, court = [], []
        for p in find_all(fp, "pad"):
            pa = [float(v) for v in find(p, "at")[1:]]
            w, h = (float(v) for v in find(p, "size")[1:3])
            c = [rot(sx * w / 2, sy * h / 2, (pa[2] if len(pa) > 2 else 0) - fr) for sx, sy in ((-1, -1), (1, -1), (1, 1), (-1, 1))]
            xs, xe = min(q[0] for q in c), max(q[0] for q in c)
            ys, ye = min(q[1] for q in c), max(q[1] for q in c)
            pts = [xf(pa[0] + x, pa[1] + y) for x, y in rect_pts(xs, ys, xe, ye, step=0.2)]
            body += pts
            if any(str(v) in ("F.Cu", "*.Cu", "F.Mask", "*.Mask") for v in find(p, "layers")[1:]):
                self.pads.add(pts)
        for g in fp:
            if not (isinstance(g, list) and g and str(g[0]).startswith("fp_")):
                continue
            if layer_of(g) == "F.SilkS":
                if g[0] == "fp_text":
                    self.add_text(g, fx, fy, fr)
                else:
                    self.silk.add(graphic_pts(g, xf))
            elif layer_of(g) == "F.CrtYd" and g[0] != "fp_text":
                court += graphic_pts(g, xf)
        if ref in SKIP:
            return
        if court and not ref.startswith("TP"):      # courtyard without its usual 0.25 mm margin
            b = (min(x for x, _ in court) + .25, min(y for _, y in court) + .25,
                 max(x for x, _ in court) - .25, max(y for _, y in court) - .25)
        else:
            b = (min(x for x, _ in body), min(y for _, y in body), max(x for x, _ in body), max(y for _, y in body))
        self.parts[ref] = b
        hide = find(prop, "hide")
        if hide and str(hide[1]) == "yes":
            return
        self.refs[ref] = (prop, fx, fy, fr)
        if layer_of(prop) == "F.SilkS":
            pa = [float(v) for v in find(prop, "at")[1:]]
            dx, dy = rot(pa[0], pa[1], fr)
            font = find(find(prop, "effects"), "font")
            self.now[ref] = text_box(fx + dx, fy + dy, ref, [float(v) for v in find(font, "size")[1:3]],
                                     float(find(font, "thickness")[1]), pa[2] if len(pa) > 2 else 0)

    def rival(self, ref, box):
        """How much nearer the own part is than any other, for the text box and
        for its center; the smaller of both"""
        cx, cy = (box[0] + box[2]) / 2, (box[1] + box[3]) / 2
        return min(min((gap(b, o) for r, o in self.parts.items() if r != ref), default=99) - gap(b, self.parts[ref])
                   for b in (box, (cx, cy, cx, cy)))

    def on_board(self, box):
        return all(inside(self.outline, x, y) for x in (box[0], box[2]) for y in (box[1], box[3]))

    def candidates(self, ref, margin=MARGIN):
        p = self.parts[ref]
        mx, my = (p[0] + p[2]) / 2, (p[1] + p[3]) / 2
        near = [b for r, b in self.parts.items() if r != ref and gap(p, b) < 2 * REACH + 5]
        out = []
        for size, th, extra in SIZES:
            for ang in (0, 90):
                b0 = text_box(0, 0, ref, size, th, ang)
                hx, hy = (p[2] - p[0]) / 2 + b0[2] + REACH, (p[3] - p[1]) / 2 + b0[3] + REACH
                for i in range(-int(hx / STEP), int(hx / STEP) + 1):
                    for j in range(-int(hy / STEP), int(hy / STEP) + 1):
                        x, y = mx + i * STEP, my + j * STEP
                        b = (x + b0[0], y + b0[1], x + b0[2], y + b0[3])
                        own = gap(b, p)
                        if own > REACH or b[3] > self.floor or (own == 0 and b[0] < p[2] - .05 and b[2] > p[0] + .05
                                                               and b[1] < p[3] - .05 and b[3] > p[1] + .05):
                            continue
                        c = (x, y, x, y)
                        mid = gap(c, p)
                        if any(gap(b, o) < own + margin or gap(c, o) < mid + margin for o in near):
                            continue
                        if self.pads.hit(b, PAD_GAP) or self.silk.hit(b, SILK_GAP) or self.edge.hit(b, EDGE_GAP):
                            continue
                        if not self.on_board(b):
                            continue
                        # sideways offset past the part's own extent reads badly
                        off = min(max(abs(x - mx) - (p[2] - p[0]) / 2, 0), max(abs(y - my) - (p[3] - p[1]) / 2, 0))
                        cost = own + 1.2 * off + 0.15 * min(abs(x - mx), abs(y - my)) + extra + (0.3 if ang else 0)
                        cost += 0.3 if self.vias.hit(b, 0) else 0
                        out.append((cost, b, x, y, ang, size, th))
        out.sort(key=lambda c: c[0])
        # spread the choice: neighbouring grid points are nearly the same spot
        kept, seen = [], set()
        for c in out:
            k = (round(c[2] / 0.4), round(c[3] / 0.4), c[4], c[5])
            if k not in seen:
                seen.add(k)
                kept.append(c)
        return kept[:250]

    def solve(self):
        rng = random.Random(1)
        cand = {r: self.candidates(r) for r in self.refs}
        for r in cand:              # boxed in on all sides: accept a smaller lead
            cand[r] = cand[r] or self.candidates(r, 0.05)
        lost = [r for r in cand if not cand[r]]
        todo = sorted((r for r in cand if cand[r]), key=lambda r: -len(cand[r]))
        placed, weight = {}, dict.fromkeys(cand, 1.0)
        best = None

        def clash(box, me):
            return [r for r, c in placed.items() if r != me and c[1][0] < box[2] + REF_GAP and c[1][2] > box[0] - REF_GAP
                    and c[1][1] < box[3] + REF_GAP and c[1][3] > box[1] - REF_GAP]

        for _ in range(15000):
            if not todo:
                break
            r = todo.pop()
            pick = None
            for c in cand[r]:
                if pick and c[0] >= pick[0]:
                    break
                bad = clash(c[1], r)
                k = c[0] + sum(weight[o] for o in bad)
                if pick is None or k < pick[0]:
                    pick = (k, c, bad)
            for o in pick[2]:
                del placed[o]
                weight[o] += rng.uniform(0.5, 1.0)
                todo.insert(0, o)
            placed[r] = pick[1]
            if best is None or len(placed) > len(best):
                best = dict(placed)
        placed = best
        for _ in range(5):          # settle: move to the cheapest free spot
            for r in cand:
                c = next((c for c in cand[r] if not clash(c[1], r)), None)
                if c:
                    placed[r] = c
        return placed, sorted(set(cand) - set(placed)), lost

    def write(self, placed):
        for ref, (prop, fx, fy, fr) in self.refs.items():
            layer = find(prop, "layer")
            if ref not in placed:
                layer[1] = Q("F.Fab")
                continue
            _, _, x, y, ang, size, th = placed[ref]
            dx, dy = rot(x - fx, y - fy, -fr)
            find(prop, "at")[1:] = [f"{dx:.4f}", f"{dy:.4f}", str(ang)]
            layer[1] = Q("F.SilkS")
            font = find(find(prop, "effects"), "font")
            find(font, "size")[1:] = [str(v) for v in size]
            find(font, "thickness")[1] = str(th)
        self.path.write_text(dump(self.tree) + "\n")
        # back to KiCad's own formatting, which keeps the diff small
        subprocess.run(["kicad-cli", "pcb", "upgrade", "--force", str(self.path)], check=True, capture_output=True)


def report(path):
    b = Board(path)
    wrong = sorted(r for r, box in b.now.items() if b.rival(r, box) <= 0)
    far = sorted(r for r, box in b.now.items() if gap(box, b.parts[r]) > REACH)
    out = sorted(r for r, box in b.now.items() if not b.on_board(box))
    if out:
        print(f"{path}: OFF THE BOARD: {' '.join(out)}")
    print(f"{path}: {len(b.now)} labels, {len(wrong)} not nearest to their own part: {' '.join(wrong) or '-'}; "
          f"{len(far)} more than {REACH} mm away: {' '.join(far) or '-'}")


if __name__ == "__main__":
    check = "--check" in sys.argv
    for path in [a for a in sys.argv[1:] if a != "--check"]:
        report(path)
        if not check:
            b = Board(path)
            placed, hidden, lost = b.solve()
            b.write(placed)
            print(f"  placed {len(placed)}, {sum(c[5][0] < 1 for c in placed.values())} of them smaller than 1.0 mm; "
                  f"moved to F.Fab: {' '.join(hidden) or '-'} (no spot at all: {' '.join(lost) or '-'})")
            report(path)
