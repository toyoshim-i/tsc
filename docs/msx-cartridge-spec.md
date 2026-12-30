# RP2350B MSX Cartridge Hardware & Firmware Specification

This document specifies the **MSX cartridge hardware design and RP2350B firmware architecture** at schematic-ready detail (slot edge-connector mapping, level shifting, power/analog LPF, CPU address map, ASCII8 upward-compatible banking, `$5000`/`$5100` I/O window, `/WAIT` timing, and dual-core SRAM layout).

For the host-independent sound synthesis core (Sound Block registers `+$000..=+$1FF`, Sample/Patch formats, FM, TPT SVF, 5-stage EG, LFO, and 24 kHz FDN reverb), see **[chip-spec.md](chip-spec.md)**.

---

## 1. Hardware Platform & Circuit Architecture

- **MCU**: RP2350B (A4 stepping, QFN-80, 48 GPIOs), 12 MHz crystal (`XOSC`), **150 MHz** `CLK_SYS` (`12 MHz × 125 ÷ 5 ÷ 2`). Core SMPS, crystal, and decoupling follow the *Hardware design with RP2350* minimal design: `ABM8-272-T3` + 2× `15 pF` + `1 kΩ` series on `XOUT`; `AOTA-B201610S3R3` 3.3 µH with its polarity dot on `VREG_LX`; `4.7 µF` on `VREG_VIN`, `VREG_FB`/`DVDD` output and `VREG_AVDD` (fed via `33 Ω`); `100 nF` per remaining supply pin.
- **Flash**: `W25Q128JVSIQ` (16 MiB, **SOIC-8 208-mil**) on the dedicated QSPI pins, `QSPI_SS` 10 kΩ pull-up footprint left DNP as in the RP2350 minimal design.

### 1.1 Power

| Rail | Source | Part | Load |
| --- | --- | --- | --- |
| `+5V_IN` | MSX slot `+5V` (Pins 45, 47) **OR** USB-C `VBUS`, each through a `B5819W` Schottky diode | — | Diode-OR prevents USB from back-feeding the MSX and vice versa |
| `3V3_D` | `+5V_IN` | `AP2112K-3.3` (600 mA) | RP2350B, Flash, `74LVC245A` ×3, `74CB3T3245`, `74LVC1G08`, `74LVC1G07` |
| `3V3_A` | `+5V_IN` | `TPS7A20` 3.3 V (low-noise, 300 mA) | `74LVC1G125` ×2 (L/R line out), `74LVC1T45` `VCCA`/`DIR` (mono `SOUNDIN`) |
| `V5_M` | MSX slot `+5V` (before `D_MSX`) | `10 Ω` + `10 µF` RC filter to `AGND` | `74LVC1T45` `VCCB` (mono `SOUNDIN` 5 V output stage; stays unpowered when MSX is off) |

- **Current budget**: ≤ 150 mA from `+5V` (RP2350B @ 150 MHz dual-core + Flash + logic ≈ 80–100 mA, ΣΔ output stage ≈ 25 mA peak).
- **Decoupling**: `10 µF` bulk per rail + `0.1 µF` per supply pin.
- **Ground**: Analog ground (LPF, jack sleeve) is a separate pour joined to digital ground at a single point next to slot GND Pins 41/43. Digital return currents must not flow through the analog pour.
- Unused slot pins `+12V` (48), `-12V` (50), `CLOCK` (42), `SW1`/`SW2` (44/46) are left unconnected.

### 1.2 5 V ↔ 3.3 V Bus Interface

- **Address & Control Inputs** (`A0–A15`, `/SLTSL`, `/IORQ`, `/MREQ`, `/RD`, `/WR`, `/RESET`): 3× `74LVC245A` @ `3V3_D`, A side = MSX, B side = RP2350B, `DIR` tied High (A→B), `/OE` tied Low. Unused channels (`U_CTRL` A6..A7) have their A inputs tied to GND.
- **Data Bus (`D0–D7`)**: 1× `74CB3T3245` bus switch @ `3V3_D` (5 V-tolerant, passive bidirectional, no `DIR` pin). In Rev 2, `/OE` is driven by a single `74LVC1G08` AND gate (`DATA_OE_N = /SLTSL & /IORQ` from buffered `GPIO 24` and `GPIO 30`), so the RP2350B is connected to the MSX data bus during both own-slot memory cycles and Z80 I/O cycles (enabling `OUT ($A0)/($A1)` PSG snooping while staying completely isolated on unrelated slots/cycles). Direction is decided purely by `PIO0` SM1 `pindirs`, so no on-board direction control exists.
  - Before firmware starts (GPIOs isolated / inputs) the switch can only connect MSX → RP2350B inputs, so the bus is never driven at power-up.
  - With the MSX powered off but USB connected, `/RESET` reads Low, and the firmware's read fast path (`MSX_ROM_READ_VAL` requires `/RESET = 1`) never drives the bus.
