# Raspberry Pi Pico 2 (RP2350A) USB-MIDI Evaluation Board Specification

This document specifies the **Raspberry Pi Pico 2 evaluation board firmware and minimal external analog output circuit** (`synth-aun/pico2_eval.aun` + `synth-aun/pico2_usb_midi.aun`), enabling real-time hardware listening and register/waveform evaluation over USB without a Famicom or MSX host.

For the host-independent sound synthesis core (Sound Block registers `+$000..=+$1FF`, Sample/Patch formats, FM, TPT SVF, 5-stage EG, LFO, and 24 kHz FDN reverb), see **[chip-spec.md](chip-spec.md)**.

---

## 1. Hardware Setup (Breadboard-Friendly)

- **Board**: Standard Raspberry Pi Pico 2 (RP2350A, 12 MHz crystal, 520 KiB SRAM, USB micro-B).
- **Clocks**: `CLK_SYS = 150 MHz` (`PLL_SYS`), `CLK_USB = 48 MHz` (`PLL_USB`).
- **Audio Output**: 48 kHz internal synthesis oversampled ×25 to **1.2 MHz** 2nd-order noise-shaping Sigma-Delta PWM (`L = 125`, `TOP = 124`, active duty `1..=123`).

### Pico 2 Pinout

| Pico 2 Pin | GPIO | Function | Connection |
| --- | --- | --- | --- |
| Pin 4 | `GPIO 2` | `PWM1 A` (Left `L`) | 2nd-order RC LPF → 3.5 mm stereo jack Tip |
| Pin 5 | `GPIO 3` | `PWM1 B` (Right `R`) | 2nd-order RC LPF → 3.5 mm stereo jack Ring |
| Pin 6 | `GPIO 4` | `PWM2 A` (Mono `M`) | Optional 2nd-order RC LPF → mono test output |
| Pin 3 / 8 | `GND` | Ground | Audio jack Sleeve & LPF ground |
| On-board | `GPIO 25` | Status LED | Lit once USB-MIDI enumerates with host |

### Minimal 2nd-Order RC Low-Pass Filter (Per Channel)

```text
GPIO (1.2 MHz ΣΔ PWM) ──[150 Ω]──┬──[220 Ω]──┬──|| 10 µF ──> Line Out
                                 │           │
                               ═╧═ 12 nF   ═╧═ 6.8 nF
                                 │           │
                                GND         GND
```
- −3 dB ≈ 39 kHz, ≤ 1 dB droop at 20 kHz, ≈ −45 dB at the 1.2 MHz carrier, ≈ 400 Ω output impedance (same constants as [msx-cartridge-spec.md §1.3](msx-cartridge-spec.md)). The two stages are deliberately impedance-mismatched: equal `1 kΩ + 4.7 nF` × 2 stages would load each other down to a ≈ 12.7 kHz −3 dB point.
- Line level only. 32 Ω headphones are not supported.

---

## 2. USB-MIDI 1.0 & SysEx Burst Protocol

The Pico 2 enumerates as a standard **class-compliant USB-MIDI 1.0 device** (`TSC-16 Eval`, VID `0x16C0`, PID `0x1616`, driverless on macOS, Windows, and Linux) using Full-Speed Bulk OUT Endpoint 1 (64-byte packets, ~800 KB/s effective throughput).

### Out-of-the-Box Test Patch
On boot, `load_builtin_test_patch()` automatically loads a 1,024-sample 16-bit sine wave (Sample 0) and a clean playable Patch 0 with light reverb, so connecting any DAW or MIDI keyboard immediately produces sound on channels 1–16.

### Standard MIDI Channel Mapping (16-ch, Matching `crates/tsc-vst`)

| MIDI Message | TSC-16 Sound Register Action (`VOICE[ch]` at `$100 + ch * 16`) |
| --- | --- |
| Note On (`9n kk vv`, `vv > 0`) | `PITCH = kk << 8`, `VOLUME = vv`, `KEY = 0x80` |
| Note Off (`8n kk vv` or `9n kk 00`) | `KEY = 0x00` (if matching active note) |
| Program Change (`Cn pp`) | `PATCH = clamp(pp, 0, 63)` |
| Pitch Bend (`En ll hh`) | `BEND = ((ll \| hh<<7) - 8192) >> 4` (±2 semitones) |
| CC 1 (Mod Wheel) | `LFO_AMP = val` |
| CC 7 (Channel Volume) | `VOLUME = val` |
| CC 10 (Pan) | `PAN = val - 64` (−64..+63) |
| CC 74 (Brightness / Cutoff) | `FILTER_OFS = val - 64` |
| CC 91 (Reverb Send) | `SEND = val` |
| CC 123 (All Notes Off) | `KEY = 0x00` |

