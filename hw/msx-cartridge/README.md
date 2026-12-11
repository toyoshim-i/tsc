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

Run kinema from this directory and pass the table as an **absolute** path.
kinema v0.6.4 expands `${KIPRJMOD}` to an empty string when it finds the
table through a relative path, which turns the library into `/footprints/...`:

```bash
../../third_party/kinema/target/release/kinema check --fp-lib-table "$PWD/fp-lib-table"
```

Lint and netlist export:

```bash
K=../../third_party/kinema/target/release/kinema
$K fmt
$K check --stage lint --fp-lib-table "$PWD/fp-lib-table"
$K netlist -o target/board.net
```

Lint reports `undriven-net` warnings for nets made only of passive parts
(RC filter nodes, crystal, pull-up/switch, audio outputs). They are expected:
kinema v0.6.4 treats a passive-only net as undriven.

`kinema graph` v0.6.4 writes kinema `etype` values into `port_directions`,
which netlistsvg rejects. Map them to `input`/`output` before rendering:

```bash
$K graph > target/graph.json
python3 -c "import json;g=json.load(open('target/graph.json'))
for m in g['modules'].values():
  for c in m['cells'].values():
    d=c.get('port_directions',{})
    for k,v in d.items(): d[k]='input' if v in ('input','power_in','passive','no_connect') else 'output'
json.dump(g,open('target/graph_yosys.json','w'))"
npx netlistsvg target/graph_yosys.json -o target/schematic.svg
```

Avoid `(` in footprint `descr` strings: kinema v0.6.4 counts any `(pad`
substring as a pad when checking pad counts.
