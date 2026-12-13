"""Place footprint reference designators on F.SilkS without overlaps.

Each reference is moved to the nearest spot next to its part where the text
box stays clear of exposed pads, footprint silk, other references and the
board edge.  Parts whose label fits nowhere at 1.0 mm or 0.8 mm text move
their reference to F.Fab (assembly drawing only).  A label never sits
inside another part's courtyard, and costs extra when it is nearer to a
neighbour than to its own part.  Footprint silk itself is
left as in the library (KiCad clips the USB-C shell outline at the edge).

Runs on the finished board, after cleanup.py; it never touches copper.
"""

import math
import sys

from kpcb import rot
from sexpr import Q, dump, find, find_all, parse

PCB = "board.kicad_pcb"
FINGER_Y = 159.0          # KiCad y below which the edge connector fingers sit
PAD_GAP = 0.15            # text box to pad copper
SILK_GAP = 0.12           # text box to other silk
REF_GAP = 0.4             # text box to another reference
EDGE_GAP = 0.35           # text box to board outline
SIZES = [(1.0, 0.15), (0.8, 0.12), (0.7, 0.1)]
SKIP = {"J1"}             # the edge connector is the board itself
STEP = 0.2                # candidate grid


def char_w(size):
    return 0.95 * size


def layer_of(g):
    lay = find(g, "layer")
    return str(lay[1]) if lay else ""


def seg_pts(a, b, step=0.05):
    n = max(1, int(math.dist(a, b) / step))
    return [(a[0] + (b[0] - a[0]) * i / n, a[1] + (b[1] - a[1]) * i / n) for i in range(n + 1)]


def arc_pts(s, m, e):
    # circle through three points, sampled from s via m to e
    ax, ay = s
    bx, by = m
    cx, cy = e
    d = 2 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by))
    if abs(d) < 1e-9:
        return seg_pts(s, e)
    ux = ((ax * ax + ay * ay) * (by - cy) + (bx * bx + by * by) * (cy - ay) + (cx * cx + cy * cy) * (ay - by)) / d
    uy = ((ax * ax + ay * ay) * (cx - bx) + (bx * bx + by * by) * (ax - cx) + (cx * cx + cy * cy) * (bx - ax)) / d
    r = math.dist((ux, uy), s)
    t0 = math.atan2(ay - uy, ax - ux)
    t1 = math.atan2(by - uy, bx - ux)
    t2 = math.atan2(cy - uy, cx - ux)
    span = (t2 - t0) % (2 * math.pi)
    if (t1 - t0) % (2 * math.pi) > span:
        span -= 2 * math.pi
    n = max(4, int(abs(span) * r / 0.05))
    return [(ux + r * math.cos(t0 + span * i / n), uy + r * math.sin(t0 + span * i / n)) for i in range(n + 1)]


def graphic_pts(g, xf):
    """Sample a gr_*/fp_* graphic as points (absolute coordinates)."""
    kind = g[0][3:]
    p = {k: (float(find(g, k)[1]), float(find(g, k)[2])) for k in ("start", "end", "mid", "center") if find(g, k)}
    if kind == "line":
        pts = seg_pts(p["start"], p["end"])
    elif kind == "arc":
        pts = arc_pts(p["start"], p["mid"], p["end"])
    elif kind == "rect":
        (x0, y0), (x1, y1) = p["start"], p["end"]
        c = [(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)]
        pts = [q for a, b in zip(c, c[1:]) for q in seg_pts(a, b)]
    elif kind == "circle":
        cx, cy = p["center"]
        r = math.dist(p["center"], p["end"])
        n = max(8, int(2 * math.pi * r / 0.05))
        pts = [(cx + r * math.cos(2 * math.pi * i / n), cy + r * math.sin(2 * math.pi * i / n)) for i in range(n + 1)]
    elif kind == "poly":
        c = [(float(q[1]), float(q[2])) for q in find(g, "pts")[1:] if q[0] == "xy"]
        c.append(c[0])
        pts = [q for a, b in zip(c, c[1:]) for q in seg_pts(a, b)]
    else:
        return []
    return [xf(x, y) for x, y in pts]


