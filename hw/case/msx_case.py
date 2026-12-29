"""MSX Konami-style SLA cartridge shell for TSC MSX cartridge (Rev 2 L-wing).

Coordinate system: board frame (u, v, z) matching hw/msx-cartridge/tools/shell.py
  u: 0..65.44 (finger section), 0..83.80 (Rev 2 upper-right L-wing at v=26..63)
  v: 0..63.0  (finger tip to top edge)
  z: 0.0 = B.Cu (front / title label side), 1.6 = F.Cu (back / component & caution label side)

Key mechanical design:
  - Standard Konami-style outer dimensions: 109.0 x 69.4 x 16.0 mm
  - PCB centered in Z thickness: PCB center z=0.8 is exact midpoint of [-7.2, +8.8]
  - Enclosed bottom slot pocket (side partition walls + full-width clamping ceiling at v=9.5..11.0)
  - 6-DOF rigid PCB retention:
      * Full-width bottom sandwich clamp at v=9.5..11.0
      * Two M2x12 screw bosses + d4.4 locating pins through PCB holes
      * Dual-sided upper clamps + top-edge insertion stops at u=[16.5..22.5], [35.0..46.5], [70.0..79.0]
      * Left, lower-right (v<26), L-wing bottom-step & L-wing right-edge PCB guides
      * L-wing lower-right sandwich clamp at u=[74.0..83.4], v=[26.5..38.0]
  - 3.5 mm audio jack (J_LINE) opening on top-left wall
  - Two shell variants for the recessed right-edge USB-C receptacle (front lip at u=84.50,
    0.72 mm inside inner right wall u=85.22, 2.72 mm inside outer right wall u=87.22):
      * Product variant (msx_case_front / msx_case_back): completely closed right wall
      * Dev variant (msx_case_front_dev / msx_case_back_dev): 13.0 x 7.6 mm rounded USB-C plug window
  - BOOTSEL driver access hole (d3.5 mm) on back shell, hidden under back label
"""

from __future__ import annotations

import sys
from pathlib import Path

import build123d as bd

import common as cm

MSX_DIR = Path(__file__).resolve().parent.parent / "msx-cartridge"
MSX_TOOLS = MSX_DIR / "tools"
sys.path.insert(0, str(MSX_TOOLS))
import shell as msx_shell  # noqa: E402
from sexpr import find, find_all, parse  # noqa: E402


def _load_connector_positions() -> tuple[tuple[float, float], tuple[float, float], tuple[float, float]]:
    """Read exact J_LINE, J_USB, SW_BOOTSEL (u, v) centers from board.kicad_pcb."""
    pcb_path = MSX_DIR / "board.kicad_pcb"
    pos: dict[str, tuple[float, float]] = {}
    if pcb_path.exists():
        board = parse(pcb_path.read_text())
        for g in board:
            if not (isinstance(g, list) and g and g[0] == "footprint"):
                continue
            fp = str(g[1])
            at = find(g, "at")
            if not at:
                continue
            u, v = msx_shell.from_kicad(float(at[1]), float(at[2]))
            if "PJ-320D" in fp:
                pos["J_LINE"] = (u, v)
            elif "USB_C_Receptacle" in fp:
                pos["J_USB"] = (u, v)
            elif "SW_Push_1P1T" in fp:
                pos["SW_BOOTSEL"] = (u, v)
    return (
        pos.get("J_LINE", (6.20, 55.80)),
        pos.get("J_USB", (79.45, 50.00)),
        pos.get("SW_BOOTSEL", (53.50, 59.00)),
    )


# --- Outer Konami-style dimensions (mm) ---
PCB_W = msx_shell.W           # 65.44 (finger section)
PCB_W_WING = msx_shell.W_WING # 83.80 (Rev 2 upper-right L-wing)
PCB_V_WING = msx_shell.V_WING # 26.00 (L-wing bottom edge)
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

# --- Connector & switch positions synced from board.kicad_pcb ---
(J_LINE_U, J_LINE_V), (J_USB_U, J_USB_V), (SW_U, SW_V) = _load_connector_positions()