- **`/WAIT` (`GPIO 29`)**: `74LVC1G07` open-drain buffer @ `3V3_D`, input = `GPIO 29` with a `10 kΩ` pull-up to `3V3_D`, output → MSX Pin 7. The firmware emulates open drain (`OE_SET` = drive Low, `OE_CLR` = Hi-Z), so GPIO Low ⇒ `/WAIT` asserted, Hi-Z ⇒ pull-up ⇒ released. The pull-up keeps `/WAIT` released before firmware starts.
- `/CS1`, `/CS2`, `/CS12`, `/BUSDIR`, `/M1`, `/RFSH`, `/INT` are not used (all TSC-16 I/O is memory-mapped inside the slot; `/IORQ` is read-only for internal PSG snooping).

### 1.3 Audio Output (3-Channel ΣΔ PWM + Analog LPF)

- 48 kHz internal synthesis oversampled ×25 to **1.2 MHz** (`L = 125`, `TOP = 124`, active `1..=123`, 2nd-order noise shaping).
- **Re-clock buffer**: the L/R line-out PWM GPIOs each drive a `74LVC1G125` (`/OE` tied Low) powered from the quiet `3V3_A` rail, so `3V3_D` switching noise does not modulate the output amplitude (mono `SOUNDIN` uses the dual-supply `74LVC1T45` below).
- **LPF (per channel, optimized for low output impedance)**:

```text
1G125 ──[150 Ω]──┬──[220 Ω]──┬──|| 10 µF (X5R) ──> output stage
                 │           │
               12 nF       6.8 nF   (C0G/NP0; 12 nF is 0805)
                 │           │
                AGND        AGND
```

  | Metric (10 kΩ load) | Value |
  | --- | --- |
  | −3 dB | ≈ 39 kHz |
  | 20 kHz droop | ≤ 1.0 dB |
  | 1.2 MHz carrier | ≈ −45 dB |
  | Output impedance @ 1 kHz | ≈ 400 Ω |

  Peak charging current ≈ 1.65 V / 150 Ω ≈ 11 mA per channel, which the 1G125 (±24 mA) handles with margin.
- **Line out (`GPIO 32` L / `GPIO 33` R)**: LPF → `10 µF` → 3.5 mm stereo TRS jack, with a `47 kΩ` bleeder to AGND on each channel after the capacitor (prevents plug-in pops). **Line level only**: headphones are not supported (≈ 400 Ω source).
- **`SOUNDIN` (`GPIO 34` Mono — Rev 2 Konami SCC electrical match)**: powered directly from the MSX slot `+5V` (tapped before `D_MSX` through a `10 Ω` + `10 µF` RC filter `V5_M`) via a dual-supply `SN74LVC1T45DBVR` (`VCCA = DIR = 3V3_A`, `VCCB = V5_M`), followed by the identical 2nd-order RC LPF (`150 Ω / 12 nF`, `220 Ω / 6.8 nF`) and a **`120 Ω` DC-coupled series resistor** (no 10 µF AC coupling capacitor) straight into Pin 49.
  - **Konami SCC reference**: the `051650` R-2R ladder + CR LPF drives Pin 49 directly from 5 V CMOS at ≈ 500 Ω source resistance and ≈ 2.5 V DC bias (no coupling capacitor).
  - **Rev 2 match**: ≈ 15 Ω (`74LVC1T45` @ 5 V) + 150 Ω + 220 Ω + 120 Ω ≈ **505 Ω** output resistance and **2.5 V DC** mid-rail level, matching Konami SCC voltage, source impedance, and DC bias across consoles with direct slot mixing (e.g. SANYO MPC-2) as well as AC-coupled mixers. Firmware scales mono samples by `3.3 / 5` on Rev 2 to preserve the 0.29 V peak per full-volume SCC channel.
  - **Back-feed protection**: `SN74LVC1T45` features `Ioff` and `VCC`-isolation — whenever the MSX is powered off (`V5_M = 0 V`) while USB is connected (`3V3_A = 3.3 V`), its B output automatically goes Hi-Z and cannot back-feed the unpowered console through `SOUNDIN`.
  - Some machines do not connect `SOUNDIN` at all (e.g. Casio PV-7, Hitachi MB-H1, Yamaha SX-100). The line-out jack covers those.

### 1.4 Programming & Debug

- **USB-C** (USB 2.0 FS only): `CC1`/`CC2` each `5.1 kΩ` to GND, `D+`/`D−` via `27 Ω` series to RP2350B `USB_DP`/`USB_DM`, `VBUS` into the diode-OR (§1.1). Used for UF2 flashing via BOOTSEL and for a Composite USB device (`VID 0x16C0 / PID 0x1618`, `"TSC-16 MSX"`) combining Vendor Bulk ROM Upload (EP1 OUT, `tools/msx_upload.py`) and class-compliant **USB-MIDI 1.0 + `TSC16.BNK` SysEx** (EP2 OUT/IN), polled from Core 0's 1.5 kHz audio loop so standalone bench testing, ROM flashing, and live MIDI playback work without affecting Core 1's 0-wait MSX slot bus.
- **BOOTSEL**: tactile switch from `QSPI_SS` to GND through `1 kΩ`, positioned at `(53.50, 55.50)` behind the front title label recess. The custom SLA shell (`hw/case/msx_case.py`) has a dev variant with a `Ø3.5 mm` access hole under the title label and a right-wall window for USB-C; the product variant and commercial shells must be opened to reach the switch. No reset button: a full reset is an MSX power cycle.
- **RUN**: `10 kΩ` pull-up + test pad. **Not** connected to MSX `/RESET`, so an MSX reset does not reboot the RP2350B; firmware observes `/RESET` via `GPIO 28`.
- **SWD**: 3 bare-copper SMD test pads (`2.0 × 2.5 mm` at 2.54 mm pitch: `1=SWCLK`, `2=GND`, `3=SWDIO`, no solder paste, silkscreen-labeled) on `B.Cu` (non-component side), eliminating the Rev 1 JST-SH connector cost while keeping single-sided `F.Cu` SMT assembly.

