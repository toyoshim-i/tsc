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
| `src/mcu.v` | RP2350B minimal design: SMPS, crystal, flash, BOOTSEL, B.Cu SWD pads, RUN |
| `src/bus_if.v` | 74LVC245A ×3, 74CB3T3245 data switch, 74LVC1G08 `/OE` gate, 74LVC1G07 `/WAIT` |
| `src/audio_ch.v` | Stereo line-out ΣΔ channel: 74LVC1G125 re-clock + RC LPF + AC coupling (×2) |
| `src/audio_mono.v` | Konami SCC-matched `SOUNDIN` channel: 74LVC1T45 (5 V filtered) + RC LPF + 120 Ω DC-coupled |
| `../board_label.py` | Board name, revision and `FRONT` in silkscreen on the component side, which faces the front |
| `../ref_silk.py` | Reference designator placement; a designator without a clear spot goes to `F.Fab` |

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

`tools/pcbsync.py`, `tools/placement.py`, and `tools/maze.*` are the legacy
Rev 1 scripts (retained for reference); Rev 2 is synced and laid out with
[kinection](../../third_party/kinection), while board mechanics for the
Konami-style shell still come from `tools/shell.py`.

## Layout and fabrication outputs (Rev 2)

Rev 2 is a 2-layer, 1.6 mm, single-sided (`F.Cu`) SMT board with an upper-right
L-wing (`u = 78.80 mm`, `v = 26..63 mm`) that positions the USB-C receptacle
(`J2`) recessed 0.72 mm inside the closed product shell wall (and accessible
through the dev shell's right-wall window). The USB power entry and `3V3_D`
regulator block (`D2`, `C1`, `C2`, `U1`, `C3`) sits directly below `J2` so
`VBUS` exits between `J2`'s shell tabs with 0 vias, `V3_D` never crosses
`USB_D`, and `USB_D` runs over a mostly continuous `B.Cu` GND plane. It was laid
out interactively with [kinection](../../third_party/kinection) and exported to
`board.kicad_pcb`, followed by KiCad zone refill:

```bash
K=../../third_party/kinema/target/release/kinema
kicad-cli pcb drc --refill-zones --save-board -o target/drc.json board.kicad_pcb
$K check --strict --fp-lib-table fp-lib-table
python3 tools/fab.py             # target/fab: gerber.zip, bom.csv, cpl.csv (JLCPCB)
```

`board_opus.kicad_pcb` is an alternative placement and routing of the same
netlist, outline and connector positions, kept for comparison; which of the two
gets ordered is still open. Kinema checks and `tools/fab.py` use
`board.kicad_pcb` by default.

The silkscreen comes last. From `hw`, run `python3 board_label.py`, then
`python3 ref_silk.py msx-cartridge/board.kicad_pcb msx-cartridge/board_opus.kicad_pcb`.

At JLCPCB, order 1.6 mm, 2-layer, ENIG with gold fingers and a 30° bevel
(single-sided top SMT assembly; `TP2` SWD pads sit bare on `B.Cu` and are
excluded from BOM/CPL), and check part rotations in the CPL preview before
paying.

### JLCPCB placement

The [JLCPCB footprint library](../tsc_jlcpcb.md) contains separate
copies with assembly-specific origins and zero angles. Use the matching
LCSC part variant, particularly for SOT-23-5. The CPL uses the board
coordinates and angles directly. Check pin 1, locating holes and shell
tabs in the assembly preview before approval — in particular, `U8`
(`SN74LVC1G08DBVR`, LCSC `C7666`, SOT-23-5) and `U13` (`SN74LVC1T45DBVR`,
LCSC `C7843`, SOT-23-6) are new in Rev 2 and use standard KiCad footprints,
so verify their Pin 1 orientation in JLCPCB's preview before ordering.
