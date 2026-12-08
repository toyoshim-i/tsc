# Aun Dogfooding Report (TSC-16 Sound Core on ARM32 & AArch64)

This report documents compiler bugs, language limitations, idiomatic Aun refactoring results, macOS AArch64 code-size comparison vs Rust, and RP2350 (ARM Cortex-M33) SRAM & cycle-budget analysis from porting the complete 16-voice bit-exact TSC-16 sound core (`synth-aun/`) to compile from a single Aun codebase for both **RP2350 (ARM Cortex-M33)** and **macOS (Apple Silicon AArch64)**.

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
| [#260](https://github.com/toyoshim-i/aun/issues/260) | **Fixed & Verified** (`9a51265`) | Perf/Size | `aun-ir`/`aun-arm`/`aun-aarch64`: liveness-based Uchiguri frame slot coloring (`4,364 B → 404 B` on ARM32!) |
| [#261](https://github.com/toyoshim-i/aun/issues/261) | **Fixed & Verified** (`1738386`) | Feature | `> 64 KiB` arrays on 32/64-bit targets (`PCM0..7` unified into `PCM: [u8; 262144]`) |
| [#262](https://github.com/toyoshim-i/aun/issues/262) | Open | Perf | 64-bit MAC / widened multiply support |
| [#263](https://github.com/toyoshim-i/aun/issues/263) | **Fixed & Verified** (`8df3636`) | Feature | `aun-arm`: transitive `#[space(SramCode, recursive)]` propagation (58.4 KB core auto-placed in 0-wait SRAM) |
| [#264](https://github.com/toyoshim-i/aun/issues/264) | **Fixed & Verified** (`35bd80f`) | Feature | `aun-arm`/`aun-aarch64`: support `IrInst::InlineAsm` with input/output operands and DSP mnemonics |
| [#265](https://github.com/toyoshim-i/aun/issues/265) | **Fixed & Verified** (`0e332ed`) | Perf/Size | `aun-arm`/`aun-aarch64`: fuse compare+branch (`cset+cbz`), eliminate ARM32 4-inst branch trampolines and fall-through `b` |
| [#266](https://github.com/toyoshim-i/aun/issues/266) | **Fixed & Verified** (`cce44a1`) | Perf/Size | `aun-arm`/`aun-aarch64`: fuse `IndexAddr`+`Load`/`Store`, use Thumb-2 16-bit `movs`, reduce `movw/movt`, and pass params in registers |
| [#267](https://github.com/toyoshim-i/aun/issues/267) | **Fixed & Verified** (`dbb3fcd`) | Perf/Size | `aun-arm`/`aun-aarch64`: direct 3-address allocated operands to eliminate `mov` ping-pong (−91–94%) and redundant `uxtb`/`uxth` (−71%) |
| [#268](https://github.com/toyoshim-i/aun/issues/268) | **Fixed & Verified** (`1fb1de0`) | Ergonomics | `aun-front`: infer value range for constant-bound `for` loops and `&&`-if guards |
| [#270](https://github.com/toyoshim-i/aun/issues/270) | **Fixed & Verified** (`d644a5d` + `2e3d63c`) | Perf/Size | `aun-ir`/`aun-arm`/`aun-aarch64`: function-wide cross-block graph-coloring register allocation |
| [#271](https://github.com/toyoshim-i/aun/issues/271) | **Fixed & Verified** (`ecda074`) | Feature | `aun-arm`: `IrInst::AddrFn` & Thumb-2 `sev`/`wfe`/`yield`/`dmb` hints (real RP2350 Core 1 boot complete!) |
| [#272](https://github.com/toyoshim-i/aun/issues/272) | **Fixed & Verified** (`2e3d63c`) | Critical | `aun-arm`/`aun-aarch64`: guard zero-inst `LoadLocal` alias against shared callee-reg clobbers |
| [#275](https://github.com/toyoshim-i/aun/issues/275) | **Fixed & Verified** (`f5f8fb3`) | Perf/Size | `aun-ir`/`aun-arm`/`aun-aarch64`: loop-weighted regalloc, spill-reload peephole, global base sharing, Thumb-2 ITE bools |

---

## 2. Mac (AArch64) Code Size Comparison: Aun vs Rust

Measured with `size -m` on Mach-O ARM64 object files (`crates/tsc-synth` compiled with `rustc --edition=2024 -O -C codegen-units=1 -C embed-bitcode=no` vs `synth-aun/macos_aarch64.aun` compiled with `aun build --release --format darwin-s --context` + `clang -arch arm64 -c`):

| Section / Metric | Rust (`tsc-synth -O`) | Aun (initial) | Aun (`dbb3fcd`, #267) | **Aun (`f5f8fb3`, #268–#275 fixed, speed / `--opt=size`)** | Aun / Rust |
| --- | ---: | ---: | ---: | ---: | ---: |
| `__TEXT,__text` | **21,992 B** (21.5 KB) | 196,648 B (192.0 KB) | 33,608 B / 30,656 B | **30,916 B / 28,292 B** | **1.41× / 1.29×** |
| `__TEXT,__const` | **12,008 B** (11.7 KB) | 11,957 B (11.7 KB) | 12,045 B (11.8 KB) | **12,045 B** (11.8 KB) | **1.00×** |
| `AunState` size | — | 340,848 B | 335,312 B | **335,312 B** | — |
| Proven max stack | — | 96 B | 96 B / 96 B | **96 B / 96 B** | — |

### Post-`f5f8fb3` Results (#268 / #270 / #271 / #272 / #275 All Verified)
- **RP2350B FC 0-wait SRAM runtime code**: `28,488 B` → **`13,356 B` (13.0 KiB, −87.2% vs initial `104.6 KiB`!)**; MSX: **`14,516 B` (14.2 KiB)**; Pico 2 Eval: **`17,532 B` (17.1 KiB)**.
- **macOS AArch64**: `speed` **`30,916 B` (1.41× Rust)**, `--opt=size` **`28,292 B` (1.29× Rust, −85.6% vs initial `196.6 KiB`!)**.
- **All 19 workspace tests (31,680 bit-exact differential samples)** pass and all `#268`/`#271` TODO workarounds have been removed.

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
| **Sound core code (placed in 0-wait SRAM)** | **~15–25 KB** | **28,488 B (27.8 KB)** via `#[space(SramCode, recursive)]` + `#[cold]` init | **Fits** — leaves **~73.2 KB** in main 512 KB SRAM (incl. 12 KB LUTs) |
| Uchiguri state frame (`ScratchX` 4,096 B) | ≤ 4 KB | **404 B** (down from 4,364 B, **−90.7%**) | **Excellent** (10% of `ScratchX`) |
| Proven max hardware stack | — | **156 B** | **Excellent** |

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

Following `aun guide idiomatic-aun` and `aun guide optimization-guide`, we applied the following cleanups across `synth-aun/core.aun` and `synth-aun/math.aun` while maintaining 100% bit-exact parity:
1. Packed `REV_AP0..3` into a single `REV_AP: [i16; 733]` and `REV_L0..7` into a single `REV_L: [i16; 8176]` with `const` offset/capacity/delay tables (`REV_AP_OFF`, `REV_L_OFF`, `REV_FDN_N`).
2. Unified `PCM0..PCM7` into a single `PCM: [u8; 262144]` using `#261` (`> 64 KiB` arrays).
3. Replaced constant-trip `while` loops with `for i in 0..N` and `else if` dispatch chains (`update_voice_mirror`, `apply_voice_event`, `apply_event`, `eg_advance`, modulation slots, LFO waveforms, SVF mode) with `match`.
4. Replaced manual `if` clamps with saturating ranged casts `as|` (`x as| i16`, `val as| u8 in 0..=127`, `(val as i8) as| i8 in -64..=63`).
5. Annotated voice parameters with ranged types (`v: u8 in 0..=15`) and separated hot synthesis paths (`#[hot]`) from cold startup reset (`#[cold]` on `chip_reset`/`reverb_reset`, keeping them in XIP while `#[space(SramCode, recursive)]` places all runtime code — `54,980 B` — in zero-wait SRAM).

**Measured impact**:
- RP2350 ARM32 runtime SRAM code: `104,641 B` (initial XIP) → `58,448 B` (`1738386`) → **`54,980 B`** (`53.7 KB` in 0-wait SRAM, **−47.5%** total)
- macOS AArch64 `__TEXT,__text`: `196,648 B` → **`65,616 B`** (`speed` mode, 2.98× Rust) / **`57,044 B`** (`--opt=size`, **2.59× Rust**)

---

## 5. Minor Frontend / Parser Notes

- `fixed<i32, 15>::from_raw(a)` fails to parse in expression position (`<` parsed as less-than); requires `type Q15 = fixed<i32, 15>;`.
- `-32768i16` fails with `integer literal 32768 out of range for i16`; requires `0x8000u16 as i16`.
- `mut` is not accepted on function parameters (`fn f(mut x: u8)`).
- Shift counts require the exact same width as the LHS (`u32 >> u32` instead of `u32 >> u8`).
