# Cartridge Expansion Sound Chip Specification

## Overview & Assumptions

This document specifies the cartridge expansion sound chip architecture, register map, data formats, and bit-exact integer DSP synthesis pipeline.

- **Hardware**: RP2350B (A4 stepping), external QSPI Flash, 12 MHz crystal, 150 MHz system clock (rated)
- **Hosts**: Famicom (CHR-RAM configuration), MSX. Bus signals mapped contiguously on GPIO 0–31.
- **Audio Output**: 48 kHz internal synthesis. PWM-based ΣΔ modulation (L=125, ×25 oversampling, 2nd-order noise shaping) producing 3 channels: L, R, and Mono.
- **Core Assignment**: Core 0 = synthesis and ΣΔ modulation (no interrupts). Core 1 = host I/O, sequencer, and DMA management. No XIP during execution.
- **SRAM Layout**: Bank cache 72 KB (8 KB × 8 pages + 1 spare), PCM buffer 256 KB, Sequencer 32 KB, Lookup tables ~10 KB.
- **Synthesis**: 16 voices (channels). Each voice has 1 PCM oscillator (with optional FM modulation from voice `n-1`), TPT SVF filter, 3× 5-stage Time/Level EGs + 8 modulation slots, 1× LFO, and a shared mono-in / stereo-out 24 kHz FDN reverb.

### Note: CHR Handling (Famicom)

CHR is an external 8 KB SRAM (CHR-RAM) with no CHR bank switching. Pattern data resides in PRG ROM banks and is uploaded by the host via `$2007` (typically with rendering disabled over a few frames).

| Transfer | Bytes | Simple Loop (14 cyc/byte) | 16× Unrolled (~8.3 cyc/byte) |
| --- | ---: | ---: | ---: |
| 1 Nametable (+ attributes) | 1,024 | 8.0 ms | 4.8 ms |
| 2 Nametables | 2,048 | 16.0 ms | 9.5 ms |
| Full CHR | 8,192 | 64.1 ms (~3.9 frames) | 38.0 ms (~2.3 frames) |
| Full CHR + 2 Nametables | 10,240 | 80.1 ms (~4.8 frames) | 47.6 ms (~2.9 frames) |

- NTSC, CPU 1.789773 MHz, ~16.64 ms/frame. Unrolled transfers align source data to page boundaries.
- Active-display VBlank budget is ~200 bytes/frame (~12 tiles).

### Note: Boot Sequence (Famicom)

Because the Famicom reads the reset vector immediately after power-on, boot is split into two stages in case full ROM loading from flash does not finish in time:

1. Immediately after power-on, start PIO + DMA serving a minimal fixed page (`$E000–$FFFF`) containing vectors and a spin loop waiting for `STATUS.READY`.
2. In parallel, load the ROM image from QSPI flash into SRAM.
3. Swap the fixed page to the real ROM image and assert `STATUS.READY`.
4. The host exits the spin loop and proceeds to normal reset execution (the spin loop lives at the same address in both images).

MSX boots from internal BIOS ROM before scanning slots, so this two-stage boot is unnecessary on MSX.

---

## Constants

Pitch is determined by each sample's reference rate (`RATE`); output sample rate `fs` is encapsulated internally (though fixed to 48 kHz for bit-exact software/hardware matching).

| Name | Value | Notes |
| --- | --- | --- |
| `fs` | 48,000 Hz | Internal synthesis rate (fixed for bit-exactness) |
| System clock | 150 MHz | 12 MHz × 125 ÷ 5 ÷ 2 |
| ΣΔ rate | 1.2 MHz | `fs × 25` |
| PWM levels | 125 (active 1–123) | `TOP = 124` |
| Block size | 32 samples (~0.667 ms) | 1.5 kHz control rate (EG, LFO, filter/gain updates) |
| Voices | 16 | Channels 0–15 |
| `L0` (standard cycle) | 1,024 samples | 1-cycle waveform length for FM |
| `k` (max FM depth) | ±4 cycles | OPN-equivalent: `int16_y × 4 × L0 / 32768` sample phase shift |
| Pitch value | 16-bit (`u16`) | High 8 bits = MIDI note, low 8 bits = 1/256 semitone. Note 69 = A4 (`17664`). |
| Phase | Integer + 32-bit fractional | Q32.32, 4-point Catmull-Rom interpolation |
| PCM SRAM | 256 KB | 18-bit byte offset. 16-bit samples must be even-aligned. |

Playback phase increment:

```text
inc = (R_sample / fs) * 2^((p - 17664) / 3072)
```

At `p = 69 * 256 = 17664` (A4), `inc = R_sample / fs` exactly. A 1-cycle FM waveform (`L0 = 1024`) with `RATE = 450,560 Hz` (`440 * 1024`) plays at 440 Hz on A4.

