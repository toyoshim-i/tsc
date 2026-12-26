"""MSX Konami-style SLA cartridge shell for TSC MSX cartridge.

Coordinate system: board frame (u, v, z) matching hw/msx-cartridge/tools/shell.py
  u: 0..65.44 (left to right viewed from F.Cu / back side)
  v: 0..63.0  (finger tip to top edge)
  z: 0.0 = B.Cu (front / title label side), 1.6 = F.Cu (back / component & caution label side)

Key mechanical design:
  - Standard Konami-style outer dimensions: 109.0 x 69.0 x 16.0 mm
  - PCB centered in Z thickness: PCB center z=0.8 is exact midpoint of [-7.2, +8.8]
  - Enclosed bottom slot pocket (side partition walls + full-width clamping ceiling at v=9.5..11.0)
  - 6-DOF rigid PCB retention:
      * Full-width bottom sandwich clamp at v=9.5..11.0
      * Two M2x12 screw bosses + d4.4 locating pins through PCB holes
      * Dual-sided upper clamps + top-edge insertion stops at u=[15.5..21.5] & [35.0..48.0]
      * Left/right PCB edge guide channels + right-edge sandwich clamp
  - 3.5 mm audio jack (J_LINE) opening on top-left wall
  - Internal USB-C plug space (~20 mm right of PCB) + d5.0 mm split cable exit on right wall
  - BOOTSEL driver access hole (d3.5 mm) on back shell, hidden under back label
"""

from __future__ import annotations

import sys
from pathlib import Path

import build123d as bd

import common as cm

MSX_TOOLS = Path(__file__).resolve().parent.parent / "msx-cartridge" / "tools"
sys.path.insert(0, str(MSX_TOOLS))
import shell as msx_shell  # noqa: E402
import placement as msx_place  # noqa: E402


# --- Outer Konami-style dimensions (mm) ---
PCB_W = msx_shell.W           # 65.44
PCB_H = msx_shell.H           # 63.0
PCB_T = 1.6                   # PCB center is at z = +0.8

U_CENTER = PCB_W / 2.0        # 32.72
CASE_W = 109.0
U_MIN = U_CENTER - CASE_W / 2.0   # -21.78
U_MAX = U_CENTER + CASE_W / 2.0   # +87.22

V_MIN = -2.0                  # 2.0 mm skirt below finger tip (MSX Datapack Fig. 1.30)
V_MAX = 67.4                  # total height = 69.4 mm (MSX Datapack Fig. 1.30)

# PCB centered in total thickness 16.0 mm: [-7.2, +8.8], midpoint = +0.8 = PCB_T / 2
Z_SPLIT = PCB_T               # 1.6 (parting line at F.Cu)
Z_FRONT_OUT = -7.2
Z_BACK_OUT = 8.8

WALL_XY = 2.0
WALL_Z = 1.6
Z_FRONT_IN = Z_FRONT_OUT + WALL_Z  # -5.6
Z_BACK_IN = Z_BACK_OUT - WALL_Z    # +7.2 (clears PJ-320D top at 1.6+5.0=6.6 by 0.6 mm)

# --- Screw & boss positions (from MSX PCB mounting holes) ---
SCREW_HOLES = [
    msx_shell.HOLES[0][0],    # (4.64, 20.80)
    msx_shell.HOLES[1][0],    # (60.80, 16.00)
]
BOSS_OD = 7.2                 # <= 2 * BOSS_R (8.0)
PIN_OD = 4.4                  # fits d4.7 PCB hole with 0.15 mm radial clearance

# --- Connector & switch positions from placement.py ---
J_LINE_U, J_LINE_V, _ = msx_place.PLACE["J_LINE"]        # (6.2, 55.8)
J_USB_U, J_USB_V, _ = msx_place.PLACE["USB.J_USB"]       # (60.9, 50.0)
SW_U, SW_V, _ = msx_place.PLACE["MCU.SW_BOOTSEL"]        # (53.5, 59.0)

AUDIO_Z = PCB_T + 2.5         # PJ-320D barrel center = 4.1 mm
AUDIO_HOLE_D = 7.2            # clears d5.0 barrel + 3.5 mm plug boot
CABLE_HOLE_D = 5.0            # split cable exit at right wall
BOOTSEL_HOLE_D = 3.5          # screwdriver access hole hidden under back label

