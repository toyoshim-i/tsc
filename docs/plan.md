# Plans and Ideas

Work that is agreed or worth remembering but not started. Move an item to
the relevant spec when it is implemented, and delete it here.

## Next revision of the cartridge boards

- **SWD (Famicom; done on MSX Rev 2)**: replace the JST SH connector `J3` with three
  test pads for `SWCLK`, `GND` and `SWDIO` on the side without parts,
  about 2 mm wide at 2.54 mm pitch, with names on the silkscreen. The
  connector adds assembly cost for a rarely used port, and through-holes
  would take space on the component side.
  - On the current Famicom board `C41` sits in front of the opening of
    `J3`, so a plug does not fit. Use USB, or solder wires to the three
    signal pads at the rear of `J3`.
- **Ground around the crystal and the RP2350B (Famicom)**: the most likely
  cause of the fast clock and the USB failure below.
  - Keep the bottom layer under and around the crystal free of signals, with
    unbroken GND from the crystal and its load capacitors to the ground pad
    of the RP2350B. Now `H[0]`, `H[1]` (PPU A10, A11), `G[26]`, `RUN` and
    `PWM_R` cut it, and the GND path is 34-39 mm long. It is 13-17 mm on the
    MSX board, which does not fail.
  - Give the bus buffers a short GND return too: 35-82 mm now, 26-36 mm on
    the MSX board.
- **Decoupling at the RP2350B (Famicom; done on MSX Rev 2)**: put 100 nF at each of the
  `IOVDD` pins 5, 15, 24 and 29 and at `DVDD` pins 10 and 32, within 2 mm,
  with a short path to the ground pad.
  - The netlist has these capacitors (`C_IOVDD1`..`4`, `C_DVDD1`,
    `C_DVDD2`), but they were placed on the other side of the chip: the
    nearest one is 18 mm of trace away from pin 29, which is next to `XIN`.
    The MSX board shows that this alone does not cause the failure.
  - Close the `V3_D` trace into a ring instead of ending it at pin 29.
  - `IOVDD` pin 50 and `DVDD` pin 51 are 4-5 mm away on the Famicom board
    because of the CHR lines. Bring them closer too.
- For every supply pin, check the whole loop on the finished board data, not
  in the netlist: the supply trace to the capacitor plus the GND copper from
  the capacitor to the ground pad. Consider 4 layers if 2 layers cannot do it.
- Repeat the bench test below on the first new board, with a PLL ratio such as
  12 MHz x 131 / 14. At 150 MHz every GPIO edge falls on one of only 25 phases
  of the crystal clock, so the test can miss a narrow window.
- **USB pair (Famicom)**: route `RP_USB_D_P` and `RP_USB_D_N` as a pair on one
  layer over unbroken GND, away from the PPU, CHR and PWM traces, with the
  27 ohm resistors `R8` and `R9` beside the RP2350B. Now PPU A12 (`H[2]`)
  runs beside `RP_USB_D_N` for about 6 mm at a 0.2 mm gap. This is not the
  cause of the failure below, because USB also fails with that line still.
  Driving the neighbours `H[6]` and `H[8]` alone did no harm. PPU A12 itself
  could not be driven on the bench.
- **Mono level (Famicom)**: change `R_TSC` in `audio_mix.v` from 15 kohm to
  6.2 kohm and remove `MONO_GAIN` from `aun/rp2350b_fc.aun`.
  - Measured on an unmodified console with a VRC6 level test ROM: the
    expansion is 7.2 dB quieter than the 2A03. Original cartridges are
    within about 1 dB of equal.
  - With the 0.4 kohm source impedance the change gives +7.4 dB. Unlike the
    digital gain it does not limit the peaks, so check that the console's
    amplifier does not clip at full scale.
  - Workaround on Rev 1: the firmware multiplies the mono output by 2.29
    (+7.2 dB) and soft-clips the peaks. This applies to the synth and to
    games, so the new resistor changes neither. Measured with it: the
    expansion is 0.7 to 0.9 dB below the 2A03.
  - Loud synth passages audibly distort with the workaround. This is accepted
    on Rev 1, because the loudness is right. Listen to the same passages on
    the new board.
- **Mono output bench verification (MSX Rev 2)**: hardware is implemented in
  MSX Rev 2 (`SN74LVC1T45DBVR` powered from filtered MSX `+5V`, 150 Ω/12 nF +
  220 Ω/6.8 nF LPF, `120 Ω` DC-coupled series resistor, ≈ 505 Ω / 2.5 V DC;
  see [msx-cartridge-spec.md](msx-cartridge-spec.md)). Remaining checks for the
  Rev 2 prototype and firmware:
  - Scale mono samples by `3.3/5` in MSX Rev 2 firmware.
  - Before the order, confirm the DC voltage at pin 49 with a real SCC cartridge.
  - Acceptance on the Rev 2 board: with both cartridges inserted the two SCCs
    are equal, and the Rev 2 board alone gives +9.1 dB over PSG on SANYO MPC-2.
  - Confirm `SOUNDIN` stays Hi-Z when the MSX is off and USB is plugged in.
  - Rev 1 keeps its level. No digital gain can replace the DC level.

### Findings behind the ground and crystal changes

On Rev 1 of the Famicom board the RP2350B runs 0.23% fast while the console
runs, so the expansion sound is 4 cents sharp, and USB stops within about 2 s
until the host resets the port. Both come from extra edges on the 12 MHz
crystal clock, which feeds both PLLs. The clock is right with the console off,
or with RESET held.

Bench test with the cartridge off the console, a square wave on GPIO pins:

| Lines switched together | Famicom USB | Famicom clock | MSX board |
| :--- | :--- | :--- | :--- |
| One data line, any of the eight | works | right | right |
| Data lines `D0`-`D7` | stops in 0.01 s | up to +1.8% | right |
| `D0`-`D7`, only driving high | stops in 8 of 8 settings | +0.08% to +0.2% | right |
| `D0`-`D7`, only pulling low | stops in 3 of 8 settings | 0 to +0.1% | right |
| CHR bank lines (1 kohm in series) | works | right | - |

On the MSX board one single line (`D0`) was tried. Both boards lack the same
decoupling capacitors and the MSX data lines are longer, so the load is no
smaller there. What differs is the ground around the crystal. The placement and
the other traces differ as well, so this is the most likely cause, not a proof.
Weaker or slower pad settings do not prevent the failure. The USB adapter and
bank switching are not the cause. Toggling PPU A10, A11 or A12 from a test ROM
did not raise the error, but a small effect of these lines would be hidden by
the error that is always there.

Workaround on Rev 1: `init_clocks_150mhz_strong_crystal()` in
`aun/rp2350/hw.aun` sets the crystal oscillator to its strongest range. The
error drops to about 0.06% (1 cent). The estimated drive level is 0.06 mW of
the 0.2 mW the crystal allows, but the range is not specified for 12 MHz.
USB still stops while the console runs, so transfer files with the console
off. The MSX board does not need the workaround: it passes the bench test,
and USB kept working through several game transfers with the cartridge in
the console. In a running MSX its pitch is 38 ppm (0.07 cents) below the
PSG, within crystal tolerance.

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
