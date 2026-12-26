#!/usr/bin/env python3
"""
Famicom TSC-16 Player RP2350B Flash UF2 Packer.

Compiles `examples/fc-player/main.aun` (6502/RP2A03) with Aun, builds Native
Page 0 ($6000..$7FFF: Song Directory + 8x8 BG/Sprite CHR-RAM tileset), packs
one or more (`.tscbnk`/`.tscbank`, Format 0 `.mid`) song pairs, and merges
everything with `target/aun-rp2350b-fc/rp2350b_fc.uf2` into a single drag-and-
drop UF2 ready for the RP2350B Famicom cartridge.

Usage:
  python3 examples/fc-player/pack_flash.py --demo -o target/fc-player/tsc16_fc_demo.uf2
  python3 examples/fc-player/pack_flash.py \\
      --song "SONG 1|COMPOSER|path/to/song1.tscbank|path/to/song1.mid" \\
      --song "SONG 2|COMPOSER|path/to/song2.tscbnk|path/to/song2.mid" \\
      -o target/fc-player/custom_fc_player.uf2
"""

from __future__ import annotations

import argparse
import importlib.util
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
FC_FW_UF2 = REPO_ROOT / "target" / "aun-rp2350b-fc" / "rp2350b_fc.uf2"

FLASH_BASE = 0x1000_0000
PAGE0_ADDR = 0x1004_0000      # 8 KiB native Page 0 ($6000..$7FFF)
PRG_ADDR = 0x1004_2000        # 32 KiB native Pages 1..4 ($8000..$FFFF)
SONG_DATA_ADDR = 0x1005_0000  # Start of packed .tscbnk / .mid payloads
EXT_START = 0x1024_0000       # Reserved for FC USB large-game EXT + STORE/saves
HIGH_FLASH_START = 0x1040_0000
FLASH_LIMIT = 0x1100_0000     # 16 MiB W25Q128
USB_SLOT0_HDR = 0x103C_0000   # Cleared so native PRG boots instead of stale USB game
USB_SLOT1_HDR = 0x103E_0000

UF2_MAGIC0 = 0x0A324655
UF2_MAGIC1 = 0x9E5D5157
UF2_MAGIC_END = 0x0AB16F30
UF2_FLAG_FAMILY = 0x00002000
RP2350_ARM_S_FAMILY = 0xE48BFF59


def _load_msx_packer():
    """Reuse demo song generator and .tscbank converter from examples/msx2-player."""
    spec = importlib.util.spec_from_file_location(
        "msx_pack_flash", REPO_ROOT / "examples" / "msx2-player" / "pack_flash.py"
    )
    mod = importlib.util.module_from_spec(spec)
    assert spec and spec.loader
    spec.loader.exec_module(mod)
    return mod


