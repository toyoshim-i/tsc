"""Exercise CHR-less iNES uploads and the physical 8 KiB address mask."""
import struct
from test_fc_mapper import TABLE
from test_fc_upload import Console, Device, STORE, encode, image, upload


def controls(fc):
    return [int.from_bytes(fc.cpu.mem_read(0x40028004 + pin * 8, 4), "little")
            for pin in range(42, 48)]


def banks(fc):
    # Apply GPIO OUTOVER to the 1 KiB bank bits in the PIO1 table.
    mask = 7
    for bit, ctrl in enumerate(controls(fc), 3):
        assert ctrl in (7, 0x2007)  # PIO1, OEOVER normal
        if ctrl == 7:
            mask |= 1 << bit
    return [(v >> 1) & mask for v in struct.unpack("<8H", fc.cpu.mem_read(TABLE, 16))]


def test():
    fc = Device()
    raw = bytearray(image(42)[:16 + 16384])
    raw[5] = 0
    header, data = encode(bytes(raw))
    assert header[5] == 4 and data[32768:] == bytes(32768)
    assert header != encode(raw[:5] + b"\x01" + raw[6:] + bytes(8192))[0]
    upload(fc, header, data)
    assert controls(fc) == [0x2007] * 6
    console = Console(fc)
    console.chr[:] = b"\xff" * 32768
    console.run(data)
    # CNROM selected page 3, but the pins still reach the same 8 KiB.
    assert banks(fc) == list(range(8))
    fc.call("rearm_game")
    fc.cycle(0)
    assert controls(fc) == [0x2007] * 6
    fc = Device(bytes(fc.cpu.mem_read(STORE, 0x40000)))
    assert controls(fc) == [0x2007] * 6

    def write(addr, value):
        fc.cycle(addr, value)
        for _ in range(3):
            fc.cycle(0x8000)

    for mapper in (1, 4, 24, 26, 69):
        raw[6:8] = bytes([(mapper & 15) * 16 + 1, mapper & 240])
        upload(fc, *encode(bytes(raw)))
        fc.cycle(0)
        assert fc.cycle(0xE102) == mapper
        write(0x5024, mapper)
        write(0x5025, 0xA5)
        assert controls(fc) == [0x2007] * 6
        if mapper == 1:
            for addr, value in ((0x8000, 28), (0xA000, 7), (0xC000, 6)):
                for bit in range(5):
                    write(addr, value >> bit & 1)
            assert banks(fc) == [4, 5, 6, 7, 0, 1, 2, 3]
        elif mapper == 4:
            write(0x8000, 0)
            write(0x8001, 31)
            assert banks(fc)[:2] == [6, 7]
        elif mapper == 69:
            write(0x8000, 5)
            write(0xA000, 31)
            assert banks(fc)[5] == 7
        else:
            write(0xD001, 31)
            assert banks(fc)[1 if mapper == 24 else 2] == 7

    upload(fc, *encode(image(42)))
    fc.cycle(0)
    assert controls(fc) == [7, 7] + [0x2007] * 4
    write(0x5024, 3)
    write(0x5025, 0xA5)
    write(0x8000, 3)
    assert banks(fc) == list(range(24, 32))
    print("[PASS] CHR RAM initialization, mapper aliases, reboot and ROM replacement")


if __name__ == "__main__":
    test()
