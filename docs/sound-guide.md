# TSC-16 Sound Engine Guide

**TSC-16** is a 16-voice virtual expansion sound chip designed around a single guiding idea: **modern PCM + FM sound design inside crisp, retro-cartridge resource limits — running bit-identically everywhere**, from a browser tab and DAW plugin to real Famicom, MSX, Pico 2, and M-VAVE FM-1 hardware.

This guide explains what TSC-16 can do and how its synthesizer is organized, without requiring knowledge of memory-mapped registers or fixed-point math.

- Looking for register maps, binary formats, and bit-exact DSP equations? See **[Chip Core Specification](chip-spec.md)**.
- Looking for MIDI CCs, RPN 0, and SysEx bank transfers? See **[MIDI Implementation Chart](midi-implementation.md)**.
- Looking for the DAW plugin UI and `.tscpatch` / `.tscbank` workflow? See **[VST3 / CLAP Plugin Specification](vst-spec.md)**.

---

## 1. Design Philosophy & Resource Budget

TSC-16 is built like a late-1980s / early-1990s workstation or arcade PCM+FM chip that happens to plug into an 8-bit game console:

- **Deterministic integer DSP**: Every oscillator, filter, envelope, LFO, and reverb line runs in fixed-point integer arithmetic at **48 kHz** (32-sample / 1.5 kHz control blocks). A track composed in the browser or DAW renders the exact same samples on an RP2350B cartridge. *(M-VAVE FM-1 runs the same engine natively at 44.1 kHz with rate-matched tables.)*
- **Compact cartridge limits**: Resources are intentionally bounded so an entire soundtrack fits in on-chip SRAM with zero audio dropouts.

| Resource | Capacity | Notes |
| --- | --- | --- |
| Polyphony | **16 hardware voices** | 1 voice per normal note; 2 adjacent voices per 2-op FM note |
| User PCM SRAM | **256 KiB** | Signed 8-bit or 16-bit samples; deduplicated when packed |
| Sample Table | **240 user slots** (`0–239`) | Plus **16 built-in waveforms** (`240–255`) using **0 B** of user SRAM |
| Patch Table | **64 patches** (`0–63`) | 64 bytes each; an FM 2-op instrument uses 2 slots (carrier + modulator) |
| Global Effects | **1 shared reverb** | Mono-in / stereo-out 24 kHz FDN reverb with per-voice send |
| Audio Outputs | **3 channels (`L`, `R`, `M`)** | Stereo line-out (`L`/`R`) + dedicated mono mix (`M`) for console `AUDIO`/`SOUNDIN` |

---

## 2. Voice Architecture & Signal Flow

Every one of the 16 voices is identical and independent. When two adjacent voices are paired for 2-operator FM, the lower-numbered voice (`n-1`) feeds phase modulation directly into the higher-numbered voice (`n`) instead of entering the output mix.

```mermaid
flowchart LR
    subgraph MOD["Voice n-1 (Optional FM Modulator)"]
        M_OSC["Oscillator<br/>PCM / Built-in / Noise"]
        M_ENV["3x 5-Stage EG & LFO<br/>-> Depth / Pitch"]
        M_ENV -.-> M_OSC
    end

    subgraph CAR["Voice n (Normal Voice or FM Carrier)"]
        OSC["Oscillator<br/>8/16-bit PCM, 4-pt Catmull-Rom<br/>Loop / Ping-Pong / Built-in / Noise"]
        SVF["TPT SVF Filter<br/>Off / LP / BP / HP / Notch"]
        GAIN["Gain & Pan<br/>Smoothed per block"]
        CTRL["Control Engine (1.5 kHz)<br/>Portamento, 3x 5-Stage EG,<br/>LFO, 4 Mod Slots"]

        OSC --> SVF --> GAIN
        CTRL -.-> OSC
        CTRL -.-> SVF
        CTRL -.-> GAIN
    end

    M_OSC -->|"Phase Mod (+/-4 cycles)<br/>when LINK = 1"| OSC

    GAIN -->|"Dry L / R / M"| MIX["Master Mix &<br/>Soft Clip"]
    GAIN -->|"Reverb Send"| REV["Shared 24 kHz FDN Reverb<br/>Pre-delay -> 4x Allpass -> 8-line FDN"]
    REV -->|"Wet L / R"| MIX
    MIX --> OUT["3-Ch Output<br/>Left / Right / Mono"]
```

---

## 3. Synthesis Building Blocks

### 3.1 Oscillator: User PCM, Built-In Waveforms, and Noise

Each voice plays one sample at a time with high-precision fractional pitch (`1/256` semitone resolution) and **4-point Catmull-Rom interpolation** for clean transposition across wide pitch ranges.

