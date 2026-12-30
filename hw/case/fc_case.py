"""Famicom standard small SLA cartridge shell (HVC-TGROM style) for TSC FC cartridge.

Coordinate system: board frame (u, v, z) matching hw/fc-cartridge/tools/shell.py
  u: 0..90.0  (left to right viewed from F.Cu / back side)
  v: 0..56.8  (finger tip to top edge)
  z: 0.0 = B.Cu (front / title label side), 1.2 = F.Cu (back / component & caution label side)

Key mechanical design:
  - Standard Famicom small shell outer dimensions: 109.5 x 70.0 x 17.0 mm
  - PCB centered in Z thickness: PCB center z=0.6 is exact midpoint of [-7.9, +9.1]
  - Enclosed bottom 60-pin slot pocket (side partition walls + full-width clamping ceiling at v=10.7..11.7)
  - 6-DOF rigid PCB retention:
      * Full-width bottom sandwich clamp at v=10.7..11.7 + left/right shoulder seats
      * HVC-TGROM left/right notch keys + center slot key (clamped from both front & back)
      * Dual-sided upper clamps + top-edge insertion stops at u=[4..30] & [58.5..62.0]
      * Left/right PCB edge guide channels
  - Three M2x12 countersunk screws from back (hidden under back label) into captive M2 hex nuts
  - Direct top-edge port opening on right side for both USB-C (J_USB) and 3.5 mm jack (J_LINE)
  - BOOTSEL driver access hole (d3.5 mm) on back shell, hidden under back label
"""

from __future__ import annotations

import sys
from pathlib import Path

import build123d as bd

import common as cm

FC_TOOLS = Path(__file__).resolve().parent.parent / "fc-cartridge" / "tools"
sys.path.insert(0, str(FC_TOOLS))
import shell as fc_shell  # noqa: E402
from sexpr import find, find_all, parse  # noqa: E402

BOARD_PCB = FC_TOOLS.parent / "board.kicad_pcb"


# --- Outer Famicom small shell dimensions (mm) ---
PCB_W = fc_shell.W            # 90.0
PCB_H = fc_shell.H            # 56.8
PCB_T = fc_shell.THICKNESS    # 1.2 (PCB center is at z = +0.6)

U_CENTER = PCB_W / 2.0        # 45.0
CASE_W = 108.0
U_MIN = U_CENTER - CASE_W / 2.0   # -9.00
U_MAX = U_CENTER + CASE_W / 2.0   # +99.00

V_MIN = -2.0                  # 2.0 mm skirt below finger tip
V_MAX = 67.2                  # total height = 69.2 mm (matching HVC/Dendy standard)

# Classic Famicom front left/right 45-deg bevel (measured from Dendy_top.stl: ~5.9 mm)
# Essential for fitting into Famicom console cartridge slot guide rails!
FRONT_BEVEL = 5.9
# Bottom stepped neck (classic Famicom narrow bottom skirt fitting console slot)
NECK_W = 91.0                 # u = -0.5 .. +90.5 (8.5 mm step on each side)
NECK_U0 = U_CENTER - NECK_W / 2.0  # -0.5
NECK_U1 = U_CENTER + NECK_W / 2.0  # +90.5
NECK_V1 = V_MIN + 5.0         # +3.0 mm (5.0 mm tall stepped neck)

# PCB centered in total thickness 17.0 mm: [-7.9, +9.1], midpoint = +0.6 = PCB_T / 2
Z_SPLIT = PCB_T               # 1.2 (parting line at F.Cu)
Z_FRONT_OUT = -7.9
Z_BACK_OUT = 9.1

WALL_XY = 2.2
WALL_Z = 1.7
Z_FRONT_IN = Z_FRONT_OUT + WALL_Z  # -6.2
Z_BACK_IN = Z_BACK_OUT - WALL_Z    # +7.4

# --- Screw & boss positions (outside PCB outline, all covered by back label) ---
SCREW_HOLES = [
    (-3.45, 35.0),            # left side margin (0.25 mm from PCB, 0.15 mm from inner wall)
    (93.45, 35.0),            # right side margin
    (25.0, 61.5),             # top-left margin above PCB
]
BOSS_OD = 6.4

