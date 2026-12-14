"""Combine the FC firmware and destructive CHR diagnostic in a separate UF2."""
from pathlib import Path
import struct

firmware = Path("target/aun-rp2350b-fc/rp2350b_fc.uf2").read_bytes()
directory = Path("target/fc-chr-test")
prg = bytearray((directory / "fc_chr_test.bin").read_bytes())
assert len(prg) == 32768
# Keep the polling loop executable across the Stage 1 -> 2 page swap.
stub = bytes.fromhex("AD 00 50 4A 90 FA 6C FC FF")
assert prg[0x7FE0:0x7FE0 + len(stub)] == b"\xff" * len(stub)
prg[0x7FE0:0x7FE0 + len(stub)] = stub
base = 0x10042000  # page 0 ($6000) is unused by this 32 KiB program
blocks = [bytearray(firmware[i:i + 512]) for i in range(0, len(firmware), 512)]
for block in blocks:
    flags, addr, length = struct.unpack_from("<III", block, 8)
    assert flags == 0x2000 and length == 256 and addr + length <= base
for i in range(0, len(prg), 256):
    block = blocks[0].copy()
    struct.pack_into("<I", block, 12, base + i)
    block[32:288] = prg[i:i + 256]
    blocks.append(block)
for i, block in enumerate(blocks):
    struct.pack_into("<II", block, 20, i, len(blocks))
(directory / "fc_chr_test.uf2").write_bytes(b"".join(blocks))
