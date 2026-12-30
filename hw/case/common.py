"""Shared helpers for SLA cartridge shell design, verification, and rendering."""

from __future__ import annotations

import math
import os
from pathlib import Path
from typing import Iterable

import build123d as bd
import numpy as np
import pyvista as pv
import trimesh
from PIL import Image, ImageDraw, ImageFont

OUT_DIR = Path(__file__).resolve().parent / "out"
OUT_DIR.mkdir(parents=True, exist_ok=True)


# --- Standard M2 SLA hardware constants (mm) ---
M2_CLEARANCE_D = 2.3       # M2 screw shaft clearance hole
M2_CSK_TOP_D = 4.3         # M2 countersunk head diameter (DIN 965 is 3.8 + SLA margin)
M2_CSK_ANGLE = 90.0        # degrees
M2_NUT_AF = 4.25           # M2 hex nut across-flats (4.0 + 0.25 SLA clearance)
M2_NUT_H = 2.0             # M2 hex nut pocket depth (nut height is 1.6)
M2_NUT_CORNER_D = M2_NUT_AF / math.cos(math.radians(30))  # circumdiameter


def hex_prism(af: float, height: float, center_xy: tuple[float, float], z0: float) -> bd.Solid:
    """Create a regular hexagonal prism (flat-to-flat = af) from z0 to z0 + height."""
    r = af / (2.0 * math.cos(math.radians(30)))
    pts = [
        (center_xy[0] + r * math.cos(math.radians(60 * i)),
         center_xy[1] + r * math.sin(math.radians(60 * i)))
        for i in range(6)
    ]
    with bd.BuildPart() as p:
        with bd.BuildSketch(bd.Plane.XY.offset(z0)):
            bd.Polygon(*pts, align=None)
        bd.extrude(amount=height)
    return p.part.solid()


def countersink_cut(
    center_xy: tuple[float, float],
    z_outer: float,
    z_inner: float,
    shaft_d: float = M2_CLEARANCE_D,
    head_d: float = M2_CSK_TOP_D,
    extra_outer: float = 1.0,
) -> bd.Solid:
    """Create a 90-deg countersunk screw cut from z_outer (surface) towards z_inner.

    Works for either z_outer > z_inner (back shell, -Z direction) or
    z_outer < z_inner (front shell, +Z direction).
    """
    sign = -1.0 if z_outer > z_inner else 1.0
    csk_depth = (head_d - shaft_d) / 2.0
    total_len = abs(z_outer - z_inner)

    # Build along +Z from 0 then place/orient
    with bd.BuildPart() as p:
        # Outer cylinder clearance above surface
        with bd.BuildSketch(bd.Plane.XY.offset(-extra_outer)):
            bd.Circle(head_d / 2.0)
        bd.extrude(amount=extra_outer)
        # 90-degree cone from head_d at z=0 to shaft_d at z=csk_depth
        bd.Cone(
            bottom_radius=head_d / 2.0,
            top_radius=shaft_d / 2.0,
            height=csk_depth,
            align=(bd.Align.CENTER, bd.Align.CENTER, bd.Align.MIN),
        )
        # Shaft through-hole
        with bd.BuildSketch(bd.Plane.XY.offset(csk_depth)):
            bd.Circle(shaft_d / 2.0)
        bd.extrude(amount=max(total_len - csk_depth + 0.5, 0.5))

    solid = p.part.solid()
    if sign < 0:
        solid = solid.rotate(bd.Axis.X, 180)
    return solid.translate((center_xy[0], center_xy[1], z_outer))


def rounded_box(
    x0: float,
    x1: float,
    y0: float,
    y1: float,
    z0: float,
    z1: float,
    r: float = 1.5,
) -> bd.Solid:
    """Axis-aligned box with vertical edges filleted by r."""
    w = x1 - x0
    h = y1 - y0
    d = z1 - z0
    cx = (x0 + x1) / 2.0
    cy = (y0 + y1) / 2.0
    with bd.BuildPart() as p:
        with bd.BuildSketch(bd.Plane.XY.offset(z0)):
            with bd.Locations((cx, cy)):
                bd.RectangleRounded(w, h, r)
        bd.extrude(amount=d)
    return p.part.solid()


