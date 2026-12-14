"""Steerable two-layer grid router for the cartridge board.

    python3 tools/maze.py [board.kicad_pcb]      # runs tools/route_plan.py

Grid 0.05 mm over the board, A* core in tools/maze.c (compiled on demand).
Fixed copper (pads, hand routes, earlier phases) is a hard obstacle with
netclass clearance; nets routed in one negotiated phase share the grid
PathFinder-style (present-congestion and history costs) until no two of
them conflict. Per-net layer cost maps steer B.Cu use into chosen regions.

Copper written here carries the uuid prefix TAG and is replaced on re-run.
"""

import ctypes
import math
import subprocess
import sys
import uuid
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
import kpcb  # noqa: E402
import shell  # noqa: E402
from sexpr import Q, dump, find, find_all, parse  # noqa: E402

RES = 0.05
GX0, GY0 = shell.X0 - 1.0, shell.Y0 - shell.H - 1.0
GW, GH = int((shell.W + 2.0) / RES), int((shell.H + 2.0) / RES)
MARGIN = 0.036          # diagonal steps: midpoint is RES/sqrt2 off-grid
EDGE_CLR = 0.3
TAG = "6d7a"
LAYERS = ("F.Cu", "B.Cu")
CLR = {"Power5V": 0.2}
DEF_CLR = 0.15
VIA_D, VIA_DRILL = 0.6, 0.3

# --------------------------------------------------------------------------
# C core


def _lib():
    src = Path(__file__).with_name("maze.c")
    so = Path(__file__).parent / "__pycache__" / "maze.so"
    if not so.exists() or so.stat().st_mtime < src.stat().st_mtime:
        so.parent.mkdir(exist_ok=True)
        subprocess.check_call(["cc", "-O2", "-shared", "-fPIC", "-o", str(so), str(src), "-lm"])
    lib = ctypes.CDLL(str(so))
    P = ctypes.c_void_p
    lib.astar.argtypes = [ctypes.c_int] * 6 + [P, P, P, P, ctypes.c_int, P] + [ctypes.c_float] * 3 + [P, ctypes.c_int, ctypes.c_int]
    lib.astar.restype = ctypes.c_int
    lib.flood.argtypes = [ctypes.c_int, ctypes.c_int, P, ctypes.c_int, ctypes.c_int, P]
    return lib


LIB = _lib()


FINGER_V = 7.3     # tracks stay above this: fingers end at v 7.7


def ptr(a):
    return a.ctypes.data_as(ctypes.c_void_p)


# --------------------------------------------------------------------------
# coordinates


def to_grid(x, y):
    return int(round((x - GX0) / RES)), int(round((y - GY0) / RES))


def from_grid(ix, iy):
    return GX0 + ix * RES, GY0 + iy * RES


def uv(u, v):
    """board frame -> kicad"""
    return shell.to_kicad(u, v)


XS = GX0 + np.arange(GW) * RES
YS = GY0 + np.arange(GH) * RES


# --------------------------------------------------------------------------
# shapes: ("rect", cx, cy, w, h, ang) / ("circle", cx, cy, r) / ("seg", x0, y0, x1, y1, w)


def shape_bbox(s):
    if s[0] == "rect":
        _, cx, cy, w, h, a = s
        r = math.hypot(w, h) / 2
        return cx - r, cy - r, cx + r, cy + r
    if s[0] == "circle":
        _, cx, cy, r = s
        return cx - r, cy - r, cx + r, cy + r
    _, x0, y0, x1, y1, w = s
    return min(x0, x1) - w / 2, min(y0, y1) - w / 2, max(x0, x1) + w / 2, max(y0, y1) + w / 2


def shape_dist(s, X, Y):
    """distance from points to the shape boundary (<= 0 inside)"""
    if s[0] == "rect":
        _, cx, cy, w, h, a = s
        ca, sa = math.cos(math.radians(a)), math.sin(math.radians(a))
        lx = (X - cx) * ca - (Y - cy) * sa
        ly = (X - cx) * sa + (Y - cy) * ca
        dx = np.abs(lx) - w / 2
        dy = np.abs(ly) - h / 2
        out = np.hypot(np.maximum(dx, 0), np.maximum(dy, 0))
        return np.where((dx < 0) & (dy < 0), np.maximum(dx, dy), out)
    if s[0] == "circle":
        _, cx, cy, r = s
        return np.hypot(X - cx, Y - cy) - r
    _, x0, y0, x1, y1, w = s
    vx, vy = x1 - x0, y1 - y0
    L2 = vx * vx + vy * vy
    t = np.clip(((X - x0) * vx + (Y - y0) * vy) / L2, 0, 1) if L2 > 0 else 0
    return np.hypot(X - (x0 + t * vx), Y - (y0 + t * vy)) - w / 2