# --- MSX Datapack Fig. 1.30 standard left-side (front view) alignment & lock holes ---
# Front-view left = +u side in F.Cu board frame: 46.0 mm from cartridge centerline
SPEC_HOLE_U = U_CENTER + 46.0          # 78.72 mm
LOCK_HOLE_V = V_MIN + 18.5             # 16.5 mm (18.5 mm from bottom edge)
LOCK_HOLE_D = 7.0                      # d7 through-hole (front to back)
LOCK_SLEEVE_OD = 10.2                  # 1.6 mm wall around d7 hole sealing interior
GUIDE_HOLE_D = 5.0                     # d5 x 11 mm deep bottom guide hole
GUIDE_HOLE_DEPTH = 11.0
GUIDE_SLEEVE_OD = 8.4                  # 1.7 mm wall around d5 hole sealing interior
PCB_Z_CENTER = PCB_T / 2.0             # +0.8 mm

# --- Label recesses (depth 0.4 mm -> leaves 1.2 mm wall thickness) ---
LABEL_DEPTH = 0.4
FRONT_LABEL = (U_MIN + 10.0, SPEC_HOLE_U - LOCK_HOLE_D / 2.0 - 2.0, 15.0, 58.0)  # clear of d7 lock hole
BACK_LABEL = (-2.0, 67.44, 11.5, 63.0)                    # 69.44 x 51.5 mm

# --- Bottom MSX 50-pin enclosed slot pocket (MSX Datapack Fig. 1.30) ---
# Standard 88 mm opening: u_center - 48.0 .. u_center + 40.0 (leaves wall before 46 mm guide hole)
SLOT_U0, SLOT_U1 = U_CENTER - 48.0, U_CENTER + 40.0   # -15.28 .. 72.72 (88.0 mm wide)
SLOT_V1 = 9.5                          # stops at clamping ceiling
SLOT_WALL = 1.8                        # partition wall around slot pocket
SLOT_Z0, SLOT_Z1 = -4.6, 6.2           # 10.8 mm thick, centered around PCB z=0.8 (±5.4)

# --- Lip & groove at parting line ---
LIP_W = 0.9
LIP_H = 0.9
LIP_CLEAR = 0.15

# --- Component-free upper clamp zones on MSX PCB ---
TOP_CLAMP_ZONES = [
    (16.0, 21.0),             # between R_BLEED (12.7) and C_IOVDD1 (24.0)
    (36.0, 47.0),             # between C_IOVDD8 (31.5) and SW_BOOTSEL (53.5)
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
        J_USB_U - 2.25, J_USB_U + 5.05,
        J_USB_V - 4.47, J_USB_V + 4.47,
        PCB_T, PCB_T + 3.16,
    ))
    parts.append(cm.box_mm(
        SW_U - 2.55, SW_U + 2.55,
        SW_V - 2.55, SW_V + 2.55,
        PCB_T, PCB_T + 1.5,
    ))
    return bd.Compound(children=parts)


def _outer_block(z0: float, z1: float, edge_r: float = 2.5) -> bd.Solid:
    return cm.rounded_box(U_MIN, U_MAX, V_MIN, V_MAX, z0, z1, r=edge_r)


def _inner_cavity(z0: float, z1: float, edge_r: float = 1.2) -> bd.Solid:
    return cm.rounded_box(
        U_MIN + WALL_XY, U_MAX - WALL_XY,
        V_MIN + WALL_XY, V_MAX - WALL_XY,
        z0, z1, r=edge_r,
    )


def _lip_ring(z0: float, z1: float, inset: float, width: float) -> bd.Solid:
    outer = cm.rounded_box(
        U_MIN + inset, U_MAX - inset,
        V_MIN + inset, V_MAX - inset,
        z0, z1, r=max(2.5 - inset, 0.5),
    )
    inner = cm.rounded_box(
        U_MIN + inset + width, U_MAX - inset - width,
        V_MIN + inset + width, V_MAX - inset - width,
        z0 - 0.1, z1 + 0.1, r=max(2.5 - inset - width, 0.4),
    )
    ring = outer - inner
    ring -= cm.box_mm(SLOT_U0 - 1.0, SLOT_U1 + 1.0, V_MIN - 1.0, V_MIN + WALL_XY + 1.0, z0 - 0.5, z1 + 0.5)
    ring -= cm.box_mm(U_MAX - WALL_XY - 1.0, U_MAX + 1.0, J_USB_V - 4.0, J_USB_V + 4.0, z0 - 0.5, z1 + 0.5)
    return ring


