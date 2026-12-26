# TSC-16 MSX1 / MSX2 Music Player & Monitor

An MSX1 / MSX2 music player and real-time telemetry monitor for the RP2350B TSC-16 cartridge, written in pure Aun (`target msx2 : z80`). At startup it checks BIOS `MSXVER` (`$002D`) and automatically selects:

- **MSX1 (`MSXVER == 0`)**: TMS9918A **SCREEN 2** (256×192, 16 KiB VRAM) with TMS9918A VRAM write timing waits, 4×6 bitmap font, 64-pt oscilloscope, full 128-note keyboard, 10-seg voice meters, pan indicators, and a 3-row scrolling playlist.
- **MSX2+ (`MSXVER >= 1`)**: V9938 **SCREEN 5** (256×212, 16-color non-interlace) with a 4-row scrolling playlist.

The player boots idle (`[DIR] STOP`) so live USB-MIDI playback can be monitored immediately without SMF interference; press `SPACE` or `ENTER` to load and play the selected Flash track.

- Player source: `main.aun`
- Flash ROM packer: `pack_flash.py`
- Cartridge specs: `../../docs/msx-cartridge-spec.md`, `../../docs/chip-spec.md`

---

## Prerequisites

Build the Aun compiler in release mode from the repository root (a Rust toolchain is also used when converting `.tscbank` JSON inputs via `tscbank2bnk`):

```bash
(cd third_party/aun && cargo build --release --bin aun)
```

---

## Install from the Browser

