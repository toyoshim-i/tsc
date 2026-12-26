# TSC-16 Sound Chip Core Specification

## Overview

This document is the **implementer reference** for the host-independent **TSC-16 sound engine core**: its synthesis constants, Sound Block register interface (`+$000..=+$1FF`), binary memory formats, bit-exact integer DSP equations, and RP2350 SMF sequencer protocol. For a conceptual, register-free introduction to the synthesizer, see **[Sound Engine Guide](sound-guide.md)**.

- **Synthesis**: 16 voices (channels) at fixed **48 kHz** internal rate (32-sample control blocks = 1.5 kHz control rate). Each voice has 1 PCM oscillator (with optional 2-operator FM phase modulation from voice `n-1`), TPT SVF filter, 3× 5-stage Time/Level EGs + 4 modulation slots, 1× LFO, and a shared mono-in / stereo-out 24 kHz FDN reverb.
- **Outputs**: 3 signed 16-bit PCM channels per sample — **Left (`outL`)**, **Right (`outR`)**, and **Mono (`outM`)**.
- **Reference Implementations**: Bit-exact Rust reference (`crates/tsc-synth`) and shared Aun core (`aun/synth/{tables,math,core,midi}.aun`) targeting RP2350B ARM32, macOS/Linux AArch64, WebAssembly (`wasm32`), and M-VAVE FM-1 (`pi32v2`, 44.1 kHz).

### Related Specifications
- **Sound Engine Guide (User-Facing Overview)**: [sound-guide.md](sound-guide.md)
- **Famicom Cartridge Hardware & RP2350B Firmware**: [fc-cartridge-spec.md](fc-cartridge-spec.md)
- **MSX Cartridge Hardware & RP2350B Firmware** (ASCII8 upward-compatible mapper, `$5000`/`$5100` unlock window, `/WAIT`, `SOUNDIN`): [msx-cartridge-spec.md](msx-cartridge-spec.md)
- **Pico 2 (RP2350A) USB-MIDI Evaluation Board**: [pico2-eval-spec.md](pico2-eval-spec.md)
- **VST3 / CLAP Plugin Specification**: [vst-spec.md](vst-spec.md)
- **Real-Time Path Catalog**: [realtime-paths.md](realtime-paths.md)

---

## Constants

Pitch is determined by each sample's reference rate (`RATE`); output sample rate `fs` is encapsulated internally (fixed to 48 kHz for bit-exact software/hardware matching).

| Name | Value | Notes |
| --- | --- | --- |
| `fs` | 48,000 Hz | Internal synthesis rate (fixed for bit-exactness) |
| Block size | 32 samples (~0.667 ms) | 1.5 kHz control rate (EG, LFO, filter/gain updates) |
| Voices | 16 | Channels 0–15 |
| `L0` (standard cycle) | 1,024 samples | 1-cycle waveform length for FM |
| `k` (max FM depth) | ±4 cycles | OPN-equivalent: `int16_y × 4 × L0 / 32768` sample phase shift |
| Pitch value | 16-bit (`u16`) | High 8 bits = MIDI note, low 8 bits = 1/256 semitone. Note 69 = A4 (`17664`). |
| Phase | Integer + 32-bit fractional | Q32.32, 4-point Catmull-Rom interpolation |
| PCM buffer | 256 KB | 18-bit byte offset. 16-bit samples must be even-aligned. |
| Sequencer buffer | 32 KB | Target region 3 for `XFER` / `DATA` port |

Playback phase increment:

```text
inc = (R_sample / fs) * 2^((p - 17664) / 3072)
```

At `p = 69 * 256 = 17664` (A4), `inc = R_sample / fs` exactly. A 1-cycle FM waveform (`L0 = 1024`) with `RATE = 450,560 Hz` (`440 * 1024`) plays at 440 Hz on A4.

---

## Sound Block Register Map (`+$000..=+$1FF`)

The Sound Block is addressed by byte offsets `+$000..=+$1FF` relative to a host-defined base address (e.g., `$5100` on Famicom; see [fc-cartridge-spec.md](fc-cartridge-spec.md)). Software/VST implementations address this block directly.