def window(s, d):
    x0, y0, x1, y1 = shape_bbox(s)
    ix0 = max(0, int((x0 - d - GX0) / RES) - 1)
    iy0 = max(0, int((y0 - d - GY0) / RES) - 1)
    ix1 = min(GW, int((x1 + d - GX0) / RES) + 2)
    iy1 = min(GH, int((y1 + d - GY0) / RES) + 2)
    return ix0, iy0, ix1, iy1


def shape_mask(s, d):
    """(slices, bool mask) of grid cells closer than d to the shape"""
    ix0, iy0, ix1, iy1 = window(s, d)
    if ix0 >= ix1 or iy0 >= iy1:
        return None, None
    X, Y = np.meshgrid(XS[ix0:ix1], YS[iy0:iy1])
    return (slice(iy0, iy1), slice(ix0, ix1)), shape_dist(s, X, Y) < d


def stamp_owner(M, s, d, val):
    sl, m = shape_mask(s, d)
    if sl is None:
        return
    sub = M[sl]
    cur = sub[m]
    sub[m] = np.where(cur == 0, val, np.where(cur == val, val, -1))


# --------------------------------------------------------------------------
# board model


class Item:
    def __init__(self, kind, net, layers, shape, src=None):
        self.kind, self.net, self.layers, self.shape, self.src = kind, net, layers, shape, src


class Board:
    def __init__(self, path):
        self.path = path
        self.tree = parse(Path(path).read_text())
        self.classes = self._netclasses()
        self.items = []
        self.custom = set()
        self.nets = {}
        self.fps = {f["ref"]: f for f in kpcb.footprints(self.tree)}
        for f in self.fps.values():
            for p in f["pads"]:
                layers = [l for l in LAYERS if l in p["layers"] or "*.Cu" in p["layers"]]
                if not layers:
                    continue
                if p["shape"] in ("circle",):
                    s = ("circle", p["x"], p["y"], p["w"] / 2)
                else:
                    s = ("rect", p["x"], p["y"], p["w"], p["h"], -p["a"])
                it = Item("pad", p["net"], layers, s, (f["ref"], p["num"]))
                if p["shape"] == "custom":
                    self.custom.add(it.src)
                self.items.append(it)
        # footprint copper graphics (the net tie bar) block every net
        for fp in find_all(self.tree, "footprint"):
            at = find(fp, "at")
            rot = float(at[3]) if len(at) > 3 else 0.0
            for g in find_all(fp, "fp_poly"):
                layer = str(find(g, "layer")[1])
                if layer not in LAYERS:
                    continue
                pts = [kpcb.rot(float(q[1]), float(q[2]), rot) for q in find(g, "pts")[1:]]
                xs = [float(at[1]) + q[0] for q in pts]
                ys = [float(at[2]) + q[1] for q in pts]
                self.items.append(Item("graphic", None, [layer], ("rect", (min(xs) + max(xs)) / 2, (min(ys) + max(ys)) / 2,
                                                                  max(xs) - min(xs), max(ys) - min(ys), 0.0), "poly"))
        self.edges = []
        for g in self.tree:
            if not (isinstance(g, list) and g):
                continue
            if g[0] == "segment":
                s, e = find(g, "start"), find(g, "end")
                self.items.append(Item("seg", str(find(g, "net")[1]), [str(find(g, "layer")[1])],
                                       ("seg", float(s[1]), float(s[2]), float(e[1]), float(e[2]), float(find(g, "width")[1])),
                                       str(find(g, "uuid")[1])))
            elif g[0] == "via":
                a = find(g, "at")
                self.items.append(Item("via", str(find(g, "net")[1]), list(LAYERS),
                                       ("circle", float(a[1]), float(a[2]), float(find(g, "size")[1]) / 2),
                                       str(find(g, "uuid")[1])))
            elif g[0] in ("gr_line", "gr_arc") and str(find(g, "layer")[1]) == "Edge.Cuts":
                s, e = find(g, "start"), find(g, "end")
                pts = [(float(s[1]), float(s[2]))]
                if g[0] == "gr_arc":
                    m = find(g, "mid")
                    pts = arc_points(pts[0], (float(m[1]), float(m[2])), (float(e[1]), float(e[2])))
                else:
                    pts.append((float(e[1]), float(e[2])))
                self.edges.append(pts)
        self.inside = self._inside()

    def _netclasses(self):
        import json
        pro = json.loads(Path(self.path).with_suffix(".kicad_pro").read_text())
        pats = pro["net_settings"].get("netclass_patterns") or []
        return {p["pattern"]: p["netclass"] for p in pats}

    def clr(self, net):
        return CLR.get(self.classes.get(net), DEF_CLR)

    def _inside(self):
        wall = np.zeros((GH, GW), np.uint8)
        for pts in self.edges:
            for a, b in zip(pts, pts[1:]):
                sl, m = shape_mask(("seg", a[0], a[1], b[0], b[1], 0), RES * 0.8)
                if sl is not None:
                    wall[sl] |= m
        out = np.zeros((GH, GW), np.uint8)
        sx, sy = to_grid(*uv(45, 30))
        LIB.flood(GW, GH, ptr(wall), sx, sy, ptr(out))
        return out.astype(bool)

    def drop(self, pred):
        """remove copper items (seg/via) matching pred from the model"""
        self.items = [it for it in self.items if not (it.kind in ("seg", "via") and pred(it))]


