# RP2350B Famicom Cartridge Firmware Specification

This document describes the RP2350B (A4 stepping) Famicom cartridge firmware implemented in Aun (`synth-aun/rp2350b_fc*.aun`), which shares the bit-exact TSC-16 sound engine (`tables.aun`, `math.aun`, `core.aun`) identically with the macOS AArch64 build (`macos_aarch64.aun`).

---

## 1. Module Architecture & Core Assignment

```text
synth-aun/
├── tables.aun          # Shared LUTs (EXPG, SEMI, FINE, GT, KT, EGT, SINT, DAMPT, DECAYT, ...)
├── math.aun            # Shared fixed-point / integer helpers
├── core.aun            # Shared 16-voice TSC-16 sound core + 24 kHz FDN reverb
├── rp2350b_hw.aun      # RP2350B MMIO registers, GPIO pinout, 150 MHz PLL_SYS, resets
├── rp2350b_sdm.aun     # 48 kHz -> 1.2 MHz (x25) 2nd-order Sigma-Delta PWM + DMA driver
├── rp2350b_fc_bus.aun  # PIO0 Famicom bus, 2-stage boot, 72 KiB PRG cache, SPSC, Core 1 boot
└── rp2350b_fc.aun      # Top-level RP2350B target, Cortex-M33 inline asm (SSAT/SMULL/SMLAL), main()
```

### Dual-Core Split (Zero-XIP During Execution)

| Core | Responsibility | Interrupts | Execution Space | Static Frame (`r9`) |
| --- | --- | --- | --- | --- |
| **Core 0** | SPSC drain → 16-voice synthesis (`core::chip_render_block`) → 2nd-order ΣΔ modulation & PWM DMA (`sdm_submit_block`) | Disabled (`cpsid i`) | `SramCode` (0-wait SRAM) | `ScratchX` (`0x2008_0000`) |
| **Core 1** | PIO0 Famicom bus service (`$5000–$FFFF`), 72 KiB PRG bank switching, `XFER` DMA management, SPSC push to Core 0 | Polled | `SramCode` (0-wait SRAM) | `ScratchY` (`0x2008_1000`) |

---

## 2. Memory Map & Measured Footprint (RP2350B 520 KiB SRAM)

### Flash & SRAM Partitioning (`rp2350b_fc.aun`)

| Region | Address Range | Size | Role |
| --- | --- | ---: | --- |
| `XipFlash` | `0x1000_0000..0x103F_FFFF` | 4 MiB | PICOBIN `IMAGE_DEF`, cold boot/clock init, SRAM code LMA, LUTs, PRG ROM banks (`0x1004_0000+`) |
| `SramCode` | `0x2000_0000..0x2000_FFFF` | 64 KiB | All runtime code for Core 0 & Core 1 (`#[space(SramCode, recursive)]`, copied from Flash at startup) |
| `SramData` | `0x2001_0000..0x2007_FFFF` | 448 KiB | PCM (256 KiB), PRG cache (72 KiB), Seq (32 KiB), synth/reverb state (~39 KiB), ΣΔ double buffers (9.6 KiB) |
| `ScratchX` | `0x2008_0000..0x2008_07FF` | 2 KiB | Core 0 Uchiguri static frame (`r9`) |
| `Msp` | `0x2008_0800..0x2008_0FFF` | 2 KiB | Core 0 hardware stack |
| `ScratchY` | `0x2008_1000..0x2008_1FFF` | 4 KiB | Core 1 Uchiguri static frame (`r9 = 0x2008_1000`) + Core 1 stack (`sp = 0x2008_1FFC`) |

### Measured Build Footprint (`aun build --release synth-aun/rp2350b_fc.aun`)

| Metric | Measured | Budget |
| --- | ---: | ---: |
| Zero-wait SRAM runtime code (`SramCode`) | **30,612 B (29.9 KiB)** | 64 KiB |
| Total SRAM data (`SramData`) | **418,972 B (409.2 KiB)** | 448 KiB |
| XIP Flash image (LMA + cold boot + 12 KiB LUTs) | **48,993 B (47.8 KiB)** | 4 MiB |
| Proven max hardware stack | **188 B** | 2,048 B |
| Main 512 KiB SRAM headroom (incl. 12 KiB LUT copy) | **~60.9 KiB free** | 512 KiB |