- Reads have **no side effects**.
- Multi-byte registers are **little-endian** and latch when the highest-addressed byte is written (except `XFER_SRC`, `XFER_DST`, and `XFER_LEN`, which take effect when `XFER_CTRL` starts a transfer).
- Out-of-range writes to synthesis registers (e.g., `VOLUME > 127`, `REV_TIME > 127`, `PATCH > 63`) are **clamped** to their valid range rather than raising an error.

| Offset | R/W | Name | Description |
| --- | --- | --- | --- |
| `+$000` | R | `SND_STATUS` | bit0 `XFER_BUSY`, bit1 `SEQ_PLAYING`, bit7 `ERROR` (cleared on next sound block write) |
| `+$001` | R | `SND_ERRCODE` | Last error code (TBD) |
| `+$002–$003` | R | `VOICE_ACTIVE` | Synth core readback (`u16` LE): bit `v` = voice `v` active at end of last block |
| `+$004–$006` | R | `MASTER_PEAK_L/R/M` | Synth core readback: master L/R/Mono peak (0–127) with peak-hold & decay (−1 per 2 blocks) |
| `+$007` | R | `SCOPE_SEQ` | Synth core readback: wrapping `u8` block counter incremented on each `SCOPE_WAVE` update |
| `+$020–$022` | W | `XFER_SRC` | Flash physical address (24-bit, byte units) |
| `+$023` | R/W | `XFER_CTRL` | W: bit7=1 start, bit0–2 target (0 PCM, 1 Sample Table, 2 Patch, 3 Seq, 4 `.tscbnk` bulk load, which stops all voices and empties the reverb first); R: bit7=`BUSY` |
| `+$024–$027` | W | `XFER_LEN` | Transfer length in bytes (4-byte register area reserved, effective 24-bit; ignored for target 4) |
| `+$028–$02A` | W | `XFER_DST` | Byte offset within target region (PCM uses lower 18 bits for 256 KB; ignored for target 4) |
| `+$030` | W | `SEQ_CMD` | 0 Stop, 1 Play, 2 Fadeout, 3 Pause |
| `+$031` | W | `SEQ_FLAGS` | bit0 Flash (clear for sequence RAM), bit1 A/B marker loop |
| `+$032` | W | `SFX_CTRL` | bit0–1 group (0–3), bit7 allow round-robin overwrite when full |
| `+$033` | W | `SFX_VOLPAN` | bit4–7 vol (0=mute, 1–15 = −42..0 dB, 3 dB steps), bit0–3 signed pan (−7..+7, −8 treated as −7) |
| `+$034` | W | `SFX_NUM` | Sample index (write triggers raw one-shot SFX at `RATE`; sample 255 ignored) |
| `+$036–$03D` | W | `SFX_GROUP[4]` | 16-bit voice masks for SFX groups 0–3 |
| `+$040` | W | `MASTER_VOL` | Master volume (0–127, init 127) |
| `+$041` | W | `REV_LEVEL` | Reverb wet return (0–127, init 0) |
| `+$042` | W | `REV_TIME` | Reverb RT60 (0–127, init 0) |
| `+$043` | W | `REV_DAMP` | Reverb HF damping (0–127, init 0) |
| `+$044` | W | `REV_PREDLY` | Reverb pre-delay in ms (0–100, init 0) |
| `+$048–$04A` | W | `SEQ_ADDR` | 24-bit byte offset of the SMF header, latched on `+$04A` |
| `+$050–$052` | W | `DATA_ADDR` | 24-bit byte offset in target region (latches on `+$052`) |
| `+$053` | W | `DATA_TGT` | Target region (0 PCM, 1 Sample Table, 2 Patch, 3 Seq) |
| `+$054` | W | `DATA` | Writes 1 byte to `DATA_TGT[DATA_ADDR]` and increments `DATA_ADDR` by 1 |
| `+$060–$07F` | R | `SEQ_TELEM[32]` | Sequencer-only telemetry (valid ONLY while an onboard sequencer is active; all 32 bytes read `0` when idle/direct mode) |
| `+$080–$08F` | R | `VOICE_METER[16]` | Synth core readback: bit7=`active`, bits6..0=voice gain peak (0–127, peak-hold & decay) |
| `+$090–$09F` | R | `VOICE_TRIG_SEQ[16]` | Synth core readback: wrapping `u8` key-on / SFX trigger counter per voice (no read side effects) |
| `+$0C0–$0FF` | R | `SCOPE_WAVE[64]` | Synth core readback: 64 signed 8-bit mono samples (`outM >> 8` at 24 kHz, chronological oldest→newest) |
| `+$100–$1FF` | R/W | `VOICE[16]` | Direct voice control (16 bytes × 16 voices) |