def arc_points(a, m, b, n=24):
    (x1, y1), (x2, y2), (x3, y3) = a, m, b
    d = 2 * (x1 * (y2 - y3) + x2 * (y3 - y1) + x3 * (y1 - y2))
    ux = ((x1 * x1 + y1 * y1) * (y2 - y3) + (x2 * x2 + y2 * y2) * (y3 - y1) + (x3 * x3 + y3 * y3) * (y1 - y2)) / d
    uy = ((x1 * x1 + y1 * y1) * (x3 - x2) + (x2 * x2 + y2 * y2) * (x1 - x3) + (x3 * x3 + y3 * y3) * (x2 - x1)) / d
    r = math.hypot(x1 - ux, y1 - uy)
    t1, t2, t3 = (math.atan2(y - uy, x - ux) for x, y in (a, m, b))
    # sweep from t1 through t2 to t3
    def norm(t):
        return (t - t1) % (2 * math.pi)
    sweep = norm(t3)
    if norm(t2) > sweep:
        sweep -= 2 * math.pi
    return [(ux + r * math.cos(t1 + sweep * i / n), uy + r * math.sin(t1 + sweep * i / n)) for i in range(n + 1)]


# --------------------------------------------------------------------------
# obstacle maps


class Maps:
    """Owner maps for a given routed width / clearance."""

    def __init__(self, board, width, clr, fixed_items):
        self.board = board
        hw = width / 2
        self.T = [np.zeros((GH, GW), np.int32) for _ in LAYERS]
        self.V = np.zeros((GH, GW), np.int32)
        self.P = np.zeros((GH, GW), np.int32)     # any pad near: no via-in-pad
        vr = VIA_D / 2
        for it in fixed_items:
            val = board.netid(it.net)
            c = max(clr, board.clr(it.net))
            for l in it.layers:
                stamp_owner(self.T[LAYERS.index(l)], it.shape, c + hw + MARGIN, val)
                stamp_owner(self.V, it.shape, c + vr + MARGIN, val)
            if it.kind == "pad":
                stamp_owner(self.P, it.shape, vr + 0.05, -1)
        # board edge and outside
        edge_t = np.zeros((GH, GW), bool)
        edge_v = np.zeros((GH, GW), bool)
        for pts in board.edges:
            for a, b in zip(pts, pts[1:]):
                s = ("seg", a[0], a[1], b[0], b[1], 0)
                sl, m = shape_mask(s, EDGE_CLR + hw + MARGIN)
                if sl is not None:
                    edge_t[sl] |= m
                sl, m = shape_mask(s, EDGE_CLR + vr + MARGIN)
                if sl is not None:
                    edge_v[sl] |= m
        out = ~board.inside
        # no tracks between the fingers, where the contacts slide
        _, finger = to_grid(*uv(0, FINGER_V))
        for T in self.T:
            T[edge_t | out] = -1
            T[finger:, :] = -1
        self.V[edge_v | out] = -1

    def blocked(self, nid):
        bt = [(T != 0) & (T != nid) for T in self.T]
        bv = ((self.V != 0) & (self.V != nid)) | (self.P != 0) | bt[0] | bt[1]
        return bt, bv


