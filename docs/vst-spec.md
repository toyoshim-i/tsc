# TSC-16 VST3 Plugin Specification

## Goals & Architecture

The TSC-16 VST3 plugin (`tsc-vst`) wraps the bit-exact `tsc-synth` virtual sound chip as a **single-instance, 16-channel multi-timbral synthesizer** for DAW composition and SMF-based cartridge music production.

- **1 Instance = 1 Chip**: A single plugin instance owns one `SoundChip` (16 hardware voices, shared 24 kHz FDN reverb, 256 KB PCM SRAM, 256-entry Sample Table, 64-entry Patch Table).
- **Audio Engine**: Renders natively in 32-sample blocks at 48 kHz using `tsc_synth::SoundChip` (with lightweight linear resampling only if the DAW runs at a sample rate other than 48 kHz; 48 kHz is bit-exact pass-through).
- **Framework**: Rust `nih-plug` (VST3 + CLAP) with `nih_plug_egui` for the hardware-style rotary-knob UI.

---

## Data Model: Standalone Patch vs. Packed Patch Set

A core design principle of TSC-16 is the strict separation between **standalone patch authoring** and **chip SRAM packing**:

### 1. Standalone Patch (`.tscpatch`)
An independent preset that owns both its **synthesis parameters** and its **own relative waveform data**, with **no global Sample Table index and no 256 KB SRAM address**:

- `name: String`
- `use_noise: bool` (if true, compiles to hardware `SAMPLE = 255`)
- `params`: All hardware 65-byte patch parameters *except* `SAMPLE` (`level`, `filter_cutoff`, `filter_mode`, `filter_keytrack`, `filter_reso`, `pan`, `send`, `porta_time`, `porta_mode`, `lfo`, `eg[3]`, `slots[8]`)
- `sample: Option<StandaloneSample>`:
  - `name: String`
  - `pcm: Vec<u8>` (signed 8-bit or little-endian signed 16-bit)
  - `is_16bit: bool`
  - `loop_enabled: bool`
  - `ping_pong: bool`
  - `start: u32`, `loop_start: u32`, `loop_end: u32` (**sample indices relative to 0**)
  - `source_rate: u32` (Hz, e.g., 48000 / 24000 / 16000)
  - `root_note: u8` (MIDI note, default 69 = A4)
  - `fine_cents: i16`
  - Computed hardware `RATE = round(source_rate * 2^(((69 - root_note) * 100 - fine_cents) / 1200))`
