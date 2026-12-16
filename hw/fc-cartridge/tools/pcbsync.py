#!/usr/bin/env python3
"""Create / update board.kicad_pcb from the kinema IR (headless netlist import).

KiCad 10's pcbnew Python module crashes on LoadBoard/FootprintLoad in this
environment, so this script edits the board as S-expressions instead:

  * shell mechanics (outline, pin holes, keep-outs, notes) are regenerated,
  * footprints are matched by kinema UUID (path "/<uuid>"); existing ones
    keep their position, new ones are loaded from the footprint libraries,
    footprints no longer in the circuit are removed,
  * pad nets, values and properties are rewritten from the IR,
  * positions from tools/placement.py are applied to footprints listed there
    (others stay where they are, new unplaced ones go to a staging area).

Then `kicad-cli pcb upgrade` normalizes the file to the current format.

Usage (from hw/fc-cartridge):
    kinema ir --json > target/ir.json
    python3 tools/pcbsync.py target/ir.json board.kicad_pcb
"""

import json
import math
import os
import subprocess
import sys
import uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from sexpr import Q, dump, find, find_all, parse, remove_all  # noqa: E402
import placement  # noqa: E402
import shell  # noqa: E402

PROJECT = Path(__file__).resolve().parent.parent
KICAD_FP_DIR = Path(os.environ.get("KICAD10_FOOTPRINT_DIR", "/usr/share/kicad/footprints"))
LIBS = {"tsc_jlcpcb": PROJECT.parent / "tsc_jlcpcb.pretty",
        "tsc_fc": PROJECT / "footprints" / "tsc_fc.pretty"}
NS = uuid.UUID("5d3c6f0e-6a55-4c2e-9e43-7d1c3b1f2a10")


def uid(*parts):
    return Q(str(uuid.uuid5(NS, "/".join(parts))))


def fmt(x):
    return f"{x:.4f}".rstrip("0").rstrip(".")


# ----------------------------------------------------------------- board skel
def new_board():
    layers = ["layers",
              ["0", Q("F.Cu"), "signal"], ["2", Q("B.Cu"), "signal"],
              ["9", Q("F.Adhes"), "user", Q("F.Adhesive")], ["11", Q("B.Adhes"), "user", Q("B.Adhesive")],
              ["13", Q("F.Paste"), "user"], ["15", Q("B.Paste"), "user"],
              ["5", Q("F.SilkS"), "user", Q("F.Silkscreen")], ["7", Q("B.SilkS"), "user", Q("B.Silkscreen")],
              ["1", Q("F.Mask"), "user"], ["3", Q("B.Mask"), "user"],
              ["17", Q("Dwgs.User"), "user", Q("User.Drawings")], ["19", Q("Cmts.User"), "user", Q("User.Comments")],
              ["21", Q("Eco1.User"), "user", Q("User.Eco1")], ["23", Q("Eco2.User"), "user", Q("User.Eco2")],
              ["25", Q("Edge.Cuts"), "user"], ["27", Q("Margin"), "user"],
              ["31", Q("F.CrtYd"), "user", Q("F.Courtyard")], ["29", Q("B.CrtYd"), "user", Q("B.Courtyard")],
              ["35", Q("F.Fab"), "user"], ["33", Q("B.Fab"), "user"]]
    return ["kicad_pcb", ["version", "20241229"], ["generator", Q("pcbnew")], ["generator_version", Q("9.0")],
            ["general", ["thickness", str(shell.THICKNESS)], ["legacy_teardrops", "no"]], ["paper", Q("A4")], layers,
            ["setup", ["pad_to_mask_clearance", "0"], ["allow_soldermask_bridges_in_footprints", "no"]],
            ["net", "0", Q("")]]


# ----------------------------------------------------------------- footprints
def load_lib_fp(fpid):
    lib, name = fpid.split(":", 1)
    base = LIBS.get(lib, KICAD_FP_DIR / f"{lib}.pretty")
    return parse((base / f"{name}.kicad_mod").read_text())


def set_text_field(fp, key, value):
    """Set Reference/Value in either `property` or legacy `fp_text` form."""
    for c in fp:
        if isinstance(c, list) and c[:2] == ["property", key]:
            c[2] = Q(value)
            return
        if isinstance(c, list) and c[:2] == ["fp_text", key.lower()]:
            c[2] = Q(value)
            return
    fp.append(["property", Q(key), Q(value), ["at", "0", "0", "0"], ["layer", Q("F.Fab")],
               ["hide", "yes"], ["effects", ["font", ["size", "1", "1"], ["thickness", "0.15"]]]])


def set_property(fp, key, value):
    for c in fp:
        if isinstance(c, list) and c[:2] == ["property", key]:
            c[2] = Q(value)
            return
    fp.append(["property", Q(key), Q(value), ["at", "0", "0", "0"], ["unlocked", "yes"], ["layer", Q("F.Fab")],
               ["hide", "yes"], ["uuid", uid("prop", key, str(id(fp)))],
               ["effects", ["font", ["size", "1", "1"], ["thickness", "0.15"]]]])


def make_fp(comp):
    lib = load_lib_fp(comp["footprint"])
    fp = ["footprint", Q(comp["footprint"])]
    for c in lib[2:]:
        if isinstance(c, list) and c[0] in ("version", "generator", "generator_version"):
            continue
        fp.append(c)
    # (layer) must come first, then uuid/at
    layer = find(fp, "layer")
    fp.remove(layer)
    fp[2:2] = [layer, ["uuid", Q(comp["uuid"])], ["at", "0", "0"]]
    return fp