# ---------------------------------------------------------------------------
# Crisp 8x8 ASCII Bitmap Font (0x20..0x5F -> tiles 0x00..0x3F)
# 6x7 glyphs inside 8x8 cells (1px right & bottom breathing room)
# ---------------------------------------------------------------------------
FONT_8X8 = {
    " ": (0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00),
    "!": (0x18, 0x18, 0x18, 0x18, 0x18, 0x00, 0x18, 0x00),
    '"': (0x66, 0x66, 0x24, 0x00, 0x00, 0x00, 0x00, 0x00),
    "#": (0x24, 0x7E, 0x24, 0x24, 0x7E, 0x24, 0x00, 0x00),
    "$": (0x18, 0x3E, 0x60, 0x3C, 0x06, 0x7C, 0x18, 0x00),
    "%": (0x62, 0x64, 0x08, 0x10, 0x26, 0x46, 0x00, 0x00),
    "&": (0x30, 0x48, 0x30, 0x52, 0x4C, 0x36, 0x00, 0x00),
    "'": (0x18, 0x18, 0x30, 0x00, 0x00, 0x00, 0x00, 0x00),
    "(": (0x0C, 0x18, 0x30, 0x30, 0x30, 0x18, 0x0C, 0x00),
    ")": (0x30, 0x18, 0x0C, 0x0C, 0x0C, 0x18, 0x30, 0x00),
    "*": (0x00, 0x24, 0x18, 0x7E, 0x18, 0x24, 0x00, 0x00),
    "+": (0x00, 0x18, 0x18, 0x7E, 0x18, 0x18, 0x00, 0x00),
    ",": (0x00, 0x00, 0x00, 0x00, 0x00, 0x18, 0x18, 0x30),
    "-": (0x00, 0x00, 0x00, 0x7E, 0x00, 0x00, 0x00, 0x00),
    ".": (0x00, 0x00, 0x00, 0x00, 0x00, 0x18, 0x18, 0x00),
    "/": (0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x00, 0x00),
    "0": (0x3C, 0x66, 0x6E, 0x76, 0x66, 0x66, 0x3C, 0x00),
    "1": (0x18, 0x38, 0x18, 0x18, 0x18, 0x18, 0x7E, 0x00),
    "2": (0x3C, 0x66, 0x06, 0x1C, 0x30, 0x60, 0x7E, 0x00),
    "3": (0x3C, 0x66, 0x06, 0x1C, 0x06, 0x66, 0x3C, 0x00),
    "4": (0x0C, 0x1C, 0x3C, 0x6C, 0x7E, 0x0C, 0x0C, 0x00),
    "5": (0x7E, 0x60, 0x7C, 0x06, 0x06, 0x66, 0x3C, 0x00),
    "6": (0x3C, 0x60, 0x7C, 0x66, 0x66, 0x66, 0x3C, 0x00),
    "7": (0x7E, 0x06, 0x0C, 0x18, 0x18, 0x18, 0x18, 0x00),
    "8": (0x3C, 0x66, 0x66, 0x3C, 0x66, 0x66, 0x3C, 0x00),
    "9": (0x3C, 0x66, 0x66, 0x3E, 0x06, 0x0C, 0x38, 0x00),
    ":": (0x00, 0x18, 0x18, 0x00, 0x18, 0x18, 0x00, 0x00),
    ";": (0x00, 0x18, 0x18, 0x00, 0x18, 0x18, 0x30, 0x00),
    "<": (0x06, 0x0C, 0x18, 0x30, 0x18, 0x0C, 0x06, 0x00),
    "=": (0x00, 0x00, 0x7E, 0x00, 0x7E, 0x00, 0x00, 0x00),
    ">": (0x60, 0x30, 0x18, 0x0C, 0x18, 0x30, 0x60, 0x00),
    "?": (0x3C, 0x66, 0x06, 0x1C, 0x18, 0x00, 0x18, 0x00),
    "@": (0x3C, 0x66, 0x6E, 0x6A, 0x6E, 0x60, 0x3C, 0x00),
    "A": (0x3C, 0x66, 0x66, 0x7E, 0x66, 0x66, 0x66, 0x00),
    "B": (0x7C, 0x66, 0x66, 0x7C, 0x66, 0x66, 0x7C, 0x00),
    "C": (0x3C, 0x66, 0x60, 0x60, 0x60, 0x66, 0x3C, 0x00),
    "D": (0x78, 0x6C, 0x66, 0x66, 0x66, 0x6C, 0x78, 0x00),
    "E": (0x7E, 0x60, 0x60, 0x7C, 0x60, 0x60, 0x7E, 0x00),
    "F": (0x7E, 0x60, 0x60, 0x7C, 0x60, 0x60, 0x60, 0x00),
    "G": (0x3C, 0x66, 0x60, 0x6E, 0x66, 0x66, 0x3E, 0x00),
    "H": (0x66, 0x66, 0x66, 0x7E, 0x66, 0x66, 0x66, 0x00),
    "I": (0x3C, 0x18, 0x18, 0x18, 0x18, 0x18, 0x3C, 0x00),
    "J": (0x1E, 0x0C, 0x0C, 0x0C, 0x6C, 0x6C, 0x38, 0x00),
    "K": (0x66, 0x6C, 0x78, 0x70, 0x78, 0x6C, 0x66, 0x00),
    "L": (0x60, 0x60, 0x60, 0x60, 0x60, 0x60, 0x7E, 0x00),
    "M": (0x63, 0x77, 0x7F, 0x6B, 0x63, 0x63, 0x63, 0x00),
    "N": (0x66, 0x76, 0x7E, 0x7E, 0x6E, 0x66, 0x66, 0x00),
    "O": (0x3C, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x00),
    "P": (0x7C, 0x66, 0x66, 0x7C, 0x60, 0x60, 0x60, 0x00),
    "Q": (0x3C, 0x66, 0x66, 0x66, 0x6A, 0x6C, 0x36, 0x00),
    "R": (0x7C, 0x66, 0x66, 0x7C, 0x6C, 0x66, 0x66, 0x00),
    "S": (0x3C, 0x66, 0x60, 0x3C, 0x06, 0x66, 0x3C, 0x00),
    "T": (0x7E, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00),
    "U": (0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x00),
    "V": (0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x18, 0x00),
    "W": (0x63, 0x63, 0x63, 0x6B, 0x7F, 0x77, 0x63, 0x00),
    "X": (0x66, 0x66, 0x3C, 0x18, 0x3C, 0x66, 0x66, 0x00),
    "Y": (0x66, 0x66, 0x66, 0x3C, 0x18, 0x18, 0x18, 0x00),
    "Z": (0x7E, 0x06, 0x0C, 0x18, 0x30, 0x60, 0x7E, 0x00),
    "[": (0x3C, 0x30, 0x30, 0x30, 0x30, 0x30, 0x3C, 0x00),
    "\\": (0x40, 0x20, 0x10, 0x08, 0x04, 0x02, 0x00, 0x00),
    "]": (0x3C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x3C, 0x00),
    "^": (0x18, 0x3C, 0x66, 0x00, 0x00, 0x00, 0x00, 0x00),
    "_": (0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x7E, 0x00),
}


