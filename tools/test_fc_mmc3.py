"""Exercise the compiled MMC3 bank path before public mapper 4 uploads."""
from test_fc_mapper import check_bus_stream
from test_fc_upload import Device, encode, upload


def test():
    fc = Device()
    # Use the supported USB storage layout and select mapper 4 only at
    # the loader handoff. Each resident 8 KiB PRG page has its own ID.
    rom = b"NES\x1a" + bytes([2, 4, 0x31]) + bytes(9)
    rom += b"".join(bytes([i]) * 8192 for i in range(8))
    upload(fc, *encode(rom))
    cycles = [(0x5024, 4, None), (0xE100, None, 2), (0xE102, None, 3),
              (0x5025, 0xA5, None)]
    cycles += [(a, None, None) for a in (0x205, 0x206, 0x206, 0x207, 0x207, 0x208, 0x209)]
    game_start = len(cycles)
    cycles += [(0xFFFC, None, 3), (0xFFFD, None, 3)]
    regs = [0, 2, 4, 5, 6, 7, 0, 1]
    mode = 0

    def write(addr, value, first, reads=4):
        nonlocal mode
        if addr & 0xE001 == 0x8000:
            mode = value
        elif addr & 0xE001 == 0x8001:
            regs[mode & 7] = value
        pages = [regs[6] & 3, regs[7] & 3, 2, 3]
        if mode & 64:
            pages[0], pages[2] = pages[2], pages[0]
        cycles.append((addr, value, None))
        for offset in range(reads):
            window = (first + offset) % 4
            cycles.append((0x8000 + 8192 * window, None, pages[window]))

    for flags in (0, 0x40, 0xC0, 0x80):
        for reg in (6, 7, 0, 1, 2, 3, 4, 5):
            write(0x9FFE, flags | reg, 0)
            write(0x9FFF, 0xFF - reg, 1 if reg == 7 else (flags >> 5) & 2)
        write(0xBFFE, 0xFF, 3)
    # The 6502 can issue the next absolute store after just three
    # intervening reads. RMW instructions instead write twice in a row.
    for reg in range(8):
        write(0x8000, 0xC0 | reg, 2, 3)
        write(0x8001, 0x20 | reg, 1, 3)
        old = regs[6] & 3 if not mode & 64 else 2
        cycles.append((0x8001, None, old))
        write(0x8001, old, 0, 0)
        write(0x8001, old + 1, 1 if reg == 7 else 2, 3)
    check_bus_stream(fc, 4, cycles, game_start)

    def check(mirror):
        banks = []
        for val in regs[:2]:
            banks.extend((val & 30, (val & 30) + 1))
        banks.extend(val & 31 for val in regs[2:6])
        if mode & 128:
            banks = banks[4:] + banks[:4]
        fc.check(banks, mirror)

    check(1)
    for flags in (0, 0xC0, 0x40, 0x80):
        for reg in range(8):
            for addr, value in ((0x8000, flags | reg), (0x8001, 9 + reg)):
                cycles.clear()
                write(addr, value, 0)
                for a, v, result in cycles:
                    assert fc.cycle(a, v) == result
                check(1)
    # PRG-RAM control and IRQ addresses must not alias bank writes.
    for addr in (0xA001, 0xBFFF, 0xC000, 0xDFFF, 0xE000, 0xFFFF):
        assert fc.cycle(addr, 0xC7) is None
        assert [fc.cycle(a) for a in (0x8000, 0xA000, 0xC000, 0xFFFF)] == [3, 0, 2, 3]
        check(1)
    for val in (0xFE, 0xFF):
        fc.cycle(0xA000, val)
        for _ in range(3):
            fc.cycle(0xFFFF)
        check(val & 1)
    fc.call("rearm_game")
    fc.cycle(0)
    assert fc.cycle(0xFFFC) == 0 and fc.cycle(0xFFFD) == 0xE0
    print("[PASS] MMC3 PRG modes, CHR inversion, mirroring and loader re-entry")


if __name__ == "__main__":
    test()
