# Cartridge SLA 3D-Printed Shells (MSX & Famicom)

Parametric 3D models built with [`build123d`](https://build123d.readthedocs.io/) directly referencing the board outlines, mounting holes, and connector coordinates in `hw/msx-cartridge/tools/` and `hw/fc-cartridge/tools/`.

## Outputs (`hw/case/out/`)

Upload the `.stl` (or `.step`) files to JLCPCB 3D Printing (SLA resin, e.g., 9000R / Imagine Black / 8000):

| Cartridge | Front half (B.Cu / Title) | Back half (F.Cu / Screws & BOOTSEL) |
| --- | --- | --- |
| **MSX Product** (Konami-style, Datapack Fig. 1.30, 109.0 × 69.4 × 16.0 mm, closed right wall) | `out/msx_case_front.stl` / `.step` | `out/msx_case_back.stl` / `.step` |
| **MSX Dev** (same outer shell with 13.0 × 7.6 mm rounded USB-C plug window on right wall) | `out/msx_case_front_dev.stl` / `.step` | `out/msx_case_back_dev.stl` / `.step` |
| **Famicom** (HVC small stepped neck & chamfered front, 108.0 × 69.2 × 17.0 mm) | `out/fc_case_front.stl` / `.step` | `out/fc_case_back.stl` / `.step` |

## Hardware & Label Dimensions

Both shells use the exact same fasteners:

- **Screws:** M2 × 12 mm countersunk screws (DIN 965) — 2 pcs for MSX, 3 pcs for Famicom
- **Nuts:** Standard M2 hex nuts (4.0 mm across flats, 1.6 mm thick) — dropped into the captive hex pockets inside the front shell before placing the PCB
- **Label recesses (0.4 mm deep):**
  - **MSX Front:** 89.0 × 43.0 mm (R2)
  - **MSX Back:** 69.4 × 51.5 mm (R2) — covers both M2 countersunk screws and the Ø3.5 mm BOOTSEL access hole
  - **FC Front:** 82.0 × 44.0 mm (R2)
  - **FC Back:** 103.6 × 53.2 mm (R2) — covers all three M2 countersunk screws and the Ø3.5 mm BOOTSEL access hole

## Regenerating & Verifying

```bash
# Export latest PCB 3D STEP models from KiCad
kicad-cli pcb export step --subst-models --force -o hw/case/out/msx_board.step hw/msx-cartridge/board.kicad_pcb
kicad-cli pcb export step --subst-models --force -o hw/case/out/fc_board.step hw/fc-cartridge/board.kicad_pcb

# Build shells, run 3D interference checks, export STEP/STL, and render verification sheets
cd hw/case
uv run python msx_case.py
uv run python fc_case.py
```
