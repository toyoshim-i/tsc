# RP2350B MSX Cartridge Hardware & Firmware Specification

This document specifies the **MSX cartridge hardware design and RP2350B firmware architecture** at schematic-ready detail (slot edge-connector mapping, level shifting, power/analog LPF, CPU address map, ASCII8 upward-compatible banking, `$5000`/`$5100` I/O window, `/WAIT` timing, and dual-core SRAM layout).

For the host-independent sound synthesis core (Sound Block registers `+$000..=+$1FF`, Sample/Patch formats, FM, TPT SVF, 5-stage EG, LFO, and 24 kHz FDN reverb), see **[chip-spec.md](chip-spec.md)**.

---

## 1. Hardware Platform & Circuit Architecture

- **MCU**: RP2350B (A4 stepping, QFN-80, 48 GPIOs), 12 MHz crystal (`XOSC`), **150 MHz** `CLK_SYS` (`12 MHz × 125 ÷ 5 ÷ 2`).
- **Flash**: External QSPI NOR Flash (4–16 MiB, 3.3 V, 133 MHz capable) connected to RP2350B dedicated QSPI pins.
- **Power**: MSX slot `+5V` (Pins 45, 47) → 3.3 V LDO (≥ 500 mA, e.g. AP2112K-3.3 / TLV1117-3.3) with bulk + decoupling capacitors (`10 µF` + `0.1 µF` per supply pin).
- **5 V ↔ 3.3 V Level Shifting**:
  - **Address & Control Inputs** (`A0–A15`, `/SLTSL`, `/RD`, `/WR`, `/MREQ`, `/RESET`): 5 V-tolerant 3.3 V buffers (e.g., 3× `74LVC245A` or `74LVC541A` powered at 3.3 V, direction fixed MSX → RP2350B).
  - **Data Bus (`D0–D7`)**: 1× bidirectional `74LVC245A` (or `74CB3T3245` bus switch) powered at 3.3 V; `DIR` driven by `GPIO 30` (High = RP2350B → MSX during slot reads) and `/OE` gated by `/SLTSL` (or `GPIO 31`) to guarantee Hi-Z when the slot is deselected.
  - **`/WAIT` Output (`GPIO 29`)**: Open-drain driver (single N-MOSFET such as BSS138 or open-drain buffer `74LVC1G07`) pulling MSX Pin 7 `/WAIT` to GND only when asserted; Hi-Z otherwise.
- **Audio Output (3-Channel ΣΔ PWM + Analog LPF)**:
  - 48 kHz internal synthesis oversampled ×25 to **1.2 MHz** (`L = 125`, `TOP = 124`, active `1..=123`, 2nd-order noise shaping).
  - Each channel (`L`, `R`, `Mono`) passes through a 2nd-order RC low-pass filter (`fc ≈ 22–28 kHz`, e.g., `1 kΩ + 4.7 nF` × 2) + AC coupling capacitor (`10 µF`).
  - **Mono (`GPIO 34`)** feeds MSX cartridge slot **Pin 49 (`SOUNDIN`)** through a mixing resistor (tunable against PSG level, ~`10 kΩ–22 kΩ`).
  - **Left (`GPIO 32`) & Right (`GPIO 33`)** feed a cartridge-mounted 3.5 mm stereo TRS jack.

---

## 2. MSX 50-Pin Cartridge Slot ↔ RP2350B Pinout

All MSX bus signals fit contiguously within `GPIO 0..=31`, while 3-channel Sigma-Delta PWM audio uses RP2350B's extended `GPIO 32..=34`.