def fp_rotation(fp):
    at = find(fp, "at")
    return float(at[3]) if len(at) > 3 else 0.0


def set_rotation(fp, rot):
    """Rotate footprint to `rot` degrees; child pads/texts carry absolute angles."""
    old = fp_rotation(fp)
    delta = rot - old
    at = find(fp, "at")
    del at[3:]
    if rot % 360:
        at.append(fmt(rot % 360))
    if not delta % 360:
        return
    for c in fp:
        if not isinstance(c, list):
            continue
        if c[0] in ("pad", "property", "fp_text"):
            cat = find(c, "at")
            if cat is None:
                continue
            a = (float(cat[3]) if len(cat) > 3 and cat[3] not in ("unlocked",) else 0.0) + delta
            if len(cat) > 3 and cat[3] not in ("unlocked",):
                cat[3] = fmt(a % 360)
            else:
                cat.insert(3, fmt(a % 360))


def sync_footprint(fp, comp, netcode):
    set_text_field(fp, "Reference", comp["refdes"])
    value = comp.get("value") or comp.get("mpn") or comp["module_name"]
    set_text_field(fp, "Value", value)
    if comp.get("mpn"):
        set_property(fp, "mpn", comp["mpn"])
    for k, v in comp.get("properties", {}).items():
        set_property(fp, k, v)
    remove_all(fp, "path")
    remove_all(fp, "sheetname")
    remove_all(fp, "sheetfile")
    idx = next(i for i, c in enumerate(fp) if isinstance(c, list) and c[0] in ("attr", "fp_line", "fp_rect", "pad", "fp_text", "fp_circle", "fp_poly", "fp_arc", "model"))
    fp[idx:idx] = [["path", Q("/" + comp["uuid"])], ["sheetname", Q("/")], ["sheetfile", Q("tsc_fc_cartridge.kicad_sch")]]
    attr = find(fp, "attr")
    if attr is not None:
        attr[:] = [a for a in attr if a != "dnp"]
        if comp.get("dnp"):
            attr.append("dnp")
    elif comp.get("dnp"):
        fp.insert(idx + 3, ["attr", "dnp"])
    pad_net = {p["pad_number"]: p.get("_net") for p in comp["pads"]}
    for pad in find_all(fp, "pad"):
        remove_all(pad, "net")
        net = pad_net.get(str(pad[1]))
        if net:
            pad.append(["net", str(netcode[net]), Q(net)])


# ----------------------------------------------------------------- main
def main(ir_path, board_path):
    ir = json.load(open(ir_path))
    comps = {c["uuid"]: c for c in ir["components"]}
    by_path = {c["path"]: c for c in ir["components"]}
    for net in ir["nets"]:
        for p in net["pads"]:
            for pad in by_path[p["component_path"]]["pads"]:
                if pad["pad_number"] == p["pad_number"]:
                    pad["_net"] = net["name"]
    net_names = sorted({n["name"] for n in ir["nets"]})
    netcode = {n: i + 1 for i, n in enumerate(net_names)}

    bp = Path(board_path)
    board = parse(bp.read_text()) if bp.exists() else new_board()

    # nets table
    remove_all(board, "net")
    pos = next(i for i, c in enumerate(board) if isinstance(c, list) and c[0] == "setup") + 1
    board[pos:pos] = [["net", "0", Q("")]] + [["net", str(netcode[n]), Q(n)] for n in net_names]

    # footprints
    existing = {}
    for fp in find_all(board, "footprint"):
        path = find(fp, "path")
        key = str(path[1]).lstrip("/") if path else None
        if key in comps and str(fp[1]) == comps[key]["footprint"]:
            existing[key] = fp
    remove_all(board, "footprint")
    staged = 0
    for u, comp in sorted(comps.items(), key=lambda kv: kv[1]["path"]):
        fp = existing.get(u)
        if fp is None:
            fp = make_fp(comp)
            find(fp, "at")[1:] = [fmt(shell.X0 + shell.W + 8 + (staged % 8) * 7), fmt(shell.Y0 - shell.H + (staged // 8) * 7)]
            staged += 1
        sync_footprint(fp, comp, netcode)
        place = placement.PLACE.get(comp["path"])
        if place:
            x, y = shell.to_kicad(place[0], place[1])
            at = find(fp, "at")
            at[1:3] = [fmt(x), fmt(y)]
            set_rotation(fp, place[2] if len(place) > 2 else 0)
        board.append(fp)

    # shell mechanics: drop previously generated items, then add fresh ones
    gen = {str(x[1]) for x in shell.items(uid) for x in [find(x, "uuid")] if x}
    board[:] = [c for c in board if not (isinstance(c, list) and find(c, "uuid") is not None and str(find(c, "uuid")[1]) in gen)]
    board.extend(shell.items(uid))

    bp.write_text(dump(board) + "\n")
    subprocess.run(["kicad-cli", "pcb", "upgrade", "--force", str(bp)], check=True, capture_output=True)
    print(f"{bp}: {len(comps)} footprints ({staged} new, staged off-board), {len(net_names)} nets")


if __name__ == "__main__":
    main(*(sys.argv[1:] or ["target/ir.json", "board.kicad_pcb"]))
