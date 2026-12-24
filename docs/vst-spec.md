# TSC-16 VST3 Plugin Specification

## Goals & Architecture

The TSC-16 VST3 plugin (`tsc-vst`) wraps the Aun-compiled bit-exact TSC-16 sound chip and unified MIDI engine (`aun/synth/{core,midi}.aun` via `tsc-synth-aun`) as a **single-instance, 16-channel multi-timbral synthesizer** for DAW composition and SMF-based cartridge music production. See **[Sound Engine Guide](sound-guide.md)** for an overview of the synthesis engine itself.

- **1 Instance = 1 Chip**: A single plugin instance owns one `AunSoundChip` (16 hardware voices, shared 24 kHz FDN reverb, 256 KiB PCM SRAM, 240 user Sample Table slots + 16 built-in waveforms, 64-entry Patch Table).
- **Audio Engine**: Renders natively in 32-sample blocks at 48 kHz using `tsc_synth_aun::AunSoundChip` (with lightweight linear resampling only if the DAW runs at a sample rate other than 48 kHz; 48 kHz is bit-exact pass-through).
- **Framework**: Rust `nih-plug` (VST3 + CLAP) with `nih_plug_egui` for the hardware-style rotary-knob UI.

---

## Data Model: Standalone Patch vs. Packed Patch Set

A core design principle of TSC-16 is the strict separation between **standalone patch authoring** and **chip SRAM packing**:

### 1. Standalone Patch (`.tscpatch`)
An independent preset that owns both its **synthesis parameters** and its **own relative waveform data**, with **no global Sample Table index and no 256 KB SRAM address**:

- `name: String`
- `use_noise: bool` (if true, compiles to hardware `SAMPLE = 255`)
- `params`: All hardware 64-byte patch parameters *except* `SAMPLE` (`level`, `filter_cutoff`, `filter_mode`, `filter_keytrack`, `filter_reso`, `pan`, `send`, `porta_time`, `porta_mode`, `lfo`, `eg[3]`, `slots[4]`)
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

### 2. ROM Bank (`.tscbank`) & Persistent User Library (`USER 1, 2, ...`)
- **`ROM BANK` (Bank 0)**: The active song/cartridge bank holding up to **64 standalone patches** (`patches: [Option<StandalonePatch>; 64]`), global **Master/Reverb defaults**, and **16 MIDI Channel Routing** settings. Always Bank 0 so MIDI Program Changes (`0..63`) and hardware exports stay consistent.
- **`USER 1, 2, ...`**: Independent persistent User Library banks (128 pre-initialized slots each; `USER 1` starts with the factory presets). Stored on disk for VST and in `IndexedDB` for Web. Slots can be edited, auditioned, `Init`ed, or copied to any bank/slot via `Copy To…` (`Store here`, preserving patch names); `ROM BANK` also offers `Import to User…` for bulk copying.

### 3. Chip SRAM Packer
**Only when packing a Patch Set** (to load into the virtual `SoundChip` or export chip ROM binaries) are Sample Table indices and 256 KB PCM addresses determined:

1. Walk slots `0..64` and collect all referenced `StandaloneSample` waveforms.
2. Deduplicate identical waveforms (matching `pcm` bytes + `is_16bit` + loop flags + relative `start`/`loop_start`/`loop_end` + `rate`) so multiple patches sharing a waveform consume only one Sample Table entry and one PCM slice.
3. Pack unique waveforms contiguously into the 256 KB PCM buffer (`0x00000..0x3FFFF`), aligning 16-bit samples to even byte offsets, and compute absolute `START`, `LOOP_START`, and `LOOP_END` byte offsets.
4. Emit up to 240 user `SampleEntry` records (`0..239`; `240..255` are built-in ROM waveforms and noise) and up to 64 hardware `Patch` records (1 entry per 1-op patch, 2 entries per 2-op FM patch for carrier + embedded modulator, each populated with its assigned `SAMPLE` index).
5. Report exact budget usage (`used_pcm_bytes / 262144`, `used_samples / 240`, `used_patches / 64`) and surface a clear status error if the 256 KiB or 240-sample limit is exceeded.
6. Upload the packed tables and PCM into `SoundChip` purely through its register interface (`DATA_TGT`, `DATA_ADDR`, `DATA`).

---

## MIDI Channel Routing & SMF Compatibility