AUDIO_Z = PCB_T + 2.5         # PJ-320D barrel center = 4.1 mm
AUDIO_HOLE_D = 7.2            # clears d5.0 barrel + 3.5 mm plug boot
BOOTSEL_HOLE_D = 3.5          # screwdriver access hole hidden under back label

# --- Dev variant right-wall USB-C plug opening ---
USB_Z = PCB_T + 1.58          # TYPE-C-31-M-12 center = 3.18 mm (top 4.76 mm)
USB_WIN_W = 13.0              # V span (clears USB-C plug overmold <= 12.4 mm)
USB_WIN_H = 7.6               # Z span (clears plug overmold <= 6.8 mm, inside [-5.6..+7.2])
USB_WIN_R = 2.0               # corner radius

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
SLOT_U0, SLOT_U1 = U_CENTER - 48.0, U_CENTER + 40.0   # -15.28 .. 72.72 (88.0 mm wide)
SLOT_V1 = 9.5                          # stops at clamping ceiling
SLOT_WALL = 1.8                        # partition wall around slot pocket
SLOT_Z0, SLOT_Z1 = -4.6, 6.2           # 10.8 mm thick, centered around PCB z=0.8 (+/-5.4)

# --- Lip & groove at parting line ---
LIP_W = 0.9
LIP_H = 0.9
LIP_CLEAR = 0.15

# --- Component-free upper clamp zones on MSX Rev 2 PCB (v = 60.5..63.0) ---
TOP_CLAMP_ZONES = [
    (16.5, 22.5),             # between R_BLEED (12.8) and C_VREG_AVDD (28.8)
    (35.0, 46.5),             # above U3/TP1, left of SW_BOOTSEL (53.5)
    (70.0, 79.0),             # L-wing top clamp right of D2/C1, above J_USB (v<=54.5)
]

# --- Component-free L-wing lower-right sandwich clamp zone ---
WING_CLAMP_U = (74.0, 83.4)
WING_CLAMP_V = (26.5, 38.0)


def build_dummy_missing_parts() -> bd.Compound:
    """Build accurate 3D bounding solids for components missing from KiCad STEP."""
    parts = []
    # PJ-320D 3.5 mm stereo jack (rot=270, nose facing +v top wall)
    parts.append(cm.box_mm(
        J_LINE_U - 3.05, J_LINE_U + 3.05,
        J_LINE_V - 4.2, J_LINE_V + 7.2,
        PCB_T, PCB_T + 5.0,
    ))
    parts.append(cm.cyl_y(J_LINE_U, J_LINE_V + 7.2, J_LINE_V + 9.2, AUDIO_Z, 5.0))
    # HRO TYPE-C-31-M-12 USB-C receptacle (rot=90, mouth facing +u right wall)
    parts.append(cm.box_mm(
        J_USB_U - 2.25, J_USB_U + 5.05,
        J_USB_V - 4.47, J_USB_V + 4.47,
        PCB_T, PCB_T + 3.16,
    ))
    # XKB TS-1187A BOOTSEL tactile switch
    parts.append(cm.box_mm(
        SW_U - 2.55, SW_U + 2.55,
        SW_V - 2.55, SW_V + 2.55,
        PCB_T, PCB_T + 1.5,
    ))
    return bd.Compound(children=parts)


def _usb_window_cut() -> bd.Solid:
    """Rounded rectangular cutout through right wall for dev USB-C plug access."""
    with bd.BuildPart() as p:
        with bd.BuildSketch(bd.Plane.YZ.offset(U_MAX - WALL_XY - 1.5)):
            with bd.Locations((J_USB_V, USB_Z)):
                bd.RectangleRounded(USB_WIN_W, USB_WIN_H, USB_WIN_R)
        bd.extrude(amount=WALL_XY + 3.0)
    return p.part.solid()


def _outer_block(z0: float, z1: float, edge_r: float = 2.5) -> bd.Solid:
    return cm.rounded_box(U_MIN, U_MAX, V_MIN, V_MAX, z0, z1, r=edge_r)


