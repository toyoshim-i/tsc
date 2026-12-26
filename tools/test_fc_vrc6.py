"""Exercise both VRC6 wiring variants at the compiled loader handoff."""
from test_fc_mapper import check_bus_stream
from test_fc_upload import Device, encode, upload


def exercise(fc, mapper):
    cycles = [(0x5020, 0, None), (0xE100, None, 2), (0xE102, None, mapper),
              (0x5021, 0, None), (0xE100, None, 2), (0xE102, None, mapper),
              (0x5024, mapper, None), (0xE100, None, 2), (0xE102, None, mapper),
              (0x5025, 0xA5, None)]
    cycles += [(a, None, None) for a in (0x205, 0x206, 0x206, 0x207, 0x207, 0x208, 0x209)]
    start = len(cycles)
    cycles += [(0xFFFC, None, 3), (0xFFFD, None, 3)]
    pages = [0, 1, 2, 3]
    banks = list(range(8))
    mirror = 0

    def store(addr, value, reads=3):
        nonlocal mirror
        first = 0
        if addr >> 12 == 8:
            pages[:2] = [2, 3] if value & 1 else [0, 1]
        elif addr >> 12 == 12:
            pages[2] = value & 3
            first = 2
        elif addr >> 12 in (13, 14):
            wiring = (0, 1, 2, 3) if mapper == 24 else (0, 2, 1, 3)
            banks[(4 if addr >= 0xE000 else 0) + wiring[addr & 3]] = value & 31
        elif addr & 0xF003 == 0xB003 and value & 0x33 == 0x20:
            mirror = value >> 2 & 3
        cycles.append((addr, value, None))
        for i in range(reads):
            window = (first + i) % 4
            cycles.append((0x9FFF + 8192 * window, None, pages[window]))

    for n in range(4):
        store(0x8FFC + n, 0xFC + n)
        store(0xCFFC + n, 0xFF - n)
        store(0xBFFF, 0xA0 | n << 2)
        store(0xDFFC + n, 0xF8 + n)
        store(0xEFFC + n, 0xFC + n)
    # RMW writes both bytes before any intervening opcode fetch.
    for a in (0x8000, 0xC000, 0xD001, 0xE002, 0x9003, 0xB002, 0xF001, 0xF002):
        old = pages[(a - 0x8000) // 8192]
        cycles.append((a, None, old))
        store(a, old, 0)
        store(a, old + 1, 4)
    for addr in (0x9000, 0x9001, 0xA002, 0xB000, 0xB002, 0x9003, 0xF000, 0xF001, 0xF002, 0xF003):
        store(addr, 0xFF)
    check_bus_stream(fc, mapper, cycles, start)
    fc.check(banks, mirror)

    for mode in range(4):
        writes = [(0xB003, 0x20 | mode << 2)]
        writes += [(base + n, 0xE0 | (mode * 8 + n + offset))
                   for base, offset in [(0xD000, 0), (0xE000, 4)] for n in range(4)]
        writes += [(0x8001, mode), (0xC002, mode)]
        for addr, value in writes:
            cycles.clear()
            store(addr, value, 4)
            for a, v, expected in cycles:
                assert fc.cycle(a, v) == expected
            fc.check(banks, mirror)
    for addr in (0x9000, 0xA001, 0xB002, 0xB003, 0xF000, 0xFFFF):
        fc.cycle(addr, 0xFF)
        assert [fc.cycle(a) for a in (0x8000, 0xA000, 0xC000, 0xE000)] == pages
        fc.check(banks, mirror)
    fc.call("rearm_game")
    fc.cycle(0)
    assert fc.cycle(0xFFFC) == 0 and fc.cycle(0xFFFD) == 0xE0


def peripherals(fc, mapper):
    from pathlib import Path
    from test_cartridge_bus import configure_sm, parse_u32_array
    from unicorn import UC_HOOK_MEM_WRITE

    src = (Path(__file__).resolve().parents[1] / "aun/fc/vrc6.aun").read_text()
    mem = parse_u32_array(src, "CLOCK") + parse_u32_array(src, "COUNTER")
    init = "".join(src.split(f"fn {name}() {{")[1].split("\n}")[0] for name in ("init_vrc6", "load_program"))
    clock, counter = [configure_sm(init, mem, i, name, "")
                      for i, name in enumerate(("M2", "IRQ"))]
    assert counter.out_base == 26 and counter.out_count == 1
    enabled = 0
    mux = []

    def mmio(cpu, access, addr, size, value, user):
        nonlocal enabled
        reg = addr - 0x50400000
        if reg == 0:
            enabled = value & 3
        elif reg == 0x30:
            clock.irq_flags &= ~value
            counter.irq_flags &= ~value
        elif reg in (0x10, 0x14):
            (clock if reg == 0x10 else counter).tx_fifo.append(value)
        elif reg in (0xD8, 0xF0):
            (clock if reg == 0xD8 else counter).exec_forced(value)

    hook = fc.cpu.hook_add(UC_HOOK_MEM_WRITE, mmio, begin=0x50400000, end=0x50400120)
    irq_ctrl = 0x40028000 + (26 * 2 + 1) * 4
    pin_hook = fc.cpu.hook_add(UC_HOOK_MEM_WRITE,
                               lambda cpu, access, addr, size, value, user: mux.append(value),
                               begin=irq_ctrl, end=irq_ctrl)
    fc.call("init_vrc6")
    fc.call("rearm_game")
    fc.cycle(0)
    fc.cycle(0x5024, mapper)
    fc.cycle(0x5025, 0xA5)
    assert clock.osr == 113 and counter.x == counter.y == 255

    def write(addr, value):
        if mapper == 26 and addr & 3 in (1, 2):
            addr ^= 3
        fc.cycle(addr, value)
        for _ in range(3):
            fc.cycle(0x8000)

    def tick(n):
        assert enabled == 3
        for t in range(n * 84):
            pins = 1 << 25 if t % 84 >= 32 else 0
            clock.step(pins)
            counter.step(pins)
            counter.irq_flags |= clock.irq_flags
            clock.irq_flags = 0
            assert not counter.out_pins
        return counter.out_pindirs

    write(0xF000, 254)
    write(0xF001, 6)
    assert tick(1) == 0 and tick(1) == 1
    write(0xF002, 0)
    assert not enabled and not counter.out_pindirs
    write(0xF000, 255)
    write(0xF001, 3)
    for n in (114, 114, 113, 114):
        assert tick(n - 1) == 0 and tick(1) == 1
        write(0xF002, 0)
        assert not counter.out_pindirs
    check_audio(fc, write)
    write(0xF001, 7)
    assert tick(1) == 1
    fc.call("rearm_game")
    assert not enabled and not counter.out_pindirs
    fc.cycle(0)
    assert mux[-2:] == [6, 8]
    fc.cpu.hook_del(pin_hook)
    fc.cpu.hook_del(hook)


def check_audio(fc, write):
    import struct
    from unicorn.arm_const import UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2

    from capstone import Cs, CS_ARCH_ARM, CS_MODE_THUMB, CS_MODE_MCLASS
    from unicorn import UC_HOOK_CODE

    decoder = Cs(CS_ARCH_ARM, CS_MODE_THUMB | CS_MODE_MCLASS)
    costs = {}
    worst = 0

    def count(cpu, pc, size, user):
        nonlocal ticks, end
        assert 0x20000000 <= pc < 0x20010000
        if pc not in costs:
            ins = next(decoder.disasm(cpu.mem_read(pc, size), pc))
            op = ins.mnemonic.split(".")[0]
            costs[pc] = 1 + op.startswith(("ldr", "str"))
            if op in ("push", "pop"):
                costs[pc] += ins.op_str.count(",") + 1
            if op == "udiv":
                costs[pc] = 12
        ticks += costs[pc] + (pc != end)
        end = pc + size

    # Nearly one block of continuous STA abs at 1.79 MHz.
    for _ in range(290):
        write(0xB002, 0)
    regs = bytearray(12)
    phase = [0] * 3
    remaining = [0] * 3
    frac = dc = acc = 0
    for changes in ([(0, 0x7F), (1, 80), (2, 128), (4, 0x39), (5, 60),
                     (6, 128), (8, 49), (9, 35), (10, 128)],
                    [(3, 1)], [(3, 2)], [(3, 4)], [(3, 0), (0, 0x8A)],
                    [(2, 0), (6, 0), (10, 0)], [(10, 128)]):
        for reg, value in changes:
            write(0x9000 + (reg // 4) * 4096 + reg % 4, value)
            regs[reg] = value
            if reg % 4 == 2 and value < 128:
                phase[reg // 4] = 0
                if reg == 10:
                    acc = 0
        expected = []
        for _ in range(32):
            clocks, frac = divmod(frac + 1789773, 48000)
            shift = (0, 4, 8, 8)[regs[3] >> 1 & 3]
            if regs[3] & 1:
                mix = (acc >> 3) if regs[10] & 128 else 0
                for ch in range(2):
                    ctrl = regs[4 * ch]
                    if regs[4 * ch + 2] & 128 and (ctrl & 128 or 15 - phase[ch] <= ctrl >> 4):
                        mix += ctrl & 15
                level = mix * 512
            else:
                area = 0
                for _ in range(clocks):
                    for ch in range(3):
                        if remaining[ch]:
                            remaining[ch] -= 1
                            continue
                        _, low, high, _ = regs[4 * ch:4 * ch + 4]
                        remaining[ch] = ((high & 15) * 256 + low) >> shift
                        if high & 128:
                            phase[ch] = (phase[ch] + 1) % (16 if ch < 2 else 14)
                            if ch == 2 and phase[ch] % 2 == 0:
                                acc = (acc + (regs[8] & 63)) % 256 if phase[ch] else 0
                    mix = (acc >> 3) if regs[10] & 128 else 0
                    for ch in range(2):
                        ctrl = regs[4 * ch]
                        if regs[4 * ch + 2] & 128 and (ctrl & 128 or 15 - phase[ch] <= ctrl >> 4):
                            mix += ctrl & 15
                    area += mix
                level = (area << 9) // clocks
            sample = level - (dc >> 9)
            dc += sample
            expected.append(sample)
        cpu = fc.cpu
        saved = cpu.context_save()
        cpu.mem_write(0x2007F080, bytes(256))
        cpu.reg_write(UC_ARM_REG_R0, 0x2007F000)
        cpu.reg_write(UC_ARM_REG_R1, 0x2007F080)
        cpu.reg_write(UC_ARM_REG_R2, 0x2007F100)
        ticks = end = 0
        cpu.ctl_flush_tb()
        hook = cpu.hook_add(UC_HOOK_CODE, count)
        fc.call("render_vrc6")
        cpu.hook_del(hook)
        worst = max(worst, ticks)
        assert ticks <= 50000, ticks
        cpu.context_restore(saved)
        assert cpu.mem_read(0x2007F000, 64) == struct.pack("<32h", *expected)
    # Verify per-channel stereo panning (slot 5 = P0 hard L, slot 6 = Saw center, slot 7 = P1 hard R).
    for ch, val in ((5, 0), (6, 64), (7, 128)):
        fc.ctrl_transfer(0x41, 0x5A, (ch << 8) | val, 0, b"")

    def run_stereo(regs_set):
        for r, v in ((2, 0), (6, 0), (10, 0)):
            write(0x9000 + (r // 4) * 4096 + r % 4, v)
        for _ in range(180):
            fc.cpu.mem_write(0x2007F080, bytes(256))
            saved = fc.cpu.context_save()
            fc.cpu.reg_write(UC_ARM_REG_R0, 0x2007F000)
            fc.cpu.reg_write(UC_ARM_REG_R1, 0x2007F080)
            fc.cpu.reg_write(UC_ARM_REG_R2, 0x2007F100)
            fc.call("render_vrc6")
            fc.cpu.context_restore(saved)
        for r, v in regs_set:
            write(0x9000 + (r // 4) * 4096 + r % 4, v)
        fc.cpu.mem_write(0x2007F080, bytes(256))
        saved = fc.cpu.context_save()
        fc.cpu.reg_write(UC_ARM_REG_R0, 0x2007F000)
        fc.cpu.reg_write(UC_ARM_REG_R1, 0x2007F080)
        fc.cpu.reg_write(UC_ARM_REG_R2, 0x2007F100)
        fc.call("render_vrc6")
        fc.cpu.context_restore(saved)
        return (struct.unpack("<32i", fc.cpu.mem_read(0x2007F080, 128)),
                struct.unpack("<32i", fc.cpu.mem_read(0x2007F100, 128)))

    l0, r0 = run_stereo([(0, 0x7F), (1, 40), (2, 128)])
    assert max(map(abs, l0)) > 1000 and all(v == 0 for v in r0), (max(map(abs, l0)), max(map(abs, r0)))
    l1, r1 = run_stereo([(4, 0x7F), (5, 40), (6, 128)])
    assert max(map(abs, r1)) > 1000 and all(v == 0 for v in l1), (max(map(abs, l1)), max(map(abs, r1)))
    l2, r2 = run_stereo([(8, 42), (9, 30), (10, 128)])
    assert max(map(abs, l2)) > 1000 and l2 == r2
    print(f"[PASS] VRC6 renderer including queued writes: {worst} modeled clocks/block")


def test():
    fc = Device()
    for mapper in (24, 26):
        rom = b"NES\x1a" + bytes([2, 4, ((mapper & 15) << 4) | 1, 0x10]) + bytes(8)
        rom += b"".join(bytes([i]) * 8192 for i in range(8))
        upload(fc, *encode(rom))
        exercise(fc, mapper)
        peripherals(fc, mapper)
    print("[PASS] VRC6 PRG windows, CHR wiring, mirroring, IRQ, audio and loader re-entry")


if __name__ == "__main__":
    test()