See the [MIDI Implementation Chart](midi-implementation.md) for the common VAVE and plugin MIDI interface and host-specific differences.

To keep both DAW composition and downstream SMF-to-cartridge conversion clean and predictable:

- **Static Channel Allocation (Global)**: Each MIDI channel `1..16` is configured with:
  - `enabled: bool`
  - `fm_2op: bool` (`false` = Normal 1 voice/note, `true` = FM 2-op 2 adjacent voices `mod → carrier` per note)
  - `polyphony: u8` (`1..16`, constrained so total allocated voices across all enabled MIDI channels ≤ 16; remaining voices are implicitly reserved for game SFX)
- **Shared Program per MIDI Channel**: CLAP Program Change (`0..63`) is supported mid-song and applies uniformly to **all hardware voices owned by that MIDI channel**.
- **MIDI Message Mapping**:

| MIDI Event | Chip Register Action |
| --- | --- |
| Note On (`vel > 0`) | Allocate voice (or voice pair `(mod, car)` for FM) in channel's pool; write `PATCH`, `PITCH` (and `mod_pitch = pitch + fm_pair.pitch_offset` + `LINK=1` for FM), `VOLUME` (scaled by velocity × CC7 × CC11), `KEY = 0x80` |
| Note Off (or `vel == 0`) | Write `KEY = 0x00` to matching voice (and modulator for FM if desired, or carrier only per chip spec) |
| Program Change (`0..63`) | Set channel's current patch for subsequent Note On events |
| Pitch Bend | Write `BEND` to all voices in the channel (default ±2 semitones) |
| RPN 0 | Set the channel pitch bend range via CC 6 (semitones) and CC 38 (cents) |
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
  - `TSC-16` badge + 3 view buttons: `PATCH` | `ROM BANK` | `MIDI`
  - Global rotary knobs: `MASTER`, `REV LVL`, `TIME`, `DAMP`, `PRE`
- **Bottom Status Bar**:
  - Left: dedicated status message (file I/O, pack results, warnings)
  - Right: live `VOICES used/16` and `PCM used/256 KB`

### 3 Views
1. **`PATCH`**: Modular landscape synth & inline waveform editor:
   - Patch bar: fixed-width hierarchical selector (`◀ [ROM BANK › 00: Name ▾] ▶` / `USER 1..N`), editable name, `Copy To…` (`Store here`), `Load` / `Save` (`.tscpatch`), `Init`, and `CARRIER` / `MODULATOR` operator tabs.
   - Row 1:
     - `OSC / WAVEFORM`: Source selector (Built-in ROM waveforms `240..255`, Patch copy, WAV import), interactive zoom/pan waveform canvas with `START`, `LOOP_S`, `LOOP_E` markers, `[Loop] [Ping-Pong] [− 1x +] | Trim Norm DC 0-X | Undo` (`Cmd/Ctrl+Z`, 16-step history), `LEVEL`, `PAN`, `SEND`, `PORTA`, `Legato`, `START`, `LOOP S`, `LOOP E`, `ROOT`, `FINE`, and non-destructive pack format (`BIT` 8/16-bit, `RATE`).
     - `FILTER (SVF)`: `OFF/LP/BP/HP/NT`, `CUTOFF`, `RESO`, `KEYTRK`.
     - `LFO`: Waveform (`Sine/Tri/SawUp/SawDn/Square/S&H`), `Sync`, `RATE`, `PITCH`, `AMP`, `CUTOFF` (zero-cost skip when all 3 depths are 0).
     - `FM MOD`: Modulator enable, pitch ratio, `DETUNE`.
   - Row 2: `5-STAGE EG` (`EG0/1/2` selector, `KS`, live envelope curve, 2×5 rotary knobs for Time & Level) + `MOD SLOTS (×4)` (`SRC`, `DEST`, `DEPTH`).
2. **`ROM BANK`**: 64-slot hardware bank assembler & 256 KB SRAM packer:
   - Top 256 KB SRAM layout bar + `Load Bank` / `Save Bank` / `Export ROM Bin` / `Import to User…`
   - Left: 64 hardware patch slots (`00–63`)
   - Right: Auto-packed Sample Table (`000–254`) showing computed `$offset`, size, and referencing patch IDs
3. **`MIDI`**: 16-voice hardware strip (`V0–V15` with FM link & SFX reserve) + 2-column compact table for MIDI channels `01–08` and `09–16`.
