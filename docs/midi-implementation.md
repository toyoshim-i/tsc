# TSC-16 MIDI Implementation Chart

This chart covers performance MIDI for **M-VAVE FM-1** (VAVE) and
**TSC-16 Cartridge Synth** (VST3 / CLAP). Both accept channels 1–16 and
share a 16-voice budget per unit or plugin instance. A normal note takes
one voice and an FM 2-op note takes two adjacent voices.

The [Pico 2, Famicom, and MSX MIDI implementation](pico2-eval-spec.md#shared-rp2350-midi-implementation)
uses the same unified `aun/synth/midi.aun` router, default channel allocation, performance CCs, RPN 0, and GS
Voice Reserve as FM-1. It accepts [bank transfers](#rp2350-bank-transfer) and the RP2350
register and memory SysEx commands. See [FC standalone mode](fc-cartridge-spec.md#phase-12--usb-midi-and-native-sound-transfers)
for testing with a saved cartridge.

## Receive

| Message | VAVE | VST3 / CLAP | Behavior |
| --- | --- | --- | --- |
| Note On / Note Off | Yes | Yes | Notes and velocity use 0–127. Note On with velocity 0 is Note Off. Notes use the channel's assigned voice pool. |
| Pitch Bend | Yes | Yes | 14-bit wheel with center 8192. Default range ±2 semitones. |
| CC 1 Modulation | Yes | Yes | LFO amplitude, default 0. |
| CC 7 Channel Volume | Yes | Yes | Default 127. Combined with Note On velocity and CC 11. |
| CC 10 Pan | Yes | Yes | Center 64. Applies an offset of −64 to +63 to the patch pan. |
| CC 11 Expression | Yes | Yes | Default 127. Volume register = floor(velocity × CC 7 × CC 11 / 127²). |
| CC 74 Cutoff | Yes | Yes | Filter cutoff offset, −64 to +63, centered at 64. |
| CC 76 Vibrato Rate | Yes | Yes | LFO rate offset, −64 to +63, centered at 64. |
| CC 91 Reverb Send | Yes | Yes | Default 127. The send also depends on the patch send and the global reverb setting. |
| CC 101 / 100 and CC 6 / 38 | RPN 0 | RPN 0 | Select Pitch Bend Sensitivity and enter semitones and cents. |
| CC 99 / 98 NRPN Select | Cancels RPN selection | Cancels RPN selection | NRPN data parameters are unsupported. |
| CC 120 All Sound Off / CC 123 All Notes Off | Yes | Yes | Both trigger key-off on the channel. The patch's release envelope still applies. |
| CC 0 Bank Select | Yes | — | VAVE selects U (0) or B (1) for the next Program Change. |
| Program Change | Yes | CLAP only | VAVE selects a program in the chosen bank. CLAP selects a slot in the loaded patch set. The current VST3 MIDI wrapper does not deliver Program Change. |
| GS Voice Reserve SysEx | USB MIDI | — | VAVE applies the message to its 16-voice pool. VST3 / CLAP uses the plugin's **ROUTING** settings. |
| Sustain, poly/channel pressure, other CCs, MIDI clock and transport | — | — | No synth action. |

The performance CCs affect both new and already sounding notes. In an FM
pair, the carrier receives volume, pan, cutoff, modulation, rate and
send. Pitch bend affects both operators. Neither target emits performance
MIDI from the synth.

### RPN 0 example

To set channel 1 to ±12 semitones and 50 cents, send the following CCs in
order. The range change also affects held notes, using the current wheel
position.

| Order | CC | Value |
| --- | --- | --- |
| Select RPN 0 | 101, then 100 | 0, then 0 |
| Set sensitivity | 6, then 38 | 12 semitones, then 50 cents |
| Deselect RPN | 101, then 100 | 127, then 127 |

CC 6 accepts 0–127 semitones. CC 38 accepts 0–99 cents and clamps higher
values to 99. RPN Null deselects the parameter and preserves the current
range. For VST3, the DAW must forward the CC sequence in order. Use
distinct timestamps when the host groups simultaneous CCs by controller.

## Banks and Voice Routing

| | VAVE | VST3 / CLAP |
| --- | --- | --- |
| Banks | Factory B00–B15 and user U00–U63 (`TSC16.BNK`). Bank Select starts at U. U Program Changes are ignored until a user bank is loaded. | One loaded `.tscbank` patch set, slots 00–63. |
| Voice allocation | Without a user bank, channels 1–8 reserve one voice each and channel 16 reserves eight. Loading a `TSC16.BNK` whose header ROUTING totals 1–16 voices (at boot, after USB storage eject, or by SysEx bank transfer) sets the reserve from it. GS Voice Reserve over USB or the local **GLOBAL → ROUTE** controls can change the allocation afterwards. | **ROUTING** sets each channel's enabled state, polyphony, FM mode and initial program. These settings remain in effect when the song sends GS Voice Reserve. |
| FM assignment | The selected patch determines whether a note uses an FM pair. A channel with only one reserved voice cannot play an FM patch. | **ROUTING** determines how many voices to reserve per note. An FM patch uses its modulator when the channel is in FM mode. |
| Local controls | The panel keyboard uses **KBD CH** (default 16), with its own velocity curve. The panel pan and bend offsets add to that channel's MIDI values. | Initial programs follow the loaded bank's routing. The DAW provides the MIDI input. |

Both allocators use a released slot if available and steal the oldest
held slot when the configured pool is full.

## System Exclusive (VAVE)

VAVE accepts the following SysEx messages over USB MIDI. VST3 / CLAP
ignores SysEx.

### GS Voice Reserve

`F0 41 <dev> 42 12 40 01 10 <v1> … <v16> <sum> F7` (26 bytes
including `F0` and `F7`)

- `<dev>` is `10`–`1F` or `7F`.
- `<v1>`…`<v16>` follow GS part order: part 1 is MIDI channel 10, parts
  2–10 are channels 1–9 and parts 11–16 are channels 11–16.
- `<sum>` is the Roland checksum over `40 01 10 <v1> … <v16>`. A message
  with a bad checksum is ignored.
- The new reserve applies at the next audio block and keys off all
  voices. Voices are assigned in MIDI channel order; when the total exceeds
  16, later channels get only the remainder.

### TSC-16 bank transfer

`F0 7D 54 53 <cmd> … F7` writes a `TSC16.BNK` image into the FM-1 data
flash and loads it. `7D` is the non-commercial manufacturer ID and `54 53`
is ASCII `TS`. Each command returns an ACK frame and the sender waits
for it before sending the next frame.

| Command | Request | ACK |
| --- | --- | --- |
| `00` PING | `F0 7D 54 53 00 F7` | `F0 7D 54 53 7F 00 01 F7` |
| `01` BEGIN | `F0 7D 54 53 01 <len0> <len1> <len2> <len3> <len4> F7` | `F0 7D 54 53 7F 01 <status> F7` |
| `02` DATA | `F0 7D 54 53 02 <seq_lo> <seq_hi> <packed data> F7` | `F0 7D 54 53 7F 02 <status> <seq_lo> <seq_hi> F7` |
| `03` COMMIT | `F0 7D 54 53 03 F7` | `F0 7D 54 53 7F 03 <status> F7` |

- **BEGIN** silences all voices and starts a transfer. The image length
  is sent as five 7-bit groups, least significant first. It must be at
  least 9280 bytes (`0x2440`, the header, patches and sample table) and
  at most 282,624 bytes (276 KiB). Status `0` is OK, `1` is a
  truncated frame and `2` is a bad length.
- **DATA** carries 512 bytes of the image at offset `seq × 512`, with
  `seq` split into two 7-bit bytes. The last chunk may be shorter. Each
  group of up to 7 bytes is sent as a high-bit byte (bit *k* is bit 7 of
  byte *k*) followed by the low 7 bits of each byte. Chunks must arrive
  in order. Status `0` is OK, `1` is a truncated frame (this ACK has no
  `seq`), `2` means no transfer is active and `3` means an unexpected
  `seq`. Flash is written as data arrives, so an interrupted transfer
  leaves the stored bank incomplete.
- **COMMIT** writes the last flash sector and validates the image: magic,
  PCM length (at most 256 KiB) and CRC32. A CRC field of 0 skips the CRC
  check, and the version field is not checked. On success it loads the patches and samples, sets
  the voice reserve from the bank's ROUTING when it totals 1–16, resets each
  channel's program and applies the bank's reverb. Status `0` is OK, `1`
  means no transfer is active and `2` means the image failed validation.

The bank image format, including the `routing[16]` header field, is
described in `fm1/tsc16/tsc_bank.h`. The web app's **Send Bank** button
uses this protocol.

### RP2350 bank transfer

Pico 2, FC, and MSX use the same commands and ACKs as FM-1. In the web app,
allow MIDI SysEx, select the board as MIDI output and click **Send Bank**.
The board streams a version 1 image directly into SRAM. It accepts up to
256 KiB of PCM and optional padding to the next 512-byte boundary.
BEGIN silences the synth and replaces the current bank. If the transfer
stops or validation fails, resend the whole bank before playing. Power
loss clears the bank. The cartridge game and save flash are unaffected.

COMMIT applies reverb, resets each channel to patch 0, and resets per-channel
performance controllers (volume, expression, pan, modulation, cutoff, vibrato
rate, reverb send, pitch bend, and RPN 0 sensitivity) to their defaults. The voice counts
at header offsets 16–31 replace the current allocation if their sum is 1–16.
Use MIDI Program Change to select a patch. Its metadata determines whether
the note needs two adjacent reserved voices for FM. The payload CRC excludes
the header and sector padding.

See the [VST3 / CLAP specification](vst-spec.md) for plugin routing and
the [MIDI Association CC table](https://midi.org/midi-1-0-control-change-messages)
for the wire-level RPN definition.
