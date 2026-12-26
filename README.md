<p align="center">
  <img src="assets/tsc16-logo.png" alt="TSC-16 Cartridge Expansion Sound Chip" width="280" />
</p>

# TSC-16 — Virtual Cartridge Expansion Sound Chip

**TSC-16** is a bit-exact, 16-voice integer DSP sound chip designed for RP2350B-based **Famicom** and **MSX** expansion cartridges, a standalone **Raspberry Pi Pico 2 USB-MIDI** evaluation board, the **M-VAVE FM-1** synthesizer, a **VST3 / CLAP** DAW plugin (`TSC-16 Cartridge Synth`), and a **Web Synth** running in the browser via WebAssembly + AudioWorklet.

- **Try it in your browser**: **[TSC-16 Web Synth (GitHub Pages)](https://toyoshim-i.github.io/tsc/synth/)** (supports Web Audio 48 kHz AudioWorklet, Web MIDI, computer keyboard, and 49-key mini-piano)
- **Send a game to the Famicom cartridge**: the [ROM transfer page](https://toyoshim-i.github.io/tsc/fc/) shows the mapper of an NES file, tells whether the cartridge can run it and transfers it over WebUSB
- **Play your own songs on a cartridge**: the [song page](https://toyoshim-i.github.io/tsc/songs/) installs the music player on a Famicom or MSX cartridge and adds or deletes songs

The entire synthesis pipeline runs bit-identically across the Rust reference engine (`crates/tsc-synth`) and the shared [Aun](https://github.com/toyoshim-i/aun) implementation (`aun/`) targeting RP2350 (ARM Cortex-M33), macOS/Linux AArch64, and WebAssembly (`wasm32`). The M-VAVE FM-1 (pi32v2) build uses the same core at 44.1 kHz instead of 48 kHz, so its output differs from the reference by design.

---

## Features

See **[Sound Engine Guide](docs/sound-guide.md)** for a full user-facing tour of the synthesis architecture, signal flow, built-in waveforms, modulation routing, and platform comparison.

- **16-Voice Integer DSP Core**: Fixed 48 kHz internal sample rate (44.1 kHz on FM-1) with 32-sample (1.5 kHz) control blocks for bit-exact software/hardware matching.
- **Per-Voice Synthesis**: 8/16-bit PCM (4-point Catmull-Rom, loop & ping-pong), 15 built-in ROM waveforms + noise, 2-operator FM pairing (`voice n-1 → voice n`), TPT SVF filter (LP/BP/HP/Notch), 3× 5-stage EGs, 4 modulation slots, LFO, and portamento.
- **Shared Effects & Memory**: 24 kHz stereo FDN reverb, 256 KiB PCM SRAM, 240 user samples, 64 patches, 3-channel (`L`/`R`/`M`) output, and an onboard format-0 SMF sequencer on RP2350 targets.
- **Authoring & Hardware**: Browser Web Synth, VST3/CLAP DAW plugin (`.tscpatch`/`.tscbank` editor + automatic 256 KiB SRAM packer), standalone Pico 2 & FM-1 synths, and RP2350B Famicom / MSX cartridges.

---

## Web Synth (Browser / GitHub Pages)

The browser edition (`crates/tsc-web`) runs the Aun-compiled `wasm32` synth core inside a 48 kHz `AudioWorkletProcessor` paired with the shared `egui` interface (`crates/tsc-ui`), and is automatically deployed to GitHub Pages via [`.github/workflows/pages.yml`](.github/workflows/pages.yml).

```bash
# Prerequisites: rustup target add wasm32-unknown-unknown && cargo install trunk
cargo build --release --manifest-path third_party/aun/Cargo.toml
cd crates/tsc-web && trunk serve
```

`tools/build_site.sh` assembles the whole site (index page, ROM transfer pages from `web/fc` and `web/msx`, song page from `web/songs` with the players of `examples/`, synth under `synth/`) in `target/site`.

---

## M-VAVE FM-1 Firmware

`fm1/tsc16` turns the M-VAVE FM-1 into a standalone TSC-16 synthesizer, with sound editing on its panel, the built-in keyboard and speaker, and USB-MIDI. It is a 16-part multitimbral sound module whose 16 voices can be reserved per channel. It is built on [fm1-base](https://github.com/charlesvestal/fm1-base) (`third_party/fm1-base`).

### 1. Building

The firmware build needs [uv](https://docs.astral.sh/uv/), JieLi's Linux toolchain and three files of the AC79 SDK. `setup_toolchain.sh` fetches pinned versions of the last two:

```bash
git submodule update --init --recursive
third_party/fm1-base/tools/setup_toolchain.sh --only jieli,ac79-sdk

./fm1/tsc16/build.sh --fwsc  # firmware only: fm1/tsc16/build/tsc-16.fwsc
./fm1/tsc16/build.sh --host  # host simulator tests only (no JieLi toolchain)
./fm1/tsc16/build.sh         # both
```

### 2. Installing

Connect the FM-1 over USB and send the package. The installer needs `mido` and `python-rtmidi`:

```bash
uv run --no-project --with mido --with python-rtmidi \
  third_party/fm1-base/tools/fm1_install.py fm1/tsc16/build/tsc-16.fwsc
```

If the firmware does not start properly, hold **SAVE** while switching the FM-1 on. It then starts in a safe mode that leaves the synth off and waits for an update.

### 3. Loading Your Own Sounds

The firmware has 16 factory presets (`B00`–`B15`) and holds one bank of up to 64 patches and 256 KiB of PCM (`U00`–`U63`) in Flash. There are two ways to load a bank:

- **From the Web Synth**: select the FM-1 as the MIDI output and click **Send Bank**.
- **As a USB drive**: convert a `.tscbank` with the command below, open **GLOBAL → USB DISK** on the FM-1, turn K1 to mount the drive, copy `TSC16.BNK` to it and eject it.

```bash
cargo run --release -p tsc-ui --bin tscbank2bnk -- my.tscbank TSC16.BNK
```

See the [MIDI Implementation Chart](docs/midi-implementation.md) for channels, controllers and bank selection.

---

## VST3 / CLAP Plugin: Build & Install

The plugin crate (`crates/tsc-vst`) links the Aun-compiled AArch64 sound core and unified MIDI engine (`aun/synth/{core,midi}.aun`) via `tsc-synth-aun` on macOS/Linux AArch64 (requires `third_party/aun`).

### Prerequisites

- [Rust toolchain](https://rustup.rs/) (stable, supporting Rust 2024 edition)
- Platform C/C++ build tools (e.g., Xcode Command Line Tools on macOS, MSVC Build Tools on Windows, `build-essential` / system GUI libraries on Linux)

### 1. Build the Plugin Bundles

```bash
git clone https://github.com/toyoshim-i/tsc.git
cd tsc
cargo run -p xtask -- bundle tsc-vst --release
```

On macOS, you can also build a universal (`aarch64` + `x86_64`) bundle if both Rust targets are installed:

```bash
cargo run -p xtask -- bundle-universal tsc-vst --release
```

This produces:

- `target/bundled/tsc-vst.vst3`
- `target/bundled/tsc-vst.clap`

### 2. Install into Your DAW's Plugin Folder

Copy the `.vst3` and/or `.clap` bundle into your OS plugin directory, then rescan plugins in your DAW.

#### macOS

```bash
# User-level install (recommended)
mkdir -p ~/Library/Audio/Plug-Ins/VST3 ~/Library/Audio/Plug-Ins/CLAP
cp -R target/bundled/tsc-vst.vst3 ~/Library/Audio/Plug-Ins/VST3/
cp -R target/bundled/tsc-vst.clap ~/Library/Audio/Plug-Ins/CLAP/
```

*(For system-wide installation, copy to `/Library/Audio/Plug-Ins/VST3/` and `/Library/Audio/Plug-Ins/CLAP/` instead.)*

If macOS Gatekeeper flags the locally built bundle when loading in a DAW, clear extended attributes and ad-hoc sign it:

```bash
xattr -cr ~/Library/Audio/Plug-Ins/VST3/tsc-vst.vst3
codesign --force --deep --sign - ~/Library/Audio/Plug-Ins/VST3/tsc-vst.vst3
```

#### Windows (PowerShell)

```powershell
# System-wide standard VST3 / CLAP folders (run as Administrator if needed)
Copy-Item -Recurse -Force target\bundled\tsc-vst.vst3 "$env:CommonProgramFiles\VST3\"
Copy-Item -Recurse -Force target\bundled\tsc-vst.clap "$env:CommonProgramFiles\CLAP\"
```

#### Linux

```bash
mkdir -p ~/.vst3 ~/.clap
cp -r target/bundled/tsc-vst.vst3 ~/.vst3/
cp -r target/bundled/tsc-vst.clap ~/.clap/
```

### 3. Using the Plugin

- In your DAW, load **TSC-16 Cartridge Synth** (VST3 or CLAP).
- Set your DAW project sample rate to **48 kHz** for bit-exact pass-through (other sample rates are supported via lightweight linear resampling).
- Use the three top-bar views:
  - **`PATCH`**: Edit oscillator/waveform (inline zoom/pan, loop/ping-pong, Trim/Norm/DC/0-X with Undo, non-destructive bit/rate packing), SVF filter, LFO (`RATE`, `PITCH`, `AMP`, `CUTOFF`), FM modulator link, 5-stage EGs, and modulation slots across `ROM BANK` and persistent `USER 1, 2, ...` banks.
  - **`ROM BANK`**: Assemble up to 64 hardware patches (`.tscbank`), inspect live 256 KiB SRAM packing, export Chip ROM binaries, and bulk-import patches to User Banks.
  - **`MIDI`**: Configure per-MIDI-channel polyphony, FM 2-op voice pairs, and SFX voice reservations across the 16 hardware voices.

See [docs/vst-spec.md](docs/vst-spec.md) for the full plugin and MIDI CC specification.

---

## Repository Structure

| Path | Description |
| --- | --- |
| `crates/tsc-synth` | Bit-exact Rust reference implementation of the TSC-16 sound chip |
| `crates/tsc-ui` | Shared `egui` synth editor, bank packer, and Web MIDI / USB uploader UI |
| `crates/tsc-web` | Browser Web Synth (`AudioWorklet` + `wasm32` Aun core + `tsc-ui`) |
| `crates/tsc-bank-wasm` | `.tscbank` to `.tscbnk` converter for the song page |
| `crates/tsc-vst` | VST3 / CLAP DAW plugin (`nih-plug` + `nih_plug_egui` + `tsc-synth-aun`) |
| `crates/tsc-synth-aun` | Bit-exact differential tests of the Aun core (Wasm, FM-1 pi32v2, AArch64) against the Rust reference, and the Rust FFI wrapper for AArch64 |
| `crates/tsc-msx-emu` | C-ABI TSC-16 MSX cartridge emulator (ASCII8 mapper, `$5000–$52FF` I/O, SMF sequencer, telemetry) |
| `aun/` | Unified Aun codebase: `aun/synth/` (core DSP + MIDI), `aun/rp2350/` (LUTs, SDM, SMF seq, BNK, HW), `aun/fc/`, `aun/msx/`, `aun/pico2/`, and per-target entry files |
| `examples/msx2-player/` | Dual-mode MSX1 (`SCREEN 2`) / MSX2 (`SCREEN 5`) Aun music player with real-time scope, meters, and keyboard visualizer |
| `examples/fc-player/` | Famicom Aun music player with scope, meters and keyboard view |
| `fm1/tsc16/` | M-VAVE FM-1 standalone hardware synth firmware (`pi32v2`, 44.1 kHz) |
| `xtask/` | `nih_plug_xtask` bundler for building `.vst3` and `.clap` packages |
| `third_party/aun` | Git submodule for the Aun compiler |
| `docs/` | Hardware, chip, MIDI, VST, and real-time path specifications |
| `assets/` | TSC-16 expansion cartridge logo & icon assets (`tsc16-logo.png`, `tsc16-icon.png`) |

---

## Building RP2350 Firmware (Aun)

Initialize the Aun compiler submodule and build `aun-cli`:

```bash
git submodule update --init --recursive
cargo build --release --manifest-path third_party/aun/Cargo.toml -p aun-cli
```

Build the UF2 firmware image for your target board:

```bash
# Raspberry Pi Pico 2 (RP2350A) USB-MIDI Evaluation Board
third_party/aun/target/release/aun build --release aun/pico2_eval.aun -o target/aun-pico2-eval

# RP2350B Famicom Cartridge
third_party/aun/target/release/aun build --release aun/rp2350b_fc.aun -o target/aun-rp2350b-fc

# RP2350B MSX Cartridge
third_party/aun/target/release/aun build --release aun/rp2350b_msx.aun -o target/aun-rp2350b-msx
```

To flash a Pico 2 evaluation board, hold **BOOTSEL** while plugging in USB and drag `target/aun-pico2-eval/pico2_eval.uf2` onto the `RP2350` drive.

The Pico 2, Famicom, and MSX cartridges all share [USB MIDI performance controls](docs/pico2-eval-spec.md#shared-rp2350-midi-implementation) (`aun/synth/midi.aun`).
Use channel 16 for chords with the default routing. In the web app, select
the board as MIDI output and use [Send Bank](docs/midi-implementation.md#rp2350-bank-transfer)
to load samples and routing into volatile SRAM. To test the FC or MSX cartridge without a console,
connect USB and use the stereo line output. On FC, if a USB game is saved,
select MIDI mode in [the ROM transfer page](https://toyoshim-i.github.io/tsc/fc/) or run
`python3 tools/fc_upload.py --midi` with the console off. A full power
cycle restores the saved game. On MSX, flash ROM
images over USB with [the MSX transfer page](https://toyoshim-i.github.io/tsc/msx/)
or `python3 tools/msx_upload.py`.

---

## Running Tests

```bash
# Cross-platform Rust core & VST unit tests
cargo test -p tsc-synth -p tsc-vst

# Bit-exact differential tests: Rust reference vs. Aun cores (requires the Aun submodule and Node.js)
cargo test --release -p tsc-synth-aun

# Full RP2350 firmware build, bus timing, emulator, and profiler verification
tools/verify_rp2350.sh
```

The differential tests run the Wasm core in Node.js and the FM-1 core in Aun's pi32v2 interpreter. On macOS Apple Silicon they also run the AArch64 core natively. The FM-1 core is compiled with its sample rate constants and tables switched to 48 kHz so that it can match the reference; FM-1 hardware behavior is not covered. A separate test checks the 44.1 kHz variant in real time instead: the 48 kHz output, converted to 44.1 kHz, must match it, and reverb times and the noise clock must be the same. CI runs all of these.

---

## Documentation

- [Sound Engine Guide](docs/sound-guide.md) — User-facing overview of the synthesizer architecture, signal flow, built-in waveforms, and platform comparison
- [Chip Core Specification](docs/chip-spec.md) — Implementer reference: registers (`+$000..=+$1FF`), binary formats, bit-exact DSP math, and RP2350 SMF playback
- [MIDI Implementation Chart](docs/midi-implementation.md) — VAVE and VST3 / CLAP MIDI support, defaults, banks, and voice routing
- [VST3 / CLAP Plugin Specification](docs/vst-spec.md) — Data model (`.tscpatch` / `.tscbank`), SRAM packer, MIDI mapping, and GUI
- [Pico 2 USB-MIDI Evaluation Board](docs/pico2-eval-spec.md) — Breadboard RC LPF circuit, USB-MIDI / SysEx protocol, and flashing
- [Famicom Cartridge Hardware & Firmware](docs/fc-cartridge-spec.md) — RP2350B pinout, level shifting, bus interface, and dual-core layout
- [MSX Cartridge Hardware & Firmware](docs/msx-cartridge-spec.md) — ASCII8 upward-compatible mapper, `/WAIT` timing, and `SOUNDIN` mixing
- [Real-Time Path Catalog](docs/realtime-paths.md) — Worst-case DSP/bus budgets and RP2350 hardware cycle measurements
- [Plans and Ideas](docs/plan.md) — Next cartridge board revision and ideas not started yet
