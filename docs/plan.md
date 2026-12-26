# Plans and Ideas

Work that is agreed or worth remembering but not started. Move an item to
the relevant spec when it is implemented, and delete it here.

## Next revision of the cartridge boards

- **SWD (Famicom and MSX)**: replace the JST SH connector `J3` with three
  test pads for `SWCLK`, `GND` and `SWDIO` on the side without parts,
  about 2 mm wide at 2.54 mm pitch, with names on the silkscreen. The
  connector adds assembly cost for a rarely used port, and through-holes
  would take space on the component side.
  - On the current Famicom board `C41` sits in front of the opening of
    `J3`, so a plug does not fit. Use USB, or solder wires to the three
    signal pads at the rear of `J3`.
- **USB differential pair isolation (Famicom)**: keep `RP_USB_D_P` and
  `RP_USB_D_N` away from PPU/CHR bus and PWM traces, routed as a tightly
  coupled pair with GND guard traces on both sides (or over an unbroken
  inner GND plane if moving to 4 layers).
  - On the current 2-layer 1.2 mm Famicom board, `H[2]` (`PPU_A12`, driven
    by `74LVC245A`) runs parallel to `RP_USB_D_N` only for 9.35 mm on
    `B.Cu` at 0.39 mm pitch (0.19 mm gap), and `H[8]` (`CHR_B14`) runs
    parallel to `RP_USB_D_P` only for 6.66 mm on `B.Cu` at 0.45 mm pitch
    (0.25 mm gap), with `H[6]` (`CHR_B12`) and `PWM_*` also within 0.5 mm.
    While the console runs, asymmetric crosstalk causes `SE1` / CRC /
    bit-stuff errors that stall the RP2350 USB receiver (within ~1 s on
    high-CHR-activity games, longer on quieter games; 0 errors with
    console power off).

## Idea: Game Boy expansion sound cartridge

A TSC-16 cartridge that plays through the console speaker. Nothing has
been built or measured. The figures are estimates.

- **Audio**: mono into `VIN` (cartridge pin 31), which the console mixes
  with its own sound. Other projects report 0–4 V on the original model
  and 1.9–2.5 V on the Game Boy Color, no support on the Game Boy
  Advance, and conflicting results on the Pocket.
- **Bus**: PIO and DMA answer ROM reads without the CPU. Bank registers
  also go through PIO and DMA, sound writes go to a DMA ring that the
  synth core drains once per block, and sound reads come from an SRAM
  mirror. This could leave the second core off.
- **Mapper**: MBC5, with the sound registers in an unused RAM bank at
  `$A000–$BFFF`. MBC1, MBC2 and MBC3 without a clock look feasible.
- **Board**: address and data lines through series resistors instead of
  level shifters, mono output only, and a buck converter in place of the
  main LDO.
- **Power**: about 65 mA from the console, or roughly 40% of the battery
  life with an original cartridge. USB power is optional.

Check first:

1. Latency of a ROM read served straight from QSPI flash. It has to fit
   in about 600–700 ns at normal speed. Double speed needs the ROM in
   SRAM. A Pico 2 is enough for this test.
2. Whether each console keeps its supply stable at 60–100 mA, also with
   worn batteries.

References:
[Croco Cartridge V2 firmware](https://github.com/shilga/rp2350-gameboy-cartridge-firmware)
(RP2350B, PIO and DMA reads, GPLv3, so do not copy code),
[its board](https://github.com/shilga/rp-gameboy-cartridge-hw),
[musicboy](https://github.com/psobot/musicboy) (audio through `VIN`),
[power measurements of flash cartridges](https://gekkio.fi/blog/2021/power-consumption-of-game-boy-flash-cartridges/).
