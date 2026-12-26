#!/usr/bin/env python3
"""
MSX2 TSC-16 Player Flash Image Packer.

Compiles `examples/msx2-player/main.aun` with Aun, builds Bank 0 (MSX "AB"
header, "TSC16MSX" tag, slot mapper stub, 4x6 bitmap font, Song Directory),
and packs one or more (`.tscbnk`/`.tscbank`, Format 0 `.mid`) song pairs into
a single MSX2 cartridge Flash image (`.rom`) ready for modified blueMSX-TSC16
or real RP2350B MSX hardware.

Usage:
  python3 examples/msx2-player/pack_flash.py --demo -o target/msx2-player/tsc16_player_demo.rom
  python3 examples/msx2-player/pack_flash.py \\
      --song "SONG 1|COMPOSER|path/to/song1.tscbank|path/to/song1.mid" \\
      -o target/msx2-player/custom_player.rom
"""

from __future__ import annotations

import argparse
import pathlib
import struct
import subprocess
import tempfile
import zlib
from typing import List, Tuple

REPO_ROOT = pathlib.Path(__file__).resolve().parents[2]
MAX_SONGS = 48
PLAYER_DIR = pathlib.Path(__file__).resolve().parent
AUN_BIN = REPO_ROOT / "third_party" / "aun" / "target" / "release" / "aun"

# ---------------------------------------------------------------------------
# Crisp 4x6 ASCII Bitmap Font (each char = 6 rows of 4-bit patterns, bit3=left)
# 3x5 glyphs inside a 4x6 cell (1px right & bottom spacing for crisp readability)
# ---------------------------------------------------------------------------
GLYPHS_3X5 = {
    " ": ("...", "...", "...", "...", "..."),
    "!": (".#.", ".#.", ".#.", "...", ".#."),
    '"': ("#.#", "#.#", "...", "...", "..."),
    "#": ("#.#", "###", "#.#", "###", "#.#"),
    "$": (".##", "##.", ".#.", ".##", "##."),
    "%": ("#.#", "..#", ".#.", "#..", "#.#"),
    "&": (".#.", "#.#", ".#.", "#.#", ".##"),
    "'": (".#.", ".#.", "...", "...", "..."),
    "(": ("..#", ".#.", ".#.", ".#.", "..#"),
    ")": ("#..", ".#.", ".#.", ".#.", "#.."),
    "*": ("...", "#.#", ".#.", "#.#", "..."),
    "+": ("...", ".#.", "###", ".#.", "..."),
    ",": ("...", "...", "...", ".#.", "#.."),
    "-": ("...", "...", "###", "...", "..."),
    ".": ("...", "...", "...", "...", ".#."),
    "/": ("..#", "..#", ".#.", "#..", "#.."),
    "0": ("###", "#.#", "#.#", "#.#", "###"),
    "1": (".#.", "##.", ".#.", ".#.", "###"),
    "2": ("###", "..#", "###", "#..", "###"),
    "3": ("###", "..#", ".##", "..#", "###"),
    "4": ("#.#", "#.#", "###", "..#", "..#"),
    "5": ("###", "#..", "###", "..#", "###"),
    "6": ("###", "#..", "###", "#.#", "###"),
    "7": ("###", "..#", "..#", ".#.", ".#."),
    "8": ("###", "#.#", "###", "#.#", "###"),
    "9": ("###", "#.#", "###", "..#", "###"),
    ":": ("...", ".#.", "...", ".#.", "..."),
    ";": ("...", ".#.", "...", ".#.", "#.."),
    "<": ("..#", ".#.", "#..", ".#.", "..#"),
    "=": ("...", "###", "...", "###", "..."),
    ">": ("#..", ".#.", "..#", ".#.", "#.."),
    "?": ("###", "..#", ".##", "...", ".#."),
    "@": ("###", "#.#", "###", "#..", ".##"),
    "A": (".#.", "#.#", "###", "#.#", "#.#"),
    "B": ("##.", "#.#", "##.", "#.#", "##."),
    "C": (".##", "#..", "#..", "#..", ".##"),
    "D": ("##.", "#.#", "#.#", "#.#", "##."),
    "E": ("###", "#..", "##.", "#..", "###"),
    "F": ("###", "#..", "##.", "#..", "#.."),
    "G": (".##", "#..", "#.#", "#.#", ".##"),
    "H": ("#.#", "#.#", "###", "#.#", "#.#"),
    "I": ("###", ".#.", ".#.", ".#.", "###"),
    "J": ("..#", "..#", "..#", "#.#", ".#."),
    "K": ("#.#", "#.#", "##.", "#.#", "#.#"),
    "L": ("#..", "#..", "#..", "#..", "###"),
    "M": ("#.#", "###", "###", "#.#", "#.#"),
    "N": ("##.", "#.#", "#.#", "#.#", "#.#"),
    "O": (".#.", "#.#", "#.#", "#.#", ".#."),
    "P": ("##.", "#.#", "##.", "#..", "#.."),
    "Q": (".#.", "#.#", "#.#", ".##", "..#"),
    "R": ("##.", "#.#", "##.", "#.#", "#.#"),
    "S": (".##", "#..", ".#.", "..#", "##."),
    "T": ("###", ".#.", ".#.", ".#.", ".#."),
    "U": ("#.#", "#.#", "#.#", "#.#", "###"),
    "V": ("#.#", "#.#", "#.#", "#.#", ".#."),
    "W": ("#.#", "#.#", "###", "###", "#.#"),
    "X": ("#.#", "#.#", ".#.", "#.#", "#.#"),
    "Y": ("#.#", "#.#", ".#.", ".#.", ".#."),
    "Z": ("###", "..#", ".#.", "#..", "###"),
    "[": (".##", ".#.", ".#.", ".#.", ".##"),
    "\\": ("#..", "#..", ".#.", "..#", "..#"),
    "]": ("##.", ".#.", ".#.", ".#.", "##."),
    "^": (".#.", "#.#", "...", "...", "..."),
    "_": ("...", "...", "...", "...", "###"),
    "`": ("#..", ".#.", "...", "...", "..."),
    "|": (".#.", ".#.", ".#.", ".#.", ".#."),
    "~": ("...", ".##", "##.", "...", "..."),
}


