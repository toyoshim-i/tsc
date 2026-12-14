"""Routing plan for tools/maze.py: which nets, in which order, with which
layer preferences. Board-frame regions (u, v) in mm, see tools/shell.py.

  1. 5 V side: fingers -> CHR-RAM and bus buffers. The component side of the
     cartridge was chosen so that the fingers run in pin order; F.Cu fingers
     go straight up, B.Cu fingers surface next to their pin.
  2. 3.3 V bus RP2350B -> buffers: A0-A7 and D0-D7 fan out on F.Cu in order;
     A8-A14 cross the data group and /ROMSEL, R/W, /IRQ the low addresses on
     B.Cu, inside the channel between the buffers and the MCU.
  3. CHR decode nets (RP2350B top row <-> arrays <-> CHR-RAM).
  4. power, widest first, then all remaining signals.
GND/AGND are poured (tools/pours.py).
"""

import maze

CHANNEL = (43.0, 20.3, 82.0, 32.0)
F_BUS = {f"G[{i}]" for i in [*range(0, 8), *range(16, 24), 25]}
WIDTH = {"FC_5V": 0.5, "PWR.V5_IN": 0.6, "VBUS": 0.4, "V3_D": 0.3, "V3_A": 0.3, "V3_M": 0.3, "MCU.V1_1": 0.3,
         "MIX.VAMP": 0.3}
POURS = {"GND", "AGND", "AGND_J"}
SLOT = [f"CPU_A[{i}]" for i in range(15)] + [f"CPU_D[{i}]" for i in range(8)] \
    + [f"PPU_A[{i}]" for i in range(14)] + [f"PPU_D[{i}]" for i in range(8)] \
    + ["CPU_RW", "ROMSEL_N", "M2", "PPU_RD_N", "PPU_WR_N", "PPU_A13_N", "CIRAM_A10"]
BUS = [f"G[{i}]" for i in range(27)]
# CHR decode: PPU A10-A12 in on the RP2350B's right side (GPIO 28-30), CHR
# address/CIRAM A10 out on its top pad row (GPIO 38-47), and the series
# arrays to the CHR-RAM. They go
# before power so the 0.4 mm pitch pads keep their escape.
CHR = [f"H[{i}]" for i in range(13)] + [f"CHR.B[{i}]" for i in range(9)]


def slot_job(n):
    return maze.Job(n, b_cost=1.2, via_cost=15.0, window=8.0)


def bus_job(n):
    if n in F_BUS:
        return maze.Job(n, b_cost=4.0, regions=[("B", *CHANNEL, 3.0)], via_cost=25.0, window=8.0)
    return maze.Job(n, b_cost=3.0, f_cost=1.5, regions=[("B", *CHANNEL, 1.0)], via_cost=10.0, window=10.0)


def rest_jobs(r):
    done = set(SLOT + BUS + CHR)
    nets = sorted({it.net for it in r.board.items if it.net} - done - POURS)
    jobs = []
    for n in nets:
        if len(r.components(n)) < 2:
            continue
        w = WIDTH.get(n, 0.2)
        jobs.append(maze.Job(n, width=w, b_cost=3.0 if w <= 0.4 else 2.0, via_cost=20.0, window=10.0))
    jobs.sort(key=lambda j: -j.width)
    return jobs


def run(r, path):
    b = r.board
    b.drop(lambda it: str(it.src).startswith(maze.TAG))
    for name, jobs in (("slot", [slot_job(n) for n in SLOT]), ("bus", [bus_job(n) for n in BUS]),
                       ("chr", [maze.Job(n, b_cost=1.5, via_cost=8.0, window=12.0) for n in CHR])):
        left = r.negotiate(jobs, iters=80 if name == "chr" else 30)
        print(f"{name} unresolved:", left, flush=True)
        r.commit([j.net for j in jobs], lambda n: 0.2)
    jobs = rest_jobs(r)
    # the negotiation footprint assumes 0.2 mm tracks: route the wider
    # (power) nets one at a time against fixed copper, widest first
    for j in [j for j in jobs if j.width > 0.2]:
        left = r.negotiate([j], iters=1)
        print(f"power {j.net} ({j.width} mm):", "ok" if not left else "FAILED", flush=True)
        r.commit([j.net], lambda n: WIDTH.get(n, 0.2))
    jobs = [j for j in jobs if j.width <= 0.2]
    print("signals:", [j.net for j in jobs])
    left = r.negotiate(jobs, iters=40)
    print("signals unresolved:", left)
    r.commit([j.net for j in jobs], lambda n: 0.2)
    r.write(path)
