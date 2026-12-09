---
name: compiler-check
description: >-
  Run the full end-to-end Aun compiler verification, bottleneck analysis, and
  upstream issue reporting workflow for TSC-16. Trigger whenever the user says
  "コンパイラチェック", "compiler check", "最新版チェック", or asks to test
  the latest Aun compiler, verify fixes, analyze RP2350 Core 0/Core 1
  bottlenecks, and report issues to toyoshim-i/aun.
---

# Compiler Check Workflow (`toyoshim-i/tsc` × `toyoshim-i/aun`)

Execute the entire pipeline end-to-end whenever the user triggers **「コンパイラチェック」** (or equivalent).

> **Important environment note**: Always use `/usr/bin/git` (never `/usr/local/bin/git`, which hangs on this macOS host).

## Core Principles

1. **Zero feature compromise**: Keep 48 kHz, 16 voices, 4-pt Catmull-Rom, TPT SVF, 24 kHz 8-line FDN reverb, 1.2 MHz 3-ch ΣΔ PWM on Core 0 (`<= 100,000 cyc / 32-sample block` @ 150 MHz), and 0-wait ROM emulation on Core 1 (FC `<= 350 ns / 52 cyc`, MSX `<= 280 ns / 42 cyc`).
2. **Idiomatic Aun first**: Do not add convoluted local workarounds or inline `asm!` hacks in `synth-aun/`. Make the compiler emit ideal Thumb-2 automatically. Whenever a compiler fix makes an existing `asm!` helper (`sat16`, `read_i16_le_addr`) obsolete, verify and remove it.
3. **1 compiler pass = 1 issue**: Never bundle multiple unrelated compiler passes into a single upstream issue. File each distinct pass/bug as its own focused `p1` issue on `toyoshim-i/aun` with exact disassembly reproducers.

---

## Step-by-Step Procedure

### Step 1: Check Upstream Issues & Update `third_party/aun`
```bash
gh issue list --repo toyoshim-i/aun --state all --limit 15 --json number,state,title --jq '.[] | "#\(.number) [\(.state)] \(.title)"'
cd third_party/aun
/usr/bin/git fetch origin
/usr/bin/git log HEAD..origin/main --oneline
/usr/bin/git checkout origin/main
cargo build --release --bin aun
```
- If there are no new commits on `origin/main`, report that immediately and skip Steps 2–6 unless the user asks for a fresh audit.

### Step 2: Rebuild All 4 Targets & Run Bit-Exact Parity Tests
```bash
AUN=third_party/aun/target/release/aun
$AUN build --release synth-aun/rp2350b_fc.aun -o target/aun-rp2350b-fc
$AUN build --release synth-aun/rp2350b_msx.aun -o target/aun-rp2350b-msx
$AUN build --release synth-aun/pico2_eval.aun -o target/aun-pico2-eval
$AUN build --release --format darwin-s --context synth-aun/macos_aarch64.aun -o target/aun-mac
clang -arch arm64 -c target/aun-mac/macos_aarch64.s -o target/aun-mac/macos_aarch64.o
size -m target/aun-mac/macos_aarch64.o
cargo test --workspace -q
```
- All 19 workspace tests (31,680 bit-exact differential samples) must pass.

### Step 3: Run the Fixed Measurement Ruler
```bash
python3 .agents/skills/compiler-check/scripts/measure_rp2350.py
```
- This reports on a **single fixed, reproducible ruler**:
  - Core 0 worst-case cycles (`Voice Osc`, `Voice SVF`, `Voice Mix`, `SDM` 3-ch, `Reverb + Control`, total vs `100,000 cyc` budget and Rust `-O3` baseline)
  - Core 1 0-wait ROM read latency for Famicom (`<= 52 cyc / 350 ns`) and MSX (`<= 42 cyc / 280 ns`)
  - `ScratchX` headroom (`max [r9, #off]` vs `2,048 B`)
  - Cortex-M33 DSP & bit-op mnemonic counts (`smulwb`, `smlawb`, `ssat`, `rsb`, `tst`, `ubfx`, `ldrsh`)

### Step 4: Verify Fixes & Check for Regressions / ARM32 Miscompilations
- Inspect the generated assembly of every function touched by recently closed issues (`core__render_voice_block` `bb45`/`bb43`, `core__render_voice_svf`, `core__render_voice_mix`, `rp2350b_sdm__modulate_ch_*`, `core__reverb_process_24k`, `rp2350b_fc_bus__core1_bus_loop`, `rp2350b_msx_bus__core1_msx_bus_loop`).
- Confirm no silent ARM32 miscompilations (e.g., clobbered operand registers) and no regressions (e.g., `ssat` count dropping, SRAM code inflating).
- **If a miscompilation or severe regression is found**: revert `third_party/aun` to the previous safe commit (`cd third_party/aun && /usr/bin/git checkout <prev_sha>`) before Step 6.

### Step 5: Bottleneck Analysis & Proactive Upstream Issue Filing (`toyoshim-i/aun`)
- Compare both Core 0 Audio (target `<= 100,000 cyc`) and Core 1 ROM read (target `~18 cyc / 120 ns`) against ideal Thumb-2.
- Check if any existing `asm!` workarounds (`sat16`, `read_i16_le_addr`) can now be replaced by pure Aun without regression; if so, remove them and re-verify.
- For every **new or un-triggered** compiler optimization opportunity or bug found, file **individual 1-pass = 1-issue** `p1` reports on `toyoshim-i/aun` (avoiding duplicates of currently open issues) with exact disassembly and reproducer commands.

### Step 6: Commit, Push & Report
- If `third_party/aun` is clean (no miscompilation/regression), commit and push the submodule update (plus any `synth-aun/` `asm!` removals or `docs/aun-report.md` updates) to `origin/main` using `/usr/bin/git`.
- Present a concise Japanese summary to the user with:
  1. Closed issues verified & binary sizes
  2. Core 0 & Core 1 cycle comparison table (previous vs new vs Rust `-O3` vs budget)
  3. Any newly filed `toyoshim-i/aun` P1 issue links
