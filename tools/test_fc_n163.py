"""Namco 163 (mapper 19): banks, RAM, IRQ and wave sound of the compiled firmware."""
from concurrent.futures import ProcessPoolExecutor
import math
import random
import struct

from capstone import CS_ARCH_ARM, CS_MODE_MCLASS, CS_MODE_THUMB, Cs
from unicorn import UC_HOOK_CODE, UC_HOOK_MEM_WRITE
from unicorn.arm_const import UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2

from test_fc_mapper import TABLE, check_bus_stream
from test_fc_upload import Device, encode, upload

FETCH = (0xFFF0, None, 7)
BOOT = [(0xE102, None, 19), (0x5024, 19, None), (0xE102, None, 19), (0x5025, 0xA5, None)]
BOOT += [(0x205, None, None)] * 7
OUT = 0x2007F000


def device(chr_count=4, prg=4):
    fc = Device()
    rom = b"NES\x1a" + bytes([prg, chr_count, 0x30, 0x10]) + bytes(8)
    upload(fc, *encode(rom + b"".join(bytes([i & 255]) * 8192 for i in range(prg * 2 + chr_count))))
    fc.cycle(0)
    return fc


class Model:
    def __init__(self, banks=32):
        self.pages, self.regs, self.names = [0, 1, 6, 7], list(range(8)), [0, 1, 0, 1]
        self.count, self.mode, self.port = banks, 0, 0
        self.chip, self.ram = [0] * 128, {}
        self.cycles = []

    def store(self, addr, value, reads=3):
        self.cycles += [(addr, value, None)] + [FETCH] * reads
        reg = addr >> 11
        if reg == 9:
            self.chip[self.port & 127] = value
            self.advance()
        elif 12 <= reg < 16:
            if self.port >> 4 == 4 and not self.port >> (reg - 12) & 1:
                self.ram[addr] = value
        elif 16 <= reg < 24:
            self.regs[reg - 16] = value
        elif 24 <= reg < 28:
            self.names[reg - 24] = value & 1
        elif 28 <= reg < 31:
            self.pages[reg - 28] = value & 7
            if reg == 29:
                self.mode = value >> 6
        elif reg == 31:
            self.port = value

    def advance(self):
        if self.port & 128:
            self.port = min(self.port + 1, 255)

    def read(self, addr):
        if addr >= 0x8000:
            value = self.pages[(addr >> 13) - 4]
        elif addr >= 0x6000:
            value = self.ram.get(addr, 0)
        elif 0x4800 <= addr < 0x5000:
            value = self.chip[self.port & 127]
            self.advance()
        else:
            value = None
        self.cycles.append((addr, None, value))

    def windows(self):
        for addr in (0x4800, 0x4FFF, 0x6000, 0x6FFF, 0x7000, 0x7FFF, 0x8000, 0x9FFF, 0xA000, 0xBFFF,
                     0xC000, 0xDFFF, 0xE000, 0xFFFF, 0x4017, 0x47FF, 0x2002, 0x1000):
            self.read(addr)
        self.cycles.append(FETCH)

    def table(self):
        out = []
        for slot, value in enumerate(self.regs):
            console = value >= 0xE0 and not self.mode >> (slot >> 2) & 1
            bank = 256 | value & 1 if console else value % self.count
            out.append(bank << 1 | self.names[slot & 3])
        return out


def table(fc):
    return list(struct.unpack("<8H", fc.cpu.mem_read(TABLE, 16)))


def random_store(model, rng, reads=3):
    reg = rng.choice([9] * 6 + [12, 13, 14, 15] + list(range(16, 32)) + [29, 31, 31])
    value = rng.choice((rng.randrange(256), rng.randrange(0xE0, 256)))
    if reg == 31:
        value = rng.choice((0x40, 0x4A, 0x45, value, value))
    model.store(reg << 11 | rng.randrange(0x800), value, reads)


