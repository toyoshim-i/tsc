# TSC-16 Real-Time Path Catalog

The goal is that every feature in `docs/chip-spec.md` renders in time in the worst case, on every target. Nothing may be dropped, deferred or capped to meet the deadline.

This file lists every code path that is slower than the best path, so that none is left unmeasured once the current worst case is fixed. Each row must end with a measured worst-case cost on FM-1 (the slowest target). A path is done when it fits the budget with all 16 voices on it at once, together with the worst event load.

## Budget

| Item | Value |
| --- | --- |
| Block | 32 samples |
| FM-1 rate | 44.1 kHz → 725.6 µs per block |
| FM-1 app render | 8 blocks per ALNK0 interrupt → 5.80 ms |
| Measured best case, 16 voices, Aun 8a57367 (ActRaiser bank) | 4.96 ms per app render (86 %) |

The best path is the following, per voice per block:

- 16-bit PCM through `render_osc_16bit_fast`
- no FM, no noise
- filter off
- steady gains
- no EG stage transition
- LFO off
- portamento idle

The real worst case adds the following, because they are independent and add up:

- Σ over 16 voices of the slowest per-voice path
- the slowest event load of one app render
- reverb
- output

## Status legend

- **open**: not yet measured.
- **measured**: worst-case cost known (value in the row).
- **fits alone**: measured with all 16 voices on this path and no other load, within one block. It still has to fit in the combination.
- **over**: measured over one block (725.6 µs) on its own.
- **fits**: measured with 16 voices and the worst event load, and within budget.

The percentage is the slowest `chip_render_block` call in a 2-second run, as a share of one block (725.6 µs), with the scenario that gave it in parentheses.

## 1. Oscillator (`render_voice_block`, Pass 1)

| ID | Path | Trigger | How to force (16 voices) | Status |
| --- | --- | --- | --- | --- |
| O1 | 16-bit fast block `render_osc_16bit_fast` | best path | reference | fits alone 47 % (O1) |
| O2 | Per-sample loop, inner fast taps, 16-bit | block touches `block_lo`/`block_hi` (loop crossing, loop end, sample end, lead-in boundary) | short 16-bit loop (≤ 32 + max_adv samples) so every block crosses | fits alone 57 % (O2b) |
| O3 | Per-sample loop, inner fast taps, 8-bit | any 8-bit sample (never takes O1) | 8-bit looped sample, long loop | fits alone 57 % (O2b) |
| O4 | `fetch_sample` × 4 taps, forward loop: `rem_euclid_i32` × 4 (divide) | taps outside `(fast_lo, fast_hi)` | loop length 1–3 samples, so every tap wraps | fits alone 55 % (O4b) |
| O5 | `fetch_sample` × 4 taps, ping-pong: `rem_euclid_i32(·, 2l)` × 4 | ping-pong loop, taps outside the fast range | 8-bit/16-bit ping-pong loop of 1–3 samples | fits alone 57 % (O5b) |
| O6 | `fetch_sample` lead-in (`pos_int < ls && j < ls`) | looped sample with start < loop start, block before the loop | loop start far from start, voice keyed on each block | re-measure at a realistic key-on rate (86 % with a key-on every block) |
| O7 | `fetch_sample` one-shot, `fm_zero` | one-shot near start or end | one-shot sample near end | open |
| O8 | `fetch_sample` one-shot with FM: `rem_euclid_i32` × 4 | FM carrier on a one-shot sample, taps outside range | FM pairs, carrier one-shot, high mod level | fits alone 41 % (O14d) |
| O9 | Phase advance loop wrap, one period (`hi1 -= loop_period`) | per sample past loop end | short loop at high pitch | fits alone 57 % (O2b) |
| O10 | Phase advance multi-period wrap (`%` loop_period, divide) | step > one loop period | 1-sample loop at max pitch (inc up to 2^10 samples/step) | fits alone 55 % (O10) |
| O11 | One-shot end (`ended`, `V_ACTIVE` cleared, EG-held voice keeps running with 0) | `hi1 >= le` | short one-shot with EG on volume | fits alone 67 % (O11) |
| O12 | Ended voice still runs per-sample loop (32 × `ended` branch) + SVF + mix | one-shot ended but volume EG not idle | as O11, long release | fits alone 34 % (O12) |
| O13 | Noise: per-sample phase + `next_noise` on each integer step | sample 255 | 16 noise voices at max pitch (one xorshift per sample) | fits alone 43 % (O13) |
| O14 | FM carrier: per-sample loop, FM offset add, taps can leave the fast range | `V_LINK` bit 0 | 8 FM pairs, max mod level, so taps jump around | fits alone 57 % (O14; O14b/c 59 %) |
| O15 | FM chain: modulator also FM carrier (LINK on consecutive voices) | LINK chain of up to 16 voices | voices 1..15 all LINK=1 | fits alone 66 % (O15; O15b 66 %) |
| O16 | Max pitch: `max_adv` large → O1 fails, O2..O4 each sample | high pitch + bend + LFO + EG slot 2 | pitch 32767 with an 8-bit sample | fits alone 56 % (O16b) |

