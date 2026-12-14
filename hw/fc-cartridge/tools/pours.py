#!/usr/bin/env python3
"""GND / AGND copper pours (board frame, see tools/shell.py).

  * GND on both layers over the whole board down to the finger tops,
  * AGND (higher priority) on F.Cu over the mono LPF chain with its LDO and
    the expansion audio mixer, ending at the AGND pad of the net tie next to
    slot GND pin 16: the only point where AGND meets GND,
  * AGND_J likewise over the line-out jack, the L/R chains and their LDO
    along the right edge, ending at its own net tie below the LDO,
  * the analog grounds on B.Cu under the chains and the mixer only; under the
    LDOs and the jack B.Cu stays GND so the LDO input capacitors, whose return
    is GND, reach it.

Vias stitch each net's two pours together (STITCH), so that no island the
tracks cut off is left without a path to the plane.

Zones are tagged by name ("pour_*") and replaced on every run; fill them
with `kicad-cli pcb drc --refill-zones --save-board`.

Usage (from hw/fc-cartridge): python3 tools/pours.py [board.kicad_pcb]
"""

import sys
import uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import numpy as np  # noqa: E402

import maze  # noqa: E402
import shell  # noqa: E402
from sexpr import Q, dump, find, find_all, parse, remove_all  # noqa: E402

V0 = 8.6                      # pours start above the fingers
BIG = [(-1, V0), (shell.W + 1, V0), (shell.W + 1, shell.H + 1), (-1, shell.H + 1)]
AGND_F = [(17.5, 40.2), (17.5, 28.5), (33.8, 28.5), (33.8, 14.6), (37.7, 14.6), (37.7, 11.0), (41.0, 11.0),
          (41.0, 14.6), (42.75, 14.6), (42.75, 30.6), (36.2, 30.6), (36.2, 40.2)]
AGND_B = [(17.5, 35.8), (17.5, 28.5), (33.8, 28.5), (33.8, 14.6), (42.75, 14.6), (42.75, 30.6), (36.2, 30.6),
          (36.2, 35.8)]
AGND_J_F = [(78.6, shell.H + 1), (78.6, 44.75), (80.4, 44.75), (80.4, 20.0), (85.0, 20.0), (85.0, 17.5),
            (shell.W + 1, 17.5), (shell.W + 1, shell.H + 1)]
AGND_J_B = [(80.4, 44.6), (80.4, 24.6), (shell.W + 1, 24.6), (shell.W + 1, 44.6)]
# stitching: one via per this many mm wherever both layers have room
STITCH = {"AGND": 2.2, "AGND_J": 2.2, "GND": 3.5}
TAG = "9d0d"   # uuid prefix marking copper written by this script
VIA_D, VIA_DRILL = 0.6, 0.3

POURS = [("pour_gnd_f", "GND", "F.Cu", 0, BIG), ("pour_gnd_b", "GND", "B.Cu", 0, BIG),
         ("pour_agnd_f", "AGND", "F.Cu", 1, AGND_F), ("pour_agnd_b", "AGND", "B.Cu", 1, AGND_B),
         ("pour_agnd_j_f", "AGND_J", "F.Cu", 1, AGND_J_F), ("pour_agnd_j_b", "AGND_J", "B.Cu", 1, AGND_J_B)]


def zone(name, net, layer, prio, poly):
    pts = [["xy", f"{x:.4f}", f"{y:.4f}"] for x, y in (shell.to_kicad(u, v) for u, v in poly)]
    return ["zone", ["net", Q(net)], ["net_name", Q(net)], ["layer", Q(layer)], ["uuid", Q(str(uuid.uuid4()))],
            ["name", Q(name)], ["hatch", "edge", "0.5"], ["priority", str(prio)],
            ["connect_pads", ["clearance", "0.2"]], ["min_thickness", "0.2"], ["filled_areas_thickness", "no"],
            ["fill", "yes", ["thermal_gap", "0.3"], ["thermal_bridge_width", "0.4"],
             ["island_removal_mode", "0"]],
            ["polygon", ["pts", *pts]]]