### Telemetry Separation: Synth Core vs. Sequencer

Readback registers are strictly partitioned into **Synth Core Readback** (always valid in TSC mode regardless of whether voices are driven directly, via USB-MIDI, SMF, or future sequencer engines) and **Sequencer Readback** (valid only while an onboard sequencer is active; reads all `0x00` otherwise):

- **Synth Core Readback** (`+$002–$007`, `+$080–$09F`, `+$0C0–$0FF`, `+$100–$1FF`):
  - Updated at the end of every 32-sample (48 kHz) block with zero read side effects.
  - Peak meters (`MASTER_PEAK_L/R/M`, `VOICE_METER[16]` bits 6..0) hold their maximum and decrement by 1 every 2 blocks (~169 ms full decay from 127→0) so 60 Hz VBlank polling never misses short transients.
  - `VOICE_TRIG_SEQ[v]` increments by 1 (mod 256) on each valid key-on or SFX trigger on voice `v`; hosts detect triggers by comparing against the previous frame's value without read-to-clear side effects.
  - `SCOPE_WAVE[0..63]` holds the most recent 64 mono output samples decimated 2:1 to 24 kHz (`(outM[2*i] >> 8) as i8`, 2.67 ms window), shifted by 16 samples each block.
- **Sequencer Readback (`+$060–$07F`)** — all 32 bytes return `0x00` whenever `SEQ_TYPE == 0` (stopped or direct-register mode):

| Offset | R | Name | Description |
| --- | --- | --- | --- |
| `+$060` | R | `SEQ_TYPE` | Active sequencer engine: `0`=None/Idle, `1`=SMF, `2`=Reserved (e.g. MDXNT) |
| `+$061` | R | `SEQ_STATE` | `0`=Stopped, `1`=Playing, `2`=Fadeout, `3`=Paused |
| `+$062–$063` | R | `SEQ_TEMPO` | Current tempo in BPM (`u16` LE; `0` when idle) |
| `+$064` | R | `SEQ_LOOP_CNT` | Wrapping `u8` A/B loop count (`0` when idle) |
| `+$065–$067` | R | `SEQ_ELAPSED` | Elapsed playback time (`u24` LE in 10 ms units = exact 15 blocks/tick; `0` when idle) |
| `+$068–$06F` | R | Reserved | Always reads `0` |
| `+$070–$07F` | R | `SEQ_VOICE_CH[16]` | Voice `v` sequencer channel map: `0x80 \| ch` (`ch = 0..15`) when assigned, `0x00` otherwise |

### `XFER_CTRL` Target 4 (`.tscbnk` Bulk Load)

Writing `XFER_CTRL = 0x84` (`start=1, target=4`) loads a complete `TSC16.BNK` v1 (`TSCB`) image from physical Flash offset `XFER_SRC` (`XFER_LEN` and `XFER_DST` are ignored):
1. Validates the 64-byte header (`magic == "TSCB"`, `version == 1`, `pcm_bytes <= 262,144`, and image fits within 16 MiB Flash).
2. Copies `HEADER[64]` (`0x0000`), `META[1024]` (`0x0040`), `PATCH_TABLE[4096]` (`0x0440`), `SAMPLE_TABLE[4096]` (`0x1440`), and `PCM[pcm_bytes]` (`0x2440`) into SRAM, invalidating patch caches.
3. Applies bank channel routing and default reverb registers via `midi::apply_bank()` and clears `XFER_BUSY`. On validation error, sets `SND_STATUS.ERROR` (bit 7) and clears `XFER_BUSY`.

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
| `+12` | `LINK` | bit0=1: voice `n-1` modulates voice `n` (ignored on voice 0; read at key-on) |
| `+13..+15` | Reserved | Always reads 0 |

### FM Linking & SFX Rules