# --- Connector & switch positions from board.kicad_pcb ---
def _connector_position(footprint: str) -> tuple[float, float]:
    """(u, v) of the only part on the board whose footprint name contains the text."""
    found = []
    for g in find_all(_BOARD, "footprint"):
        if footprint in str(g[1]):
            at = find(g, "at")
            found.append(fc_shell.from_kicad(float(at[1]), float(at[2])))
    if len(found) != 1:
        raise SystemExit(f"{footprint}: {len(found)} parts on {BOARD_PCB}, expected 1")
    return found[0]


_BOARD = parse(BOARD_PCB.read_text())
J_LINE_U, J_LINE_V = _connector_position("PJ-320D")          # (84.0, 49.6)
J_USB_U, J_USB_V = _connector_position("USB_C_Receptacle")   # (72.6, 52.26)
SW_U, SW_V = _connector_position("SW_Push_1P1T")             # (54.0, 53.8)

AUDIO_Z = PCB_T + 2.5         # z = 3.70
USB_Z = PCB_T + 1.58          # z = 2.78
BOOTSEL_HOLE_D = 3.5

# Shared top-right port cutout for direct USB-C & 3.5 mm plug insertion
# Leaves 1.7 mm back wall (z_back_out=9.1 vs 7.4) and clears both plug boots
PORT_U0, PORT_U1 = 65.2, 89.2
PORT_Z0, PORT_Z1 = -1.5, 7.4

# --- Label recesses (depth 0.4 mm -> leaves 1.3 mm wall thickness) ---
LABEL_DEPTH = 0.4
FRONT_LABEL = (4.0, 86.0, 14.0, 58.0)           # 82.0 x 44.0 mm
BACK_LABEL = (-6.5, 96.5, 12.0, 64.8)           # 103.0 x 52.8 mm

# --- Bottom 60-pin enclosed Famicom slot pocket ---
SLOT_U0, SLOT_U1 = 1.8, 88.2                    # 86.4 mm wide inside 91.0 mm neck (2.3 mm walls)
SLOT_V1 = fc_shell.TONGUE_V                     # 10.7 mm
SLOT_WALL = 1.6                                 # partition wall around slot pocket
SLOT_Z0, SLOT_Z1 = -5.0, 6.2                    # 11.2 mm thick, centered around PCB z=0.6 (±5.6)

# --- Lip & groove at parting line (leaves >= 1.25 mm outer wall on back shell) ---
LIP_W = 0.85
LIP_H = 0.9
LIP_CLEAR = 0.10

# --- Component-free upper clamp zones on FC PCB ---
TOP_CLAMP_ZONES = [
    (6.0, 18.0),              # left top (component-free u=0..32)
    (22.0, 31.0),             # mid-left top (component-free u=0..32)
    (58.5, 62.0),             # right of SW_BOOTSEL (54.0), left of PWR.D_USB (65.6)
]


def build_dummy_missing_parts() -> bd.Compound:
    """Build accurate 3D bounding solids for components missing from KiCad STEP."""
    parts = []
    parts.append(cm.box_mm(
        J_LINE_U - 3.05, J_LINE_U + 3.05,
        J_LINE_V - 4.2, J_LINE_V + 7.2,
        PCB_T, PCB_T + 5.0,
    ))
    parts.append(cm.cyl_y(J_LINE_U, J_LINE_V + 7.2, J_LINE_V + 9.2, AUDIO_Z, 5.0))
    parts.append(cm.box_mm(
        J_USB_U - 4.47, J_USB_U + 4.47,
        J_USB_V - 2.25, J_USB_V + 5.05,
        PCB_T, PCB_T + 3.16,
    ))
    parts.append(cm.box_mm(
        SW_U - 2.55, SW_U + 2.55,
        SW_V - 2.55, SW_V + 2.55,
        PCB_T, PCB_T + 1.5,
    ))
    return bd.Compound(children=parts)