def _inner_cavity(z0: float, z1: float, edge_r: float = 1.2) -> bd.Solid:
    return cm.rounded_box(
        U_MIN + WALL_XY, U_MAX - WALL_XY,
        V_MIN + WALL_XY, V_MAX - WALL_XY,
        z0, z1, r=edge_r,
    )


def _lip_ring(z0: float, z1: float, inset: float, width: float, usb_window: bool) -> bd.Solid:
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
    if usb_window:
        half_w = USB_WIN_W / 2.0 + 0.5
        ring -= cm.box_mm(
            U_MAX - WALL_XY - 1.0, U_MAX + 1.0,
            J_USB_V - half_w, J_USB_V + half_w,
            z0 - 0.5, z1 + 0.5,
        )
    return ring


def build_front_shell(usb_window: bool = False) -> bd.Solid:
    """Front half (B.Cu side, z = -7.2 .. +1.6): clean title face, captive M2 nuts."""
    shell = _outer_block(Z_FRONT_OUT, Z_SPLIT)
    front_edges = shell.edges().filter_by(lambda e: abs(e.center().Z - Z_FRONT_OUT) < 0.05)
    shell = bd.fillet(front_edges, radius=0.9)
    shell -= _inner_cavity(Z_FRONT_IN, Z_SPLIT + 0.5)

    # Alignment lip
    shell += _lip_ring(Z_SPLIT, Z_SPLIT + LIP_H, inset=WALL_XY - LIP_W, width=LIP_W, usb_window=usb_window)

    # --- Enclosed bottom slot pocket ---
    shell += cm.box_mm(SLOT_U0 - SLOT_WALL, SLOT_U0, V_MIN + WALL_XY, 11.0, Z_FRONT_IN - 0.2, Z_SPLIT)
    shell += cm.box_mm(SLOT_U1, SLOT_U1 + SLOT_WALL, V_MIN + WALL_XY, 11.0, Z_FRONT_IN - 0.2, Z_SPLIT)
    shell += cm.box_mm(SLOT_U0 - SLOT_WALL, SLOT_U1 + SLOT_WALL, 9.5, 11.0, Z_FRONT_IN - 0.2, 0.0)
    shell += cm.box_mm(SLOT_U0 - SLOT_WALL, -0.15, 9.5, 11.0, 0.0, Z_SPLIT)
    shell += cm.box_mm(PCB_W + 0.15, SLOT_U1 + SLOT_WALL, 9.5, 11.0, 0.0, Z_SPLIT)
    shell -= cm.box_mm(SLOT_U0, SLOT_U1, V_MIN - 1.0, SLOT_V1, SLOT_Z0, Z_SPLIT + LIP_H + 1.0)

    # --- 6-DOF PCB retention (front B.Cu side) ---
    # 1. Left edge guide & lower-right edge guide (stops below L-wing fillet at v=23.85)
    shell += cm.box_mm(-2.0, -0.15, 11.0, 63.15, Z_FRONT_IN - 0.2, Z_SPLIT)
    shell += cm.box_mm(PCB_W + 0.15, PCB_W + 2.0, 11.0, PCB_V_WING - msx_shell.R_WING - 0.15, Z_FRONT_IN - 0.2, Z_SPLIT)
    # L-wing bottom-step guide (starts past R_WING fillet at u=67.59, clears d7 lock sleeve u>=73.62)
    shell += cm.box_mm(PCB_W + msx_shell.R_WING + 0.15, 72.8, 24.0, PCB_V_WING - 0.15, Z_FRONT_IN - 0.2, Z_SPLIT)
    # L-wing right-edge guides fused to right wall (below & above USB-C mouth / dev cutout)
    wing_r0, wing_r1 = PCB_W_WING + 0.15, U_MAX - WALL_XY + 0.2
    shell += cm.box_mm(wing_r0, wing_r1, PCB_V_WING, 43.0, Z_FRONT_IN - 0.2, Z_SPLIT)
    shell += cm.box_mm(wing_r0, wing_r1, 57.0, 63.15, Z_FRONT_IN - 0.2, Z_SPLIT)
    # L-wing lower-right B.Cu support pad matching back clamp
    shell += cm.box_mm(WING_CLAMP_U[0], WING_CLAMP_U[1], WING_CLAMP_V[0], WING_CLAMP_V[1], Z_FRONT_IN - 0.2, 0.0)

    # 2. Upper B.Cu clamp pads + top-edge insertion stops
    for u0, u1 in TOP_CLAMP_ZONES:
        shell += cm.box_mm(u0, u1, 60.5, PCB_H, Z_FRONT_IN - 0.2, 0.0)
        shell += cm.box_mm(u0, u1, PCB_H + 0.15, V_MAX - WALL_XY + 0.2, Z_FRONT_IN - 0.2, Z_SPLIT)

    # 3. Screw bosses with captive M2 hex nut pockets
    for hx, hy in SCREW_HOLES:
        shell += cm.cyl_z(hx, hy, Z_FRONT_IN - 0.2, 0.0, BOSS_OD)
        shell -= cm.hex_prism(cm.M2_NUT_AF, 2.25, (hx, hy), -2.2)
        shell -= cm.cyl_z(hx, hy, -4.6, -2.0, 2.5)

    # Front title label recess + Konami grip grooves
    lx0, lx1, ly0, ly1 = FRONT_LABEL
    shell -= cm.rounded_box(lx0, lx1, ly0, ly1, Z_FRONT_OUT - 0.5, Z_FRONT_OUT + LABEL_DEPTH, r=2.0)
    for gy in (60.5, 62.5, 64.5):
        shell -= cm.rounded_box(U_MIN + 10.0, U_MAX - 10.0, gy - 0.45, gy + 0.45,
                                Z_FRONT_OUT - 0.5, Z_FRONT_OUT + 0.45, r=0.4)

    # --- MSX Datapack Fig. 1.30 d7 through-hole & d5x11 bottom guide hole ---
    shell += cm.cyl_z(SPEC_HOLE_U, LOCK_HOLE_V, Z_FRONT_IN - 0.2, Z_SPLIT, LOCK_SLEEVE_OD)
    shell -= cm.cyl_z(SPEC_HOLE_U, LOCK_HOLE_V, Z_FRONT_OUT - 1.0, Z_SPLIT + 1.0, LOCK_HOLE_D)
    shell += cm.box_mm(
        SPEC_HOLE_U - GUIDE_SLEEVE_OD / 2.0, SPEC_HOLE_U + GUIDE_SLEEVE_OD / 2.0,
        V_MIN + WALL_XY, V_MIN + GUIDE_HOLE_DEPTH + 1.6,
        Z_FRONT_IN - 0.2, Z_SPLIT,
    )
    shell -= cm.cyl_y(SPEC_HOLE_U, V_MIN - 1.0, V_MIN + GUIDE_HOLE_DEPTH, PCB_Z_CENTER, GUIDE_HOLE_D)

    # Optional dev USB-C plug opening on right wall (lower slice below Z_SPLIT)
    if usb_window:
        shell -= _usb_window_cut()

    # Top wall 3.5 mm audio jack hole
    shell -= cm.cyl_y(J_LINE_U, V_MAX - WALL_XY - 1.0, V_MAX + 1.0, AUDIO_Z, AUDIO_HOLE_D)

    return shell


