"""Footprint/pad geometry read from a .kicad_pcb (absolute KiCad coordinates)."""

import math

from sexpr import find, find_all


def rot(x, y, deg):
    # KiCad: positive angle is counter-clockwise on screen (y down)
    a = math.radians(deg)
    return x * math.cos(a) + y * math.sin(a), -x * math.sin(a) + y * math.cos(a)


def pad_size(p):
    """Width and height; a custom pad is its box about the anchor."""
    size = find(p, "size")
    w, h = float(size[1]), float(size[2])
    for g in find(p, "primitives")[1:] if str(p[3]) == "custom" else []:
        if g[0] == "gr_circle":
            c, e = find(g, "center"), find(g, "end")
            cx, cy = float(c[1]), float(c[2])
            r = math.hypot(float(e[1]) - cx, float(e[2]) - cy)
            pts = [(abs(cx) + r, abs(cy) + r)]
        elif g[0] == "gr_poly":
            pts = [(abs(float(q[1])), abs(float(q[2]))) for q in find(g, "pts")[1:]]
        else:
            raise ValueError(f"custom pad primitive {g[0]}")
        w = max([w] + [2 * x for x, _ in pts])
        h = max([h] + [2 * y for _, y in pts])
    return w, h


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
            w, h = pad_size(p)
            pa = float(pat[3]) if len(pat) > 3 else 0.0
            net = find(p, "net")
            layers = [str(x) for x in find(p, "layers")[1:]]
            pads.append(dict(num=str(p[1]), x=fx + px, y=fy + py, w=w, h=h,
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
