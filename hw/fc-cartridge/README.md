# Famicom cartridge board (kinema + KiCad)

Hardware for the RP2350B Famicom cartridge described in
[docs/fc-cartridge-spec.md](../../docs/fc-cartridge-spec.md). Same method as
[the MSX board](../msx-cartridge/README.md): the circuit is written in
[kinema](../../third_party/kinema), laid out by scripts into KiCad, and
fabricated and assembled by JLCPCB.

| Path | Contents |
| --- | --- |
| `lib/parts.v` | kinema leaf modules: one per BOM line, with MPN, LCSC number, and footprint |
| `footprints/gen_footprints.py` | Generates `footprints/tsc_fc.pretty` from datasheet dimensions |
| `src/top.v` | Top level: slot edge, line-out jack, AGND net tie, sub-blocks |
| `src/power.v` | Slot +5V / VBUS diode-OR, `3V3_D` and `3V3_A` LDOs |
| `src/mcu.v`, `src/usb.v` | RP2350B minimal design and USB-C, as on the MSX board |
| `src/bus_if.v` | 74LVC245A x3, 74CB3T3245 data switch, 74LVC1G07 `/IRQ` |
| `src/chr.v` | CHR-RAM (IS62C256AL) and the nametable jumper |
| `src/audio_ch.v`, `src/audio_mix.v` | Sigma-delta output channels, APU + TSC mixer |
| `tools/shell.py` | Board outline (HVC-TGROM-01) and shell keep-outs |
| `tools/layout.sh` | Whole flow: netlist, placement, routing, pours, silk, checks, fab data |

Regenerate everything from this directory (about 15 minutes; `PY` is a Python
with numpy):

```bash
python3 footprints/gen_footprints.py
PY=python3 tools/layout.sh
```

Outputs are `board.kicad_pcb` and `target/fab/` (gerber.zip, bom.csv, cpl.csv).

## Before ordering

- Order **1.2 mm** board thickness, ENIG, gold fingers, bevelled edge.
- The outline comes from published measurements; no drawing of the shell
  itself was found. Check on a real shell: depth over the tallest parts
  (3.5 mm jack, USB-C, CHR-RAM), the rib slots, and where the jack hole goes.
- Check part rotations in JLCPCB's placement preview.
- Parts sit on the side away from the label, as on Nintendo boards.