def build_font_4x6() -> bytes:
    out = bytearray(96 * 6)
    for code in range(32, 128):
        ch = chr(code)
        rows = GLYPHS_3X5.get(ch) or GLYPHS_3X5.get(ch.upper()) or GLYPHS_3X5[" "]
        base = (code - 32) * 6
        for r in range(5):
            bits = 0
            for c in range(3):
                if rows[r][c] == "#":
                    bits |= 1 << (3 - c)
            out[base + r] = bits
        out[base + 5] = 0
    return bytes(out)


# ---------------------------------------------------------------------------
# Z80 Bank 0 Boot Stub ($4020): Map Page 2 ($8000..$BFFF) -> this slot, JP $6000
# ---------------------------------------------------------------------------
def build_boot_stub() -> bytes:
    """
    Standard MSX ROM slot setup:
      call 0x0138       ; RSLREG -> A = primary slot register
      rrca ; rrca       ; bits 1..0 = Page 1 primary slot (our cart)
      and  0x03
      ld   c, a
      ld   b, 0
      ld   hl, 0xFCC1   ; EXPTBL
      add  hl, bc
      ld   a, (hl)
      and  0x80         ; bit 7 = expanded slot flag
      or   c
      ld   c, a
      inc  hl ; inc hl ; inc hl ; inc hl  ; SLTTBL (0xFCC5 + slot)
      ld   a, (hl)
      and  0x0C         ; bits 3..2 = Page 1 secondary slot
      or   c
      ld   h, 0x80      ; map Page 2 ($8000..$BFFF)
      call 0x0024       ; ENASLT
      jp   0x6000       ; enter Aun CRT + main()
    """
    return bytes(
        [
            0xCD, 0x38, 0x01,  # call 0x0138 (RSLREG)
            0x0F, 0x0F,        # rrca; rrca
            0xE6, 0x03,        # and 3
            0x4F,              # ld c, a
            0x06, 0x00,        # ld b, 0
            0x21, 0xC1, 0xFC,  # ld hl, 0xFCC1 (EXPTBL)
            0x09,              # add hl, bc
            0x7E,              # ld a, (hl)
            0xE6, 0x80,        # and 0x80
            0xB1,              # or c
            0x4F,              # ld c, a
            0x23, 0x23, 0x23, 0x23,  # inc hl x4 -> SLTTBL
            0x7E,              # ld a, (hl)
            0xE6, 0x0C,        # and 0x0C
            0xB1,              # or c
            0x26, 0x80,        # ld h, 0x80
            0xCD, 0x24, 0x00,  # call 0x0024 (ENASLT)
            0xC3, 0x00, 0x60,  # jp 0x6000
        ]
    )


