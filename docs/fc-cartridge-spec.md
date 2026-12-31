# RP2350B Famicom Cartridge Hardware & Firmware Specification

This document specifies the **Famicom cartridge hardware platform and RP2350B firmware** (clocks, CHR-RAM, CPU address map, System registers, 2-stage boot, GPIO pinout, PIO0 bus interface, Sigma-Delta PWM output, and dual-core SRAM layout).

For the host-independent sound synthesis core (Sound Block registers `+$000..=+$1FF`, Sample/Patch formats, FM, TPT SVF, 5-stage EG, LFO, and 24 kHz FDN reverb), see **[chip-spec.md](chip-spec.md)**.

---

## 1. Hardware Platform & Circuit Architecture

- **MCU**: RP2350B (A4 stepping, QFN-80, 48 GPIOs), external QSPI NOR Flash (4–16 MiB, 3.3 V), 12 MHz crystal (`XOSC`), **150 MHz** system clock (`12 MHz × 125 ÷ 5 ÷ 2`).
- **Host**: Famicom (NTSC, 6502 CPU 1.789773 MHz, ~16.64 ms/frame), CHR-RAM (`CY62148ELL` 512 KiB 5 V SRAM on the PPU bus, 8 KiB visible at a time). CHR address bits 10–18 and CIRAM `A10` come from the RP2350B, which decodes PPU `A10–A12` in a PIO state machine; see [CHR-RAM Handling](#chr-ram-handling-famicom).
- **Board**: [`hw/fc-cartridge`](../hw/fc-cartridge/README.md) (kinema circuit, KiCad layout). 90 × 56.8 mm, 1.2 mm thick, parts on the side away from the label (pins 31–60). The design is Rev 2, which has not been built yet. The firmware still targets Rev 1, and both use the same GPIO pins.
- **Power**: Famicom `+5V` (Pin 30) and USB `VBUS` are diode-ORed, then `AP2112K-3.3` supplies digital 3.3 V and two `TPS7A2033` the PWM re-clock buffers only: one for the line-out L/R channels, one for the mono channel. Pin 31 is tied to Pin 30 because some consoles gate their video output on it.
- **5 V ↔ 3.3 V Level Shifting**:
  - **Address & Control Inputs** (`A0–A14`, `/ROMSEL`, `R/W`, `M2`): 5 V-tolerant 3.3 V buffers (3× `74LVC245A` powered at 3.3 V, direction fixed FC → RP2350B).
  - **Data Bus (`D0–D7`)**: `74CB3T3245` bus switch at 3.3 V, always enabled. It has no direction pin: the cartridge drives the bus only while PIO0 SM1 enables `D0–D7`, so no transceiver control timing is needed.
  - **PPU `A10–A12`**: spare channels of the control `74LVC245A` carry them to `GPIO 28–30` for CHR address decode and the MMC3 `A12` scanline counter.
  - **`/IRQ`**: `74LVC1G07` open drain from `GPIO 26` (low = assert), released by a pull-up until firmware drives it.
- **Audio Output (3-Channel ΣΔ PWM + Analog LPF)**:
  - 48 kHz internal synthesis from [chip-spec.md](chip-spec.md), converted via **PWM Sigma-Delta modulation** (`L = 125`, `TOP = 124`, active duty `1..=123`, ×25 oversampling = **1.2 MHz**, 2nd-order noise shaping) on 3 channels: **Left (`L`)**, **Right (`R`)**, and **Mono (`M`)**.
  - Each channel passes through a 2nd-order RC low-pass filter (`150 Ω / 12 nF` → `220 Ω / 6.8 nF`, −3 dB ≈ 39 kHz, ≤ 1 dB droop at 20 kHz, ≈ −45 dB at 1.2 MHz, ≈ 400 Ω output impedance; see [msx-cartridge-spec.md §1.3](msx-cartridge-spec.md)) + AC coupling capacitor (`10 µF` X7R).
  - **Mono (`GPIO 34`)** joins the console's APU audio in an inverting summing amplifier (`TLV9061`): Pin 45 (from the 2A03) through `15 kΩ` and TSC through `6.2 kΩ` (`15 kΩ` on Rev 1), `10 kΩ` feedback, output to Pin 46. The lower TSC resistor makes up the 7.2 dB that Rev 1 lacks against the 2A03. Otherwise this is the mixer of Nintendo's MMC5 board HVC-ETROM-02 ([NESdev](https://www.nesdev.org/wiki/MMC5_audio)) with larger coupling capacitors.
  - **Left (`GPIO 32`) & Right (`GPIO 31`)** feed a cartridge-mounted 3.5 mm stereo TRS jack.
  - **Analog grounds**: the line-out jack, the L/R chains and their LDO sit in the top right corner on `AGND_J`; the mono chain, its LDO and the mixer sit next to the audio pins on `AGND`. Each meets `GND` at its own net tie only. This keeps the left half of the board free for the CHR address lines from the RP2350B.
- **Core Assignment**:
  - **Core 0**: Sound synthesis + ΣΔ modulation (no interrupts, zero-XIP 0-wait SRAM execution).
  - **Core 1**: Famicom bus I/O, PRG bank switching and sound register capture (zero-XIP 0-wait SRAM execution).

### CHR-RAM Handling (Famicom)

PPU `A13` is the SRAM chip enable (`$0000–$1FFF`) and Pin 49 (`/A13`) returns on Pin 48, so console VRAM answers at `$2000–$3FFF`. The SRAM's address pins are permuted to follow the finger order, which a RAM cannot notice.

**CHR address decode (as built).** PPU `A0–A9` go straight to the SRAM. CHR address bits 10–18 (`B10–B18`) and CIRAM `A10` (Pin 18, the nametable select) are driven by the RP2350B:

| Signal | GPIO | SRAM pin / path |
| --- | --- | --- |
| PPU `A10`–`A12` in | `28`–`30` | `74LVC245A` (`U_CTRL` spare channels) |
| CIRAM `A10` out | `38` | `1 kΩ` (`RN_SER2`) → Pin 18 |
| `B10` out | `39` | `1 kΩ` (`RN_SER2`) → `A3` |
| `B11`–`B12` out | `40`–`41` | `1 kΩ` (`RN_SER1`) → `A4`/`A5` |
| `B13`–`B14` out | `42`–`43` | `1 kΩ` (`RN_SER1`) → `A6`/`A7`, `10 kΩ` pull-down |
| `B15`–`B18` out | `44`–`47` | `1 kΩ` (`RN_SER0`) → `A12`/`A14`/`A16`/`A17`, `10 kΩ` pull-down |

The array and SRAM pin columns are for Rev 2. Rev 1 permutes them differently, with the same GPIO for each signal, so the firmware does not depend on the revision here.

The `1 kΩ` arrays limit the current into the SRAM and the console when only USB powers the board. CIRAM `A10` only matters on nametable fetches (`A13 = 1`) and `B10–B18` only on pattern fetches (`A13 = 0`, SRAM selected), so one table indexed by PPU `A10–A12` (8 entries × 10 output bits, packed two per 32-bit word) covers both: each entry holds the 1 KiB CHR bank for that slot and the CIRAM `A10` value for that nametable position. A PIO state machine holds the table in its RX FIFO (RP2350 `FJOIN_RX_GET`, `mov osr, rxfifo[y]`), and Core 1 rewrites it on bank or mirroring changes. This gives plain CHR-RAM (identity map plus an 8 KiB bank over 512 KiB, vertical or horizontal mirroring), CNROM-style 8 KiB banks, the 1–4 KiB CHR banks and mirroring control of MMC1, MMC3 and VRC6 (CHR-ROM up to 256 KiB, the MMC3 maximum), or an original mapper. **Without this state machine the CHR-RAM does not work.** Mappers that snoop PPU `A0–A9` or data (MMC2/MMC4, MMC5) or map nametables to cartridge memory (four-screen, MMC5 ExRAM) are out of reach of this board.

**Fallback without firmware support (Rev 1 only).** Rev 2 has no such parts, because the state machine works on real hardware. On Rev 1, remove `RN_SER0` and fit the DNP `0 Ω` parts `R_B10`–`R_B12` (PPU `A10–A12` → `B10–B12`); the pull-downs hold `B13–B18` low, giving the lowest 8 KiB. For mirroring, remove `RN_SER2` and bridge solder jumper `JP1` (open as built) 1–2 for PPU `A10` (vertical) or 2–3 for `A11` (horizontal).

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
| `$6000–$7FFF` | Native switchable PRG ROM page 3 (writes ignored) or 8 KiB USB game RAM (Phase 7) |
| `$8000–$DFFF` | Switchable PRG ROM pages (pages 4–6, 8 KiB each) — writes select CHR in CNROM mode only |
| `$E000–$FFFF` | Fixed PRG ROM page (page 7, 8 KiB; vectors & common routines) — writes select CHR in CNROM mode only |

### System Block (`$5000`)

| Offset | R/W | Name | Description |
| --- | --- | --- | --- |
| `+$00` | R | `STATUS` | bit0 `READY`, bit1 `BANK_BUSY`, bit7 `ERROR` |
| `+$01` | R | `ERRCODE` | Last system error code |
| `+$10` | W | `BANK_LO` | Bank number low 8 bits |
| `+$11` | R/W | `BANK_HI` | W: bit7=1 + upper 7 bits to issue; R: bit7=`BUSY` (mirrored immediately on write) |
| `+$12` | W | `BANK_PAGE` | Target page number (`3..=6`) |
| `+$20` | W | `CHR_PAGE` | Bits 0–5 select one of 64 consecutive 8 KiB pages. Replaces all eight slots, preserving mirroring. |
| `+$21` | W | `CHR_MIRROR` | Bits 0–1 select vertical (0), horizontal (1), one-screen lower (2) or upper (3). Preserves CHR banks. |
| `+$22` | W | `CHR_SELECT` | Bits 0–2 select the 1 KiB PPU slot. Bit 7 supplies bank bit 8. Latched until rewritten. |
| `+$23` | W | `CHR_DATA` | Write bank bits 0–7 to commit the selected slot. Other slots remain unchanged. |
| `+$24` | W | `MAPPER_ID` | 0 = native (reset), 3 = CNROM-style bank select. Other values disable PRG write decoding. |

The loader also uses three write-only registers. `$5025 = $A5` hands off to the prepared PRG and `$5026` selects a CHR source page within the staged group at CPU `$8000`. `$5027` requests a group starting at the specified multiple of four pages.

The CHR registers ignore unused bits and read as zero. Reset selects page 0, vertical mirroring and slot 0 with the high bit clear. For example, writing `$83` to `$5022` then `$FF` to `$5023` maps bank 511 at PPU `$0C00–$0FFF`.

Use ordinary 6502 stores. Core 1 latches the late write sample, prepares the shadow after the next CPU response and publishes it after the second. The selector alone does not publish. For consecutive writes from a read-modify-write instruction only the final write takes effect. Each 32-bit FIFO store updates two slots atomically. Schedule changes outside active fetches to avoid observing a partially updated table. No PRG DMA or BUSY polling is required.

- **Immediate `BUSY` Readback**: Writes to `BANK_HI` (`$5011`) and `XFER_CTRL` (`$5123`) set BUSY before the next polling instruction reads the register. Core 1 only latches a store when it samples it, and decodes it after answering the next opcode fetch. A store outside `$5000–$5FFF` is dropped after one comparison, so it cannot delay the fetch that follows. `STATUS` / `SND_STATUS` bits are updated by Core 1.

---

## 3. Famicom 60-Pin Cartridge Connector ↔ RP2350B Pinout (`aun/rp2350/hw.aun`)

All pin constants are centralized in `aun/rp2350/hw.aun` for easy adjustment to final PCB routing.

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
| `GPIO 38` | CIRAM `A10` | Pin 18 | Out (`PIO1`) | `1 kΩ` series |
| `GPIO 39..=47` | CHR `B10..B18` | CHR-RAM address (see §1) | Out (`PIO1`) | `1 kΩ` series; `B13–B18` `10 kΩ` pull-down |
| — | `CHR-RAM` (512 KiB) | PPU `A0–A9`, `D0–D7`, `/RD`, `/WR`, `A13` | External 5V SRAM (`CY62148ELL`) | Direct to the PPU bus; address bits 10–18 from `GPIO 39–47` |
| — | `+5V` / `GND` | Pins 30, 31 / Pins 1, 16 | Power | `+5V` → 3.3V LDO; common GND |

> Active pads clear ISO during FC peripheral setup. GPIO 26 uses PIO0 SM3 to drive low during an MMC3 interrupt and relies on the board pull-up to release /IRQ. GPIO 27 and 33 are unused. PIO1 controls output enables on GPIO 38–47.

---

## 4. Cartridge boot and USB replacement

Core 1 maps cache slot 8 while Core 0 prepares the image. Its zero-filled
areas execute BRK and all three vectors lead to the 6502 loader at `$E000`.
The loader disables rendering, NMI and audio and polls `$E100` (0 waiting,
1 native PRG, 2 USB image). Native boot uses five pages from `0x10040000`.
For USB boot the loader waits two vblanks, copies the `$E103` count of 8 KiB CHR banks via
`$2007`, then applies mirroring and mapper from `$E101–$E102`. Both paths
switch PRG from a stub in RAM at `$0200` and execute `JMP ($FFFC)`.
Regenerate the embedded loader with `python3 tools/build_fc_loader.py` (cc65).

A transfer can begin with the console on or off. The firmware mutes audio
and maps the loader on receipt of the image header. This software takeover
is best effort. Code running in RAM or a CPU stuck on an illegal opcode can
miss the loader. Press RESET after completion if needed. M2 loss rearms the
USB loader so CHR is restored on console power-up with USB still attached.

### USB storage and protocol

**Reserve flash offsets 0x3C0000–0x3FFFFF before uploading. Back up any
existing data there. Large transfers also use 0x240000–0x3BFFFF. Saves, and
songs of the music player, use everything from 0x400000.** The board needs 16 MiB flash. Two 128 KiB
slots start at 0x3C0000 and 0x3E0000. The firmware uses the RP2350
[ROM flash API](https://github.com/raspberrypi/pico-sdk/blob/master/src/rp2_common/pico_bootrom/include/pico/bootrom.h)
to erase and program the inactive payload (legacy 64 KiB at offset 256,
larger images at Flash offset 0x240000 or 0x300000 respectively),
verify CRC32 and commit the header last. Boot selects the newest valid
generation, falling back to native PRG if neither slot validates. A firmware
or diagnostic UF2 leaves these slots intact. There is no USB erase command.

The device reports as `TSC-16 FC`. Development VID/PID `16c0:1617` is
provisional. Interface 0 accepts a 64-byte bulk OUT header on EP1 (TSC1,
little-endian u32 options and CRC32, reverb preset in byte 12, three reserved
bytes, eight channel pan bytes in bytes 16–23 encoded as `pan + 1` in `1..=129`
where `0` or `0xFF` falls back to default, and 40 reserved bytes), followed by
the payload in 64-byte packets. Options are
`mapper | (horizontal << 8) | (battery << 9) | (chr_ram << 10)`. The upper two bytes are zero for legacy 32 KiB PRG + 32 KiB CHR.
Larger payloads store the PRG count in 16 KiB units at bits 16–23 and
CHR count in 8 KiB units at bits 24–31. CRC32 covers all four option
bytes followed by PRG then CHR. Each region is at least 32 KiB, repeating
smaller images or zero-filling absent CHR. Vendor control IN
`0xC1/0x51` returns TSC1, state (idle 0, receiving 1, committed 2, error 3, save area full 4)
and received bytes as little-endian u32 fields. OUT `0x41/0x52` cancels.
Images go to a slot that the firmware selects. Only the song requests below
name a flash address, inside the area of the native player.

### Transfer and diagnostic

Install the FC firmware once. Open the
[ROM transfer page](https://toyoshim-i.github.io/tsc/fc/) in a WebUSB-capable
browser, or use the CLI with PyUSB and libusb. The page also names the mapper
of unsupported images and says why the cartridge cannot run them. Use iNES 1 or
NES 2.0 with horizontal or vertical mirroring.
PRG and CHR ROM sizes must be powers of two starting at 16 and 8 KiB respectively.

| Mapper | Maximum PRG | Maximum CHR ROM |
| --- | ---: | ---: |
| NROM (0, sent as CNROM) | 32 KiB | 8 KiB |
| MMC1 (1) | 256 KiB | 128 KiB |
| UxROM (2) | 256 KiB | 8 KiB |
| CNROM (3, extended six-bit bank select) | 32 KiB | 512 KiB |
| MMC3 (4) | 256 KiB | 256 KiB |
| Namco 163 (19) | 256 KiB | 256 KiB |
| VRC6 (24/26, mode 0) | 256 KiB | 256 KiB |
| FME-7 / Sunsoft 5B (69) | 256 KiB | 256 KiB |

Disk System images are described in Phase 15.

For large transfers, back up the extended Flash area first. Confirm in
the browser or pass `--yes` to the CLI. `--check` only validates the image.

Zero CHR ROM selects 8 KiB of volatile CHR RAM (Phase 10).
Trainer and four-screen images are rejected. A battery flag selects
Flash-backed RAM for MMC1, MMC3, VRC6, FME-7 and Namco 163. UxROM rejects this flag. The tools
refuse it in an NROM or CNROM file and set it only to keep the console RAM (Phase 16).
Keep USB power connected while switching off the console for a save.
See Phase 8 for the limits.

```bash
ca65 tools/fc_usb_test.s -o target/fc_usb_test.o
ld65 -t none -D __STACKSTART__=65535 target/fc_usb_test.o -o target/fc_usb_test.nes
python3 tools/fc_upload.py --check target/fc_usb_test.nes
# Local copy of the page at http://127.0.0.1:8000/fc/
python3 -m http.server 8000 --bind 127.0.0.1 --directory web
# CLI alternative (install pyusb in a virtual environment)
python3 -m pip install pyusb
python3 tools/fc_upload.py target/fc_usb_test.nes
```

`python3 tools/test_fc_web.py` (Node.js) checks that the page and the CLI accept the
same images and build the same data.

The diagnostic starts yellow, reads a signature from each of four CHR
banks and turns green on success or red on mismatch. Repeat with console
power cycled while USB remains connected. Run `python3 tools/test_fc_upload.py`
after building FC for automated checks (unicorn, pyelftools, py65).
The simulation substitutes ROM flash calls and USB registers.

### PIO0 State Machines (150 MHz)
- **SM0 (Bus Capture, instructions `0..=5`)**: waits for `M2` rising (`GPIO 25`), when the address and `R/W` are guaranteed valid, and samples reads at once and writes about 267 ns later. Each sample holds 26 bits (`A0..A14`, `/ROMSEL`, `D0..D7`, `R/W`, `M2`) with autopush, then waits for `M2` falling. The console derives `/ROMSEL` from `M2` (74LS139, 38 ns maximum), so a read sample is too early for it. For reads, Core 1 therefore takes the address and `/ROMSEL` from the live pins (`GPIO_IN`), no earlier than 43 ns after `M2`.
- **SM1 (Data Drive, instructions `8..=12`)**: pulls 8-bit response byte from `TXF1`, switches `D0..D7` (`GPIO 16..=23`) to output, drives the byte until `M2` falls, then returns `D0..D7` to Hi-Z input.
- **SM2 (A12 filter, instructions `13..=24`)** and **SM3 (IRQ counter and output, instructions `25..=31` and `6..=7`)** run only during a mapper 4 session. See Phase 5.

---

## 5. Audio Sigma-Delta PWM Pipeline (`aun/rp2350/sdm.aun`)

- **Clocks**: 12 MHz `XOSC` → `PLL_SYS` (`150 MHz`), `CLK_PERI = 150 MHz`. Clocks and pins are set in the `#[pre_init]` hook, before the startup code clears and copies SRAM.
- **Modulator**: 48 kHz 32-sample blocks from `core::chip_render_block` ([chip-spec.md](chip-spec.md)), or 16-sample blocks from `render_vrc6` and `render_apu` during USB games (Phase 11), oversampled ×25 to **1.2 MHz** (25 PWM ticks/sample/ch). Double buffering delays a register write by one to two blocks, 0.33–0.67 ms in a game.
- **PWM**: `DIV = 1.0`, `TOP = 124` (`150 MHz / 125 = 1.2 MHz`), active duty clamped to `1..=123` (center `62`).
- **Noise Shaping**: 2nd-order Q16 error feedback $u[k] = x[k] + 2 e[k-1] - e[k-2]$.
- **DMA**:
  - **DMA Ch0** (`DREQ_PWM_WRAP8 = 40`): 25 packed `u32` words per sample `(R << 16) | L` → `PWM_SLICE8_CC`.
  - **DMA Ch1** (`DREQ_PWM_WRAP9 = 41`): 25 `u16` words per sample (`Mono`) → `PWM_SLICE9_CC`.
  - **DMA Ch3** (`DREQ_PWM_WRAP7 = 39`): same packed buffer as Ch0 → `PWM_SLICE7_CC`. Only 8A (left) and 7B (right) are routed. Slices 7–9 start together. A single multi-channel trigger starts channels 0, 1 and 3 per block.
  - Double-buffered (`SDM_LR_BUF0/1`, `SDM_M_BUF0/1`); Core 0 polls `DMA_BUSY` with interrupts disabled (`cpsid i`).

---

## 6. Aun Firmware Architecture & SRAM Budget

### Source Modules
```text
aun/
├── synth/
│   ├── tables.aun      # Shared lookup tables (chip-spec.md)
│   ├── math.aun        # Fixed-point math primitives
│   ├── core.aun        # Bit-exact TSC-16 DSP sound engine
│   └── midi.aun        # Unified MIDI router & SysEx decoder
├── rp2350/
│   ├── hw.aun          # RP2350B MMIO, GPIO 0..=47 pinout, 150 MHz PLL_SYS
│   ├── luts.aun        # SRAM copy of synth/reverb lookup tables
│   ├── bnk.aun         # TSC16.BNK SysEx bank uploader
│   ├── seq.aun         # Format-0 SMF sequencer (RAM & Flash DMA Ch5)
│   └── sdm.aun         # 1.2 MHz 2nd-order Sigma-Delta PWM + DMA Ch0/Ch1/Ch3
├── fc/
│   ├── apu.aun         # 2A03 emulation from recorded bus cycles
│   ├── chr.aun         # PIO1 CHR decode, mapper and M2 output gating
│   ├── loader.aun      # Generated 6502 bootstrap
│   ├── store.aun       # Dual-slot flash storage and CRC
│   ├── journal.aun     # Saves written while the game runs
│   ├── nor.aun         # Flash commands that do not block
│   ├── pan.aun         # Per-channel constant-power stereo panning (2A03 + expansion)
│   ├── usb.aun         # Composite USB device (upload + USB-MIDI 1.0)
│   ├── events.aun      # Expansion audio writes, Core 1 to Core 0
│   ├── vrc6.aun        # VRC6 expansion audio + IRQ
│   ├── fme7.aun        # FME-7 IRQ
│   ├── fds.aun         # Disk System RAM adapter: timer IRQ and disk transfer
│   ├── wave.aun        # Disk System expansion audio
│   ├── ssg.aun         # Sunsoft 5B expansion audio
│   ├── n163.aun        # Namco 163 IRQ, chip RAM and expansion audio
│   └── bus.aun         # 2-stage boot, PIO0 SM0–3, 72 KiB PRG cache, zero-XIP sound I/O, SPSC, Core 1 boot
└── rp2350b_fc.aun      # Top-level target, memory layout, Synth/Game overlay, and main()
```

### RP2350B 520 KiB SRAM Map & Measured Footprint

| Region | Address Range | Budget | Measured (`aun build --release`) | Role |
| --- | --- | ---: | ---: | --- |
| `SramCode` | `0x2000_0000..0x2000_DFFF` | 56 KiB | **54,108 B (52.8 KiB)** | Resident Core 0/1 glue + `#[swap_boundary(SramCode)]` `Synth`/`Game` overlay window (0 XIP execution) |
| `SramData` | `0x2000_E000..0x2007_FFFF` | 456 KiB | **465,484 B (454.6 KiB)** | 256K PCM + 72K PRG cache + 32K Seq + 8K restore buffer + 12K LUTs + synth + SDM |
| `ScratchX` | `0x2008_0000..0x2008_0A3F` | 2,624 B | **~0.7 KiB** | Core 0 Uchiguri static frame (`r9`) |
| `Msp` | `0x2008_0A40..0x2008_0FFF` | 1,472 B | **540 B** (excludes ROM calls) | Core 0 hardware stack |
| `ScratchY` | `0x2008_1000..0x2008_1FFF` | 4 KiB | — | Core 1 Uchiguri frame (`0x2008_1000..0x2008_1A3F`) + `ScratchYCode` (`0x2008_1A40..0x2008_1E3F`, Core 1 bus loop) + Core 1 SP (`0x2008_1FFC`) |
| `XipFlash` | `0x1000_0000..0x103F_FFFF` | 4 MiB | **135,757 B (132.6 KiB)** | PICOBIN, cold boot, SRAM/overlay LMAs, 12 KiB LUTs, PRG banks (`0x1004_0000+`) |

- **Main 512 KiB SRAM headroom**: `SramCode` has **3,236 B free** (52.8 / 56.0 KiB, set by the `Synth` overlay) and `SramData` has **1,460 B free** (454.6 / 456.0 KiB) — **~4.6 KiB free** across the two regions thanks to `FcMode` `Synth`/`Game` overlaying, per-channel linear 2A03 stereo synthesis (replacing the 472 B nonlinear DAC tables), and the 64 B patch layout.
- **Bus priority**: Core 1 has high priority on the bus fabric, so its instruction and data accesses never wait for Core 0 or DMA at an SRAM bank (RP2350 datasheet, section 2.1.1).
- **Zero-XIP Sound I/O & Inter-Core Communication**: Core 1 answers every read with one lookup in a table of 4 KiB windows, so registers and PRG page 3 take as long as PRG ROM. `$5000–$52FF` reads come from an SRAM image in a cache slot that native mode leaves free, updated by Core 0 (`sync_read_mirror()`) after every block, and pushes non-XFER `$5100–$52FF` writes into a 256-entry lock-free SPSC ring (`SPSC_OFF`/`SPSC_VAL`) via inlined SRAM helpers, so neither Core 1 nor Core 0's real-time Synth loop ever executes XIP Flash instructions. `XFER` (`$5120–$512A`) supports targets `0..3` (PCM / Sample / Patch / Seq) plus `target = 4` (`.tscbnk` bulk load from Flash).

---

## 7. Build Instructions & Open Hardware Bring-Up Items

```bash
third_party/aun/target/release/aun build --release aun/rp2350b_fc.aun -o target/aun-rp2350b-fc
```
Outputs `target/aun-rp2350b-fc/rp2350b_fc.uf2` (plus `.elf`, `.bin`, `.asm`, `.sym`), ready to flash onto an RP2350B in BOOTSEL mode.

### Open Items
1. Check audio deadlines and DMA latency during simultaneous streaming, PRG transfers and USB traffic on hardware.
2. **Hardware Verification**: confirm final PCB pinout, Famicom power-on reset timing, PIO0 bus read setup/hold margins, and ΣΔ analog LPF / APU mixing level.

### Phase 1 — fixed CHR mapping and hardware checks

PIO1 uses `GPIOBASE = 16`. SM0 samples PPU A10–A12 with `mov osr, pins`. A12:A11 select one of four `FJOIN_RX_GET` words and A10 selects the halfword. Each 10-bit output has CIRAM A10 in bit 0 and the 1 KiB bank number in bits 1–9. The loop takes 6–7 clocks. SM1 waits for low–high–low on M2 before driving GPIO 38–47 and releases them after about 1.1 µs at either constant level.

Run `python3 tools/test_cartridge_bus.py` after building. On the standard board with the PRG image at `0x1004_0000`, verify:

1. USB alone leaves GPIO 38–47 high impedance. With USB connected, cycle console power and check release and re-enable on M2 loss and return.
2. Write distinct patterns to all eight 1 KiB slots via `$2007`, read back and display them. Check nametable aliases `$2000/$2800` and `$2400/$2C00`.
3. Measure PPU address change through GPIO 38–47 and SRAM (45 ns) or CIRAM to valid data at the PPU sampling edge within the ~372 ns fetch. The regression test limits modeled CHR SRAM read latency to 186 ns (50% margin). Board RC delay, PPU setup time and CIRAM access require hardware measurements.
4. Play isolated L/R tones and verify the jack, mono mix, 1.2 MHz PWM alignment and uninterrupted playback under load.

### Phase 2 — banked CHR diagnostic

Run from the repository root after building the firmware above. The compiled mapper test uses Unicorn, Capstone and pyelftools. It checks the actual ARM code with simulated PIO and DMA registers, including PRG page switching and the two CPU reads following each CHR command.

```bash
python3 tools/test_cartridge_bus.py
python3 tools/test_fc_mapper.py
third_party/aun/target/release/aun build --release tools/fc_chr_test.aun -o target/fc-chr-test
python3 tools/pack_fc_chr_test.py
```

The optional `target/fc-chr-test/fc_chr_test.uf2` replaces firmware and flash at `0x10042000–0x10049FFF` (PRG pages 1–4). It overwrites CHR-RAM and writes test bytes to CIRAM. Preserve any existing PRG first. The standalone firmware UF2 leaves PRG untouched.

The 6502 program displays yellow while writing and reading all 512 KiB through `$2007`, reversing the top eight banks and checking all four mirroring modes. Green means success, red means a mismatch. The test runs with rendering disabled. On hardware also check active rendering, CPU read setup after mapper writes and PWM DMA contention.

To check bank selection while the PPU renders, build the viewer and send
it over USB. It is an MMC3 image whose 256 CHR banks each show their own
number. Left/right and up/down change the banks. A selects a layout that
inverts B17 between neighboring tiles. The picture must not move.

```sh
third_party/aun/target/release/aun build --release tools/fc_chr_view.aun -o target/fc-chr-view
python3 tools/pack_fc_chr_view.py
python3 tools/fc_upload.py target/fc-chr-view/fc_chr_view.nes
```

### Phase 3 — CNROM-style bank selection

After uploading patterns via `$2007` into pages 0–3 using `$5020`, write 3 to `$5024`. For native and standard CNROM, any CPU write to `$8000–$FFFF` then selects the 8 KiB CHR page given by data bits 0–1. The same deferred update schedule applies as for `$5020`. PRG contents, PRG page selection and mirroring stay unchanged. Writing 0 to `$5024` disables this behavior without changing the active CHR map. Native PRG retains register access in both modes. USB CNROM games bypass the native sound and PRG banking handlers but still decode $5020–$5024.

This implements the [CNROM bank register](https://www.nesdev.org/wiki/CNROM) without bus conflicts. CHR remains writable and the host converts iNES files before transfer. The diagnostic checks both ends of the PRG window, ignored upper data bits and a PRG write after disabling CNROM.

### Phase 4 — USB MMC1 with resident PRG

Mapper 1 starts with control $0C, lower single-screen mirroring, CHR bank
zero and the last 16 KiB of PRG fixed at $C000. The loader selects a dedicated
Core 1 loop at handoff. Native $5024 alone does not enable MMC1.
The fifth serial write selects the register. Consecutive data writes are
ignored after the first, while bit 7 resets the serial port and forces PRG
mode 3. The two 32 KiB modes and both fixed-window 16 KiB modes use cached
PRG. CHR supports 8 KiB or two 4 KiB banks and all four mirroring modes.

The first four serial bits determine the 16 KiB PRG bank. Two
intervening CPU reads prepare the possible mappings so the fifth write
can select one before the next opcode fetch. For images up to 32 KiB each SRAM entry packs a
16-bit address mask and a fixed base. Reading PRG takes one mask and
an OR with the shifted base. Larger images encode the low bank offset and
the difference between banks, using CPU A14 to select the high bank. Core 1 checks for takeover after servicing
a non-mapper cycle, before deferred work. This keeps the FIFO poll at
five clocks. An in-flight read can still return game data. With M2 stopped
the first dummy read on restart lets Core 1 exit before the reset vectors.

Mirroring and both CHR halves
are prepared and published over five subsequent reads. Validate mid-frame
changes on hardware. Larger ROMs remain unsupported. Some iNES files do not declare their PRG RAM requirements.

Run `python3 tools/test_fc_mmc1.py` after building. The compiled loop
models small images at 46 clocks for writes and 79 for reads including deferred
work. The table below lists the modeled worst responses.
The test also checks for flash accesses during bank switches.

### USB NROM and UxROM

NROM has no bank register. The host sends it as a CNROM image with the
CHR repeated in all four banks, so stray PRG writes have no visible effect.

Mapper 2 runs its own Core 1 loop. A write to `$8000–$FFFF` selects the
16 KiB bank at `$8000` with data bits 0–3 and the last bank stays at
`$C000`. Bus conflicts are not emulated. Mirroring comes from the header.
Firmware without mapper 2 rejects the image header. `tools/test_fc_large.py`
covers every bank and the bus timing.

### Continuous CPU bus timing checks

Run `tools/test_fc_mapper.py` and `tools/test_fc_upload.py` after the FC
release build. They replay bus samples at 83 and 84 clocks per M2 period
over all five polling phases, sampling writes 36 clocks later than reads. The model
charges queued work and the polling loop exit to each PRG response.
It checks the bytes returned, silence on RAM and PPU cycles, and a peak
RX FIFO depth of two entries out of four. Physical contention is excluded.

| Sequence | Worst modeled response | Regression limit |
|---|---:|---:|
| Native boot, register and page 3 reads, stores to RAM, PPU, APU and `$5xxx`, bank switch | 212.7 ns | 220 ns |
| USB CHR source switching and RAM handoff | 212.7 ns | 220 ns |
| CNROM read-modify-write | 212.7 ns | 220 ns |
| NROM and CNROM with console RAM kept, restore and RMW | 219.3 ns | 250 ns |
| UxROM read-modify-write | 239.3 ns | 250 ns |
| MMC1 serial read-modify-write | 246.0 ns | 250 ns |
| MMC3 bank switching, RMW and IRQ register stores | 219.3 ns | 250 ns |
| VRC6 mode 0 banking, IRQ, audio and RMW, both wiring variants | 212.7 ns | 250 ns |
| FME-7 banking, `$6000` window, IRQ, audio and RMW | 246.0 ns | 250 ns |
| Namco 163 banking, IRQ, audio and RMW | 239.3 ns | 250 ns |
| Namco 163 registers `$4800–$5FFF` | 259.3 ns | 270 ns |
| PRG RAM, any mapper | 246.0 ns | 250 ns |
| Disk System memory with timer and disk running | 199.3 ns | 250 ns |
| Disk System registers `$4030–$4097` | 239.3 ns | 270 ns |

The loader has a 220 ns limit for every mapper.

### Phase 5 — MMC3 banks and MMC3B IRQ pipeline

At mapper 4 handoff, the first two and last two 8 KiB PRG pages and CHR slots 0–7 are mapped in order. Even
writes in $8000–$9FFF select R0–R7, switch PRG mode with bit 6 and
invert the two 4 KiB CHR halves with bit 7. Odd writes update the selected
register. R6 controls $8000 or $C000, the other window uses the penultimate page,
R7 controls $A000 and the last page stays at $E000. PRG changes are visible
on the next read. R0 and R1 select even-aligned 2 KiB banks and R2–R5
select 1 KiB banks. Even writes in $A000–$BFFF set vertical (0) or
horizontal (1) mirroring. The loader initializes mirroring from the header.
CHR data and mirroring updates take three subsequent CPU reads, including
two reads to publish the halves. Check mid-scanline effects on hardware.

Run `python3 tools/test_fc_mmc3.py` after building FC. The test uploads
a synthetic mapper 4 image, exercises consecutive stores, read-modify-write
instructions and IRQ register aliases, and feeds the compiled ARM firmware's
MMIO writes into the PIO model. The limits in the table above apply.

For a board check, build the diagnostic with cc65 and upload it over USB.

```bash
ca65 tools/fc_mmc3_test.s -o target/fc_mmc3_test.o
ld65 -t none -D __STACKSTART__=65535 target/fc_mmc3_test.o -o target/fc_mmc3_test.nes
python3 tools/fc_upload.py --check target/fc_mmc3_test.nes
```

The diagnostic starts yellow, checks the two R6 positions and generates two
A12 rises via $2006 with rendering off. With latch 1 it expects one IRQ on
the second rise. Green indicates success and red indicates a mismatch.
Also test IRQ delivery during active rendering on real hardware.
See Phase 7 for RAM protection via `$A001`.

#### IRQ pipeline

The two PIO0 programs implement the [MMC3 scanline counter](https://www.nesdev.org/wiki/MMC3#IRQ_Specifics)
in hardware. SM2 samples PPU A12 on GPIO 30 and M2 on GPIO 25. After
three M2 falling edges with A12 low, the next A12 rise sets internal
PIO0 flag 0. SM3 consumes the flag, loads Y into X when X is zero or
decrements X otherwise, and sets flag 1 if the result is zero. This
includes a reload of zero. On the next PIO clock SM3 copies its enable
mask from ISR to GPIO 26 direction. The data latch stays low. The external
74LVC1G07 releases the console line when the GPIO becomes an input.

| Register | Action |
|---|---|
| `$C000–$DFFE` even | Load Y from the low eight data bits via TXF3, preserving X. |
| `$C001–$DFFF` odd | Clear X so the next qualified edge reloads Y. |
| `$E000–$FFFE` even | Clear the enable mask and release GPIO 26 immediately. |
| `$E001–$FFFF` odd | Set the enable mask for future zero events. |

The IRQ stays asserted across reloads until acknowledged. The CPU bus loop
does not poll the IRQ flag. Core 0 stops SM2/3 and forces GPIO 26 to input
on takeover, including when M2 has stopped. The next mapper 4 handoff
restarts both state machines and clears stale flags, counts and enables.

The phase sweep measures seven PIO clocks from a qualified synchronized
A12 rise to internal flag 1 and eight (53.3 ns) to output enable. These
figures exclude input synchronization and electrical delays. Verify the
third M2 falling edge boundary, CPU writes coincident with counter events
and the IRQ waveform on hardware.

### Phase 6 — VRC6 (mappers 24 and 26)

The [VRC6 register map](https://www.nesdev.org/wiki/VRC6) has two wiring
variants. Mapper 24 uses A0 and A1 directly. Mapper 26 exchanges them.
Core 0 builds a four-entry register index table when loading the game.
It uses the same resident PRG and CHR layout as mapper 4.

- Writes in `$8000–$8FFF` select the 16 KiB window at `$8000`. Writes in
  `$C000–$CFFF` select the 8 KiB window at `$C000`. The last page remains
  fixed at `$E000`. Changes take effect on the next PRG read.
- Writes in `$D000–$EFFF` select eight independent 1 KiB CHR banks.
  The two low address bits select one of four registers in each range.
- `$B003` and its aliases accept mode 0 with bit 5 set and bit 4 clear.
  Bits 2–3 choose vertical, horizontal, single-screen lower or upper.
  Other banking styles are ignored. CHR and mirroring updates use the
  next three CPU reads to prepare the map and publish both halves.

- [VRC IRQ](https://www.nesdev.org/wiki/VRC_IRQ) registers at logical
  `$F000–$F002` set the latch, control counting and acknowledge interrupts.
  PIO2 SM0 clocks SM1 on each rising M2 edge or every 114, 114, 113 edges.
  SM1 holds the inverted counter and latch, pulling GPIO26 low on overflow.
  Core 0 releases IRQ on USB takeover even if M2 has stopped.
  Core 1 applies IRQ writes after servicing the following read, so the
  first count and acknowledge can lag by a CPU cycle.
- [VRC6 audio](https://www.nesdev.org/wiki/VRC6_audio) uses two pulses
  and a sawtooth. Core 1 queues writes to `$9000–$B002` in a 512-entry
  FIFO. Core 0 applies them at the next 16-sample boundary (48 kHz),
  removes DC and sends the samples to the mono output, raised by 7.2 dB for
  the Rev 1 mixer ([plan](plan.md)). The stereo jack gets
  them mixed with the console's own sound (Phase 11). Writes are
  dropped if the FIFO fills. Adjacent writes without a read between them
  (6502 RMW) retain only the last deferred update.

Run `python3 tools/test_fc_vrc6.py` after building the FC firmware.
Synthetic iNES images exercise both USB mapper IDs, register aliases,
RMW timing, PIO IRQ cadence and restart. A CPU-clock boxcar reference checks
the mono output buffer. The modeled renderer takes up to 12,700 clocks
per block including a 145-write burst and shift-8 test mode, excluding SDM and USB.
Real IRQ edge timing, audio levels and game compatibility need board tests.

### Phase 7 — Volatile PRG RAM

USB games on mappers 1, 4, 19, 24, 26 and 69 reuse 8 KiB of native waveform memory at
`$6000–$7FFF`. Loading an image restores a matching battery save or clears the RAM. Re-entering the loader
after M2 stops resets mapper control but preserves RAM. Disabled reads
leave the bus undriven and disabled writes have no effect. Native page 3
and USB CNROM retain their existing behavior.

| Mapper | On handoff | RAM control |
| --- | --- | --- |
| [MMC1B](https://www.nesdev.org/wiki/MMC1) | Enabled | PRG bank bit 4 disables RAM when set |
| [MMC3](https://www.nesdev.org/wiki/MMC3) | Disabled | Odd writes in `$A000–$BFFF` use bit 7 to enable and bit 6 to write-protect |
| [VRC6](https://www.nesdev.org/wiki/VRC6) | Disabled | `$B003` bit 7 enables RAM independently of CHR mode |
| [FME-7](https://www.nesdev.org/wiki/Sunsoft_FME-7) | ROM page 0 | Command 8: bit 6 selects RAM, bit 7 enables it |
| [Namco 163](https://www.nesdev.org/wiki/INES_Mapper_019) | Read-only | `$F800`: `$4x` allows stores, bits 0–3 protect 2 KiB each |

Run `python3 tools/test_fc_prg_ram.py` after the FC build. The compiled
bus test checks boundaries, RMW, protection, loader restart, replacement
and execution from RAM during mapper updates.
Banked RAM and MMC6 protection are outside this implementation.

### Phase 8 — Flash-backed game saves

USB is normally not connected, so the cartridge loses its power with the
console. Saves therefore reach Flash while the game runs. This covers the
8 KiB of battery RAM and what a Disk System game writes to its disk.

- **What is safe**: every 0.5 seconds the firmware looks for changed pages of
  256 bytes and writes them, so a save is in Flash about a second after the
  last store. A game that changes its RAM all the time is written less often,
  up to 4 seconds apart, until the changes stop.
- **Power cuts**: whatever is not complete does not count. The cartridge then
  starts with the state of an earlier write. A state taken in the middle of a
  save by the game is replaced by the next one.
- **Capacity**: twelve games, less one for each MiB of songs above 4 MiB. The transfer of another one is refused with
  state 4 until a save is deleted.
- **Key**: the image CRC32 with mapper, mirroring and battery options.
  Transferring the same image again continues with its save.

The Flash above 4 MiB (offsets `0x400000–0xFFFFFF`) holds one region of 1 MiB
for each game. The firmware keeps a log in one half of a region:

- A group is a header page and up to 64 data pages. The header has `SAV2`, the
  key, the age of the half, the number of pages with flags for the last group
  and for disks, a hash of the data, the page numbers and a hash of itself. It
  is written after the data.
- A write ends with a flagged group. Earlier groups count only together with it.
- Each power-on, and a full half, continues in the other half. It begins with
  all pages that differ from the image. The old half counts until then.
- NOR flash has no wear levelling of its own. The log spreads the wear over
  the region: 100,000 erase cycles are about 100 GB per game.

Core 0 issues at most one Flash command per two audio blocks and never waits
for it. A page takes about 7,000 clocks. Flash cannot be read during a command, so
the audio loop of a game runs from SRAM, and USB requests wait for its end.
With USB power the firmware also writes what is left when M2 stops and before
it replaces the image.

Older firmware wrote records of 12 KiB (`SAV1`) into offsets `0x11000–0x1FFFF`
of the image slots, and only with USB power. They are still read. The first
start copies them to the new place, which counts from then on.

`python3 tools/test_fc_journal.py` runs the compiled code against a modeled
flash chip that refuses reads during a command. It cuts the power at every
stage, wraps the log, and runs the whole audio loop of five mappers.
`python3 tools/test_fc_save.py` covers the writes with USB power. Verify erase
times and power cuts on the physical board.

### Phase 9 — USB save management

Keep USB connected and switch the console off before managing saves. Backup
reads the last complete save from Flash. Restoring or deleting the mounted
game replaces its RAM or disk and rearms the loader.

Use the save section of the ROM transfer page or the CLI. Select a
battery image or a disk to identify its save without uploading it. The list
shows the eight-digit image key and latest valid revision for each game.
The CLI also accepts `--key 1234abcd` in place of the image path, and needs
`--bios` with a disk image.

```bash
python3 tools/fc_upload.py --list-saves
python3 tools/fc_upload.py game.nes --backup game.tsb
python3 tools/fc_upload.py game.nes --restore game.tsb --yes
python3 tools/fc_upload.py game.nes --delete-save --yes
```

The transfer page keeps every supported ROM and every backup in the browser
(IndexedDB, `web/common/library.js`) and offers them in menus. Nothing leaves the
browser. The CLI refuses to overwrite an existing backup file. A backup is a
16-byte little-endian header and the payload. The header contains the magic,
the image key, standard payload CRC32 and CRC32 of the first 12 bytes. Both
clients reject a mismatched key, size or checksum.

| Magic | Payload |
| --- | --- |
| `TSB1` | 8192 bytes of battery RAM |
| `TSB2` | What a game changed on its disk: 128 bytes with one bit for each of 1024 pages, least significant bit first, then the 256 bytes of each page with a set bit, in ascending order. A side has 256 pages. |

| Request | Meaning |
| --- | --- |
| Vendor IN `0x53` | Index in wValue: 0–9 older records, 10–21 regions. Returns 16 bytes containing `SAV1` (`SAVD` for a disk), revision (zero if empty), key and standard payload CRC32 (the number of changed pages for a disk). |
| Vendor IN `0x54` | Read 64 bytes of battery RAM at wValue = index × 128 + block number (0–127). |
| Vendor IN `0x57` | Read 64 bytes of a `TSB2` payload at block wValue. The index is in the high byte of wIndex. |
| EP1 OUT `TSR1` | Restore using a 64-byte command and 128 packets of 64 bytes. |
| EP1 OUT `TSR2` | Restore a disk using a 64-byte command and the `TSB2` payload. |
| EP1 OUT `TSD1` | Delete every revision of the selected key using one 64-byte command. |

Send cancel before the command. The command starts with the four-byte
magic, key, expected revision (zero for a new save), payload CRC32
(zero for deletion) and CRC32 over the first 16 bytes. All integers are
little-endian u32. Pad the rest with zeros. Use the ROM transfer status
request to check completion. The firmware rejects stale revisions. It stages
battery RAM in SRAM before writing a replacement. The pages of a disk go
straight into the unused half of the region, and the last header follows
after the CRC matches. In both cases the old save counts until the
restore is complete, also after a cancel, a USB reset or a power cut. Deletion erases
the first sector of older copies first and the newest last. This frees
the region for reuse and does not securely erase all payload bytes.

Run `python3 tools/test_fc_save_usb.py` after the firmware build. It
exercises the CLI against the compiled firmware with emulated USB and NOR.

### Native player and songs

The [song page](https://toyoshim-i.github.io/tsc/songs/) installs the music player
(`examples/fc-player`) and manages its songs. The player is no iNES image. The pages
call its mapper TSC-16. It has its own area, so games leave it and its songs alone.

| Flash offset | Contents |
| --- | --- |
| `0x040000–0x049FFF` | The player. Its first sector holds the song directory, with the number of songs at byte 8, the most it can hold at byte 10 (zero for 32) and the CRC32 of the sector at byte 12, taken with that word zero. |
| `0x04F000–0x04FFFF` | A copy of the first sector |
| `0x050000–0x23FFFF` | Sound banks and MIDI files of the songs, each from a new sector |
| `0x400000–0xFFFFFF` | More songs, from the end down, in the regions that the saves leave to them |

Byte 9 of the directory is the number of 1 MiB regions at the end of the Flash
that belong to the songs. New saves go into the first free region below them.
The larger number of the directory and its copy counts. The page sets it before
it writes a song there, and always leaves room for the save of one more game.

| Request | Meaning |
| --- | --- |
| Vendor IN `0x59` | Returns 12 bytes: `TSF1`, the options of the active image (zero is the player) and a bit for each region in use by a save. |
| Vendor IN `0x58` | Read 64 bytes at the chip offset 64 × block number, with the block number in wValue and the high byte of wIndex. Covers `0x040000–0x23FFFF` and `0x400000–0xFFFFFF`. |
| EP1 OUT `TSF1` | Write a range using a 64-byte command and the data. |

The command holds the magic, the chip offset, the length, the CRC32 of the data
and the CRC32 of these 16 bytes, as little-endian u32 padded with zeros. Offset and
length are multiples of 4 KiB. Send cancel first and use the ROM transfer status
request, as for an image. Ranges are inside `0x040000–0x23FFFF`, or in the regions
of the songs as long as no save is there. Any other range is refused.

A `TSC1` image with zero options and no payload starts the player instead of the
last game. It takes the older image slot like any image.

The page writes the files of a song before the directory, and the copy of the
directory before the directory. An interrupted change can thus not leave a song
without its data, and a damaged player gets its songs back when it is installed
again. `python3 tools/test_player_web.py` runs the code of the page against the
compiled firmware of both cartridges.

### Phase 10 — 8 KiB CHR RAM

For iNES images with byte 5 equal to zero, both upload clients set
option bit 10 and fill the 32 KiB CHR payload with zeros. Including this
option in the image CRC distinguishes the save key from a cartridge
with an all-zero CHR ROM. Existing CHR ROM transfers are unchanged.

At image activation, Core 0 sets GPIO 42–47 (B13–B18) to PIO1 with
`OUTOVER = LOW`. PIO1 retains control of the output enables, including
release on M2 loss. B10–B12 still select the eight 1 KiB banks and
GPIO 38 still controls CIRAM mirroring. The loader writes four zero
pages to the same 8 KiB window. The game can then populate the SRAM
through the PPU. Booting through the loader clears it again. Loading a
CHR ROM restores the pins needed by its staged size.

Run `python3 tools/test_fc_chr_ram.py` after building. It exercises
the compiled GPIO setup, 6502 loader, bank aliases for all five mapper
IDs, rearm, cold boot and replacement with CHR ROM. The CPU and PIO
hot paths are unchanged. On the board, verify PPU write/readback across
bank aliases and check that B13–B18 release when M2 stops.

### Phase 11 — Console sound on the stereo jack

The jack is wired to the cartridge only. During USB games the firmware
therefore emulates the console's 2A03 sound and mixes it into L and R. The
mono output keeps the expansion sound alone, because the console adds its
own.

- **Recording**: PIO2 SM2 samples every CPU write like PIO0 SM0 and adds its
  cycle number. DMA channel 6 stores both in a ring of 2,048 records inside
  `SEQ_DATA`, which USB games do not use. SM3 pushes one word per CPU cycle,
  and the transfer count of DMA channel 7 is the clock. Core 1 has no extra
  work, and register writes keep their exact spacing.
- **Rate**: Core 0 plays the records about 0.5 ms late. The number of cycles
  per sample follows the distance to the present, since console and cartridge have
  separate crystals. The sound stops when M2 stops.
- **Channels**: both pulses with sweep, triangle, noise and DMC, with
  envelopes, length counters and both frame sequences. Each channel computes
  its exact 1-CPU-cycle boxcar average and accumulates directly into the stereo
  L and R buses with constant-power panning (`aun/fc/pan.aun`). DMC fetches use
  the PRG banks at the time of rendering. On mapper 2, a sample that runs past
  `$FFFF` reads the fixed bank instead of `$8000`.
- **Level**: one volume step of a VRC6 pulse counts as 1% of the 2A03 range
  (256 at center). The 5B and Disk System wave scale from there, keeping the
  mono console output (`OUT_M`) unchanged while mixing panned stereo into L/R.
- **Stereo panning**: 8 shared pan slots (`0 = hard L`, `64 = center`,
  `128 = hard R`) cover the five 2A03 channels (slots `0..4`: Pulse 1, Pulse 2,
  Triangle, Noise, DMC) and up to three expansion channels (slots `5..7`: VRC6
  Pulse 1 / Saw / Pulse 2, Sunsoft 5B Ch A / B / C, FDS Wave on slot 6, or the
  Namco 163 channels in Phase 17).
  The default preset (`[64, 51, 77, 38, 90, 45, 64, 83]`) arranges 2A03 as
  `L 4 2 1 3 5 R` with a gentle L/C/R spread for expansion audio. Bytes 16–23
  of the upload header store each slot as `pan + 1` (`1..=129`), persisted in
  commit words `6..7` outside the image CRC so save keys do not change (`0` and
  `0xFF` fall back to default). Vendor request `0x41/0x5A` with
  `wValue = (ch << 8) | pan` (`ch < 8`, `pan <= 128`, `wLength = 0`) updates
  the running game live.
- **Reverb**: the TSC-16 reverb processes the mono sum of the panned mix and
  adds stereo wet tails independently of the pan setting. Byte 12 of the upload
  header selects off, light, medium or deep (0–3). The commit record keeps it
  outside the image CRC, so the save key does not change. The vendor request
  `0x41/0x56` with wValue 0–3 changes the running game only.

All five 2A03 channels compute exact 1-CPU-cycle boxcar averages with lazy
per-channel catch-up, two-segment pointer scanning in `peek_write`, and
`BUS_L`/`BUS_R`/`BUS_M` scratch reuse.

Games render blocks of 16 samples, half of the synth's, to halve the delay of
the sound. A block has 50,000 clocks. The reverb works on 32 samples, split
into a longer part (7,932 clocks) and a shorter one (4,577) in alternate
blocks. Its wet signal is 0.67 ms later than the dry one. Saves run only in the
blocks with the shorter part.

The budget covers every game even with stereo panning and reverb. The worst
case is VRC6 with a write burst and shift-8 beside music with 16 kHz samples:
45,324 clocks (2A03 16,584 + VRC6 12,700 + reverb 7,932 + Sigma-Delta modulator
8,108). It is 41,926 with Sunsoft 5B (9,302) and 39,388 with Disk System sound
(6,764). A save adds up to about 7,000 clocks to a block with the shorter part
of the reverb, 48,969 in total. With the reverb off (404 clocks), the worst
cases are 37,796 and 44,796 with a save. The sums exclude the rest of the loop,
such as USB polling (below 3,000).

`python3 tools/test_fc_apu.py` compares the compiled stereo renderer with a
cycle-by-cycle model in Python (bit-exact on both L and R) and verifies the
PIO capture, all five channels, exact pitch, jump recovery, reverb presets and
stereo pan persistence / live `0x5A` control. The budget uses the modeled
maxima of `render_apu` for these loads:

| Load | Clocks |
|---|---|
| Held tones of very high pitch | 14,703 |
| Music: all channels rewritten 60 times a second | 14,831 |
| The same music with 16 kHz samples through `$4011` | 16,584 |

The test also makes dense random writes, 24 in every block (17,751 clocks).
Tone, balance and real games need board tests.

### Phase 11 — Resident PRG and staged CHR

USB games use the native PCM buffer for 256 KiB of PRG, repeating smaller
images to mirror unused address bits. Native synth reset and rendering
stay disabled while games own this memory. VRC6 audio runs independently.
Bank writes select resident data immediately, including when code executes
from PRG RAM. No Flash transfer or artificial CPU stall occurs on a switch.

Core 0 stages four CHR pages at a time in cache slots 4–7. The loader
requests each new group from internal RAM and polls `$E104` for its first
page number. Core 0 publishes that number only after DMA completes.
The PPU receives every page through `$2007`. GPIO overrides mirror unused
address lines. Native CNROM retains two bank bits. Extended USB CNROM
uses up to six, while other mappers retain their register widths.

Run `python3 tools/test_fc_large.py` for maximum-size transfers, loader
execution, bank selection and bus timing.

### Phase 12 — USB MIDI and native sound transfers

Power the cartridge over USB and connect the stereo line output. With no
saved USB game, the vendor interface stays on interface 0 (EP1 OUT).
AudioControl and MIDIStreaming use interfaces 1 and 2 (EP2 OUT and IN).
Select MIDI channel 1 for a single note or channel 16 for chords.
See the [shared MIDI and SysEx implementation](pico2-eval-spec.md#shared-rp2350-midi-implementation).

With a saved USB game, normal enumeration exposes only the vendor interface.
To audition sounds without erasing the game, switch off the console, keep
USB powered, then use the WebUSB MIDI button or run
`python3 tools/fc_upload.py --midi`. The vendor request `0x41/0x55`
requires the loader to own the bus. After the status stage, Core 0 preserves
battery RAM, stops game mapping, resets the synth and reconnects USB.
A full power cycle restores the saved cartridge. A new upload immediately
blocks MIDI writes to shared PCM memory. The host can still list the MIDI
port until the next USB enumeration.

Core 0 copies 12,052 bytes of synth and reverb tables to SRAM at startup.
For native games, Core 1 captures `$5120–$512A` writes and sets BUSY.
Core 0 starts DMA channel 4 between blocks. Channel 2 remains available
for PRG. Poll `$5123` bit 7 before changing parameters or using the target.
The transfer accepts nonzero byte counts within the 24-bit Flash address
space and the selected PCM, sample, patch or sequence region. Invalid
commands clear BUSY and set `$5100` bit 7.

Run `python3 tools/test_rp2350_midi.py` after building FC and Pico 2.
The continuous bus test in `tools/test_fc_mapper.py` covers native sound
stores and BUSY polling. Verify both on hardware with audio running and
USB active.

### USB MIDI sample banks

In synth mode, select the FC MIDI output in the web app and use
[Send Bank](midi-implementation.md#rp2350-bank-transfer). EP2 IN returns
an ACK for each command. The bank occupies volatile synth SRAM and can
include up to 256 KiB of PCM. Play on channels with reserved voices.

Run `python3 tools/test_rp2350_bank.py` with Node.js and Unicorn after
building both targets. It exercises the Web MIDI sender, USB replies,
CRC failure and retry, routing, FM pairs, sampled audio and full-size PCM.

### Phase 13 — Sequence RAM and Flash playback

In native TSC mode, the game chooses the [SMF source and offset](chip-spec.md#rp2350-smf-playback).
For example, play an SMF at physical Flash offset `$060000` with A/B looping.
The example assumes the game image reserves this location.

```asm
    lda #$00
    sta $5148
    sta $5149
    lda #$06
    sta $514a
    lda #$03        ; Flash + marker loop
    sta $5131
    lda #$01        ; Play
    sta $5130
```

For RAM playback, load the SMF at any free byte offset using `$5120–$512A`
with `$5123=$83` and poll bit 7, or set `$5153=3`, write the offset to
`$5150–$5152` and stream bytes to `$5154`. Use the same offset at
`$5148–$514A` and clear bit 0 of `$5131`. Stop before replacing a live
range. The game can replace other ranges while playback continues.

Core 0 uses high-priority DMA channel 5 for 256-byte aligned Flash reads.
Two ordinary pages cover the cursor and its successor. A third slot lets
the reader change position during an in-flight fill. A separate 512-byte
cache saves the two pages starting at the page containing the cursor after
marker A. The refill routine copies matching pages from SRAM without
issuing DMA. The decoder uses the same read path after every jump.
A missing page yields to audio rendering. Before programming Flash, the
firmware drains any outstanding channel 5 read.

Run `python3 tools/test_rp2350_seq.py` after building FC and Pico 2.
The test delays DMA, evicts both loop pages and checks the note timing
and DMA addresses across repeated jumps. See the [USB MIDI test tool](pico2-eval-spec.md#testing-smf-playback).

### Phase 14 — FME-7 and Sunsoft 5B (mapper 69)

The [FME-7](https://www.nesdev.org/wiki/Sunsoft_FME-7) takes a command
number at `$8000–$9FFF` and its parameter at `$A000–$BFFF`. It uses the same
resident PRG layout as mapper 4, so five bank bits count.

- PRG commands 8–11 take effect on the next read. `$6000` shows a ROM page,
  the RAM or nothing. The last page stays at `$E000`.
- CHR banks (0–7) and mirroring (12) use the next three CPU reads, as on
  mapper 4.
- **IRQ**: PIO2 SM1 holds the 16-bit counter and decrements it on each M2
  rise. The step from 0 to `$FFFF` pulls GPIO26 low if the IRQ is enabled,
  and the counter runs on. Command 13 starts, stops and acknowledges in the
  cycle of its write. Commands 14 and 15 replace one byte of the counter
  over the next three CPU reads, correcting for the steps in between. An IRQ
  that falls into those three cycles still follows the old value.

The [5B](https://www.nesdev.org/wiki/Sunsoft_5B_audio) adds a YM2149F.
`$C000` selects a register and `$E000` writes it, through the same FIFO as
VRC6 audio. Core 0 averages tone and noise over each 48 kHz sample and
reads the envelope once per sample.

- **Levels**: 1.5 dB per envelope step and 3 dB per volume step. A full
  channel is 1.96 times a full VRC6 pulse, the ratio in
  [NSFPlay](https://github.com/bbbradsmith/nsfplay). This only sets the ratio
  between expansion chips. The balance with the console on the mono output
  depends on the analog mixer.
- Channels add linearly. The nonlinear amplifier of the original board is not
  emulated.

`python3 tools/test_fc_fme7.py` checks every bank command, bus timing, and the
IRQ counter against a cycle model. `python3 tools/test_fc_ssg.py` checks the
channel-major 48 kHz boxcar renderer and exact pitch against its reference
model. They must match exactly. The modeled renderer takes up to 9,302
clocks per block with every period at zero.

### Phase 15 — Famicom Disk System (mapper 20)

The cartridge acts as the RAM adapter and the drive. Mapper number 20 is the
one that iNES reserves for the Disk System. The user supplies the BIOS. It is
not part of the firmware, and the web page keeps it in the browser only.

The USB image is the 8 KiB BIOS and then 64 KiB for each of up to four sides
(65,500 bytes and padding). The options word is `20 | sides << 18 | 1 << 24`.
Without a side the drive is empty and the BIOS waits for a disk.

```bash
python3 tools/fc_upload.py --bios BIOS.rom            # empty drive
python3 tools/fc_upload.py --bios BIOS.rom IMAGE.fds
```

The dump may also be wrapped in an iNES file of about 41 KB. The tools recognize
it by the CPU vectors and take the last 8 KiB of PRG.

- **Memory**: 32 KiB of RAM at `$6000–$DFFF`, the BIOS at `$E000` and 8 KiB
  of CHR RAM. The sides stay in the 256 KiB PCM memory.
- **Timer** (`$4020–$4022`): the first IRQ comes one cycle after the reload
  count has passed, repeats follow every reload + 1 cycles. A step of the
  disk transfer can delay the pin by a few cycles without shifting the
  repeats.
- **Transfer** (`$4024`, `$4025`, `$4030–$4032`): one byte every 149 CPU
  cycles. The motor needs 50,000 cycles to the first byte. The image has no
  gaps or checksums, so the drive model makes them up. In a gap the head
  waits for bit 6 of `$4025`. Checksums always read as correct.
- **Stores to the disk** change the copy in SRAM. The changed pages go to Flash
  like battery RAM (Phase 8). The image itself stays as it was transferred.

- **Side changes** need no action by the player. While the motor starts, Core 0
  reads the 10-byte disk ID that the BIOS is about to check and brings the
  matching side under the head. The BIOS keeps the address of the ID at
  `$0000`, so Core 1 notes the stores there. `$FF` in the ID matches any
  value, and the present side wins if it matches. An ID in the console's own
  RAM cannot be read.
- **Prompts** for another side wait until the player has changed the disk.
  More than 20 reads of `$4032` with the motor off take the disk out for
  1.3 seconds and then insert the next side. The disk ID can still select
  another one. The next change comes 3.3 seconds later at the earliest.
  Images with one side are never taken out. A restart inserts the first side.

Core 1 counts CPU cycles by its loop iterations. It answers a read first and
then does one short step of the pending work, so that no iteration takes
longer than a cycle. A store only fills in the register, and the next read
starts its effect.

**Sound** (`$4040–$4092`): one 64-step wavetable channel with a modulator, as
described on the [NESdev wiki](https://www.nesdev.org/wiki/FDS_audio). Stores
go through the same FIFO as VRC6 audio, and Core 0 averages the wave over each
48 kHz sample. The envelopes advance once per audio block (0.33 ms).

- **Level**: a full channel is 2.4 times a full VRC6 pulse, the ratio in
  NSFPlay. As with the 5B, the balance with the console on the mono output
  depends on the analog mixer.
- A one-pole low-pass filter at 2 kHz stands for the filter of the RAM adapter.
- An envelope step takes 8 × (speed + 1) × `$408A` cycles, as in NSFPlay and
  Mesen. The wiki has `$408A` + 1.
- Wave memory and the gains at `$4090` and `$4092` read back up to one audio
  block (0.33 ms) late. The other addresses from `$4034` to `$4097` return the
  open bus value.

`python3 tools/test_fc_fds.py` runs a made-up disk and BIOS. It checks memory,
timer periods, reading and writing blocks, the empty drive, side changes and a restart, and
replays mixed disk, timer, sound and memory traffic at bus speed, as well as
register reads right after the motor starts or stops.
`python3 tools/test_fc_wave.py` checks the 48 kHz boxcar renderer and exact
pitch against its reference model. They must match exactly. The modeled
renderer takes up to 6,764 clocks per block with maximum modulator rate.

### Phase 16 — Keeping the console RAM (NROM and CNROM)

Some games without a battery let the player continue after RESET, as long as
the power stays on. The cartridge can save the 2 KiB of RAM in the console and
put them back at the next power-on. The game then sees what looks like a RESET.
It does not help games that clear their RAM on RESET.

- **Choice**: per image, with `--keep-ram` or the option on the transfer page.
  It sets the battery flag of mapper 3, so the save has its own key. The page
  remembers the choice for each ROM in the browser.
- **Saving**: every store to `$0000–$1FFF` is visible on the cartridge bus. The
  save follows Phase 8, up to 4 seconds late for a game that is running. Each
  save is a copy of one moment, taken within a few CPU cycles.
- **Restoring**: after the loader, code at `$6110` writes all 2 KiB and enters
  the game through its reset vector. This also happens after RESET, as the
  loader itself changes some RAM. The first start gets zeros.
- **Starting over**: hold SELECT on controller I at power-on or RESET. This
  clears the RAM and then the save. It is the way out of a bad state.
- `$6000–$7FFF` reads the loader page in this mode, not the open bus.

`python3 tools/test_fc_keep_ram.py` runs the loader and a small game on a 6502
over the compiled bus loop, through power cuts, RESET and SELECT. On a real
Famicom, a commercial CNROM game kept its high score through a power cycle.

### Phase 17 — Namco 163 (mapper 19)

The [Namco 163](https://www.nesdev.org/wiki/INES_Mapper_019) has eight 1 KiB
CHR banks, three 8 KiB PRG banks, a 15-bit IRQ counter and 128 bytes of RAM
that hold both the waves and the sound registers.

- **Banks**: PRG takes effect on the next read, CHR and nametables within three
  reads. A store to `$E800` can change what all eight CHR banks mean, so they
  are set again one after another over about 40 reads.
- **Nametables** select one of the two console pages by bit 0. The console's
  video RAM always answers `$2000–$3FFF` on this board, so games that show CHR
  ROM there do not display correctly.
- **CHR banks `$E0–$FF`** select the console's video RAM on the original board,
  unless `$E800` disables that. Here they select 2 KiB of the cartridge's CHR
  RAM, apart from the nametables.
- **IRQ**: Core 1 counts CPU cycles by its loop iterations. The counter stops at
  `$7FFF` and pulls the line low. Bank work in progress can delay the line,
  by about 40 cycles after a store to `$E800`.
- **Chip RAM**: the CPU reads back what it wrote. The phases that the chip
  advances by itself are not visible there. Saving this RAM is not supported.

**Sound**: Core 0 keeps its own copy of the chip RAM, fed through the same FIFO
as VRC6 audio. One channel is updated every 15 CPU cycles, as on the chip. The
output is the sum of the enabled channels averaged over each 48 kHz sample, so
the switching noise of the original is absent.

- **Level**: 12 dB above a 2A03 pulse for a single full channel, the middle of
  NES 2.0 submapper 3 (11 to 13 dB). Submappers 0 and 2 play the same. The tools
  reject 4 and 5, which are louder.
- **Panning**: channels 8, 5 and 2 use slot 6, channels 7, 4 and 1 slot 5,
  and channels 6 and 3 slot 7.

`python3 tools/test_fc_n163.py` checks banks, RAM protection, the IRQ, replays at
bus speed, and the renderer against a model of the chip. A commercial game
runs with sound on a real Famicom.