def encode_tile_2bpp(pixels: List[List[int]]) -> bytes:
    """Convert an 8x8 array of color indices (0..3) into 16-byte NES 2bpp tile."""
    p0 = bytearray(8)
    p1 = bytearray(8)
    for r in range(8):
        b0 = 0
        b1 = 0
        for c in range(8):
            v = pixels[r][c] & 3
            if v & 1:
                b0 |= 1 << (7 - c)
            if v & 2:
                b1 |= 1 << (7 - c)
        p0[r] = b0
        p1[r] = b1
    return bytes(p0) + bytes(p1)


def build_chr_bg() -> bytes:
    """Build 128 BG CHR tiles (2048 bytes) for Pattern Table 0 ($0000..$07FF)."""
    tiles = [bytes(16)] * 128

    # 0x00..0x3F: ASCII 0x20..0x5F in Color 1 (plane 0 = glyph, plane 1 = 0)
    for code in range(0x20, 0x60):
        rows = FONT_8X8.get(chr(code), FONT_8X8[" "])
        tiles[code - 0x20] = bytes(rows) + bytes(8)

    # 0x40..0x48: 9 smooth horizontal level bar tiles (0..8 px filled)
    # Filled = Color 1 (bright green / white) with top highlight Color 2 (yellow / amber)
    # Empty trough = subtle dotted center line in Color 3 (dark green / dark gray)
    for px in range(9):
        grid = [[0] * 8 for _ in range(8)]
        for c in range(8):
            if c < px:
                grid[1][c] = 2
                for r in range(2, 6):
                    grid[r][c] = 1
            elif (c & 1) == 0:
                grid[3][c] = 3
        tiles[0x40 + px] = encode_tile_2bpp(grid)

    # 0x49..0x51: Pan bar tiles (0x49 = empty rail, 0x4A..0x51 = pan dot at px 0..7)
    for idx in range(9):
        grid = [[0] * 8 for _ in range(8)]
        for c in range(8):
            grid[3][c] = 2  # subtle blue horizontal rail
        if idx > 0:
            pos = idx - 1
            for r in range(1, 6):
                grid[r][pos] = 1  # bright cyan vertical indicator
                if pos + 1 < 8:
                    grid[r][pos + 1] = 1
        tiles[0x49 + idx] = encode_tile_2bpp(grid)

    # 0x54..0x56: 3-tile (24 px = 2 octaves) repeating Piano Keyboard
    # BG Pal 3: 0=Black (black keys/gap), 1=Dark Gray (seams), 2=White (white keys), 3=Mid Gray
    # Semitone per pixel: 0=C, 1=C#, 2=D, 3=D#, 4=E, 5=F, 6=F#, 7=G, 8=G#, 9=A, 10=A#, 11=B
    black_set = {1, 3, 6, 8, 10}
    kb_24 = [[0] * 24 for _ in range(8)]
    for x in range(24):
        st = x % 12
        is_black = st in black_set
        for r in range(4):
            if is_black:
                kb_24[r][x] = 0
            elif st in (4, 11):
                kb_24[r][x] = 2
            else:
                kb_24[r][x] = 2
        # Lower half (rows 4..6): white keys with dark-gray separators at white-key boundaries
        for r in range(4, 7):
            # Subtle divider on C#->D, D#->E, E->F, F#->G, G#->A, A#->B, B->C
            if st in (1, 3, 6, 8, 10):
                kb_24[r][x] = 3  # mid-gray shading under black keys
            elif st == 0 and x > 0:
                kb_24[r][x] = 1  # octave seam C
            else:
                kb_24[r][x] = 2
        kb_24[7][x] = 0  # 1px gap between voice rows
    for t_i in range(3):
        sub = [kb_24[r][t_i * 8 : (t_i + 1) * 8] for r in range(8)]
        tiles[0x54 + t_i] = encode_tile_2bpp(sub)

    # 0x57: Horizontal divider line
    div = [[0] * 8 for _ in range(8)]
    for c in range(8):
        div[3][c] = 2
    tiles[0x57] = encode_tile_2bpp(div)

    return b"".join(tiles)


