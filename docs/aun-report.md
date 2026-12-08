# Aun Dogfooding Report (TSC-16 Sound Core on ARM32 & AArch64)

This report documents compiler bugs, language features, idiomatic Aun refactoring results, macOS AArch64 & Cortex-M33 code-size / cycle comparisons vs Rust `-O3`, and RP2350 (ARM Cortex-M33) Core 0 audio + Core 1 0-wait ROM bus budget analysis from porting the complete 16-voice bit-exact TSC-16 sound core (`synth-aun/`) to compile from a single Aun codebase for **RP2350B Famicom**, **RP2350B MSX**, **Pico 2 USB-MIDI Eval**, and **macOS Apple Silicon (AArch64)**.

All 31,680 differential test samples (330 blocks covering FM, TPT SVF LP/BP/HP, 5-stage EG, 8 modulation slots, LFO, Portamento, 8-bit ping-pong, Noise, SFX, and 24 kHz FDN Reverb) match the Rust reference implementation (`crates/tsc-synth`) **100% bit-for-bit**.

---

## 1. Filed GitHub Issues (`toyoshim-i/aun`)

| Issue | Status | Severity | Summary |
| --- | --- | --- | --- |
| [#254](https://github.com/toyoshim-i/aun/issues/254) | **Fixed & Verified** (`6c9b08b`, `b59900e`, `ebcb83c`) | Critical | `reassoc_shift` emits `FieldAddr` on `u16` index → 8B/4B garbage read & SIGBUS on AArch64/ARM32 |
| [#255](https://github.com/toyoshim-i/aun/issues/255) | **Fixed & Verified** (`b59900e`) | Critical | `aun-arm`: 32-bit `fixed<i32/u32, F>` division overflows `r0` on `lsl`, and `MulFixedTrunc` ignored for `sz == 4` |
| [#256](https://github.com/toyoshim-i/aun/issues/256) | **Fixed & Verified** (`ebcb83c`) | Major | `aun-aarch64`: `IrInst::MemFill` unimplemented (blocks `[0i32; 8]` repeat array literals) |
| [#257](https://github.com/toyoshim-i/aun/issues/257) | **Fixed & Verified** (`ebcb83c`) | Perf/Size | `aun-aarch64`: place Uchiguri local frame at offset `0` before large `static mut` globals (~63% code bloat) |
| [#259](https://github.com/toyoshim-i/aun/issues/259) | **Fixed & Verified** (`0068dae`) | Perf/Size | `aun-arm`/`aun-aarch64`: intra-block SSA register allocation & identity Cast elision |
| [#260](https://github.com/toyoshim-i/aun/issues/260) | **Fixed & Verified** (`9a51265`) | Perf/Size | `aun-ir`/`aun-arm`/`aun-aarch64`: liveness-based Uchiguri frame slot coloring (`4,364 B → 404 B` on ARM32) |
| [#261](https://github.com/toyoshim-i/aun/issues/261) | **Fixed & Verified** (`1738386`) | Feature | `> 64 KiB` arrays on 32/64-bit targets (`PCM0..7` unified into `PCM: [u8; 262144]`) |
| [#263](https://github.com/toyoshim-i/aun/issues/263) | **Fixed & Verified** (`8df3636`) | Feature | `aun-arm`: transitive `#[space(SramCode, recursive)]` propagation |
| [#264](https://github.com/toyoshim-i/aun/issues/264) | **Fixed & Verified** (`35bd80f`) | Feature | `aun-arm`/`aun-aarch64`: `IrInst::InlineAsm` with input/output operands and DSP mnemonics |
| [#265](https://github.com/toyoshim-i/aun/issues/265) | **Fixed & Verified** (`0e332ed`) | Perf/Size | `aun-arm`/`aun-aarch64`: fuse compare+branch, eliminate ARM32 4-inst trampolines and fall-through `b` |
| [#266](https://github.com/toyoshim-i/aun/issues/266) | **Fixed & Verified** (`cce44a1`) | Perf/Size | `aun-arm`/`aun-aarch64`: fuse `IndexAddr`+`Load`/`Store`, Thumb-2 `movs`, register params |
| [#267](https://github.com/toyoshim-i/aun/issues/267) | **Fixed & Verified** (`dbb3fcd`) | Perf/Size | `aun-arm`/`aun-aarch64`: direct 3-address allocated operands (−91–94% `mov` ping-pong) |
| [#268](https://github.com/toyoshim-i/aun/issues/268) | **Fixed & Verified** (`1fb1de0`) | Ergonomics | `aun-front`: infer value range for constant-bound `for` loops and `&&`-if guards |
| [#270](https://github.com/toyoshim-i/aun/issues/270) | **Fixed & Verified** (`d644a5d` + `2e3d63c`) | Perf/Size | `aun-ir`/`aun-arm`/`aun-aarch64`: function-wide cross-block graph-coloring regalloc |
| [#271](https://github.com/toyoshim-i/aun/issues/271) | **Fixed & Verified** (`ecda074`) | Feature | `aun-arm`: `IrInst::AddrFn` & Thumb-2 `sev`/`wfe`/`yield`/`dmb` hints (real RP2350 Core 1 boot) |
| [#272](https://github.com/toyoshim-i/aun/issues/272) | **Fixed & Verified** (`2e3d63c`) | Critical | `aun-arm`/`aun-aarch64`: guard zero-inst `LoadLocal` alias against shared callee-reg clobbers |
| [#275](https://github.com/toyoshim-i/aun/issues/275) | **Fixed & Verified** (`f5f8fb3`) | Perf/Size | `aun-ir`/`aun-arm`/`aun-aarch64`: loop-weighted regalloc, spill-reload peephole, global base sharing |
| [#276](https://github.com/toyoshim-i/aun/issues/276) | **Fixed & Verified** (`ba7666c`) | P1 Perf | `aun-arm`: fold constant ops/shifts and coalesce `LoadLocal`/`StoreLocal` |
| [#278](https://github.com/toyoshim-i/aun/issues/278) | **Fixed & Verified** (`44bab1d`) | P1 Perf | `aun-arm`: caller-saved `r2`/`r3` intra-block pool & 7-reg cross-block regalloc |
| [#279](https://github.com/toyoshim-i/aun/issues/279) | **Fixed & Verified** (`6edacda`) | P1 Perf | `aun-arm`/`aun-front`: eliminate `AddrLocal` double-indirection & fuse `[base, idx, lsl #k]` |
| [#280](https://github.com/toyoshim-i/aun/issues/280) | **Fixed & Verified** (`ccd264b`) | P1 Perf | `aun-ir`: inline small `#[hot]`/`asm!` leaf helpers into hot callers (`bl = 0` in fast paths) |
| [#281](https://github.com/toyoshim-i/aun/issues/281) | **Fixed & Verified** (`7cff88f`) | P1 Perf | `aun-arm`: strength-reduce const mul, CSE `movw`/`movt`, strip redundant `uxtb`/`uxth`, fuse `lsl`+`orr` |
| [#282](https://github.com/toyoshim-i/aun/issues/282) | **Fixed & Verified** (`96f3071`) | P1 Perf | `aun-arm`/`aun-ir`: hoist loop-invariant `LoadLocal` (LICM) and lower `as\|` clamps to branchless `IT` |
| [#285](https://github.com/toyoshim-i/aun/issues/285) | **Fixed & Verified** (`ef496e4`) | Feature | `aun-front`: `#[cfg(arch/cpu/target)]` conditional compilation (consolidated `math.aun` & SDM init) |
| [#289](https://github.com/toyoshim-i/aun/issues/289) | **Fixed & Verified** (`c548721`) | P1 Perf | `aun-arm`: `r12` in call-free loops, phi-def spill elim, LE16 coalescing, shifted `add`/`sub` |
| [#291](https://github.com/toyoshim-i/aun/issues/291) | **Fixed & Verified** (`2946d0d`) | P1 Perf | `aun-arm`: Thumb-2 modified immediates (`#32768`), `subs/bne` countdown, post-inc addressing |
| [#292](https://github.com/toyoshim-i/aun/issues/292) | **Fixed & Verified** (`0b4f003`) | P1 Perf | `aun-arm`: `ldrsh`/`ldrsb`, `ssat`/`usat` clamps, fused `smull` `orr ..., lsl #k` |
| [#293](https://github.com/toyoshim-i/aun/issues/293) | **Fixed & Verified** (`c37d042`) | P1 Perf | `aun-arm`/`aun-ir`: guard loop-in-loop auto-inlining (`render_voice_svf` kept separate) & `r12` intra-block temps |
| [#296](https://github.com/toyoshim-i/aun/issues/296) | **Fixed & Verified** (`07fe103`) | P1 Perf | `aun-arm`: Belady temp eviction, out-of-order `ssat` collapse, spill-free `StorePtr`/fixed-mul |
| [#297](https://github.com/toyoshim-i/aun/issues/297) | **Fixed & Verified** (`03079b5`) | P1 Perf | `aun-arm`: `smull` without `r2` eviction, dead `[r9]` store DCE, in-place phi add (`0 [r9]` in SDM!) |
| [#298](https://github.com/toyoshim-i/aun/issues/298) | **Fixed & Verified** (`9364b59`) | P1 Perf | `aun-arm`: Cortex-M33 DSP instructions (`smulwb`/`smlawb`/`pkhbt`/`ssat-asr`/`rsb-lsl`) in asm & codegen |
| [#299](https://github.com/toyoshim-i/aun/issues/299) | **Fixed & Verified** (`6fc880a`) | P1 Perf | `aun-arm`/`aun-ir`: SROA, selective `asm!` flush, offset folding, unrolling |
| [#300](https://github.com/toyoshim-i/aun/issues/300) | **Open (P1)** | P1 Perf | Follow-up on `6fc880a`: SROA not firing on `h: [i32; 8]` (Hadamard 8), SDM loop unroll/`subs/bne`/post-inc not firing, `rsb`/`ssat-asr` not emitted |
| [#301](https://github.com/toyoshim-i/aun/issues/301) | **Open (P1)** | P1 Real-Time | Core 1 0-wait ROM bus latency (`~59 cyc / 393 ns` > 350 ns FC / 280 ns MSX window): emit `tst`+branch, hotness-weighted regalloc, strip `uxtb`/`uxth` chains & emit `ubfx` |

---

## 2. Binary & SRAM Footprint (`6fc880a` + `c830aff`)

| Target | 0-Wait SRAM Code | XIP Flash | SRAM Data | Max `ScratchX` (`2,048 B`) | Max Stack |
| --- | ---: | ---: | ---: | ---: | ---: |
| `rp2350b_fc.uf2` (Famicom) | **12,504 B** (12.2 KiB) | 43,045 B | 419,640 B | **619 B** (30%) | 188 B |
| `rp2350b_msx.uf2` (MSX) | **13,520 B** (13.2 KiB) | 43,917 B | 419,664 B | **685 B** (33%) | 188 B |
| `pico2_eval.uf2` (Pico 2 USB-MIDI) | **14,512 B** (14.2 KiB) | 45,805 B | 348,232 B | **678 B** (33%) | 220 B |
| `macos_aarch64.o` (`--release`) | **29,964 B** (`__TEXT,__text`, 1.36× Rust `21,992 B`) | — | 335,872 B (`AunState`) | — | 112 B |

- Initial RP2350 ARM32 code size was `104,641 B` → now **`12,504 B`** (**−88.1%**).
- Core 1 `core1_trampoline` sets `r9 = 0x2008_1000` (`ScratchY`) on all 3 targets, cleanly isolating Core 1 from Core 0's `ScratchX` (`0x2008_0000`).

---

## 3. RP2350 Core 0 Audio Cycle Budget (150 MHz @ 48 kHz = `100,000 cyc / 32-sample block`)

Apples-to-apples Cortex-M33 comparison (same cycle accounting: `ldr/str = 2`, `branch = 2`, `ALU/DSP = 1`, `IT = 0`) against `rustc --target thumbv8m.main-none-eabi -C target-cpu=cortex-m33 -C opt-level=3` for worst-case 16 active 16-bit PCM voices (4-pt Catmull-Rom + TPT SVF + 4-bus mix) + 24 kHz 8-line FDN reverb + 1.2 MHz 3-ch ΣΔ PWM:

| Stage (32-sample worst-case) | Rust `-O3` (scalar LLVM) | Aun (`f5f8fb3`) | Aun (`44bab1d`) | Aun (`03079b5`) | **Aun (`6fc880a` + `c830aff`)** | Aun / Rust |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| **Voice Mix** (4-bus steady) × 512 | 41,500 | ~71,000 | ~56,000 | 44,500 | **34,300** (`smlawb`/`smulwb`) | **0.83× (beats Rust!)** |
| **Voice Osc** (16-bit 4-pt + Catmull-Rom) × 512 | 35,800 | ~165,000 | ~96,000 | 68,100 | **64,000** (`bb43` 65c, `bb45` 60c) | 1.79× |
| **Voice SVF** (LP) × 512 | 14,300 | ~86,000 | ~66,000 | 34,300 | **31,200** (`fmode` unswitched) | 2.18× |
| **1.2 MHz 3-ch ΣΔ** (`800 × 3`) | 33,300 | 206,400 | 100,000 | 59,200 | **59,200** (`0 [r9]` in `u32_lo`!) | 1.78× |
| **24 kHz FDN Reverb + Control** | ~18,000 | ~44,800 | ~34,700 | ~30,400 | **~29,500** | 1.64× |
| **Total Core 0 worst-case** | **~142,900** | **~575,000** | **~352,700** | **~245,600** | **~218,200 cyc** | **1.53×** (**5.04×** vs initial `~1.1M`) |

Key findings:
- **Automatic Cortex-M33 DSP lowering (`#298`)** already emits `smulwb` (×5) and `smlawb` (×7) from pure Aun, making `Voice Mix` **17% faster than scalar Rust `-O3`**.
- Closing the remaining gap to **≤ 100,000 cyc** with zero feature compromise requires `#300` (SROA for `h: [i32; 8]`, SDM loop unrolling + `subs/bne` + post-inc, `rsb` / `ssat ..., asr #k`) and `#301` (hotness-weighted regalloc, `tst`+branch, `uxtb`/`uxth` elision).

---

## 4. RP2350 Core 1 0-Wait ROM Emulation Audit (`#301`)

Core 1 is dedicated to 0-wait Famicom/MSX ROM bus emulation:
- **Hardware budget**: Famicom M2 high ≈ `350 ns` (`~52 cyc @ 150 MHz`), MSX `/SLTSL + /RD` ≈ `280 ns` (`~42 cyc @ 150 MHz`).
- **Measured on `6fc880a`**: Famicom 0-wait ROM read (`bb3 + bb6 + bb9` in `rp2350b_fc_bus__core1_bus_loop`) currently takes **`~59 cycles (~393 ns)`**, exceeding both windows due to:
  1. Zero `tst` instructions emitted (bit-flag checks materialize booleans via 8-insn `and + cmp + ite + mov + uxtb + cmp + beq` instead of `tst + bne`).
  2. Cold DMA/XFER static addresses occupying `r7, r8, r10, r11` while hot `PIO0_RXF0` / `PIO0_TXF0` / `PRG_SLOT_BASE` / `PRG_CACHE_BASE` spill to `[r9]`.
  3. Six redundant `uxth`/`uxtb` instructions and missing `ubfx` in `bb9`.
- **Target after `#301`**: `~14 cycles (~93 ns)` — >3× timing margin on both Famicom and MSX.

---

## 5. Minor Frontend / Parser Notes

- `fixed<i32, 15>::from_raw(a)` fails to parse in expression position (`<` parsed as less-than); requires `type Q15 = fixed<i32, 15>;`.
- `-32768i16` fails with `integer literal 32768 out of range for i16`; requires `0x8000u16 as i16`.
- `mut` is not accepted on function parameters (`fn f(mut x: u8)`).
- Shift counts require the exact same width as the LHS (`u32 >> u32` instead of `u32 >> u8`).
