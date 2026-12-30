"""Board outline and shell keep-outs for the RGR Konami-style MSX shell.

Board frame: u along the finger edge (0 = left end viewed from F.Cu, which
carries the even pins), v up from the finger edge. Measured from the
Illegal function call (v9938) MSX_SimpleCartridge Gerbers and its
RevC_*_MSXCART__KONAMIType.stl shell (MIT):

  * finger-section width 65.44 (pin 2 at u = 63.20, pin 50 at 2.24),
  * the PCB sits 5 mm right of the cartridge centerline seen from F.Cu
    (MSX Datapack Fig. 1.30 / 1.31; 4.86 mm in the STL): the right wall is at
    u = 80.22 inside / 82.22 outside, the d7 alignment hole at u = -18.28,
  * Rev 2 upper-right L-wing extends to u = 78.80 above v = 26.0 so the
    USB-C receptacle sits recessed 0.72 mm inside the closed right wall,
  * shell pins (d3.8) at (4.64, 20.80) and (60.80, 16.00) -> d4.7 holes,
    plus the second shell variant's pins 4.0-4.2 mm further up -> d4.2
    holes; each pair is merged into one cut-out,
  * bosses around the pins need ~4 mm radius free of parts on both sides,
  * a rib clamps both faces at v = 8.7..10.9 (no parts below v = 11),
  * cavity wall at v ~ 65.7; the board stops at v = 63,
  * part height: 6.3 mm on F, 5.7 mm on B, 5.2 mm on the centre rib
    (u = 24.5..31.5).
"""

import math

from sexpr import Q

X0, Y0 = 100.0, 170.0      # KiCad position of the board frame origin
W, H = 65.44, 63.0
W_WING = 78.80             # Rev 2 right L-wing for USB-C near right wall
V_WING = 26.0              # L-wing bottom edge (clears the shell screw boss)
R_WING = 2.0               # L-wing corner fillets
CHAMFER = 1.0              # bottom (finger) corners
R_TOP = 2.0                # top corners
HOLES = [((4.64, 20.80), 4.7, (4.85, 25.00), 4.2),
         ((60.80, 16.00), 4.7, (60.59, 20.00), 4.2)]
BOSS_R = 4.0
RIB_V = (9.5, 11.0)        # finger courtyard ends at 9.5
CENTER_RIB_U = (24.5, 31.5)
EDGE_PIN2_U = 63.20
FINGER_CENTER_V = 5.0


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


def _merged_holes(uid, i, ca, da, cb, db):
    """Outline of the union of two overlapping circles as two arcs."""
    ra, rb = da / 2, db / 2
    dx, dy = cb[0] - ca[0], cb[1] - ca[1]
    d = math.hypot(dx, dy)
    ex, ey = dx / d, dy / d
    a = (ra * ra - rb * rb + d * d) / (2 * d)
    h = math.sqrt(ra * ra - a * a)
    px, py = ca[0] + a * ex, ca[1] + a * ey
    p1 = (px - h * ey, py + h * ex)
    p2 = (px + h * ey, py - h * ex)
    ma = (ca[0] - ra * ex, ca[1] - ra * ey)
    mb = (cb[0] + rb * ex, cb[1] + rb * ey)
    return [_arc(uid, f"hole{i}a", p1, ma, p2), _arc(uid, f"hole{i}b", p2, mb, p1)]


def items(uid):
    c, r, rw = CHAMFER, R_TOP, R_WING
    k = 1 - 1 / math.sqrt(2)
    out = [
        _line(uid, "bottom", (c, 0), (W - c, 0)),
        _line(uid, "chamfer_r", (W - c, 0), (W, c)),
        _line(uid, "right_lower", (W, c), (W, V_WING - rw)),
        _arc(uid, "wing_inner", (W, V_WING - rw), (W + rw * k, V_WING - rw * k), (W + rw, V_WING)),
        _line(uid, "wing_bottom", (W + rw, V_WING), (W_WING - rw, V_WING)),
        _arc(uid, "wing_br", (W_WING - rw, V_WING), (W_WING - rw * k, V_WING + rw * k), (W_WING, V_WING + rw)),
        _line(uid, "right_upper", (W_WING, V_WING + rw), (W_WING, H - r)),
        _arc(uid, "corner_tr", (W_WING, H - r), (W_WING - r * k, H - r * k), (W_WING - r, H)),
        _line(uid, "top", (W_WING - r, H), (r, H)),
        _arc(uid, "corner_tl", (r, H), (r * k, H - r * k), (0, H - r)),
        _line(uid, "left", (0, H - r), (0, c)),
        _line(uid, "chamfer_l", (0, c), (c, 0)),
    ]
    for i, (ca, da, cb, db) in enumerate(HOLES):
        out += _merged_holes(uid, i, ca, da, cb, db)
        pts = []
        for cc in (ca, cb):
            for s in range(32):
                t = 2 * math.pi * s / 32
                pts.append((round(cc[0] + BOSS_R * math.cos(t), 4), round(cc[1] + BOSS_R * math.sin(t), 4)))
        out.append(_keepout(uid, f"shell_boss_{i}", _hull(pts)))
    out.append(_keepout(uid, "shell_rib", [(0, RIB_V[0]), (W, RIB_V[0]), (W, RIB_V[1]), (0, RIB_V[1])]))
    u0, u1 = CENTER_RIB_U
    for n, (a, b) in enumerate([((u0, 11), (u0, H)), ((u1, 11), (u1, H))]):
        out.append(_line(uid, f"center_rib{n}", a, b, "Cmts.User", "0.1"))
    out.append(_text(uid, "t_rib", "shell centre rib: parts <= 5.2 mm", u0 + 0.3, 30, size="0.8"))
    out.append(_text(uid, "t_h", "height limit F 6.3 mm / B 5.7 mm (RGR Konami-style shell)", 1, H + 2))
    out.append(_text(uid, "t_edge", "finger edge: bevel 30deg, hard gold", 1, -2))
    return out
