"""Load a mapper 1, 3, 4, 24 or 26 iNES cartridge over USB. Requires PyUSB and libusb."""
import argparse
from pathlib import Path
import struct
import time
import zlib


def encode(rom):
    if len(rom) < 16 or rom[:4] != b"NES\x1a":
        raise ValueError("Expected an iNES file")
    prg, chr_count, flags, flags7 = rom[4:8]
    mapper = (flags >> 4) | (flags7 & 0xF0)
    if mapper not in (1, 3, 4, 24, 26) or flags7 & 15 or flags & 0x0C or (mapper == 3 and flags & 2):
        raise ValueError("Only plain iNES mapper 1, 3, 4, 24 or 26 without trainer or four-screen VRAM is supported (no CNROM battery)")
    if prg not in (1, 2) or chr_count not in (1, 2, 4):
        raise ValueError("Expected 16/32 KiB PRG and 8/16/32 KiB CHR")
    split = 16 + prg * 16384
    if len(rom) != split + chr_count * 8192:
        raise ValueError("ROM size disagrees with the iNES header")
    image = rom[16:split] * (2 // prg) + rom[split:] * (4 // chr_count)
    opts = mapper | ((1 - (flags & 1)) << 8) | ((flags & 2) << 8)
    crc = zlib.crc32(struct.pack("<I", opts) + image)
    return struct.pack("<4sII52x", b"TSC1", opts, crc), image


def upload(dev, header, image):
    def status():
        magic, state, received = struct.unpack("<4sII", dev.ctrl_transfer(0xC1, 0x51, 0, 0, 12, 5000))
        if magic != b"TSC1":
            raise RuntimeError("Unexpected cartridge protocol")
        return state, received

    status()
    dev.ctrl_transfer(0x41, 0x52, 0, 0, b"", 5000)
    if dev.write(1, header, 5000) != 64:
        raise RuntimeError("Short header write")
    deadline = time.monotonic() + 5
    while True:
        state, count = status()
        if state == 1 and count == 0:
            break
        if state == 4:
            raise RuntimeError("Save storage full")
        if state == 3 or time.monotonic() > deadline:
            raise RuntimeError("Cartridge did not accept upload")
    for offset in range(0, len(image), 4096):
        if dev.write(1, image[offset:offset + 4096], 5000) != 4096:
            raise RuntimeError("Short payload write")
        state, count = status()
        if state == 3:
            raise RuntimeError(f"Flash or CRC error at {count} bytes")
    deadline = time.monotonic() + 5
    while (state, count) != (2, len(image)):
        if state == 3 or time.monotonic() > deadline:
            raise RuntimeError(f"Commit failed (state {state}, {count} bytes)")
        state, count = status()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("rom", type=Path)
    parser.add_argument("--check", action="store_true", help="validate without connecting")
    args = parser.parse_args()
    header, image = encode(args.rom.read_bytes())
    if not args.check:
        import usb.core
        import usb.util
        devices = list(usb.core.find(find_all=True, idVendor=0x16C0, idProduct=0x1617))
        if len(devices) != 1:
            raise SystemExit(f"Expected one TSC FC cartridge, found {len(devices)}")
        dev = devices[0]
        dev.set_configuration()
        usb.util.claim_interface(dev, 0)
        try:
            upload(dev, header, image)
        finally:
            usb.util.release_interface(dev, 0)
    print("Validated" if args.check else "Committed", args.rom, f"CRC32 {int.from_bytes(header[8:12], 'little'):08x}")


if __name__ == "__main__":
    main()
