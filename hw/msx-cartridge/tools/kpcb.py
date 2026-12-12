"""Footprint/pad geometry read from a .kicad_pcb (absolute KiCad coordinates)."""

import math

from sexpr import find, find_all


def rot(x, y, deg):
    # KiCad: positive angle is counter-clockwise on screen (y down)
    a = math.radians(deg)
    return x * math.cos(a) + y * math.sin(a), -x * math.sin(a) + y * math.cos(a)


def footprints(board):
    for fp in find_all(board, "footprint"):
        at = find(fp, "at")
        fx, fy = float(at[1]), float(at[2])
        fr = float(at[3]) if len(at) > 3 else 0.0
        ref = next((str(c[2]) for c in fp if isinstance(c, list) and c[:2] == ["property", "Reference"]), "?")
        pads = []
        for p in find_all(fp, "pad"):
            pat = find(p, "at")
            px, py = rot(float(pat[1]), float(pat[2]), fr)
            size = find(p, "size")
            pa = float(pat[3]) if len(pat) > 3 else 0.0
            net = find(p, "net")
            layers = [str(x) for x in find(p, "layers")[1:]]
            pads.append(dict(num=str(p[1]), x=fx + px, y=fy + py, w=float(size[1]), h=float(size[2]),
                             a=pa, net=str(net[-1]) if net else None, layers=layers, shape=str(p[3])))
        crt = []
        for g in fp:
            if isinstance(g, list) and g[0] in ("fp_line", "fp_rect", "fp_poly") and find(g, "layer") and "CrtYd" in str(find(g, "layer")[1]):
                pts = [(float(c[1]), float(c[2])) for c in g if isinstance(c, list) and c[0] in ("start", "end")]
                if g[0] == "fp_poly":
                    pts = [(float(c[1]), float(c[2])) for c in find(g, "pts")[1:]]
                if g[0] == "fp_rect":
                    (x0, y0), (x1, y1) = pts
                    pts = [(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)]
                crt.append([(fx + a, fy + b) for a, b in (rot(x, y, fr) for x, y in pts)])
        yield dict(ref=ref, x=fx, y=fy, r=fr, pads=pads, crt=crt, fpid=str(fp[1]))
