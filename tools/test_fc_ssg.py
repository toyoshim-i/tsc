"""Compare the compiled 5B sound renderer with a CPU-cycle model."""
from pathlib import Path
import random
import re
import struct

from capstone import Cs, CS_ARCH_ARM, CS_MODE_THUMB, CS_MODE_MCLASS
from unicorn import UC_HOOK_CODE
from unicorn.arm_const import UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2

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
        self.select = self.clock = self.dc = self.frac = self.steps = self.half = self.env_frac = 0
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

    def block(self):
        r = self.regs
        periods = [max(1, r[2 * i] | (r[2 * i + 1] & 15) << 8) * 256000 for i in range(3)]
        np = max(1, r[6] & 31) * 512000
        ep = max(1, r[11] | r[12] << 8)
        for i in range(3):
            if self.count[i] >= periods[i]:
                self.count[i] = periods[i] - 1
        if self.count[3] >= np:
            self.count[3] = np - 1
        if self.count[4] >= ep:
            self.count[4] = ep - 1

        def to_q8(high):
            q = ((high >> 4) * 450) >> 16
            return 256 if q > 256 else q

        noise_buf = [0] * 16
        if (r[7] >> 3 & 7) != 7:
            for s in range(16):
                nxt = self.count[3] + 596591
                if nxt < np:
                    self.count[3] = nxt
                    noise_buf[s] = (self.seed & 1) << 8
                else:
                    high = (np - self.count[3]) if (self.seed & 1) else 0
                    rem = nxt - np
                    bit = self.seed & 1
                    self.seed = self.seed >> 1 ^ (bit << 16) ^ (bit << 13)
                    while rem >= np:
                        if self.seed & 1:
                            high += np
                        rem -= np
                        bit = self.seed & 1
                        self.seed = self.seed >> 1 ^ (bit << 16) ^ (bit << 13)
                    if self.seed & 1:
                        high += rem
                    self.count[3] = rem
                    noise_buf[s] = to_q8(high)

        env_buf = [0] * 16
        if any(r[8 + i] & 16 for i in range(3)):
            for s in range(16):
                if self.steps < 32 or (r[13] & 8 and not r[13] & 1):
                    self.env_frac += 84591
                    et = 2
                    if self.env_frac >= 256000:
                        self.env_frac -= 256000
                        et = 3
                    self.count[4] += et
                    while self.count[4] >= ep:
                        self.count[4] -= ep
                        self.steps += 1
                env_buf[s] = LEVELS[envelope(r[13] & 15, self.steps)]

        mix = [0] * 16
        for i in range(3):
            vol = r[8 + i]
            use_env = bool(vol & 16)
            fixed = LEVELS[2 * (vol & 15) + 1] if (vol & 15) else 0
            if not use_env and fixed == 0:
                continue
            toff = bool(r[7] >> i & 1)
            noff = bool(r[7] >> (i + 3) & 1)
            p = periods[i]
            for s in range(16):
                lvl = env_buf[s] if use_env else fixed
                if toff and noff:
                    mix[s] += lvl
                elif toff:
                    if noise_buf[s]:
                        mix[s] += (lvl * noise_buf[s]) >> 8
                else:
                    nxt = self.count[i] + 596591
                    if nxt < p:
                        self.count[i] = nxt
                        dq = self.tone[i] << 8
                    else:
                        high = (p - self.count[i]) if self.tone[i] else 0
                        rem = nxt - p
                        self.tone[i] ^= 1
                        while rem >= p:
                            if self.tone[i]:
                                high += p
                            rem -= p
                            self.tone[i] ^= 1
                        if self.tone[i]:
                            high += rem
                        self.count[i] = rem
                        dq = to_q8(high)
                    if dq:
                        if noff:
                            mix[s] += lvl if dq == 256 else (lvl * dq) >> 8
                        elif noise_buf[s]:
                            q = (dq * noise_buf[s]) >> 8
                            mix[s] += (lvl * q) >> 8

        samples = []
        for s in range(16):
            sample = mix[s] - (self.dc >> 9)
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
            cpu.mem_write(OUT + 128, bytes(256))
            cpu.reg_write(UC_ARM_REG_R0, OUT)
            cpu.reg_write(UC_ARM_REG_R1, OUT + 128)
            cpu.reg_write(UC_ARM_REG_R2, OUT + 256)
            ticks = end = 0
            cpu.ctl_flush_tb()
            hook = cpu.hook_add(UC_HOOK_CODE, count)
            fc.call("render_ssg")
            cpu.hook_del(hook)
            cpu.context_restore(saved)
            worst = max(worst, ticks)
            assert cpu.mem_read(OUT, 32) == struct.pack("<16h", *expected), (chip.regs, expected)
        return expected

    def stereo():
        """The panned output of a tone after a short run-in."""
        left, right = [], []
        blocks(5)
        for _ in range(3):
            blocks(1)
            left += struct.unpack("<16i", cpu.mem_read(OUT + 128, 64))
            right += struct.unpack("<16i", cpu.mem_read(OUT + 256, 64))
        return left, right

    def registers(values):
        for reg, value in values.items():
            write(0xC000 + reg * 0x1FF, reg)
            write(0xE000 + reg * 0x1FF, value)

    assert not any(blocks(4)), "Silent after start"
    registers({0: 3, 1: 0xF1, 2: 100, 4: 1, 6: 5, 7: 0b101010, 8: 15, 9: 9, 10: 4})
    blocks(16)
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
    # Verify exact hardware pitch: 1789773 / (32 * period) Hz (period=127 -> 440.40 Hz).
    registers({7: 0x3E, 0: 127, 1: 0, 8: 15, 9: 0, 10: 0})
    pitch_samples = []
    for _ in range(150):
        pitch_samples += blocks(1)
    s = pitch_samples[960:]
    xs = [i for i in range(1, len(s)) if s[i - 1] <= 0 < s[i]]
    measured = 48000.0 * (len(xs) - 1) / (xs[-1] - xs[0])
    expected_hz = 1789773.0 / (32.0 * 127.0)
    assert abs(measured - expected_hz) / expected_hz < 0.001, (measured, expected_hz)
    registers({7: 0, 0: 0, 1: 0, 2: 0, 3: 0, 4: 0, 5: 0, 6: 0, 8: 31, 9: 31, 10: 31, 11: 0, 12: 0, 13: 14})
    blocks(8)
    # Verify per-channel stereo panning: Ch A (slot 5) hard L, Ch B (slot 6) center, Ch C (slot 7) hard R.
    for ch, val in ((5, 0), (6, 64), (7, 128)):
        fc.ctrl_transfer(0x41, 0x5A, (ch << 8) | val, 0, b"")
    registers({7: 0x38, 0: 120, 1: 0, 2: 120, 3: 0, 4: 120, 5: 0, 8: 0, 9: 0, 10: 0})
    blocks(360)
    registers({8: 15, 9: 0, 10: 0})
    la, ra = stereo()
    assert max(map(abs, la)) > 1500 and all(v == 0 for v in ra), (max(map(abs, la)), max(map(abs, ra)))
    registers({8: 0, 9: 0, 10: 0})
    blocks(360)
    registers({8: 0, 9: 0, 10: 15})
    lc, rc = stereo()
    assert all(v == 0 for v in lc) and max(map(abs, rc)) > 1500, (max(map(abs, lc)), max(map(abs, rc)))
    registers({8: 0, 9: 0, 10: 0})
    blocks(360)
    registers({8: 0, 9: 15, 10: 0})
    lb, rb = stereo()
    assert lb == rb and max(map(abs, lb)) > 1500
    print(f"[PASS] 5B tone, noise, envelope and mix match a CPU-cycle model: {worst} modeled clocks/block")


if __name__ == "__main__":
    test()
