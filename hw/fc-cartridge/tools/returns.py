"""Bridge the ground islands left by the CHR bus and audio signal paths."""
import sys
from itertools import pairwise
from pathlib import Path

import maze
import repair
from sexpr import dump, find, find_all, parse, remove_all

# KiCad coordinates, mm. Layer 0 = front, 1 = back. At coincident ends
# on opposite layers use a via. The other ends land on pads or stitches.
BRIDGES = [
    [1, (124.75, 140.2), (126.45, 138.5)],
    [0, (126.45, 138.5), (127.35, 139.4), (130.2, 139.4)],
    [1, (130.2, 139.4), (131.0, 140.2), (131.9, 140.2), (132.4, 139.7)],
    [0, (132.4, 139.7), (133.55, 139.7)],
    [1, (142.25, 151.45), (143.3, 150.4), (143.3, 149.65)],
    [0, (143.3, 149.65), (143.3, 147.8)],
    [1, (143.3, 147.8), (141.9, 146.4)],
    [0, (134.9, 137.25), (135.25, 137.25)],
    [1, (135.25, 137.25), (135.25, 138.55)],
    [0, (135.25, 138.55), (135.1, 138.7), (134.9, 138.7)],
    [0, (128.8, 132.0), (128.8, 132.3)],
    [1, (128.8, 132.3), (128.1, 133.0), (128.1, 133.85), (127.25, 134.7), (126.85, 134.7)],
    [0, (131.4, 131.5), (131.4, 131.85)],
    [1, (131.4, 131.85), (131.25, 132.0), (129.15, 132.0)],
    [0, (129.15, 132.0), (129.0, 132.0)],
    [0, (138.9, 156.5), (138.9, 155.8)],
    [1, (138.9, 155.8), (138.9, 152.1), (139.3, 151.7)],
]


def analog(path):
    router = maze.Router(path)
    segs, vias = [], []
    last = None
    for layer, *points in BRIDGES:
        if last == points[0]:
            vias.append(last)
        segs.extend((layer, a, b) for a, b in pairwise(points))
        last = points[-1]
    router.committed.append(("AGND", 0.25, segs, vias))
    router.write(path, router.board.ids)


def finish(path):
    board = parse(Path(path).read_text())
    # Direct return for U14's ground pad beside the LPF.
    for fp in find_all(board, "footprint"):
        if find(fp, "property")[2] == "U14":
            for pad in find_all(fp, "pad"):
                if pad[1] == "3":
                    remove_all(pad, "zone_connect")
                    pad.append(["zone_connect", "2"])
    # Shift the diagonal past the FC_5V via by one routing grid step.
    for segment in find_all(board, "segment"):
        if find(segment, "net")[1] != "V3_D":
            continue
        for key in ("start", "end"):
            pt = find(segment, key)
            xy = tuple(map(float, pt[1:]))
            if xy == (152.65, 154.8):
                pt[2] = "154.85"
            if xy == (153.5, 155.65):
                pt[1] = "153.45"
    Path(path).write_text(dump(board) + "\n")


def digital(path):
    # Connect the MCU return to the bypass capacitors across the CHR bus.
    fixed = repair.FIXED | {"AGND", "FC_5V", "V3_D", "V3_M", "MCU.V1_1"}
    router = maze.Router(path)
    router.fast = True
    old = repair.import_routes(router.board, fixed)
    for route in old.values():
        router.add(route)
    pads = {"C14", "C21", "C22", "C18", "C27", "C10"}

    def bypass(component):
        return any(it.kind == "pad" and it.src[0] in pads for it in component)

    jobs = {n: maze.Job(n, b_cost=1.25, via_cost=14, window=5) for n in old}
    jobs["GND"] = maze.Job("GND", b_cost=1.1, via_cost=12, only=bypass)
    repair.negotiate(router, jobs, {"GND"}, fixed, path, pressure=6, growth=1.3, history=3)


def main(path):
    maze.MARGIN = 0.003
    maze.VIA_D, maze.VIA_DRILL = 0.45, 0.2
    analog(path)
    digital(path)
    finish(path)


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else "board.kicad_pcb")
