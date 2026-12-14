"""Board outline and shell keep-outs for a Famicom cartridge (small shell).

Board frame: u along the finger edge (0 = left end viewed from F.Cu, the
component side, which carries pins 31-60), v up from the finger edge. The
outline is HVC-TGROM-01 as measured by NESdev ("Famicom cartridge
dimensions", +-0.05 mm), mirrored because that drawing shows the label side:

  * body 90 x 46.1, tongue 78.4 x 10.7 with the fingers, 1.2 mm thick,
  * shell rib notches 4.5 x 2 on both sides and a 5 x 2 slot off centre,
  * the shell itself is not documented there: depth over the parts and the
    space above the top edge must be checked on a real shell.
"""

import math

from sexpr import Q

X0, Y0 = 100.0, 170.0      # KiCad position of the board frame origin
W, H = 90.0, 56.8
THICKNESS = 1.2
TONGUE_U = (5.8, 84.2)
TONGUE_V = 10.7
NOTCH_V = (33.9, 35.9)
NOTCH_DEPTH = 4.5
SLOT = (37.5, 33.9, 42.5, 35.9)
EDGE_U = 45.0              # J_SLOT origin: board centre, top of the tongue
MARGIN = 1.0               # parts stay this far from notches and slot


def to_kicad(u, v):
    return X0 + u, Y0 - v


def from_kicad(x, y):
    return x - X0, Y0 - y


def _xy(u, v):
    x, y = to_kicad(u, v)
    return ["xy", f"{x:.4f}", f"{y:.4f}"]


def _pt(key, u, v):
    x, y = to_kicad(u, v)
    return [key, f"{x:.4f}", f"{y:.4f}"]


def _stroke(w="0.05"):
    return ["stroke", ["width", w], ["type", "solid"]]


def _line(uid, name, a, b, layer="Edge.Cuts", w="0.05"):
    return ["gr_line", _pt("start", *a), _pt("end", *b), _stroke(w), ["layer", Q(layer)], ["uuid", uid("shell", name)]]


def _arc(uid, name, a, m, b, layer="Edge.Cuts"):
    return ["gr_arc", _pt("start", *a), _pt("mid", *m), _pt("end", *b), _stroke(), ["layer", Q(layer)], ["uuid", uid("shell", name)]]


def _text(uid, name, s, u, v, layer="Cmts.User", size="1"):
    x, y = to_kicad(u, v)
    return ["gr_text", Q(s), ["at", f"{x:.4f}", f"{y:.4f}"], ["layer", Q(layer)], ["uuid", uid("shell", name)],
            ["effects", ["font", ["size", size, size], ["thickness", "0.15"]], ["justify", "left"]]]


def _hull(points):
    pts = sorted(set(points))

    def cross(o, a, b):
        return (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])

    lower, upper = [], []
    for p in pts:
        while len(lower) >= 2 and cross(lower[-2], lower[-1], p) <= 0:
            lower.pop()
        lower.append(p)
    for p in reversed(pts):
        while len(upper) >= 2 and cross(upper[-2], upper[-1], p) <= 0:
            upper.pop()
        upper.append(p)
    return lower[:-1] + upper[:-1]


def _keepout(uid, name, poly, layers=("F.Cu", "B.Cu")):
    return ["zone", ["net", "0"], ["net_name", Q("")], ["layers", *[Q(l) for l in layers]], ["uuid", uid("shell", name)],
            ["name", Q(name)], ["hatch", "edge", "0.5"], ["connect_pads", ["clearance", "0"]],
            ["min_thickness", "0.25"], ["filled_areas_thickness", "no"],
            ["keepout", ["tracks", "allowed"], ["vias", "allowed"], ["pads", "allowed"],
             ["copperpour", "allowed"], ["footprints", "not_allowed"]],
            ["placement", ["enabled", "no"], ["sheetname", Q("")]],
            ["fill", ["thermal_gap", "0.5"], ["thermal_bridge_width", "0.5"]],
            ["polygon", ["pts", *[_xy(u, v) for u, v in poly]]]]


def items(uid):
    r = 1.0
    k = 1 - 1 / math.sqrt(2)
    t0, t1 = TONGUE_U
    n0, n1 = NOTCH_V
    d = NOTCH_DEPTH
    pts = [(t0, 0), (t1, 0), (t1, TONGUE_V), (W, TONGUE_V), (W, n0), (W - d, n0), (W - d, n1), (W, n1),
           (W, H - r), None, (W - r, H), (r, H), None, (0, H - r), (0, n1), (d, n1), (d, n0), (0, n0),
           (0, TONGUE_V), (t0, TONGUE_V), (t0, 0)]
    out = []
    for i, (a, b) in enumerate(zip(pts, pts[1:])):
        if a and b:
            out.append(_line(uid, f"edge{i}", a, b))
    out.append(_arc(uid, "corner_tr", (W, H - r), (W - r * k, H - r * k), (W - r, H)))
    out.append(_arc(uid, "corner_tl", (r, H), (r * k, H - r * k), (0, H - r)))
    a0, b0, a1, b1 = SLOT
    sl = [(a0, b0), (a1, b0), (a1, b1), (a0, b1), (a0, b0)]
    for i, (a, b) in enumerate(zip(sl, sl[1:])):
        out.append(_line(uid, f"slot{i}", a, b))
    m = MARGIN
    for name, x0, y0, x1, y1 in (("slot", a0 - m, b0 - m, a1 + m, b1 + m), ("notch_l", 0, n0 - m, d + m, n1 + m),
                                 ("notch_r", W - d - m, n0 - m, W, n1 + m)):
        out.append(_keepout(uid, f"shell_{name}", [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]))
    out.append(_text(uid, "t_h", "outline HVC-TGROM-01, 1.2 mm; check part height against the shell", 1, H + 2))
    out.append(_text(uid, "t_edge", "finger edge: bevel 30deg, gold fingers", 6, -2))
    return out