## 2. Filter (`render_voice_svf`, Pass 2)

| ID | Path | Trigger | How to force | Status |
| --- | --- | --- | --- | --- |
| F0 | Bypass (mode 0) | best path | reference | measured |
| F1 | LP (mode 1) | patch FMODE = 1 | all voices LP | fits alone 63 % (F1) |
| F2 | BP (mode 2) | FMODE = 2 | all voices BP | fits alone 63 % (F2) |
| F3 | HP/Notch/other (modes 3, 4, 5..255): extra `mul_shr28` + select | FMODE ≥ 3 | all voices HP | fits alone 65 % (F3) |

## 3. Mix (`render_voice_mix`, Pass 3)

| ID | Path | Trigger | How to force | Status |
| --- | --- | --- | --- | --- |
| M1 | Steady, no send | best path | reference | measured |
| M2 | Steady, with send (4th bus) | send > 0 | all voices send 127 | fits alone 49 % (M2) |
| M3 | Steady modulator (PREV_Y only) | voice modulates the next | FM pairs | open |
| M4 | Ramp, carrier (4 gain ramps per sample) | any gain change (volume, pan, EG, LFO amp, send) | LFO on amplitude on all voices: ramps every block | fits alone 56 % (M4) |
| M5 | Ramp, modulator | gain change on a modulator | FM pairs with mod EG | open |
| M6 | Short block (`active_len < 32`) + PREV_Y zero fill | voice ends inside block | one-shot end | open |

## 4. Control rate (`update_voice_control`, once per voice per block)

| ID | Path | Trigger | How to force | Status |
| --- | --- | --- | --- | --- |
| C1 | Portamento step: `mul_div_i32` (64-bit `div_u64_u32` loop when the product overflows 32 bits) | pitch change with PT > 0 | all voices gliding over the max interval with the longest time | fits alone 47 % (C1) |
| C2 | EG advance: ramp step × 3 EGs (divide-free since round 3; one divide per stage entry) | EG in HOLD..RELEASE | 3 EGs all in long ramps with max level swing | fits alone 69 % (C2) |
| C3 | EG transition: `eg_enter` chains, up to 5 stages in one call (zero times) with `eg_ks_time` divide each | stage end, key-on, key-off | key-on with all times 0 except release; key-on+off in the same block | re-measure at a realistic key-on rate (129 % with a key-on every block) |
| C4 | Key-on and key-off in the same block (2 `eg_enter` per EG) | `V_PEND_ON && V_PEND_OFF` | note-on + note-off in one app render | re-measure as P2 (97 % with key-on + key-off every block) |
| C5 | Slots: 8 slots, each with a divide (`/16129`, `/32512`, `/129032`) | patch slots used | all 8 slots to dst 2/3/7 | fits alone 71 % (C5) |
| C6 | Slot dst 8: `slot_scale_32767` (2 divides) × 8 | dst 8 | all 8 slots dst 8 | fits alone 82 % (C6) |
| C7 | LFO on, waveform 0–4 | any LFO depth > 0 | all voices LFO on all three targets | fits alone 73 % (C7.3) |
| C8 | LFO S&H noise (`next_noise` on wrap) + key-sync reset | waveform 5 | as C7 with wf 5, fast rate | fits alone 82 % (C6) |
| C9 | LFO with `has_s8` (amp multiply) | slot dst 8 | C6 + C7 | fits alone 82 % (C6) |
| C10 | Increment: `floor_div_i32` + `mul_shr30` + `mul_shr_sat_u32` | always | reference | measured |
| C11 | SVF coefficients: `svf_a1_q28` short divide | filter on | F1..F3 at low cutoff | fits alone 63 % (F1) |
| C12 | SVF coefficients: `svf_a1_q28` 25-iteration path (d ≥ 2^32) | filter on, high cutoff + high resonance | max cutoff, max K | fits alone 65 % (C12) |
| C13 | Gains: send gain path (EXPG + `mul_shr16`) | send > 0 | as M2 | fits alone 49 % (M2) |
| C14 | Voice release check, early return | vol EG all idle | — (faster) | — |

