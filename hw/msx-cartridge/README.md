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

Lint, netlist export, and schematic preview (run from this directory):

```bash
K=../../third_party/kinema/target/release/kinema
$K fmt
$K check --stage lint
$K netlist -o target/board.net
$K graph > target/graph.json
npx netlistsvg target/graph.json -o target/schematic.svg
```

Run `kinema graph` without a file argument: `kinema graph src/top.v` does not
load the sibling modules in `src/` (toyoshim-i/kinema#3).

Avoid `(` in footprint `descr` strings: kinema v0.6.4 counts any `(pad`
substring as a pad when checking pad counts.