def box_mm(x0: float, x1: float, y0: float, y1: float, z0: float, z1: float) -> bd.Solid:
    """Axis-aligned box from [x0, x1] x [y0, y1] x [z0, z1]."""
    return bd.Box(
        x1 - x0,
        y1 - y0,
        z1 - z0,
        align=(bd.Align.MIN, bd.Align.MIN, bd.Align.MIN),
    ).translate((x0, y0, z0))


def cyl_z(cx: float, cy: float, z0: float, z1: float, d: float) -> bd.Solid:
    """Z-aligned cylinder from z0 to z1 with diameter d."""
    lo, hi = min(z0, z1), max(z0, z1)
    return bd.Cylinder(
        radius=d / 2.0,
        height=hi - lo,
        align=(bd.Align.CENTER, bd.Align.CENTER, bd.Align.MIN),
    ).translate((cx, cy, lo))


def cyl_y(cx: float, y0: float, y1: float, cz: float, d: float) -> bd.Solid:
    """Y-aligned cylinder from y0 to y1 with diameter d."""
    lo, hi = min(y0, y1), max(y0, y1)
    c = bd.Cylinder(
        radius=d / 2.0,
        height=hi - lo,
        align=(bd.Align.CENTER, bd.Align.CENTER, bd.Align.MIN),
    )
    return c.rotate(bd.Axis.X, -90).translate((cx, lo, cz))


def cyl_x(x0: float, x1: float, cy: float, cz: float, d: float) -> bd.Solid:
    """X-aligned cylinder from x0 to x1 with diameter d."""
    lo, hi = min(x0, x1), max(x0, x1)
    c = bd.Cylinder(
        radius=d / 2.0,
        height=hi - lo,
        align=(bd.Align.CENTER, bd.Align.CENTER, bd.Align.MIN),
    )
    return c.rotate(bd.Axis.Y, 90).translate((lo, cy, cz))


def load_pcb_in_board_frame(step_path: Path, x0: float = 100.0, y0: float = 170.0) -> bd.Compound:
    """Import KiCad STEP and shift it into the (u, v, z) board frame.

    KiCad STEP coordinates have:
      X_step = X_kicad = X0 + u
      Y_step = -Y_kicad = -(Y0 - v) = v - Y0
      Z_step = z (0 = B.Cu, +thickness = F.Cu)
    So translating by (-X0, +Y0, 0) puts the board into (u, v, z).
    """
    shape = bd.import_step(str(step_path))
    return shape.translate((-x0, y0, 0.0))


def check_interference(name: str, part_a: bd.Shape, part_b: bd.Shape) -> float:
    """Compute intersection volume (mm^3) between two shapes."""
    try:
        inter = part_a.intersect(part_b)
        if inter is None:
            vol = 0.0
        elif isinstance(inter, bd.ShapeList):
            vol = sum(s.volume for s in inter)
        else:
            vol = inter.volume
    except Exception as exc:
        print(f"  [WARN] intersect failed for {name}: {exc}")
        vol = -1.0
    status = "OK" if 0.0 <= vol < 1e-3 else "INTERFERENCE!"
    print(f"  [{status}] {name}: overlap = {vol:.4f} mm^3")
    return vol


def shape_to_pv(shape: bd.Shape, deflection: float = 0.05) -> pv.PolyData:
    """Convert a build123d Shape to PyVista PolyData via STL tessellation."""
    tmp = OUT_DIR / f"_tmp_mesh_{os.getpid()}.stl"  # variants may build in parallel
    bd.export_stl(shape, str(tmp), tolerance=deflection, angular_tolerance=0.15)
    mesh = pv.read(str(tmp))
    tmp.unlink(missing_ok=True)
    return mesh


