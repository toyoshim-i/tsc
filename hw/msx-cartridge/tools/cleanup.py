#!/usr/bin/env python3
"""Last step of the layout flow: drop copper that DRC reports as dangling
(vias that only touch one layer, stubs and zero-length segments left by the
generators), refill the zones and repeat until nothing dangles.

Usage (from hw/msx-cartridge): python3 tools/cleanup.py [board.kicad_pcb]
"""

import json
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from sexpr import dump, find, parse  # noqa: E402


def drc(path, report):
    subprocess.run(["kicad-cli", "pcb", "drc", "--refill-zones", "--save-board", "--format", "json",
                    "-o", report, path], check=True, capture_output=True)
    return json.loads(Path(report).read_text())


def main(path="board.kicad_pcb", report="target/drc.json"):
    total = 0
    for _ in range(10):
        d = drc(path, report)
        dead = {i["uuid"] for v in d["violations"] if v["type"] in ("via_dangling", "track_dangling")
                for i in v["items"]}
        if not dead:
            break
        board = parse(Path(path).read_text())
        n = len(board)
        board[:] = [c for c in board if not (isinstance(c, list) and c and c[0] in ("segment", "via", "arc")
                                             and str(find(c, "uuid")[1]) in dead)]
        if len(board) == n:
            break
        total += n - len(board)
        Path(path).write_text(dump(board) + "\n")
    print(f"{path}: removed {total} dangling items")


if __name__ == "__main__":
    main(*sys.argv[1:])