- `fm_mod`: Optional self-contained FM modulator operator (`Option<FmModulator>`) embedded directly in the patch (zero global Patch Set slot references):
  - `pitch_offset: i16` (in 1/256 semitones; e.g., `0` = ×1, `+3072` = ×2, `+4869` = ×3, `+6144` = ×4, `-3072` = ×0.5, plus fine detune)
  - `use_noise: bool`, `params: PatchParams`, `sample: Option<StandaloneSample>` (the modulator's own waveform, filter, EGs, LFO, and modulation slots)

### 2. Patch Set / Bank (`.tscbank`)
A song/cartridge bank holding up to **64 standalone patches** (`slots: [Option<StandalonePatch>; 64]`), global **Master/Reverb defaults**, and **16 MIDI Channel Routing** settings.

### 3. Chip SRAM Packer
**Only when packing a Patch Set** (to load into the virtual `SoundChip` or export chip ROM binaries) are Sample Table indices and 256 KB PCM addresses determined:

1. Walk slots `0..64` and collect all referenced `StandaloneSample` waveforms.
2. Deduplicate identical waveforms (matching `pcm` bytes + `is_16bit` + loop flags + relative `start`/`loop_start`/`loop_end` + `rate`) so multiple patches sharing a waveform consume only one Sample Table entry and one PCM slice.
3. Pack unique waveforms contiguously into the 256 KB PCM buffer (`0x00000..0x3FFFF`), aligning 16-bit samples to even byte offsets, and compute absolute `START`, `LOOP_START`, and `LOOP_END` byte offsets.
4. Emit up to 255 `SampleEntry` records (`0..254`) and up to 64 hardware `Patch` records (1 entry per 1-op patch, 2 entries per 2-op FM patch for carrier + embedded modulator, each populated with its assigned `SAMPLE` index or `255` for noise).
5. Report exact budget usage (`used_pcm_bytes / 262144`, `used_samples / 255`, `used_patches / 64`) and surface a clear status error if the 256 KB or 255-sample limit is exceeded.
6. Upload the packed tables and PCM into `SoundChip` purely through its register interface (`DATA_TGT`, `DATA_ADDR`, `DATA`).

---

## MIDI Channel Routing & SMF Compatibility

To keep both DAW composition and downstream SMF-to-cartridge conversion clean and predictable:

- **Static Channel Allocation (Global)**: Each MIDI channel `1..16` is configured with:
  - `enabled: bool`
  - `fm_2op: bool` (`false` = Normal 1 voice/note, `true` = FM 2-op 2 adjacent voices `mod → carrier` per note)
  - `polyphony: u8` (`1..16`, constrained so total allocated voices across all enabled MIDI channels ≤ 16; remaining voices are implicitly reserved for game SFX)
- **Shared Program per MIDI Channel**: Program Change (`0..63`) is supported mid-song and applies uniformly to **all hardware voices owned by that MIDI channel**.
- **MIDI Message Mapping**:

| MIDI Event | Chip Register Action |
| --- | --- |
| Note On (`vel > 0`) | Allocate voice (or voice pair `(mod, car)` for FM) in channel's pool; write `PATCH`, `PITCH` (and `mod_pitch = pitch + fm_pair.pitch_offset` + `LINK=1` for FM), `VOLUME` (scaled by velocity × CC7 × CC11), `KEY = 0x80` |
| Note Off (or `vel == 0`) | Write `KEY = 0x00` to matching voice (and modulator for FM if desired, or carrier only per chip spec) |
| Program Change (`0..63`) | Set channel's current patch for subsequent Note On events |
| Pitch Bend | Write `BEND` (±2 semitones = ±512 units default) to all voices in channel |
| CC 7 (Volume) / CC 11 (Expr) | Update channel gain → `VOLUME` |
| CC 10 (Pan) | Update channel `PAN` (`val - 64`) |
| CC 91 (Reverb Send) | Update channel `SEND` |
| CC 74 (Cutoff) | Update channel `FILTER_OFS` (`val - 64`) |
| CC 1 (Mod Wheel) | Update channel `LFO_AMP` |
| CC 76 (Vibrato Rate) | Update channel `LFO_RATE` (`val - 64`) |

---

## GUI Design

A compact, landscape hardware-synth layout (~1120 × 620 px) with **tick-marked rotary knobs** (vertical drag + double-click reset), zero filler copy, and a dedicated bottom status bar.

### Persistent Chrome
- **Top Bar**:
  - `TSC-16` badge + 4 view buttons: `PATCH` | `WAVEFORM` | `PATCH SET` | `ROUTING`
  - Active Patch selector (`◀ [00: Name ▾] ▶`) + `Load` / `Save` / `Init` (standalone `.tscpatch`)
  - Global rotary knobs: `MASTER`, `REV LVL`, `TIME`, `DAMP`, `PRE`
- **Bottom Status Bar**:
  - Left: dedicated status message (file I/O, pack results, warnings)
  - Right: live `VOICES used/16` and `PCM used/256 KB`

### 4 Views
1. **`PATCH`**: Modular landscape synth panel:
   - Row 1: `OSC / SAMPLE` (mini waveform preview, Noise toggle, `LEVEL`, `PAN`, `SEND`, `PORTA`, `Legato`), `FILTER (SVF)` (`OFF/LP/BP/HP/NT`, `CUTOFF`, `RESO`, `KEYTRK`), `LFO` (wave, `Sync/P/A`, `RATE`, `AMP`, `P.DEP`, `A.DEP`), `FM MOD` (modulator patch, pitch ratio, `DETUNE`).
   - Row 2: `5-STAGE EG` (`EG0/1/2` selector, `KS`, live envelope curve, 2×5 rotary knobs for Time & Level) + `MOD SLOTS (×8)` (`SRC`, `DEST`, `DEPTH`).
2. **`WAVEFORM`**: Edits the standalone sample owned by the current patch (no global SRAM addresses):
   - `Import WAV` / `Export WAV` / `▶ Preview`
   - Wide waveform canvas with `START`, `LOOP_S`, `LOOP_E` markers
   - `LOOP & TUNING` (`Loop`, `Ping-Pong`, `START/LOOP_S/LOOP_E` knobs, `Root Note`, computed `RATE`)
   - `PROCESS / FORMAT` (Resample `48k/32k/24k/16k/12k`, `16-bit / 8-bit`, `Trim`, `Normalize`, `DC Remove`, `0-Cross Snap`)
3. **`PATCH SET`**: 64-slot bank assembler & 256 KB SRAM packer:
   - Top 256 KB SRAM layout bar + `Load Set` / `Save Set` / `Export Chip ROM`
   - Left: 64 patch slots (`00–63`)
   - Right: Auto-packed Sample Table (`000–254`) showing computed `$offset`, size, and referencing patch IDs
4. **`ROUTING`**: 16-voice hardware strip (`V0–V15` with FM link & SFX reserve) + 2-column compact table for MIDI channels `01–08` and `09–16`.
