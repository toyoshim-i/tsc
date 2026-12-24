# TSC-16 Real-Time Path Catalog

The goal is that every feature in `docs/chip-spec.md` renders in time in the worst case, on every target. Nothing may be dropped, deferred, or capped inside the sound engine to meet the deadline.

This file catalogs every code path in `aun/synth/core.aun` that is slower than the best path, together with the realistic event scenarios (P1–P6), so that none is left unmeasured on any target. Target-specific host/bus layers, measurement methods, and hardware results live in the Appendices below.

## Budget Model

| Item | Value |
| --- | --- |
| Block size | 32 samples |
| 48 kHz targets (RP2350B FC/MSX, Pico 2, Wasm, desktop) | 666.7 µs per block |
| 44.1 kHz target (M-VAVE FM-1) | 725.6 µs per block |

The **best path**, per voice per block, is:

- 16-bit PCM through `render_osc_16bit_fast`
- no FM, no noise
- filter off
- steady gains
- no EG stage transition
- LFO off
- portamento idle

The **real worst case** adds the following, because they are independent and add up:

- Σ over 16 voices of the slowest per-voice path
- the slowest realistic event load of one render window
- reverb
- output

### Status Legend (used in Target Appendices)

- **open**: not yet measured on this target.
- **measured**: worst-case cost known.
- **fits alone**: measured with all 16 voices on this path and no other load, within one block. It still has to fit in the combination.
- **over**: measured over one block on its own.
- **fits**: measured with 16 voices and the worst realistic event load, within budget.

---

## Core Path Catalog (`aun/synth/core.aun`)

### 1. Oscillator (`render_voice_block`, Pass 1)

| ID | Path | Trigger | How to force (16 voices) |
| --- | --- | --- | --- |
| O1 | 16-bit fast block `render_osc_16bit_fast` | best path | reference |
| O2 | Per-sample loop, inner fast taps, 16-bit | block touches `block_lo`/`block_hi` (loop crossing, loop end, sample end, lead-in boundary) | short 16-bit loop (≤ 32 + `max_adv` samples) so every block crosses |
| O3 | Per-sample loop, inner fast taps, 8-bit | any 8-bit sample (never takes O1) | 8-bit looped sample, long loop |
| O4 | `fetch_sample` × 4 taps, forward loop: `rem_euclid_i32` × 4 (or wrapped seam kernel) | taps outside `(fast_lo, fast_hi)` | loop length 1–3 samples, so every tap wraps |
| O5 | `fetch_sample` × 4 taps, ping-pong | ping-pong loop, taps outside the fast range | 8-bit/16-bit ping-pong loop of 1–3 samples |
| O6 | `fetch_sample` lead-in (`pos_int < ls && j < ls`) | looped sample with start < loop start, block before the loop | loop start far from start, voice keyed on |
| O7 | `fetch_sample` one-shot, `fm_zero` | one-shot near start or end | one-shot sample near end |
| O8 | `fetch_sample` one-shot with FM | FM carrier on a one-shot sample, taps outside range | FM pairs, carrier one-shot, high mod level |
| O9 | Phase advance loop wrap, one period (`hi1 -= loop_period`) | per sample past loop end | short loop at high pitch |
| O10 | Phase advance multi-period wrap (`%` loop_period) | step > one loop period | 1-sample loop at max pitch (inc up to 2^10 samples/step) |
| O11 | One-shot end (`ended`, `V_ACTIVE` cleared, EG-held voice keeps running with 0) | `hi1 >= le` | short one-shot with EG on volume |
| O12 | Ended voice still runs per-sample loop (32 × `ended` branch) + SVF + mix | one-shot ended but volume EG not idle | as O11, long release |
| O13 | Noise: per-sample phase + `next_noise` on each integer step | sample 255 | 16 noise voices at max pitch (one xorshift per sample) |
| O14 | FM carrier: per-sample loop, FM offset add, taps can leave the fast range | `V_LINK` bit 0 | 8 FM pairs, max mod level, so taps jump around |
| O15 | FM chain: modulator also FM carrier | — | removed: FM is 2-operator only, so chains cannot form |
| O16 | Max pitch: `max_adv` large → O1 fails, O2..O4 each sample | high pitch + bend + LFO + EG slot 2 | pitch 32767 with an 8-bit sample |

### 2. Filter (`render_voice_svf`, Pass 2)

| ID | Path | Trigger | How to force |
| --- | --- | --- | --- |
| F0 | Bypass (mode 0) | best path | reference |
| F1 | LP (mode 1) | patch `FMODE = 1` | all voices LP |
| F2 | BP (mode 2) | `FMODE = 2` | all voices BP |
| F3 | HP/Notch/other (modes 3, 4, 5..255): extra `mul_shr28` + select | `FMODE ≥ 3` | all voices HP |

### 3. Mix (`render_voice_mix`, Pass 3)

| ID | Path | Trigger | How to force |
| --- | --- | --- | --- |
| M1 | Steady, no send | best path | reference |
| M2 | Steady, with send (4th bus) | `send > 0` | all voices send 127 |
| M3 | Steady modulator (`PREV_Y` only) | voice modulates the next | FM pairs |
| M4 | Ramp, carrier (4 gain ramps per sample) | any gain change (volume, pan, EG, LFO amp, send) | LFO on amplitude on all voices: ramps every block |
| M5 | Ramp, modulator | gain change on a modulator | FM pairs with mod EG |
| M6 | Short block (`active_len < 32`) + `PREV_Y` zero fill | voice ends inside block | one-shot end |

