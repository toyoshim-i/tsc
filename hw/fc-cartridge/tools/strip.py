"""Remove all tracks, vias and copper pours so the layout flow starts clean.

Usage (from hw/fc-cartridge): python3 tools/strip.py [board.kicad_pcb]
"""

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from sexpr import dump, find, parse  # noqa: E402


def main(path="board.kicad_pcb"):
    board = parse(Path(path).read_text())

    def copper(c):
        if not (isinstance(c, list) and c):
            return False
        return c[0] in ("segment", "via", "arc") or (c[0] == "zone" and find(c, "keepout") is None)
    board[:] = [c for c in board if not copper(c)]
    Path(path).write_text(dump(board) + "\n")


if __name__ == "__main__":
    main(*sys.argv[1:])
