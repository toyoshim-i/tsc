"""Specctra bridge for Freerouting, without pcbnew (its Python module crashes
on LoadBoard in KiCad 10, and kicad-cli has no DSN export).

  python3 tools/route.py dsn  [board.kicad_pcb target/board.dsn]
  python3 tools/route.py ses  [board.kicad_pcb target/board.ses]

`dsn` writes every footprint as its own image (pads already rotated), the
board outline, the shell holes and the finger area as keepouts, and the
existing tracks/vias as fixed wiring. Nets in UNROUTED (the pours) are left
out of the network: their pads and tracks become no-net obstacles.

`ses` replaces the tracks/vias of the routed nets with Freerouting's result.
Tracks of nets that were fixed in the DSN are kept as they are.
"""

import math
import sys
import uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import shell  # noqa: E402
from kpcb import footprints  # noqa: E402
from sexpr import Q, dump, find, find_all, parse  # noqa: E402

UNROUTED = {"GND", "AGND"}
VIA = {"default": (0.6, 0.3), "Power5V": (0.8, 0.4)}
# Autorouter widths for power classes: thin enough to reach 0.4 mm pitch pins;
# trunks are widened afterwards up to the netclass width (tools/widen.py).
ROUTE_WIDTH = {"Power5V": 0.5, "Power3V3": 0.4, "SMPS": 0.4}
UM = 1000.0


def u(x):
    return int(round(x * UM))


def xy(x, y):
    return f"{u(x)} {u(-y)}"


def netclasses():
    """net name -> (class, width, clearance) from board.kicad_pro."""
    import json
    pro = json.loads(Path("board.kicad_pro").read_text())
    ns = pro["net_settings"]
    cls = {c["name"]: c for c in ns["classes"]}
    out = {}
    for pat in ns.get("netclass_patterns", []):
        out[pat["pattern"]] = pat["netclass"]
    return cls, out


def class_of(net, patterns):
    import fnmatch
    for pat, c in patterns.items():
        if fnmatch.fnmatchcase(net, pat):
            return c
    return "Default"


def pad_box(p):
    w, h = p["w"], p["h"]
    if round(p["a"]) % 180 == 90:
        w, h = h, w
    return w, h


def copper_layers(p):
    ls = []
    for l in p["layers"]:
        if l in ("F.Cu", "*.Cu"):
            ls.append("F.Cu")
        if l in ("B.Cu", "*.Cu"):
            ls.append("B.Cu")
    return list(dict.fromkeys(ls))


def padstack(p):
    w, h = pad_box(p)
    shapes = []
    for l in copper_layers(p):
        if p["shape"] == "circle":
            shapes.append(f"(shape (circle {l} {u(w)}))")
        elif p["shape"] == "oval":
            if w >= h:
                d = (w - h) / 2
                shapes.append(f"(shape (path {l} {u(h)} {u(-d)} 0 {u(d)} 0))")
            else:
                d = (h - w) / 2
                shapes.append(f"(shape (path {l} {u(w)} 0 {u(-d)} 0 {u(d)}))")
        else:
            shapes.append(f"(shape (rect {l} {u(-w / 2)} {u(-h / 2)} {u(w / 2)} {u(h / 2)}))")
    name = f"{p['shape']}_{u(w)}x{u(h)}_{'_'.join(copper_layers(p))}"
    return name, "(padstack \"%s\" %s (attach off))" % (name, " ".join(shapes))


def outline():
    W, H, c, r = shell.W, shell.H, shell.CHAMFER, shell.R_TOP
    pts = [(c, 0), (W - c, 0), (W, c), (W, H - r)]
    for k in range(1, 8):
        a = math.radians(90 * k / 8)
        pts.append((W - r + r * math.cos(a), H - r + r * math.sin(a)))
    pts += [(W - r, H), (r, H)]
    for k in range(1, 8):
        a = math.radians(90 + 90 * k / 8)
        pts.append((r + r * math.cos(a), H - r + r * math.sin(a)))
    pts += [(0, H - r), (0, c)]
    return [shell.to_kicad(a, b) for a, b in pts]


