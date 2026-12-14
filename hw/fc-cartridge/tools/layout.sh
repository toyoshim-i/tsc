#!/bin/sh
# Circuit -> routed board -> fabrication data. Run from hw/fc-cartridge.
# Needs kicad-cli 10, cc, and a Python with numpy (PY) for tools/maze.py and
# tools/pours.py.
set -e
K=../../third_party/kinema/target/release/kinema
PY=${PY:-python3}
mkdir -p target
$K rules && python3 tools/rules_post.py
$K ir --json > target/ir.json
python3 tools/pcbsync.py target/ir.json board.kicad_pcb
python3 tools/overlaps.py
python3 tools/strip.py
python3 tools/fanout.py
python3 tools/handroute.py
[ "$1" = pre ] && exit 0
$PY -u tools/maze.py board.kicad_pcb
kicad-cli pcb upgrade --force board.kicad_pcb > /dev/null
[ "$1" = route ] && exit 0
$PY tools/pours.py
kicad-cli pcb upgrade --force board.kicad_pcb > /dev/null
# Remove dangling escapes before reopening congested routes. Recompute
# stitches around the final signal copper before joining the ground islands.
python3 tools/cleanup.py
$PY -u tools/repair.py
$PY tools/pours.py
kicad-cli pcb upgrade --force board.kicad_pcb > /dev/null
$PY -u tools/returns.py
python3 tools/cleanup.py
python3 tools/silk.py
kicad-cli pcb upgrade --force board.kicad_pcb > /dev/null
kicad-cli pcb drc --refill-zones --save-board --exit-code-violations -o target/drc.rpt board.kicad_pcb
$K check --strict
python3 tools/fab.py