The [song page](https://toyoshim-i.github.io/tsc/songs/) installs the player on the RP2350B cartridge over USB and adds, sorts and deletes songs without a new ROM image. `pack_flash.py --image OUT` writes the image without songs that the page installs.

## Building a ROM Image

### 1. Built-In 3-Song Demo ROM

```bash
python3 examples/msx2-player/pack_flash.py --demo \
  -o target/msx2-player/tsc16_player_demo.rom
```

This compiles `main.aun` and packs the 3 built-in FM+PSG demo songs (all using Falcom A/B marker loops) into a single `.rom` image.

### 2. Custom User-Data ROM

Omit `--demo` and pass one or more `--song` options (up to **48 songs**):

```bash
python3 examples/msx2-player/pack_flash.py \
  --song "SONG 1|COMPOSER|path/to/song1.tscbank|path/to/song1.mid" \
  --song "SONG 2|COMPOSER|path/to/song2.tscbnk|path/to/song2.mid" \
  -o target/msx2-player/custom_player.rom
```

- **`--song` format**: `TITLE|COMPOSER|BANK_PATH|SMF_PATH`
  - `TITLE`: ASCII, up to 32 characters (uppercased automatically).
  - `COMPOSER`: ASCII, up to 16 characters (uppercased automatically).
  - `BANK_PATH`: Accepts either binary `.tscbnk` (`TSCB` magic) or JSON `.tscbank` (automatically converted via `cargo run --release -p tsc-ui --bin tscbank2bnk`).
  - `SMF_PATH`: **Format 0** Standard MIDI File (`.mid`).
    - If both Falcom loop markers `A` (`FF 06 01 41`) and `B` (`FF 06 01 42`) are present, the A/B infinite loop flag is enabled automatically.
- Combining `--demo` with `--song` appends the custom songs after the 3 built-in demo tracks.

---

## Controls

| Key | Action |
| --- | --- |
| `UP` / `DOWN` | Move playlist cursor (3-row MSX1 / 4-row MSX2 scrolling window, up to 48 songs) |
| `SPACE` / `ENTER` | Bulk-load selected bank from Flash (`XFER target=4`) and start playback |
| `P` | Pause / Resume (`SEQ_CTRL`) |
| `F` | Fade out |
| `S` | Stop sequencer (all `SEQ_*` telemetry bytes read `0x00` while stopped) |
| `L` | Loops of a song with A/B markers: 1, 2 (default), 3, `oo` (forever) |
| `Q` / `W` | Decrease / increase master reverb level (`$5141`) by `8` |
| `T` | Toggle direct-register 3-voice test chord (verifies synth-core telemetry with `SEQ_TYPE == 0`) |

After the chosen number of loops, a song fades out over 4 seconds. A song without
markers plays once. The next one starts when the last sound has died away. The first song follows the last.
`oo` never leaves the song. Stopping or fading out by hand ends the sequence.

---

## Memory Map & Flash Layout

### MSX Memory Map

| Address | Contents |
| --- | --- |
| `$4000..$40FF` | MSX `"AB"` ROM header, `"TSC16MSX"` auto-detect tag, slot-init boot stub (jumps to `$6000`) |
| `$43F0..$43FF` | Song directory header (`+0..3`: `"TSCD"`, `+4`: `song_count` `0..48`) |
| `$4400..$4FFF` | Song directory entries (up to 48 × 64 B) |
| `$5000..$50FF` | TSC-16 System Block (unlocked by writing `$55` then `$AA` to `$5FFF`) |
| `$5100..$52FF` | TSC-16 Sound Block (synth core & sequencer telemetry, `XFER`, voice mirrors) |
| `$5300..$553F` | 4×6 ASCII bitmap font (96 glyphs × 6 B) |
| `$6000..$BFFF` | Compiled Aun player (`main.aun`, up to 24 KiB) |
| `$C000..$DDFF` | Player work RAM |
| `$DE00..$DFFF` | Stack |

### Flash Image Layout (`pack_flash.py` Output)

- `0x000000..0x001FFF` (Bank 0): ROM header, boot stub, bitmap font, and song directory
- `0x002000..0x007FFF` (Banks 1..3): `main.aun` binary
- `0x008000..`: Song `.tscbnk` and `.mid` payloads aligned to 256-byte boundaries (final image padded to an 8 KiB bank boundary)

### Song Directory Entry (64 Bytes / Song)

| Offset | Size | Description |
| --- | ---: | --- |
| `+0x00` | 4 | Flash offset of `.tscbnk` (`u32` LE) |
| `+0x04` | 4 | Flash offset of Format 0 `.mid` (`u32` LE) |
| `+0x08` | 4 | Byte length of `.mid` (`u32` LE) |
| `+0x0C` | 1 | Flags (bit 0: valid, bit 1: A/B marker loop present) |
| `+0x0D` | 1 | Default reverb level (`0..127`, read from `.tscbnk` header `+12`) |
| `+0x0E` | 2 | Reserved (`0`) |
| `+0x10` | 32 | Song title (uppercase ASCII, NUL-padded) |
| `+0x30` | 16 | Composer name (uppercase ASCII, NUL-padded) |

---

## Running with the Modified `blueMSX-libretro` Core

`tools/msx-emu/` provides a build script for a TSC-16-enabled `blueMSX-libretro` core (backed by `crates/tsc-msx-emu`), along with a headless Python test harness and a stdio MCP server.

### 1. Build the TSC-16 `blueMSX-libretro` Core

```bash
# Defaults to BLUEMSX_SRC=$HOME/Work/czx/third_party/blueMSX-libretro
tools/msx-emu/build_bluemsx_tsc.sh
```

This builds `tools/bluemsx-tsc/bluemsx_libretro.so` (`tools/bluemsx-tsc/` is gitignored). Any ROM containing `"TSC16MSX"` in its first 512 bytes is auto-detected as `ROM_TSC16`.

### 2. Run Interactively with `czx`

```bash
/home/toyoshim/Work/czx/build/czx --desktop --scale 3 \
  --core-dir /home/toyoshim/Work/tsc/tools/bluemsx-tsc \
  --core bluemsx \
  target/msx2-player/tsc16_player_demo.rom
```

If keyboard input is dropped under Wayland + Chrome Remote Desktop, prefix the command with `CZX_FORCE_X11=1`.

### 3. Headless Verification & MCP Server

```bash
# Headless Python harness (boot, key input, PNG capture, WAV capture, register inspection)
python3 tools/msx-emu/msx_harness.py

# Stdio MCP server (msx_boot, msx_step, msx_key, msx_screenshot, msx_save_wav, msx_tsc_regs, msx_reset)
python3 tools/msx-emu/mcp_server.py
```