---

## Address Map & Registers

I/O registers are split into two blocks — **System** (bank switching) and **Sound** — defined by offsets from their respective base addresses. On Famicom, System base is `$5000` and Sound base is `$5100`. Software/VST implementations address the Sound block directly (`+$000..=+$1FF`).

- Reads have **no side effects**.
- Multi-byte registers are **little-endian** and latch when the highest-addressed byte is written (except `XFER_SRC`, `XFER_DST`, and `XFER_LEN`, which take effect when `XFER_CTRL` starts a transfer).
- Out-of-range writes to Sound block synthesis registers (e.g., `VOLUME > 127`, `REV_TIME > 127`, `PATCH > 63`) are **clamped** to their valid range rather than raising an error.

### CPU Address Space (Famicom)

| Range | Mapping |
| --- | --- |
| `$0000–$4FFF` | Unmapped (internal RAM, PPU, APU/IO) |
| `$5000–$5FFF` | I/O registers (only writable range; writes to `$6000–$FFFF` are ignored) |
| `$6000–$7FFF` | Switchable ROM page (page 3) |
| `$8000–$DFFF` | Switchable ROM pages (pages 4–6) |
| `$E000–$FFFF` | Fixed ROM page (vectors, common routines) |

### System Block (Famicom: `$5000`)

| Offset | R/W | Name | Description |
| --- | --- | --- | --- |
| `+$00` | R | `STATUS` | bit0 `READY`, bit1 `BANK_BUSY`, bit7 `ERROR` |
| `+$01` | R | `ERRCODE` | Last error code (TBD) |
| `+$10` | W | `BANK_LO` | Bank number low 8 bits |
| `+$11` | R/W | `BANK_HI` | W: bit7=1 + upper 7 bits to issue; R: bit7=`BUSY` |
| `+$12` | W | `BANK_PAGE` | Target page number (3–6) |

### Sound Block (Famicom: `$5100`)

| Offset | R/W | Name | Description |
| --- | --- | --- | --- |
| `+$000` | R | `SND_STATUS` | bit0 `XFER_BUSY`, bit1 `SEQ_PLAYING`, bit7 `ERROR` (cleared on next sound block write) |
| `+$001` | R | `SND_ERRCODE` | Last error code (TBD) |
| `+$020–$022` | W | `XFER_SRC` | Flash physical address (24-bit, byte units) |
| `+$023` | R/W | `XFER_CTRL` | W: bit7=1 start, bit0–2 target (0 PCM, 1 Sample Table, 2 Patch, 3 Seq); R: bit7=`BUSY` |
| `+$024–$027` | W | `XFER_LEN` | Transfer length in bytes (4-byte register area reserved, effective 24-bit) |
| `+$028–$02A` | W | `XFER_DST` | Byte offset within target region (PCM uses lower 18 bits for 256 KB) |
| `+$030` | W | `SEQ_CMD` | 0 Stop, 1 Play, 2 Fadeout, 3 Pause |
| `+$031` | W | `SEQ_SONG` | Song number |
| `+$032` | W | `SFX_CTRL` | bit0–1 group (0–3), bit7 allow round-robin overwrite when full |
| `+$033` | W | `SFX_VOLPAN` | bit4–7 vol (0=mute, 1–15 = −42..0 dB, 3 dB steps), bit0–3 signed pan (−7..+7, −8 treated as −7) |
| `+$034` | W | `SFX_NUM` | Sample index (write triggers raw one-shot SFX at `RATE`; sample 255 ignored) |
| `+$036–$03D` | W | `SFX_GROUP[4]` | 16-bit voice masks for SFX groups 0–3 |
| `+$040` | W | `MASTER_VOL` | Master volume (0–127, init 127) |
| `+$041` | W | `REV_LEVEL` | Reverb wet return (0–127, init 0) |
| `+$042` | W | `REV_TIME` | Reverb RT60 (0–127, init 0) |
| `+$043` | W | `REV_DAMP` | Reverb HF damping (0–127, init 0) |
| `+$044` | W | `REV_PREDLY` | Reverb pre-delay in ms (0–100, init 0) |
| `+$050–$052` | W | `DATA_ADDR` | 24-bit byte offset in target region (latches on `+$052`) |
| `+$053` | W | `DATA_TGT` | Target region (0 PCM, 1 Sample Table, 2 Patch, 3 Seq) |
| `+$054` | W | `DATA` | Writes 1 byte to `DATA_TGT[DATA_ADDR]` and increments `DATA_ADDR` by 1 |
| `+$100–$1FF` | R/W | `VOICE[16]` | Direct voice control (16 bytes × 16 voices) |

### Direct Voice Control (`+$100 + n * 16`)