- **FM Linking**: FM is 2-operator only. Key-on of voice `n` reads its `LINK`. If `LINK[n] = 1` and `LINK[n-1] = 0`, the note is an FM note: voice `n-1` is keyed on first and becomes the modulator of voice `n`. Otherwise voice `n` plays a plain note, so chains cannot form. Writing `LINK` affects only later key-ons. Key-off, pitch, and voice release remain independent per voice.
- **Pairing lifetime**: The pairing lasts until the next key-on of voice `n`. It ends earlier when voice `n-1` starts an FM note of its own, or when SFX takes voice `n` or `n-1`; voice `n` then continues unmodulated. A modulator plays only within its pairing: when the pairing ends, voice `n-1` stops at once unless the same event keys it on again.
- **Modulator restrictions**: While paired, voice `n-1` is excluded from the output mix. It reads its sample without interpolation (the `b` tap only) and skips the SVF. It ignores `FILTER_*`, `PAN`, `SEND`, the LFO `CUTOFF_DEPTH`, the `FILTER_OFS`, `PAN` and `SEND` voice registers, and slot destinations 3–6. Its volume (`LEVEL`, `VOLUME`, destination-1 slots, LFO amplitude) sets the FM depth. Pitch, portamento, EGs, the LFO and destinations 2, 7 and 8 work as on any voice.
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

Key-on reads the Sample Table entry. Rewriting the PCM data of a sounding
note makes that voice's output undefined until its next key-on.

- Samples **240–255** (`0xF0..=0xFF`) are reserved for **16 built-in chip waveforms** (leaving `0–239` for user Sample Table entries). Waveforms `240–254` are generated deterministically at reset in a hidden 15,008-byte tail appended immediately after the 256 KB user PCM SRAM (`262,144..277,152`, not writable via `DATA_PORT`), so playback uses the exact same Catmull-Rom / FM oscillator path with zero extra hot-loop branches:
  - `240–246` (OPL3 / MA-5 FM set, 16-bit 1,024 samples = 2,048 B each, `RATE = 450,560 Hz`, `LOOP | 16BIT`): `240` Sine (WS0), `241` Half-Sine (WS1), `242` Abs-Sine (WS2), `243` Pulse-Sine (WS3), `244` Even-Sine (WS4), `245` Abs-Even-Sine (WS5), `246` Log-Saw (WS7).
  - `247–254` (Compact retro PSG / chip set, 8-bit `LOOP`): `247` Square 50% (64 B), `248` Pulse 25% (64 B), `249` Pulse 12.5% (64 B), `250` Triangle (64 B), `251` Saw (64 B), `252` NES Tri 4-bit 16-step (32 B, `RATE = 14,080 Hz`), `253` Pulse 6.25% (64 B), `254` Metallic Noise (256 B, `RATE = 24,000 Hz`).
  - `255`: Built-in 32-bit Marsaglia xorshift noise generator (`x ^= x << 13; x ^= x >> 17; x ^= x << 5; sample = (int16_t)(x >> 16)`), seeded per voice at boot with `0x12345678 ^ (n * 0x9E3779B9)` and treated as `RATE = 48,000 Hz`.

### Patch Data (64 bytes × 64 = 4,096 bytes)

Key-on latches the selected patch index (`0..=63`) for the voice; changing the
voice's `PATCH` register leaves the sounding note on its latched patch until
the next key-on. Sounding voices read parameters directly from `PATCH_TABLE`
at control rate, so editing a patch entry via `DATA_PORT` or bank transfer
takes effect immediately on any voice using that patch (except `SAMPLE` and
waveform/loop caches, which are latched at key-on—modifying active PCM data
while a note is sounding is undefined). On FC, wait for XFER completion before
using transferred patches.