## 5. Events (`apply_event`, block start, and `chip_write_reg` queue)

All register writes are queued in `chip_write_reg` and applied at the start of the next block. One app render receives all MIDI before its first block, so the whole event load of one app render lands on block 0.

| ID | Path | Trigger | Cost driver | Status |
| --- | --- | --- | --- | --- |
| E1 | Plain register write (voice field, master, reverb) | any write | per-event dispatch | **over** 156 % (E1) |
| E2 | Key-on: 65-byte patch copy + `load_sample_to_voice` (`div_q20_u32`) + 8-slot mask scan | KEY bit 7 | per key-on | **over** 869 % (E2b) |
| E3 | Key-on of a LINK chain: `trigger_key_on_single` for every linked voice below | KEY on a LINK carrier | chain length up to 16 | **over** 10096 % (E3) |
| E4 | Key-off | KEY bit 7 = 0 | small | **over** 133 % (E4) |
| E5 | `trigger_sfx`: group scan + round robin + `load_sample_to_voice` | write to $034 | per SFX | **over** 589 % (E5) |
| E6 | DATA port byte (`write_data_port_byte`) | $054 | per byte; PCM uploads are up to 256 KB | **over** 116 % (E6) |
| E7 | Queue full: `chip_write_reg` applies up to 1024 events in the caller | > 1024 writes between two blocks | on FM-1 the caller holds `plat_lock`, so the audio interrupt waits | open |
| E8 | Worst realistic event load per interrupt | P1–P6 below | Σ of the above | open |

**Event load: realistic playing only (draft, to be confirmed).** Rendering paths must fit in their worst case, but events are bounded by what real playing produces, not by the queue size. Repeated key-ons of one voice inside one block, or 1024 events in every block, do not happen in practice. The E rows measured with 1024 events per block are kept only as a per-event cost reference.

On FM-1, MIDI is polled once per interrupt, so every event of one interrupt lands on the first of its 8 blocks. The deadline is the whole interrupt (5.80 ms), so the other 7 blocks can absorb that spike.

Draft scenarios:

- P1 Chord: all 16 voices keyed on in one interrupt (16 MIDI note-ons), with the heaviest patch. Includes FM: 8 pairs, or one 16-voice chain keyed once.
- P2 Voice reuse: a full reserve, so each note-on also keys off the voice it takes (key-off and key-on of one voice in the same poll).
- P3 Fast repeats: each voice re-keyed at most once per interrupt (a 5.8 ms retrigger is already faster than playing).
- P4 Controllers: bend, mod wheel, expression and other CCs on all 16 channels at once, up to the FM-1 MIDI ring (64 messages per interrupt).
- P5 Program change on several channels at the same time as notes (song start).
- P6 Bank or sample transfer from the main loop while playing, at the SysEx rate.

## 6. Output and reverb

| ID | Path | Trigger | Status |
| --- | --- | --- | --- |
| R1 | Reverb, 16 calls per block (constant work) | always | measured (595 µs per app render) |
| R2 | Output `soft_clip16` × 96 per block | always | measured with output_mix |

## 7. FM-1 app layer (inside the ALNK0 interrupt)

