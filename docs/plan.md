# Plans and Ideas

Work that is agreed or worth remembering but not started. Move an item to
the relevant spec when it is implemented, and delete it here.

## Next revision of the cartridge boards

- **First Famicom Rev 2 board**: the layout is done
  ([README](../hw/fc-cartridge/README.md)), nothing is ordered or built yet.
  - Repeat the bench test below, with a PLL ratio such as 12 MHz x 131 / 14.
    At 150 MHz every GPIO edge falls on one of only 25 phases of the crystal
    clock, so the test can miss a narrow window. Then check pitch and USB with
    the console running.
  - Remove `MONO_GAIN` from `aun/rp2350b_fc.aun` for Rev 2 and keep it for
    Rev 1, where it multiplies by 2.29 (+7.2 dB) and soft-clips the peaks.
    `R_TSC` is now 6.2 kohm, which gives +7.4 dB with the 0.4 kohm source
    impedance. With both the sound would be 7 dB too loud.
  - Check for clipping at full scale. The mixer output is then about 4.9 Vpp
    from TSC alone, which leaves the op amp almost no headroom on its 5 V
    supply. The console's amplifier may clip as well.
  - Loud synth passages audibly distort on Rev 1 because of the soft clip.
    Listen to the same passages.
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

These led to the Rev 2 layout. On Rev 1 of the Famicom board the RP2350B runs
0.23% fast while the console runs, so the expansion sound is 4 cents sharp,
and USB stops within about 2 s until the host resets the port. Both come from extra edges on the 12 MHz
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