def build_front_shell() -> bd.Solid:
    """Front half (B.Cu side, z = -7.2 .. +1.6): clean title face, captive M2 nuts."""
    shell = _outer_block(Z_FRONT_OUT, Z_SPLIT)
    front_edges = shell.edges().filter_by(lambda e: abs(e.center().Z - Z_FRONT_OUT) < 0.05)
    shell = bd.fillet(front_edges, radius=0.9)
    shell -= _inner_cavity(Z_FRONT_IN, Z_SPLIT + 0.5)

    # Alignment lip
    shell += _lip_ring(Z_SPLIT, Z_SPLIT + LIP_H, inset=WALL_XY - LIP_W, width=LIP_W)

    # --- Enclosed bottom slot pocket (seals side wings & frames connector entry) ---
    # Left & right vertical partition walls from bottom face to v=11.0
    shell += cm.box_mm(SLOT_U0 - SLOT_WALL, SLOT_U0, V_MIN + WALL_XY, 11.0, Z_FRONT_IN - 0.2, Z_SPLIT)
    shell += cm.box_mm(SLOT_U1, SLOT_U1 + SLOT_WALL, V_MIN + WALL_XY, 11.0, Z_FRONT_IN - 0.2, Z_SPLIT)
    # Full-width clamping ceiling at v = 9.5..11.0 (supports B.Cu at z = 0.0 and closes pocket)
    shell += cm.box_mm(SLOT_U0 - SLOT_WALL, SLOT_U1 + SLOT_WALL, 9.5, 11.0, Z_FRONT_IN - 0.2, 0.0)
    # Close the gap between PCB edges (0..65.44) and pocket side walls at v=9.5..11.0
    shell += cm.box_mm(SLOT_U0 - SLOT_WALL, -0.15, 9.5, 11.0, 0.0, Z_SPLIT)
    shell += cm.box_mm(PCB_W + 0.15, SLOT_U1 + SLOT_WALL, 9.5, 11.0, 0.0, Z_SPLIT)
    # Bottom slot opening cutout (leaves front lip wall at z = -7.2..-4.6 intact)
    shell -= cm.box_mm(SLOT_U0, SLOT_U1, V_MIN - 1.0, SLOT_V1, SLOT_Z0, Z_SPLIT + LIP_H + 1.0)

    # --- 6-DOF PCB retention (front B.Cu side) ---
    # 1. Left & right PCB edge guide channels (zero lateral play)
    shell += cm.box_mm(-2.0, -0.15, 11.0, 63.15, Z_FRONT_IN - 0.2, Z_SPLIT)
    shell += cm.box_mm(PCB_W + 0.15, PCB_W + 2.0, 11.0, 42.0, Z_FRONT_IN - 0.2, Z_SPLIT)
    # Right-edge B.Cu support pad matching back clamp (component-free zone u=62.5..65.44, v=26..40)
    shell += cm.box_mm(62.5, PCB_W, 26.0, 40.0, Z_FRONT_IN - 0.2, 0.0)
    # 2. Upper B.Cu clamp pads + top-edge insertion stops (resist slot insertion force!)
    for u0, u1 in TOP_CLAMP_ZONES:
        # Clamp pad supporting B.Cu at z=0.0
        shell += cm.box_mm(u0, u1, 60.5, PCB_H, Z_FRONT_IN - 0.2, 0.0)
        # Solid stop wall behind PCB top edge (v=63.15..65.5) transferring load to top wall
        shell += cm.box_mm(u0, u1, PCB_H + 0.15, V_MAX - WALL_XY + 0.2, Z_FRONT_IN - 0.2, Z_SPLIT)

    # 3. Screw bosses with captive M2 hex nut pockets
    for hx, hy in SCREW_HOLES:
        shell += cm.cyl_z(hx, hy, Z_FRONT_IN - 0.2, 0.0, BOSS_OD)
        shell -= cm.hex_prism(cm.M2_NUT_AF, 2.25, (hx, hy), -2.2)
        shell -= cm.cyl_z(hx, hy, -4.6, -2.0, 2.5)

    # Front title label recess + Konami grip grooves (clear of d7 lock hole at u=78.72, v=16.5)
    lx0, lx1, ly0, ly1 = FRONT_LABEL
    shell -= cm.rounded_box(lx0, lx1, ly0, ly1, Z_FRONT_OUT - 0.5, Z_FRONT_OUT + LABEL_DEPTH, r=2.0)
    for gy in (60.5, 62.5, 64.5):
        shell -= cm.rounded_box(U_MIN + 10.0, U_MAX - 10.0, gy - 0.45, gy + 0.45,
                                Z_FRONT_OUT - 0.5, Z_FRONT_OUT + 0.45, r=0.4)

    # --- MSX Datapack Fig. 1.30 d7 through-hole & d5x11 bottom guide hole (front half) ---
    # Sealed sleeve around d7 lock hole (u=78.72, v=16.5)
    shell += cm.cyl_z(SPEC_HOLE_U, LOCK_HOLE_V, Z_FRONT_IN - 0.2, Z_SPLIT, LOCK_SLEEVE_OD)
    shell -= cm.cyl_z(SPEC_HOLE_U, LOCK_HOLE_V, Z_FRONT_OUT - 1.0, Z_SPLIT + 1.0, LOCK_HOLE_D)
    # Sealed sleeve around d5 x 11 mm bottom guide hole (u=78.72, z=0.8, v=-2.0..9.0)
    shell += cm.box_mm(
        SPEC_HOLE_U - GUIDE_SLEEVE_OD / 2.0, SPEC_HOLE_U + GUIDE_SLEEVE_OD / 2.0,
        V_MIN + WALL_XY, V_MIN + GUIDE_HOLE_DEPTH + 1.6,
        Z_FRONT_IN - 0.2, Z_SPLIT,
    )
    shell -= cm.cyl_y(SPEC_HOLE_U, V_MIN - 1.0, V_MIN + GUIDE_HOLE_DEPTH, PCB_Z_CENTER, GUIDE_HOLE_D)

    # Right wall USB cable split exit hole (lower half at z=1.6)
    shell -= cm.cyl_x(U_MAX - WALL_XY - 1.0, U_MAX + 1.0, J_USB_V, Z_SPLIT, CABLE_HOLE_D)

    # Top wall 3.5 mm audio jack hole (clears z < 1.6 if radius reaches)
    shell -= cm.cyl_y(J_LINE_U, V_MAX - WALL_XY - 1.0, V_MAX + 1.0, AUDIO_Z, AUDIO_HOLE_D)

    return shell