def build_chr_spr() -> bytes:
    """Build 16 Sprite CHR tiles (256 bytes) for Pattern Table 1 ($1000..$10FF)."""
    tiles = [bytes(16)] * 16

    # 0x01: White-key press marker (3x7px vivid solid bar so active keys pop on CRT/LCD)
    g_w = [[0] * 8 for _ in range(8)]
    for r in range(7):
        g_w[r][0] = 1
        g_w[r][1] = 2 if (r == 0 or r == 6) else 3
        g_w[r][2] = 1
    tiles[0x01] = encode_tile_2bpp(g_w)

    # 0x02: Black-key press marker (3x4px vivid bar on top half)
    g_b = [[0] * 8 for _ in range(8)]
    for r in range(4):
        g_b[r][0] = 1
        g_b[r][1] = 3
        g_b[r][2] = 1
    tiles[0x02] = encode_tile_2bpp(g_b)

    # 0x03: Playlist cursor '>' arrow
    g_a = [[0] * 8 for _ in range(8)]
    arrow_w = [0, 2, 4, 6, 4, 2, 0, 0]
    for r, w in enumerate(arrow_w):
        for c in range(w):
            g_a[r][c + 1] = 3 if c == 0 else 1
    tiles[0x03] = encode_tile_2bpp(g_a)

    return b"".join(tiles)


def compile_fc_player(work_dir: pathlib.Path) -> bytes:
    if not AUN_BIN.exists():
        raise FileNotFoundError(f"Aun compiler not found at {AUN_BIN}")
    subprocess.run(
        [
            str(AUN_BIN),
            "build",
            "--release",
            str(PLAYER_DIR / "main.aun"),
            "-o",
            str(work_dir),
        ],
        check=True,
    )
    prg = (work_dir / "main.bin").read_bytes()
    if len(prg) != 32768:
        raise RuntimeError(f"Expected 32768 B PRG from main.aun, got {len(prg)} B")
    return prg


def ensure_fc_firmware(rebuild: bool) -> bytes:
    if rebuild or not FC_FW_UF2.exists():
        subprocess.run(
            [
                str(AUN_BIN),
                "build",
                "--release",
                str(REPO_ROOT / "aun" / "rp2350b_fc.aun"),
                "-o",
                str(FC_FW_UF2.parent),
            ],
            check=True,
        )
    return FC_FW_UF2.read_bytes()


def make_uf2_block(addr: int, payload: bytes) -> bytearray:
    assert len(payload) <= 256
    padded = payload.ljust(256, b"\x00")
    blk = bytearray(512)
    struct.pack_into(
        "<IIIIIIII",
        blk,
        0,
        UF2_MAGIC0,
        UF2_MAGIC1,
        UF2_FLAG_FAMILY,
        addr,
        256,
        0,
        0,
        RP2350_ARM_S_FAMILY,
    )
    blk[32:288] = padded
    struct.pack_into("<I", blk, 508, UF2_MAGIC_END)
    return blk


def append_region_uf2(blocks: List[bytearray], base_addr: int, data: bytes) -> None:
    assert (base_addr & 0xFF) == 0
    for off in range(0, len(data), 256):
        blocks.append(make_uf2_block(base_addr + off, data[off : off + 256]))