### 4. Control Rate (`update_voice_control`, once per voice per block)

| ID | Path | Trigger | How to force |
| --- | --- | --- | --- |
| C1 | Portamento step: `mul_div_i32` (64-bit `div_u64_u32` when product overflows 32 bits) | pitch change with `PT > 0` | all voices gliding over the max interval with the longest time |
| C2 | EG advance: ramp step × 3 EGs (divide-free; one divide per stage entry) | EG in `HOLD..RELEASE` | 3 EGs all in long ramps with max level swing |
| C3 | EG transition: `eg_enter` chains, up to 5 stages in one call (zero times) with `eg_ks_time` divide each | stage end, key-on, key-off | key-on with all times 0 except release; key-on+off in the same block |
| C4 | Key-on and key-off in the same block (2 `eg_enter` per EG) | `V_PEND_ON && V_PEND_OFF` | note-on + note-off in one render window |
| C5 | Slots: 8 slots, each with a divide (`/16129`, `/32512`, `/129032`) | patch slots used | all 8 slots to dst 2/3/7 |
| C6 | Slot dst 8: `slot_scale_32767` (2 divides) × 8 | dst 8 | all 8 slots dst 8 |
| C7 | LFO on, waveform 0–4 | any LFO depth > 0 | all voices LFO on all three targets |
| C8 | LFO S&H noise (`next_noise` on wrap) + key-sync reset | waveform 5 | as C7 with wf 5, fast rate |
| C9 | LFO with `has_s8` (amp multiply) | slot dst 8 | C6 + C7 |
| C10 | Increment: `floor_div_i32` + `mul_shr30` + `mul_shr_sat_u32` | always | reference |
| C11 | SVF coefficients: `svf_a1_q28` short divide | filter on | F1..F3 at low cutoff |
| C12 | SVF coefficients: `svf_a1_q28` 64-bit path (`d ≥ 2^32`) | filter on, high cutoff + high resonance | max cutoff, max K |
| C13 | Gains: send gain path (`EXPG` + `mul_shr16`) | `send > 0` | as M2 |
| C14 | Voice release check, early return | vol EG all idle | — (faster) |

### 5. Events (`apply_event` in `chip_write_reg`)

`chip_write_reg` (or `chip_write_data`) applies each register write at once, in arrival order. Nothing renders between writes, so this matches applying them at the start of the next block; status and voice-active reads return the snapshot taken before the first write. The cost is paid by the caller between renders.

| ID | Path | Trigger | Cost driver |
| --- | --- | --- | --- |
| E1 | Plain register write (voice field, master, reverb) | any write | per-event dispatch |
| E2 | Key-on: `load_sample_to_voice` (`div_q20_u32`, loop table of up to 67 samples for loops of 64 or less); with a stale snapshot also the 65-byte patch copy and 8-slot mask scan | `KEY` bit 7 | per key-on |
| E3 | Key-on of an FM carrier: `trigger_key_on_single` for the modulator, then the carrier | `KEY` on a carrier | two key-ons |
| E4 | Key-off | `KEY` bit 7 = 0 | small |
| E5 | `trigger_sfx`: group scan + round robin + `load_sample_to_voice` | write to `$034` | per SFX |
| E6 | DATA port byte (`write_data_port_byte`) | `$054` | per byte; PCM uploads are up to 256 KB |
| E8 | Worst realistic event load per render window | P1–P6 below | Σ of the above |

**Event load policy (realistic playing only).** Rendering paths must fit in their worst case, but events are bounded by what real playing produces, not by the 1024-event queue size. Repeated key-ons of one voice inside one block, or 1024 events in every block, do not happen in practice. The E rows measured with 1024 events per block serve as per-event cost references.

**Realistic scenarios (P1–P6):**

On targets with a multi-block render window (such as FM-1 at 8 blocks / 5.80 ms), a 16-voice chord lands in one window. On RP2350 (1 block = 0.667 ms), both USB-MIDI and the internal SMF sequencer cap heavy channel events (Note-On/CC/Pitch Bend, `cost = 9`) at **8 per block** (`budget = 80`, while lightweight Note-Off/Program Change cost `1`, allowing 8 Note-Off + 8 Note-On in one block), so a 16-voice burst spreads across 2 blocks (1.33 ms); the RP2350 `P1`/`P2`/`P3`/`P5` benchmarks therefore fire 8 voices per block (with 8–16 active voices) while `P4` retains 16-voice controller fan-out.

- **P1 Chord**: all 16 voices keyed on in one render window (FM-1: 16 note-ons; RP2350: 2 cold-snapshot note-ons over 14 active voices, reaching 16), with the heaviest patch. Includes FM: 8 pairs.
- **P2 Voice reuse**: a full reserve, so each note-on also keys off the voice it takes (key-off and key-on of one voice in the same window; RP2350: 2 voices over 16 active).
- **P3 Fast repeats**: each voice re-keyed at most once per render window (RP2350: 2 voices over 16 active).
- **P4 Controllers**: bend, mod wheel, expression, and other CCs on all 16 channels at once, up to the target's MIDI input rate (16 voices × 4 writes).
- **P5 Program changes**: program change on active channels at the same time as notes (RP2350: 2 voices over 16 active).
- **P6 Bank / sample transfer**: full bank or sample upload from the host (offline cartridge swap on targets where flash overwrite mutes playback).

### 6. Output and Reverb

| ID | Path | Trigger |
| --- | --- | --- |
| R1 | Reverb, 16 calls per block (24 kHz / 22.05 kHz, constant work) | always |
| R2 | Output `soft_clip16` × 96 per block | always |

