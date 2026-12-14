"""Ground fanout: give every F.Cu GND/AGND SMD pad a short stub and a via to
the B.Cu pour, before autorouting the signal nets.

    python3 tools/fanout.py [board.kicad_pcb]

Previous fanout copper (all tracks/vias of the pour nets) is replaced.
Pads of one footprint that sit next to each other on the same net share a
via. IC pads prefer a via under their own body (between the pad rows), so
the space outside stays free for signal fan-out.
"""

import json
import math
import sys
import uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import shell  # noqa: E402
from kpcb import footprints  # noqa: E402
from sexpr import Q, dump, find, parse  # noqa: E402

NETS = {"GND", "AGND", "AGND_J"}
VIA_D, VIA_DRILL = 0.6, 0.3
STUB_W = 0.3
CLEAR = 0.2          # via/stub to other copper
VIA_PITCH = 0.85     # centre to centre (drill to drill >= 0.5 mm)
EDGE = 0.6
# Keyed by (instance path, pad). Hand stubs instead of a via, as board-frame (du, dv) offsets from the
# footprint origin. RP2350 PGND (pin 62) goes to the exposed pad between the
# pad rows; the SMPS parts leave no room for a via outside.
STUBS = {("MCU.U_MCU", "62"): [(-4.9, 3.4), (-2.1, 3.4), (-1.2, 2.5), (-1.2, 1.6)],
         ("MCU.Y_XO", "2"): [(1.1, -0.8), (0.0, 0.0)]}
TAG = "fa00"   # uuid prefix marking copper written by this script
# Fixed via positions, as board-frame (du, dv) offsets from the pad, where
# the automatic choice would land on a hand route (tools/handroute.py).
# C_VREG_VIN GND: LX passes on its right and above.
# Crystal: pad 4 is boxed in by XIN/XOUT_R, so pads 4 and 2 share one via
# under the crystal body.
VIA_AT = {("MCU.C_VREG_VIN", "2"): (-0.4, 0.82), ("MCU.Y_XO", "4"): (1.1, -0.8),
          ("MCU.C_IOVDD3", "2"): (0, 0.85), ("USB.R_CC2", "2"): (0.9, 0.6), ("NT_AGND_J", "1"): (0.0, -1.5)}


def box(p):
    w, h = p["w"], p["h"]
    if round(p["a"]) % 180 == 90:
        w, h = h, w
    return p["x"] - w / 2, p["y"] - h / 2, p["x"] + w / 2, p["y"] + h / 2


def dist_pt_box(x, y, b):
    dx = max(b[0] - x, 0, x - b[2])
    dy = max(b[1] - y, 0, y - b[3])
    return math.hypot(dx, dy)


def dist_seg_box(a, c, b, n=12):
    return min(dist_pt_box(a[0] + (c[0] - a[0]) * t / n, a[1] + (c[1] - a[1]) * t / n, b) for t in range(n + 1))


def inside_board(x, y):
    """Clear of the outline, the shell slot and the side notches."""
    u, v = shell.from_kicad(x, y)
    if not (EDGE <= u <= shell.W - EDGE and shell.TONGUE_V + EDGE <= v <= shell.H - EDGE):
        return False
    a0, b0, a1, b1 = shell.SLOT
    d = shell.NOTCH_DEPTH
    n0, n1 = shell.NOTCH_V
    return all(not (p0 - EDGE < u < p1 + EDGE and q0 - EDGE < v < q1 + EDGE)
               for p0, q0, p1, q1 in ((a0, b0, a1, b1), (0, n0, d, n1), (shell.W - d, n0, shell.W, n1)))