def check_banks():
    model = Model()
    model.cycles = BOOT + [(0xFFFC, None, 7), (0xFFFD, None, 7), FETCH]
    fc = device()
    rng = random.Random(19)
    model.store(0x6000, 1)
    model.windows()
    model.store(0xF800, 0x40)
    for reg in range(9, 32):
        if reg not in (10, 11):
            model.store(reg << 11, 0xFF - reg if reg != 31 else 0x40)
            model.windows()
    # Uploads to the chip RAM, up to its end, and the way back.
    model.store(0xF800, 0xF0)
    for i in range(20):
        model.store(0x4800, i * 13)
    model.store(0xF800, 0xF0)
    for _ in range(20):
        model.read(0x4800)
        model.cycles += [FETCH] * 3
    for _ in range(80):
        random_store(model, rng)
        model.windows()
    # Read-modify-write stores twice in a row. Interrupt pushes.
    for addr in (0x8000, 0xB800, 0xC800, 0xE000, 0xE800, 0xF000, 0x4000, 0x5000, 0x6000):
        model.store(addr, 0x41, 0)
        model.store(addr, 0x42)
        model.windows()
    model.cycles += [(0x1FF - i, 0, None) for i in range(3)] + [FETCH] * 3
    # An IRQ and its counter at bus speed.
    model.store(0x5000, 0xF0)
    model.store(0x5800, 0xFF)
    model.cycles += [FETCH] * 30 + [(0x5000, None, 0xFF), (0x5800, None, 0x7F), FETCH]
    model.store(0x5800, 0)
    check_bus_stream(fc, 19, model.cycles, len(BOOT))
    fc = device()
    for addr, value, _ in BOOT:
        fc.cycle(addr, value)
    model = Model()
    for turn in range(600):
        random_store(model, rng)
        model.cycles += [FETCH] * (42 if model.cycles[-4][0] >> 11 == 29 else 2)
        if turn % 5 == 0:
            model.windows()
        for addr, value, expected in model.cycles:
            assert fc.cycle(addr, value) == expected, (turn, hex(addr))
        model.cycles.clear()
        assert table(fc) == model.table(), turn
    # Stores that come while $E800 still sets the banks again.
    for turn in range(200):
        for _ in range(3):
            model.store(0xE800, rng.randrange(256), rng.randrange(3, 40))
            for _ in range(rng.randrange(6)):
                random_store(model, rng, rng.choice((3, 3, 4, 5, 7)))
        model.cycles += [FETCH] * 48
        for addr, value, expected in model.cycles:
            assert fc.cycle(addr, value) == expected, (turn, hex(addr))
        model.cycles.clear()
        assert table(fc) == model.table(), turn
    # All 256 KiB, with the last 32 banks behind $E800.
    big = device(32, 16)
    for addr, value, _ in BOOT:
        big.cycle(addr, value)
    for addr, value in ((0x8000, 0xDF), (0x8800, 0xFF), (0xA000, 0xFF), (0xE800, 0x40), (0xE000, 31)):
        big.cycle(addr, value)
        for _ in range(48):
            big.cycle(0xFFF0)
    assert [v >> 1 for v in table(big)] == [0xDF, 0xFF, 2, 3, 257, 5, 6, 7]
    assert big.cycle(0x8000) == 31


def check_irq():
    fc = device()
    line = []
    fc.cpu.hook_add(UC_HOOK_MEM_WRITE, lambda c, t, a, n, v, u: line.append(a == 0xD0000038) if v == 1 << 26 else None,
                    begin=0xD0000038, end=0xD0000043)
    for addr, value, _ in BOOT:
        fc.cycle(addr, value)

    def low():
        return bool(line) and line[-1]
    assert not low()
    rng = random.Random(3)
    for _ in range(60):
        n = rng.choice((4, 5, 7, 50, 300, 700))
        start = 0x7FFF - n
        fc.cycle(0x5000, start & 255)
        for _ in range(3):
            fc.cycle(0xFFF0)
        assert not low()
        fc.cycle(0x5800, 0x80 | start >> 8)
        for i in range(n):
            assert not low(), (n, i)
            if i % 9 == 4 and i > 4:
                assert fc.cycle(0x5000) == (start + i + 1 & 255), (n, i)
            elif i % 9 == 6:
                assert fc.cycle(0x5800) == (start + i + 1) >> 8
            else:
                fc.cycle(0xFFF0)
        fc.cycle(0xFFF0)
        assert low(), n
        for _ in range(rng.randrange(5)):
            fc.cycle(0xFFF0)
        assert (fc.cycle(0x5000), fc.cycle(0x5800)) == (255, 127), "stops at $7FFF"
        assert low(), "reading does not acknowledge"
        fc.cycle(rng.choice((0x5000, 0x5800)), 0)
        fc.cycle(0xFFF0)
        assert not low()
        fc.cycle(0x5800, 0)
        fc.cycle(0xFFF0)
        before = fc.cycle(0x5000)
        for _ in range(9):
            fc.cycle(0xFFF0)
        assert fc.cycle(0x5000) == before
    # RESET releases the line.
    fc.cycle(0x5000, 0xF0)
    fc.cycle(0x5800, 0xFF)
    for _ in range(30):
        fc.cycle(0xFFF0)
    assert low()
    fc.call("rearm_game")
    assert not low()


