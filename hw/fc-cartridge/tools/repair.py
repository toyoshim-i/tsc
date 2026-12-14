"""Finish the two-layer routing by reopening congested automatic routes.

Run as a separate process after maze.py, before pours.py. Keep the hand
routing, pad escapes and the wide power feeds fixed. Import the other paths
as soft obstacles so a new connection can displace a bus trace locally.
"""
import sys

import maze
import numpy as np
import pours
import route_plan

FIXED = {"PWR.V5_IN", "VBUS", "V3_A", "MIX.VAMP"}
WIDTH = {"FC_5V": 0.35, "V3_D": 0.25, "MCU.V1_1": 0.25}


def import_routes(board, fixed=FIXED):
    routes = {}
    for item in board.items:
        if not str(item.src).startswith(maze.TAG) or item.net in fixed:
            continue
        route = routes.setdefault(item.net, maze.Route(item.net))
        x, y = maze.to_grid(*item.shape[1:3])
        if item.kind == "via":
            route.paths.append([(0, x, y), (1, x, y)])
            continue
        u, v = maze.to_grid(*item.shape[3:5])
        steps = max(abs(u - x), abs(v - y))
        if steps:
            layer = maze.LAYERS.index(item.layers[0])
            route.paths.append([(layer, x + i * (u - x) // steps, y + i * (v - y) // steps)
                                for i in range(steps + 1)])
    board.drop(lambda item: str(item.src).startswith(maze.TAG) and item.net not in fixed)
    return routes


def run(path):
    # Use the project's minimum via size in the congested area. Allow the
    # full track pitch, then check the continuous geometry with KiCad DRC.
    maze.MARGIN = 0.003
    maze.VIA_D, maze.VIA_DRILL = 0.45, 0.2
    router = maze.Router(path)
    router.fast = True
    board = router.board
    # Provisional stitches are replaced once the signal paths are final.
    board.drop(lambda item: str(item.src).startswith(pours.TAG))
    old = import_routes(board)
    for route in old.values():
        router.add(route)

    nets = set(old) | {job.net for job in route_plan.rest_jobs(router)}
    jobs = {net: maze.Job(net, width=WIDTH.get(net, 0.2), b_cost=1.25, via_cost=14, window=5)
            for net in nets}
    todo = nets - set(old)
    negotiate(router, jobs, todo, FIXED, path)


def negotiate(router, jobs, todo, fixed, path, pressure=3, growth=1.18, history=2):
    board = router.board
    for i in range(60):
        for net in sorted(todo, key=lambda name: (-jobs[name].width, name)):
            router.remove(net)
            route = router.route_net(jobs[net], min(100, pressure * growth**i))
            if route is not None:
                router.add(route, jobs[net].width, board.clr(net))
        todo = set(jobs) - set(router.routes)
        for net in router.routes:
            for layer, idx in router.conflicts(net):
                todo.add(net)
                np.add.at(router.hist[layer], idx, history)
                np.add.at(router.histv, idx, 1)
        print(f"repair {i}: {len(todo)} remaining", sorted(todo), flush=True)
        if not todo:
            break
    # If a signal keeps crossing the return, freeze the return and search
    # for a detour with hard obstacles instead of increasing congestion cost.
    if "GND" in todo and len(todo) == 2 and "GND" in router.routes:
        net, = todo - {"GND"}
        router.remove(net)
        router.commit(list(router.routes), lambda name: jobs[name].width)
        router.hist[0].fill(0)
        router.hist[1].fill(0)
        router.histv.fill(0)
        job = maze.Job(net, width=jobs[net].width, b_cost=1.15, via_cost=15)
        route = router.route_net(job)
        if route is not None:
            router.add(route)
            todo.clear()
    if todo:
        raise SystemExit(f"Could not finish routing {sorted(todo)}")
    router.commit(list(router.routes), lambda net: jobs[net].width)
    router.write(path, fixed)


if __name__ == "__main__":
    run(sys.argv[1] if len(sys.argv) > 1 else "board.kicad_pcb")