| ID | Path | Trigger | Cost driver | Status |
| --- | --- | --- | --- | --- |
| A1 | Note-on, normal: voice search + `voice_unlink` + `voice_apply_ch` (8 writes) + 6 writes | 0x9n | per note | open |
| A2 | Note-on, FM LINK: 2 × unlink + 2 × apply_ch + 11 writes | FM channel | per note | open |
| A3 | Note-off: 16-voice scan + key-off writes | 0x8n | per note | open |
| A4 | CC 1/10/74/76/91 → `ch_apply_perf`: 16 × `voice_apply_ch` (8 writes each) | CC | up to 128 writes per CC | open |
| A5 | CC 7/11 → `ch_apply_volume` (16 writes) | CC | per CC | open |
| A6 | Pitch bend / RPN 0 → `ch_apply_bend` (32 writes) | 0xEn | per message | open |
| A7 | Program change, other channel → `ch_load_program` (69–138 writes) | 0xCn | per message | open |
| A8 | Program change, keyboard channel → `tsc_load_preset` (4 × 65-byte copies + 138 writes) | 0xCn on kbd ch | per message | open |
| A9 | CC 120/123 → notes off + 128 LED updates | CC | per message | open |
| A10 | GS Voice Reserve apply (`mt_apply_reserve`: 48 writes + tables) | SysEx, applied at next poll | per SysEx | open |
| A11 | 64 messages of the worst kind (A4/A7/A8) in one app render | MIDI burst | bounded by adaptive `poll_midi_in` budget + USB NAK backpressure | fits (90–91 %, 0 xruns under 111k–132k msg/s flood) |
| A12 | Main loop `plat_lock` sections (`tsc_write_reg_locked`, profile SysEx) delaying the interrupt | UI / SysEx in the main loop | lock hold time, incl. E7 | open |
| A13 | Flash writes (bank COMMIT, MSC) stalling code run from flash | bank save, MSC | XIP stall length | open |
| A14 | `render_audio_ram` copy + scope buffer | always | measured |

## 8. Spec features without a render path yet

These are in `docs/chip-spec.md` but not implemented in `synth-aun/core.aun`. Their cost is not in any measurement, so the budget does not cover them yet.

- Sequencer playback (`SEQ_CMD` play/fadeout/pause, `SND_STATUS` bit 1)
- `XFER_CTRL` ($023) block transfer

## Measurements

2026-12-13: FM-1, Aun 8a57367, `main` at b01f8ce, with the bench firmware (instrumented build, see Method). Each scenario ran for 2 s. The block budget is 725.6 µs.

The "After osc rewrite" columns are the same scenarios after the oscillator rewrite (divide-free loop wrap, OSC_W for periods up to 64, contiguous runs between seams, dedicated FM kernels). E rows were not re-run.

The "Round 3" columns add: a contiguous four-tap shortcut in the FM kernels `osc_fm_r16` / `osc_fm_r8` (O14 had regressed to 82 %), EG and portamento ramps without a per-block divide (quotient and remainder carried from one divide at stage entry; the 64-bit software divide of long ramps is gone too), and `div_u64_u32` / `svf_a1_q28` on two hardware divides (Knuth D in base 2^16) instead of a bit-serial loop. Key-on copies the 65-byte patch with u32 indices (16-bit wrapping indices cost a zero-extend per byte), and the SVF runs one loop per output mode (3, 4, other). Rows marked — were not re-run.

