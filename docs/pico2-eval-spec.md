# Raspberry Pi Pico 2 (RP2350A) USB-MIDI Evaluation Board Specification

This document specifies the **Raspberry Pi Pico 2 evaluation board firmware and minimal external analog output circuit** (`aun/pico2_eval.aun` + `aun/pico2/usb_midi.aun`), enabling real-time hardware listening and register/waveform evaluation over USB without a Famicom or MSX host.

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

The Pico 2 enumerates as a standard **class-compliant USB-MIDI 1.0 device** (`TSC-16 Eval`, VID `0x16C0`, PID `0x1616`, driverless on macOS, Windows, and Linux) using Full-Speed Bulk OUT Endpoint 1 (64-byte packets).

### Out-of-the-Box Test Patch
On boot, `load_builtin_test_patch()` automatically loads a 1,024-sample 16-bit sine wave (Sample 0) and a clean playable Patch 0 with light reverb, ready to play on channel 1 or 16 from a USB host.

### Shared RP2350 MIDI implementation

The Pico 2, FC, and MSX firmware all share `aun/synth/midi.aun` (and `aun/rp2350/bnk.aun` for SysEx bank transfer). As on FM-1, channels
1–8 each start with one voice, 9–15 have none, and channel 16 has eight.
A new note uses a free slot or steals the oldest held slot in that channel.
[GS Voice Reserve](midi-implementation.md#gs-voice-reserve) changes this
allocation. A valid checksum is required. A USB reset releases held notes.

| Message | Action |
| --- | --- |
| Note On / Off | MIDI pitch, velocity, key on or off. Zero velocity releases the note. |
| Program Change | Select a patch slot (clamped to 0–63) for subsequent notes. |
| Pitch Bend | 14-bit wheel, default ±2 semitones. RPN 0 sets semitones and cents. NRPN cancels RPN selection. |
| CC 7, 11 | Volume = floor(velocity × volume × expression / 127²), including held notes. |
| CC 1, 10, 74, 76, 91 | Modulation, pan, cutoff, vibrato rate and reverb send. |
| CC 120, 123 | Key off all held notes on this channel. |

Use [Send Bank](midi-implementation.md#rp2350-bank-transfer) to load
patches, samples, voice reserves and reverb into SRAM. Program Change
selects slots in the uploaded bank. FM-1 factory/user bank selection is
unavailable. The raw SysEx commands below also support individual writes.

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
Streams raw bytes directly into PCM (`0`), Sample Table (`1`), Patch Table (`2`), or Sequencer (`3`) in groups of up to seven bytes per mask. The per-block event budget limits packed PCM to about 63 kB/s before protocol overhead.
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

Reuses `aun/synth/*` and `aun/rp2350/*` identically with the Famicom/MSX builds:
- **Core 0** (`ScratchX` `r9`, interrupts disabled, 0-wait SRAM): decodes the 256-entry USB event queue with a per-block budget (80 units: up to eight Note-On/CC/PB events plus eight Note-Off/PC events, or up to 80 SysEx packets) → `rp2350::seq::seq_step` → `synth::core::chip_render_block` → `rp2350::sdm::sdm_submit_block` (PWM1/2 DMA).
- **Core 1** (`ScratchY` `r9`, XIP cached): polls RP2350 `USBCTRL_REGS` / `DPSRAM` (EP0 control + EP1 Bulk OUT for USB-MIDI and IN for ACKs) → pushes whole four-byte events into SPSC ring with backpressure.

### Build & Flash
```bash
third_party/aun/target/release/aun build --release aun/pico2_eval.aun -o target/aun-pico2-eval
```
Drag and drop `target/aun-pico2-eval/pico2_eval.uf2` onto the Pico 2 `RP2350` BOOTSEL drive.

| Metric | Measured (`pico2_eval.uf2`) | Notes |
| --- | ---: | --- |
| Zero-wait SRAM runtime code (`SramCode`) | **46,856 B (45.8 KiB)** | Core 0 synth + ΣΔ + SMF seq (0 XIP execution; Core 1 USB loop runs from XIP cache to avoid SRAM bank contention) |
| SRAM data (`SramData`) | **376,330 B (367.5 KiB)** | No 72 KiB PRG cache → **~96.8 KiB free** in main 512 KiB SRAM |
| XIP Flash image | **65,941 B (64.4 KiB)** | Includes USB descriptors + Core 1 USB loop + 12 KiB LUTs |
| Proven max hardware stack | **476 B** | Static proof |

After building both targets, run `python3 tools/test_rp2350_midi.py`.
It checks the compiled EP1 receive path, audio from the Core 0 queue and
absence of XIP data reads during the test render. On hardware, check USB
enumeration, line output and sustained playback during SysEx traffic.

### Testing SMF playback

Select a Pico 2 or FC synth MIDI port. Load a bank first if needed.
[Playback](chip-spec.md#rp2350-smf-playback) uses the same patches and
voice reservations as a MIDI keyboard. Use a format 0 file with PPQN timing.
The tool sends SysEx with `mido` and `python-rtmidi`. Replace `PORT` with
the output name. Use `--syx test.syx` in place of `--port PORT` to create
a SysEx file without those packages.

```sh
python3 tools/seq_midi.py --ram song.mid --offset 0x100 --loop --port PORT
python3 tools/seq_midi.py --command pause --port PORT
python3 tools/seq_midi.py --command play --port PORT
python3 tools/seq_midi.py --command fade --port PORT
python3 tools/seq_midi.py --flash 0x60000 --loop --port PORT
python3 tools/seq_midi.py --command stop --port PORT
```

The RAM command stops playback before uploading. The Flash command only
selects an existing image offset. Neither command writes Flash. Raw SysEx
has no per-message ACK. Use the FC status register to check playback on a
cartridge or listen to the line output.
