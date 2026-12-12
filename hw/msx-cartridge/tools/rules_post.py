#!/usr/bin/env python3
"""Append custom DRC rules to the kinema-generated board.kicad_dru.

Netclass dimensions and board minimums come from kinema.toml ([rules],
[netclass.*]). kinema regenerates board.kicad_dru on every `kinema rules`
run, so rules it cannot express (length / skew) are appended here.

Run after:  kinema rules
"""

from pathlib import Path

PROJECT = Path(__file__).resolve().parent.parent
MARK = "# --- tools/rules_post.py ---"

# Keep the QSPI flash bus short and the four data lines matched so XIP runs
# without extra boot/clock-divider margin. The flash pin ring and the RP2350
# QSPI pins run in opposite senses, so SS/SD1/SD2 hop over to B.Cu and come in
# around 16 mm (two vias counted); SD0/SD3 are tuned to them. SCLK only adds
# to the round trip the QMI RX delay absorbs, so it stays short and unmatched.
# SS also reaches the BOOTSEL button, so its net length is not the flash path.
DATA = " || ".join(f"A.NetName == 'MCU.QSPI_SD{i}'" for i in range(4))
CUSTOM_DRU = f"""
{MARK}
(rule "qspi_length"
  (condition "A.NetClass == 'QSPI' && A.NetName != 'MCU.QSPI_SS'")
  (constraint length (max 17mm)))

(rule "qspi_data_skew"
  (condition "{DATA}")
  (constraint skew (max 1mm)))
"""


def main():
    dru_path = PROJECT / "board.kicad_dru"
    dru = dru_path.read_text().split("\n" + MARK)[0].rstrip() + "\n"
    dru_path.write_text(dru + CUSTOM_DRU)
    print(f"{dru_path.name}: custom rules appended")


if __name__ == "__main__":
    main()