- **User PCM (`0–239`)**: Signed **8-bit** or **16-bit** waveforms stored in the 256 KiB PCM buffer. Each sample entry defines its own `START`, `LOOP_START`, `LOOP_END`, reference sample rate (`RATE` at A4), and playback mode:
  - **One-shot**: Plays once and stops (ideal for drums, plucked attacks, and SFX).
  - **Forward loop**: Plays an optional attack lead-in before `LOOP_START`, then loops `LOOP_START..LOOP_END`.
  - **Ping-pong loop**: Alternates forward and backward across `LOOP_START..LOOP_END` for smooth sustaining pads with small samples.
- **Built-in ROM waveforms (`240–254`, 0 B of user SRAM)**: Always available without consuming any of the 256 KiB user PCM budget — ideal for FM operators, retro chiptune voices, and lightweight sub-oscillators:
  - **OPL3 / MA-5 FM set (`240–246`, 16-bit 1,024-sample cycles)**: `240` Sine, `241` Half-Sine, `242` Abs-Sine, `243` Pulse-Sine, `244` Even-Sine, `245` Abs-Even-Sine, `246` Log-Saw.
  - **Retro PSG / chip set (`247–254`, 8-bit loops)**: `247` Square 50%, `248` Pulse 25%, `249` Pulse 12.5%, `250` Triangle, `251` Saw, `252` NES 4-bit Triangle, `253` Pulse 6.25%, `254` Metallic Noise.
- **White Noise (`255`)**: Per-voice 32-bit xorshift noise generator whose playback pitch controls the stepped sample-and-hold noise rate (from gritty pitched digital noise down to smooth white hiss).

### 3.2 Two-Operator FM Pairing (`Voice n-1 → Voice n`)

TSC-16 supports **2-operator phase modulation** between any adjacent voice pair (`voice n-1` modulating `voice n`, for `n = 1..15`):

- **Any waveform can be an FM operator**: You can pair two built-in sine/OPL3 waveforms for classic FM electric pianos, basses, and bells, or modulate a sampled PCM waveform for metallic/hybrid textures.
- **Independent pitch & envelope**: The modulator has its own patch, pitch ratio / detune, portamento, 3 EGs, and LFO. Its output level controls FM modulation depth (up to **±4 cycles** of phase shift, OPN-style).
- **Strict 2-op pairs**: Chains of 3 or more voices do not form, keeping modulation predictable and CPU load bounded. While paired, the modulator is removed from the audio mix and bypasses its filter so it acts purely as a phase modulator.

### 3.3 Filter (TPT State-Variable Filter)

Each normal voice or FM carrier passes through a **Topology-Preserving Transform (TPT) SVF**:

- **5 modes**: **Through (Off)**, **Low-Pass (LP)**, **Band-Pass (BP)**, **High-Pass (HP)**, and **Notch**.
- **Parameters**: Base cutoff frequency, **Resonance** (`Q = 0.5` up to `20`, logarithmic), and signed **Key Tracking** (referenced to C4 / MIDI note 60, `64 = 100%`).
- Cutoff and resonance can be modulated simultaneously by EGs, LFO, and live MIDI CCs (CC 74 Cutoff).

### 3.4 Envelopes (3× 5-Stage Time/Level EGs)

Each patch includes **three independent 5-stage Time/Level envelope generators** (`EG0`, `EG1`, `EG2`), inspired by classic Japanese hardware synths:

- **5 stages**: Initial level → 4 timed segments through sustain → **Release** stage entered on key-off from the current instantaneous level (click-free retriggering and early release).
- **Key Scaling (`KS`)**: Shortens envelope times at higher pitches for natural acoustic decay across the keyboard.
- **Voice lifetime rule**:
  - If any modulation slot routes an EG to **Volume**, the voice stays active until all volume EGs finish their Release stage.
  - If no EG is routed to Volume, one-shot samples stop automatically at sample end, while looped samples and noise stop immediately on key-off.

### 3.5 Modulation Matrix (4 Slots) & LFO

Each patch has **4 modulation slots**, each routing one of `EG0`–`EG2` with a signed depth (`-128..+127`) to any of 8 destinations:

| Destination | Musical Use |
| --- | --- |
| **Volume** *(or FM Depth on modulator)* | Amp envelope, FM brightness/timbre contour |
| **Pitch** (`±4` octaves) | Pitch envelopes, kick/tom sweeps, synth brass attacks |
| **Filter Cutoff** (`±8` octaves) | Filter sweeps, acid plucks, vocal formants |
| **Filter Resonance** | Dynamic emphasis during attacks or swells |
| **Pan** | Auto-panning movement across the stereo field |
| **Reverb Send** | Gated / ducked reverb throws on note attacks or tails |
| **LFO Rate** (`±8` octaves) | Accelerating or slowing vibrato/tremolo over time |
| **LFO Amplitude** | Delayed vibrato fade-in (`EG → LFO Amp` + MIDI CC 1 Mod Wheel) |