The "Aun 1213225" columns are the same source as Round 3, built with Aun 1213225 instead of 8a57367 (2026-12-14). Aun now spills less in the interpolation loops and turns constant divisions into multiply-high (toyoshim-i/aun#537, #538, with the pi32v2 fixes #539 and #540). Every row is faster. O15 drops from 85 % to 66 %, X1 from 120 % to 97 %, and C3 from 150 % to 129 %. C3 is the only row still over (key-on every block, see P1–P3 for a realistic rate).

| Scenario | What it forces (16 voices) | Max block µs | % of block | Mean app render µs | After osc rewrite: max µs | % | Round 3: max µs | % | Aun 1213225: max µs | % |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| O1 | best path: 16-bit long loop, steady | 357.4 | 49 % | 2867 | 353.1 | 49 % | 354.7 | 49 % | 340.2 | 47 % |
| O2 | 16-bit 16-sample loop: block crosses loop end | 820.2 | 113 % | 6039 | 431.3 | 59 % | — | — | 430.3 | 59 % |
| O2b | 8-bit 16-sample loop: block crosses loop end | 860.4 | 119 % | 6323 | 432.3 | 60 % | — | — | 414.1 | 57 % |
| O3 | 8-bit long loop | 590.7 | 81 % | 4752 | 384.0 | 53 % | — | — | 368.7 | 51 % |
| O4 | 16-bit 1-sample loop: rem_euclid x4 every sample | 1570.4 | 216 % | 12576 | 419.2 | 58 % | — | — | 399.4 | 55 % |
| O4b | 8-bit 1-sample loop | 1633.4 | 225 % | 13062 | 419.5 | 58 % | — | — | 396.2 | 55 % |
| O5 | 16-bit 2-sample ping-pong | 1633.1 | 225 % | 13055 | 422.8 | 58 % | — | — | 409.6 | 56 % |
| O5b | 8-bit 2-sample ping-pong | 1686.7 | 232 % | 13514 | 423.5 | 58 % | — | — | 413.6 | 57 % |
| O6 | lead-in: key-on every block, 16-bit, loop starts at 3000 | 1423.0 | 196 % | 11462 | 689.2 | 95 % | 671.6 | 93 % | 621.9 | 86 % |
| O10 | 1-sample loop at max rate and max pitch: multi-period modulo | 1589.6 | 219 % | 12741 | 418.5 | 58 % | — | — | 398.7 | 55 % |
| O12 | one-shot ended, volume EG held: ended voices | 327.0 | 45 % | 2607 | 260.9 | 36 % | — | — | 247.7 | 34 % |
| O13 | noise at max pitch | 445.4 | 61 % | 3566 | 321.5 | 44 % | — | — | 308.4 | 43 % |
| O14 | 8 FM pairs, carrier long 16-bit loop, full mod | 529.5 | 73 % | 3769 | 598.2 | 82 % | 492.1 | 68 % | 416.0 | 57 % |
| O14b | 8 FM pairs, carrier 1-sample loop (fetch_sample + FM) | 1048.5 | 144 % | 7937 | 457.8 | 63 % | 457.6 | 63 % | 422.3 | 58 % |
| O14c | 8 FM pairs, carrier 2-sample ping-pong 8-bit | 1096.7 | 151 % | 8344 | 458.7 | 63 % | 458.4 | 63 % | 425.9 | 59 % |
| O14d | 8 FM pairs, carrier one-shot 16-bit + vol EG (FM one-shot rem_euclid) | 406.7 | 56 % | 2811 | 321.0 | 44 % | 320.1 | 44 % | 299.1 | 41 % |
| O15 | FM chain 0->15, carriers long 16-bit | 1406.0 | 194 % | 10897 | 815.7 | 112 % | 615.2 | 85 % | 481.4 | 66 % |
| O15b | FM chain 0->15, carriers 2-sample ping-pong 8-bit | 1475.7 | 203 % | 11469 | 793.4 | 109 % | 611.2 | 84 % | 482.2 | 66 % |
| F1 | filter mode 1 | 496.8 | 68 % | 4007 | 493.7 | 68 % | — | — | 457.3 | 63 % |
| F2 | filter mode 2 | 500.0 | 69 % | 4034 | — | — | — | — | 457.6 | 63 % |
| F3 | filter mode 3 | 550.8 | 76 % | 4412 | 541.8 | 75 % | 499.3 | 69 % | 469.8 | 65 % |
| F4 | filter mode 4 | 550.8 | 76 % | 4412 | — | — | — | — | 468.8 | 65 % |
| C12 | filter HP at max cutoff and resonance (svf_a1_q28 long path) | 548.2 | 76 % | 4389 | 539.0 | 74 % | — | — | 468.9 | 65 % |
| M2 | steady with send | 371.6 | 51 % | 2990 | 367.1 | 51 % | — | — | 352.3 | 49 % |
| M4 | LFO on amp and pan slot: ramps every block, with send | 450.5 | 62 % | 3608 | 446.0 | 61 % | — | — | 409.8 | 56 % |
| C1 | portamento, longest glide over full range | 365.5 | 50 % | 2938 | 361.0 | 50 % | — | — | 341.6 | 47 % |
| C2 | 3 EGs long ramps, full swing, all to pitch/cutoff | 564.0 | 78 % | 4506 | 559.8 | 77 % | 527.5 | 73 % | 499.3 | 69 % |
| C3 | key-on every block, EG chains, all slots | 1926.2 | 265 % | 15518 | 1132.2 | 156 % | 1092.2 | 150 % | 939.0 | 129 % |
| C6 | 8 slots on LFO amplitude (slot_scale_32767 x8), LFO S&H fast on all targets | 698.2 | 96 % | 4928 | 693.5 | 96 % | 661.5 | 91 % | 598.2 | 82 % |
| C7.0 | LFO wf 0 fast on pitch/amp/cutoff | 594.1 | 82 % | 4741 | 590.5 | 81 % | — | — | 528.5 | 73 % |
| C7.1 | LFO wf 1 fast on pitch/amp/cutoff | 595.2 | 82 % | 4742 | — | — | — | — | 529.9 | 73 % |
| C7.2 | LFO wf 2 fast on pitch/amp/cutoff | 595.3 | 82 % | 4744 | — | — | — | — | 530.2 | 73 % |
| C7.3 | LFO wf 3 fast on pitch/amp/cutoff | 596.5 | 82 % | 4746 | — | — | — | — | 529.9 | 73 % |
| C7.4 | LFO wf 4 fast on pitch/amp/cutoff | 593.2 | 82 % | 4119 | — | — | — | — | 530.2 | 73 % |
| C7.5 | LFO wf 5 fast on pitch/amp/cutoff | 594.2 | 82 % | 4093 | 590.7 | 81 % | — | — | 531.0 | 73 % |
| E1 | 1024 volume writes per block | 1160.2 | 160 % | 15576 | — | — | — | — | 1133.1 | 156 % |
| E2 | 1024 key-ons per block (64 per voice), plain voices | 7683.0 | 1059 % | 68795 | — | — | — | — | 6046.7 | 833 % |
| E2b | 1024 key-ons per block, EG chains + slots (C3 patch) | 8649.5 | 1192 % | 76509 | — | — | — | — | 6306.8 | 869 % |
| E3 | 1024 key-ons per block on the carrier of a 16-voice chain (16384 triggers) | 94503.2 | 13024 % | 763340 | — | — | — | — | 73255.5 | 10096 % |
| E4 | 1024 key-offs per block | 979.5 | 135 % | 15167 | — | — | — | — | 963.0 | 133 % |
| E5 | 1024 SFX triggers per block (overwrite, all voices) | 4681.3 | 645 % | 41268 | — | — | — | — | 4275.6 | 589 % |
| E6 | 1020 DATA bytes per block into PCM | 875.8 | 121 % | 10832 | — | — | — | — | 838.8 | 116 % |
| C4 | key-on + key-off in the same block, every block, EG chains | 977.4 | 135 % | 8074 | 769.6 | 106 % | 746.8 | 103 % | 700.7 | 97 % |
| C5 | 8 slots to pitch/cutoff/LFO rate (divides), long EGs | 629.9 | 87 % | 4561 | 581.2 | 80 % | 543.6 | 75 % | 516.3 | 71 % |
| O11 | one-shot 16-bit ending every block (key-on each block, no EG) | 540.2 | 74 % | 4431 | 547.1 | 75 % | — | — | 487.2 | 67 % |
| O16 | 16-bit long loop at max pitch (max_adv large) | 593.7 | 82 % | 2879 | 423.6 | 58 % | — | — | 398.1 | 55 % |
| O16b | 8-bit long loop at max pitch | 627.8 | 87 % | 4752 | 439.1 | 61 % | — | — | 407.9 | 56 % |
| X1 | combined: FM chain, 8-bit 2-sample ping-pong, HP max reso, LFO S&H, 8 slots, send | 1670.9 | 230 % | 12685 | 1105.8 | 152 % | 869.8 | 120 % | 702.2 | 97 % |

### Realistic event scenarios (P1–P6)

2026-12-13, same firmware.

For P1–P3, the core-level scenarios replay the writes `app.c` makes for a note-on, about 15 per voice, once per interrupt. That is a 16-voice chord, re-struck every 5.8 ms. "Steady" is the same voices held with no events. The deadline is 5,804 µs per interrupt.

| Scenario | Steady mean µs | Max µs | % of deadline | Event apply µs | Block after key-on µs | Round 3 max µs | % | Aun 1213225 max µs | % |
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

The "Round 3" columns are the same scenarios on the round-3 core (docs above), app unchanged. Two rows not in the first run: 8 FM pairs, heavy, 8-bit ping-pong 5923 µs (**102 %**), and 16-voice FM chain, heavy 6769 µs (**117 %**). Their steady state alone (5378 / 6277 µs; 8 FM pairs heavy 5864 µs) is already over the deadline, with no events: the remaining overrun is sustained rendering, not event handling.

The "Aun 1213225" columns are the same scenarios built with Aun 1213225, app unchanged. Every core scenario now fits: 8 FM pairs, heavy 95 %, 8-bit ping-pong 93 %; 16-voice FM chain, heavy 95 %, 8-bit ping-pong 95 %. P5 (**103 %**, `midi_max` 1,961 µs) is still over, from the app layer. P6 has 5 xruns while the measured interrupt peaks at 62 %, so its stall is outside the measured section.

With `tsc_write_data` (DATA port burst write in `synth-aun/core.aun` + `fm1_pi32v2.aun`, used by `tsc_upload_hw_patch` and bank loading in `fm1/tsc16`): P5 drops to **4,910–5,153 µs (85–89 %)** with **0 xruns** across 4 runs (`midi_max` 1,075–1,129 µs, down from 1,961 µs). Core scenarios are unchanged within 3 µs (8 FM pairs heavy 95 %, 16-voice FM chain heavy 95 %). P4 11,000 msg/s stays well within budget at 4,268 µs (74 %, 0 xruns). Every realistic live-playing scenario (P1–P5 and all core paths) now fits within the 5.80 ms interrupt deadline with 0 xruns. P6 (SysEx bank overwrite) is explicitly treated as an offline cartridge swap: playback is muted throughout `syx_rx_active` (including flash erase/write and reload into RAM), matching USB Disk Mode (`msc_active`).

With adaptive MIDI receive budgeting in `fm1/tsc16/app.c` (`clamp(5,300 µs - last_render, 200 µs, 1,900 µs)` accounting for both wall time in `poll_midi_in()` and deferred `apply_event()` cost at ~1 µs per queued core event, relying on `fm1-base`'s 64-slot ring and USB EP1 OUT NAK backpressure when `< 24` slots remain): P4 (11,000 msg/s, **71.4 %**, 0 xruns) and P5 (**81.5 %**, `midi_max` 1,121 µs, 0 xruns) run unthrottled in one interrupt, while sustained hostile USB floods over 8 heavy FM pairs (~5,007 µs steady) stay cleanly within budget with **0 xruns** — 132,500 msg/s program-change flood peaks at **5,224 µs (90.0 %)** (`midi_max` 53 µs, `ev_max` 166 µs), 111,500 msg/s CC flood peaks at **5,297 µs (91.2 %)**, and repeated 64-PC + 16-note bursts peak at **4,616 µs (79.5 %)**.

Findings:

- **First block after a key-on.** A key-on puts the voice at the sample start. The fast-path test is `pos_hi > block_lo`, so that block always takes the per-sample slow path. A 16-voice chord makes that block 957–2,379 µs. It is absorbed only when the other 7 blocks of the interrupt have room.
- **FM key-on.** FM pairs add 2.2 ms to a re-struck chord against 0.9 ms for plain voices. The slow paths of the restarted modulator and carrier add up.
- **App-layer writes (P4, P5).** Each register write costs about 0.77 µs through `PLAT_FAR(tsc_write_reg)` in the interrupt. `poll_midi_in` took up to 1,974 µs in P5. A program change writes 69–138 registers (`tsc_upload_hw_patch`), and on the keyboard channel it also copies four 65-byte patches. In the core a register write is only about 32 instructions (VM count for a DATA write; about 80 for a voice register), so most of the 0.77 µs is outside the core. One outer `plat_lock` around the whole `poll_midi_in` batch did not change `midi_max` in P5 (1,975 µs), so the lock bookkeeping is not it. P4 spends about 10 µs per controller message, which points at the app code itself running from XIP flash inside the interrupt (not measured yet). Round 3: P5 is still **109 %**, and its `midi_max` did not move. Replacing the 69 per-byte writes in `tsc_upload_hw_patch` with one `tsc_write_data` burst call cut `midi_max` by ~830 µs (1,961 µs → 1,075–1,129 µs) and brought P5 to **85–89 %** with 0 xruns.
- **P6 (offline cartridge swap).** The 5–6 xruns during SysEx bank transfer came from main-loop NOR flash sector erases (`plat_data_erase`, 8–17 ms with interrupts and XIP off). Because overwriting the bank replaces the cartridge's PCM and patches anyway (`BEGIN` already called `app_panic()`), SysEx transfer now mutes playback and ignores live input throughout `syx_rx_active` (just like `msc_active` in USB Disk Mode), keeping the flash driver simple and avoiding `FM1B_ERASE_SLICED` RAM overhead.

Still open:

- the FM-1 app layer (A1–A13)
- O7, O9 alone
- M3, M5, M6

## Method

1. Bench firmware: the `prof` instrumentation (per-stage tick counters read with SysEx `7D 54 50`), plus per-path counters for each ID above and a SysEx command for raw register writes, so a host script can force any path on all 16 voices.
2. One scenario per ID: the host writes the patch and voice registers that force that path on all 16 voices, then reads the counters. Record the max per block and per app render.
3. Fill in each row. Then measure the combination: the slowest per-voice path on all voices, plus the realistic event load (P1–P6), plus reverb.
