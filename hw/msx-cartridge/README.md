# MSX cartridge board (kinema + KiCad)

Hardware for the RP2350B MSX cartridge described in
[docs/msx-cartridge-spec.md](../../docs/msx-cartridge-spec.md). The circuit is
written in [kinema](../../third_party/kinema) and laid out in KiCad, and the
board is fabricated and assembled by JLCPCB.

| Path | Contents |
| --- | --- |
| `lib/parts.v` | kinema leaf modules: one per BOM line, with MPN, LCSC number, and footprint |
| `footprints/gen_footprints.py` | Generates `footprints/tsc_msx.pretty` from datasheet dimensions |
| `fp-lib-table` | Project footprint table (`tsc_msx`), shared by KiCad and kinema |
| `src/top.v` | Top level: slot edge, line-out jack, AGND net tie, sub-blocks |
| `src/power.v` | Slot +5V / VBUS diode-OR, `3V3_D` and `3V3_A` LDOs |
| `src/usb.v` | USB-C receptacle with CC pull-downs |
| `src/mcu.v` | RP2350B minimal design: SMPS, crystal, flash, BOOTSEL, SWD, RUN |
| `src/bus_if.v` | 74LVC245A ×3, 74CB3T3245 data switch, 74LVC1G07 `/WAIT` |
| `src/audio_ch.v` | One ΣΔ channel: 74LVC1G125 re-clock + RC LPF + AC coupling (×3) |

Regenerate the custom footprints after editing the script:

```bash
python3 footprints/gen_footprints.py
```

Lint, rules, board sync, and schematic preview (run from this directory):

```bash
K=../../third_party/kinema/target/release/kinema
$K fmt
$K check --stage lint
$K rules                                      # netclasses, minimums, and QSPI length/skew rules from kinema.toml
$K ir --json > target/ir.json && python3 tools/pcbsync.py   # headless netlist import into board.kicad_pcb
$K check --strict                             # lint + board equivalence + DRC
$K graph -o target/sheets
SKIN=$(npm root -g)/netlistsvg/lib/analog.svg  # or the npx cache copy
for f in target/sheets/*.json; do npx netlistsvg "$f" --skin "$SKIN" -o "${f%.json}.svg"; done
```

`tools/pcbsync.py` stands in for KiCad's "Update PCB from netlist" (the
KiCad 10 pcbnew Python module crashes here): footprints are matched by
kinema UUID, kept in place, and placed from `tools/placement.py`; board
mechanics for the RGR Konami-style shell come from `tools/shell.py`.

## Layout and fabrication outputs

The board is routed by scripts, not by hand in the KiCad GUI. Run from this
directory. `maze.py` compiles its A* core (`tools/maze.c`) with `cc` on first
use, needs a `.kicad_pro` next to the board copy it routes, and takes about 5
minutes.

```bash
K=../../third_party/kinema/target/release/kinema
$K ir --json > target/ir.json && python3 tools/pcbsync.py target/ir.json board.kicad_pcb
python3 tools/fanout.py          # via fan-out of the QFN/TSSOP pads
python3 tools/handroute.py       # fixed routes: crystal, caps, SWD/RUN/TP fan, PWM escapes
kicad-cli pcb upgrade --force board.kicad_pcb
cp board.kicad_pcb /tmp/t2.kicad_pcb && cp board.kicad_pro /tmp/t2.kicad_pro && cp board.kicad_dru /tmp/t2.kicad_dru
python3 -u tools/maze.py /tmp/t2.kicad_pcb && cp /tmp/t2.kicad_pcb board.kicad_pcb   # bus lanes + rest
python3 tools/pours.py && kicad-cli pcb upgrade --force board.kicad_pcb   # GND / AGND pours
python3 tools/cleanup.py         # drop dangling vias/stubs, refill zones (loops on DRC)
(cd tools && python3 silk.py ../board.kicad_pcb)   # reference designator placement
$K check --strict
python3 tools/fab.py             # target/fab: gerber.zip, bom.csv, cpl.csv (JLCPCB)
```

At JLCPCB, order 1.6 mm with gold fingers and a 30° bevel (JLCPCB default), and check part
rotations in the CPL preview before paying.

### JLCPCB placement

The [JLCPCB footprint library](../tsc_jlcpcb.md) contains separate
copies with assembly-specific origins and zero angles. Use the matching
LCSC part variant, particularly for SOT-23-5. The CPL uses the board
coordinates and angles directly. Check pin 1, locating holes and shell
tabs in the assembly preview before approval.