### 7. Firmware work outside the renderer

The synth-only budget excludes these firmware operations.

- [RP2350 sequencing](chip-spec.md#rp2350-smf-playback) uses the same per-block budget as USB-MIDI (80 units: 9 per Note-On/CC/PB, 2 per meta/SysEx, 1 per Note-Off/PC). Flash playback uses high-priority DMA 5 and a separate SRAM loop cache.
- `XFER_CTRL` (`$023`) block transfer runs outside the renderer on the
  [FC cartridge](fc-cartridge-spec.md#phase-12--usb-midi-and-native-sound-transfers).
  The synth-only measurements exclude DMA contention.

---

## Appendix A: M-VAVE FM-1 (pi32v2, 44.1 kHz)

FM-1 is the slowest hardware target (`pi32v2` rev 3) and serves as the primary optimization proving ground.

### A.1 FM-1 Budget

| Item | Value |
| --- | --- |
| Sample rate | 44.1 kHz → **725.6 µs** per 32-sample block |
| App render window | 8 blocks per ALNK0 interrupt → **5.80 ms** (5,804 µs) |
| Initial baseline (16 voices, Aun 8a57367, ActRaiser bank) | 4.96 ms per app render (86 %) |

On FM-1, MIDI is polled once per ALNK0 interrupt, so every event of one interrupt lands on block 0 of its 8 blocks. The deadline is the whole interrupt (5,804 µs), so the other 7 blocks can absorb that spike.

### A.2 FM-1 App Layer (inside the ALNK0 interrupt)

| ID | Path | Trigger | Cost driver | FM-1 Status |
| --- | --- | --- | --- | --- |
| A1 | Note-on, normal: voice search + `voice_unlink` + `voice_apply_ch` (8 writes) + 6 writes | `0x9n` | per note | open |
| A2 | Note-on, FM LINK: 2 × unlink + 2 × apply_ch + 11 writes | FM channel | per note | open |
| A3 | Note-off: 16-voice scan + key-off writes | `0x8n` | per note | open |
| A4 | CC 1/10/74/76/91 → `ch_apply_perf`: 16 × `voice_apply_ch` (8 writes each) | CC | up to 128 writes per CC | open |
| A5 | CC 7/11 → `ch_apply_volume` (16 writes) | CC | per CC | open |
| A6 | Pitch bend / RPN 0 → `ch_apply_bend` (32 writes) | `0xEn` | per message | open |
| A7 | Program change, other channel → `ch_load_program` (1–2 `tsc_write_data` calls) | `0xCn` | per message | measured in P5 (81.5 %) |
| A8 | Program change, keyboard channel → `tsc_load_preset` (4 × 65-byte copies + 2 `tsc_write_data` calls) | `0xCn` on kbd ch | per message | measured in P5 (81.5 %) |
| A9 | CC 120/123 → notes off + 128 LED updates | CC | per message | open |
| A10 | GS Voice Reserve apply (`mt_apply_reserve`: 48 writes + tables) | SysEx, applied at next poll | per SysEx | open |
| A11 | 64 messages of the worst kind (A4/A7/A8) in one app render | MIDI burst | bounded by adaptive `poll_midi_in` budget + USB NAK backpressure | **fits** (90–91 %, 0 xruns under 111k–132k msg/s flood) |
| A12 | Main loop `plat_lock` sections (`tsc_write_reg_locked`, profile SysEx) delaying the interrupt | UI / SysEx in main loop | lock hold time, incl. E7 | open |
| A13 | Flash writes (bank COMMIT, MSC) stalling code run from flash | bank save, MSC | XIP stall length | muted offline swap (`msc_active` / `syx_rx_active`) |
| A14 | `render_audio_ram` copy + scope buffer | always | constant | measured |

### A.3 Measurement Method (FM-1)

1. Bench firmware: the `prof` instrumentation (per-stage 24 MHz TIMER4 tick counters read with SysEx `7D 54 50`), plus a SysEx command (`7D 54 57`) for staging and replaying raw register writes so a host script can force any path on all 16 voices.
2. One scenario per ID: the host writes the patch and voice registers that force that path on all 16 voices, runs for 2 s, and reads the counters. Record the max per block (as a share of 725.6 µs) and per app render (as a share of 5,804 µs).
3. Measure the worst-case combination (`X1`), realistic event scenarios (`P1`–`P6`), and hostile USB MIDI floods (`Flood A`–`C`).

### A.4 Core Path Measurements on FM-1

2026-12-13 baseline: FM-1, Aun `8a57367`, `main` at `b01f8ce`. Each scenario ran for 2 s. The block budget is 725.6 µs.

- **After osc rewrite** (`1184c09`): divide-free loop wrap, `OSC_W` for periods up to 64, contiguous runs between seams, dedicated FM kernels. E rows were not re-run.
- **Round 3** (`2ee9a1b`..`d727740`): contiguous four-tap shortcut in `osc_fm_r16` / `osc_fm_r8` (O14 had regressed to 82 %), divide-free EG and portamento ramps (quotient and remainder carried from one divide at stage entry; 64-bit software divide gone), `div_u64_u32` / `svf_a1_q28` on two hardware divides (Knuth D in base 2^16), 65-byte key-on patch copy with `u32` indices, per-mode SVF loops. Rows marked `—` were not re-run.
- **Aun 1213225** (`bbeacf2`, 2026-12-14): same source as Round 3 built with Aun `1213225` (fewer spills in interpolation loops and constant divisions lowered to multiply-high: `toyoshim-i/aun#537`, `#538`, with pi32v2 fixes `#539`, `#540`). Every row is faster: O15 drops from 85 % to 66 %, X1 from 120 % to 97 %, and C3 from 150 % to 129 %. C3 is the only isolated row still over (key-on every block; see P1–P3 for realistic rates).

| Scenario | What it forces (16 voices) | Max block µs | % of block | Mean app render µs | After osc rewrite: max µs | % | Round 3: max µs | % | Aun 1213225: max µs | % | FM-1 Status |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| O1 | best path: 16-bit long loop, steady | 357.4 | 49 % | 2867 | 353.1 | 49 % | 354.7 | 49 % | 340.2 | 47 % | fits alone |
| O2 | 16-bit 16-sample loop: block crosses loop end | 820.2 | 113 % | 6039 | 431.3 | 59 % | — | — | 430.3 | 59 % | fits alone |
| O2b | 8-bit 16-sample loop: block crosses loop end | 860.4 | 119 % | 6323 | 432.3 | 60 % | — | — | 414.1 | 57 % | fits alone (covers O3, O9) |
| O3 | 8-bit long loop | 590.7 | 81 % | 4752 | 384.0 | 53 % | — | — | 368.7 | 51 % | fits alone |
| O4 | 16-bit 1-sample loop: `rem_euclid` ×4 every sample | 1570.4 | 216 % | 12576 | 419.2 | 58 % | — | — | 399.4 | 55 % | fits alone |
| O4b | 8-bit 1-sample loop | 1633.4 | 225 % | 13062 | 419.5 | 58 % | — | — | 396.2 | 55 % | fits alone |
| O5 | 16-bit 2-sample ping-pong | 1633.1 | 225 % | 13055 | 422.8 | 58 % | — | — | 409.6 | 56 % | fits alone |
| O5b | 8-bit 2-sample ping-pong | 1686.7 | 232 % | 13514 | 423.5 | 58 % | — | — | 413.6 | 57 % | fits alone |
| O6 | lead-in: key-on every block, 16-bit, loop starts at 3000 | 1423.0 | 196 % | 11462 | 689.2 | 95 % | 671.6 | 93 % | 621.9 | 86 % | fits alone (key-on every block) |
| O10 | 1-sample loop at max rate and max pitch: multi-period modulo | 1589.6 | 219 % | 12741 | 418.5 | 58 % | — | — | 398.7 | 55 % | fits alone |
| O11 | one-shot 16-bit ending every block (key-on each block, no EG) | 540.2 | 74 % | 4431 | 547.1 | 75 % | — | — | 487.2 | 67 % | fits alone |
| O12 | one-shot ended, volume EG held: ended voices | 327.0 | 45 % | 2607 | 260.9 | 36 % | — | — | 247.7 | 34 % | fits alone |
| O13 | noise at max pitch | 445.4 | 61 % | 3566 | 321.5 | 44 % | — | — | 308.4 | 43 % | fits alone |
| O14 | 8 FM pairs, carrier long 16-bit loop, full mod | 529.5 | 73 % | 3769 | 598.2 | 82 % | 492.1 | 68 % | 416.0 | 57 % | fits alone |
| O14b | 8 FM pairs, carrier 1-sample loop (`fetch_sample` + FM) | 1048.5 | 144 % | 7937 | 457.8 | 63 % | 457.6 | 63 % | 422.3 | 58 % | fits alone |
| O14c | 8 FM pairs, carrier 2-sample ping-pong 8-bit | 1096.7 | 151 % | 8344 | 458.7 | 63 % | 458.4 | 63 % | 425.9 | 59 % | fits alone |
| O14d | 8 FM pairs, carrier one-shot 16-bit + vol EG (O8) | 406.7 | 56 % | 2811 | 321.0 | 44 % | 320.1 | 44 % | 299.1 | 41 % | fits alone (covers O8) |
| O15 | FM chain 0→15, carriers long 16-bit | 1406.0 | 194 % | 10897 | 815.7 | 112 % | 615.2 | 85 % | 481.4 | 66 % | fits alone |
| O15b | FM chain 0→15, carriers 2-sample ping-pong 8-bit | 1475.7 | 203 % | 11469 | 793.4 | 109 % | 611.2 | 84 % | 482.2 | 66 % | fits alone |
| O16 | 16-bit long loop at max pitch (`max_adv` large) | 593.7 | 82 % | 2879 | 423.6 | 58 % | — | — | 398.1 | 55 % | fits alone |
| O16b | 8-bit long loop at max pitch | 627.8 | 87 % | 4752 | 439.1 | 61 % | — | — | 407.9 | 56 % | fits alone |
| F1 | filter mode 1 (LP; covers C11) | 496.8 | 68 % | 4007 | 493.7 | 68 % | — | — | 457.3 | 63 % | fits alone |
| F2 | filter mode 2 (BP) | 500.0 | 69 % | 4034 | — | — | — | — | 457.6 | 63 % | fits alone |
| F3 | filter mode 3 (HP) | 550.8 | 76 % | 4412 | 541.8 | 75 % | 499.3 | 69 % | 469.8 | 65 % | fits alone |
| F4 | filter mode 4 (Notch) | 550.8 | 76 % | 4412 | — | — | — | — | 468.8 | 65 % | fits alone |
| M2 | steady with send (covers C13) | 371.6 | 51 % | 2990 | 367.1 | 51 % | — | — | 352.3 | 49 % | fits alone |
| M4 | LFO on amp and pan slot: ramps every block, with send | 450.5 | 62 % | 3608 | 446.0 | 61 % | — | — | 409.8 | 56 % | fits alone |
| C1 | portamento, longest glide over full range | 365.5 | 50 % | 2938 | 361.0 | 50 % | — | — | 341.6 | 47 % | fits alone |
| C2 | 3 EGs long ramps, full swing, all to pitch/cutoff | 564.0 | 78 % | 4506 | 559.8 | 77 % | 527.5 | 73 % | 499.3 | 69 % | fits alone |
| C3 | key-on every block, EG chains, all slots | 1926.2 | 265 % | 15518 | 1132.2 | 156 % | 1092.2 | 150 % | 939.0 | 129 % | key-on every block (see P1–P3) |
| C4 | key-on + key-off in the same block, every block, EG chains | 977.4 | 135 % | 8074 | 769.6 | 106 % | 746.8 | 103 % | 700.7 | 97 % | fits alone (see P2) |
| C5 | 8 slots to pitch/cutoff/LFO rate (divides), long EGs | 629.9 | 87 % | 4561 | 581.2 | 80 % | 543.6 | 75 % | 516.3 | 71 % | fits alone |
| C6 | 8 slots on LFO amplitude (`slot_scale_32767` ×8), LFO S&H fast (covers C8, C9) | 698.2 | 96 % | 4928 | 693.5 | 96 % | 661.5 | 91 % | 598.2 | 82 % | fits alone |
| C7.0 | LFO wf 0 fast on pitch/amp/cutoff | 594.1 | 82 % | 4741 | 590.5 | 81 % | — | — | 528.5 | 73 % | fits alone |
| C7.1 | LFO wf 1 fast on pitch/amp/cutoff | 595.2 | 82 % | 4742 | — | — | — | — | 529.9 | 73 % | fits alone |
| C7.2 | LFO wf 2 fast on pitch/amp/cutoff | 595.3 | 82 % | 4744 | — | — | — | — | 530.2 | 73 % | fits alone |
| C7.3 | LFO wf 3 fast on pitch/amp/cutoff | 596.5 | 82 % | 4746 | — | — | — | — | 529.9 | 73 % | fits alone |
| C7.4 | LFO wf 4 fast on pitch/amp/cutoff | 593.2 | 82 % | 4119 | — | — | — | — | 530.2 | 73 % | fits alone |
| C7.5 | LFO wf 5 fast on pitch/amp/cutoff | 594.2 | 82 % | 4093 | 590.7 | 81 % | — | — | 531.0 | 73 % | fits alone |
| C12 | filter HP at max cutoff and resonance (`svf_a1_q28` long path) | 548.2 | 76 % | 4389 | 539.0 | 74 % | — | — | 468.9 | 65 % | fits alone |
| E1 | 1024 volume writes per block | 1160.2 | 160 % | 15576 | — | — | — | — | 1133.1 | 156 % | ref (per-event cost) |
| E2 | 1024 key-ons per block (64 per voice), plain voices | 7683.0 | 1059 % | 68795 | — | — | — | — | 6046.7 | 833 % | ref (per-event cost) |
| E2b | 1024 key-ons per block, EG chains + slots (C3 patch) | 8649.5 | 1192 % | 76509 | — | — | — | — | 6306.8 | 869 % | ref (per-event cost) |
| E3 | 1024 key-ons per block on carrier of 16-voice chain (16384 triggers) | 94503.2 | 13024 % | 763340 | — | — | — | — | 73255.5 | 10096 % | ref (per-event cost) |
| E4 | 1024 key-offs per block | 979.5 | 135 % | 15167 | — | — | — | — | 963.0 | 133 % | ref (per-event cost) |
| E5 | 1024 SFX triggers per block (overwrite, all voices) | 4681.3 | 645 % | 41268 | — | — | — | — | 4275.6 | 589 % | ref (per-event cost) |
| E6 | 1020 DATA bytes per block into PCM | 875.8 | 121 % | 10832 | — | — | — | — | 838.8 | 116 % | ref (per-event cost) |
| X1 | combined: FM chain, 8-bit 2-sample ping-pong, HP max reso, LFO S&H, 8 slots, send | 1670.9 | 230 % | 12685 | 1105.8 | 152 % | 869.8 | 120 % | 702.2 | **97 %** | **fits** |

Reverb (R1) takes ~560–595 µs per app render (8 blocks); output mix (R2) takes ~125 µs per app render.

### A.5 Realistic Event & Flood Measurements on FM-1 (P1–P6, Flood A–C)

For P1–P3, the core-level scenarios replay the writes `app.c` makes for a note-on, about 15 per voice, once per interrupt (a 16-voice chord re-struck every 5.8 ms). "Steady" is the same voices held with no events. The deadline is **5,804 µs** per interrupt.

| Scenario | Steady mean µs | Baseline max µs | % | Event apply µs | Block after key-on µs | Round 3 max µs | % | Aun 1213225 max µs | % |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| P3 16-voice chord, plain patch | 2868 | 3762 | 65 % | 293 | 1067 | 3496 | 60 % | 3327 | 57 % |
| P2 same, with key-off of the reused voice | 2868 | 3789 | 65 % | 314 | 1081 | 3530 | 61 % | 3354 | 58 % |
| P3 16-voice chord, heavy patch (EG chain, 8 slots, HP max reso, LFO S&H, send) | 4854 | 5693 | 98 % | 293 | 1267 | 5105 | 88 % | 4754 | 82 % |
| P2 same, with key-off | 4854 | 5727 | 99 % | 313 | 1281 | 5138 | 88 % | 4781 | 82 % |
| P3 8 FM pairs, plain | 3728 | 5947 | **102 %** | 285 | 957 | 4351 | 75 % | 3714 | 64 % |
| P3 8 FM pairs, heavy | 6420 | 6998 | **121 %** | 284 | 1213 | 6406 | **110 %** | 5500 | 95 % |
| P3 16-voice FM chain, plain | 9411 | 9830 | **169 %** | 277 | 1268 | 5083 | 88 % | 4040 | 70 % |
| P3 16-voice chord, heavy, 8-bit 2-sample ping-pong | 15652 | 16260 | **280 %** | 293 | 2379 | 5602 | 96 % | 5289 | 91 % |
| P4 CCs and bend on 16 channels over 16 held notes, 1,000 msg/s | 5149 | 5593 | 96 % | 151 | 830 | 3795 | 65 % | 3534 | 61 % |
| P4 same, 3,000 msg/s | 5106 | 6021 | **104 %** | 423 | 1052 | 3916 | 68 % | 3727 | 64 % |
| P4 same, 11,000 msg/s (FM-1 ring limit) | 5160 | 5988 | **103 %** | 459 | 1055 | 4288 | 74 % | 4130 | 71 % |
| P5 program change on 16 channels + 16 notes, every 100 ms | 3125 | 16155 | **278 %** | 751 | 2511 | 6309 | **109 %** | 5986 | **103 %**, 3 xruns |
| P6 bank transfer (SysEx + flash commit) | — | 5667 | 98 %, 3 xruns | 446 | 709 | — | — | 3602 | 62 %, 5 xruns (muted offline swap) |

Progression notes:

- **Round 3** (`6a88a70`): two extra rows not in the baseline run — 8 FM pairs, heavy, 8-bit ping-pong 5,923 µs (**102 %**), and 16-voice FM chain, heavy 6,769 µs (**117 %**).
- **Aun 1213225** (`bbeacf2`): every core scenario fits — 8 FM pairs heavy 95 %, 8-bit ping-pong 93 %; 16-voice FM chain heavy 95 %, 8-bit ping-pong 95 %. Only P5 (**103 %**, `midi_max` 1,961 µs) remained over, from the app layer.
- **`tsc_write_data` DATA-port burst** (`332ef25`): `tsc_upload_hw_patch` and flash bank loads use a single burst call per chunk instead of per-byte `tsc_write_reg`. P5 drops to **4,910–5,153 µs (85–89 %)** with **0 xruns** across 4 runs (`midi_max` 1,075–1,129 µs, down from 1,961 µs). Core scenarios stay unchanged within 3 µs.
- **Muted SysEx bank swap** (`e3c61c0`): P6 is explicitly treated as an offline cartridge swap; playback is muted and live input ignored throughout `syx_rx_active` (matching `msc_active` in USB Disk Mode).
- **Adaptive MIDI receive budget + USB-MIDI NAK backpressure** (`8e4ea31`): `poll_midi_in()` budgets `clamp(5,300 µs - last_render, 200 µs, 1,900 µs)` counting both wall time and deferred `apply_event()` cost (~1 µs per queued core event). Unread messages remain in `fm1-base`'s 64-slot ring; once `< 24` slots remain, `ep1_take()` leaves USB EP1 OUT pending so the SIE NAKs the host while reserving 8 slots for TRS MIDI (31250 baud).

| Post-budget FM-1 Scenario | Max µs | % of deadline | `midi_max` µs | `ev_max` µs | xruns |
| --- | --- | --- | --- | --- | --- |
| P4 controllers 1,000 / 3,000 / 11,000 msg/s | 3514 / 3711 / 4144 | 60.5 / 63.9 / 71.4 % | 143 / 369 / 689 | 85 / 234 / 438 | **0** |
| P5 16 program changes + 16 notes | 4731 | **81.5 %** | 1121 | 719 | **0** |
| Flood A: 132,500 msg/s PC flood over 8 heavy FM pairs (~5,007 µs steady) | 5224 | **90.0 %** | 53 | 166 | **0** |
| Flood B: 111,500 msg/s CC flood over 8 heavy FM pairs (~5,007 µs steady) | 5297 | **91.2 %** | 194 | 118 | **0** |
| Flood C: 64 PCs + 16 notes burst every 100 ms | 4616 | **79.5 %** | 1134 | 713 | **0** |

### A.6 FM-1 Findings & Remaining Open Items

Findings:

- **First block after a key-on.** A key-on puts the voice at sample start (`pos_hi > block_lo` fails), so block 0 takes the per-sample slow path. A 16-voice chord makes that block 957–2,379 µs; the remaining 7 blocks of the interrupt absorb it.
- **FM key-on.** FM pairs add ~2.2 ms to a re-struck chord against ~0.9 ms for plain voices on the baseline core, because both restarted modulator and carrier take slow paths.
- **App-layer writes (P4, P5).** Each `PLAT_FAR(tsc_write_reg)` in the interrupt cost ~0.77 µs (vs ~32–80 core instructions), and one outer `plat_lock` did not change `midi_max` (1,975 µs), pointing at far-call and XIP app-code overhead. Replacing the 69 per-byte writes in `tsc_upload_hw_patch` with one `tsc_write_data` burst call cut `midi_max` by ~830 µs (1,961 µs → 1,075–1,129 µs) and brought P5 under 90 % with 0 xruns.
- **Deferred apply cost under floods.** Because `tsc_write_data` queues a 65-byte patch in ~10 µs while `apply_event()` takes ~0.82 µs per byte (~57 µs), wall-time-only budgeting allowed a 125k msg/s PC flood over heavy FM pairs to queue >700–1,024 events inside a 150 µs budget (10 xruns). Adding `midi_ev_count * 1 µs` to the budget cost brought Flood A down from 5,806 µs (10 xruns) to 5,224 µs (90.0 %, 0 xruns).
- **P6 (offline cartridge swap).** The 5–6 xruns during SysEx bank transfer came from main-loop NOR flash sector erases (`plat_data_erase`, 8–17 ms with interrupts and XIP off). Because overwriting the bank replaces the cartridge's PCM and patches anyway (`BEGIN` already called `app_panic()`), SysEx transfer mutes playback and ignores live input throughout `syx_rx_active` (matching `msc_active`), avoiding `FM1B_ERASE_SLICED` RAM overhead.

Still open on FM-1 (individual isolation measurements; all combined realistic scenarios fit):

- Individual app-layer breakdowns A1–A6, A9–A10, A12
- O7, O9 isolated
- M3, M5, M6 isolated

---

## Appendix B: RP2350 firmware instruction counts

### B.1 Reproduction and limits

Build the three release images from the repository root, then run the
[profiler](../tools/profile_rp2350.py) with Unicorn and pyelftools.

```bash
for name in rp2350b_fc pico2_eval rp2350b_msx; do
    third_party/aun/target/release/aun build --release "aun/$name.aun" -o "target/aun-${name//_/-}"
done
python3 tools/profile_rp2350.py fc pico msx
```

The 150 MHz clock supplies **100,000 cycles per 32 samples**. The table
counts Thumb instructions executed in Unicorn for a single block per
scenario with Aun `1c6ec07` (4 modulation slots / 64-byte patches, 0 XIP
instruction execution across all three targets). The profiler marks blocks requiring more
than one instruction per cycle with `IPC>1`. Cortex-M33 supports limited
dual issue for some 16-bit pairs. Branches, memory latency, contention,
DMA stalls and division can reduce throughput. Counts on either side of
100,000 need hardware timing to establish whether a block fits.

The input stage includes register writes and sequencer processing on FC
and Pico 2. MSX inlines its queue, so the harness calls its event handler
directly after opening the block snapshot. Each run includes the DSP,
reverb and all three ΣΔ channels with the previous PWM transfer already
complete. On FC and MSX it also includes the copy of the telemetry (and,
on MSX, the voice registers) into the page the host reads; the table in
B.2 predates this column. USB polling, Core 1, the inter-core queue and
the outer loop are excluded. The XIP columns in the tool count instruction executions
and data reads separately. The harness also checks that releasing
alternating voices clears the corresponding held flags. The FC test
compares 512 blocks of three-channel PCM against a digest of the Rust
reference (`tsc-synth`). Four voices release after 64 blocks so the comparison
includes the reverb tail.

### B.2 Instructions per block

The oscillator rows use a 48 kHz sample at A4 unless otherwise indicated.
O10 and O13 use note 127. O14 and X1 use eight FM pairs.
X1 combines a two-sample 8-bit ping-pong loop, FM pairs, HP, three EGs,
eight slots, S&H LFO and send. Rows without a voice count use 16 voices.
These are reproducible examples of the catalog paths. Other combinations,
isolated control paths and sustained floods still need coverage.

| Case | FC | Pico 2 | MSX |
| --- | ---: | ---: | ---: |
| idle | 28,176 | 28,104 | 28,122 |
| O1/1 | 30,044 | 29,973 | 29,991 |
| O1/4 | 35,648 | 35,580 | 35,598 |
| O1/8 | 43,474 | 43,410 | 43,428 |
| O1/12 | 51,405 | 51,345 | 51,363 |
| O1/16 | 59,130 | 59,074 | 59,092 |
| O2 | 66,034 | 65,994 | 66,012 |
| O3 | 67,536 | 67,288 | 67,306 |
| O4 | 65,680 | 65,640 | 65,658 |
| O5 | 65,680 | 65,640 | 65,658 |
| O10 | 65,744 | 65,704 | 65,722 |
| O13 | 58,305 | 58,249 | 58,267 |
| O14 | 68,345 | 68,201 | 68,219 |
| F1 | 71,517 | 71,461 | 71,479 |
| F2 | 71,567 | 71,511 | 71,529 |
| F3 | 75,725 | 75,669 | 75,687 |
| Notch | 75,305 | 75,249 | 75,267 |
| M2 | 61,128 | 61,072 | 61,090 |
| M4 | 65,508 | 65,468 | 65,358 |
| X1 | 90,242 | 89,661 | 89,687 |
| P1 | 102,462 | 101,427 | 101,237 |
| P2 | 101,856 | 100,820 | 100,614 |
| P3 | 62,805 | 62,679 | 62,473 |
| P4 | 70,493 | 70,149 | 69,655 |
| P5 | 61,258 | 61,132 | 61,102 |
| P6 | 62,259 | 62,173 | 61,209 |
| SMF-wait | 59,956 | 59,900 | — |
| SMF-8 | 54,264 | 54,054 | — |
| SMF-return | 61,560 | 61,504 | — |

P1 starts 2 heavy HP notes with cold patch snapshots over 14 active voices (reaching 16). P2 releases and
rekeys 2 notes using the cached snapshots over 16 active voices. P3
retriggers 2 plain notes. Each note uses 12 parameter writes plus key-on.
P4 issues four control writes per voice across all 16 voices. P5 writes patch and key-on for 2 voices.
P6 writes a 42-byte PCM burst through the DATA port. These are
register-level loads, separate from the MIDI parser and bank CRC cost.
P5 writes the current patch number again. A real program change to a
different patch requires a fresh copy. On Pico 2, snapshot reuse saves
6,544 instructions in P2, P3 and P5 compared with the same compiler
without caching. Cold P1 costs 416 additional instructions.
Run `python3 tools/test_rp2350_patch_cache.py` to check reuse and
invalidation against the compiled FC image.

SMF-wait holds 16 voices while waiting for a delta. SMF-8 starts eight
notes on channel 16 over eight held voices. SMF-return jumps from B to A
across a page boundary after both original pages have been evicted.
The model completes each prefetch before the next block. The jump takes
1,902 instructions in the sequencer versus 287 for waiting, with no new
DMA request on the jump.

### B.3 Pico 2 hardware cycles

[`pico2_bench`](../aun/pico2_bench.aun) runs the same scenarios on a
Pico 2 at 150 MHz and records DWT cycle counts per stage. The table lists
the maximum of eight blocks with Core 1 running USB, against the budget of
100,000 cycles per block. Run `tools/swd_bench.sh
target/aun-pico2-bench/pico2_bench.elf 512 0x2007E000` and decode the
dump with `tools/pico2_bench_report.py`.

| Case | Events | Render | ΣΔ | Total | Budget |
| --- | ---: | ---: | ---: | ---: | ---: |
| idle | 73 | 15,071 | 19,255 | 34,399 | 34.4 % |
| O1/1 | 73 | 17,214 | 19,257 | 36,544 | 36.5 % |
| O1/4 | 73 | 23,645 | 19,258 | 42,976 | 43.0 % |
| O1/8 | 73 | 32,836 | 19,256 | 52,165 | 52.2 % |
| O1/12 | 73 | 42,177 | 19,255 | 61,505 | 61.5 % |
| O1/16 | 73 | 51,169 | 19,255 | 70,497 | 70.5 % |
| O2 | 73 | 60,797 | 19,258 | 80,128 | 80.1 % |
| O3 | 73 | 62,730 | 19,258 | 82,061 | 82.1 % |
| O4 | 73 | 60,203 | 19,259 | 79,535 | 79.5 % |
| O5 | 73 | 60,149 | 19,259 | 79,481 | 79.5 % |
| O10 | 73 | 60,309 | 19,258 | 79,640 | 79.6 % |
| O13 | 73 | 54,720 | 19,257 | 74,050 | 74.0 % |
| O14 | 73 | 63,252 | 19,258 | 82,583 | 82.6 % |
| F1 | 73 | 66,281 | 19,256 | 85,610 | 85.6 % |
| F2 | 73 | 66,845 | 19,254 | 86,172 | 86.2 % |
| F3 | 73 | 71,049 | 19,258 | 90,380 | 90.4 % |
| Notch | 73 | 70,387 | 19,259 | 89,719 | 89.7 % |
| M2 | 73 | 53,402 | 19,255 | 72,730 | 72.7 % |
| M4 | 2,029 | 56,598 | 19,255 | 77,882 | 77.9 % |
| X1 | 73 | 90,000 | 19,259 | 109,332 | 109.3 % |
| P1 | 4,831 | 98,855 | 19,258 | 122,944 | 122.9 % |
| P2 | 4,196 | 98,880 | 19,259 | 122,335 | 122.3 % |
| P3 | 3,967 | 52,466 | 19,257 | 75,690 | 75.7 % |
| P4 | 7,888 | 57,999 | 19,257 | 85,144 | 85.1 % |
| P5 | 1,317 | 52,474 | 19,256 | 73,047 | 73.0 % |
| P6 | 5,780 | 51,000 | 19,255 | 76,035 | 76.0 % |

Register writes apply inside `chip_write_reg`, so the Events column holds
the whole cost of the P-case writes and key-ons.

The table predates the later key-on work. At `d69e8e6` (2026-12-19, Aun
`5820324`, 8 key-ons per block) all 26 scenarios measured under 100 % on
the same board: P1 98.7 %, P2 99.3 %, X1 85.6 %, F3 71.8 %, P5 61.1 %,
P3 61.0 %, O1/16 54.9 % and idle 24.5 %. Dividing these by the profiler
counts of that revision gives 1.11 to 1.14 cycles per instruction, which
is the `EST_CPI` of the profiler. The telemetry added afterwards
(`f0b6a2d`) has not been measured on hardware.

### B.4 Findings

- FC steady O1/16 takes 12 instructions for input, 42,683 for synthesis
  and 16,435 for ΣΔ (59,130 total). All steady-state cases (`O*`, `F*`,
  `M*`, `X1`) and realistic event cases (`P3`–`P6`, `SMF-*`) now fit
  under 100,000 instructions; only `P1`/`P2` (16 full-feature non-FM
  voices with 2-note key-on) sit just above 100k (~104k).
- XIP instruction execution is 0 across FC, Pico 2, and MSX (`aun#654`
  fixed SRAM placement propagation; FC shares `SramCode` via
  `#[swap_boundary(SramCode)]` `Synth`/`Game` overlays).
- The ARM backend lowers the key-on rate division to two UDIVs, the
  signed 16-bit saturating cast to SSAT and the FDN feedback multiply-add
  to SMMLA. The Catmull-Rom taps do not use the dual 16-bit SMUAD/SMLAD
  ([aun#658](https://github.com/toyoshim-i/aun/issues/658)).
- B.3 covers Pico 2 only. On the FC and MSX boards, still measure the
  Core 0 interval up to the PWM wait, late DMA restarts, bus and USB
  traffic and concurrent Flash transfers.