def build_back_shell() -> bd.Solid:
    """Back half (F.Cu side, z = +1.6 .. +8.8): screws & BOOTSEL hidden under back label."""
    shell = _outer_block(Z_SPLIT, Z_BACK_OUT)
    back_edges = shell.edges().filter_by(lambda e: abs(e.center().Z - Z_BACK_OUT) < 0.05)
    shell = bd.fillet(back_edges, radius=0.9)
    shell -= _inner_cavity(Z_SPLIT - 0.5, Z_BACK_IN)

    # Alignment groove
    shell -= _lip_ring(
        Z_SPLIT - 0.2,
        Z_SPLIT + LIP_H + 0.2,
        inset=WALL_XY - LIP_W - LIP_CLEAR,
        width=LIP_W + 2 * LIP_CLEAR,
    )

    # --- Enclosed bottom slot pocket (back half) ---
    shell += cm.box_mm(SLOT_U0 - SLOT_WALL, SLOT_U0, V_MIN + WALL_XY, 11.0, Z_SPLIT, Z_BACK_IN + 0.2)
    shell += cm.box_mm(SLOT_U1, SLOT_U1 + SLOT_WALL, V_MIN + WALL_XY, 11.0, Z_SPLIT, Z_BACK_IN + 0.2)
    # Full-width clamping ceiling at v = 9.5..11.0 (presses F.Cu at z = 1.6; component keep-out zone)
    shell += cm.box_mm(SLOT_U0 - SLOT_WALL, SLOT_U1 + SLOT_WALL, 9.5, 11.0, Z_SPLIT, Z_BACK_IN + 0.2)
    # Bottom slot opening cutout (leaves back lip wall at z = +6.2..+8.8 intact)
    shell -= cm.box_mm(SLOT_U0, SLOT_U1, V_MIN - 1.0, SLOT_V1, Z_SPLIT - 0.5, SLOT_Z1)

    # --- 6-DOF PCB retention (back F.Cu side) ---
    # 1. Upper F.Cu clamp pads + top-edge stops (mirrors front clamps to sandwich PCB rigidly)
    for u0, u1 in TOP_CLAMP_ZONES:
        shell += cm.box_mm(u0, u1, 60.5, V_MAX - WALL_XY - LIP_CLEAR, Z_SPLIT, Z_BACK_IN + 0.2)
    # 2. Right-edge F.Cu clamp pad (component-free zone u=62.5..65.44, v=26..40)
    shell += cm.box_mm(62.5, PCB_W + 2.0, 26.0, 40.0, Z_SPLIT, Z_BACK_IN + 0.2)
    # 3. Left-edge guide backing (u=-2.0..-0.15, v=11..63.15)
    shell += cm.box_mm(-2.0, -0.15, 11.0, 63.15, Z_SPLIT, Z_BACK_IN + 0.2)

    # Back label recess (depth 0.4 mm, bottom at z = 8.4)
    bx0, bx1, by0, by1 = BACK_LABEL
    shell -= cm.rounded_box(bx0, bx1, by0, by1, Z_BACK_OUT - LABEL_DEPTH, Z_BACK_OUT + 0.5, r=2.0)

    # Screw bosses + PCB locating pins + M2 countersunk holes
    for hx, hy in SCREW_HOLES:
        shell += cm.cyl_z(hx, hy, Z_SPLIT, Z_BACK_IN + 0.2, BOSS_OD)
        shell += cm.cyl_z(hx, hy, 0.2, Z_SPLIT + 0.1, PIN_OD)
        shell -= cm.countersink_cut(
            (hx, hy),
            z_outer=Z_BACK_OUT - LABEL_DEPTH,
            z_inner=0.0,
        )

    # --- MSX Datapack Fig. 1.30 d7 through-hole & d5x11 bottom guide hole (back half) ---
    shell += cm.cyl_z(SPEC_HOLE_U, LOCK_HOLE_V, Z_SPLIT, Z_BACK_IN + 0.2, LOCK_SLEEVE_OD)
    shell -= cm.cyl_z(SPEC_HOLE_U, LOCK_HOLE_V, Z_SPLIT - 1.0, Z_BACK_OUT + 1.0, LOCK_HOLE_D)
    shell += cm.box_mm(
        SPEC_HOLE_U - GUIDE_SLEEVE_OD / 2.0, SPEC_HOLE_U + GUIDE_SLEEVE_OD / 2.0,
        V_MIN + WALL_XY, V_MIN + GUIDE_HOLE_DEPTH + 1.6,
        Z_SPLIT, Z_BACK_IN + 0.2,
    )
    shell -= cm.cyl_y(SPEC_HOLE_U, V_MIN - 1.0, V_MIN + GUIDE_HOLE_DEPTH, PCB_Z_CENTER, GUIDE_HOLE_D)

    # Top wall 3.5 mm audio jack hole
    shell -= cm.cyl_y(J_LINE_U, V_MAX - WALL_XY - 1.0, V_MAX + 1.0, AUDIO_Z, AUDIO_HOLE_D)

    # Right wall USB cable split exit hole (upper half at z=1.6)
    shell -= cm.cyl_x(U_MAX - WALL_XY - 1.0, U_MAX + 1.0, J_USB_V, Z_SPLIT, CABLE_HOLE_D)

    # BOOTSEL screwdriver access hole (hidden under back label)
    shell -= cm.cyl_z(SW_U, SW_V, Z_BACK_IN - 0.5, Z_BACK_OUT + 0.5, BOOTSEL_HOLE_D)

    return shell


def main() -> None:
    print("=== Building MSX Konami-style SLA cartridge shell ===")
    front = build_front_shell()
    back = build_back_shell()

    pcb_step = cm.load_pcb_in_board_frame(cm.OUT_DIR / "msx_board.step", msx_shell.X0, msx_shell.Y0)
    missing = build_dummy_missing_parts()
    pcb_full = bd.Compound(children=[pcb_step, missing])

    print("Checking 3D interferences:")
    cm.check_interference("Front vs Back", front, back)
    cm.check_interference("Front vs PCB+Parts", front, pcb_full)
    cm.check_interference("Back vs PCB+Parts", back, pcb_full)

    print("Exporting STEP/STL:")
    cm.export_part_files(front, "msx_case_front")
    cm.export_part_files(back, "msx_case_back")

    print("Rendering verification sheet:")
    cm.render_grid(
        "MSX Konami-style SLA Case (109 x 69 x 16 mm) | Centered PCB & Enclosed Slot",
        cm.shape_to_pv(front),
        cm.shape_to_pv(back),
        cm.shape_to_pv(pcb_full),
        cm.OUT_DIR / "msx_case_verify.png",
        cut_y=50.0,
    )


if __name__ == "__main__":
    main()