| Offset | Size | Name | Description |
| --- | --- | --- | --- |
| 0 | 1 | `SAMPLE` | Sample index (0–239 user table, 240–254 built-in ROM, 255 = noise) |
| 1 | 1 | `LEVEL` | Attenuation (0–127, 32 units = 1/8 octave ≈ 0.75 dB, OPM TL-style) |
| 2 | 2 | `FILTER_CUTOFF` | Base cutoff in pitch units (`u16` LE) |
| 4 | 1 | `FILTER_MODE` | 0 Through, 1 LP, 2 BP, 3 HP, 4 Notch |
| 5 | 1 | `FILTER_KEYTRACK` | Signed (`64 = 100%`, reference note 60) |
| 6 | 1 | `FILTER_RESO` | 0–127 (`Q = 0.5..20` logarithmic) |
| 7 | 1 | `PAN` | Signed (−64..+63) |
| 8 | 1 | `SEND` | Reverb send (0–127) |
| 9 | 1 | `PORTA_TIME` | EG time code (0 = off) |
| 10 | 1 | `PORTA_MODE` | bit0=1 legato only, bit0=0 always |
| 11 | 5 | `LFO` | `[MODE, RATE, PITCH_DEPTH, AMP_DEPTH, CUTOFF_DEPTH]` (`MODE` bits 0–2 waveform, bit 3 key-sync) |
| 16 | 33 | `EG[3]` | 3× 11-byte 5-stage Time/Level EG (`TIME[5]`, `LEVEL[5]`, `KS`) |
| 49 | 8 | `SLOT[4]` | 4× 2-byte slots (`b0: eg<<6 \| dest`, `b1: depth i8`; `eg`: `0..=2` = `EG[0..2]`, `3` = unused) |
| 57 | 7 | `RESERVED` | Padding to 64 bytes (write 0) |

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
3. For each sample `n = 0..31`: compute voices `0..15` (oscillator → SVF → ramped gain → accumulate buses; a modulator skips the SVF and the buses), then 24 kHz FDN reverb (every 2 samples) and master mix.

### Key Formulas

- **Increment**: `base = (RATE << 20) / 48000`; `d = clamp(p, 0, 32767) - 17664`; `q = floor_div(d, 3072)`; `r = d - q * 3072`; `e = (SEMI[r>>8] * FINE[r&255]) >> 30`; `inc = min((base * e) >> (28 - q), 0xFFFFFFFF)` (Q10.22).
- **Phase & FM**: `m = (int64_t)pos + ((int64_t)fm_y << 29)`; `j0 = m >> 32`; `t = (uint32_t)m >> 17`. 4-point Catmull-Rom interpolation on `j0-1..j0+2` (a modulator uses `b = S[j0]` alone). One-shot with `fm == 0` clamps `j < S` to `S` and `j >= LE` to `0`.
- **TPT SVF**: Q28 coefficients `g` (from `GT[545]`), `k` (from `KT[128]`), `D = (1<<28) + ((g*(g+k))>>28)`, `a1 = (1<<56)/D`, `a2 = (g*a1)>>28`, `a3 = (g*a2)>>28`. States `ic1`, `ic2` clamped to `[-2^30, 2^30 - 1]`.
- **EG**: `v = level * 256`. Key-on holds `INITIAL` on block 0 and advances `n` on subsequent blocks. Key-off enters `RELEASE` from current `v` without advancing the prior stage. Key-scale: `c' = clamp(c - (KS * (note - 60)) / 6, 1, 127)`. Voices with destination-1 slots release when all such EGs finish `RELEASE`; voices without destination-1 slots release at sample end for one-shot samples, or on key-off for looped samples and noise.
- **LFO**: 6 waveforms (0 Sine, 1 Tri, 2 SawUp, 3 SawDn, 4 Square, 5 S&H using voice xorshift). Skipped entirely when `PITCH_DEPTH | AMP_DEPTH | CUTOFF_DEPTH == 0`. When any EG targets `slot[8]` (LFO Amplitude): `A = clamp(reg_lfo_amp*258 + slot[8], 0, 32767)`, `o = (w * A) >> 15`; otherwise `A = 32767`, `o = w` (no multiply). `lfo_pitch = (o * PITCH_DEPTH * 32) >> 15`; `lfo_att = ((A - o) * AMP_DEPTH * 16) >> 16`; `lfo_cutoff = (o * CUTOFF_DEPTH * 192) >> 15` added to `slot[3]`.
- **Gain & Master**: `gX_n = prevX + (((gX - prevX) * (n + 1)) >> 5)`. `outL = sat16(((busL + revL) * MG) >> 16)`, `outR = sat16(((busR + revR) * MG) >> 16)`, `outM = sat16(((busM + ((revL + revR) >> 1)) * MG) >> 16)`.
- **Reverb (24 kHz FDN)**: Predelay `Dp = min(REV_PREDLY, 100) * 24` → 4 series allpass `(114,24576), (86,24576), (306,20480), (223,20480)` → 8-line FDN `N = {601, 691, 797, 919, 1063, 1201, 1361, 1499}` with ±8-sample sine modulation on lines 0 (0.5 Hz) and 4 (0.7 Hz), 1-pole LP damping (`DAMPT`), decay (`DECAYT`), fast Hadamard transform scaled by `11585 >> 15`, linear 48 kHz upsampling with 1-sample delay.

