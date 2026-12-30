#!/usr/bin/env python3
"""JLCPCB deliverables into target/fab/: Gerbers + drill (zipped), BOM and
CPL in JLCPCB's column format. Parts come from footprint properties
("LCSC PN", "mpn"); footprints flagged dnp, exclude_from_bom / exclude_from_pos
(net tie, test pads) and the card-edge fingers are left out.

CPL uses KiCad placement directly in the Gerber frame (X, -Y).
The tsc_jlcpcb footprints carry their own pick origins and zero angles.

Usage (from hw/msx-cartridge): python3 tools/fab.py [board.kicad_pcb]
"""

import csv
import subprocess
import sys
import zipfile
from collections import OrderedDict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from sexpr import find, find_all, parse  # noqa: E402

OUT = Path("target/fab")
LAYERS = "F.Cu,B.Cu,F.Paste,B.Paste,F.SilkS,B.SilkS,F.Mask,B.Mask,Edge.Cuts"
SKIP_REFS = {"J1"}   # card-edge fingers are PCB copper, not a part


def run(*args):
    subprocess.run(["kicad-cli", *args], check=True, capture_output=True)


def main(path="board.kicad_pcb"):
    OUT.mkdir(parents=True, exist_ok=True)
    gdir = OUT / "gerber"
    gdir.mkdir(exist_ok=True)
    for f in gdir.iterdir():
        f.unlink()
    run("pcb", "export", "gerbers", "--layers", LAYERS, "--subtract-soldermask", "-o", f"{gdir}/", path)
    run("pcb", "export", "drill", "--format", "excellon", "--excellon-separate-th", "--generate-map",
        "--map-format", "gerberx2", "-o", f"{gdir}/", path)
    with zipfile.ZipFile(OUT / "gerber.zip", "w", zipfile.ZIP_DEFLATED) as z:
        for f in sorted(gdir.iterdir()):
            z.write(f, f.name)

    board = parse(Path(path).read_text())
    dnp_paste = []
    for g in board:
        if not (isinstance(g, list) and g and g[0] == "footprint"):
            continue
        attr = [str(a) for a in (find(g, "attr") or [])[1:]]
        if "dnp" not in attr:
            continue
        props = {str(p[1]): str(p[2]) for p in find_all(g, "property")}
        for pad in find_all(g, "pad"):
            layers = [str(x) for x in (find(pad, "layers") or [])[1:]]
            if any(l in ("F.Paste", "B.Paste", "*.Paste") for l in layers):
                dnp_paste.append(f"{props.get('Reference', '?')}.{pad[1]}")
    if dnp_paste:
        raise SystemExit(f"error: DNP pads still carry Paste layer: {', '.join(dnp_paste)}")
    bom = OrderedDict()
    cpl = []
    missing = []
    for g in board:
        if not (isinstance(g, list) and g and g[0] == "footprint"):
            continue
        props = {str(p[1]): str(p[2]) for p in find_all(g, "property")}
        attr = [str(a) for a in (find(g, "attr") or [])[1:]]
        ref = props.get("Reference", "")
        if ref in SKIP_REFS or "dnp" in attr or "exclude_from_bom" in attr:
            continue
        lcsc = props.get("LCSC PN", "")
        if not lcsc:
            missing.append(ref)
            continue
        fp = str(g[1]).split(":")[-1]
        key = (props.get("Value", ""), fp, lcsc)
        bom.setdefault(key, []).append(ref)
        if "exclude_from_pos_files" in attr:
            continue
        at = find(g, "at")
        x, y = float(at[1]), float(at[2])
        rot = float(at[3]) if len(at) > 3 else 0.0
        layer = "top" if str(find(g, "layer")[1]) == "F.Cu" else "bottom"
        cpl.append((ref, f"{x:.4f}mm", f"{-y:.4f}mm", layer, f"{rot % 360:.1f}"))

    def refkey(r):
        i = len(r.rstrip("0123456789"))
        return r[:i], int(r[i:] or 0)
    with open(OUT / "bom.csv", "w", newline="") as f:
        w = csv.writer(f)
        w.writerow(["Comment", "Designator", "Footprint", "LCSC Part #"])
        for (val, fp, lcsc), refs in sorted(bom.items(), key=lambda kv: refkey(min(kv[1], key=refkey))):
            w.writerow([val, ",".join(sorted(refs, key=refkey)), fp, lcsc])
    with open(OUT / "cpl.csv", "w", newline="") as f:
        w = csv.writer(f)
        w.writerow(["Designator", "Mid X", "Mid Y", "Layer", "Rotation"])
        for row in sorted(cpl, key=lambda r: refkey(r[0])):
            w.writerow(row)
    n = sum(len(r) for r in bom.values())
    print(f"{OUT}: gerber.zip, bom.csv ({len(bom)} lines, {n} parts), cpl.csv ({len(cpl)} placements)")
    if missing:
        print("no LCSC PN (not in BOM):", " ".join(sorted(missing, key=refkey)))


if __name__ == "__main__":
    main(*sys.argv[1:])