| Offset | Name | Description |
| --- | --- | --- |
| `+0` | `KEY` | Event on write: bit7=1 key-on, bit7=0 key-off (bits 0–6 ignored) |
| `+1` | `PATCH` | Patch index (0–63) |
| `+2..+3` | `PITCH` | 16-bit pitch (`u16` LE, latches on `+3`) |
| `+4` | `VOLUME` | Voice volume (0–127, init 127) |
| `+5` | `PAN` | Signed pan (−64..+63, init 0) |
| `+6` | `FILTER_OFS` | Signed cutoff offset (−64..+63, 1/4 semitone per step) |
| `+7` | `SEND` | Reverb send (0–127, init 127) |
| `+8..+9` | `BEND` | Signed pitch bend (`i16` LE, 1/256 semitone, latches on `+9`) |
| `+10` | `LFO_AMP` | Signed LFO amplitude offset (`i8`, ×258) |
| `+11` | `LFO_RATE` | Signed LFO rate offset (`i8`, 12 steps = 1 octave) |
| `+12` | `LINK` | bit0=1: voice `n-1` modulates voice `n` (ignored on voice 0) |
| `+13..+15` | Reserved | Always reads 0 |

### FM Linking & SFX Rules

- **FM Linking**: When voice `n` has `LINK.bit0 = 1`, voice `n-1` becomes its phase modulator and is excluded from the output mix. Chains (`n-2 → n-1 → n`) are supported. Key-on on a carrier recursively keys on all chained modulators from lowest index up; key-off, pitch, and voice release remain independent per voice.
- **SFX**: Selects an inactive voice from `SFX_GROUP[group]`, or overwrites via per-group round-robin if `SFX_CTRL.bit7 = 1`. Initializes the chosen voice for raw one-shot playback: loop/ping-pong flags cleared, `FILTER_MODE = 0`, no EG, LFO off, `SEND = 0`, `LINK = 0`, `LEVEL = 0`, `PITCH = A4 (17664)`, `BEND = 0`. Sample 255 (noise) is ignored.

---

## Data Formats

### Sample Table (16 bytes × 256 = 4 KB)

| Offset | Size | Name | Description |
| --- | --- | --- | --- |
| 0 | 4 | `START` | PCM byte offset (lower 18 bits) |
| 4 | 4 | `LOOP_START` | PCM byte offset (lower 18 bits) |
| 8 | 4 | `LOOP_END` | Exclusive PCM byte offset (lower 18 bits) |
| 12 | 3 | `RATE` | Reference playback rate at A4 (Hz, 24-bit; 0 = invalid) |
| 15 | 1 | `FLAGS` | bit0 Loop, bit1 Ping-Pong, bit2 16-bit |

- Sample **255** is reserved for the built-in 32-bit Marsaglia xorshift noise generator (`x ^= x << 13; x ^= x >> 17; x ^= x << 5; sample = (int16_t)(x >> 16)`), seeded per voice at boot with `0x12345678 ^ (n * 0x9E3779B9)` and treated as `RATE = 48,000 Hz`.

### Patch Data (65 bytes × 64 = 4,160 bytes)

| Offset | Size | Name | Description |
| --- | --- | --- | --- |
| 0 | 1 | `SAMPLE` | Sample index (0–254, 255 = noise) |
| 1 | 1 | `LEVEL` | Attenuation (0–127, 32 units = 1/8 octave ≈ 0.75 dB, OPM TL-style) |
| 2 | 2 | `FILTER_CUTOFF` | Base cutoff in pitch units (`u16` LE) |
| 4 | 1 | `FILTER_MODE` | 0 Through, 1 LP, 2 BP, 3 HP, 4 Notch |
| 5 | 1 | `FILTER_KEYTRACK` | Signed (`64 = 100%`, reference note 60) |
| 6 | 1 | `FILTER_RESO` | 0–127 (`Q = 0.5..20` logarithmic) |
| 7 | 1 | `PAN` | Signed (−64..+63) |
| 8 | 1 | `SEND` | Reverb send (0–127) |
| 9 | 1 | `PORTA_TIME` | EG time code (0 = off) |
| 10 | 1 | `PORTA_MODE` | bit0=1 legato only, bit0=0 always |
| 11 | 5 | `LFO` | `[MODE, RATE, AMP, PITCH_DEPTH, AMP_DEPTH]` |
| 16 | 33 | `EG[3]` | 3× 11-byte 5-stage Time/Level EG (`TIME[5]`, `LEVEL[5]`, `KS`) |
| 49 | 16 | `SLOT[8]` | 8× 2-byte slots (`b0: eg<<6 \| dest`, `b1: depth i8`) |

#### Modulation Slot Destinations