class Grid:
    """Point obstacles bucketed by 1 mm cells for fast box queries."""

    def __init__(self):
        self.cells = {}

    def add(self, pts, pad=0.0):
        for x, y in pts:
            self.cells.setdefault((int(x // 1), int(y // 1)), []).append((x, y, pad))

    def hit(self, box, gap):
        x0, y0, x1, y1 = box
        m = gap + 1.0
        for cx in range(int((x0 - m) // 1), int((x1 + m) // 1) + 1):
            for cy in range(int((y0 - m) // 1), int((y1 + m) // 1) + 1):
                for x, y, pad in self.cells.get((cx, cy), ()):
                    g = gap + pad
                    if x0 - g < x < x1 + g and y0 - g < y < y1 + g:
                        return True
        return False


def rect_pts(x0, y0, x1, y1, step=0.1):
    pts = []
    nx = max(1, int((x1 - x0) / step))
    ny = max(1, int((y1 - y0) / step))
    for i in range(nx + 1):
        for j in range(ny + 1):
            pts.append((x0 + (x1 - x0) * i / nx, y0 + (y1 - y0) * j / ny))
    return pts


def inside(poly_segs, x, y):
    n = 0
    for (ax, ay), (bx, by) in poly_segs:
        if (ay > y) != (by > y) and x < ax + (y - ay) * (bx - ax) / (by - ay):
            n += 1
    return n % 2 == 1


def main(path=PCB):
    board = parse(open(path).read())

    # --- board outline
    edge = []
    for g in board:
        if isinstance(g, list) and g and g[0] in ("gr_line", "gr_arc", "gr_rect", "gr_circle") and layer_of(g) == "Edge.Cuts":
            pts = graphic_pts(g, lambda x, y: (x, y))
            edge += list(zip(pts, pts[1:]))
    edge_grid = Grid()
    edge_grid.add([q for a, b in edge for q in seg_pts(a, b, 0.1)])

    fps = find_all(board, "footprint")
    pads = Grid()
    silk = Grid()
    crt = {}
    for fp in fps:
        at = find(fp, "at")
        fx, fy = float(at[1]), float(at[2])
        fr = float(at[3]) if len(at) > 3 else 0.0

        def xf(x, y, fx=fx, fy=fy, fr=fr):
            dx, dy = rot(x, y, fr)
            return fx + dx, fy + dy

        ref = str(next(c[2] for c in find_all(fp, "property") if c[1] == "Reference"))
        for p in find_all(fp, "pad"):
            lays = [str(x) for x in find(p, "layers")[1:]]
            if not any(lay in ("F.Cu", "*.Cu", "F.Mask", "*.Mask") for lay in lays):
                continue
            pat = find(p, "at")
            size = find(p, "size")
            w, h = float(size[1]), float(size[2])
            pa = (float(pat[3]) if len(pat) > 3 else 0.0) - fr   # pad angle is stored absolute
            corners = [rot(sx * w / 2, sy * h / 2, pa) for sx, sy in ((-1, -1), (1, -1), (1, 1), (-1, 1))]
            xs = [float(pat[1]) + c[0] for c in corners]
            ys = [float(pat[2]) + c[1] for c in corners]
            local = rect_pts(min(xs), min(ys), max(xs), max(ys))
            pads.add([xf(x, y) for x, y in local])
        bx = []
        for g in fp:
            if isinstance(g, list) and g and g[0].startswith("fp_"):
                lay = layer_of(g)
                if lay == "F.SilkS":
                    silk.add(graphic_pts(g, xf))
                elif lay == "F.CrtYd":
                    bx += graphic_pts(g, xf)
        if bx:
            crt[ref] = (min(x for x, _ in bx), min(y for _, y in bx), max(x for x, _ in bx), max(y for _, y in bx))

    # board-level F.SilkS graphics/text (none expected, but respect them)
    for g in board:
        if isinstance(g, list) and g and g[0].startswith("gr_") and layer_of(g) == "F.SilkS":
            silk.add(graphic_pts(g, lambda x, y: (x, y)))

    def ok_box(box, gap_pad, ref):
        x0, y0, x1, y1 = box
        if y1 > FINGER_Y - 0.5:
            return False
        if not all(inside(edge, x, y) for x, y in ((x0, y0), (x1, y0), (x1, y1), (x0, y1))):
            return False
        if edge_grid.hit(box, EDGE_GAP):
            return False
        if pads.hit(box, gap_pad):
            return False
        return not silk.hit(box, SILK_GAP)

    def candidates(ref, size, th):
        cx0, cy0, cx1, cy1 = crt.get(ref, (0, 0, 0, 0))
        mx, my = (cx0 + cx1) / 2, (cy0 + cy1) / 2
        n = len(ref)
        out = []
        # test pads sit closer than their labels are wide: stand each label
        # upright in line with its own pad so the row reads unambiguously
        modes = [(True, 90), (False, 0), (False, 90)] if ref.startswith("TP") else [(False, 0), (False, 90)]
        for column, ang in modes:
            tw = n * char_w(size) + th
            th_ = size + th
            w, h = (tw, th_) if ang == 0 else (th_, tw)
            hx, hy = (cx1 - cx0) / 2 + w / 2 + 3.0, (cy1 - cy0) / 2 + h / 2 + 3.0
            for i in ((-1, 0, 1) if column else range(-int(hx / STEP), int(hx / STEP) + 1)):
                for j in range(-int(hy / STEP), int(hy / STEP) + 1):
                    x = mx + i * STEP
                    y = my + j * STEP
                    box = (x - w / 2, y - h / 2, x + w / 2, y + h / 2)
                    # distance from text box to the part's courtyard box
                    gx = max(cx0 - box[2], box[0] - cx1, 0)
                    gy = max(cy0 - box[3], box[1] - cy1, 0)
                    over_body = gx == 0 and gy == 0
                    cost = math.hypot(gx, gy) + 0.15 * math.dist((x, y), (mx, my)) / max(1, (cx1 - cx0 + cy1 - cy0) / 4)
                    cost += 0.4 if ang == 90 and not column else 0
                    cost += 2.0 if ref.startswith("TP") and not column else 0
                    cost += 3.0 if over_body else 0
                    # a label nearer to a neighbour than to its own part reads
                    # wrong, and one inside a neighbour's outline is ruled out
                    own = math.hypot(max(cx0 - x, x - cx1, 0), max(cy0 - y, y - cy1, 0))
                    covered = False
                    near = False
                    for other, (ox0, oy0, ox1, oy1) in crt.items():
                        if other == ref:
                            continue
                        # test pads are bare round pads: their square courtyard
                        # box is mostly empty board, so only the pad blocks
                        if not other.startswith("TP") and box[0] < ox1 and box[2] > ox0 and box[1] < oy1 and box[3] > oy0:
                            ix = min(box[2], ox1) - max(box[0], ox0)
                            iy = min(box[3], oy1) - max(box[1], oy0)
                            if ix > 0.3 and iy > 0.3:
                                covered = True
                                break
                        d = math.hypot(max(ox0 - x, x - ox1, 0), max(oy0 - y, y - oy1, 0))
                        if d < own:
                            near = True
                    if covered:
                        continue
                    cost += 1.5 if near else 0
                    if math.hypot(gx, gy) > 3.0:
                        continue
                    out.append((cost, x, y, ang, box))
        out.sort(key=lambda c: c[0])
        return out

    # references: process the most constrained first
    refs = []
    for fp in fps:
        prop = next(c for c in find_all(fp, "property") if c[1] == "Reference")
        ref = str(prop[2])
        if ref in SKIP or ref not in crt:
            continue
        refs.append((fp, prop, ref))

    placed_boxes = Grid()
    feasible = {}
    for fp, prop, ref in refs:
        n = 0
        for c in candidates(ref, *SIZES[0]):
            if ok_box(c[4], PAD_GAP, ref):
                n += 1
                if n >= 40:
                    break
        feasible[ref] = n
    refs.sort(key=lambda r: feasible[r[2]])

    moved = hidden = 0
    for fp, prop, ref in refs:
        at = find(fp, "at")
        fx, fy = float(at[1]), float(at[2])
        fr = float(at[3]) if len(at) > 3 else 0.0
        pick = None
        for size, th in SIZES:
            for cost, x, y, ang, box in candidates(ref, size, th):
                if ok_box(box, PAD_GAP, ref) and not placed_boxes.hit(box, REF_GAP):
                    pick = (x, y, ang, box, size, th)
                    break
            if pick:
                break
        if not pick:
            find(prop, "layer")[1] = Q("F.Fab")
            hidden += 1
            print(f"  {ref}: no room, moved to F.Fab")
            continue
        x, y, ang, box, size, th = pick
        lx, ly = rot(x - fx, y - fy, -fr)
        prop_at = find(prop, "at")
        prop_at[1:] = [f"{lx:.4f}".rstrip("0").rstrip("."), f"{ly:.4f}".rstrip("0").rstrip("."), str(ang)]
        find(prop, "layer")[1] = Q("F.SilkS")
        font = find(find(prop, "effects"), "font")
        find(font, "size")[1:] = [str(size), str(size)]
        find(font, "thickness")[1] = str(th)
        placed_boxes.add(rect_pts(*box, step=0.1))
        moved += 1
        if size != SIZES[0][0]:
            print(f"  {ref}: {size} mm text")

    open(path, "w").write(dump(board) + "\n")
    print(f"silk: {moved} references placed, {hidden} moved to F.Fab")


if __name__ == "__main__":
    main(*sys.argv[1:])