### 1.5 Mechanical

- **Shell**: standard MSX ROM cartridge shell (Konami-style form factor, 109.0 × 69.4 × 16.0 mm, MSX Datapack Fig. 1.30 `d7` lock & `d5×11` guide holes at `u = -18.28 mm`; the PCB sits 5 mm right of the shell centerline seen from the front, `F.Cu` side).
- **PCB stackup & outline (Rev 2)**: 2-layer, 1.6 mm, single-sided (`F.Cu`) SMT. The finger section is 65.44 mm wide; above `v = 26.0 mm` an upper-right L-wing extends to `u = 78.80 mm` (`v = 26.0..63.0 mm`).
- **Edge connector**: 50 contacts (25 per side), 2.54 mm pitch, hard-gold fingers, 30° bevelled insertion edge.
- **Top edge**: 3.5 mm jack (`J_LINE`) at `(6.20, 55.80, rot=270)`, exiting through the top wall.
- **USB-C**: mounted at `(74.45, 50.00, rot=90)` on the L-wing so its front lip (`u = 79.50 mm`) sits recessed 0.72 mm inside the closed product shell's inner right wall (`u = 80.22 mm`) and 2.72 mm inside the outer wall (`u = 82.22 mm`). The companion SLA CAD (`hw/case/msx_case.py`) exports both a **product shell** (closed right wall) and a **dev shell** (13.0 × 7.6 mm rounded right-wall USB-C plug window) for the same PCB.

### 1.6 Parts (JLCPCB assembly)

All parts are chosen from the JLCPCB/LCSC catalog for JLCPCB PCBA ("Basic" parts avoid the extended-part fee). LCSC numbers were checked on 2026-12-11; re-check stock when ordering. The kinema leaf definitions live in `hw/msx-cartridge/lib/parts.v`.

