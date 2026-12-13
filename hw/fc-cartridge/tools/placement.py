"""Footprint placement in board-frame coordinates (see tools/shell.py).

Keyed by kinema instance path: path -> (u, v, rotation_deg). All parts are
on F.Cu, the side away from the label.

Floor plan (fingers L->R from F.Cu: +5V, PPU bus, audio/GND, CPU bus):
  v  0..10.7  tongue with the fingers
  left        CHR-RAM over the PPU fingers, slot power entry beside it; above
              it the line-out jack, three LPF chains and the two LDOs
  centre      APU/TSC mixer next to the audio fingers, shell slot above
  right       CPU bus buffers over their fingers, 3.3 V bus channel
              (v 20..30), RP2350B with flash left and crystal/SWD right, USB-C
              on the top edge (reachable with the shell open)

The RP2350B block (flash, SMPS, crystal, SWD, decoupling) is the MSX board's,
shifted by MCU_DU, so tools/handroute.py reuses its fixed copper.
"""

import shell

MCU_DU = 26.0

# same coordinates as hw/msx-cartridge/tools/placement.py, before the shift
_MCU_BLOCK = {
    "MCU.U_MCU": (36, 36, 90),
    "MCU.U_FLASH": (24, 36, 0),
    "MCU.C_FLASH": (27, 39.65, 180),
    "MCU.R_QSPI_SS": (21.6, 39.65, 0),
    "MCU.C_IOVDD3": (42.3, 43.1, 90),
    "MCU.C_IOVDD4": (43, 46.4, 90),
    "MCU.C_DVDD2": (24, 45.8, 270),
    "MCU.C_IOVDD5": (40.6, 43.1, 90),
    "MCU.C_IOVDD6": (37.2, 43.1, 90),
    "MCU.C_DVDD3": (35.4, 43.1, 90),
    "MCU.C_ADC_AVDD": (33.6, 43.1, 90),
    "MCU.C_IOVDD7": (31.9, 43.1, 90),
    "MCU.C_USB_OTP": (30.9, 46.9, 0),
    "MCU.C_QSPI_IOVDD": (32.45, 45.35, 0),
    "MCU.L_VREG": (26.6, 41.45, 180),
    "MCU.C_VREG_VIN": (29.4, 39.1, 90),
    "MCU.C_V1_1": (24, 42.8, 270),
    "MCU.C_VREG_AVDD": (30.2, 43.1, 90),
    "MCU.R_VREG_AVDD": (28.6, 44.6, 270),
    "MCU.Y_XO": (47.4, 35.4, 0),
    "MCU.R_XOUT": (43.8, 36.25, 0),
    "MCU.C_XIN": (46.3, 32.25, 270),
    "MCU.C_XOUT": (50.7, 35.4, 270),
    "MCU.J_SWD": (51, 41, 90),
    "MCU.R_RUN": (49.4, 48.25, 270),
    "MCU.TP_RUN": (49.4, 45.6, 0),
    "MCU.TP_GPIO30": (47.2, 45.6, 0),
    "MCU.TP_GPIO31": (45, 45.6, 0),
    "MCU.R_BOOTSEL": (21.6, 41.3, 180),
}

