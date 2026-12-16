# JLCPCB placement footprints

Register [tsc_jlcpcb.pretty](tsc_jlcpcb.pretty) in the project's
footprint table. Select the suffix matching the LCSC order code, even
when several parts share a package. Use the footprint anchor and KiCad
rotation directly for top-side pick and place. Disable any extra exporter
offsets for these parts.

The variants preserve the land patterns. They redefine the local axes or
origin to match the FC assembly preview. For an existing layout, the
following changes to **board placement** preserve physical pad positions.
Translations are in the old footprint's local KiCad axes (X right, Y down),
before board rotation. Angles are counterclockwise.

| Parts | Placement change |
| --- | --- |
| C51118, C23654, C398358, C97521, C6082, C15298, C2952831 | −90° |
| C2862740, C7829 | 180° |
| C165948 | Y −1.40 mm. The FC variant also has shorter silkscreen. |
| C431535 | X +2.05 mm from peg midpoint (0.55 mm to body centre plus 1.50 mm) |

Connector translations are estimates from the FC preview. Check locating
holes, shell tabs and pin 1 in the manufacturer's placement review.

The SO, SOT and USB footprints are modified copies of KiCad 10 library
footprints by the KiCad Library team, under
[CC BY-SA 4.0 with the KiCad library exception](https://www.kicad.org/libraries/license/).
The jack derives from this project's PJ-320D footprint. The board-specific
footprint generators do not overwrite these variants.