| Ref / role | Part | LCSC | JLC class | Footprint | Footprint source |
| --- | --- | --- | --- | --- | --- |
| MCU | Raspberry Pi `RP2350B` | C42415655 | Ext | `tsc_msx:RP2350B_QFN-80_10x10mm_P0.4mm_EP3.4mm` | RP2350 Datasheet Fig. 150 (0.78×0.22 lands, EP 3.40, 2×2 paste, 5 GND vias) |
| Flash | Winbond `W25Q128JVSIQ` | C97521 | Basic | `Package_SO:SOIC-8_5.3x5.3mm_P1.27mm` | Matches datasheet §10.1 (E1 5.23, H 7.90, L 0.65) |
| Crystal | Abracon `ABM8-272-T3` 12 MHz | C20625731 | Ext | `tsc_msx:Crystal_Abracon_ABM8_3.2x2.5mm` | Abracon drawing 456603 (1.4×1.1 lands, 1.6 pitch) |
| Core inductor | Fenghua `PIM201610-3R3MTS00` 3.3 µH | C5137211 | Ext | `tsc_msx:L_2.0x1.6mm_Molded_VREG` | Common land with the RP2350 reference part Abracon `AOTA-B201610S3R3-101-T` (C42411119, out of stock at LCSC/JLCPCB as of 2026-12). The Fenghua part has no polarity mark, so check the `1V1` ripple on prototypes |
| Addr/ctrl buffers ×3 | Nexperia `74LVC245APW,118` | C6082 | Ext | `Package_SO:TSSOP-20_4.4x6.5mm_P0.65mm` | SOT360-1 |
| Data bus switch | TI `SN74CB3T3245PWR` | C15298 | Ext | `Package_SO:TSSOP-20_4.4x6.5mm_P0.65mm` | TI PW |
| Data bus `/OE` gate | TI `SN74LVC1G08DBVR` | C7666 | Ext | `Package_TO_SOT_SMD:SOT-23-5` | TI DBV (`/OE = /SLTSL & /IORQ`) |
| `/WAIT` driver | TI `SN74LVC1G07DBVR` | C7829 | Ext | `Package_TO_SOT_SMD:SOT-23-5` | TI DBV |
| Line-out PWM re-clock ×2 | TI `SN74LVC1G125DBVR` | C23654 | Ext | `Package_TO_SOT_SMD:SOT-23-5` | TI DBV (L/R stereo) |
| Mono `SOUNDIN` translator | TI `SN74LVC1T45DBVR` | C7843 | Ext | `Package_TO_SOT_SMD:SOT-23-6` | TI DBV (3.3 V → 5 V filtered, `Ioff` Hi-Z) |
| `3V3_D` LDO | Diodes `AP2112K-3.3TRG1` | C51118 | Ext | `Package_TO_SOT_SMD:SOT-23-5` | SOT-25 (1 VIN, 2 GND, 3 EN, 5 VOUT) |
| `3V3_A` LDO | TI `TPS7A2033PDBVR` | C2862740 | Ext | `Package_TO_SOT_SMD:SOT-23-5` | TI DBV (1 IN, 2 GND, 3 EN, 5 OUT) |
| Power OR ×2 | JSCJ `B5819W SL` | C8598 | Basic | `Diode_SMD:D_SOD-123` | Pad 1 = cathode |
| USB-C | HRO `TYPE-C-31-M-12` | C165948 | Ext | `Connector_USB:USB_C_Receptacle_HRO_TYPE-C-31-M-12` | Same HRO drawing |
| SWD | Bare-copper `B.Cu` pads | — | — | `tsc_msx:SWD_Pads_3x1_P2.54mm` | 3× 2.0×2.5 mm @ 2.54 mm pitch, excluded from BOM/CPL |
| BOOTSEL | XKB `TS-1187A-B-A-B` | C318884 | Basic | `Button_Switch_SMD:SW_Push_1P1T_XKB_TS-1187A` | Identical to XKB P.C.B LAYOUT |
| Line out | SHOU HAN `PJ-320D` | C431535 | Ext | `tsc_msx:Jack_3.5mm_SHOUHAN_PJ-320D_Horizontal` | Maker P.C.B LAYOUT. Tip = B, Ring = C, A and D to AGND |
| Slot edge | PCB fingers | — | — | `tsc_msx:MSX_Cartridge_Edge_2x25_P2.54mm` | MSX Wiki pin/side order; 1.7×8.0 fingers |
| R 10 Ω (`V5_M` RC filter) | `0603WAF100JT5E` | C22859 | Basic | 0603 | |
| R 27 Ω ×2 (USB) | `0603WAF270JT5E` | C25190 | Ext | `R_0603_1608Metric` | |
| R 33 Ω (`VREG_AVDD`) | `0603WAF330JT5E` | C23140 | Basic | 0603 | |
| R 120 Ω (`SOUNDIN` match) | `0603WAF1200T5E` | C22787 | Basic | 0603 | 1% series resistance for ~505 Ω SCC match |
| R 150 Ω ×3 / 220 Ω ×3 (LPF) | `0603WAF1500T5E` / `0603WAF2200T5E` | C22808 / C22962 | Basic | 0603 | |
| R 1 kΩ (XOUT, BOOTSEL) | `0603WAF1001T5E` | C21190 | Basic | 0603 | |
| R 5.1 kΩ ×2 (CC) | `0603WAF5101T5E` | C23186 | Basic | 0603 | |
| R 10 kΩ (pull-ups) | `0603WAF1002T5E` | C25804 | Basic | 0603 | |
| R 47 kΩ ×2 (jack bleeders) | `0603WAF4702T5E` | C25819 | Basic | 0603 | |
| C 15 pF ×2 (crystal) | Samsung `CL10C150JB8NNNC` C0G | C1644 | Basic | 0603 | |
| C 6.8 nF ×3 (LPF stage 2) | Murata `GRM1885C1H682JA01D` C0G | C162241 | Ext | 0603 | |
| C 12 nF ×3 (LPF stage 1) | Murata `GRM2195C1H123JA01D` C0G | C97906 | Ext | `C_0805_2012Metric` | 12 nF C0G is not offered in 0603 |
| C 100 nF (decoupling ×25) | Samsung `CL05B104KO5NNNC` | C1525 | Basic | `C_0402_1005Metric` | Rev 2: 0402 fits all 13 RP2350B caps < 2 mm on 2 layers |
| C 1 µF | Samsung `CL10A105KB8NNNC` | C15849 | Basic | 0603 | |
| C 4.7 µF ×3 (core SMPS) | Samsung `CL10A475KO8NNNC` 16 V | C19666 | Basic | 0603 | |
| C 10 µF (bulk, AC coupling ×3) | Samsung `CL21A106KAYNNNE` X5R 25 V | C15850 | Basic | `C_0805_2012Metric` | |

Notes:
- The custom footprints are generated by `hw/msx-cartridge/footprints/gen_footprints.py` into `tsc_msx.pretty`; edit the script, not the `.kicad_mod` files.
- The `+5V` budget stays well inside the MSX slot allowance of 300 mA per slot (MSX Wiki, cartridge slot notes).
- `PJ-320D` hole Y position is not dimensioned in the maker drawing; it is placed on the contact-row midline, as KiCad's PJ320D footprints do.

---

## 2. MSX 50-Pin Cartridge Slot ↔ RP2350B Pinout