# ---------------------------------------------------------------------------
# Built-in Demo Bank & Multi-Channel Format-0 SMF Generator (Zero External Deps)
# ---------------------------------------------------------------------------
def make_patch_bytes(
    sample: int,
    level: int = 8,
    cutoff: int = 0x7000,
    fmode: int = 0,
    reso: int = 0,
    pan: int = 0,
    send: int = 40,
    lfo: Tuple[int, int, int, int, int] = (0, 0, 0, 0, 0),
    eg0_t: Tuple[int, int, int, int, int] = (0, 4, 36, 0, 28),
    eg0_l: Tuple[int, int, int, int, int] = (0, 127, 88, 88, 0),
    eg1_t: Tuple[int, int, int, int, int] = (0, 0, 0, 0, 0),
    eg1_l: Tuple[int, int, int, int, int] = (0, 0, 0, 0, 0),
    slot1: Tuple[int, int, int] = (3, 0, 0),  # (eg, dest, depth)
) -> bytes:
    p = bytearray(64)
    p[0] = sample & 0xFF
    p[1] = level & 0x7F
    p[2:4] = struct.pack("<H", cutoff & 0xFFFF)
    p[4] = fmode & 0x07
    p[5] = 0
    p[6] = reso & 0x7F
    p[7] = pan & 0xFF
    p[8] = send & 0x7F
    p[9] = 0
    p[10] = 0
    for i in range(5):
        p[11 + i] = lfo[i] & 0xFF
    # EG0
    for i in range(5):
        p[16 + i] = eg0_t[i] & 0x7F
        p[21 + i] = eg0_l[i] & 0x7F
    p[26] = 0
    # EG1
    for i in range(5):
        p[27 + i] = eg1_t[i] & 0x7F
        p[32 + i] = eg1_l[i] & 0x7F
    p[37] = 0
    # Slot 0: EG0 -> Volume (dest=1), depth=127
    p[49] = 0x01
    p[50] = 127
    # Slot 1
    p[51] = ((slot1[0] & 3) << 6) | (slot1[1] & 0x3F)
    p[52] = slot1[2] & 0xFF
    # Slots 2..3 unused
    p[53] = 0xC0
    p[55] = 0xC0
    return bytes(p)


