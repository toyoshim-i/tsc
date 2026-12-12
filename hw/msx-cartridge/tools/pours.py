#!/usr/bin/env python3
"""GND / AGND copper pours (board frame, see tools/shell.py).

  * GND on both layers over the whole board above the finger rib (the
    fingers themselves stay bare),
  * AGND (higher priority) on F.Cu over the analog column on the left,
    with a corridor down to the AGND pad of the net tie NT1 next to the
    slot GND pins: the only point where AGND meets GND,
  * AGND on B.Cu under the three audio chains only; above them (LDO_A row,
    jack) B.Cu stays GND so C_LDO_A_IN, whose return is GND, reaches it.

Zones are tagged by name ("pour_*") and replaced on every run; fill them
with `kicad-cli pcb drc --refill-zones --save-board`.

Usage (from hw/msx-cartridge): python3 tools/pours.py [board.kicad_pcb]
"""

import sys
import uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import shell  # noqa: E402
from sexpr import Q, dump, find, parse  # noqa: E402

V0 = shell.RIB_V[1]          # pours start above the finger rib
U_A = 19.3                    # right edge of the analog column
V_A = 28.3                    # its bottom edge
V_AB = 48.9                   # top of the B.Cu AGND (audio chains)
BIG = [(-1, V0), (shell.W + 1, V0), (shell.W + 1, shell.H + 1), (-1, shell.H + 1)]
AGND_F = [(-1, shell.H + 1), (-1, V_A), (11.5, V_A), (11.5, 14.2), (13.0, 11.0), (15.6, 11.0),
          (15.6, 13.9), (13.4, 15.0), (13.4, V_A), (U_A, V_A), (U_A, shell.H + 1)]
AGND_B = [(-1, V_A), (U_A, V_A), (U_A, V_AB), (-1, V_AB)]

# AGND stitching where the F.Cu corridor to NT1 meets the B.Cu AGND
AGND_VIAS = [(9.5, 29.5), (11.5, 29.5), (13.5, 29.2), (15.0, 29.2)]
# slot GND pins 41/43 (B.Cu fingers): up into the B.Cu pour, through to F.Cu
# and into the GND pad of NT1
GND_ENTRY = [("B.Cu", 1.0, [(9.86, 8.6), (9.86, 11.8)]), ("B.Cu", 1.0, [(12.4, 8.6), (12.4, 11.8)]),
             ("F.Cu", 0.8, [(9.86, 10.9), (10.2, 12.4)]), ("F.Cu", 0.8, [(12.4, 10.9), (10.2, 12.4)])]
GND_VIAS = [(9.86, 10.9), (12.4, 10.9)]
TAG = "9d0d"   # uuid prefix marking copper written by this script
VIA_D, VIA_DRILL = 0.6, 0.3

POURS = [("pour_gnd_f", "GND", "F.Cu", 0, BIG), ("pour_gnd_b", "GND", "B.Cu", 0, BIG),
         ("pour_agnd_f", "AGND", "F.Cu", 1, AGND_F), ("pour_agnd_b", "AGND", "B.Cu", 1, AGND_B)]


def zone(name, net, layer, prio, poly):
    pts = [["xy", f"{x:.4f}", f"{y:.4f}"] for x, y in (shell.to_kicad(u, v) for u, v in poly)]
    return ["zone", ["net", Q(net)], ["net_name", Q(net)], ["layer", Q(layer)], ["uuid", Q(str(uuid.uuid4()))],
            ["name", Q(name)], ["hatch", "edge", "0.5"], ["priority", str(prio)],
            ["connect_pads", ["clearance", "0.2"]], ["min_thickness", "0.2"], ["filled_areas_thickness", "no"],
            ["fill", "yes", ["thermal_gap", "0.3"], ["thermal_bridge_width", "0.4"],
             ["island_removal_mode", "0"]],
            ["polygon", ["pts", *pts]]]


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
    for p in POURS:
        board.append(zone(*p))

    def tid():
        return Q(TAG + str(uuid.uuid4())[4:])
    for layer, w, pts in GND_ENTRY:
        for a, b in zip(pts, pts[1:]):
            (x0, y0), (x1, y1) = shell.to_kicad(*a), shell.to_kicad(*b)
            board.append(["segment", ["start", f"{x0:.4f}", f"{y0:.4f}"], ["end", f"{x1:.4f}", f"{y1:.4f}"],
                          ["width", f"{w:.3f}"], ["layer", Q(layer)], ["net", Q("GND")], ["uuid", tid()]])
    for net, pts in (("GND", GND_VIAS), ("AGND", AGND_VIAS)):
        for u, v in pts:
            x, y = shell.to_kicad(u, v)
            board.append(["via", ["at", f"{x:.4f}", f"{y:.4f}"], ["size", f"{VIA_D}"], ["drill", f"{VIA_DRILL}"],
                          ["layers", Q("F.Cu"), Q("B.Cu")], ["net", Q(net)], ["uuid", tid()]])
    Path(path).write_text(dump(board) + "\n")
    print(f"{path}: {len(POURS)} pour zones")


if __name__ == "__main__":
    main(*sys.argv[1:])