All MSX bus signals fit contiguously within `GPIO 0..=29`, while 3-channel ΣΔ PWM audio uses RP2350B's extended `GPIO 32..=34`. The slot's pin order is scrambled, so the level shifters absorb the reordering: GPIO ↔ signal is fixed, while buffer channel assignment may be permuted freely for routing, including across the two address `74LVC245A`s (the board splits `A0–A15` by slot finger position, not by bit number).

| RP2350B GPIO | Signal | MSX Slot Pin | Buffer | Direction (at RP2350B) |
| --- | --- | --- | --- | --- |
| `GPIO 0` | `A0` | 28 | U1 `74LVC245A` | In |
| `GPIO 1` | `A1` | 27 | U1 | In |
| `GPIO 2` | `A2` | 30 | U1 | In |
| `GPIO 3` | `A3` | 29 | U1 | In |
| `GPIO 4` | `A4` | 32 | U1 | In |
| `GPIO 5` | `A5` | 31 | U1 | In |
| `GPIO 6` | `A6` | 22 | U2 | In |
| `GPIO 7` | `A7` | 21 | U2 | In |
| `GPIO 8` | `A8` | 24 | U2 `74LVC245A` | In |
| `GPIO 9` | `A9` | 17 | U2 | In |
| `GPIO 10` | `A10` | 20 | U2 | In |
| `GPIO 11` | `A11` | 19 | U2 | In |
| `GPIO 12` | `A12` | 23 | U2 | In |
| `GPIO 13` | `A13` | 26 | U1 | In |
| `GPIO 14` | `A14` | 25 | U1 | In |
| `GPIO 15` | `A15` | 18 | U2 | In |
| `GPIO 16` | `D0` | 34 | U4 `74CB3T3245` | In / Out (`PIO0` SM1) |
| `GPIO 17` | `D1` | 33 | U4 | In / Out |
| `GPIO 18` | `D2` | 36 | U4 | In / Out |
| `GPIO 19` | `D3` | 35 | U4 | In / Out |
| `GPIO 20` | `D4` | 38 | U4 | In / Out |
| `GPIO 21` | `D5` | 37 | U4 | In / Out |
| `GPIO 22` | `D6` | 40 | U4 | In / Out |
| `GPIO 23` | `D7` | 39 | U4 | In / Out |
| `GPIO 24` | `/SLTSL` | 4 | U3 `74LVC245A` | In (ANDed with `/IORQ` via `74LVC1G08` to drive `U_DATA /OE`) |
| `GPIO 25` | `/MREQ` | 12 | U3 | In |
| `GPIO 26` | `/RD` | 14 | U3 | In |
| `GPIO 27` | `/WR` | 13 | U3 | In |
| `GPIO 28` | `/RESET` | 15 | U3 | In |
| `GPIO 29` | `/WAIT` | 7 | U5 `74LVC1G07` | Out (open drain, 10 kΩ pull-up at GPIO side) |
| `GPIO 30` | `/IORQ` | 11 | U3 `74LVC245A` | In (PSG `OUT $A0/$A1` snooping; ANDed with `/SLTSL` for `U_DATA /OE`) |
| `GPIO 31` | — | — | — | Unused (test pad) |
| `GPIO 32` | `PWM_L` | 3.5 mm jack L | `74LVC1G125` → LPF | Out (`PWM8 A`) |
| `GPIO 33` | `PWM_R` | 3.5 mm jack R | `74LVC1G125` → LPF | Out (`PWM8 B`) |
| `GPIO 34` | `PWM_M` | 49 (`SOUNDIN`) | `74LVC1T45` (5 V) → LPF → `120 Ω` DC | Out (`PWM9 A`, Konami SCC match) |
| — | `GND` | 41, 43 | — | Single-point AGND tie here |
| — | `+5V` | 45, 47 | Schottky → diode-OR | Power |

> Note: slot pin numbers follow the MSX standard cartridge slot assignment. Cross-check against the MSX Technical Data Book before layout.

---

## 3. CPU Address Space & ASCII8 Upward-Compatible Banking

The MSX cartridge operates as an **upward-compatible ASCII8 (8 KiB × 4-page) mapper**. When extended I/O is locked (the reset default), it behaves as a standard unmodified ASCII8 ROM cartridge. When unlocked, the extended I/O window is placed inside the fixed page (`$4000–$5FFF`) at **`$5000–$52FF`** — matching the Famicom base addresses while leaving all three switchable pages (`$6000–$BFFF`, 24 KiB) completely contiguous with zero holes.

| Range | Reset Default (Standard ASCII8 Mode) | Extended I/O Unlocked |
| --- | --- | --- |
| `$0000–$3FFF` | Unmapped (MSX Main BIOS) | Unmapped (MSX Main BIOS) |
| `$4000–$5FFF` (Page 2) | Bank 0 (`"AB"` ROM header; switchable via `$6000`) | Fixed page: `$4000–$4FFF` ROM, **`$5000–$50FF` System**, **`$5100–$52FF` Sound**, `$5300–$5FFF` ROM |
| `$6000–$7FFF` (Page 3) | Switchable 8 KiB ROM (writes = ASCII8 bank regs) | Switchable 8 KiB ROM (no holes) |
| `$8000–$9FFF` (Page 4) | Switchable 8 KiB ROM | Switchable 8 KiB ROM (no holes) |
| `$A000–$BFFF` (Page 5) | Switchable 8 KiB ROM | Switchable 8 KiB ROM (no holes) |
| `$C000–$FFFF` | Unmapped (MSX System RAM) | Unmapped (MSX System RAM) |