class Chip:
    """From the pseudocode of the NESdev wiki. Time in CPU cycles."""

    def __init__(self):
        self.ram = [0] * 128
        self.out = [0] * 8
        self.time = 0.0
        self.next = 15.0
        self.turn = 0
        self.halted = False

    def update(self):
        w, at = self.ram, 0x78 - 8 * self.turn
        length = 256 - (w[at + 4] & 0xFC)
        phase = w[at + 5] << 16 | w[at + 3] << 8 | w[at + 1]
        phase = (phase + ((w[at + 4] & 3) << 16 | w[at + 2] << 8 | w[at])) % (length << 16)
        w[at + 5], w[at + 3], w[at + 1] = phase >> 16, phase >> 8 & 255, phase & 255
        x = (phase >> 16) + w[at + 6] & 255
        self.out[self.turn] = ((w[x >> 1] >> (x & 1) * 4 & 15) - 8) * (w[at + 7] & 15)
        self.turn = (self.turn + 1) % self.count()

    def count(self):
        return (self.ram[0x7F] >> 4 & 7) + 1

    def sample(self):
        """Mean of the channel sum divided by the channel count."""
        if self.halted:
            return 0.0
        end, area = self.time + 1789773 / 48000, 0.0
        if self.turn >= self.count():
            self.turn = 0
        while self.next < end:
            area += (self.next - self.time) * sum(self.out[:self.count()])
            self.time = self.next
            self.update()
            self.next += 15
        area += (end - self.time) * sum(self.out[:self.count()])
        self.time = end
        return area * 48000 / 1789773 / self.count()


class Player:
    def __init__(self):
        self.fc, self.chip = device(), Chip()
        for addr, value, _ in BOOT:
            self.fc.cycle(addr, value)
        self.dc = 0.0
        self.worst = 0
        self.decoder, self.costs = Cs(CS_ARCH_ARM, CS_MODE_THUMB | CS_MODE_MCLASS), {}

    def write(self, addr, value):
        self.fc.cycle(addr, value)
        for _ in range(3):
            self.fc.cycle(0xFFF0)

    def poke(self, at, data):
        self.write(0xF800, 0x80 | at)
        for i, value in enumerate(data):
            self.write(0x4800, value)
            self.chip.ram[at + i] = value

    def voice(self, ch, freq, length, offset, volume, phase=None, count=None):
        at = 0x38 + 8 * ch  # 1..8
        high = 256 - length | freq >> 16
        for i, value in ((0, freq & 255), (2, freq >> 8 & 255), (4, high), (6, offset),
                         (7, volume | (((count or 1) - 1) << 4 if ch == 8 else 0))):
            self.poke(at + i, [value])
        if phase is not None:
            for i in (1, 3, 5):
                self.poke(at + i, [phase >> (i - 1) * 4 & 255])

    def block(self, clear=True):
        cpu, ticks, end = self.fc.cpu, 0, 0

        def count(cpu, pc, size, user):
            nonlocal ticks, end
            assert 0x20000000 <= pc < 0x20010000, "code in Flash"
            if pc not in self.costs:
                ins = next(self.decoder.disasm(cpu.mem_read(pc, size), pc))
                op = ins.mnemonic.split(".")[0]
                self.costs[pc] = 12 if op == "udiv" else 1 + op.startswith(("ldr", "str")) + \
                    (ins.op_str.count(",") + 1 if op in ("push", "pop") else 0)
            ticks += self.costs[pc] + (pc != end)
            end = pc + size
        saved = cpu.context_save()
        cpu.mem_write(OUT, bytes(512))
        for reg, at in ((UC_ARM_REG_R0, 0), (UC_ARM_REG_R1, 128), (UC_ARM_REG_R2, 256)):
            cpu.reg_write(reg, OUT + at)
        cpu.ctl_flush_tb()
        hook = cpu.hook_add(UC_HOOK_CODE, count)
        self.fc.call("render_n163")
        cpu.hook_del(hook)
        cpu.context_restore(saved)
        self.worst = max(self.worst, ticks)
        want = []
        for _ in range(16):
            ac = self.chip.sample() * UNIT - self.dc / 512
            self.dc += ac
            want.append(ac)
        mono = struct.unpack("<16h", cpu.mem_read(OUT, 32))
        # The levels are cut to integers and the turns fall on 1/1024 of a sample.
        for a, b in zip(mono, want):
            assert abs(a - max(-32767, min(32767, b))) < 90, (mono, want)
        return mono, struct.unpack("<16i", cpu.mem_read(OUT + 128, 64)), struct.unpack("<16i", cpu.mem_read(OUT + 256, 64))

    def blocks(self, n):
        return [self.block() for _ in range(n)]