def disk(r):
    n = int(math.ceil(r / RES))
    dy, dx = np.mgrid[-n:n + 1, -n:n + 1]
    m = (dx * dx + dy * dy) * RES * RES < r * r
    return dy[m], dx[m]


def dilate_idx(cells, d):
    """cells: (iy, ix) arrays -> unique flat indices of their dilation by disk d"""
    if len(cells[0]) == 0:
        return np.zeros(0, np.int64)
    iy = (cells[0][:, None] + d[0][None, :]).ravel()
    ix = (cells[1][:, None] + d[1][None, :]).ravel()
    ok = (iy >= 0) & (iy < GH) & (ix >= 0) & (ix < GW)
    return np.unique(iy[ok].astype(np.int64) * GW + ix[ok])


# --------------------------------------------------------------------------
# routes


class Route:
    """grid path(s) of one net: list of [(l, ix, iy), ...]"""

    def __init__(self, net):
        self.net = net
        self.paths = []

    def cells(self):
        t = [([], []) for _ in LAYERS]
        v = ([], [])
        for p in self.paths:
            for i, (l, x, y) in enumerate(p):
                t[l][0].append(y)
                t[l][1].append(x)
                if i and p[i - 1][0] != l:
                    v[0].append(y)
                    v[1].append(x)
        conv = lambda c: (np.array(c[0], np.int64), np.array(c[1], np.int64))  # noqa: E731
        return [conv(c) for c in t], conv(v)

    def footprint(self, width=0.2, clearance=DEF_CLR):
        """Occupancy seen by a 0.2 mm signal or a via on either layer."""
        t, v = self.cells()
        gap = clearance + MARGIN
        vt = dilate_idx(v, disk(VIA_D / 2 + gap + 0.1))
        vv = dilate_idx(v, disk(VIA_D + gap))
        tt = disk(width / 2 + gap + 0.1)
        tv = disk(width / 2 + gap + VIA_D / 2)
        occT = [np.union1d(dilate_idx(layer, tt), vt) for layer in t]
        occV = [np.union1d(dilate_idx(layer, tv), vv) for layer in t]
        return occT, occV

    def segments(self):
        """[(layer, (x0,y0), (x1,y1))], [via (x,y)] in kicad mm, collinear runs merged"""
        segs, vias = [], []
        for p in self.paths:
            run = [p[0]]
            for a, b in zip(p, p[1:]):
                if a[0] != b[0]:
                    if len(run) > 1:
                        segs += merge_run(run)
                    vias.append(from_grid(b[1], b[2]))
                    run = [b]
                else:
                    run.append(b)
            if len(run) > 1:
                segs += merge_run(run)
        return segs, vias


def merge_run(run):
    l = run[0][0]
    pts = [(x, y) for _, x, y in run]
    out = [pts[0]]
    for i in range(1, len(pts) - 1):
        d0 = (pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1])
        d1 = (pts[i + 1][0] - pts[i][0], pts[i + 1][1] - pts[i][1])
        if d0 != d1:
            out.append(pts[i])
    out.append(pts[-1])
    return [(l, from_grid(*a), from_grid(*b)) for a, b in zip(out, out[1:])]


# --------------------------------------------------------------------------
# router