### Standard ASCII8 Mapper Registers (Always Active in Standard Mode)
- Write `$6000–$67FF`: select 8 KiB bank for Page 2 (`$4000–$5FFF`)
- Write `$6800–$6FFF`: select 8 KiB bank for Page 3 (`$6000–$7FFF`)
- Write `$7000–$77FF`: select 8 KiB bank for Page 4 (`$8000–$9FFF`)
- Write `$7800–$7FFF`: select 8 KiB bank for Page 5 (`$A000–$BFFF`)

### Other Mappers (USB-Uploaded ROMs)
The upload selects the mapper. Extended I/O exists only with ASCII8. A bank miss holds `/WAIT` while the bank loads, as above.

| Mapper | Bank registers (writes) | After reset |
| --- | --- | --- |
| Konami without SCC | `$6000`, `$8000`, `$A000` (8 KiB each): the page written to. `$4000` is fixed | Banks 0–3 |
| Konami SCC | `$5000`, `$7000`, `$9000`, `$B000` (2 KiB each): the page written to. `$3F` in `$9000` opens the SCC at `$9800–$9FFF` | Banks 0–3, SCC closed |
| ASCII16 | `$6000–$67FF` selects 16 KiB at `$4000`, `$7000–$77FF` at `$8000`. A miss loads up to two 8 KiB pages | Bank 0 in both |

### System Block (`$5000`, Extended Mode)
Identical layout to Famicom ([fc-cartridge-spec.md](fc-cartridge-spec.md)):

| Offset | R/W | Name | Description |
| --- | --- | --- | --- |
| `+$00` | R | `STATUS` | bit0 `READY`, bit1 `BANK_BUSY`, bit7 `ERROR` |
| `+$01` | R | `ERRCODE` | Last system error code |
| `+$10` | W | `BANK_LO` | Bank number low 8 bits |
| `+$11` | R/W | `BANK_HI` | W: bit7=1 + upper 7 bits (15-bit bank = up to 256 MiB); R: bit7=`BUSY` (mirrored immediately) |
| `+$12` | W | `BANK_PAGE` | Target page number (`2..=5`, typically `3..=5` when Page 2 is fixed) |

### Sound Block (`$5100–$52FF`, Extended Mode)
Maps `+$000..=+$1FF` of [chip-spec.md](chip-spec.md) directly, including:
- **Synth Core Readback** (always available while unlocked): `$5102–$5107` (`VOICE_ACTIVE`, `MASTER_PEAK_L/R/M`, `SCOPE_SEQ`), `$5180–$519F` (`VOICE_METER[16]`, `VOICE_TRIG_SEQ[16]`), `$51C0–$51FF` (`SCOPE_WAVE[64]`), and `$5200–$52FF` (`VOICE[0..15]` mirrors).
- **Sequencer Readback** (`$5160–$517F`): valid only while the onboard SMF sequencer (or a future sequencer engine) is active; returns all `0x00` when stopped or in direct-register mode.
- **Flash `XFER` DMA (`$5120–$512A`) & `SEQ_ADDR` (`$5148–$514A`)**: Flash offsets are **ROM-relative** (added to `FLASH_PRG_ROM_BASE = 0x040000` inside `aun/msx/bus.aun`), so packed `.rom` images work identically on hardware and in `tsc-msx-emu`. `XFER` supports targets `0..3` (PCM / Sample / Patch / Seq) plus `target = 4` (`.tscbnk` bulk load from Flash `XFER_SRC` → `HEADER` + `META` + `PATCH_TABLE` + `SAMPLE_TABLE` + `PCM` + `midi::apply_bank()`).

---

## 4. BIOS RAM-Scan Safety, Unlock Sequence, & `/WAIT` Rules

### BIOS RAM-Scan Protection & Extended I/O Unlock
- On boot, MSX BIOS writes and reads back test bytes at 16 KiB boundaries (`$4000`, `$8000`, `$C000`) to detect RAM slots.
- **Reset State**: Extended I/O is **disabled** after power-on or `/RESET`. All writes to `$4000–$5FFF` are ignored and reads return ROM data, guaranteeing 100% safe ROM recognition (`"AB"` header at `$4000`).
- **Unlock**: Writing the 2-byte magic sequence **`$55` → `$AA` to `$5FFF`** (provisional magic; subject to finalization) enables the `$5000–$52FF` extended I/O window. Writing `$00` to `$5FFF` relocks it back to pure ASCII8 ROM mode.
- Even when unlocked, `$5000–$52FF` never overlaps the 16 KiB boundary addresses (`$4000`, `$8000`, `$C000`).