| RP2350B GPIO | Signal | MSX 50-Pin Slot | Direction (at RP2350B) | Level Shift / Notes |
| --- | --- | --- | --- | --- |
| `GPIO 0..=15` | `A0..A15` | Pins 17–32 (see MSX slot map) | In (`PIO0`) | 5V-tolerant `74LVC245A` (3.3V) |
| `GPIO 16..=23` | `D0..D7` | Pins 33–40 (`D0–D7`) | In / Out (`PIO0`) | Bidirectional `74LVC245A` (`DIR`/`/OE`) |
| `GPIO 24` | `/SLTSL` | Pin 4 | In (`PIO0`) | Active low (slot select) |
| `GPIO 25` | `/MREQ` | Pin 12 | In (`PIO0`) | Active low (memory request) |
| `GPIO 26` | `/RD` | Pin 14 | In (`PIO0`) | Active low (read strobe) |
| `GPIO 27` | `/WR` | Pin 13 | In (`PIO0`) | Active low (write strobe) |
| `GPIO 28` | `/RESET` | Pin 15 | In (`PIO0`/SIO) | Active low (resets extended I/O lock) |
| `GPIO 29` | `/WAIT` | Pin 7 | Out OD (`PIO0`) | Open-drain via N-MOSFET / `74LVC1G07` |
| `GPIO 30` | `BUS_DIR` | — (on-board) | Out (`PIO0`) | Data `74LVC245A` DIR (1 = drive MSX) |
| `GPIO 31` | `BUS_OE_N` | — (on-board) | Out (`PIO0`) | Data `74LVC245A` `/OE` (0 = enable) |
| `GPIO 32` | `PWM_L` | 3.5 mm Jack (L) | Out (`PWM8 A`) | 2nd-order RC LPF → stereo jack L |
| `GPIO 33` | `PWM_R` | 3.5 mm Jack (R) | Out (`PWM8 B`) | 2nd-order RC LPF → stereo jack R |
| `GPIO 34` | `PWM_M` | Pin 49 (`SOUNDIN`) | Out (`PWM9 A`) | 2nd-order RC LPF + mix R → `SOUNDIN` |
| — | `+5V` / `GND` | Pins 45, 47 / 41, 43 | Power | `+5V` → 3.3V LDO; common GND |

> Note: `/CS1` (Pin 1), `/CS2` (Pin 2), and `/CS12` (Pin 3) are redundant because `A14`/`A15` + `/SLTSL` + `/MREQ` fully decode `$4000–$BFFF`. `/IORQ` (Pin 11) and `/BUSDIR` (Pin 10) are not required because all I/O is memory-mapped inside the slot.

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
Maps `+$000..=+$1FF` of [chip-spec.md](chip-spec.md) directly.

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

## 5. Dual-Core Aun Firmware Layout & Build (`synth-aun/rp2350b_msx.aun`)

The MSX firmware reuses **all** audio/hardware modules from the Famicom build (`tables.aun`, `math.aun`, `core.aun`, `rp2350b_hw.aun`, `rp2350b_sdm.aun`) and adds only `rp2350b_msx_bus.aun` + `rp2350b_msx.aun`:
- **Core 0** (`ScratchX` `r9`, interrupts disabled): SPSC drain → `core::chip_render_block` → `rp2350b_sdm::sdm_submit_block`.
- **Core 1** (`ScratchY` `r9`): PIO0 MSX bus service (`/SLTSL + /MREQ + /RD|/WR`), ASCII8 synchronous switching (0-wait cache hit / `/WAIT` on miss), `$5FFF` unlock, `$5000` async banking, `$5100–$52FF` SPSC push, and DMA polling.

### Build Command & Measured Footprint
```bash
third_party/aun/target/release/aun build --release synth-aun/rp2350b_msx.aun -o target/aun-rp2350b-msx
```
Measured UF2 output (`target/aun-rp2350b-msx/rp2350b_msx.uf2`):
- **Zero-wait SRAM runtime code (`SramCode`)**: **30,612 B (29.9 KiB)**
- **SRAM data (`SramData`)**: **418,992 B (409.2 KiB)** (~60.9 KiB free in main 512 KiB SRAM incl. 12 KiB LUT copy)
- **XIP Flash image**: **48,929 B (47.8 KiB)**
- **Proven max hardware stack**: **188 B**
- **Pending upstream dual-core boot support**: [toyoshim-i/aun#271](https://github.com/toyoshim-i/aun/issues/271) (`IrInst::AddrFn` & `sev`/`wfe`).