def build_back_shell(usb_window: bool = False) -> bd.Solid:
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
        usb_window=usb_window,
    )

    # --- Enclosed bottom slot pocket ---
    shell += cm.box_mm(SLOT_U0 - SLOT_WALL, SLOT_U0, V_MIN + WALL_XY, 11.0, Z_SPLIT, Z_BACK_IN + 0.2)
    shell += cm.box_mm(SLOT_U1, SLOT_U1 + SLOT_WALL, V_MIN + WALL_XY, 11.0, Z_SPLIT, Z_BACK_IN + 0.2)
    shell += cm.box_mm(SLOT_U0 - SLOT_WALL, SLOT_U1 + SLOT_WALL, 9.5, 11.0, Z_SPLIT, Z_BACK_IN + 0.2)
    shell -= cm.box_mm(SLOT_U0, SLOT_U1, V_MIN - 1.0, SLOT_V1, Z_SPLIT - 0.5, SLOT_Z1)

    # --- 6-DOF PCB retention (back F.Cu side) ---
    # 1. Upper F.Cu clamp pads + top-edge stops
    for u0, u1 in TOP_CLAMP_ZONES:
        shell += cm.box_mm(u0, u1, 60.5, V_MAX - WALL_XY - LIP_CLEAR, Z_SPLIT, Z_BACK_IN + 0.2)
    # 2. L-wing lower-right F.Cu clamp pad (component-free zone u=74..83.4, v=26.5..38.0)
    shell += cm.box_mm(WING_CLAMP_U[0], U_MAX - WALL_XY - LIP_CLEAR, WING_CLAMP_V[0], WING_CLAMP_V[1], Z_SPLIT, Z_BACK_IN + 0.2)
    # 3. Left-edge guide backing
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

    # --- MSX Datapack Fig. 1.30 d7 through-hole & d5x11 bottom guide hole ---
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

    # Optional dev USB-C plug opening on right wall (upper slice above Z_SPLIT)
    if usb_window:
        shell -= _usb_window_cut()

    # BOOTSEL screwdriver access hole (hidden under back label)
    shell -= cm.cyl_z(SW_U, SW_V, Z_BACK_IN - 0.5, Z_BACK_OUT + 0.5, BOOTSEL_HOLE_D)

    return shell


