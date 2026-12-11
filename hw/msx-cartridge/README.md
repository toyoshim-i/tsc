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
| `src/` | Circuit description (to be written) |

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

Avoid `(` in footprint `descr` strings: kinema v0.6.4 counts any `(pad`
substring as a pad when checking pad counts.
