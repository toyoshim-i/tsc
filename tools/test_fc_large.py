"""Exercise extended Flash slots, 6502 staging and resident PRG banks."""
from test_fc_mapper import check_bus_stream
from test_fc_chr_ram import controls
from test_fc_upload import Console, Device, STORE, encode, upload


def image(mapper, p, c):
    header = b"NES\x1a" + bytes([p, c, (mapper & 15) * 16 + 1, mapper & 240]) + bytes(8)
    prg = bytearray(b"".join(bytes([i]) * 8192 for i in range(p * 2)))
    prg[-4:-2] = b"\x34\x81"
    return header + prg + b"".join(bytes([i + 64]) * 8192 for i in range(c))


def exercise(mapper, p, c):
    fc = Device()
    header, payload = encode(image(mapper, p, c))
    upload(fc, header, payload)
    assert controls(fc) == [7 if (1 << bit) < c else 0x2007 for bit in range(6)]
    console = Console(fc)
    console.boot_game()
    assert console.chr == payload[p * 16384:]

    def write(addr, data):
        fc.cycle(addr, data)
        for _ in range(3):
            fc.cycle(0x8000)

    def serial(addr, value):
        for i in range(5):
            write(addr, value >> i & 1)

    def check(windows):
        got = [fc.cycle(0x8000 + i * 8192) for i in range(4)]
        assert got == windows, (mapper, got, windows)

    check([0, 1, p * 2 - 2, p * 2 - 1])
    if mapper == 1:
        for mode in range(4):
            serial(0x8000, mode * 4)
            for n in range(16):
                serial(0xE000, n)
                lo, hi = [(n & 14, n | 1), (n & 14, n | 1), (0, n), (n, 15)][mode]
                check([lo * 2, lo * 2 + 1, hi * 2, hi * 2 + 1])
        serial(0x8000, 28)
        serial(0xA000, 31)
        serial(0xC000, 30)
        fc.cycle(0x8000)
        fc.cycle(0x8000)  # the last of five CHR steps
        fc.check([124,125,126,127,120,121,122,123], 2)
    elif mapper == 4:
        write(0x8000, 6)
        write(0x8001, 25)
        write(0x8000, 71)
        write(0x8001, 19)
        check([30, 19, 25, 31])
        write(0x8000, 0)
        write(0x8001, 255)
        fc.check([254,255,2,3,4,5,6,7], 0)
    elif mapper == 3:
        write(0x8000, 63)
        fc.check(list(range(504,512)), 0)
    elif mapper == 2:
        for n in range(16):
            write(0x8000 + n * 0x7FF, n | 0xF0)
            check([n * 2, n * 2 + 1, 30, 31])
        fc.cycle(0x6000, 0)
        fc.cycle(0x5024, 0)
        check([30, 31, 30, 31])
        fc.check(list(range(8)), 0)
    else:
        write(0x8000, 12)
        write(0xC000, 29)
        check([24, 25, 29, 31])
        write(0xD000, 255)
        fc.check([255,1,2,3,4,5,6,7], 0)
    fc.call("rearm_game")
    fc.cycle(0)
    cycles = [(0xE102, None, mapper), (0x5027, 4, None)] + [(0x205, None, None)] * 8
    cycles += [(0xE104, None, 0), (0x5024, mapper, None), (0xE102, None, mapper),
               (0x5025, 0xA5, None)] + [(0x205, None, None)] * 7
    start = len(cycles)
    cycles += [(0xFFFC, None, 0x34), (0xFFFD, None, 0x81)]
    if mapper == 1:
        for i in range(5):
            cycles += [(0xE000, 13 >> i & 1, None), (0x6000, None, 0),
                       (0x8000, None, 26 if i == 4 else 0), (0xC000, None, 30)]
    elif mapper == 4:
        cycles += [(0x8000, 6, None)] + [(0x8000, None, 0)] * 3
        cycles += [(0x8001, 25, None), (0x8000, None, 25)]
    elif mapper == 3:
        cycles += [(0x8000, 63, None), (0x8000, None, 0)]
    elif mapper == 2:
        # Read-modify-write: the second store wins.
        cycles += [(0xC000, None, 30), (0xC000, 30, None), (0xC000, 13, None), (0x8000, None, 26),
                   (0xBFFF, None, 27), (0x2002, None, None), (0x4014, 2, None), (0xA000, None, 27)]
    else:
        cycles += [(0x8000, 12, None), (0x8000, None, 24), (0xA000, None, 25)]
    cycles += [(0xFFFF, None, p * 2 - 1)] * 4
    check_bus_stream(fc, mapper, cycles, start)
    print("[PASS] extended mapper", mapper, flush=True)


def recovery():
    fc = Device()
    upload(fc, *encode(image(3, 2, 4)))
    upload(fc, *encode(image(4, 4, 8)))
    flash = bytes(fc.cpu.mem_read(STORE, 0x40000))
    extended = fc.cpu.mem_read(0x14240000, 0x180000)
    assert Device(flash, bytes(extended)).cycle(0xE102) == 4
    # Corruption in the last CHR byte invalidates the entire new slot.
    extended[131071] ^= 1
    assert Device(flash, bytes(extended)).cycle(0xE102) == 3
    print("[PASS] extended boot and fallback to legacy slot")


if __name__ == "__main__":
    recovery()
    for args in [(4,16,32), (1,16,16), (24,16,32), (26,16,32), (3,2,64), (2,16,0)]:
        exercise(*args)