def build_demo_bnk(voice_alloc: List[int], rev: Tuple[int, int, int, int]) -> bytes:
    """Build a valid TSC16.BNK v1 using built-in FM (240..246), PSG (247..254), and Noise (255)."""
    bnk = bytearray(9280)
    bnk[0:4] = b"TSCB"
    bnk[4:8] = struct.pack("<I", 1)
    bnk[8:12] = struct.pack("<I", 0)  # 0 user PCM bytes (all built-in chip waveforms)
    bnk[12:16] = bytes(rev)
    for ch, n in enumerate(voice_alloc[:16]):
        bnk[16 + ch] = n

    def set_patch(
        slot: int,
        name: str,
        patch_bytes: bytes,
        fm_link: int = 0,
        fm_ratio: int = 0,
        mod_slot: int = 0,
    ) -> None:
        m_off = 64 + slot * 16
        nm = name.encode("ascii")[:11]
        bnk[m_off : m_off + len(nm)] = nm
        bnk[m_off + 12] = fm_link
        bnk[m_off + 13] = fm_ratio & 0xFF
        bnk[m_off + 14] = mod_slot & 63
        bnk[m_off + 15] = 0x01
        p_off = 1088 + slot * 64
        bnk[p_off : p_off + 64] = patch_bytes

    # Patch 0: FM Lead (Carrier=Sine 240, Mod=Patch 16 Half-Sine 241 @ +12 semitones)
    set_patch(
        16,
        "FM_LEAD_M",
        make_patch_bytes(241, level=18, send=0, eg0_t=(0, 2, 34, 0, 22), eg0_l=(0, 127, 108, 108, 0)),
    )
    set_patch(
        0,
        "FM LEAD",
        make_patch_bytes(
            240,
            level=2,
            send=44,
            lfo=(0, 56, 7, 0, 0),
            eg0_t=(0, 2, 40, 0, 28),
            eg0_l=(0, 127, 120, 120, 0),
        ),
        fm_link=1,
        fm_ratio=12,
        mod_slot=16,
    )
    # Patch 1: FM Slap Bass (Carrier=Sine 240, Mod=Patch 17 Log-Saw 246 @ +0)
    set_patch(
        17,
        "FM_BASS_M",
        make_patch_bytes(246, level=16, send=0, eg0_t=(0, 0, 24, 0, 18), eg0_l=(127, 127, 102, 102, 0)),
    )
    set_patch(
        1,
        "FM BASS",
        make_patch_bytes(240, level=0, send=12, eg0_t=(0, 0, 32, 0, 20), eg0_l=(127, 127, 118, 118, 0)),
        fm_link=1,
        fm_ratio=0,
        mod_slot=17,
    )
    # Patch 2: Poly Saw Synth Pad (built-in Saw 251 + LP filter)
    set_patch(
        2,
        "SAW PAD",
        make_patch_bytes(
            251,
            level=10,
            cutoff=0x5400,
            fmode=1,
            reso=26,
            send=64,
            eg0_t=(0, 18, 42, 0, 38),
            eg0_l=(0, 127, 118, 118, 0),
            eg1_t=(0, 16, 46, 0, 36),
            eg1_l=(0, 127, 80, 80, 0),
            slot1=(1, 3, 28),
        ),
    )
    # Patch 3: Pulse 25% Chip Arp
    set_patch(
        3,
        "PULSE ARP",
        make_patch_bytes(248, level=8, send=48, eg0_t=(0, 0, 22, 0, 18), eg0_l=(127, 127, 112, 112, 0)),
    )
    # Patch 4: FM E.Piano / Bell (Carrier=240, Mod=Patch 18 Sine @ +19 = 3x harmonic!)
    set_patch(
        18,
        "FM_BELL_M",
        make_patch_bytes(240, level=16, send=0, eg0_t=(0, 0, 38, 0, 30), eg0_l=(127, 127, 92, 92, 0)),
    )
    set_patch(
        4,
        "FM BELL",
        make_patch_bytes(240, level=4, send=62, eg0_t=(0, 0, 52, 0, 42), eg0_l=(127, 127, 108, 108, 0)),
        fm_link=1,
        fm_ratio=19,
        mod_slot=18,
    )
    # Patch 5: Pitch-drop Kick (Triangle 250 + steep pitch drop EG1 -> Pitch)
    set_patch(
        5,
        "SYN KICK",
        make_patch_bytes(
            250,
            level=0,
            send=8,
            eg0_t=(0, 0, 26, 0, 14),
            eg0_l=(127, 127, 0, 0, 0),
            eg1_t=(0, 0, 14, 0, 14),
            eg1_l=(127, 127, 0, 0, 0),
            slot1=(1, 2, 42),
        ),
    )
    # Patch 6: Noise Snare (255 + BP/LP filter)
    set_patch(
        6,
        "SNARE",
        make_patch_bytes(
            255,
            level=4,
            cutoff=0x5A00,
            fmode=1,
            reso=18,
            send=36,
            eg0_t=(0, 0, 28, 0, 16),
            eg0_l=(127, 127, 0, 0, 0),
        ),
    )
    # Patch 7: Closed Hi-Hat (255 + HP filter)
    set_patch(
        7,
        "HI-HAT",
        make_patch_bytes(
            255,
            level=12,
            cutoff=0x6A00,
            fmode=3,
            reso=10,
            send=20,
            eg0_t=(0, 0, 14, 0, 10),
            eg0_l=(127, 127, 0, 0, 0),
        ),
    )
    return bytes(bnk)


def _vlq(n: int) -> bytes:
    buf = [n & 0x7F]
    n >>= 7
    while n:
        buf.append((n & 0x7F) | 0x80)
        n >>= 7
    return bytes(reversed(buf))


def build_smf_format0(ppqn: int, bpm: int, events: List[Tuple[int, int, bytes]]) -> bytes:
    """Build a strict Format 0 SMF from (tick, order, raw_midi_or_meta_bytes)."""
    events_sorted = sorted(events, key=lambda x: (x[0], x[1]))
    trk = bytearray()
    us_per_q = int(round(60_000_000 / bpm))
    trk.extend(b"\x00\xFF\x51\x03" + us_per_q.to_bytes(3, "big"))
    last_tick = 0
    for tick, _ord, payload in events_sorted:
        dt = max(0, tick - last_tick)
        trk.extend(_vlq(dt))
        trk.extend(payload)
        last_tick = tick
    trk.extend(b"\x00\xFF\x2F\x00")
    hdr = b"MThd" + struct.pack(">IHHH", 6, 0, 1, ppqn)
    return hdr + b"MTrk" + struct.pack(">I", len(trk)) + bytes(trk)