### SysEx Burst & High-Speed Memory Upload (`F0 7D <cmd> ... F7`)

Uses Non-Commercial Manufacturer ID `0x7D`. All payload bytes are 7-bit (`0x00..=0x7F`).

#### Cmd `0x01`: Burst Register Writes
Writes an arbitrary sequence of Sound Block registers (`$000..=$1FF`) in a single SysEx burst:
```text
F0 7D 01  [off_lo7, off_hi7, val_lo4, val_hi4] * N  F7
```
- `offset = off_lo7 | ((off_hi7 & 0x03) << 7)` (`0x000..=0x1FF`)
- `value  = (val_lo4 & 0x0F) | ((val_hi4 & 0x0F) << 4)` (`0x00..=0xFF`)

#### Cmd `0x02`: 7→8-bit Packed Bulk Memory Upload (`DATA` Port)
Streams raw bytes directly into PCM (`0`), Sample Table (`1`), Patch Table (`2`), or Sequencer (`3`) at up to ~700 KB/s (256 KiB PCM transfers in ~0.4 s):
```text
F0 7D 02  <target: 0..3>  <addr0> <addr1> <addr2> <addr3>  [msb_mask, d0, d1, d2, d3, d4, d5, d6] * M  F7
```
- `addr = addr0 | (addr1 << 7) | (addr2 << 14) | (addr3 << 21)` (24-bit start offset)
- Each 8-byte group unpacks to 7 raw bytes: `byte[k] = d[k] | (((msb_mask >> k) & 1) << 7)` for `k = 0..6`.

#### Cmd `0x03`: System Control
```text
F0 7D 03 00 F7   # Chip reset
F0 7D 03 01 F7   # Chip reset + reload built-in test sine patch
```

---

## 3. Dual-Core Aun Firmware & Measured Footprint

Reuses `tables.aun`, `math.aun`, `core.aun`, `rp2350b_hw.aun`, and `rp2350b_sdm.aun` identically with the Famicom/MSX builds:
- **Core 0** (`ScratchX` `r9`, interrupts disabled, 0-wait SRAM): drains 1,024-entry lock-free SPSC ring → `core::chip_render_block` → `rp2350b_sdm::sdm_submit_block` (PWM1/2 DMA).
- **Core 1** (`ScratchY` `r9`, 0-wait SRAM): polls RP2350 `USBCTRL_REGS` / `DPSRAM` (EP0 control + EP1 Bulk OUT USB-MIDI) → decodes MIDI & SysEx → pushes register writes into SPSC ring with backpressure.

### Build & Flash
```bash
third_party/aun/target/release/aun build --release synth-aun/pico2_eval.aun -o target/aun-pico2-eval
```
Drag and drop `target/aun-pico2-eval/pico2_eval.uf2` onto the Pico 2 `RP2350` BOOTSEL drive.

| Metric | Measured (`pico2_eval.uf2`) | Notes |
| --- | ---: | --- |
| Zero-wait SRAM runtime code (`SramCode`) | **30,764 B (30.0 KiB)** | Core 0 synth + ΣΔ + Core 1 USB-MIDI + SysEx |
| SRAM data (`SramData`) | **347,568 B (339.4 KiB)** | No 72 KiB PRG cache → **~130.5 KiB free** in main 512 KiB SRAM |
| XIP Flash image | **50,480 B (49.3 KiB)** | Includes USB descriptors + 12 KiB LUTs |
| Proven max hardware stack | **220 B** | Static proof |

> **Pending upstream dual-core boot support**: [toyoshim-i/aun#271](https://github.com/toyoshim-i/aun/issues/271) (`IrInst::AddrFn` & `sev`/`wfe`) is required for `launch_core1()` to jump into `core1_trampoline` on real hardware.