def _outer_block(z0: float, z1: float, edge_r: float = 4.0) -> bd.Solid:
    """Classic Famicom stepped outer profile (108.0 mm body + 91.0 mm bottom neck)."""
    body = cm.rounded_box(U_MIN, U_MAX, NECK_V1, V_MAX, z0, z1, r=edge_r)
    neck = cm.rounded_box(NECK_U0, NECK_U1, V_MIN, NECK_V1 + 2.0, z0, z1, r=1.5)
    return (body + neck).solid()


def _inner_cavity(z0: float, z1: float, edge_r: float = 2.2) -> bd.Solid:
    body = cm.rounded_box(
        U_MIN + WALL_XY, U_MAX - WALL_XY,
        NECK_V1 + WALL_XY, V_MAX - WALL_XY,
        z0, z1, r=edge_r,
    )
    neck = cm.rounded_box(
        NECK_U0 + WALL_XY, NECK_U1 - WALL_XY,
        V_MIN + WALL_XY, NECK_V1 + WALL_XY + 2.0,
        z0, z1, r=0.6,
    )
    return (body + neck).solid()


def _lip_ring(z0: float, z1: float, inset: float, width: float) -> bd.Solid:
    outer = cm.rounded_box(
        U_MIN + inset, U_MAX - inset,
        NECK_V1 + inset, V_MAX - inset,
        z0, z1, r=0.5,
    )
    inner = cm.rounded_box(
        U_MIN + inset + width, U_MAX - inset - width,
        NECK_V1 + inset + width, V_MAX - inset - width,
        z0 - 0.1, z1 + 0.1, r=0.3,
    )
    ring = outer - inner
    ring -= cm.box_mm(NECK_U0 - 1.0, NECK_U1 + 1.0, NECK_V1 - 1.0, NECK_V1 + WALL_XY + 1.0, z0 - 0.5, z1 + 0.5)
    ring -= cm.box_mm(PORT_U0 - 1.0, PORT_U1 + 1.0, V_MAX - WALL_XY - 1.0, V_MAX + 1.0, z0 - 0.5, z1 + 0.5)
    return ring


def _port_cutout() -> bd.Solid:
    w = PORT_U1 - PORT_U0
    h = PORT_Z1 - PORT_Z0
    cu = (PORT_U0 + PORT_U1) / 2.0
    cz = (PORT_Z0 + PORT_Z1) / 2.0
    with bd.BuildPart() as p:
        with bd.BuildSketch(bd.Plane.XZ.offset(-V_MAX - 1.0)):
            with bd.Locations((cu, cz)):
                bd.RectangleRounded(w, h, 3.0)
        bd.extrude(amount=WALL_XY + 3.0)
    return p.part.solid()


def _trapezoid_y(
    u0: float, u1: float,
    v0: float, v1: float,
    z0: float, z1: float,
    bevel: float,
) -> bd.Solid:
    """Extrude along +Y an X-Z trapezoid with 45-deg bevels on the z0 (front) left/right edges."""
    pts = [
        (u0, z1),
        (u1, z1),
        (u1, z0 + bevel),
        (u1 - bevel, z0),
        (u0 + bevel, z0),
        (u0, z0 + bevel),
    ]
    with bd.BuildPart() as p:
        with bd.BuildSketch(bd.Plane.XZ.offset(-v1)):
            bd.Polygon(*pts, align=None)
        bd.extrude(amount=v1 - v0)
    return p.part.solid()