class Router:
    def __init__(self, board_path):
        self.board = Board(board_path)
        b = self.board
        names = sorted({it.net for it in b.items if it.net})
        b.ids = {n: i + 1 for i, n in enumerate(names)}
        b.netid = lambda n: b.ids.get(n, -1) if n else -1
        self.maps = {}
        self.hist = [np.zeros(GH * GW, np.float32) for _ in LAYERS]
        self.histv = np.zeros(GH * GW, np.float32)
        self.occT = [np.zeros(GH * GW, np.int16) for _ in LAYERS]
        self.occV = [np.zeros(GH * GW, np.int16) for _ in LAYERS]
        self.routes = {}
        self.fp = {}
        self.new_fixed = []
        self.committed = []
        self.fast = False

    # fixed obstacles = every item of the board model + committed routes
    def get_maps(self, width, clr):
        key = (round(width, 3), round(clr, 3))
        if key not in self.maps:
            self.maps[key] = Maps(self.board, width, clr, self.board.items + self.new_fixed)
        return self.maps[key]

    def invalidate(self):
        self.maps = {}

    # ---- connectivity of a net's existing copper
    def components(self, net):
        b = self.board
        its = [it for it in b.items + self.new_fixed if it.net == net]
        n = len(its)
        par = list(range(n))

        def f(i):
            while par[i] != i:
                par[i] = par[par[i]]
                i = par[i]
            return i
        for i in range(n):
            for j in range(i + 1, n):
                a, c = its[i], its[j]
                if not set(a.layers) & set(c.layers):
                    continue
                if touch(a, c):
                    par[f(i)] = f(j)
        groups = {}
        for i in range(n):
            groups.setdefault(f(i), []).append(its[i])
        return list(groups.values())

    def comp_cells(self, items, nid, bt):
        """grid cells (l, x, y) usable as start/target for a component"""
        out = set()
        for it in items:
            for l in it.layers:
                li = LAYERS.index(l)
                s = it.shape
                if it.kind == "pad":
                    # custom pads (solder jumpers) have rounded ends: stay off the corners
                    sl, m = shape_mask(s, -0.25 if it.src in self.board.custom else -0.02 if s[0] != "circle" else -0.05)
                elif it.kind == "via":
                    sl, m = shape_mask(("circle", s[1], s[2], 0), RES * 0.75)
                else:
                    sl, m = shape_mask(("seg", s[1], s[2], s[3], s[4], 0), RES * 0.75)
                if sl is None:
                    continue
                iy, ix = np.nonzero(m)
                iy += sl[0].start
                ix += sl[1].start
                ok = ~bt[li][iy, ix]
                for y, x in zip(iy[ok], ix[ok]):
                    out.add((li, int(x), int(y)))
        return out

    # ---- one connection
    def search(self, starts, targets, cost_t, cost_v, win=None, b45=1.0, b90=4.0, hmin=1.0):
        tgt = np.zeros((2, GH, GW), np.uint8)
        for l, x, y in targets:
            tgt[l, y, x] = 1
        xs = [c[1] for c in targets]
        ys = [c[2] for c in targets]
        tb = np.array([min(xs), min(ys), max(xs), max(ys)], np.int32)
        st = np.array(list(starts), np.int32).ravel()
        allx = [c[1] for c in starts] + xs
        ally = [c[2] for c in starts] + ys
        pad = int((win if win is not None else 6.0) / RES)
        x0, y0 = max(0, min(allx) - pad), max(0, min(ally) - pad)
        x1, y1 = min(GW, max(allx) + pad + 1), min(GH, max(ally) + pad + 1)
        out = np.zeros(3 * 40000, np.int32)
        n = LIB.astar(GW, GH, x0, y0, x1, y1, ptr(cost_t), ptr(cost_v), ptr(tgt), ptr(st), len(starts),
                      ptr(tb), hmin, b45, b90, ptr(out), 40000, self.fast)
        if n <= 0:
            return None
        o = out[:3 * n].reshape(-1, 3)
        return [tuple(int(v) for v in r) for r in o[::-1]]

    def route_net(self, job, pres=0.0, use_occ=True):
        """route all missing connections of job.net; returns Route or None"""
        b = self.board
        net = job.net
        nid = b.netid(net)
        mp = self.get_maps(job.width, max(job.clr, b.clr(net)))
        bt, bv = mp.blocked(nid)
        base = job.layer_cost()
        cost_t = np.empty((2, GH * GW), np.float32)
        for l in range(2):
            c = base[l].ravel() * (1.0 + self.hist[l])
            if use_occ:
                c = c * (1.0 + pres * self.occT[l])
            c[bt[l].ravel()] = -1
            c[base[l].ravel() < 0] = -1
            cost_t[l] = c
        cv = job.via_cost * (1.0 + self.histv) * ((1.0 + pres * (self.occV[0] + self.occV[1])) if use_occ else 1.0)
        cv = cv.astype(np.float32)
        cv[bv.ravel()] = -1
        if job.via_mask is not None:
            cv[~job.via_mask.ravel()] = -1
        cost_t = np.ascontiguousarray(cost_t)
        comps = self.components(net)
        if job.only:
            comps = [c for c in comps if job.only(c)]
        if len(comps) < 2:
            return Route(net)
        cells = [self.comp_cells(c, nid, bt) for c in comps]
        if any(not c for c in cells):
            bad = [comps[i][0].src for i, c in enumerate(cells) if not c]
            print(f"  {net}: no access to {bad}")
            return None
        r = Route(net)
        if job.order:
            order = job.order(comps)
            comps = [comps[i] for i in order]
            cells = [cells[i] for i in order]
        tree = set(cells[0])
        rest = list(range(1, len(cells)))
        while rest:
            # nearest remaining component to the tree (by bbox centre distance)
            tc = np.array([(x, y) for _, x, y in tree])
            def dist(i):
                cc = np.array([(x, y) for _, x, y in cells[i]])
                return np.min(np.abs(cc.mean(0) - tc).sum(1))
            i = min(rest, key=dist) if not job.order else rest[0]
            path = None
            for win in (job.window, 20.0):
                path = self.search(tree, cells[i], cost_t, cv, win=win, b45=job.b45, b90=job.b90)
                if path:
                    break
            if not path:
                print(f"  {net}: failed to reach component {comps[i][0].src}")
                return None
            r.paths.append(path)
            tree |= set(path) | cells[i]
            rest.remove(i)
        return r

    # ---- occupancy bookkeeping
    def add(self, r, width=0.2, clearance=DEF_CLR):
        occT, occV = r.footprint(width, clearance)
        self.fp[r.net] = (occT, occV)
        for l in range(2):
            self.occT[l][occT[l]] += 1
            self.occV[l][occV[l]] += 1
        self.routes[r.net] = r

    def remove(self, net):
        if net not in self.fp:
            return
        occT, occV = self.fp.pop(net)
        for l in range(2):
            self.occT[l][occT[l]] -= 1
            self.occV[l][occV[l]] -= 1
        del self.routes[net]

    def conflicts(self, net):
        """cells of net's route that collide with other negotiated routes:
        [(layer, flat index array)]"""
        r = self.routes[net]
        t, v = r.cells()
        bad = []
        for l in range(2):
            idx = t[l][0] * GW + t[l][1]
            # own footprint counts once
            c = self.occT[l][idx] - 1
            if np.any(c > 0):
                bad.append((l, idx[c > 0]))
        vidx = v[0] * GW + v[1]
        for l in range(2):
            c = self.occV[l][vidx] - 1
            if np.any(c > 0):
                bad.append((l, vidx[c > 0]))
        return bad

    def negotiate(self, jobs, iters=30, pres0=0.5, pres_mult=1.3, h_inc=1.0):
        import time
        pres = pres0
        for it in range(iters):
            t0 = time.time()
            for job in jobs:
                self.remove(job.net)
                r = self.route_net(job, pres)
                if r is None:
                    continue
                self.add(r)
            bad = {j.net: self.conflicts(j.net) for j in jobs if j.net in self.routes}
            nbad = sum(1 for v in bad.values() if v)
            missing = [j.net for j in jobs if j.net not in self.routes]
            print(f"iter {it}: pres {pres:.2f}, {nbad} nets in conflict, {len(missing)} unrouted "
                  f"({time.time() - t0:.1f}s) {[n for n, v in bad.items() if v][:12]}", flush=True)
            if nbad == 0:
                return missing
            if it == iters - 1:
                for net, cells in bad.items():
                    for l, idx in cells:
                        x, y = from_grid(int(idx[0] % GW), int(idx[0] // GW))
                        u, v = shell.from_kicad(x, y)
                        print(f"  conflict {net} {LAYERS[l]} at ({u:.2f}, {v:.2f}) x{len(idx)}")
            for net, cells in bad.items():
                for l, idx in cells:
                    np.add.at(self.hist[l], idx, h_inc)
                    if idx.size:
                        np.add.at(self.histv, idx, h_inc * 0.5)
            pres *= pres_mult
        return [j.net for j in jobs if j.net not in self.routes or self.conflicts(j.net)]

    def commit(self, nets, width_of):
        """turn negotiated routes into fixed items (obstacles for later phases)"""
        for net in nets:
            r = self.routes.get(net)
            if not r:
                continue
            segs, vias = r.segments()
            w = width_of(net)
            for l, a, c in segs:
                self.new_fixed.append(Item("seg", net, [LAYERS[l]], ("seg", a[0], a[1], c[0], c[1], w), "new"))
            for p in vias:
                self.new_fixed.append(Item("via", net, list(LAYERS), ("circle", p[0], p[1], VIA_D / 2), "new"))
            self.remove(net)
            self.committed.append((net, w, segs, vias))
        self.invalidate()

    def write(self, path, preserve=()):
        tree = self.board.tree
        tree[:] = [c for c in tree if not (isinstance(c, list) and c and c[0] in ("segment", "via")
                                           and str(find(c, "uuid")[1]).startswith(TAG) and str(find(c, "net")[1]) not in preserve)]
        for net, w, segs, vias in self.committed:
            for l, a, c in segs:
                tree.append(["segment", ["start", f"{a[0]:.4f}", f"{a[1]:.4f}"], ["end", f"{c[0]:.4f}", f"{c[1]:.4f}"],
                             ["width", f"{w}"], ["layer", Q(LAYERS[l])], ["net", Q(net)], ["uuid", Q(tag_uuid())]])
            for p in vias:
                tree.append(["via", ["at", f"{p[0]:.4f}", f"{p[1]:.4f}"], ["size", f"{VIA_D}"], ["drill", f"{VIA_DRILL}"],
                             ["layers", Q("F.Cu"), Q("B.Cu")], ["net", Q(net)], ["uuid", Q(tag_uuid())]])
        Path(path).write_text(dump(tree) + "\n")


def tag_uuid():
    return TAG + str(uuid.uuid4())[4:]


def touch(a, c):
    """do two copper items of one net overlap (common layer assumed)?"""
    sa, sc = a.shape, c.shape
    if sa[0] == "seg" or sc[0] == "seg":
        if sa[0] != "seg":
            sa, sc = sc, sa
        _, x0, y0, x1, y1, w = sa
        # sample the segment and test distance to the other shape
        n = max(2, int(math.hypot(x1 - x0, y1 - y0) / 0.05) + 1)
        X = np.linspace(x0, x1, n)
        Y = np.linspace(y0, y1, n)
        return bool(np.any(shape_dist(sc, X, Y) < w / 2 - 0.005))
    # pad/via vs pad/via: sample the boundary of one
    if sa[0] == "circle" and sc[0] == "circle":
        return math.hypot(sa[1] - sc[1], sa[2] - sc[2]) < sa[3] + sc[3]
    if sa[0] == "circle":
        sa, sc = sc, sa
    return bool(shape_dist(sa, np.array([sc[1]]), np.array([sc[2]]))[0] < (sc[3] if sc[0] == "circle" else 0))


# --------------------------------------------------------------------------
# jobs


class Job:
    def __init__(self, net, width=0.2, clr=DEF_CLR, via_cost=30.0, b_cost=3.0, regions=(), window=6.0,
                 via_regions=None, f_only=False, b45=1.0, b90=4.0, order=None, f_cost=1.0, only=None):
        self.net, self.width, self.clr = net, width, clr
        self.f_cost = f_cost
        self.only = only
        self.via_cost, self.b_cost, self.regions = via_cost, b_cost, regions
        self.window = window
        self.f_only = f_only
        self.b45, self.b90 = b45, b90
        self.order = order
        self.via_mask = None
        if via_regions is not None:
            self.via_mask = np.zeros((GH, GW), bool)
            for r in via_regions:
                self.via_mask[region_slice(*r)] = True
        if f_only:
            self.via_mask = np.zeros((GH, GW), bool)

    def layer_cost(self):
        if getattr(self, "_lc", None) is not None:
            return self._lc
        F = np.full((GH, GW), self.f_cost, np.float32)
        B = np.full((GH, GW), -1.0 if self.f_only else self.b_cost, np.float32)
        for layer, u0, v0, u1, v1, c in self.regions:
            (F if layer == "F" else B)[region_slice(u0, v0, u1, v1)] = c
        self._lc = (F, B)
        return F, B


def region_slice(u0, v0, u1, v1):
    xa, ya = to_grid(*uv(min(u0, u1), max(v0, v1)))
    xb, yb = to_grid(*uv(max(u0, u1), min(v0, v1)))
    return slice(max(0, ya), min(GH, yb + 1)), slice(max(0, xa), min(GW, xb + 1))


def main(path="board.kicad_pcb"):
    import route_plan
    route_plan.run(Router(path), path)


if __name__ == "__main__":
    main(*sys.argv[1:])