| ID | Destination | Full Scale |
| --- | --- | --- |
| 0 | None | — |
| 1 | Volume (or FM depth on modulator) | 96 dB (4096 att units) |
| 2 | Pitch | ±4,800 cents (±12,288 units) |
| 3 | Filter Cutoff | ±9,600 cents (±24,576 units) |
| 4 | Filter Resonance | 0–127 |
| 5 | Pan | −64..+63 |
| 6 | Reverb Send | 96 dB (4096 att units) |
| 7 | LFO Rate | ±8 octaves (±96 steps) |
| 8 | LFO Amplitude | ±1.0 (±32,767) |

---

## Bit-Exact Synthesis Specification

All synthesis uses two's-complement integer arithmetic with `int64` intermediates, arithmetic right shifts (`>>`), and C-style truncation-toward-zero division (`/`).

### Per-Block Order (32 samples at 48 kHz)

1. Apply queued register events in arrival order.
2. Control-rate update for voices `0..15`: **Portamento → EG → LFO rate/amp → LFO → Slots → Increment / Filter coefficients / Gain targets**.
3. For each sample `n = 0..31`: compute voices `0..15` (oscillator → SVF → ramped gain → accumulate buses), then 24 kHz FDN reverb (every 2 samples) and master mix.

### Key Formulas

- **Increment**: `base = (RATE << 20) / 48000`; `d = clamp(p, 0, 32767) - 17664`; `q = floor_div(d, 3072)`; `r = d - q * 3072`; `e = (SEMI[r>>8] * FINE[r&255]) >> 30`; `inc = min((base * e) >> (22 - q), 0xFFFFFFFF)` (Q4.28).
- **Phase & FM**: `m = (int64_t)pos + ((int64_t)fm_y << 29)`; `j0 = m >> 32`; `t = (uint32_t)m >> 17`. 4-point Catmull-Rom interpolation on `j0-1..j0+2`. One-shot with `fm == 0` clamps `j < S` to `S` and `j >= LE` to `0`.
- **TPT SVF**: Q28 coefficients `g` (from `GT[545]`), `k` (from `KT[128]`), `D = (1<<28) + ((g*(g+k))>>28)`, `a1 = (1<<56)/D`, `a2 = (g*a1)>>28`, `a3 = (g*a2)>>28`. States `ic1`, `ic2` clamped to `[-2^30, 2^30 - 1]`.
- **EG**: `v = level * 256`. Key-on holds `INITIAL` on block 0 and advances `n` on subsequent blocks. Key-off enters `RELEASE` from current `v` without advancing the prior stage. Key-scale: `c' = clamp(c - (KS * (note - 60)) / 6, 1, 127)`. Voices with destination-1 slots release when all such EGs finish `RELEASE`; voices without destination-1 slots release at sample end (or key-off for noise).
- **LFO**: 6 waveforms (0 Sine, 1 Tri, 2 SawUp, 3 SawDn, 4 Square, 5 S&H using voice xorshift). `A = clamp(LFO.AMP*258 + reg_lfo_amp*258 + slot[8], 0, 32767)`; `o = (w * A) >> 15`; `lfo_pitch = (o * PITCH_DEPTH * 32) >> 15`; `lfo_att = ((A - o) * AMP_DEPTH * 16) >> 16`.
- **Gain & Master**: `gX_n = prevX + (((gX - prevX) * (n + 1)) >> 5)`. `outL = sat16(((busL + revL) * MG) >> 16)`, `outR = sat16(((busR + revR) * MG) >> 16)`, `outM = sat16(((busM + ((revL + revR) >> 1)) * MG) >> 16)`.
- **Reverb (24 kHz FDN)**: Predelay `Dp = min(REV_PREDLY, 100) * 24` → 4 series allpass `(114,24576), (86,24576), (306,20480), (223,20480)` → 8-line FDN `N = {601, 691, 797, 919, 1063, 1201, 1361, 1499}` with ±8-sample sine modulation on lines 0 (0.5 Hz) and 4 (0.7 Hz), 1-pole LP damping (`DAMPT`), decay (`DECAYT`), fast Hadamard transform scaled by `11585 >> 15`, linear 48 kHz upsampling with 1-sample delay.

### Lookup Tables

All 12 lookup tables (`SEMI[12]`, `FINE[256]`, `GT[545]`, `KT[128]`, `EXPG[256]`, `PANL[128]`, `PANR[128]`, `EGT[128]`, `LFOINC[128]`, `SINT[256]`, `DAMPT[128]`, `DECAYT[128][8]`) are distributed as fixed integer arrays in `tsc-synth/src/tables.rs`.

---

## Open Items (TBD)

- Sequencer data format, `SEQ_CMD` pause/resume/fadeout/stop details, and `ERRCODE` / `SND_ERRCODE` definitions
- MSX I/O base addresses, `/WAIT` timing, and BIOS RAM-scan write handling
- Minimal boot-stage fixed page image and flash bank layout mapping