def render_grid(
    title: str,
    front_mesh: pv.PolyData,
    back_mesh: pv.PolyData,
    pcb_mesh: pv.PolyData,
    out_png: Path,
    cut_y: float | None = None,
    cut_x: float | None = None,
    components_front: bool = False,
) -> None:
    """Render a 2x3 inspection sheet (front, back, top/ports, inside front, inside back, cutaway).

    components_front: the front shell is on the F.Cu (+z) side, as on MSX; the
    default is the Famicom layout with the front shell on the B.Cu (-z) side.
    """
    pv.OFF_SCREEN = True
    front_side, back_side = ("F.Cu", "B.Cu") if components_front else ("B.Cu", "F.Cu")
    zf = 1.0 if components_front else -1.0  # direction from the PCB to the front face
    views = [
        (f"Assembled Front ({front_side} / Title)", "front"),
        (f"Assembled Back ({back_side} / Screws & Label)", "back"),
        ("Bottom Slot View (Edge Connector)", "bottom"),
        ("Top & Right Ports (3D Iso)", "iso_ports"),
        ("Front Shell Inside + PCB", "inside_front"),
        ("Back Shell Inside (X-ray PCB)", "inside_back"),
        ("Cross-Section (Z-center & Clamps)", "section"),
        ("Cross-Section (Bottom Slot Pocket)", "section_slot"),
    ]
    tiles: list[Image.Image] = []
    w, h = 560, 420

    bounds = np.array(front_mesh.bounds)
    cx = (bounds[0] + bounds[1]) / 2.0
    cy = (bounds[2] + bounds[3]) / 2.0
    cz = (bounds[4] + bounds[5]) / 2.0
    diag = np.linalg.norm([bounds[1] - bounds[0], bounds[3] - bounds[2], bounds[5] - bounds[4]])
    dist = diag * 1.45

    for label, mode in views:
        pl = pv.Plotter(off_screen=True, window_size=(w, h))
        pl.set_background("#f4f5f7")

        if mode == "front":
            pl.add_mesh(front_mesh, color="#4a6fa5", smooth_shading=True, split_sharp_edges=True, specular=0.15)
            pl.add_mesh(back_mesh, color="#d9822b", smooth_shading=True, split_sharp_edges=True, specular=0.15)
            pl.add_mesh(pcb_mesh, color="#2e7d32", smooth_shading=True, split_sharp_edges=True)
            pl.camera_position = [(cx + zf * dist * 0.25, cy - dist * 0.2, cz + zf * dist), (cx, cy, cz), (0, 1, 0)]
        elif mode == "back":
            pl.add_mesh(front_mesh, color="#4a6fa5", smooth_shading=True, split_sharp_edges=True, specular=0.15)
            pl.add_mesh(back_mesh, color="#d9822b", smooth_shading=True, split_sharp_edges=True, specular=0.15)
            pl.add_mesh(pcb_mesh, color="#2e7d32", smooth_shading=True, split_sharp_edges=True)
            pl.camera_position = [(cx - zf * dist * 0.2, cy - dist * 0.15, cz - zf * dist), (cx, cy, cz), (0, 1, 0)]
        elif mode == "bottom":
            pl.add_mesh(front_mesh, color="#4a6fa5", smooth_shading=True, split_sharp_edges=True, specular=0.15)
            pl.add_mesh(back_mesh, color="#d9822b", smooth_shading=True, split_sharp_edges=True, specular=0.15)
            pl.add_mesh(pcb_mesh, color="#2e7d32", smooth_shading=True, split_sharp_edges=True)
            pl.camera_position = [(cx + dist * 0.15, bounds[2] - dist * 0.95, cz + dist * 0.25), (cx, bounds[2] + 5.0, cz), (0, 0, 1)]
        elif mode == "iso_ports":
            pl.add_mesh(front_mesh, color="#4a6fa5", smooth_shading=True, split_sharp_edges=True, opacity=0.82)
            pl.add_mesh(back_mesh, color="#d9822b", smooth_shading=True, split_sharp_edges=True, opacity=0.82)
            pl.add_mesh(pcb_mesh, color="#2e7d32", smooth_shading=True, split_sharp_edges=True)
            pl.camera_position = [(cx + dist * 0.65, cy + dist * 0.85, cz + dist * 0.45), (cx, cy, cz), (0, 0, 1)]
        elif mode == "inside_front":
            pl.add_mesh(front_mesh, color="#4a6fa5", smooth_shading=True, split_sharp_edges=True, specular=0.15)
            pl.add_mesh(pcb_mesh, color="#2e7d32", smooth_shading=True, split_sharp_edges=True, opacity=0.45)
            pl.camera_position = [(cx, cy - dist * 0.35, cz - zf * dist * 0.95), (cx, cy, cz), (0, 1, 0)]
        elif mode == "inside_back":
            pl.add_mesh(back_mesh, color="#d9822b", smooth_shading=True, split_sharp_edges=True, specular=0.15)
            pl.add_mesh(pcb_mesh, color="#2e7d32", smooth_shading=True, split_sharp_edges=True, opacity=0.45)
            pl.camera_position = [(cx, cy - dist * 0.35, cz + zf * dist * 0.95), (cx, cy, cz), (0, 1, 0)]
        elif mode == "section":
            if cut_y is not None:
                f_clip = front_mesh.clip(normal=(0, 1, 0), origin=(cx, cut_y, cz), invert=True)
                b_clip = back_mesh.clip(normal=(0, 1, 0), origin=(cx, cut_y, cz), invert=True)
                p_clip = pcb_mesh.clip(normal=(0, 1, 0), origin=(cx, cut_y, cz), invert=True)
                pl.add_mesh(f_clip, color="#4a6fa5", smooth_shading=True, split_sharp_edges=True)
                pl.add_mesh(b_clip, color="#d9822b", smooth_shading=True, split_sharp_edges=True)
                pl.add_mesh(p_clip, color="#2e7d32", smooth_shading=True, split_sharp_edges=True)
                pl.camera_position = [(cx + dist * 0.1, cut_y + dist * 0.95, cz + dist * 0.4), (cx, cut_y, cz), (0, 0, 1)]
            elif cut_x is not None:
                f_clip = front_mesh.clip(normal=(1, 0, 0), origin=(cut_x, cy, cz), invert=True)
                b_clip = back_mesh.clip(normal=(1, 0, 0), origin=(cut_x, cy, cz), invert=True)
                p_clip = pcb_mesh.clip(normal=(1, 0, 0), origin=(cut_x, cy, cz), invert=True)
                pl.add_mesh(f_clip, color="#4a6fa5", smooth_shading=True, split_sharp_edges=True)
                pl.add_mesh(b_clip, color="#d9822b", smooth_shading=True, split_sharp_edges=True)
                pl.add_mesh(p_clip, color="#2e7d32", smooth_shading=True, split_sharp_edges=True)
                pl.camera_position = [(cut_x + dist * 0.95, cy, cz + dist * 0.3), (cut_x, cy, cz), (0, 0, 1)]
        elif mode == "section_slot":
            # Vertical slice at PCB center (X = cx) showing bottom slot pocket + top clamp
            f_clip = front_mesh.clip(normal=(1, 0, 0), origin=(cx, cy, cz), invert=True)
            b_clip = back_mesh.clip(normal=(1, 0, 0), origin=(cx, cy, cz), invert=True)
            p_clip = pcb_mesh.clip(normal=(1, 0, 0), origin=(cx, cy, cz), invert=True)
            pl.add_mesh(f_clip, color="#4a6fa5", smooth_shading=True, split_sharp_edges=True)
            pl.add_mesh(b_clip, color="#d9822b", smooth_shading=True, split_sharp_edges=True)
            pl.add_mesh(p_clip, color="#2e7d32", smooth_shading=True, split_sharp_edges=True)
            pl.camera_position = [(cx + dist * 0.95, cy - dist * 0.15, cz + dist * 0.15), (cx, cy, cz), (0, 0, 1)]

        img_arr = pl.screenshot(return_img=True)
        pl.close()
        im = Image.fromarray(img_arr)
        draw = ImageDraw.Draw(im)
        draw.rectangle([0, 0, w, 28], fill=(30, 35, 45))
        draw.text((10, 6), label, fill=(255, 255, 255))
        tiles.append(im)

    canvas = Image.new("RGB", (w * 4, h * 2 + 36), (20, 24, 30))
    draw = ImageDraw.Draw(canvas)
    draw.text((14, 10), title, fill=(255, 255, 255))
    for idx, tile in enumerate(tiles):
        r, c = divmod(idx, 4)
        canvas.paste(tile, (c * w, 36 + r * h))
    canvas.save(out_png)
    print(f"  Rendered {out_png}")


def export_part_files(part: bd.Shape, stem: str) -> None:
    """Export STEP and STL (and 3MF via trimesh) for JLCPCB SLA printing."""
    step_path = OUT_DIR / f"{stem}.step"
    stl_path = OUT_DIR / f"{stem}.stl"
    bd.export_step(part, str(step_path))
    bd.export_stl(part, str(stl_path), tolerance=0.02, angular_tolerance=0.1)
    # Check watertightness with trimesh
    tm = trimesh.load(str(stl_path))
    print(f"  Exported {stem}: watertight={tm.is_watertight}, vol={tm.volume:.1f} mm^3, faces={len(tm.faces)}")