PULSE = 7680  # a full 2A03 pulse, peak to peak on the mono output
UNIT = 8696 / 64


def check_sound():
    p = Player()
    assert not any(any(b[0]) for b in p.blocks(3))
    p.poke(0, [0xFF] * 8 + [0x00] * 8 + [0x10, 0x32, 0x54, 0x76, 0x98, 0xBA, 0xDC, 0xFE])
    # Pitch and level of a full square, 32 samples long, alone on the chip.
    freq = round(440 * 15 * 65536 * 32 / 1789773)
    p.voice(8, freq, 32, 0, 15, 0)
    mono = [v for b in p.blocks(210) for v in b[0]][1000:]
    ups = [i + a / (a - b) for i, (a, b) in enumerate(zip(mono, mono[1:])) if a < 0 <= b]
    pitch = 48000 * (len(ups) - 1) / (ups[-1] - ups[0])
    assert abs(pitch / 440 - 1) < 0.001, pitch
    level = 20 * math.log10((max(mono) - min(mono)) / PULSE)
    assert 11 < level < 13.1, level
    # Every channel count, waves, phases and register writes while playing.
    rng = random.Random(163)
    for turn in range(110):
        count = turn % 8 + 1
        # Counts change here between blocks, so start them from silence.
        for ch in range(9 - count, 9):
            p.voice(ch, rng.choice((rng.randrange(1 << 18), rng.randrange(4000), 0)), rng.choice((4, 16, 32, 64, 256)),
                    rng.randrange(256), rng.randrange(16), rng.choice((None, 0, rng.randrange(1 << 24))), count)
        p.poke(rng.randrange(56), [rng.randrange(256) for _ in range(8)])
        p.blocks(2)
    # Halt and go on.
    p.write(0xE000, 0x40)
    p.chip.halted = True
    p.blocks(3)
    p.write(0xE000, 0)
    p.chip.halted = False
    p.blocks(3)
    # All eight at the highest frequency.
    for ch in range(1, 9):
        p.voice(ch, 0x3FFFF, 32, ch * 7, 15, 0, 8)
    p.blocks(4)
    worst = p.worst
    # Channel 8 is in slot 6, 7 in slot 5 and 6 in slot 7.
    for slot, side in ((5, 0), (6, 64), (7, 128)):
        p.fc.ctrl_transfer(0x41, 0x5A, slot << 8 | side, 0, b"")
    loud = []
    for ch in (8, 7, 6):
        q = [15 if c == ch else 0 for c in (8, 7, 6)]
        for c, volume in zip((8, 7, 6), q):
            p.voice(c, freq, 32, 0, volume, 0, 3)
        p.blocks(400)
        out = p.blocks(12)
        loud.append([max(abs(v) for b in out for v in b[side]) for side in (1, 2)])
    assert loud[0][0] == loud[0][1] > 1000 and loud[1][0] > 1000 > 30 > loud[1][1] and loud[2][1] > 1000 > 30 > loud[2][0], loud
    print(f"[PASS] N163 sound: {level:.1f} dB over a 2A03 pulse, {pitch:.2f} Hz for 440, up to {worst} clocks per block")


def test():
    with ProcessPoolExecutor(3) as pool:
        for job in [pool.submit(check) for check in (check_banks, check_irq, check_sound)]:
            job.result()
    print("[PASS] Namco 163 PRG, CHR, nametables, RAM protection, chip RAM and IRQ")


if __name__ == "__main__":
    test()
