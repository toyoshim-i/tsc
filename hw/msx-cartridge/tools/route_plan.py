"""Routing plan for tools/maze.py: which nets, in which order, with which
layer preferences. Board-frame regions (u, v) in mm, see tools/shell.py.

3.3 V bus (G0-G29, RP2350B <-> buffers), negotiated as one phase with
fixed lanes so the result stays orderly:

  * data bus G16-G24 -> U_DATA (far left, behind the address buffers):
    drops to B.Cu right under the MCU (vias in DATA_VIA), runs left in a
    B.Cu band under the MCU fan-out (v 26.6..30.4), down a B.Cu lane left
    of the U_ADDR_LO pins and comes up just above U_DATA. It never uses
    F.Cu elsewhere, so it crosses the whole address fan-out without
    tangling with it.
  * address / control lines stay on F.Cu; where their order has to be
    permuted they hop over each other on B.Cu inside HOP (v 20.3..26.4),
    which the data bus does not use.
  * /RESET and /WAIT (G28/G29) leave the MCU above the crystal and SWD
    lines, so they may also hop on B.Cu right of the MCU.
"""

import maze

DATA = [f"G[{i}]" for i in range(16, 25)]
ADDR = [f"G[{i}]" for i in list(range(0, 16)) + list(range(25, 30))]

# (u0, v0, u1, v1)
DATA_BAND = [(21.6, 25.8, 45.0, 31.9), (21.6, 20.0, 26.6, 31.9), (14.5, 19.9, 26.6, 24.0)]
DATA_F = [(14.5, 19.0, 23.0, 24.4)]
DATA_VIA = [(14.5, 19.9, 23.0, 24.0)]
HOP = (26.8, 20.3, 53.0, 25.4)
RIGHT_HOP = (41.3, 26.4, 53.0, 39.6)


def data_job(n):
    fz = DATA_F + ([(41.0, 19.0, 51.0, 36.5)] if n == "G[24]" else [])
    regions = [("F", *r, 1.0) for r in fz] + [("B", *r, 1.0) for r in DATA_BAND]
    return maze.Job(n, f_cost=-1.0, b_cost=-1.0, regions=regions, via_regions=DATA_VIA, via_cost=10.0,
                    window=10.0)


def addr_job(n):
    regions = [("B", *HOP, 2.5)]
    vias = [HOP]
    if n in ("G[28]", "G[29]"):
        regions.append(("B", *RIGHT_HOP, 2.5))
        vias.append(RIGHT_HOP)
    return maze.Job(n, b_cost=-1.0, regions=regions, via_regions=vias, via_cost=20.0, window=8.0)


def bus_jobs():
    return [data_job(n) for n in DATA] + [addr_job(n) for n in ADDR]


# phase 2: everything else that is not a pour (GND/AGND), widths by role
WIDTH = {"MSX_5V": 1.0, "PWR.V5_IN": 0.8, "VBUS": 0.5, "V3_D": 0.3, "V3_A": 0.3, "MCU.V1_1": 0.3}
POURS = {"GND", "AGND"}


def rest_jobs(r):
    done = set(DATA + ADDR)
    nets = sorted({it.net for it in r.board.items if it.net} - done - POURS)
    jobs = []
    for n in nets:
        if len(r.components(n)) < 2:
            continue
        w = WIDTH.get(n, 0.2)
        jobs.append(maze.Job(n, width=w, b_cost=3.0 if w <= 0.4 else 2.0, via_cost=20.0, window=10.0))
    # wide nets first: they have the fewest ways through
    jobs.sort(key=lambda j: -j.width)
    return jobs


def run(r, path):
    b = r.board
    b.drop(lambda it: str(it.src).startswith(maze.TAG))
    jobs = bus_jobs()
    left = r.negotiate(jobs, iters=30)
    print("bus unresolved:", left)
    r.commit([j.net for j in jobs], lambda n: 0.2)
    jobs = rest_jobs(r)
    # the negotiation footprint assumes 0.2 mm tracks: route the wider
    # (power) nets one at a time against fixed copper, widest first
    for j in [j for j in jobs if j.width > 0.2]:
        left = r.negotiate([j], iters=1)
        print(f"power {j.net} ({j.width} mm):", "ok" if not left and not r.conflicts(j.net) else "FAILED")
        r.commit([j.net], lambda n: WIDTH.get(n, 0.2))
    jobs = [j for j in jobs if j.width <= 0.2]
    print("signals:", [j.net for j in jobs])
    left = r.negotiate(jobs, iters=40)
    print("signals unresolved:", left)
    r.commit([j.net for j in jobs], lambda n: 0.2)
    r.write(path)
