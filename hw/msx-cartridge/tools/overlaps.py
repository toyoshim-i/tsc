"""List courtyard overlaps in board-frame (u, v) with instance paths.

    python3 tools/overlaps.py [board.kicad_pcb] [target/ir.json]
"""
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import kpcb  # noqa: E402
import shell  # noqa: E402
from sexpr import find, find_all, parse  # noqa: E402


def boxes(board, ir):
    by_uuid = {c["uuid"]: c["path"] for c in ir["components"]}
    paths = {}
    for fp in find_all(board, "footprint"):
        p = find(fp, "path")
        ref = next((str(x[2]) for x in fp if isinstance(x, list) and x[0] == "property" and str(x[1]) == "Reference"), None)
        if p and ref:
            paths[ref] = by_uuid.get(str(p[1]).lstrip("/"), "?")
    out = {}
    for f in kpcb.footprints(board):
        pts = [shell.from_kicad(x, y) for poly in f["crt"] for x, y in poly]
        if not pts:
            continue
        us, vs = [p[0] for p in pts], [p[1] for p in pts]
        out[f["ref"]] = (paths.get(f["ref"], "?"), min(us), min(vs), max(us), max(vs))
    return out


def main(board_path="board.kicad_pcb", ir_path="target/ir.json"):
    b = boxes(parse(Path(board_path).read_text()), json.load(open(ir_path)))
    refs = sorted(b)
    for i, a in enumerate(refs):
        for c in refs[i + 1:]:
            pa, a0, a1, a2, a3 = b[a]
            pc, c0, c1, c2, c3 = b[c]
            du = min(a2, c2) - max(a0, c0)
            dv = min(a3, c3) - max(a1, c1)
            if du > 0.001 and dv > 0.001:
                print(f"{pa:22s} {pc:22s} overlap du={du:.2f} dv={dv:.2f}")


if __name__ == "__main__":
    main(*sys.argv[1:])
