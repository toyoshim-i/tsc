# TSC-16 Famicom Music Player & Monitor

A native Famicom (`RP2A03` / 6502) music player and real-time telemetry monitor for the RP2350B TSC-16 cartridge, written in pure Aun (`target famicom : mos6502(rp2a03)`).

## Features

- **Attribute-Clash-Free 32×30 Cyber-Dark UI** (safe area `Col 1..30 × Row 1..28`):
  - Header bar with playback mode (`[SMF]` / `[DIR]`), state (`PLAY` / `PAUS` / `FADE` / `STOP`), BPM, and `MM:SS` elapsed time
  - Active track title, composer, and Master `L` / `R` 64-step smooth VU meters + loop counter
  - **64×16 double-buffered pixel oscilloscope** rendered to CHR-RAM (`$0800..$09FF`) with zero tearing
  - **16-voice monitor** (`0..F`): MIDI channel, FM link (`*`), note name (`C-4`), **10-octave piano keyboard (`C0..B9`)** with **16 hardware sprites** (white/black key shapes, normal/FM/trigger-flash colors, max 1 sprite per scanline), 32-step smooth level meter, and 16-step pan bar
  - **4-row scrolling playlist** (up to 48 tracks) with hardware sprite cursor
- **Zero-Wait Native Cartridge Operation**:
  - Uses Flash `XFER target = 4` (`.tscbnk` bulk load) and Flash Format-0 SMF playback (`SEQ_ADDR` / `SEQ_FLAGS` / `SEQ_CMD`)
  - Reads zero-XIP telemetry mirrors at `$5100–$52FF`
  - Boots idle (`[DIR] STOP`) so live USB-MIDI playback can be monitored immediately without SMF interference
  - Strict VBlank NMI blitter (`< 2,000` cycles worst-case inside the 2,273-cycle NTSC VBlank window)

## Install from the Browser

The [song page](https://toyoshim-i.github.io/tsc/songs/) installs the player over USB and adds, sorts and deletes songs without a new UF2. `pack_flash.py --image OUT` writes the image without songs that the page installs.

## Build & Pack UF2

### 1. Built-in 3-Song FM+PSG Demo UF2

```bash
python3 examples/fc-player/pack_flash.py --demo \
  -o target/fc-player/tsc16_fc_demo.uf2
```

### 2. Custom Playlist UF2 (up to 48 Songs)

```bash
python3 examples/fc-player/pack_flash.py \
  --song "SONG 1|COMPOSER|path/to/song1.tscbank|path/to/song1.mid" \
  --song "SONG 2|COMPOSER|path/to/song2.tscbnk|path/to/song2.mid" \
  -o target/fc-player/custom_fc_player.uf2
```

- **`--song` format**: `TITLE|COMPOSER|BANK_PATH|SMF_PATH`
  - `BANK_PATH` accepts either binary `.tscbnk` (`TSCB`) or JSON `.tscbank` (converted automatically via `tscbank2bnk`).
  - `SMF_PATH` must be a **Format 0** Standard MIDI File (`.mid`). Falcom `A`/`B` loop markers (`FF 06 01 41` / `42`) are detected automatically.
- Flash the generated `.uf2` to the RP2350B Famicom cartridge in BOOTSEL mode.
- By default, `pack_flash.py` clears the USB iNES game slot headers (`0x103C_0000` / `0x103E_0000`) while preserving battery save sectors so the cartridge boots directly into the native player (pass `--keep-usb-game` to skip this).

## Controls (Controller I & Famicom Expansion Port)

| Button | Action |
| --- | --- |
| `Up` / `Down` | Select track in playlist (with auto-repeat, around both ends) |
| `A` | Load selected bank (`XFER target = 4`) and start playback |
| `Start` | Pause / Resume (or Play if stopped) |
| `B` | Stop playback (`Select + B` = 1-second Fadeout) |
| `Select` | Loops of a song with A/B markers: 1, 2 (default), 3, `INF` |
| `Left` / `Right` | Adjust Reverb return level (`-4` / `+4`) |

After the chosen number of loops, a song fades out over 4 seconds. A song without
markers plays once. The next one starts when the last sound has died away. The first song follows the last.
`INF` never leaves the song. Stopping or fading out by hand ends the sequence.

## Flash Layout

| Address Range | Size | Contents |
| --- | ---: | --- |
| `0x1000_0000..0x1003_FFFF` | 256 KiB | RP2350B Famicom firmware (`aun/rp2350b_fc.aun`) |
| `0x1004_0000..0x1004_1FFF` | 8 KiB | Native Page 0 (`$6000..$7FFF`): Song Directory + CHR-RAM tileset |
| `0x1004_2000..0x1004_9FFF` | 32 KiB | Native Pages 1..4 (`$8000..$FFFF`): Compiled 6502 player (`main.bin`) |
| `0x1005_0000..0x1023_FFFF` | 1.94 MiB | Packed `.tscbnk` and `.mid` payloads (more go down from the end, in place of battery saves) |
| `0x1024_0000..0x103F_FFFF` | 1.75 MiB | Reserved for FC USB game slots & battery saves |