def stitches(path):
    """[(net, (x, y))] free via spots, in KiCad coordinates"""
    b = maze.Board(path)
    us, vs = np.meshgrid(np.arange(1, shell.W - 0.9, 0.25), np.arange(V0 + 0.7, shell.H - 0.9, 0.25))
    X, Y = shell.to_kicad(us.ravel(), vs.ravel())
    r = VIA_D / 2
    edge = np.full(X.shape, 99.0)
    for pts in b.edges:
        for p, q in zip(pts, pts[1:]):
            edge = np.minimum(edge, maze.shape_dist(("seg", *p, *q, 0), X, Y))
    ix = np.array([maze.to_grid(x, y) for x, y in zip(X, Y)])
    base = (edge > 0.5 + r) & b.inside[ix[:, 1], ix[:, 0]]

    def within(poly, grow):
        """inside poly by at least -grow (grow < 0), or within grow of it"""
        pts = [shell.to_kicad(*p) for p in poly]
        ins = np.zeros(X.shape, bool)
        d = np.full(X.shape, 99.0)
        for (x0, y0), (x1, y1) in zip(pts, pts[1:] + pts[:1]):
            d = np.minimum(d, maze.shape_dist(("seg", x0, y0, x1, y1, 0), X, Y))
            if y0 != y1:
                ins ^= ((y0 > Y) != (y1 > Y)) & (X < (x1 - x0) * (Y - y0) / (y1 - y0) + x0)
        return ins & (d > -grow) if grow < 0 else ins | (d < grow)
    area = {"AGND": within(AGND_F, -0.4) & within(AGND_B, -0.4),
            "AGND_J": within(AGND_J_F, -0.4) & within(AGND_J_B, -0.4),
            "GND": ~within(AGND_F, 0.6) & ~within(AGND_B, 0.6) & ~within(AGND_J_F, 0.6) & ~within(AGND_J_B, 0.6)}
    out = []
    for net, pitch in STITCH.items():
        ok = base & area[net]
        near = np.full(X.shape, 99.0)
        for it in b.items:
            # Only nearby samples can be blocked by this item.
            x0, y0, x1, y1 = maze.shape_bbox(it.shape)
            margin = pitch if it.kind == "via" else r + 0.2
            idx = np.flatnonzero(ok & (X >= x0 - margin) & (X <= x1 + margin)
                                 & (Y >= y0 - margin) & (Y <= y1 + margin))
            if not idx.size:
                continue
            d = maze.shape_dist(it.shape, X[idx], Y[idx])
            if it.kind == "pad":
                ok[idx] &= d > r + 0.2          # no via in pad
            elif it.net != net:
                ok[idx] &= d > r + 0.2
            elif it.kind == "via":
                near[idx] = np.minimum(near[idx], np.hypot(X[idx] - it.shape[1], Y[idx] - it.shape[2]))
        while True:
            c = ok & (near >= pitch)
            if not c.any():
                break
            i = int(np.argmin(np.where(c, near, 1e9)))     # pack next to the last ones
            out.append((net, (X[i], Y[i])))
            near = np.minimum(near, np.hypot(X - X[i], Y - Y[i]))
    return out


def main(path="board.kicad_pcb"):
    board = parse(Path(path).read_text())

    def ours(c):
        if not (isinstance(c, list) and c and c[0] == "zone"):
            return False
        n = find(c, "name")
        return n is not None and str(n[1]).startswith("pour_")

    def tagged(c):
        if not (isinstance(c, list) and c and c[0] in ("segment", "via")):
            return False
        u = find(c, "uuid")
        return u is not None and str(u[1]).startswith(TAG)
    board[:] = [c for c in board if not ours(c) and not tagged(c)]
    # Net ties are printed copper bridges, with no component to solder.
    for fp in find_all(board, "footprint"):
        if str(fp[1]).startswith("NetTie:"):
            remove_all(fp, "zone_connect")
            fp.append(["zone_connect", "2"])
    for p in POURS:
        board.append(zone(*p))

    def tid():
        return Q(TAG + str(uuid.uuid4())[4:])
    Path(path).write_text(dump(board) + "\n")
    for net, (x, y) in stitches(path):
        board.append(["via", ["at", f"{x:.4f}", f"{y:.4f}"], ["size", f"{VIA_D}"], ["drill", f"{VIA_DRILL}"],
                      ["layers", Q("F.Cu"), Q("B.Cu")], ["net", Q(net)], ["uuid", tid()]])
    Path(path).write_text(dump(board) + "\n")
    print(f"{path}: {len(POURS)} pour zones")


if __name__ == "__main__":
    main(*sys.argv[1:])