---

## 3. GPIO Pinout (`rp2350b_hw.aun`)

Famicom bus signals are mapped contiguously on GPIO 0–31 per [chip-spec.md](chip-spec.md), and 3-channel Sigma-Delta PWM audio outputs use RP2350B's extended GPIO 32–34. All pin constants are centralized at the top of `synth-aun/rp2350b_hw.aun` for easy adjustment to final PCB routing.

| GPIO | Signal | Direction | Peripheral / Function |
| --- | --- | --- | --- |
| `GPIO 0..=14` | Famicom CPU `A0..A14` | In | `PIO0` (`FUNCSEL = 6`) |
| `GPIO 15` | Famicom `/ROMSEL` (active low) | In | `PIO0` (`FUNCSEL = 6`) |
| `GPIO 16..=23` | Famicom CPU `D0..D7` | In / Out (Hi-Z) | `PIO0` (`FUNCSEL = 6`) |
| `GPIO 24` | Famicom CPU `R/W` (1=Read, 0=Write) | In | `PIO0` (`FUNCSEL = 6`) |
| `GPIO 25` | Famicom CPU `M2` clock | In | `PIO0` (`FUNCSEL = 6`) |
| `GPIO 26` | External bus transceiver `DIR` (optional) | Out | `PIO0` (`FUNCSEL = 6`) |
| `GPIO 27` | External bus transceiver `/OE` (optional) | Out | `PIO0` (`FUNCSEL = 6`) |
| `GPIO 32` | Audio Left (`L`) ΣΔ PWM | Out | `PWM8 A` (`FUNCSEL = 4`) |
| `GPIO 33` | Audio Right (`R`) ΣΔ PWM | Out | `PWM8 B` (`FUNCSEL = 4`) |
| `GPIO 34` | Audio Mono (`M`) ΣΔ PWM | Out | `PWM9 A` (`FUNCSEL = 4`) |

> All active pads clear RP2350's pad isolation bit (`ISO`, bit 8) during `init_peripherals()`.

---

## 4. Clocks & Sigma-Delta PWM Audio Pipeline

### System Clock (`init_clocks_150mhz`)
- External 12 MHz crystal (`XOSC`) → `PLL_SYS` (`REFDIV = 1`, `FBDIV = 125` → 1,500 MHz VCO, `POSTDIV1 = 5`, `POSTDIV2 = 2`) → **`CLK_SYS = 150 MHz`**, `CLK_PERI = 150 MHz`.

### 2nd-Order Noise-Shaping Sigma-Delta Modulator (`rp2350b_sdm.aun`)
- **Synthesis rate**: 48 kHz, 32 samples per block (~0.667 ms).
- **Oversampling**: ×25 → **1.2 MHz** (800 PWM ticks per block per channel).
- **PWM configuration**: `DIV = 1.0`, `TOP = 124` (125 levels; `150 MHz / 125 = 1.2 MHz`), active duty clamped to `1..=123` (center `62`).
- **Noise shaping**: 2nd-order Q16 error feedback $u[k] = x[k] + 2 e[k-1] - e[k-2]$, quantized to nearest integer in `1..=123`.
- **DMA**:
  - **DMA Ch0** (`DREQ_PWM_WRAP8 = 32`): streams 800 packed `u32` words (`(R << 16) | L`) to `PWM_SLICE8_CC`.
  - **DMA Ch1** (`DREQ_PWM_WRAP9 = 33`): streams 800 `u16` words (`Mono`) to `PWM_SLICE9_CC`.
  - Double-buffered (`SDM_LR_BUF0/1`, `SDM_M_BUF0/1`); Core 0 modulates into the back buffer, polls `DMA_BUSY` (no interrupts), and triggers the next block.

---

## 5. Famicom Bus, PIO0 Programs, & 2-Stage Boot (`rp2350b_fc_bus.aun`)