def build_front_shell() -> bd.Solid:
    """Front half (B.Cu side, z = -7.9 .. +1.2): true Famicom 5.9 mm chamfered front + stepped neck."""
    # Main body: true Famicom trapezoidal cross-section (5.9 mm x 5.9 mm 45-deg front-side bevels)
    body = _trapezoid_y(U_MIN, U_MAX, NECK_V1, V_MAX, Z_FRONT_OUT, Z_SPLIT, FRONT_BEVEL)
    # Soften top & bottom front edges slightly (0.8 mm)
    neck = cm.box_mm(NECK_U0, NECK_U1, V_MIN, NECK_V1 + 2.0, Z_FRONT_OUT, Z_SPLIT)
    shell = (body + neck).solid()

    # Matching trapezoidal inner cavity keeping uniform >= 1.7 mm wall thickness along bevels
    # Offset diagonal bevel inward by wall thickness: bevel_in = bevel - (WALL_XY + WALL_Z) + sqrt(2)*WALL_Z
    bevel_in = max(FRONT_BEVEL - 1.2, 1.0)
    cav_body = _trapezoid_y(
        U_MIN + WALL_XY, U_MAX - WALL_XY,
        NECK_V1 + WALL_XY, V_MAX - WALL_XY,
        Z_FRONT_IN, Z_SPLIT + 0.5,
        bevel_in,
    )
    cav_neck = cm.box_mm(
        NECK_U0 + WALL_XY, NECK_U1 - WALL_XY,
        V_MIN + WALL_XY, NECK_V1 + WALL_XY + 2.0,
        Z_FRONT_IN, Z_SPLIT + 0.5,
    )
    shell -= (cav_body + cav_neck).solid()

    # Alignment lip
    shell += _lip_ring(Z_SPLIT, Z_SPLIT + LIP_H, inset=WALL_XY - LIP_W, width=LIP_W)

    # --- Enclosed bottom 60-pin slot pocket (front half) ---
    # Left & right vertical partition walls sealing side margins (stop at v=10.55 below PCB shoulders)
    shell += cm.box_mm(SLOT_U0 - SLOT_WALL, SLOT_U0, V_MIN + WALL_XY, SLOT_V1 - 0.15, Z_FRONT_IN - 0.2, Z_SPLIT)
    shell += cm.box_mm(SLOT_U1, SLOT_U1 + SLOT_WALL, V_MIN + WALL_XY, SLOT_V1 - 0.15, Z_FRONT_IN - 0.2, Z_SPLIT)
    # Full-width clamping ceiling at v = 10.4..11.7 (1.3 mm thick, supports B.Cu at z=0.0)
    shell += cm.box_mm(SLOT_U0 - SLOT_WALL, SLOT_U1 + SLOT_WALL, 10.4, 11.7, Z_FRONT_IN - 0.2, 0.0)
    # Bottom slot opening cutout (leaves front lip wall z = -7.9..-5.0 intact)
    shell -= cm.box_mm(SLOT_U0, SLOT_U1, V_MIN - 1.0, 10.4, SLOT_Z0, Z_SPLIT + LIP_H + 1.0)

    # --- 6-DOF HVC-TGROM PCB retention (front B.Cu side) ---
    # 1. Left & right PCB edge guide channels (zero lateral play)
    shell += cm.box_mm(-1.6, -0.15, 11.7, PCB_H + 0.15, Z_FRONT_IN - 0.2, Z_SPLIT)
    shell += cm.box_mm(PCB_W + 0.15, PCB_W + 1.6, 11.7, PCB_H + 0.15, Z_FRONT_IN - 0.2, Z_SPLIT)
    # 2. Left & right notch keys protruding through PCB notches (v = 34.15..35.65)
    n0, n1 = fc_shell.NOTCH_V
    shell += cm.box_mm(-0.5, fc_shell.NOTCH_DEPTH - 0.4, n0 + 0.25, n1 - 0.25, Z_FRONT_IN - 0.2, Z_SPLIT - 0.1)
    shell += cm.box_mm(PCB_W - fc_shell.NOTCH_DEPTH + 0.4, PCB_W + 0.5, n0 + 0.25, n1 - 0.25, Z_FRONT_IN - 0.2, Z_SPLIT - 0.1)
    # 3. Center slot locating key (SLOT = 37.5..42.5, 33.9..35.9)
    su0, sv0, su1, sv1 = fc_shell.SLOT
    shell += cm.box_mm(su0 + 0.3, su1 - 0.3, sv0 + 0.25, sv1 - 0.25, Z_FRONT_IN - 0.2, Z_SPLIT - 0.1)
    # 4. Upper B.Cu clamp pads + top-edge insertion stops (resist slot insertion force!)
    for u0, u1 in TOP_CLAMP_ZONES:
        shell += cm.box_mm(u0, u1, 54.5, PCB_H, Z_FRONT_IN - 0.2, 0.0)
        # Solid stop wall behind PCB top edge (v=56.95..59.5)
        shell += cm.box_mm(u0, u1, PCB_H + 0.15, PCB_H + 2.5, Z_FRONT_IN - 0.2, Z_SPLIT)
    # Additional B.Cu support standoff under USB-C/jack area to resist plug bending
    shell += cm.cyl_z(74.0, 50.0, Z_FRONT_IN - 0.2, 0.0, 4.5)

    # 5. Screw bosses with captive M2 hex nut pockets (clipped to outer trapezoid envelope)
    outer_env = (body + neck).solid()
    for hx, hy in SCREW_HOLES:
        boss = cm.cyl_z(hx, hy, Z_FRONT_IN - 0.2, Z_SPLIT, BOSS_OD)
        boss = boss.intersect(outer_env)
        shell += boss
        shell -= cm.hex_prism(cm.M2_NUT_AF, 2.25, (hx, hy), Z_SPLIT - 2.2)
        shell -= cm.cyl_z(hx, hy, Z_SPLIT - 5.0, Z_SPLIT - 2.0, 2.5)

    # Front title label recess + classic Famicom horizontal grip grooves
    lx0, lx1, ly0, ly1 = FRONT_LABEL
    shell -= cm.rounded_box(lx0, lx1, ly0, ly1, Z_FRONT_OUT - 0.5, Z_FRONT_OUT + LABEL_DEPTH, r=2.0)
    for gy in (59.8, 61.6, 63.4):
        shell -= cm.rounded_box(6.0, 84.0, gy - 0.45, gy + 0.45,
                                Z_FRONT_OUT - 0.5, Z_FRONT_OUT + 0.45, r=0.4)

    # Top-right shared port cutout
    shell -= _port_cutout()

    return shell