def write_dsn(board_path, out):
    board = parse(Path(board_path).read_text())
    cls, patterns = netclasses()
    fps = list(footprints(board))
    stacks = {}
    images = []
    places = []
    nets = {}
    for fp in fps:
        if not (shell.X0 - 5 < fp["x"] < shell.X0 + shell.W + 5):
            continue
        pins = []
        seen = {}
        for p in fp["pads"]:
            if not copper_layers(p):
                continue
            name, text = padstack(p)
            stacks[name] = text
            num = p["num"] or "NP"
            k = seen.get(num, 0)
            seen[num] = k + 1
            pid = num if k == 0 else f"{num}@{k}"
            pins.append(f"(pin \"{name}\" {pid} {u(p['x'] - fp['x'])} {u(-(p['y'] - fp['y']))})")
            if p["net"] and p["net"] not in UNROUTED:
                nets.setdefault(p["net"], []).append(f"{fp['ref']}-{pid}")
        images.append(f"(image \"{fp['ref']}\" {' '.join(pins)})")
        places.append(f"(component \"{fp['ref']}\" (place \"{fp['ref']}\" {xy(fp['x'], fp['y'])} front 0))")

    # existing copper: routed nets stay fixed, pour nets become a no-net image
    wires = []
    obst = []
    for s in find_all(board, "segment"):
        a, b = find(s, "start"), find(s, "end")
        w = float(find(s, "width")[1])
        l = str(find(s, "layer")[1])
        n = str(find(s, "net")[1])
        path = f"(path {l} {u(w)} {xy(float(a[1]), float(a[2]))} {xy(float(b[1]), float(b[2]))})"
        if n in UNROUTED:
            obst.append(path)
        else:
            wires.append(f"(wire {path} (net \"{n}\") (type fix))")
    vias = []
    for v in find_all(board, "via"):
        at = find(v, "at")
        n = str(find(v, "net")[1])
        size = float(find(v, "size")[1])
        name = f"via_{u(size)}"
        stacks[name] = f"(padstack \"{name}\" (shape (circle F.Cu {u(size)})) (shape (circle B.Cu {u(size)})) (attach off))"
        if n in UNROUTED:
            vias.append((name, float(at[1]), float(at[2])))
        else:
            wires.append(f"(via \"{name}\" {xy(float(at[1]), float(at[2]))} (net \"{n}\") (type fix))")
    if vias or obst:
        pins = [f"(pin \"{name}\" \"v{i}\" {xy(x, y)})" for i, (name, x, y) in enumerate(vias)]
        for i, path in enumerate(obst):
            name = f"trk{i}"
            stacks[name] = f"(padstack \"{name}\" (shape {path}) (attach off))"
            pins.append(f"(pin \"{name}\" \"t{i}\" 0 0)")
        images.append(f"(image \"POUR\" {' '.join(pins)})")
        places.append("(component \"POUR\" (place \"POUR\" 0 0 front 0))")

    for name, (d, dr) in VIA.items():
        stacks[f"via{name}"] = (f"(padstack \"via{name}\" (shape (circle F.Cu {u(d)})) "
                                f"(shape (circle B.Cu {u(d)})) (attach off))")

    # keepouts: nothing may run between or below the fingers; traces attach
    # at the finger tops only (fingers are 1.7 x 8 mm at v 1..9)
    keep = []
    xs = sorted({round(shell.EDGE_PIN2_U - 2.54 * k, 3) for k in range(25)})
    edges = [-1.0] + [e for x in xs for e in (x - 0.85, x + 0.85)] + [shell.W + 1.0]
    for i in range(0, len(edges), 2):
        (ax, ay), (bx, by) = shell.to_kicad(edges[i], 9.0), shell.to_kicad(edges[i + 1], -1)
        keep.append(f"(keepout \"fingergap{i // 2}\" (rect signal {xy(ax, ay)} {xy(bx, by)}))")
    (ax, ay), (bx, by) = shell.to_kicad(-1, 1.0), shell.to_kicad(shell.W + 1, -1)
    keep.append(f"(keepout \"fingerbottom\" (rect signal {xy(ax, ay)} {xy(bx, by)}))")
    for i, (ca, da, cb, db) in enumerate(shell.HOLES):
        for j, (c, d) in enumerate(((ca, da), (cb, db))):
            x, y = shell.to_kicad(*c)
            keep.append(f"(keepout \"hole{i}{j}\" (circle signal {u(d + 0.6)} {xy(x, y)}))")
        (xa, ya), (xb, yb) = shell.to_kicad(*ca), shell.to_kicad(*cb)
        r = min(da, db) / 2 + 0.3
        keep.append(f"(keepout \"hole{i}m\" (polygon signal 0 {xy(xa - r, ya)} {xy(xa + r, ya)} {xy(xb + r, yb)} {xy(xb - r, yb)}))")

    classes = []
    groups = {}
    for n in nets:
        groups.setdefault(class_of(n, patterns), []).append(n)
    for c, members in groups.items():
        cc = cls.get(c, cls["Default"])
        w = ROUTE_WIDTH.get(c, float(cc.get("track_width", 0.2)))
        cl = float(cc.get("clearance", 0.15))
        via = "viaPower5V" if c == "Power5V" else "viadefault"
        classes.append(f"(class \"{c}\" {' '.join(chr(34) + m + chr(34) for m in members)} "
                       f"(circuit (use_via \"{via}\")) (rule (width {u(w)}) (clearance {u(cl)})))")

    bound = " ".join(xy(x, y) for x, y in outline() + outline()[:1])
    text = f"""(pcb "board"
  (parser (string_quote ") (space_in_quoted_tokens on) (host_cad "KiCad") (host_version "10"))
  (resolution um 10)
  (unit um)
  (structure
    (layer F.Cu (type signal) (property (index 0)))
    (layer B.Cu (type signal) (property (index 1)))
    (boundary (path pcb 0 {bound}))
    {' '.join(keep)}
    (via "viadefault" "viaPower5V")
    (rule (width 200) (clearance 150) (clearance 150 (type default_smd)) (clearance 100 (type smd_smd)))
  )
  (placement
    {chr(10).join(places)}
  )
  (library
    {chr(10).join(images)}
    {chr(10).join(stacks.values())}
  )
  (network
    {chr(10).join(f'(net "{n}" (pins {" ".join(p)}))' for n, p in nets.items())}
    {chr(10).join(classes)}
  )
  (wiring
    {chr(10).join(wires)}
  )
)
"""
    Path(out).write_text(text)
    print(f"{out}: {len(fps)} footprints, {len(nets)} nets, {len(wires)} fixed wires")