### 2-Stage Boot Sequence
Because the Famicom fetches the 6502 reset vector (`$FFFC/$FFFD`) immediately on power-up:
1. **Stage 1 (`init_stage1_boot_stub` + `init_pio_fc_bus` + `launch_core1`)**:
   - Populates `PRG_CACHE` slot 8 (`$E000–$FFFF`) with a minimal 6502 stub at `$FFE0`:
     ```asm
     $FFE0: LDA $5000      ; AD 00 50 (System STATUS)
     $FFE3: LSR A          ; 4A       (bit 0 READY -> Carry)
     $FFE4: BCC $FFE0      ; 90 FA    (spin until READY == 1)
     $FFE6: JMP ($FFFC)    ; 6C FC FF (jump to real ROM reset vector)
     ```
     and points NMI/RESET/IRQ vectors (`$FFFA–$FFFF`) to `$FFE0`.
   - Starts PIO0 and Core 1 immediately so the Famicom sees valid vectors and `$5000 STATUS`.
2. **Stage 2 (`load_initial_prg_rom`)**:
   - Core 0 copies the initial 5 PRG ROM pages (40 KiB, `FLASH_PRG_ROM_BASE = 0x1004_0000`) into `PRG_CACHE` slots `0..=4` via DMA Ch2, updates `PRG_PAGE_SLOT[0..5]`, and sets `SYS_STATUS = 1` (`READY`).
   - The 6502 exits the spin loop and jumps through the now-swapped `$FFFC/$FFFD` vector into the real ROM.

### PIO0 State Machines (150 MHz)
- **SM0 (Bus Capture, instructions `0..=2`)**: waits for `M2` rising (`GPIO 25`), samples 26 bits (`A0..A14`, `/ROMSEL`, `D0..D7`, `R/W`, `M2`) with autopush, then waits for `M2` falling.
- **SM1 (Data Drive, instructions `4..=10`)**: pulls 8-bit response byte from `TXF1`, switches `D0..D7` (`GPIO 16..=23`) to output, drives the byte until `M2` falls, then returns `D0..D7` to Hi-Z input.

### Register Routing & Inter-Core SPSC Ring
- **`$6000–$FFFF` (Read)**: served directly from `PRG_CACHE[PRG_PAGE_SLOT[page] * 8192 + ofs]`; writes ignored.
- **`$5000–$50FF` (System)**: `STATUS`, `ERRCODE`, `BANK_LO`, `BANK_HI` (bit 7 `BUSY` immediately visible on readback), `BANK_PAGE` (`3..=6`). Bank switches DMA 8 KiB from Flash into `PRG_SPARE_SLOT` via DMA Ch2 and atomically swap the page slot on completion.
- **`$5100–$52FF` (Sound)**: `XFER_*` (`$5120–$512A`) handled on Core 1; all other Sound register writes are pushed into a 256-entry lock-free SPSC ring (`SPSC_OFF`/`SPSC_VAL`) and drained by Core 0 at the start of every 32-sample block.

---

## 6. Building & Remaining Bring-Up Items

### Build Command
```bash
third_party/aun/target/release/aun build --release synth-aun/rp2350b_fc.aun -o target/aun-rp2350b-fc
```
Outputs `target/aun-rp2350b-fc/rp2350b_fc.uf2` (plus `.elf`, `.bin`, `.asm`, `.sym`), ready to flash onto an RP2350B in BOOTSEL mode.

### Remaining Items Before Hardware Bring-Up
1. **Aun Dual-Core Boot Support ([toyoshim-i/aun#271](https://github.com/toyoshim-i/aun/issues/271))**:
   - Replace the temporary `entry` placeholder with `addr_of(core1_trampoline) | 1u32` (`IrInst::AddrFn`) and restore `sev`/`wfe` in `launch_core1()` once `#271` lands.
2. **Lookup Table SRAM Copy**:
   - Copy the 12 KiB `tables.aun` LUTs from XIP Flash into SRAM at startup to guarantee zero XIP reads during real-time synthesis.
3. **Complete `XFER` DMA Target Dispatch & Sequencer**:
   - Wire `XFER_CTRL` target bits (`0=PCM`, `1=Sample Table`, `2=Patch`, `3=Seq`) to DMA Ch2 into the corresponding `core.aun` SRAM buffers, and implement the Core 1 sequencer tick loop (`SEQ_CMD`/`SEQ_SONG`).
4. **Hardware Validation**:
   - Verify final PCB pinout in `rp2350b_hw.aun`, M2 setup/hold timing against PIO0 SM0/SM1, and ΣΔ analog LPF / Famicom APU mixing balance.