def _build_variant(label: str, stem_suffix: str, usb_window: bool, pcb_full: bd.Compound) -> None:
    print(f"\n=== Building MSX SLA cartridge shell ({label}) ===")
    front = build_front_shell(usb_window=usb_window)
    back = build_back_shell(usb_window=usb_window)

    print(f"Checking 3D interferences ({label}):")
    v1 = cm.check_interference(f"{label} Front vs Back", front, back)
    v2 = cm.check_interference(f"{label} Front vs PCB+Parts", front, pcb_full)
    v3 = cm.check_interference(f"{label} Back vs PCB+Parts", back, pcb_full)
    if max(v1, v2, v3) >= 1e-3 or min(v1, v2, v3) < 0:
        raise RuntimeError(f"Interference detected in {label} shell!")

    print(f"Exporting STEP/STL ({label}):")
    cm.export_part_files(front, f"msx_case_front{stem_suffix}")
    cm.export_part_files(back, f"msx_case_back{stem_suffix}")

    print(f"Rendering verification sheet ({label}):")
    cm.render_grid(
        f"MSX Konami-style SLA Case ({label}) | Rev 2 L-Wing & Recessed USB-C",
        cm.shape_to_pv(front),
        cm.shape_to_pv(back),
        cm.shape_to_pv(pcb_full),
        cm.OUT_DIR / f"msx_case_verify{stem_suffix}.png",
        cut_y=J_USB_V,
    )


def main() -> None:
    print(f"Connector centers from board: J_LINE=({J_LINE_U:.2f}, {J_LINE_V:.2f}), "
          f"J_USB=({J_USB_U:.2f}, {J_USB_V:.2f}), SW_BOOTSEL=({SW_U:.2f}, {SW_V:.2f})")
    pcb_step = cm.load_pcb_in_board_frame(cm.OUT_DIR / "msx_board.step", msx_shell.X0, msx_shell.Y0)
    missing = build_dummy_missing_parts()
    pcb_full = bd.Compound(children=[pcb_step, missing])

    _build_variant("Product - Closed Right Wall", "", usb_window=False, pcb_full=pcb_full)
    _build_variant("Dev - USB-C Plug Window", "_dev", usb_window=True, pcb_full=pcb_full)


if __name__ == "__main__":
    main()
