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
| `src/top.v` | Top level: slot edge, line-out jack, AGND and AGND_J net ties, sub-blocks |
| `src/power.v` | Slot +5V / VBUS diode-OR, `V3_D`, `V3_A` (line out) and `V3_M` (mono) LDOs |
| `src/mcu.v`, `src/usb.v` | RP2350B minimal design and USB-C, as on the MSX board |
| `src/bus_if.v` | 74LVC245A x3, 74CB3T3245 data switch, 74LVC1G07 `/IRQ` |
| `src/chr.v` | 512 KiB CHR-RAM (CY62148ELL) with CHR address bits 10-18 and CIRAM A10 from the RP2350B, fallback 0 Ω parts and jumper |
| `src/audio_ch.v`, `src/audio_mix.v` | Sigma-delta output channels, APU + TSC mixer |
| `tools/shell.py` | Board outline (HVC-TGROM-01) and shell keep-outs |
| `tools/layout.sh` | Whole flow: netlist, placement, routing, pours, silk, checks, fab data |

The local USB-C footprint is based on KiCad 10's
`Connector_USB:USB_C_Receptacle_HRO_TYPE-C-31-M-12` by the KiCad Library
team ([CC BY-SA 4.0 with library exception](https://www.kicad.org/libraries/license/)).
Its two silkscreen sides stop 0.44 mm inside the edge and the overhanging
front line is omitted. The pads and mechanical outline are unchanged.

To regenerate from this directory, set `PY` to a Python with NumPy.
The routing passes can take tens of minutes.

```bash
python3 footprints/gen_footprints.py
PY=python3 tools/layout.sh
```

The initial bus routes are provisional. `tools/repair.py` reopens paths
that block the supply rails and remaining signals. `tools/returns.py`
connects isolated copper pours around the MCU and audio chain. These
bridges depend on the current placement. Recheck them after layout changes.
The final KiCad DRC and strict kinema checks must pass before export.

Outputs are `board.kicad_pcb` and `target/fab/` (gerber.zip, bom.csv, cpl.csv).

## Before ordering

- Order **1.2 mm** board thickness, ENIG, gold fingers, 30° bevel (JLCPCB default).
- The outline comes from published measurements; no drawing of the shell
  itself was found. Check on a real shell: depth over the tallest parts
  (3.5 mm jack, USB-C, CHR-RAM), the rib slots, and where the jack hole goes
  (the jack now opens on the top edge at the right, next to the USB-C).
- The smallest vias are 0.45 mm diameter with a 0.20 mm drill. Check
  those dimensions in the fabrication quote.
- The repair pass uses 0.35 mm for the routed FC_5V branches, 0.25 mm for
  V3_D and MCU.V1_1 and 0.20 mm for V3_M. Verify rail drop under load and
  check the CHR bus and USB signals on the prototype.
- Check part rotations in JLCPCB's placement preview.
- Parts sit on the side away from the label, as on Nintendo boards.

### JLCPCB placement

The [JLCPCB footprint library](../tsc_jlcpcb.md) contains separate
copies with assembly-specific origins and zero angles. Use the matching
LCSC part variant, particularly for SOT-23-5. The CPL uses the board
coordinates and angles directly. Check pin 1, locating holes and shell
tabs in the assembly preview before approval.
