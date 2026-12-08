# Aun Dogfooding Report (TSC-16 Sound Core on ARM32 & AArch64)

This report documents compiler bugs, language limitations, idiomatic Aun refactoring results, macOS AArch64 code-size comparison vs Rust, and RP2350 (ARM Cortex-M33) SRAM & cycle-budget analysis from porting the complete 16-voice bit-exact TSC-16 sound core (`synth-aun/`) to compile from a single Aun codebase for both **RP2350 (ARM Cortex-M33)** and **macOS (Apple Silicon AArch64)**.

All 31,680 differential test samples (330 blocks covering FM, TPT SVF LP/BP/HP, 5-stage EG, 8 modulation slots, LFO, Portamento, 8-bit ping-pong, Noise, SFX, and 24 kHz FDN Reverb) match the Rust reference implementation (`crates/tsc-synth`) **100% bit-for-bit**.

---

## 1. Filed GitHub Issues (`toyoshim-i/aun`)

| Issue | Severity | Summary |
| --- | --- | --- |
| [#254](https://github.com/toyoshim-i/aun/issues/254) | Critical | `reassoc_shift` emits `FieldAddr` on `u16` index → 8B/4B garbage read & SIGBUS on AArch64/ARM32 |
| [#255](https://github.com/toyoshim-i/aun/issues/255) | Critical | `aun-arm`: 32-bit `fixed<i32/u32, F>` division overflows `r0` on `lsl`, and `MulFixedTrunc` ignored for `sz == 4` |
| [#256](https://github.com/toyoshim-i/aun/issues/256) | Major | `aun-aarch64`: `IrInst::MemFill` unimplemented (blocks `[0i32; 8]` repeat array literals) |
| [#257](https://github.com/toyoshim-i/aun/issues/257) | Perf/Size | `aun-aarch64`: place Uchiguri local frame at offset `0` before large `static mut` globals (~63% code bloat) |
| [#258](https://github.com/toyoshim-i/aun/issues/258) | Perf/Size | `aun-arm`/`aun-aarch64`: intra-block regalloc, Uchiguri slot liveness reuse, `> 64 KiB` arrays, 64-bit `smull`/`mac`, transitive `#[space(SramCode)]` |

---

## 2. Mac (AArch64) Code Size Comparison: Aun vs Rust

Measured with `size -m` on Mach-O ARM64 object files (`crates/tsc-synth` compiled with `rustc --edition=2024 -O -C codegen-units=1 -C embed-bitcode=no` vs `synth-aun/macos_aarch64.aun` compiled with `aun build --release --format darwin-s --context` + `clang -arch arm64 -c`):

| Section / Metric | Rust (`tsc-synth -O`) | Aun (initial) | Aun (idiomatic refactor) | Aun / Rust |
| --- | ---: | ---: | ---: | ---: |
| `__TEXT,__text` | **21,992 B** (21.5 KB) | 196,648 B (192.0 KB) | **190,208 B** (185.8 KB) | **8.65×** |
| `__TEXT,__const` | **12,008 B** (11.7 KB) | 11,957 B (11.7 KB) | **12,045 B** (11.8 KB) | **1.00×** |
| `AunState` size | — | 340,848 B | 340,848 B | — |
| Proven max stack | — | 96 B | 96 B | — |

### Root Cause of 8.65× `__text` Bloat ([#257](https://github.com/toyoshim-i/aun/issues/257))
- `aun-aarch64` places the 256 KB `PCM0..7` arrays at offset `0x00000` of `AunState`, pushing all Uchiguri locals past `0x50000` (beyond AArch64's 16 KB `imm12 * 4` scaled immediate offset limit).
- Every local load/store therefore emits 4 instructions (`movz x16; movk x16, lsl #16; add x16, x19, x16; ldr/str [x16, #0]`) instead of 1 instruction (`ldr/str w0, [x19, #imm]`).
- **30,939 of 49,162 instructions (62.9% of all generated AArch64 code)** were `x16` offset materializations. Placing the Uchiguri frame at offset `0` alone would shrink `__text` from ~190 KB down to ~70 KB (~3.2× Rust), and adding intra-block register allocation ([#258](https://github.com/toyoshim-i/aun/issues/258)) would close the remaining gap.

---

## 3. RP2350 (Pico 2 / ARM Cortex-M33) Budget Analysis vs Hardware Spec

Comparing `aun build --release synth-aun/pico2_arm.aun` against the original hardware specification in [chip-spec.md](chip-spec.md) (**520 KB SRAM, 150 MHz, 48 kHz = 3,125 cycles/sample, No XIP during execution**):

### 3.1 SRAM Budget (520 KB total)

| Component | Spec Estimate | Aun ARM32 Measured | Status |
| --- | ---: | ---: | --- |
| PCM buffer | 256 KB | 256.0 KB (`PCM0..7`) | Exact |
| Sequencer buffer | 32 KB | 32.0 KB (`SEQ_DATA`) | Exact |
| Synth + Reverb state + Uchiguri frame | ~30–38 KB | 38.0 KB (incl. 4,364 B Uchiguri frame) | Fits (Uchiguri frame overflows 4 KB `ScratchX` by 268 B) |
| **Total SRAM data** | **~320 KB** | **333,820 B (326.0 KB)** | **OK** |
| Famicom PRG bank cache (Core 1) | 72 KB | (reserved: 72.0 KB) | — |
| Lookup tables | ~10 KB | 12.0 KB (in Flash/ROM or SRAM) | OK |
| **Sound core code (if placed in SRAM)** | **~15–25 KB** | **97,557 B (95.3 KB)** (down from 104,641 B) | **Tight** — leaves ~26.7 KB for Core 1 / PIO / ΣΔ |
| Proven max hardware stack | — | **20 B** | **Excellent** |

- **Verdict (Memory)**: Data SRAM (`326.0 KB`) matches the hardware spec. However, because `docs/chip-spec.md` specifies **No XIP during execution**, copying the current `95.3 KB` of ARM32 code into SRAM leaves only ~26.7 KB for Core 1 / PIO / ΣΔ / host I/O (tight). Eliminating the 76.9% spill/address overhead ([#258](https://github.com/toyoshim-i/aun/issues/258)) should cut ARM32 code size to ~25–35 KB and shrink the 4,364 B Uchiguri frame under RP2350's 4,096 B `ScratchX`.

### 3.2 Cycle Budget (150 MHz @ 48 kHz = 3,125 cycles/sample = 100,000 cycles / 32-sample block)

- **Instruction profile of `pico2_arm.asm`**: 21,328 total instructions (after idiomatic refactor, down from 23,175), of which **48.3%** are `ldr*`/`str*` and **28.6%** are `movw`/`movt` (**76.9% memory/address overhead** due to no intra-block register allocation).
- **Estimated dynamic cost (SRAM 0-wait, 16 active voices + TPT SVF + 24 kHz FDN reverb)**:
  - `pcm_read_sample` (16-bit, 2× per sample for linear interpolation): ~200 cycles/sample/voice
  - `fetch_sample` + `render_voice_filt` (1 active voice with SVF): ~1,100–1,250 cycles/sample/voice → **~18,000–20,000 cycles/sample** for 16 active voices
  - `reverb_process_24k` (runs every 2 samples): ~800–1,000 cycles / 48 kHz sample (vs spec's hand-optimized estimate of **~60 cycles/sample**)
  - `update_voice_control` (once per 32-sample block × 16 voices): ~1,400 cycles/sample amortized
  - **Total worst-case**: **~20,000–22,000 cycles/sample (~6.5–7× over the 3,125 cycles/sample budget)**.
- **Verdict (Compute)**: Currently does **not** fit in 150 MHz for 16 simultaneous voices (can run ~2 voices in real time with current unallocated ARM32 codegen). With intra-block register allocation, Uchiguri `ScratchX` reuse, 64-bit `smull`/`mac`, and a single 256 KB PCM array ([#258](https://github.com/toyoshim-i/aun/issues/258)), the ~77% spill/address overhead drops by ~4–6×, bringing 16 voices + reverb into RP2350's 3,125 cycles/sample envelope.

---

## 4. Idiomatic Aun Refactoring Results

Following `aun guide idiomatic-aun` and `aun guide optimization-guide`, we applied the following cleanups to `synth-aun/core.aun` while maintaining 100% bit-exact parity:
1. Packed `REV_AP0..3` into a single `REV_AP: [i16; 733]` and `REV_L0..7` into a single `REV_L: [i16; 8176]` with `const` offset/capacity/delay tables (`REV_AP_OFF`, `REV_L_OFF`, `REV_FDN_N`).
2. Replaced `if/else if` bank/mode chains with `match`, and unified 16-bit PCM reads (`boff` and `boff + 1` always share a 32 KiB bank) into a single `match bnk` dispatch.
3. Replaced `while` loops in reverb reset/processing with counted `for i in 0..N` loops.

**Measured impact**:
- RP2350 ARM32 XIP code: `104,641 B` → **`97,557 B`** (**−7,084 B / −6.8%**)
- `reverb_process_24k` (+ `line_read`): `2,664` insts → **`1,547` insts** (**−42%**)
- `pcm_read_sample`: `1,014` insts → **`773` insts** (**−24%**)
- macOS AArch64 `__TEXT,__text`: `196,648 B` → **`190,208 B`** (**−6,440 B / −3.3%**)

---

## 5. Minor Frontend / Parser Notes

- `fixed<i32, 15>::from_raw(a)` fails to parse in expression position (`<` parsed as less-than); requires `type Q15 = fixed<i32, 15>;`.
- `-32768i16` fails with `integer literal 32768 out of range for i16`; requires `0x8000u16 as i16`.
- `mut` is not accepted on function parameters (`fn f(mut x: u8)`).
- Shift counts require the exact same width as the LHS (`u32 >> u32` instead of `u32 >> u8`).