def build_page0(dir_entries: bytes, regions: int = 0) -> bytes:
    """Build the 8 KiB Native Page 0 ($6000..$7FFF) with the song directory."""
    page0 = bytearray(8192)
    page0[0:8] = b"TSC16FC\x00"
    page0[8] = len(dir_entries) // 64
    page0[9] = regions  # of 1 MiB at the end of the Flash that saves must not use
    page0[10] = MAX_SONGS
    # The player shows the first title without a number if there are no songs.
    entries = bytes(dir_entries) or b"NO SONGS".ljust(48)
    page0[0x0010 : 0x0010 + len(entries)] = entries
    chr_bg = build_chr_bg()
    chr_spr = build_chr_spr()
    assert len(chr_bg) == 2048 and len(chr_spr) == 256
    page0[0x0C10 : 0x0C10 + 2048] = chr_bg
    page0[0x1410 : 0x1410 + 256] = chr_spr
    return bytes(page0)


def build_image() -> bytes:
    """Build the player without songs, as the web pages install it."""
    with tempfile.TemporaryDirectory(prefix="tsc16_fc_player_") as td:
        image = bytearray(build_page0(b"") + compile_fc_player(pathlib.Path(td)))
    # The pages compare this word to offer updates.
    struct.pack_into("<I", image, 0x1FFC, zlib.crc32(image))
    return bytes(image)


def pack_fc_uf2(
    songs: List[Tuple[str, str, bytes, bytes]],
    out_uf2: pathlib.Path,
    rebuild_fw: bool = False,
    clear_usb_slots: bool = True,
    dump_flash: pathlib.Path | None = None,
) -> None:
    if len(songs) > MAX_SONGS:
        raise ValueError(f"Expected up to {MAX_SONGS} songs, got {len(songs)}")

    msx_mod = _load_msx_packer()
    fw_uf2 = ensure_fc_firmware(rebuild_fw)
    blocks = [bytearray(fw_uf2[i : i + 512]) for i in range(0, len(fw_uf2), 512)]
    for blk in blocks:
        addr = struct.unpack_from("<I", blk, 12)[0]
        if addr >= PAGE0_ADDR:
            raise RuntimeError(f"Firmware UF2 overlaps Page 0 at 0x{addr:08X}")

    with tempfile.TemporaryDirectory(prefix="tsc16_fc_player_") as td:
        prg_bytes = compile_fc_player(pathlib.Path(td))

    # Layout songs in Flash (avoiding 0x1024_0000..0x103F_FFFF reserved for USB EXT/STORE)
    # Games keep their saves from 0x1040_0000 up, so more songs go down from the end.
    cursor, top = SONG_DATA_ADDR, FLASH_LIMIT
    dir_entries = bytearray()
    song_regions: List[Tuple[int, bytes]] = []

    def alloc_blob(blob: bytes) -> int:
        nonlocal cursor, top
        aligned_len = (len(blob) + 4095) & ~4095
        if cursor + aligned_len <= EXT_START:
            addr = cursor
            cursor += aligned_len
        else:
            top -= aligned_len
            if top < HIGH_FLASH_START:
                raise RuntimeError("Total song data exceeds 16 MiB Flash capacity")
            addr = top
        song_regions.append((addr, blob))
        return addr

    for i, (title, composer, bnk, smf) in enumerate(songs):
        if bnk[:4] != b"TSCB":
            raise ValueError(f"Song {i} bank missing TSCB magic")
        if smf[:4] != b"MThd":
            raise ValueError(f"Song {i} SMF missing MThd magic")

        bnk_flash = alloc_blob(bnk)
        smf_flash = alloc_blob(smf)
        bnk_off = bnk_flash - FLASH_BASE
        smf_off = smf_flash - FLASH_BASE

        has_ab = (b"\xFF\x06\x01A" in smf) and (b"\xFF\x06\x01B" in smf)
        seq_flags = 0x03 if has_ab else 0x01
        # TSC16.BNK v1 header offset 12..15 = [REV_LEVEL, REV_TIME, REV_DAMP, REV_PREDLY]
        default_rev = min(127, bnk[12]) if len(bnk) >= 16 else 48

        title_b = title.upper().encode("ascii", "replace")[:32].ljust(32, b" ")
        comp_b = composer.upper().encode("ascii", "replace")[:16].ljust(16, b" ")
        entry = bytearray(64)
        entry[0:32] = title_b
        entry[32:48] = comp_b
        entry[48:51] = bnk_off.to_bytes(3, "little")
        entry[51:54] = smf_off.to_bytes(3, "little")
        entry[54] = seq_flags
        entry[55] = default_rev
        dir_entries.extend(entry)

        print(
            f"  [{i + 1:02d}] {title[:26]:<26s} | BNK @ 0x{bnk_off:06X} ({len(bnk):6d} B)"
            f" | SMF @ 0x{smf_off:06X} ({len(smf):5d} B) | {'A/B Loop' if has_ab else 'One-Shot'}"
        )

    page0 = build_page0(dir_entries, (FLASH_LIMIT - top + (1 << 20) - 1) >> 20)
    append_region_uf2(blocks, PAGE0_ADDR, page0)
    append_region_uf2(blocks, PRG_ADDR, prg_bytes)
    for addr, blob in song_regions:
        append_region_uf2(blocks, addr, blob)

    # Clear USB game headers (256 B @ 0x103C_0000 and 0x103E_0000) so FC boots native PRG
    if clear_usb_slots:
        append_region_uf2(blocks, USB_SLOT0_HDR, b"\xff" * 256)
        append_region_uf2(blocks, USB_SLOT1_HDR, b"\xff" * 256)

    # Renumber UF2 block indices
    total_blocks = len(blocks)
    for idx, blk in enumerate(blocks):
        struct.pack_into("<II", blk, 20, idx, total_blocks)

    out_uf2.parent.mkdir(parents=True, exist_ok=True)
    out_uf2.write_bytes(b"".join(blocks))
    print(
        f"Packed {out_uf2} ({total_blocks} UF2 blocks, {total_blocks * 256 / 1024:.1f} KiB payload, "
        f"{len(songs)} song(s))"
    )

    if dump_flash is not None:
        # Write a raw Flash image covering 0x1004_0000..max_end for emulator testing
        max_end = max(PRG_ADDR + len(prg_bytes), *(a + len(b) for a, b in song_regions))
        raw = bytearray(b"\xff" * (max_end - FLASH_BASE))
        raw[PAGE0_ADDR - FLASH_BASE : PAGE0_ADDR - FLASH_BASE + len(page0)] = page0
        raw[PRG_ADDR - FLASH_BASE : PRG_ADDR - FLASH_BASE + len(prg_bytes)] = prg_bytes
        for addr, blob in song_regions:
            off = addr - FLASH_BASE
            raw[off : off + len(blob)] = blob
        dump_flash.parent.mkdir(parents=True, exist_ok=True)
        dump_flash.write_bytes(bytes(raw))