### Lookup Tables

All 12 lookup tables (`SEMI[12]`, `FINE[256]`, `GT[545]`, `KT[128]`, `EXPG[256]`, `PANL[128]`, `PANR[128]`, `EGT[128]`, `LFOINC[128]`, `SINT[256]`, `DAMPT[128]`, `DECAYT[128][8]`) are distributed as fixed integer arrays in `crates/tsc-synth/src/tables.rs` and `aun/synth/tables.aun`.

---

## RP2350 SMF playback

The FC, MSX, and Pico 2 firmware play one format 0 SMF with PPQN timing (`aun/rp2350/seq.aun`).
Write `SEQ_ADDR` low byte first, then `SEQ_FLAGS`, then `SEQ_CMD`.
Play captures the address and the source flag (bit 0). The last command in a block wins.
The game manages the song layout. Each offset points directly to an
`MThd` header with length 6 followed by one `MTrk`. The track length
bounds decoding. Merge format 1 tracks in tick order before uploading.

| Source | Byte offset | How to populate it |
| --- | --- | --- |
| Sequence RAM | 0–32767 | `XFER_CTRL=$83`, `DATA_TGT=3` or USB MIDI SysEx command 2, target 3 |
| Flash | 24-bit byte offset (physical Flash offset on FC/Pico 2; ROM-relative offset added to `0x040000` on MSX) | Include the SMF in the cartridge image. Use an address within the installed chip. |

The header and entire track must fit in the selected region. Leave the
playing range intact. Other RAM ranges can hold additional songs. After
an XFER, wait for BUSY to clear before playing the new data.

| Command | Action |
| --- | --- |
| 0 Stop | Release sequencer notes and clear the playback position for the next Play. |
| 1 Play | Start at the selected header or resume the same paused source and address. |
| 2 Fadeout | Fade sequencer note volumes over 1500 blocks (1 s), then stop. |
| 3 Pause | Freeze the event cursor and mute its notes. Synth envelopes continue to run. |

FC `SND_STATUS` bit 1 is set while playing, including prefetch and fade,
and clear during pause. Check it after the audio thread processes the
command. End of Track releases sequence notes. A malformed event, bad
header or out-of-range read stops playback with bit 7 set. Send Stop
or a new Play to clear a sequence error.

The sequencer shares the USB MIDI channel state, patch selection and
voice allocator. Use separate channels for live input. SMF SysEx and
unhandled meta events are skipped. The decoder supports running status,
four-byte VLQs and tempo changes. It shares the USB-MIDI per-block budget
(80 units: 9 per Note-On/CC/Pitch Bend, 2 per SMF meta/SysEx event, 1 per
Note-Off/Program Change; at most eight Note-On events — including eight Note-Off
plus eight Note-On — per 32-sample block) and carries timing credit over
to the next block. Dense bursts spread across blocks. The Rust reference and
standalone DSP builds store register writes without running this firmware player.

### A/B marker loops

Set `SEQ_FLAGS` bit 1 to interpret standard Marker events as in
[SmfPlayer.js](https://github.com/toyoshim/tss/blob/f377899593c9f2b11082dcb5fc0a981cbca253d5/js/tss/SmfPlayer.js#L267-L289).
The bytes below exclude each event's delta time.

| Marker | Bytes | Action |
| --- | --- | --- |
| A | `FF 06 01 41` | Save the cursor after A and the current tempo. |
| B | `FF 06 01 42` | Restore that cursor and tempo. Continue without replaying the delay before A. |

The intro plays once. Place final note-offs before B, even if they share
its tick. Unpaired markers and zero-tick loops do not cause a jump.
With bit 1 clear, A and B are ordinary rehearsal marks. The sequencer checks
the bit at each B, so a player can switch the loop on or off during playback.

The [Japanese SMF reference](https://github.com/yyagi8864/smfspec/blob/main/README.md#marker)
mentions marker loops in Ys II Eternal. TSS uses A/B with a separate cursor
per track. Restoring tempo is a TSC playback rule.