def make_demo_song_1() -> Tuple[str, str, bytes, bytes]:
    """CYBER HORIZON (144 BPM): FM Lead + FM Bass + Poly Saw Pad + Arp + Drums (A/B Loop)."""
    # Ch0: 2v (FM Lead), Ch1: 2v (FM Bass), Ch2: 3v (Saw Pad), Ch3: 1v (Pulse Arp),
    # Ch4: 1v (Kick), Ch5: 1v (Snare), Ch6: 1v (HiHat) => 11 voices total
    bnk = build_demo_bnk([2, 2, 3, 1, 1, 1, 1, 0], (36, 62, 48, 18))
    ppqn = 96
    step = 24  # 16th note
    ev: List[Tuple[int, int, bytes]] = []

    def add(tick: int, order: int, b: bytes) -> None:
        ev.append((tick, order, b))

    def note(ch: int, start: int, dur: int, n: int, vel: int) -> None:
        add(start, 20, bytes([0x90 | ch, n, vel]))
        add(start + dur, 10, bytes([0x80 | ch, n, 0]))

    # Init programs & stereo pan
    for ch, prog, pan in [
        (0, 0, 60),   # FM Lead center-left
        (1, 1, 64),   # FM Bass center
        (2, 2, 92),   # Saw Pad right
        (3, 3, 32),   # Pulse Arp left
        (4, 5, 64),   # Kick
        (5, 6, 72),   # Snare
        (6, 7, 44),   # HiHat
    ]:
        add(0, 1, bytes([0xC0 | ch, prog]))
        add(0, 2, bytes([0xB0 | ch, 10, pan]))

    # Marker A at tick 0 (4-bar seamless loop = 64 16th steps)
    add(0, 5, b"\xFF\x06\x01A")

    # Progression: Am - F - C - G (4 bars, 16 steps each)
    roots = [45, 41, 48, 43]  # A2, F2, C3, G2
    chords = [
        [57, 60, 64],
        [53, 57, 60],
        [60, 64, 67],
        [55, 59, 62],
    ]
    melody = [
        # Bar 0 (Am)
        (0, 3, 76), (3, 3, 72), (6, 2, 76), (8, 4, 79), (12, 2, 76), (14, 2, 74),
        # Bar 1 (F)
        (16, 4, 72), (20, 2, 74), (22, 2, 76), (24, 4, 77), (28, 4, 76),
        # Bar 2 (C)
        (32, 3, 79), (35, 3, 76), (38, 2, 79), (40, 4, 84), (44, 2, 83), (46, 2, 79),
        # Bar 3 (G)
        (48, 4, 81), (52, 2, 79), (54, 2, 76), (56, 4, 74), (60, 3, 76),
    ]
    for s, dur, n in melody:
        note(0, s * step, dur * step - 4, n, 118)

    for bar in range(4):
        b0 = bar * 16
        r = roots[bar]
        # Driving octave FM bass
        for s in range(16):
            bn = r if (s % 2 == 0) else r + 12
            vel = 116 if (s % 4 == 0) else 92
            note(1, (b0 + s) * step, step - 4, bn, vel)
        # Lush 3-voice Saw Pad
        for cn in chords[bar]:
            note(2, b0 * step, 16 * step - 6, cn, 88)
        # 16th Pulse Arp
        arp = chords[bar] + [chords[bar][0] + 12]
        for s in range(16):
            note(3, (b0 + s) * step, step - 6, arp[s % 4] + 12, 90)
        # Drums
        for s in range(16):
            t = (b0 + s) * step
            if s in (0, 6, 8, 10):
                note(4, t, step - 4, 40, 122)
            if s in (4, 12) or (bar == 3 and s == 15):
                note(5, t, step - 4, 60, 110)
            if s % 2 == 0 or s == 15:
                note(6, t, step // 2, 72, 92 if s % 4 == 0 else 68)

    loop_end = 64 * step
    add(loop_end, 30, b"\xFF\x06\x01B")
    smf = build_smf_format0(ppqn, 144, ev)
    return ("CYBER HORIZON (FM+PSG DEMO)", "TSC-16 DEMO", bnk, smf)


def make_demo_song_2() -> Tuple[str, str, bytes, bytes]:
    """NEON STARFIELD (128 BPM): FM Bell + FM Bass + Pad + Arp + Drums (A/B Loop)."""
    bnk = build_demo_bnk([4, 2, 2, 1, 1, 1, 1, 0], (48, 72, 40, 22))
    ppqn = 96
    step = 24
    ev: List[Tuple[int, int, bytes]] = []

    def add(tick: int, order: int, b: bytes) -> None:
        ev.append((tick, order, b))

    def note(ch: int, start: int, dur: int, n: int, vel: int) -> None:
        add(start, 20, bytes([0x90 | ch, n, vel]))
        add(start + dur, 10, bytes([0x80 | ch, n, 0]))

    for ch, prog, pan in [
        (0, 4, 40),   # FM Bell (2-op x 2 poly = 4 voices!)
        (1, 1, 64),   # FM Bass
        (2, 2, 96),   # Pad
        (3, 3, 28),   # Pulse Arp
        (4, 5, 64),   # Kick
        (5, 6, 76),   # Snare
        (6, 7, 52),   # HiHat
    ]:
        add(0, 1, bytes([0xC0 | ch, prog]))
        add(0, 2, bytes([0xB0 | ch, 10, pan]))

    add(0, 5, b"\xFF\x06\x01A")
    # Dm9 - Bbmaj7 - C9 - Am7
    roots = [50, 46, 48, 45]
    bells = [
        [62, 65, 69, 72, 76, 72, 69, 65],
        [58, 62, 65, 69, 74, 69, 65, 62],
        [60, 64, 67, 70, 74, 70, 67, 64],
        [57, 60, 64, 67, 72, 67, 64, 60],
    ]
    for bar in range(4):
        b0 = bar * 16
        r = roots[bar]
        for i, bn in enumerate(bells[bar]):
            note(0, (b0 + i * 2) * step, 4 * step - 6, bn, 108)
        for s in (0, 3, 6, 8, 11, 14):
            note(1, (b0 + s) * step, 2 * step - 4, r if s < 11 else r + 12, 112)
        note(2, b0 * step, 16 * step - 6, bells[bar][0] - 12, 82)
        note(2, b0 * step, 16 * step - 6, bells[bar][2] - 12, 82)
        for s in range(16):
            note(3, (b0 + s) * step, step - 6, bells[bar][s % 8] + 12, 74)
        for s in range(16):
            t = (b0 + s) * step
            if s in (0, 8, 10):
                note(4, t, step - 4, 38, 118)
            if s in (4, 12):
                note(5, t, step - 4, 62, 100)
            if s % 2 == 1:
                note(6, t, step // 2, 74, 82)

    add(64 * step, 30, b"\xFF\x06\x01B")
    return ("NEON STARFIELD (FM BELL)", "TSC-16 DEMO", bnk, build_smf_format0(ppqn, 128, ev))


def make_demo_song_3() -> Tuple[str, str, bytes, bytes]:
    """MIDNIGHT V9938 (160 BPM): High-energy Shooter Stage Theme (FM + Chip Drums)."""
    bnk = build_demo_bnk([2, 2, 2, 2, 1, 1, 1, 0], (28, 50, 56, 12))
    ppqn = 96
    step = 24
    ev: List[Tuple[int, int, bytes]] = []

    def add(tick: int, order: int, b: bytes) -> None:
        ev.append((tick, order, b))

    def note(ch: int, start: int, dur: int, n: int, vel: int) -> None:
        add(start, 20, bytes([0x90 | ch, n, vel]))
        add(start + dur, 10, bytes([0x80 | ch, n, 0]))

    for ch, prog, pan in [
        (0, 0, 56), (1, 1, 64), (2, 0, 84), (3, 3, 36), (4, 5, 64), (5, 6, 70), (6, 7, 48)
    ]:
        add(0, 1, bytes([0xC0 | ch, prog]))
        add(0, 2, bytes([0xB0 | ch, 10, pan]))

    add(0, 5, b"\xFF\x06\x01A")
    # Em - C - D - B7
    roots = [40, 48, 50, 47]
    lead = [
        (0, 2, 76), (2, 2, 79), (4, 2, 83), (6, 2, 79), (8, 4, 88), (12, 2, 86), (14, 2, 83),
        (16, 2, 84), (18, 2, 83), (20, 2, 79), (22, 2, 76), (24, 6, 79), (30, 2, 83),
        (32, 2, 81), (34, 2, 83), (36, 2, 86), (38, 2, 81), (40, 4, 88), (44, 4, 86),
        (48, 2, 83), (50, 2, 79), (52, 2, 78), (54, 2, 75), (56, 6, 71),
    ]
    for s, dur, n in lead:
        note(0, s * step, dur * step - 4, n, 120)
        # Stereo harmony echo on Ch 2 (2-op FM Lead delayed 1/8th)
        if s + 2 < 63:
            note(2, (s + 2) * step, dur * step - 4, n - 5, 86)

    for bar in range(4):
        b0 = bar * 16
        r = roots[bar]
        for s in range(16):
            note(1, (b0 + s) * step, step - 4, r if s % 4 != 2 else r + 12, 118)
            note(3, (b0 + s) * step, step - 8, r + 24 + (0 if s % 2 == 0 else 7), 84)
            t = (b0 + s) * step
            if s % 4 == 0:
                note(4, t, step - 4, 40, 124)
            if s in (4, 12):
                note(5, t, step - 4, 60, 114)
            if s % 2 == 0:
                note(6, t, step // 2, 74, 86)

    add(64 * step, 30, b"\xFF\x06\x01B")
    return ("MIDNIGHT V9938 (STG DEMO)", "TSC-16 DEMO", bnk, build_smf_format0(ppqn, 160, ev))


def load_bank_bytes(path: pathlib.Path) -> bytes:
    raw = path.read_bytes()
    if raw[:4] == b"TSCB":
        return raw
    # Convert .tscbank JSON via tscbank2bnk
    with tempfile.NamedTemporaryFile(suffix=".tscbnk", delete=False) as tmp:
        tmp_path = pathlib.Path(tmp.name)
    try:
        subprocess.run(
            [
                "cargo",
                "run",
                "--release",
                "-p",
                "tsc-ui",
                "--bin",
                "tscbank2bnk",
                "--",
                str(path),
                str(tmp_path),
            ],
            cwd=REPO_ROOT,
            check=True,
        )
        return tmp_path.read_bytes()
    finally:
        tmp_path.unlink(missing_ok=True)


def build_player_aun(out_dir: pathlib.Path) -> bytes:
    out_dir.mkdir(parents=True, exist_ok=True)
    subprocess.run(
        [
            str(AUN_BIN),
            "build",
            "--release",
            "--opt",
            "size",
            "--format",
            "bin",
            "--code-origin",
            "0x6000",
            "--ram-base",
            "0xC000",
            str(PLAYER_DIR / "main.aun"),
            "-o",
            str(out_dir),
        ],
        cwd=REPO_ROOT,
        check=True,
    )
    code = (out_dir / "main.bin").read_bytes()
    if len(code) > 24576:
        raise RuntimeError(f"Player binary too large ({len(code)} B > 24576 B)")
    return code


def build_player_banks(player_code: bytes) -> bytearray:
    """Build banks 0..3 (32 KiB): header, font and empty song directory, then the player @ $6000."""
    flash = bytearray(0x8000)
    # Bank 0 ($4000..$5FFF -> Flash 0x0000..0x1FFF)
    flash[0:2] = b"AB"
    flash[2:4] = struct.pack("<H", 0x4020)
    flash[0x10:0x18] = b"TSC16MSX"
    stub = build_boot_stub()
    flash[0x20 : 0x20 + len(stub)] = stub
    font = build_font_4x6()
    flash[0x1300 : 0x1300 + len(font)] = font  # $5300, above the TSC-16 registers

    # Player code @ $6000 -> Flash 0x2000
    flash[0x2000 : 0x2000 + len(player_code)] = player_code

    # Song Directory Header @ $43F0 -> Flash 0x03F0
    flash[0x03F0:0x03F4] = b"TSCD"
    return flash


def build_image() -> bytes:
    """Build the player without songs, as the web pages install it."""
    image = build_player_banks(build_player_aun(REPO_ROOT / "target" / "msx2-player"))
    # The pages compare this word to offer updates.
    struct.pack_into("<I", image, 0x03E0, zlib.crc32(image))
    return bytes(image)


def pack_flash_rom(
    player_code: bytes,
    songs: List[Tuple[str, str, bytes, bytes]],
    out_path: pathlib.Path,
) -> None:
    if len(songs) > MAX_SONGS:
        raise ValueError(f"Maximum {MAX_SONGS} songs supported in Bank 0 directory")

    flash = build_player_banks(player_code)
    flash[0x03F4] = len(songs)

    def align256() -> int:
        rem = len(flash) & 0xFF
        if rem:
            flash.extend(b"\xFF" * (256 - rem))
        return len(flash)

    for idx, (title, composer, bnk_bytes, smf_bytes) in enumerate(songs):
        bnk_off = align256()
        flash.extend(bnk_bytes)
        smf_off = align256()
        flash.extend(smf_bytes)

        # Detect if SMF has A/B markers
        has_ab = (b"\xFF\x06\x01A" in smf_bytes) and (b"\xFF\x06\x01B" in smf_bytes)
        flags = 0x03 if has_ab else 0x01
        def_rev = bnk_bytes[12] if len(bnk_bytes) >= 16 else 32

        entry = bytearray(64)
        entry[0:4] = struct.pack("<I", bnk_off)
        entry[4:8] = struct.pack("<I", smf_off)
        entry[8:12] = struct.pack("<I", len(smf_bytes))
        entry[12] = flags
        entry[13] = def_rev
        t_bytes = title.upper().encode("ascii", errors="replace")[:32]
        c_bytes = composer.upper().encode("ascii", errors="replace")[:16]
        entry[16 : 16 + len(t_bytes)] = t_bytes
        entry[48 : 48 + len(c_bytes)] = c_bytes

        d_off = 0x0400 + idx * 64
        flash[d_off : d_off + 64] = entry
        print(
            f"  [{idx + 1:02d}] {title:<32} | bnk @ 0x{bnk_off:06X} ({len(bnk_bytes):6d} B) "
            f"| smf @ 0x{smf_off:06X} ({len(smf_bytes):5d} B) | AB={'Y' if has_ab else 'N'}"
        )

    # Pad to 8 KiB bank boundary
    rem = len(flash) & 0x1FFF
    if rem:
        flash.extend(b"\xFF" * (0x2000 - rem))

    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_bytes(flash)
    print(f"Wrote {out_path} ({len(flash)} bytes, {len(flash) // 8192} x 8 KiB banks)")


def main() -> None:
    ap = argparse.ArgumentParser(description="Pack MSX2 TSC-16 Player Flash ROM")
    ap.add_argument("--demo", action="store_true", help="Include 3 built-in FM+PSG demo songs")
    ap.add_argument(
        "--song",
        action="append",
        default=[],
        help="Add song as 'TITLE|COMPOSER|bank.tscbnk_or_tscbank|song.mid'",
    )
    ap.add_argument(
        "-o",
        "--output",
        default=str(REPO_ROOT / "target" / "msx2-player" / "tsc16_player_demo.rom"),
        help="Output MSX2 Flash ROM path",
    )
    ap.add_argument(
        "--image",
        type=pathlib.Path,
        help="Only write the player without songs, for the web pages",
    )
    args = ap.parse_args()
    if args.image:
        args.image.parent.mkdir(parents=True, exist_ok=True)
        args.image.write_bytes(build_image())
        return

    out_path = pathlib.Path(args.output)
    player_code = build_player_aun(REPO_ROOT / "target" / "msx2-player")
    print(f"Compiled Aun player: {len(player_code)} bytes")

    songs: List[Tuple[str, str, bytes, bytes]] = []
    if args.demo or not args.song:
        songs.append(make_demo_song_1())
        songs.append(make_demo_song_2())
        songs.append(make_demo_song_3())

    for spec in args.song:
        parts = spec.split("|")
        if len(parts) != 4:
            raise ValueError(f"--song must be 'TITLE|COMPOSER|bank|mid', got {spec!r}")
        title, composer, bnk_p, mid_p = parts
        songs.append(
            (
                title,
                composer,
                load_bank_bytes(pathlib.Path(bnk_p)),
                pathlib.Path(mid_p).read_bytes(),
            )
        )

    pack_flash_rom(player_code, songs, out_path)


if __name__ == "__main__":
    main()