def main() -> None:
    ap = argparse.ArgumentParser(description="Pack Famicom TSC-16 Player + songs into RP2350B UF2")
    ap.add_argument("--demo", action="store_true", help="Include 3 built-in FM+PSG demo songs")
    ap.add_argument(
        "--song",
        action="append",
        default=[],
        metavar="TITLE|COMPOSER|BANK|SMF",
        help="Add a song entry (.tscbnk/.tscbank + Format-0 .mid); repeatable up to 48 times",
    )
    ap.add_argument("--rebuild-fw", action="store_true", help="Rebuild aun/rp2350b_fc.aun before packing")
    ap.add_argument(
        "--keep-usb-game",
        action="store_true",
        help="Do not clear USB iNES game slot headers at 0x103C_0000/0x103E_0000",
    )
    ap.add_argument("--dump-flash", type=pathlib.Path, help="Also write raw Flash image for emulator tests")
    ap.add_argument(
        "-o",
        "--output",
        type=pathlib.Path,
        default=REPO_ROOT / "target" / "fc-player" / "tsc16_fc_demo.uf2",
        help="Output UF2 path",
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

    msx_mod = _load_msx_packer()
    songs: List[Tuple[str, str, bytes, bytes]] = []
    if args.demo or not args.song:
        songs.extend(
            [
                msx_mod.make_demo_song_1(),
                msx_mod.make_demo_song_2(),
                msx_mod.make_demo_song_3(),
            ]
        )

    for spec in args.song:
        parts = spec.split("|")
        if len(parts) != 4:
            raise SystemExit(f"Invalid --song '{spec}', expected TITLE|COMPOSER|BANK|SMF")
        title, composer, bank_p, smf_p = parts
        bnk = msx_mod.load_bank_bytes(pathlib.Path(bank_p))
        smf = pathlib.Path(smf_p).read_bytes()
        songs.append((title, composer, bnk, smf))

    pack_fc_uf2(
        songs,
        args.output,
        rebuild_fw=args.rebuild_fw,
        clear_usb_slots=not args.keep_usb_game,
        dump_flash=args.dump_flash,
    )


if __name__ == "__main__":
    main()
