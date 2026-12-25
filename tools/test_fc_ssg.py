"""Compare the compiled 5B sound renderer with a CPU-cycle model."""
from pathlib import Path
import random
import re
import struct

from capstone import Cs, CS_ARCH_ARM, CS_MODE_THUMB, CS_MODE_MCLASS
from unicorn import UC_HOOK_CODE
from unicorn.arm_const import UC_ARM_REG_R0

from test_fc_upload import Device, encode, upload

OUT = 0x2007F000
SOURCE = (Path(__file__).resolve().parents[1] / "aun/fc/ssg.aun").read_text()
LEVELS = [int(x) for x in re.findall(r"(\d+)u16", SOURCE.split("LEVELS_ROM")[1].split("];")[0])]


def envelope(shape, step):
    """Level after `step` steps. Written from the YM2149 shape table."""
    ramp, pos = divmod(step, 32)
    attack = bool(shape & 4)
    if ramp and not shape & 8:
        return 0
    if ramp and shape & 1:
        return 31 if attack != bool(shape & 2) else 0
    up = attack ^ bool(shape & 2 and ramp & 1)
    return pos if up else 31 - pos


class Chip:
    """Advances one CPU cycle at a time. Generators divide by 16 or 32."""

    def __init__(self):
        self.regs = [0] * 16
        self.select = self.clock = self.dc = self.frac = self.steps = 0
        self.tone = [0] * 3
        self.count = [0] * 5
        self.seed = 1
        self.out = 0

    def write(self, addr, value):
        if not addr & 0x2000:
            self.select = value
        elif self.select < 16:
            self.regs[self.select] = value
            if self.select == 13:
                self.steps = self.count[4] = 0

    def cycle(self):
        r = self.regs
        if self.clock % 16 == 0:
            periods = [r[2 * i] | (r[2 * i + 1] & 15) << 8 for i in range(3)]
            periods += [r[6] & 31, r[11] | r[12] << 8]
            for i, period in enumerate(periods):
                if i == 3 and self.clock % 32 == 0:
                    continue
                self.count[i] += 1
                if self.count[i] < max(1, period):
                    continue
                self.count[i] = 0
                if i < 3:
                    self.tone[i] ^= 1
                elif i == 3:  # 17 bits, taps 16 and 13
                    bit = self.seed & 1
                    self.seed = self.seed >> 1 ^ (bit << 16) ^ (bit << 13)
                else:
                    self.steps += 1
            self.out = 0
            for i in range(3):
                if (self.tone[i] or r[7] >> i & 1) and (self.seed & 1 or r[7] >> i & 8):
                    volume = r[8 + i]
                    self.out += LEVELS[envelope(r[13] & 15, self.steps) if volume & 16 else
                                       2 * (volume & 15) + 1 if volume & 15 else 0]
        self.clock += 1
        return self.out

    def block(self):
        samples = []
        for _ in range(32):
            clocks, self.frac = divmod(self.frac + 1789773, 48000)
            sample = sum(self.cycle() for _ in range(clocks)) // clocks - (self.dc >> 9)
            self.dc += sample
            samples.append(max(-32767, min(32767, sample)))
        return samples


def test():
    fc = Device()
    rom = b"NES\x1a" + bytes([4, 4, 0x50, 0x40]) + bytes(8) + bytes(96 * 1024)
    upload(fc, *encode(rom))
    fc.cycle(0)
    fc.cycle(0x5024, 69)
    fc.cycle(0x5025, 0xA5)
    chip = Chip()
    cpu = fc.cpu
    decoder = Cs(CS_ARCH_ARM, CS_MODE_THUMB | CS_MODE_MCLASS)
    costs = {}
    ticks = end = worst = 0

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

    def write(addr, value):
        fc.cycle(addr, value)
        for _ in range(3):
            fc.cycle(0x8000)
        chip.write(addr, value)

    def blocks(n):
        nonlocal ticks, end, worst
        for _ in range(n):
            expected = chip.block()
            saved = cpu.context_save()
            cpu.reg_write(UC_ARM_REG_R0, OUT)
            ticks = end = 0
            cpu.ctl_flush_tb()
            hook = cpu.hook_add(UC_HOOK_CODE, count)
            fc.call("render_ssg")
            cpu.hook_del(hook)
            cpu.context_restore(saved)
            worst = max(worst, ticks)
            assert cpu.mem_read(OUT, 64) == struct.pack("<32h", *expected), (chip.regs, expected)
        return expected

    def registers(values):
        for reg, value in values.items():
            write(0xC000 + reg * 0x1FF, reg)
            write(0xE000 + reg * 0x1FF, value)

    assert not any(blocks(2)), "Silent after start"
    registers({0: 3, 1: 0xF1, 2: 100, 4: 1, 6: 5, 7: 0b101010, 8: 15, 9: 9, 10: 4})
    blocks(8)
    write(0xC000, 0x18)  # a select value above 15 blocks the data port
    write(0xE000, 0)
    assert chip.regs[8] == 15
    blocks(1)
    for shape in range(16):
        registers({7: 0x3F, 8: 16, 9: 0, 10: 0, 11: 1 + shape, 12: 0, 13: shape})
        blocks(16 if shape in (8, 10, 12, 14) else 6)
    rng = random.Random(5)
    for _ in range(60):
        values = {reg: rng.randrange(256) for reg in rng.sample(range(14), rng.randrange(9))}
        if rng.randrange(2):
            values[rng.choice((1, 3, 5, 12))] = 0
        registers(values)
        blocks(rng.randrange(1, 4))
    registers({7: 0, 0: 0, 1: 0, 2: 0, 3: 0, 4: 0, 5: 0, 6: 0, 8: 31, 9: 31, 10: 31, 11: 0, 12: 0, 13: 14})
    blocks(4)
    print(f"[PASS] 5B tone, noise, envelope and mix match a CPU-cycle model: {worst} modeled clocks/block")


if __name__ == "__main__":
    test()