PLACE = {k: (u + MCU_DU, v, r) for k, (u, v, r) in _MCU_BLOCK.items()}
PLACE.update({
    "J_SLOT": (shell.EDGE_U, shell.TONGUE_V, 0),
    "MCU.C_IOVDD1": (45.2, 45.4, 90),
    "MCU.C_DVDD1": (47.2, 45.4, 90),
    "MCU.C_IOVDD2": (45.2, 49.2, 90),
    "MCU.C_IOVDD8": (47.2, 49.2, 90),
    "MCU.R_USB_DP": (63.25, 46.9, 90),
    "MCU.R_USB_DM": (64.75, 46.9, 90),
    "MCU.SW_BOOTSEL": (54, 52.9, 0),
    # USB-C on the top edge facing up, CC resistors beside the 27R pair
    "USB.J_USB": (64.0, 53.66, 180),
    "USB.R_CC1": (67.3, 46.9, 270),
    "USB.R_CC2": (60.7, 46.9, 270),
    "PWR.D_USB": (74.5, 52.5, 90),
    # CPU bus buffers, 5 V side (pins 1-10) facing the fingers
    "BUS.U_CTRL": (48.0, 16.5, 90),
    "BUS.U_ADDR_LO": (57.0, 16.5, 90),
    "BUS.U_DATA": (67.0, 16.5, 90),
    "BUS.U_ADDR_HI": (77.0, 16.5, 90),
    "BUS.C_CTRL": (43.6, 18.6, 270),
    "BUS.C_ADDR_LO": (52.6, 18.6, 270),
    "BUS.C_DATA": (62.6, 18.6, 270),
    "BUS.C_ADDR_HI": (72.6, 18.6, 270),
    "BUS.U_IRQ": (45.0, 24.0, 180),
    "BUS.C_IRQ": (45.0, 26.8, 0),
    "BUS.R_IRQ": (45.0, 28.6, 0),
    # CHR-RAM: pins 15-28 towards the F.Cu fingers, 14-1 over the B.Cu ones
    "CHR.U_CHR": (21.0, 18.6, 270),
    "CHR.C_CHR": (32.0, 13.6, 90),
    "CHR.JP_MIRROR": (35.9, 12.4, 0),
    # slot power entry at pin 30, then up the left edge to the LDOs
    "PWR.D_FC": (5.6, 14.2, 270),
    "PWR.C_5V": (5.6, 19.4, 90),
    "PWR.U_LDO_D": (39.2, 52.5, 0),
    "PWR.C_LDO_D_IN": (36.2, 52.5, 90),
    "PWR.C_3V3_D": (42.5, 52.5, 90),
    "PWR.U_LDO_A": (29.0, 50.0, 0),
    "PWR.C_LDO_A_IN": (26.0, 50.0, 90),
    "PWR.C_3V3_A": (32.05, 50.0, 90),
    "J_LINE": (8.0, 51.65, 270),
    "R_BLEED_L": (14.5, 49.8, 0),
    "R_BLEED_R": (14.5, 52.2, 0),
    # expansion audio mixer, AGND tie next to slot GND pin 16
    "NT_AGND": (41.2, 12.6, 180),
    "MIX.C_APU": (39.4, 17.0, 90),
    "MIX.R_APU": (37.7, 17.0, 90),
    "MIX.R_OUT": (41.2, 17.0, 90),
    "MIX.U_MIX": (38.6, 21.6, 0),
    "MIX.R_FB": (38.6, 24.4, 0),
    "MIX.R_TSC": (35.2, 21.0, 90),
    "MIX.C_MIX": (41.9, 22.0, 90),
    "MIX.C_VREF": (35.2, 24.6, 90),
    "MIX.R_VREF_L": (35.2, 28.0, 90),
    "MIX.R_VREF_H": (36.9, 28.0, 90),
    "MIX.C_VAMP": (39.2, 28.0, 90),
    "MIX.R_VAMP": (41.4, 28.0, 90),
    "AUD_M.U_BUF": (33.15, 32, 180),
    "AUD_M.C_BUF": (33, 34.45, 0),
    "AUD_M.R_LPF1": (29.6, 32, 0),
    "AUD_M.C_LPF1": (27.1, 33.4, 90),
    "AUD_M.R_LPF2": (24.6, 32, 0),
    "AUD_M.C_LPF2": (22.2, 33.4, 90),
    "AUD_M.C_AC": (19.6, 33.4, 90),
    "AUD_L.U_BUF": (33.15, 38.2, 180),
    "AUD_L.C_BUF": (33, 40.65, 0),
    "AUD_L.R_LPF1": (29.6, 38.2, 0),
    "AUD_L.C_LPF1": (27.1, 39.6, 90),
    "AUD_L.R_LPF2": (24.6, 38.2, 0),
    "AUD_L.C_LPF2": (22.2, 39.6, 90),
    "AUD_L.C_AC": (19.6, 39.6, 90),
    "AUD_R.U_BUF": (33.15, 44.4, 180),
    "AUD_R.C_BUF": (33, 46.85, 0),
    "AUD_R.R_LPF1": (29.6, 44.4, 0),
    "AUD_R.C_LPF1": (27.1, 45.8, 90),
    "AUD_R.R_LPF2": (24.6, 44.4, 0),
    "AUD_R.C_LPF2": (22.2, 45.8, 90),
    "AUD_R.C_AC": (19.6, 45.8, 90),
})
