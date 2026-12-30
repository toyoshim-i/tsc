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
| `src/chr.v` | 512 KiB CHR-RAM (CY62148ELL) with CHR address bits 10-18 and CIRAM A10 from the RP2350B |
| `src/audio_ch.v`, `src/audio_mix.v` | Sigma-delta output channels, APU + TSC mixer |
| `tools/shell.py` | Board outline (HVC-TGROM-01) and shell keep-outs |
| `../board_label.py` | Board name, revision and `FRONT` in silkscreen on the side that faces the front (both cartridges) |
| `../ref_silk.py` | Reference designator placement (both cartridges); a designator without a clear spot goes to `F.Fab` |
| `tools/fab.py` | JLCPCB files |
| `tools/layout.sh` and the scripts it calls | Rev 1 layout flow, kept for reference; do not run it on the Rev 2 board |

The local USB-C footprint is based on KiCad 10's
`Connector_USB:USB_C_Receptacle_HRO_TYPE-C-31-M-12` by the KiCad Library
team ([CC BY-SA 4.0 with library exception](https://www.kicad.org/libraries/license/)).
Its two silkscreen sides stop 0.44 mm inside the edge and the overhanging
front line is omitted. The pads and mechanical outline are unchanged.

## Rev 2

The firmware sees the same GPIO assignment as on Rev 1. The outline and the
USB-C and jack positions are also unchanged. Changes:

- The bottom GND is nearly unbroken under the crystal, the RP2350B and the
  bus buffers. The copper path from the crystal and its load capacitors to
  the ground pad is 13-17 mm (Rev 1: 42-47 mm) and from the buffers 18-32 mm
  (Rev 1: 26-87 mm). For this, the buffers and their channels, the 1 kΩ arrays
  and the SRAM address pins follow the RP2350B pin order.
- A 100 nF 0402 capacitor sits within 2 mm of each `IOVDD` and `DVDD` pin,
  and `V3_D` runs in a ring under the chip.
- The USB pair stays on `F.Cu` with the 27 Ω resistors beside the RP2350B. It
  passes between the pads of the 1 kΩ arrays at 0.15 mm width and gap.
- `R_TSC` is 6.2 kΩ (15 kΩ on Rev 1), so the firmware must not apply
  `MONO_GAIN`. See the open checks in [plan.md](../../docs/plan.md).
- SWD is three bare pads (`TP2`) on the label side instead of a JST connector.
- The CHR fallback resistors and the mirroring jumper are gone.
- `BOOTSEL` moved up by 0.9 mm. The case script reads it from the board, so
  the shell in `hw/case/out` has its access hole in the Rev 2 position.

The board was laid out with [kinection](../../third_party/kinection). After a
change, run from this directory:

```bash
K=../../third_party/kinema/target/release/kinema
python3 footprints/gen_footprints.py
$K rules
kicad-cli pcb drc --refill-zones --save-board --exit-code-violations -o target/drc.rpt board.kicad_pcb
$K check --strict
python3 tools/fab.py
```

Outputs are `board.kicad_pcb` and `target/fab/` (gerber.zip, bom.csv, cpl.csv).

The silkscreen comes last. From `hw`, run `python3 board_label.py`, then
`python3 ref_silk.py fc-cartridge/board.kicad_pcb`. To print the labels that
are nearer to another part than to their own, add `--check`.

## Notes for Rev 1

The Rev 1 sources and board are in the git history up to `f31c4cd`.

- `C41` sits in front of the SWD connector `J3`, so a plug does not fit. Use
  USB, or solder wires to the three signal pads at the rear of `J3`.
- Without correction the expansion sound is 7.2 dB quieter than the 2A03,
  measured on an unmodified console with a VRC6 level test ROM. Original
  cartridges are within about 1 dB of equal. The firmware makes it up with
  `MONO_GAIN` (x2.29 and a soft clip), which leaves 0.7 to 0.9 dB.
- USB stops while the console runs, and the pitch is slightly sharp. The
  cause and the workaround are in [plan.md](../../docs/plan.md).

## Before ordering

- Order **1.2 mm** board thickness, ENIG, gold fingers, 30° bevel (JLCPCB default).
- The outline comes from published measurements; no drawing of the shell
  itself was found. Check on a real shell: depth over the tallest parts
  (3.5 mm jack, USB-C, CHR-RAM), the rib slots, and where the jack hole goes
  (the jack now opens on the top edge at the right, next to the USB-C).
- The smallest vias are 0.45 mm diameter with a 0.20 mm drill. Check
  those dimensions in the fabrication quote.
- Check the CHR bus, the USB signals and the rail drop under load on the
  prototype.
- Check part rotations in JLCPCB's placement preview.
- Parts sit on the side away from the label, as on Nintendo boards.

### JLCPCB placement

The [JLCPCB footprint library](../tsc_jlcpcb.md) contains separate
copies with assembly-specific origins and zero angles. Use the matching
LCSC part variant, particularly for SOT-23-5. The CPL uses the board
coordinates and angles directly. Check pin 1, locating holes and shell
tabs in the assembly preview before approval.
