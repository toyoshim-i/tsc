"""Replay game RAM reads, RMW, protection and loader restarts on compiled Core 1."""
from test_fc_mapper import check_bus_stream
from test_fc_upload import Device, encode, upload


def exercise(fc, mapper):
    rom = b"NES\x1a" + bytes([2, 1, (mapper & 15) << 4, mapper & 240]) + bytes(8)
    upload(fc, *encode(rom + b"\x55" * 40960))
    fc.cycle(0)  # first dummy read leaves the previous game loop
    cycles = [(0xE102, None, mapper), (0x5024, mapper, None), (0xE102, None, mapper),
              (0x5025, 0xA5, None)] + [(0x205, None, None)] * 7
    start = len(cycles)
    fetch = (0x8000, None, 0x55)
    cycles += [fetch] * 3

    def control(value):
        if mapper == 1:
            for i in range(5):
                cycles.append((0xFFFF, value >> i & 1, None))
                cycles.extend([fetch] * 3)
        else:
            cycles.append((0xBFFF if mapper == 4 else 0xB003, value, None))
            cycles.extend([fetch] * 3)

    if mapper != 1:
        cycles += [(0x6000, 42, None), fetch, (0x6000, None, None)]
        control(0xA0)
    for addr in (0x6000, 0x6001, 0x7000, 0x7FFF):
        cycles += [(addr, None, 0), (addr, 0, None), (addr, addr & 255 | 2, None),
                   fetch, (addr, None, addr & 255 | 2)]
    cycles += [(0x5FFF, None, None), (0x6000, None, 2), (0x6001, None, 3),
               (0x7FFF, None, 255), fetch]
    # Code running in RAM can issue mapper writes and immediately
    # fetch the next instruction in RAM, including during CHR updates.
    if mapper == 1:
        commands = [(0xA000, 0)] * 5
    elif mapper == 4:
        commands = [(0x8000, 0), (0x8001, 0), (0xA000, 1)]
    else:
        commands = [(0xD000, 0), (0xD001, 1), (0xB003, 0xA0), (0x9000, 0),
                    (0xF000, 0), (0xF001, 7), (0xF002, 7)]
    for addr, value in commands:
        cycles += [(addr, value, None), (0x6000, None, 2), (0x6001, None, 3),
                   (0x6002, None, 0), fetch]
    if mapper == 4:
        control(0xC0)
        cycles += [(0x6000, 5, None), fetch, (0x6000, None, 2)]
    control(16 if mapper == 1 else 0x20)
    cycles += [(0x6000, 1, None), fetch, (0x6000, None, None)]
    control(0 if mapper == 1 else 0xA0)
    cycles += [(0x6000, None, 2), fetch]
    check_bus_stream(fc, mapper, cycles, start)
    fc.call("rearm_game")
    fc.cycle(0)
    assert fc.cycle(0x6000) is None
    fc.cycle(0x5024, mapper)
    fc.cycle(0x5025, 0xA5)
    if mapper != 1:
        assert fc.cycle(0x6000) is None
        fc.cycle(0xA001 if mapper == 4 else 0xB003, 0xA0)
        for _ in range(3):
            fc.cycle(0x8000)
    assert fc.cycle(0x6000) == 2 and fc.cycle(0x7FFF) == 255


def test():
    fc = Device()
    for mapper in (1, 4, 24, 26):
        exercise(fc, mapper)
    print("[PASS] PRG RAM boundaries, RMW, protection, restart and image replacement")


if __name__ == "__main__":
    test()