Each voice also has **1 LFO** with 6 waveforms (**Sine**, **Triangle**, **Saw Up**, **Saw Down**, **Square**, **Sample & Hold**), optional **key-sync**, and dedicated depth controls for **Pitch** (vibrato), **Amplitude** (tremolo), and **Filter Cutoff** (wah). When all three depths are zero, the LFO is skipped with zero CPU cost.

### 3.6 Portamento, Panning, & Shared FDN Reverb

- **Portamento**: Configurable glide time in either **Always** or **Legato-only** mode.
- **Stereo & Mono Mix**: Each voice has stereo pan (`-64..+63`) and reverb send (`0..127`). Per-block linear gain ramping prevents zipper noise during fast CC or envelope moves.
- **24 kHz FDN Reverb**: A single shared stereo reverb processes the summed mono send bus through a **0–100 ms pre-delay**, **4 series allpass diffusers**, and an **8-line modulated Feedback Delay Network** with high-frequency **Damping**, **Decay Time**, and **Wet Return Level**. The stereo wet signal mixes into `L` and `R`, while `(wetL + wetR) / 2` folds cleanly into the `M` (Mono) bus.

### 3.7 Dedicated Hardware SFX & Real-Time Telemetry

For cartridge games and interactive players, the sound core also provides two host-level conveniences:

- **One-shot SFX triggers**: Games can reserve any subset of the 16 voices into up to 4 SFX groups and trigger raw PCM sound effects with a single command (volume, pan, sample ID, optional round-robin stealing), without disturbing music channels.
- **Zero-side-effect telemetry**: After every 32-sample block, the chip publishes live active-voice flags, peak-hold meters (master L/R/M + all 16 voices), per-voice trigger counters, and a 64-sample 24 kHz oscilloscope buffer for on-screen visualizers (used by the MSX player and UI).

---

## 4. Targets & Platform Comparison

All platforms share the same synthesis core (`aun/synth/core.aun` and `crates/tsc-synth`). Platform differences are strictly limited to audio output hardware, sample rate on FM-1, and host control interfaces:

| Target | Sample Rate | Core Engine | Audio Output | Control / Playback |
| --- | --- | --- | --- | --- |
| **Web Synth** (`crates/tsc-web`) | 48 kHz | `aun/wasm32.aun` (`AudioWorklet`) | Web Audio stereo | Browser UI, Web MIDI, computer keyboard, bank upload to RP2350/FM-1 |
| **VST3 / CLAP** (`crates/tsc-vst`) | 48 kHz *(resamples host if needed)* | `aun/macos_aarch64.aun` (`tsc-synth-aun`) | DAW stereo | 16-ch DAW MIDI, `.tscpatch`/`.tscbank` authoring, Chip ROM export |
| **Pico 2 Eval** (`aun/pico2_eval.aun`) | 48 kHz | RP2350A Cortex-M33 | 1.2 MHz ΣΔ PWM (`L`/`R`/`M`) | USB-MIDI 1.0, SysEx bank/register burst, onboard SMF sequencer |
| **Famicom Cartridge** (`aun/rp2350b_fc.aun`) | 48 kHz | RP2350B Cortex-M33 | Stereo jack (`L`/`R`) + FC `AUDIO` (`M`) | 6502 `$5100–$52FF` bus, Flash `XFER` DMA, onboard SMF seq, Composite USB (upload + MIDI) |
| **MSX Cartridge** (`aun/rp2350b_msx.aun`) | 48 kHz | RP2350B Cortex-M33 | Stereo jack (`L`/`R`) + MSX `SOUNDIN` (`M`) | Z80 `$5100–$52FF` bus (unlocked via `$5FFF`), Flash `XFER` DMA, onboard SMF seq, Composite USB (upload + MIDI) |
| **M-VAVE FM-1** (`fm1/tsc16/`) | 44.1 kHz | `aun/fm1_pi32v2.aun` (`pi32v2`) | Built-in DAC / speaker / line-out | Standalone panel UI, keyboard, USB-MIDI 1.0, flash `TSC16.BNK` |

---

## 5. Where to Go Next

- **Compose or design patches right away**: Open the [TSC-16 Web Synth](https://toyoshim-i.github.io/tsc/synth/) or build the [VST3 / CLAP plugin](vst-spec.md).
- **Connect MIDI or transfer banks to hardware**: Read [MIDI Implementation Chart](midi-implementation.md).
- **Write a cartridge driver, game sound engine, or emulator**: Read [Chip Core Specification](chip-spec.md) together with [Famicom Cartridge Spec](fc-cartridge-spec.md) or [MSX Cartridge Spec](msx-cartridge-spec.md).