### `/WAIT` Behavior
- **Normal Access (Z80 3.58 MHz)**: Served at **0-wait** from RP2350B SRAM (`PIO0` + `PRG_CACHE`).
- **Standard ASCII8 Synchronous Banking**: On a cache hit inside the 72 KiB PRG cache (8 cached pages), switching completes at **0-wait**. On a cache miss requiring an 8 KiB Flash DMA load, RP2350B asserts `/WAIT` (Low) only until DMA completes, preserving 100% compatibility with unmodified ASCII8 software.
- **Extended Mode Asynchronous Banking (`$5000`) & `XFER` (`$5120`)**: Uses non-blocking DMA + `BUSY` polling without asserting `/WAIT`.
- **High-Speed Hosts (MSX turboR R800 / 7 MHz Z80)**: `/WAIT` also serves as an optional 1-wait safety margin if needed during M1/read cycles.

### Boot Sequence
Core 0 initializes PIO0 and launches Core 1 **before** loading the initial 32 KiB PRG ROM (banks `0..=3`) from QSPI Flash into SRAM. While `STATUS.READY == 0`, Core 1 monitors `/SLTSL` without pulling `/WAIT` (so MSX BIOS runs unimpeded in other slots). If the host accesses this slot before the initial DMA completes, Core 1 asserts `/WAIT` until Core 0 finishes and sets `STATUS.READY = 1`, serves the paused cycle with valid ROM data, releases `/WAIT`, and enters the 0-wait main bus loop (zero overhead on steady-state cycles).

---

## 5. Dual-Core Aun Firmware Layout & Build (`aun/rp2350b_msx.aun`)

The MSX firmware reuses all shared modules in `aun/synth/*` and `aun/rp2350/*` and adds `aun/msx/{bus,store,usb}.aun` + `aun/rp2350b_msx.aun`:
- **Core 0** (`ScratchX` `r9`, interrupts disabled, zero-XIP `SramCode` with `#[swap_boundary(SramCode)]` `MsxMode` `Synth`/`Game` overlay):
  - **`Synth` mode** (`MAPPER_MODE == 0` ASCII8/TSC-16 or after `0x41/0x55` MIDI switch): Composite USB poll (`msx::usb::poll_common` / `poll_midi`) → SPSC drain (`msx::bus::spsc_drain_to_core`) → `msx::bus::service_xfer` → `rp2350::seq::seq_step` → `synth::core::chip_render_block` → `msx::bus::sync_read_mirror` (768 B zero-XIP `EXT_READ_MIRROR` for `$5000–$52FF`) → `rp2350::sdm::sdm_submit_block`.
  - **`Game` mode** (`MAPPER_MODE == 1` Konami4, `2` Konami SCC or `3` ASCII16): Vendor USB poll (`msx::usb::poll_common`, supporting live reverb `0x41/0x56`, live pan `0x41/0x5A`, and temporary MIDI switch `0x41/0x55`) → `msx::scc::render_scc` (Konami `051649` 5ch wavetable, exact `3,579,545 / 48,000 = 74 + 5509/9600` clocks/sample boxcar average, mono full-scale to `OUT_M`/`SOUNDIN` + panned stereo slots `0..4` to `GAME_MIX_L/R`) → `msx::psg::render_psg` (PIO1 SM0 + DMA Ch6 snooped `OUT $A0/$A1` internal PSG, panned stereo slots `5..7` to `GAME_MIX_L/R` only, requires `GPIO 30 = /IORQ` and `U_DATA /OE` active during I/O cycles; stays idle on unmodified Rev 1 via internal pull-up on `GPIO 30`) → `synth::core::effect_block` → `rp2350::sdm::sdm_submit_block`.
- **Core 1** (`ScratchY` `r9`, `ScratchYCode` `0x2008_1800..0x2008_1DFF`, zero-XIP): PIO0 SM0/SM1/SM2 MSX bus service (`/SLTSL + /MREQ + /RD|/WR`) + SM3 7.04 µs `/RESET` deglitch, inline 0-wait bank-write cache-hit (`ASCII8`, `Konami4`, `ASCII16`, and `Konami SCC` `$5000/$7000/$9000/$B000` with `($9000 & 0x3F) == 0x3F` SCC window enable + `$9800–$987F` wave RAM readback mirror) with `/WAIT` asserted immediately on cache miss, inline `$5FFF` unlock and `$5000–$52FF` extended I/O read/write, and Flash DMA polling.
- **USB Flash ROM Store (`aun/msx/store.aun`)**: Programs 32 KiB–2 MiB MSX ROM images directly to `0x1004_0000` via BootROM `flash_op` while pausing Core 1 in SRAM, persisting mapper mode (`0` = ASCII8/TSC-16, `1` = Konami4, `2` = Konami SCC, `3` = ASCII16), bank wrap mask, reverb preset (header byte 12 → word 4), and 8-slot constant-power stereo pan settings (header bytes 16–23 encoded as `pan + 1` in `1..=129` → words 5–6, outside ROM CRC) at `0x103F_F000`.

### ROM Transfer & Audio Controls (`web/msx`, `tools/msx_upload.py`)

