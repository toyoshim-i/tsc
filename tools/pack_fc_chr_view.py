"""Add numbered CHR banks to the CHR viewer and write an iNES image."""
from pathlib import Path

DIGITS = """0E 11 13 15 19 11 0E|04 0C 04 04 04 04 0E|0E 11 01 02 04 08 1F|1F 02 04 02 01 11 0E
02 06 0A 12 1F 02 02|1F 10 1E 01 01 11 0E|06 08 10 1E 11 11 0E|1F 01 02 04 08 08 08
0E 11 11 0E 11 11 0E|0E 11 11 0F 01 02 0C|0E 11 11 1F 11 11 11|1E 11 11 1E 11 11 1E
0E 11 10 10 10 11 0E|1C 12 11 11 11 12 1C|1F 10 10 1E 10 10 1F|1F 10 10 1E 10 10 10"""
FONT = [[int(x, 16) for x in glyph.split()] for glyph in DIGITS.replace("\n", "|").split("|")]


def pixel(bank, x, y):
    if x in (0, 63) or y in (0, 63):
        return 3
    if 18 <= y < 46:
        for left, digit in ((9, bank >> 4), (35, bank & 15)):
            if left <= x < left + 20 and FONT[digit][(y - 18) // 4] >> (4 - (x - left) // 4) & 1:
                return 3
    return 1 + (bank >> 7)


def tiles(bank):
    out = bytearray()
    for tile in range(64):
        rows = [[pixel(bank, tile % 8 * 8 + x, tile // 8 * 8 + y) for x in range(8)] for y in range(8)]
        for plane in (0, 1):
            out += bytes(sum((v >> plane & 1) << (7 - x) for x, v in enumerate(row)) for row in rows)
    return bytes(out)


if __name__ == "__main__":
    directory = Path("target/fc-chr-view")
    prg = (directory / "fc_chr_view.bin").read_bytes()
    assert len(prg) == 32768
    header = b"NES\x1a" + bytes([2, 32, 0x40, 0]) + bytes(8)
    (directory / "fc_chr_view.nes").write_bytes(header + prg + b"".join(map(tiles, range(256))))