def main(path="board.kicad_pcb"):
    board = parse(Path(path).read_text())
    # our copper carries a uuid tag; kicad-cli renames a stale via that ends
    # up on a moved pad to the pad's net, so match the tag, not only the net
    board[:] = [c for c in board if not (isinstance(c, list) and c and c[0] in ("segment", "via")
                                         and (str(find(c, "net")[1]) in NETS
                                              or str(find(c, "uuid")[1]).startswith(TAG)))]
    path_of = {c["refdes"]: c["path"] for c in json.loads(Path("target/ir.json").read_text())["components"]}
    fps = [f for f in footprints(board) if shell.X0 - 1 < f["x"] < shell.X0 + shell.W + 1]
    pads = []
    for f in fps:
        for p in f["pads"]:
            if any(l in ("F.Cu", "B.Cu", "*.Cu") for l in p["layers"]):
                pads.append((f, p, box(p)))
    vias = []
    segs = []
    for f in fps:
        has_tv = {p["num"] for p in f["pads"] if "*.Cu" in p["layers"]}  # thermal vias already
        own = [p for p in f["pads"] if p["net"] in NETS and p["num"] not in has_tv and "F.Cu" in p["layers"] and not any(l == "*.Cu" for l in p["layers"])]
        if f["ref"] in ("J1", "NT1") or not own:  # NT1: the F.Cu pours join it
            continue
        # cluster adjacent same-net pads
        clusters = []
        for p in own:
            for cl in clusters:
                if any(q["net"] == p["net"] and math.dist((q["x"], q["y"]), (p["x"], p["y"])) < 1.4 for q in cl):
                    cl.append(p)
                    break
            else:
                clusters.append([p])
        big = len(f["pads"]) >= 5
        for p in [p for p in own if (path_of.get(f["ref"]), p["num"]) in STUBS]:
            pts = [(f["x"] + du, f["y"] - dv) for du, dv in STUBS[(path_of.get(f["ref"]), p["num"])]]
            for a, b in zip(pts, pts[1:]):
                segs.append((p["net"], a, b, 0.2))
            clusters = [cl for cl in clusters if p not in cl]
        for p in [p for p in own if (path_of.get(f["ref"]), p["num"]) in VIA_AT]:
            du, dv = VIA_AT[(path_of.get(f["ref"]), p["num"])]
            v = (p["x"] + du, p["y"] - dv)
            segs.append((p["net"], (p["x"], p["y"]), v, 0.3))
            vias.append((p["net"], v))
            clusters = [cl for cl in clusters if p not in cl]
        for cl in clusters:
            net = cl[0]["net"]
            for a, b in zip(cl, cl[1:]):
                segs.append((net, (a["x"], a["y"]), (b["x"], b["y"]), min(STUB_W, a["w"], a["h"])))
            best = None
            for p in cl:
                pb = box(p)
                for r in [0.55 + 0.1 * k for k in range(30)]:
                    for k in range(24):
                        ang = 2 * math.pi * k / 24
                        x, y = p["x"] + r * math.cos(ang), p["y"] + r * math.sin(ang)
                        if not inside_board(x, y):
                            continue
                        # via clear of other-net copper on both layers, and of other vias
                        ok = all(dist_pt_box(x, y, b) >= VIA_D / 2 + CLEAR for g, q, b in pads
                                 if q["net"] != net and not (g is f and q in cl and False))
                        ok = ok and all(math.dist((x, y), v[1]) >= VIA_PITCH for v in vias)
                        # no via-in-pad (solder wicking): keep the via off its own pads
                        ok = ok and all(dist_pt_box(x, y, box(q)) >= VIA_D / 2 + 0.1 for q in cl)
                        if not ok:
                            continue
                        # stub clear of other-net F.Cu pads
                        ok = all(dist_seg_box((p["x"], p["y"]), (x, y), b) >= STUB_W / 2 + CLEAR
                                 for g, q, b in pads if q["net"] != net and ("F.Cu" in q["layers"] or "*.Cu" in q["layers"]))
                        if not ok:
                            continue
                        cost = r
                        if big:
                            # toward own body centre is free real estate
                            dx, dy = f["x"] - p["x"], f["y"] - p["y"]
                            if dx * math.cos(ang) + dy * math.sin(ang) > 0:
                                cost -= 0.5
                        for g in fps:
                            if g is not f and g["crt"]:
                                xs = [pt[0] for c in g["crt"] for pt in c]
                                ys = [pt[1] for c in g["crt"] for pt in c]
                                if min(xs) < x < max(xs) and min(ys) < y < max(ys):
                                    cost += 1.0
                        if best is None or cost < best[0]:
                            best = (cost, p, (x, y))
                    if best and best[0] < r - 0.6:
                        break
            if not best:
                print(f"warning: no fanout via for {f['ref']} {[p['num'] for p in cl]} ({net})")
                continue
            _, p, v = best
            vias.append((net, v))
            segs.append((net, (p["x"], p["y"]), v, STUB_W))
    for net, a, b, w in segs:
        board.append(["segment", ["start", f"{a[0]:.4f}", f"{a[1]:.4f}"], ["end", f"{b[0]:.4f}", f"{b[1]:.4f}"],
                      ["width", f"{w:.3f}"], ["layer", Q("F.Cu")], ["net", Q(net)], ["uuid", Q(TAG + str(uuid.uuid4())[4:])]])
    for net, (x, y) in vias:
        board.append(["via", ["at", f"{x:.4f}", f"{y:.4f}"], ["size", f"{VIA_D}"], ["drill", f"{VIA_DRILL}"],
                      ["layers", Q("F.Cu"), Q("B.Cu")], ["net", Q(net)], ["uuid", Q(TAG + str(uuid.uuid4())[4:])]])
    Path(path).write_text(dump(board) + "\n")
    print(f"{path}: {len(vias)} fanout vias, {len(segs)} stubs")


if __name__ == "__main__":
    main(*sys.argv[1:])
