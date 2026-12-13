#!/usr/bin/env python3
"""Render board.kicad_pcb placement to PNG: outline, courtyards, pads, tracks,
and a per-net minimum-spanning ratsnest. Needs matplotlib.

    python3 tools/boardview.py board.kicad_pcb target/place.png [--nets GND,V3_D] [--no-ratsnest NET,...]
"""

import argparse
import math
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import matplotlib  # noqa: E402

matplotlib.use("Agg")
import matplotlib.pyplot as plt  # noqa: E402
from matplotlib.patches import Polygon, Rectangle, Circle  # noqa: E402

from kpcb import footprints, rot  # noqa: E402,F401
from sexpr import find, find_all, parse  # noqa: E402


def mst(points):
    if len(points) < 2:
        return []
    inside = {0}
    edges = []
    best = {i: (math.dist(points[0], points[i]), 0) for i in range(1, len(points))}
    while best:
        i = min(best, key=lambda k: best[k][0])
        edges.append((best[i][1], i))
        inside.add(i)
        del best[i]
        for j in best:
            d = math.dist(points[i], points[j])
            if d < best[j][0]:
                best[j] = (d, i)
    return [(points[a], points[b]) for a, b in edges]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("board")
    ap.add_argument("out")
    ap.add_argument("--hide", default="GND,AGND", help="nets without ratsnest")
    ap.add_argument("--only", default="", help="draw ratsnest only for these nets (comma, prefix match)")
    ap.add_argument("--zoom", default="", help="x0,y0,x1,y1 in board-frame mm")
    args = ap.parse_args()
    board = parse(Path(args.board).read_text())
    import shell
    fig, ax = plt.subplots(figsize=(14, 14))
    # track widths are drawn in points: scale with the zoom
    k = 14 * ((shell.W + 4) / abs(float(args.zoom.split(",")[2]) - float(args.zoom.split(",")[0])) if args.zoom else 1)
    # outline
    for g in board:
        if isinstance(g, list) and g[0] in ("gr_line", "gr_arc") and str(find(g, "layer")[1]) == "Edge.Cuts":
            s, e = find(g, "start"), find(g, "end")
            if g[0] == "gr_line":
                ax.plot([float(s[1]), float(e[1])], [float(s[2]), float(e[2])], "k-", lw=1)
            else:
                m = find(g, "mid")
                pts = [(float(s[1]), float(s[2])), (float(m[1]), float(m[2])), (float(e[1]), float(e[2]))]
                ax.plot(*zip(*pts), "k-", lw=1)
        if isinstance(g, list) and g[0] == "zone" and find(g, "keepout") is not None:
            pts = [(float(p[1]), float(p[2])) for p in find(find(g, "polygon"), "pts")[1:]]
            ax.add_patch(Polygon(pts, closed=True, fc="#ffdddd", ec="#ff8888", lw=0.5))
        if isinstance(g, list) and g[0] == "segment":
            s, e = find(g, "start"), find(g, "end")
            lay = str(find(g, "layer")[1])
            w = float(find(g, "width")[1])
            ax.plot([float(s[1]), float(e[1])], [float(s[2]), float(e[2])], "-", color="#cc2222" if lay == "F.Cu" else "#2255cc",
                    lw=w * k, solid_capstyle="round", alpha=0.7)
        if isinstance(g, list) and g[0] == "via":
            a = find(g, "at")
            ax.add_patch(Circle((float(a[1]), float(a[2])), float(find(g, "size")[1]) / 2, fc="#888", ec="k", lw=0.3))
    nets = {}
    only = [n for n in args.only.split(",") if n]
    hide = set(n for n in args.hide.split(",") if n)
    for fp in footprints(board):
        for poly in fp["crt"]:
            ax.plot(*zip(*poly), "-", color="#bbbbbb", lw=0.5)
        for p in fp["pads"]:
            col = "#dd4444" if "F.Cu" in p["layers"] or "*.Cu" in p["layers"] else "#4466dd"
            w, h = (p["w"], p["h"]) if round(((p["a"] - fp["r"]) % 180)) in (0, 180) else (p["h"], p["w"])
            w, h = (w, h) if round(fp["r"] % 180) == 0 else (h, w)
            ax.add_patch(Rectangle((p["x"] - w / 2, p["y"] - h / 2), w, h, fc=col, alpha=0.5, lw=0))
            if p["net"]:
                nets.setdefault(p["net"], []).append((p["x"], p["y"]))
        ax.text(fp["x"], fp["y"], fp["ref"], fontsize=6, ha="center", va="center", color="#006600", clip_on=True)
    for n, pts in nets.items():
        if n in hide or (only and not any(n.startswith(o) for o in only)):
            continue
        for a, b in mst(pts):
            ax.plot([a[0], b[0]], [a[1], b[1]], "-", color="#ff9900" if "QSPI" not in n else "#aa00aa", lw=0.4)
    if args.zoom:
        u0, v0, u1, v1 = map(float, args.zoom.split(","))
        (x0, y0), (x1, y1) = shell.to_kicad(u0, v0), shell.to_kicad(u1, v1)
        ax.set_xlim(min(x0, x1), max(x0, x1))
        ax.set_ylim(max(y0, y1), min(y0, y1))
    else:
        ax.set_xlim(shell.X0 - 2, shell.X0 + shell.W + 2)
        ax.set_ylim(shell.Y0 + 2, shell.Y0 - shell.H - 2)
    ax.set_aspect("equal")
    # board-frame grid
    for u in range(0, 66, 5):
        ax.axvline(shell.X0 + u, color="#eeeeee", lw=0.3, zorder=0)
        if not args.zoom:
            ax.text(shell.X0 + u, shell.Y0 + 1.5, str(u), fontsize=6, ha="center", color="#999")
    for v in range(0, 64, 5):
        ax.axhline(shell.Y0 - v, color="#eeeeee", lw=0.3, zorder=0)
        if not args.zoom:
            ax.text(shell.X0 - 1.5, shell.Y0 - v, str(v), fontsize=6, va="center", color="#999")
    fig.savefig(args.out, dpi=110, bbox_inches="tight")


if __name__ == "__main__":
    main()