The transfer page (Chrome or Edge with WebUSB, in Japanese) and the CLI send the
same data. A ROM file does not name its mapper, so both guess it from the
`LD (nn),A` instructions that write to bank registers, and both let the user
choose another one. ASCII8, ASCII16, Konami without SCC, and original Konami SCC
(`051649`, ch 4/5 shared waveform) are supported. Battery SRAM is not supported.
ROMs without a mapper run in ASCII8 mode, so one that writes to `$6000–$7FFF` can
switch its own banks.

For every mapper but ASCII8, both the web page and CLI support independent
stereo-jack reverb (`0..3`, live `0x41/0x56`) and 8-slot per-channel constant-power
pseudo-stereo panning (slots `0..4` = SCC ch 1–5 defaulting to `L 4 2 1 3 5 R`,
slots `5..7` = snooped PSG Ch A–C defaulting to `L / C / R`, live `0x41/0x5A`,
with 4 built-in presets and browser-saved IndexedDB user sets). Vendor request
`0x41/0x55` (`--midi` or the web UI button) temporarily detaches USB for ~100 ms
and switches a saved game cartridge to USB-MIDI synth mode until the next power
cycle or upload.

The page keeps supported ROMs (with chosen mapper) and pan user sets in the browser
(IndexedDB) and sends nothing elsewhere. `python3 tools/test_msx_web.py` (Node.js)
checks that the page and the CLI accept the same images and build the same data,
and `python3 tools/test_msx_scc.py` verifies the compiled SCC/PSG renderers, PIO1
snooper, stereo panning, reverb, Flash persistence, and USB-MIDI switch.
`python3 tools/test_msx_mapper.py` runs the compiled Core 1 bus loop for each mapper
and compares every byte it returns with a model.

### Music Player & Songs (`web/songs`)

The [song page](https://toyoshim-i.github.io/tsc/songs/) installs the player of
`examples/msx2-player` as a 32 KiB ASCII8 image and manages its songs. The pages call
its mapper TSC-16. A game takes the place of the player but not of the songs, which
are above the image area.

| Flash offset | Contents |
| --- | --- |
| `0x040000–0x047FFF` | The player. Its first sector holds the directory of up to 48 songs (`$43F0`), with the CRC32 of the sector at `$43F8`, taken with that word zero, and the CRC32 of the two files of each song from `$4100`. |
| `0x400000–0x400FFF` | A copy of the first sector |
| `0x401000–0xFFFFFF` | Sound banks and MIDI files of the songs, each from a new sector |

| Request | Meaning |
| --- | --- |
| Vendor IN `0x59` | Returns 8 bytes: `TSF1` and the mapper of the active image. Zero is the player. |
| Vendor IN `0x58` | Read 64 bytes at the chip offset 64 × block number, with the block number in wValue and its upper bits in the high byte of wIndex. |
| EP1 OUT `TSF1` | Write a range using a 64-byte command and the data. |

The command holds the magic, the chip offset, the length, the CRC32 of the data
and the CRC32 of these 16 bytes, as little-endian u32 padded with zeros. Offset and
length are multiples of 4 KiB. Send cancel first and use the ROM transfer status
request, as for an image. The firmware
accepts ranges inside `0x040000–0x23FFFF` or `0x400000–0xFFFFFF`.
`python3 tools/test_player_web.py` runs the code of the page against the compiled
firmware of both cartridges.

### Build Command & Measured Footprint
```bash
third_party/aun/target/release/aun build --release aun/rp2350b_msx.aun -o target/aun-rp2350b-msx
```
Measured UF2 output (`target/aun-rp2350b-msx/rp2350b_msx.uf2`):
- **Zero-wait SRAM runtime code (`SramCode` + `ScratchYCode`)**: **61,340 B (59.9 KiB)** (4,196 B free in 64 KiB `SramCode` via `MsxMode` `Synth`/`Game` overlay; zero XIP execution on Core 0 & Core 1)
- **SRAM data (`SramData`)**: **452,320 B (441.7 KiB)** (6,432 B free in 448 KiB `SramData`; includes 256 KiB PCM + 72 KiB PRG cache + 32 KiB Seq + 12 KiB LUTs + synth/SCC/PSG/SDM)
- **XIP Flash image**: **98,617 B (96.3 KiB)**
- **Proven max hardware stack**: **508 B**
- **Core 0 Game-mode clock budget (16-sample blocks, 50,000 clocks @ 150 MHz)**: SCC worst **16,336** + PSG worst **10,507** + Reverb **7,932** + ΣΔ **8,108** = **42,883 / 50,000 clocks** (7,117 free, before USB polling and SCC write bursts of about 100 clocks per write). A register write is heard 0.33–0.67 ms later.
- **Hardware verification**: Verified on Rev 1 RP2350B MSX PCB on real MSX1 hardware (Konami4 commercial ROMs and the dual-mode MSX1 `SCREEN 2` / MSX2 `SCREEN 5` TSC-16 player in `examples/msx2-player/`). PSG snooping requires Rev 2 PCB wiring (`GPIO 30 = /IORQ` and `U_DATA /OE` active during I/O cycles) or a 2-wire Rev 1 modification.
