# RP2350B Famicom Cartridge Hardware & Firmware Specification

This document specifies the **Famicom cartridge hardware platform and RP2350B firmware** (clocks, CHR-RAM, CPU address map, System registers, 2-stage boot, GPIO pinout, PIO0 bus interface, Sigma-Delta PWM output, and dual-core SRAM layout).

For the host-independent sound synthesis core (Sound Block registers `+$000..=+$1FF`, Sample/Patch formats, FM, TPT SVF, 5-stage EG, LFO, and 24 kHz FDN reverb), see **[chip-spec.md](chip-spec.md)**.

---

## 1. Hardware Platform & Circuit Architecture

- **MCU**: RP2350B (A4 stepping, QFN-80, 48 GPIOs), external QSPI NOR Flash (4–16 MiB, 3.3 V), 12 MHz crystal (`XOSC`), **150 MHz** system clock (`12 MHz × 125 ÷ 5 ÷ 2`).
- **Host**: Famicom (NTSC, 6502 CPU 1.789773 MHz, ~16.64 ms/frame), CHR-RAM (`CY62148ELL` 512 KiB 5 V SRAM on the PPU bus, 8 KiB visible at a time). CHR address bits 10–18 and CIRAM `A10` come from the RP2350B, which decodes PPU `A10–A12` in a PIO state machine; see [CHR-RAM Handling](#chr-ram-handling-famicom).
- **Board**: [`hw/fc-cartridge`](../hw/fc-cartridge/README.md) (kinema circuit, KiCad layout). 90 × 56.8 mm, 1.2 mm thick, parts on the side away from the label (pins 31–60).
- **Power**: Famicom `+5V` (Pin 30) and USB `VBUS` are diode-ORed, then `AP2112K-3.3` supplies digital 3.3 V and two `TPS7A2033` the PWM re-clock buffers only: one for the line-out L/R channels, one for the mono channel. Pin 31 is tied to Pin 30 because some consoles gate their video output on it.
- **5 V ↔ 3.3 V Level Shifting**:
  - **Address & Control Inputs** (`A0–A14`, `/ROMSEL`, `R/W`, `M2`): 5 V-tolerant 3.3 V buffers (3× `74LVC245A` powered at 3.3 V, direction fixed FC → RP2350B).
  - **Data Bus (`D0–D7`)**: `74CB3T3245` bus switch at 3.3 V, always enabled. It has no direction pin: the cartridge drives the bus only while PIO0 SM1 enables `D0–D7`, so no transceiver control timing is needed.
  - **PPU `A10–A12`**: spare channels of the control `74LVC245A` carry them to `GPIO 28–30` for CHR address decode and the MMC3 `A12` scanline counter.
  - **`/IRQ`**: `74LVC1G07` open drain from `GPIO 26` (low = assert), released by a pull-up until firmware drives it.
- **Audio Output (3-Channel ΣΔ PWM + Analog LPF)**:
  - 48 kHz internal synthesis from [chip-spec.md](chip-spec.md), converted via **PWM Sigma-Delta modulation** (`L = 125`, `TOP = 124`, active duty `1..=123`, ×25 oversampling = **1.2 MHz**, 2nd-order noise shaping) on 3 channels: **Left (`L`)**, **Right (`R`)**, and **Mono (`M`)**.
  - Each channel passes through a 2nd-order RC low-pass filter (`150 Ω / 12 nF` → `220 Ω / 6.8 nF`, −3 dB ≈ 39 kHz, ≤ 1 dB droop at 20 kHz, ≈ −45 dB at 1.2 MHz, ≈ 400 Ω output impedance; see [msx-cartridge-spec.md §1.3](msx-cartridge-spec.md)) + AC coupling capacitor (`10 µF` X7R).
  - **Mono (`GPIO 34`)** joins the console's APU audio in an inverting summing amplifier (`TLV9061`): Pin 45 (from the 2A03) and TSC each through `15 kΩ`, `10 kΩ` feedback, output to Pin 46. This is the mixer of Nintendo's MMC5 board HVC-ETROM-02 ([NESdev](https://www.nesdev.org/wiki/MMC5_audio)) with larger coupling capacitors.
  - **Left (`GPIO 32`) & Right (`GPIO 31`)** feed a cartridge-mounted 3.5 mm stereo TRS jack.
  - **Analog grounds**: the line-out jack, the L/R chains and their LDO sit in the top right corner on `AGND_J`; the mono chain, its LDO and the mixer sit next to the audio pins on `AGND`. Each meets `GND` at its own net tie only. This keeps the left half of the board free for the CHR address lines from the RP2350B.
- **Core Assignment**:
  - **Core 0**: Sound synthesis + ΣΔ modulation (no interrupts, zero-XIP 0-wait SRAM execution).
  - **Core 1**: Famicom bus I/O, PRG bank switching, `XFER` DMA, and sequencer (zero-XIP 0-wait SRAM execution).

### CHR-RAM Handling (Famicom)

PPU `A13` is the SRAM chip enable (`$0000–$1FFF`) and Pin 49 (`/A13`) returns on Pin 48, so console VRAM answers at `$2000–$3FFF`. The SRAM's address pins are permuted to follow the finger order, which a RAM cannot notice.

**CHR address decode (as built).** PPU `A0–A9` go straight to the SRAM. CHR address bits 10–18 (`B10–B18`) and CIRAM `A10` (Pin 18, the nametable select) are driven by the RP2350B:

| Signal | GPIO | SRAM pin / path |
| --- | --- | --- |
| PPU `A10`–`A12` in | `28`–`30` | `74LVC245A` (`U_CTRL` spare channels) |
| CIRAM `A10` out | `38` | `1 kΩ` (`RN_SER2`) → Pin 18 |
| `B10`–`B12` out | `39`–`41` | `1 kΩ` (`RN_SER0`) → `A5`/`A6`/`A7` |
| `B13` out | `42` | `1 kΩ` (`RN_SER0`) → `A12`, `10 kΩ` pull-down |
| `B14`–`B17` out | `43`–`46` | `1 kΩ` (`RN_SER1`) → `A14`/`A16`/`A17`/`A3`, `10 kΩ` pull-down |
| `B18` out | `47` | `1 kΩ` (`RN_SER2`) → `A4`, `10 kΩ` pull-down |

The `1 kΩ` arrays limit the current into the SRAM and the console when only USB powers the board. CIRAM `A10` only matters on nametable fetches (`A13 = 1`) and `B10–B18` only on pattern fetches (`A13 = 0`, SRAM selected), so one table indexed by PPU `A10–A12` (8 entries × 10 output bits, packed two per 32-bit word) covers both: each entry holds the 1 KiB CHR bank for that slot and the CIRAM `A10` value for that nametable position. A PIO state machine holds the table in its RX FIFO (RP2350 `FJOIN_RX_GET`, `mov osr, rxfifo[y]`), and Core 1 rewrites it on bank or mirroring changes. This gives plain CHR-RAM (identity map plus an 8 KiB bank over 512 KiB, vertical or horizontal mirroring), CNROM-style 8 KiB banks, the 1–4 KiB CHR banks and mirroring control of MMC1, MMC3 and VRC6 (CHR-ROM up to 256 KiB, the MMC3 maximum), or an original mapper. **Without this state machine the CHR-RAM does not work.** Mappers that snoop PPU `A0–A9` or data (MMC2/MMC4, MMC5) or map nametables to cartridge memory (four-screen, MMC5 ExRAM) are out of reach of this board.

**Fallback without firmware support.** Remove `RN_SER0` and fit the DNP `0 Ω` parts `R_B10`–`R_B12` (PPU `A10–A12` → `B10–B12`); the pull-downs hold `B13–B18` low, giving the lowest 8 KiB. For mirroring, remove `RN_SER2` and bridge solder jumper `JP1` (open as built) 1–2 for PPU `A10` (vertical) or 2–3 for `A11` (horizontal).

CHR pattern data resides in PRG ROM banks and is uploaded by the host via `$2007` (typically with rendering disabled over a few frames); emulated CHR-ROM is uploaded the same way, one 8 KiB bank at a time (256 KiB ≈ 32 banks ≈ 1.3 s at boot).

| Transfer | Bytes | Simple Loop (14 cyc/byte) | 16× Unrolled (~8.3 cyc/byte) |
| --- | ---: | ---: | ---: |
| 1 Nametable (+ attributes) | 1,024 | 8.0 ms | 4.8 ms |
| 2 Nametables | 2,048 | 16.0 ms | 9.5 ms |
| Full CHR | 8,192 | 64.1 ms (~3.9 frames) | 38.0 ms (~2.3 frames) |
| Full CHR + 2 Nametables | 10,240 | 80.1 ms (~4.8 frames) | 47.6 ms (~2.9 frames) |

- Unrolled transfers align source data to page boundaries; active-display VBlank budget is ~200 bytes/frame (~12 tiles).

---

## 2. Famicom CPU Address Space & System Block

| Range | Mapping |
| --- | --- |
| `$0000–$4FFF` | Unmapped (internal RAM, PPU, APU/IO) |
| `$5000–$50FF` | **System Block** (bank switching & boot status, below) |
| `$5100–$52FF` | **Sound Block** (`+$000..=+$1FF` of [chip-spec.md](chip-spec.md)) |
| `$5300–$5FFF` | Reserved I/O space |
| `$6000–$7FFF` | Switchable PRG ROM page (page 3, 8 KiB) — writes ignored |
| `$8000–$DFFF` | Switchable PRG ROM pages (pages 4–6, 8 KiB each) — writes ignored |
| `$E000–$FFFF` | Fixed PRG ROM page (page 7, 8 KiB; vectors & common routines) — writes ignored |

### System Block (`$5000`)

| Offset | R/W | Name | Description |
| --- | --- | --- | --- |
| `+$00` | R | `STATUS` | bit0 `READY`, bit1 `BANK_BUSY`, bit7 `ERROR` |
| `+$01` | R | `ERRCODE` | Last system error code |
| `+$10` | W | `BANK_LO` | Bank number low 8 bits |
| `+$11` | R/W | `BANK_HI` | W: bit7=1 + upper 7 bits to issue; R: bit7=`BUSY` (mirrored immediately on write) |
| `+$12` | W | `BANK_PAGE` | Target page number (`3..=6`) |

- **Immediate `BUSY` Readback**: Writes to `BANK_HI` (`$5011`) and `XFER_CTRL` (`$5123`) update their SRAM mirror immediately, so polling bit 7 right after issuing a command never sees stale `0`. `STATUS` / `SND_STATUS` bits are updated by Core 1.

---

## 3. Famicom 60-Pin Cartridge Connector ↔ RP2350B Pinout (`synth-aun/rp2350b_hw.aun`)

All pin constants are centralized in `synth-aun/rp2350b_hw.aun` for easy adjustment to final PCB routing.

| RP2350B GPIO | Signal | Famicom 60-Pin Edge | Direction (at RP2350B) | Level Shift / Peripheral |
| --- | --- | --- | --- | --- |
| `GPIO 0..=14` | CPU `A0..A14` | Pins 13–2 (`A0–A11`), 33–35 (`A12–A14`) | In (`PIO0`, `FUNCSEL = 6`) | 5V-tolerant `74LVC245A` (3.3V) |
| `GPIO 15` | `/ROMSEL` (`/PRG_CE`) | Pin 44 | In (`PIO0`, `FUNCSEL = 6`) | 5V-tolerant `74LVC245A` (active low) |
| `GPIO 16..=23` | CPU `D0..D7` | Pins 43–36 (`D0–D7`) | In / Out (`PIO0`, `FUNCSEL = 6`) | `74CB3T3245` bus switch |
| `GPIO 24` | CPU `R/W` | Pin 14 | In (`PIO0`, `FUNCSEL = 6`) | 5V-tolerant `74LVC245A` (1=Read, 0=Write) |
| `GPIO 25` | CPU `M2` | Pin 32 (Phi2/M2) | In (`PIO0`, `FUNCSEL = 6`) | 5V-tolerant `74LVC245A` |
| `GPIO 26` | `/IRQ` | Pin 15 | Out (open drain, low = assert) | `74LVC1G07`, pull-up on the GPIO side |
| `GPIO 27` | — | — | Unused | Not connected |
| `GPIO 28..=30` | PPU `A10..A12` | Pins 53–55 (via `U_CTRL`) | In (`PIO1`, `GPIOBASE = 16`) | 5V-tolerant `74LVC245A` (3.3V) |
| `GPIO 31` | `PWM_R` | 3.5 mm Jack (R) | Out (`PWM7 B`, `FUNCSEL = 4`) | 2nd-order RC LPF → stereo jack R |
| `GPIO 32` | `PWM_L` | 3.5 mm Jack (L) | Out (`PWM8 A`, `FUNCSEL = 4`) | 2nd-order RC LPF → stereo jack L |
| `GPIO 33` | — | — | Unused | Not connected |
| `GPIO 34` | `PWM_M` | Pin 46 (`AUDIO OUT`) | Out (`PWM9 A`, `FUNCSEL = 4`) | 2nd-order RC LPF + summing amplifier with Pin 45 (`AUDIO IN`) |
| `GPIO 35..=37` | — | — | Unused | Not connected |
| `GPIO 38` | CIRAM `A10` | Pin 18 | Out (`PIO1`) | `1 kΩ` series; fallback jumper `JP1` |
| `GPIO 39..=47` | CHR `B10..B18` | CHR-RAM address (see §1) | Out (`PIO1`) | `1 kΩ` series; `B13–B18` `10 kΩ` pull-down |
| — | `CHR-RAM` (512 KiB) | PPU `A0–A9`, `D0–D7`, `/RD`, `/WR`, `A13` | External 5V SRAM (`CY62148ELL`) | Direct to the PPU bus; address bits 10–18 from `GPIO 39–47` |
| — | `+5V` / `GND` | Pins 30, 31 / Pins 1, 16 | Power | `+5V` → 3.3V LDO; common GND |

> All active pads clear RP2350's pad isolation bit (`ISO`, bit 8) during `init_peripherals()`. Pin numbers follow the NESdev [cartridge connector](https://www.nesdev.org/wiki/Cartridge_connector) page. `synth-aun/rp2350b_hw.aun` still names `GPIO 26`/`27` `PIN_BUS_DIR`/`PIN_BUS_OE`; neither is driven by firmware, so it runs on this board unchanged (CHR bank 0).

---

## 4. 2-Stage Boot Sequence & PIO0 Bus Interface

Because the Famicom reads the 6502 reset vector (`$FFFC/$FFFD`) immediately after power-on, boot is split into two stages:

1. **Stage 1 (`init_stage1_boot_stub` + `init_pio_fc_bus` + `launch_core1`)**:
   - Populates `PRG_CACHE` slot 8 (`$E000–$FFFF`) with a minimal 6502 stub at `$FFE0`:
     ```asm
     $FFE0: LDA $5000      ; AD 00 50 (System STATUS)
     $FFE3: LSR A          ; 4A       (bit 0 READY -> Carry)
     $FFE4: BCC $FFE0      ; 90 FA    (spin until READY == 1)
     $FFE6: JMP ($FFFC)    ; 6C FC FF (jump to real ROM reset vector)
     ```
     and points NMI/RESET/IRQ vectors (`$FFFA–$FFFF`) to `$FFE0`.
   - Starts PIO0 and Core 1 immediately so the Famicom can read valid vectors and poll `$5000 STATUS`.
2. **Stage 2 (`load_initial_prg_rom`)**:
   - Copies the initial 5 PRG ROM pages (40 KiB from `FLASH_PRG_ROM_BASE = 0x1004_0000`) into `PRG_CACHE` slots `0..=4` via DMA Ch2, swaps `PRG_PAGE_SLOT[0..5]`, and asserts `STATUS.READY = 1`.
   - The 6502 exits the spin loop and jumps via the now-swapped `$FFFC/$FFFD` vector into the real ROM.

### PIO0 State Machines (150 MHz)
- **SM0 (Bus Capture, instructions `0..=2`)**: waits for `M2` rising (`GPIO 25`), samples 26 bits (`A0..A14`, `/ROMSEL`, `D0..D7`, `R/W`, `M2`) with autopush, then waits for `M2` falling.
- **SM1 (Data Drive, instructions `4..=10`)**: pulls 8-bit response byte from `TXF1`, switches `D0..D7` (`GPIO 16..=23`) to output, drives the byte until `M2` falls, then returns `D0..D7` to Hi-Z input.

---

## 5. Audio Sigma-Delta PWM Pipeline (`synth-aun/rp2350b_sdm.aun`)

- **Clocks**: 12 MHz `XOSC` → `PLL_SYS` (`150 MHz`), `CLK_PERI = 150 MHz`.
- **Modulator**: 48 kHz 32-sample blocks from `core::chip_render_block` ([chip-spec.md](chip-spec.md)) oversampled ×25 to **1.2 MHz** (800 PWM ticks/block/ch).
- **PWM**: `DIV = 1.0`, `TOP = 124` (`150 MHz / 125 = 1.2 MHz`), active duty clamped to `1..=123` (center `62`).
- **Noise Shaping**: 2nd-order Q16 error feedback $u[k] = x[k] + 2 e[k-1] - e[k-2]$.
- **DMA**:
  - **DMA Ch0** (`DREQ_PWM_WRAP8 = 32`): 800 packed `u32` words `(R << 16) | L` → `PWM_SLICE8_CC`.
  - **DMA Ch1** (`DREQ_PWM_WRAP9 = 33`): 800 `u16` words (`Mono`) → `PWM_SLICE9_CC`.
  - Double-buffered (`SDM_LR_BUF0/1`, `SDM_M_BUF0/1`); Core 0 polls `DMA_BUSY` with interrupts disabled (`cpsid i`).

---

## 6. Aun Firmware Architecture & SRAM Budget

### Source Modules
```text
synth-aun/
├── tables.aun          # Shared with macOS (chip-spec.md LUTs)
├── math.aun            # Shared with macOS
├── core.aun            # Shared with macOS (chip-spec.md sound engine)
├── rp2350b_hw.aun      # RP2350B MMIO, GPIO 0..=34 pinout, 150 MHz PLL_SYS
├── rp2350b_sdm.aun     # 1.2 MHz 2nd-order Sigma-Delta PWM + DMA Ch0/Ch1
├── rp2350b_fc_bus.aun  # 2-stage boot, PIO0 SM0/SM1, 72 KiB PRG cache, SPSC, Core 1 boot
└── rp2350b_fc.aun      # Top-level target, Cortex-M33 SSAT/SMULL/SMLAL asm!, main()
```

### RP2350B 520 KiB SRAM Map & Measured Footprint

| Region | Address Range | Budget | Measured (`aun build --release`) | Role |
| --- | --- | ---: | ---: | --- |
| `SramCode` | `0x2000_0000..0x2000_FFFF` | 64 KiB | **30,612 B (29.9 KiB)** | Core 0 + Core 1 zero-wait runtime code |
| `SramData` | `0x2001_0000..0x2007_FFFF` | 448 KiB | **418,972 B (409.2 KiB)** | 256K PCM + 72K PRG cache + 32K Seq + synth + SDM |
| `ScratchX` | `0x2008_0000..0x2008_07FF` | 2 KiB | **~0.5 KiB** | Core 0 Uchiguri static frame (`r9`) |
| `Msp` | `0x2008_0800..0x2008_0FFF` | 2 KiB | **188 B** (proven max) | Core 0 hardware stack |
| `ScratchY` | `0x2008_1000..0x2008_1FFF` | 4 KiB | — | Core 1 Uchiguri frame (`r9 = 0x2008_1000`) + SP (`0x2008_1FFC`) |
| `XipFlash` | `0x1000_0000..0x103F_FFFF` | 4 MiB | **48,993 B (47.8 KiB)** | PICOBIN, cold boot, SRAM LMA, 12 KiB LUTs, PRG banks (`0x1004_0000+`) |

- **Main 512 KiB SRAM headroom**: `512.0 − 29.9 (code) − 409.2 (data) − 12.0 (LUT copy)` = **~60.9 KiB free**.
- **Inter-Core Communication**: Core 1 pushes `$5100–$52FF` register writes into a 256-entry lock-free SPSC ring (`SPSC_OFF`/`SPSC_VAL`), drained by Core 0 at the start of every 32-sample block.

---

## 7. Build Instructions & Open Hardware Bring-Up Items

```bash
third_party/aun/target/release/aun build --release synth-aun/rp2350b_fc.aun -o target/aun-rp2350b-fc
```
Outputs `target/aun-rp2350b-fc/rp2350b_fc.uf2` (plus `.elf`, `.bin`, `.asm`, `.sym`), ready to flash onto an RP2350B in BOOTSEL mode.

### Open Items
1. **Aun Dual-Core Boot ([toyoshim-i/aun#271](https://github.com/toyoshim-i/aun/issues/271))**: restore `addr_of(core1_trampoline) | 1u32` (`IrInst::AddrFn`) and `sev`/`wfe` in `launch_core1()`.
2. **LUT SRAM Copy**: copy the 12 KiB `tables.aun` arrays into SRAM at startup to guarantee zero XIP accesses during synthesis.
3. **`XFER` DMA Target Dispatch & Sequencer**: wire `XFER_CTRL` target regions (`0=PCM`, `1=Sample`, `2=Patch`, `3=Seq`) to DMA Ch2 and implement Core 1 sequencer playback.
4. **Hardware Verification**: confirm final PCB pinout, Famicom power-on reset timing, PIO0 bus read setup/hold margins, and ΣΔ analog LPF / APU mixing level.

### Firmware TODO (CHR decode and mapper hardware)
The board revision with CHR address decode needs these before CHR-RAM works; the firmware does none of it yet.
1. **Pin definitions**: in `synth-aun/rp2350b_hw.aun`, drop `PIN_BUS_DIR`/`PIN_BUS_OE` (GPIO 26/27; this board has no transceiver control, GPIO 26 is `/IRQ`) and add PPU `A10–A12` = `GPIO 28–30`, CIRAM `A10` = `GPIO 38`, CHR `B10–B18` = `GPIO 39–47`. Clear `ISO` on these pads.
2. **PIO1 CHR decode state machine**: `GPIOBASE = 16` (PIO0 stays at base 0 for the CPU bus). Loop: `in pins, 3` with `IN_BASE` at `GPIO 28` (PPU `A10–A12`), select the RX FIFO word with `A11`/`A12` (`FJOIN_RX_GET`, `mov osr, rxfifo[y]`) and the 16-bit half with `A10`, then `out pins, 10` to `GPIO 38–47` (bit 0 = CIRAM `A10`, bits 1–9 = `B10–B18`). Start it in Stage 1 of the boot, before the 6502 can touch the PPU, with the identity table and vertical mirroring.
3. **Timing check**: PPU address change → `GPIO 38–47` valid → SRAM (45 ns) / console VRAM must fit a PPU fetch (2 PPU cycles ≈ 372 ns). Measure on hardware; raise the PIO clock or shorten the loop if needed.
4. **Bank and mirroring registers**: Core 1 rewrites the table through `RXF0_PUTGETn` when the 6502 writes a bank or mirroring register; keep each update atomic per 32-bit word.
5. **Mapper emulation** (CPU side is already visible to PIO0):
   - **MMC1**: 5-bit serial register on `$8000–$FFFF` writes (reset on bit 7, ignore consecutive-cycle writes), 4/8 KiB CHR, PRG modes, mirroring incl. one-screen.
   - **MMC3**: `$8000–$E001` registers, 2 + 1 KiB CHR banks with the `$8000` bit 7 swap, scanline counter clocked by `A12` rising edges on `GPIO 30` (filter edges closer than ~3 M2 cycles), `/IRQ` on `GPIO 26`.
   - **VRC6**: 8 × 1 KiB CHR banks, mirroring, CPU-cycle IRQ prescaler (M2 count, no PPU snooping), expansion audio (2 pulse + sawtooth) rendered by the synth core into the existing mix.
   - **Original mapper**: free choice of the 8-entry table; 512 KiB of CHR.
   - PRG RAM `$6000–$7FFF` in RP2350 SRAM (optionally saved to flash). The Famicom has no wait line, so a switched PRG bank must already be in SRAM: PRG size is bounded by the SRAM left after synthesis.
   - CHR-ROM images: upload through `$2007` bank by bank at boot.
6. **USB-only power**: the SRAM and console are unpowered when only USB powers the board; drive `GPIO 38–47` only after M2 activity shows the console is on.
7. **Right channel pin**: `PWM_R` moved from `GPIO 33` to `GPIO 31` (`PWM7 B`) so that L and R leave the RP2350B towards the line-out corner. Configure slice 7 like slice 8 (same `TOP`, divider and phase) and update the pin in `synth-aun/rp2350b_hw.aun`.