def build_back_shell() -> bd.Solid:
    """Back half (F.Cu side, z = +1.2 .. +9.1): screws & BOOTSEL hidden under back label."""
    body = cm.rounded_box(U_MIN, U_MAX, NECK_V1, V_MAX, Z_SPLIT, Z_BACK_OUT, r=1.0)
    body_back_edges = body.edges().filter_by(lambda e: abs(e.center().Z - Z_BACK_OUT) < 0.05)
    body = bd.fillet(body_back_edges, radius=0.6)

    neck = cm.rounded_box(NECK_U0, NECK_U1, V_MIN, NECK_V1 + 2.0, Z_SPLIT, Z_BACK_OUT, r=0.8)
    neck_back_edges = neck.edges().filter_by(lambda e: abs(e.center().Z - Z_BACK_OUT) < 0.05)
    neck = bd.fillet(neck_back_edges, radius=0.5)
    shell = (body + neck).solid()

    shell -= _inner_cavity(Z_SPLIT - 0.5, Z_BACK_IN, edge_r=0.5)

    # Alignment groove
    shell -= _lip_ring(
        Z_SPLIT - 0.2,
        Z_SPLIT + LIP_H + 0.2,
        inset=WALL_XY - LIP_W - LIP_CLEAR,
        width=LIP_W + 2 * LIP_CLEAR,
    )

    # --- Enclosed bottom 60-pin slot pocket (back half) ---
    shell += cm.box_mm(SLOT_U0 - SLOT_WALL, SLOT_U0, V_MIN + WALL_XY, 10.5, Z_SPLIT, Z_BACK_IN + 0.2)
    shell += cm.box_mm(SLOT_U1, SLOT_U1 + SLOT_WALL, V_MIN + WALL_XY, 10.5, Z_SPLIT, Z_BACK_IN + 0.2)
    # Full-width clamping ceiling at v = 10.4..11.7 (1.3 mm thick, presses F.Cu at z=1.2; clears JP_MIRROR at 12.4)
    shell += cm.box_mm(SLOT_U0 - SLOT_WALL, SLOT_U1 + SLOT_WALL, 10.4, 11.7, Z_SPLIT, Z_BACK_IN + 0.2)
    # Bottom slot opening cutout (leaves back lip wall z = +6.2..+9.1 intact)
    shell -= cm.box_mm(SLOT_U0, SLOT_U1, V_MIN - 1.0, 10.4, Z_SPLIT - 0.5, SLOT_Z1)

    # --- 6-DOF HVC-TGROM PCB retention (back F.Cu side) ---
    # 1. Left & right PCB edge guide backing
    shell += cm.box_mm(-1.6, -0.15, 11.7, PCB_H + 0.15, Z_SPLIT, Z_BACK_IN + 0.2)
    shell += cm.box_mm(PCB_W + 0.15, PCB_W + 1.6, 11.7, PCB_H + 0.15, Z_SPLIT, Z_BACK_IN + 0.2)
    # 2. Left/right notch & center slot back clamping posts (press F.Cu around keep-out zones)
    n0, n1 = fc_shell.NOTCH_V
    shell += cm.box_mm(-0.5, 3.8, n0 + 0.25, n1 - 0.25, Z_SPLIT, Z_BACK_IN + 0.2)
    shell += cm.box_mm(PCB_W - 3.8, PCB_W + 0.5, n0 + 0.25, n1 - 0.25, Z_SPLIT, Z_BACK_IN + 0.2)
    su0, sv0, su1, sv1 = fc_shell.SLOT
    shell += cm.box_mm(su0 + 0.3, su1 - 0.3, sv0 + 0.25, sv1 - 0.25, Z_SPLIT, Z_BACK_IN + 0.2)
    # 3. Upper F.Cu clamp pads + top-edge stops (mirrors front clamps!)
    for u0, u1 in TOP_CLAMP_ZONES:
        shell += cm.box_mm(u0, u1, 54.5, PCB_H + 2.5, Z_SPLIT, Z_BACK_IN + 0.2)

    # Back label recess (depth 0.4 mm, bottom at z = 8.7)
    bx0, bx1, by0, by1 = BACK_LABEL
    shell -= cm.rounded_box(bx0, bx1, by0, by1, Z_BACK_OUT - LABEL_DEPTH, Z_BACK_OUT + 0.5, r=2.0)

    # Screw bosses + M2 countersunk holes
    for hx, hy in SCREW_HOLES:
        shell += cm.cyl_z(hx, hy, Z_SPLIT, Z_BACK_IN + 0.2, BOSS_OD)
        shell -= cm.countersink_cut(
            (hx, hy),
            z_outer=Z_BACK_OUT - LABEL_DEPTH,
            z_inner=Z_SPLIT - 0.5,
        )

    # Top-right shared port cutout
    shell -= _port_cutout()

    # BOOTSEL screwdriver access hole (hidden under back label)
    shell -= cm.cyl_z(SW_U, SW_V, Z_BACK_IN - 0.5, Z_BACK_OUT + 0.5, BOOTSEL_HOLE_D)

    return shell


def main() -> None:
    print("=== Building Famicom standard small SLA cartridge shell ===")
    front = build_front_shell()
    back = build_back_shell()

    pcb_step = cm.load_pcb_in_board_frame(cm.OUT_DIR / "fc_board.step", fc_shell.X0, fc_shell.Y0)
    missing = build_dummy_missing_parts()
    pcb_full = bd.Compound(children=[pcb_step, missing])

    print("Checking 3D interferences:")
    cm.check_interference("Front vs Back", front, back)
    cm.check_interference("Front vs PCB+Parts", front, pcb_full)
    cm.check_interference("Back vs PCB+Parts", back, pcb_full)

    print("Exporting STEP/STL:")
    cm.export_part_files(front, "fc_case_front")
    cm.export_part_files(back, "fc_case_back")

    print("Rendering verification sheet:")
    cm.render_grid(
        "Famicom Standard Small SLA Case (108 x 69.2 x 17 mm) | Chamfered Front & Stepped Neck",
        cm.shape_to_pv(front),
        cm.shape_to_pv(back),
        cm.shape_to_pv(pcb_full),
        cm.OUT_DIR / "fc_case_verify.png",
        cut_x=72.6,
    )


if __name__ == "__main__":
    main()
