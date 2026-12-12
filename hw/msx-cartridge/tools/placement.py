"""Footprint placement in board-frame coordinates (see tools/shell.py).

Keyed by kinema instance path: path -> (u, v, rotation_deg). u runs along
the finger edge (0 = left viewed from F.Cu), v up from the finger edge.
All parts are on F.Cu (single-sided JLCPCB assembly).

Floor plan (fingers L->R: SOUNDIN/+5V/GND, D, A, control):
  v  0..9.5   fingers           v 9.5..11  shell rib (no parts)
  v 11..20    bus buffers over the finger columns they serve; slot power
              entry (D_MSX, bulk cap) and the AGND net tie bottom left
  v 20..30    3.3 V bus channel: GPIO order is permuted here (both layers)
  v 30..42    RP2350B rot 90: bus on its bottom/right, QSPI flash on its
              left (right column facing the QSPI pins), SMPS at the top-left
              corner, crystal/SWD on the right
  u  0..19    analog column above the left boss: three LPF chains, 3V3_A
              LDO and the line-out jack, on its own AGND pour
  v 44..63    line-out jack on the top edge (through the shell wall);
              USB-C on the right edge facing right, BOOTSEL and the 3V3_D
              LDO next to it (inside the shell)
"""

import shell

PLACE = {
    "J_SLOT": (shell.EDGE_PIN2_U, shell.FINGER_CENTER_V, 0),
    # bus buffers, A side (pins 1-10) facing the fingers; each centred over
    # the finger columns it serves (channel order in src/bus_if.v)
    "BUS.U_DATA": (18.6, 16.5, 90),
    "BUS.U_ADDR_LO": (28.9, 16.5, 90),
    "BUS.U_ADDR_HI": (39.0, 16.5, 90),
    "BUS.U_CTRL": (48.5, 16.5, 90),
    "BUS.U_WAIT": (54.0, 15.0, 270),
    "BUS.C_DATA": (14.2, 18.6, 270),
    "BUS.C_ADDR_LO": (24.5, 18.6, 270),
    "BUS.C_ADDR_HI": (34.6, 18.6, 270),
    "BUS.C_CTRL": (44.1, 18.6, 270),
    "BUS.C_WAIT": (54.0, 21.3, 0),
    "BUS.R_WAIT": (54.0, 19.0, 270),
    # slot power entry and the single AGND tie next to GND pins 41/43
    "PWR.D_MSX": (6.0, 13.0, 180),
    "PWR.C_5V": (10.0, 15.6, 90),
    "NT_AGND": (12.2, 12.4, 0),
    # MCU and QSPI flash (flash right column faces the QSPI pins)
    "MCU.U_MCU": (36.0, 36.0, 90),
    "MCU.U_FLASH": (24.0, 36.0, 0),
    "MCU.C_FLASH": (27.0, 39.65, 180),
    "MCU.R_QSPI_SS": (21.6, 39.65, 0),
    # MCU decoupling: bottom row, right side, top row, left side
    "MCU.C_IOVDD1": (24.0, 57.0, 90),
    "MCU.C_DVDD1": (26.5, 57.0, 90),
    "MCU.C_IOVDD2": (29.0, 57.0, 90),
    "MCU.C_IOVDD3": (42.3, 43.1, 90),
    "MCU.C_IOVDD4": (43.0, 46.4, 90),
    "MCU.C_DVDD2": (24.0, 45.8, 270),
    "MCU.C_IOVDD5": (40.6, 43.1, 90),
    "MCU.C_IOVDD6": (37.2, 43.1, 90),
    "MCU.C_DVDD3": (35.4, 43.1, 90),
    "MCU.C_ADC_AVDD": (33.6, 43.1, 90),
    "MCU.C_IOVDD7": (31.9, 43.1, 90),
    "MCU.C_IOVDD8": (31.5, 57.0, 90),
    "MCU.C_USB_OTP": (30.9, 46.9, 0),
    "MCU.C_QSPI_IOVDD": (32.45, 45.35, 0),
    # core SMPS at the top-left corner (pins 61-65)
    "MCU.L_VREG": (26.6, 41.45, 180),
    "MCU.C_VREG_VIN": (29.4, 39.1, 90),
    "MCU.C_V1_1": (24.0, 42.8, 270),
    "MCU.C_VREG_AVDD": (30.2, 43.1, 90),
    "MCU.R_VREG_AVDD": (28.6, 44.6, 270),
    # crystal right of XIN/XOUT; G21-G27 turn down between it and the MCU,
    # XOUT_R loops over the crystal top to pad 3
    "MCU.Y_XO": (47.4, 35.4, 0),
    "MCU.R_XOUT": (43.8, 36.25, 0),
    "MCU.C_XIN": (46.3, 32.25, 270),
    "MCU.C_XOUT": (50.7, 35.4, 270),
    "MCU.J_SWD": (51.0, 41.0, 90),
    # SWD / RUN / GPIO30 / GPIO31 leave U3's right side as one nested F.Cu
    # fan, so the test pads run in the opposite order of the pins
    "MCU.R_RUN": (49.4, 48.25, 270),
    "MCU.TP_RUN": (49.4, 45.6, 0),
    "MCU.TP_GPIO30": (47.2, 45.6, 0),
    "MCU.TP_GPIO31": (45.0, 45.6, 0),
    # USB-C on the right edge facing right (free shell space beyond the
    # board), BOOTSEL beside it; both stay inside the closed shell
    "USB.J_USB": (62.3, 50.0, 90),
    "USB.R_CC1": (55.0, 45.6, 180),
    "USB.R_CC2": (55.0, 54.4, 180),
    "MCU.R_USB_DP": (55.0, 50.75, 0),
    "MCU.R_USB_DM": (55.0, 49.25, 0),
    "PWR.D_USB": (51.9, 50.0, 270),
    "MCU.SW_BOOTSEL": (53.5, 59.0, 0),
    "MCU.R_BOOTSEL": (21.6, 41.3, 180),
    "PWR.U_LDO_D": (44.0, 52.0, 0),
    "PWR.C_LDO_D_IN": (41.0, 52.0, 90),
    "PWR.C_3V3_D": (47.4, 52.0, 90),
    # analog column (left): AGND pour, 3V3_A LDO, three LPF chains, jack
    "PWR.U_LDO_A": (14.0, 49.5, 0),
    "PWR.C_LDO_A_IN": (11.0, 49.5, 90),
    "PWR.C_3V3_A": (17.05, 49.5, 90),
    "J_LINE": (6.2, 57.85, 270),
    "R_BLEED_L": (12.7, 56.0, 0),
    "R_BLEED_R": (12.7, 58.4, 0),
    "AUD_M.U_BUF": (16.55, 32.0, 180),
    "AUD_M.C_BUF": (16.4, 34.45, 0),
    "AUD_M.R_LPF1": (13.0, 32.0, 0),
    "AUD_M.C_LPF1": (10.5, 33.4, 90),
    "AUD_M.R_LPF2": (8.0, 32.0, 0),
    "AUD_M.C_LPF2": (5.6, 33.4, 90),
    "AUD_M.C_AC": (3.0, 33.4, 90),
    "AUD_L.U_BUF": (16.55, 38.2, 180),
    "AUD_L.C_BUF": (16.4, 40.65, 0),
    "AUD_L.R_LPF1": (13.0, 38.2, 0),
    "AUD_L.C_LPF1": (10.5, 39.6, 90),
    "AUD_L.R_LPF2": (8.0, 38.2, 0),
    "AUD_L.C_LPF2": (5.6, 39.6, 90),
    "AUD_L.C_AC": (3.0, 39.6, 90),
    "AUD_R.U_BUF": (16.55, 44.4, 180),
    "AUD_R.C_BUF": (16.4, 46.85, 0),
    "AUD_R.R_LPF1": (13.0, 44.4, 0),
    "AUD_R.C_LPF1": (10.5, 45.8, 90),
    "AUD_R.R_LPF2": (8.0, 44.4, 0),
    "AUD_R.C_LPF2": (5.6, 45.8, 90),
    "AUD_R.C_AC": (3.0, 45.8, 90),
}