def read_ses(board_path, ses_path):
    board = parse(Path(board_path).read_text())
    ses = parse(Path(ses_path).read_text())
    routes = find(ses, "routes")
    res = find(routes, "resolution")
    scale = float(res[2]) * UM if res else UM
    stacks = {}
    lib = find(routes, "library_out")
    for ps in find_all(lib or [], "padstack"):
        shp = find(ps, "shape")
        circ = find(shp, "circle") if shp else None
        stacks[str(ps[1])] = float(circ[2]) / scale if circ else 0.6
    out = find(routes, "network_out")
    routed = {str(n[1]) for n in find_all(out, "net")}
    # drop non-fixed copper of the routed nets, keep everything else
    def keep(item):
        n = find(item, "net")
        return not (n and str(n[1]) in routed)
    board[:] = [c for c in board if not (isinstance(c, list) and c and c[0] in ("segment", "via") and not keep(c))]
    nseg = nvia = 0
    for n in find_all(out, "net"):
        name = str(n[1])
        for w in find_all(n, "wire"):
            path = find(w, "path")
            layer, width = str(path[1]), float(path[2]) / scale
            pts = [(float(path[i]) / scale, -float(path[i + 1]) / scale) for i in range(3, len(path), 2)]
            for a, b in zip(pts, pts[1:]):
                board.append(["segment", ["start", f"{a[0]:.4f}", f"{a[1]:.4f}"], ["end", f"{b[0]:.4f}", f"{b[1]:.4f}"],
                              ["width", f"{width:.4f}"], ["layer", Q(layer)], ["net", Q(name)],
                              ["uuid", Q(str(uuid.uuid4()))]])
                nseg += 1
        for v in find_all(n, "via"):
            d = stacks.get(str(v[1]), 0.6)
            drill = VIA["Power5V"][1] if d >= 0.8 else VIA["default"][1]
            x, y = float(v[2]) / scale, -float(v[3]) / scale
            board.append(["via", ["at", f"{x:.4f}", f"{y:.4f}"], ["size", f"{d:.4f}"], ["drill", f"{drill}"],
                          ["layers", Q("F.Cu"), Q("B.Cu")], ["net", Q(name)], ["uuid", Q(str(uuid.uuid4()))]])
            nvia += 1
    Path(board_path).write_text(dump(board) + "\n")
    print(f"{board_path}: {len(routed)} nets, {nseg} segments, {nvia} vias from {ses_path}")


if __name__ == "__main__":
    cmd = sys.argv[1]
    if cmd == "dsn":
        write_dsn(*(sys.argv[2:] or ["board.kicad_pcb", "target/board.dsn"]))
    elif cmd == "ses":
        read_ses(*(sys.argv[2:] or ["board.kicad_pcb", "target/board.ses"]))
