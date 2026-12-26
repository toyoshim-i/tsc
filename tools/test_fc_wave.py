"""Compare the compiled Disk System sound renderer with a CPU-cycle model."""
import random
import struct

from capstone import Cs, CS_ARCH_ARM, CS_MODE_THUMB, CS_MODE_MCLASS
from unicorn import UC_HOOK_CODE
from unicorn.arm_const import UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2

from test_fc_fds import Adapter

OUT = 0x2007F000


class Envelope:
    def __init__(self):
        self.gain = self.reg = self.left = 0


class Chip:
    """Advances one CPU cycle at a time. The accumulators divide by 16."""

    def __init__(self):
        self.clock = self.frac = self.dc = self.low = self.out = 0
        self.wave = [0] * 64
        self.mod = [0] * 64  # a ring, the next entry first
        self.regs = {r: 0 for r in range(0x80, 0x8B)}
        self.regs.update({0x80: 0x80, 0x83: 0x80, 0x84: 0x80, 0x87: 0x80, 0x8A: 0xE8})
        self.env = {0x80: Envelope(), 0x84: Envelope()}
        self.phase = self.phase_rem = self.count = self.counter = self.env_frac = 0
        for reg in self.env:
            self.env[reg].reg = 0x80
            self.restart(reg)

    def restart(self, reg):
        env = self.env[reg]
        env.left = 8 * ((env.reg & 63) + 1) * self.regs[0x8A]

    def write(self, reg, value):
        if reg < 0x80:
            if self.regs[0x89] & 0x80:
                self.wave[reg - 0x40] = value & 63
            return
        if reg == 0x88:
            if self.regs[0x87] & 0x80:
                self.mod = self.mod[2:] + [value & 7] * 2
            return
        self.regs[reg] = value
        if reg in self.env:
            self.env[reg].reg = value
            if value & 0x80:
                self.env[reg].gain = value & 63
            self.restart(reg)
        elif reg == 0x83:
            if value & 0x80:
                self.phase = self.phase_rem = 0
            if value & 0x40:
                for env in self.env:
                    self.restart(env)
        elif reg == 0x85:
            self.counter = (value & 127) - (value & 64) * 2
        elif reg == 0x87 and value & 0x80:
            self.count = 0

    def tick(self):
        r = self.regs
        if not r[0x83] & 0xC0 and r[0x8A]:
            for reg, env in self.env.items():
                if env.reg & 0x80:
                    continue
                env.left -= 16
                while env.left <= 0:
                    env.left += 8 * ((env.reg & 63) + 1) * r[0x8A]
                    if env.reg & 0x40:
                        env.gain += env.gain < 32
                    else:
                        env.gain -= env.gain > 0
        if not r[0x87] & 0x80:
            self.count += r[0x86] | (r[0x87] & 15) << 8
            if self.count >> 12:
                self.count &= 4095
                step = self.mod[0]
                self.mod = self.mod[1:] + [step]
                self.counter = 0 if step == 4 else self.counter + (0, 1, 2, 4, 0, -4, -2, -1)[step]
                self.counter = (self.counter + 64) % 128 - 64
        if not r[0x83] & 0x80:
            # From the wiki. 64 means no change of the pitch.
            bend = self.counter * self.env[0x84].gain
            if bend & 15 and not bend & 0x800:
                bend += 32
            bend = ((bend + 0x400) >> 4) & 255
            self.phase = (self.phase + (r[0x82] | (r[0x83] & 15) << 8) * bend) % (1 << 24)
        if not r[0x89] & 0x80:
            self.out = self.wave[self.phase >> 18] * min(32, self.env[0x80].gain)

    def cycle(self):
        if self.clock % 16 == 0:
            self.tick()
        self.clock += 1
        return self.out

    def advance_block_env(self):
        self.env_frac += 91
        block_cycles = 1193
        if self.env_frac >= 500:
            self.env_frac -= 500
            block_cycles = 1194
        r = self.regs
        if not r[0x83] & 0xC0 and r[0x8A]:
            unit = r[0x8A] << 3
            for reg, env in self.env.items():
                if env.reg & 0x80:
                    continue
                if env.reg & 0x40:
                    if env.gain >= 32:
                        continue
                elif env.gain == 0:
                    continue
                env.left -= block_cycles
                if env.left > 0:
                    continue
                period = ((env.reg & 63) + 1) * unit
                steps = (-env.left) // period + 1
                env.left += steps * period
                if env.reg & 0x40:
                    env.gain = min(32, env.gain + steps)
                else:
                    env.gain = max(0, env.gain - steps)

    def calc_bent(self):
        r = self.regs
        bend = self.counter * self.env[0x84].gain
        if bend & 15 and not bend & 0x800:
            bend += 32
        bend = ((bend + 0x400) >> 4) & 255
        return (r[0x82] | (r[0x83] & 15) << 8) * bend

    def block(self):
        self.advance_block_env()
        r = self.regs
        samples = []
        full = 2.4 * 7680 * 512 / (63 * 32)
        scale = [round(full * 2 / n) for n in (2, 3, 4, 5)][r[0x89] & 3]
        gain = min(32, self.env[0x80].gain)
        if r[0x89] & 0x80:
            scaled = (self.out * scale) >> 3
            for _ in range(32):
                self.low += (scaled - self.low) * 943 >> 12
                sample = (self.low >> 6) - (self.dc >> 9)
                self.dc += sample
                samples.append(sample)
            return samples
        if r[0x83] & 0x80:
            self.out = self.wave[self.phase >> 26] * gain
            scaled = (self.out * scale) >> 3
            for _ in range(32):
                self.low += (scaled - self.low) * 943 >> 12
                sample = (self.low >> 6) - (self.dc >> 9)
                self.dc += sample
                samples.append(sample)
            return samples
        bent = self.calc_bent()
        inc_q, inc_r = bent * 596 + (bent * 591) // 1000, (bent * 591) % 1000
        gain_scale = gain * scale
        rate = r[0x86] | (r[0x87] & 15) << 8
        rate_inc = rate * 596591
        mod_on = not (r[0x87] & 0x80) and rate != 0
        for _ in range(32):
            if mod_on:
                self.count += rate_inc
                if self.count >= 4096 * 256000:
                    while self.count >= 4096 * 256000:
                        self.count -= 4096 * 256000
                        step = self.mod[0]
                        self.mod = self.mod[1:] + [step]
                        self.counter = 0 if step == 4 else self.counter + (0, 1, 2, 4, 0, -4, -2, -1)[step]
                        self.counter = (self.counter + 64) % 128 - 64
                    bent = self.calc_bent()
                    inc_q, inc_r = bent * 596 + (bent * 591) // 1000, (bent * 591) % 1000
            self.phase_rem += inc_r
            inc = inc_q
            if self.phase_rem >= 1000:
                self.phase_rem -= 1000
                inc += 1
            pos = self.phase & 0x03FFFFFF
            idx = self.phase >> 26
            t0 = self.wave[idx]
            if pos + inc < 0x04000000:
                avg_q8 = t0 << 8
            else:
                d0 = (0x04000000 - pos) >> 14
                rem = inc - (0x04000000 - pos)
                area = t0 * d0
                ni = (idx + 1) & 63
                while rem >= 0x04000000:
                    area += self.wave[ni] << 12
                    rem -= 0x04000000
                    ni = (ni + 1) & 63
                area += self.wave[ni] * (rem >> 14)
                denom = inc >> 14
                avg_q8 = (t0 << 8) if denom == 0 else (area << 8) // denom
            self.phase = (self.phase + inc) & 0xFFFFFFFF
            scaled = (avg_q8 * (gain_scale >> 3)) >> 8
            self.low += (scaled - self.low) * 943 >> 12
            sample = (self.low >> 6) - (self.dc >> 9)
            self.dc += sample
            samples.append(sample)
        self.out = self.wave[self.phase >> 26] * gain
        return samples


def test():
    adapter = Adapter(0)
    fc, cpu = adapter.fc, adapter.fc.cpu
    chip = Chip()
    decoder = Cs(CS_ARCH_ARM, CS_MODE_THUMB | CS_MODE_MCLASS)
    costs = {}
    ticks = end = worst = peak = 0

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

    def write(reg, value):
        adapter.store(0x4000 + reg, value)
        chip.write(reg, value)

    def blocks(n):
        nonlocal ticks, end, worst, peak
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
            fc.call("render_wave")
            cpu.hook_del(hook)
            cpu.context_restore(saved)
            worst = max(worst, ticks)
            peak = max(peak, *map(abs, expected))
            got = list(struct.unpack("<32h", cpu.mem_read(OUT, 64)))
            assert got == expected, (chip.regs, got, expected)

    def load(wave, mod):
        write(0x89, 0x80)
        for i, value in enumerate(wave):
            write(0x40 + i, value)
        blocks(1)
        write(0x87, 0x80)
        for value in mod:
            write(0x88, value)
        write(0x89, 0)

    # Without $4023 bit 1 the channel ignores all stores.
    adapter.store(0x4080, 0xBF)
    adapter.store(0x4089, 0x80)
    blocks(1)
    adapter.store(0x4023, 0x83)
    load([63 if i < 32 else 0 for i in range(64)], [0] * 32)
    for master in range(4):
        for reg, value in ((0x89, master), (0x80, 0xBF), (0x82, 0x55), (0x83, 1)):
            write(reg, value)
        blocks(20)
    assert peak > 9000, peak
    write(0x40, 5)  # the table is locked
    for reg, value in ((0x80, 0x40), (0x8A, 3), (0x84, 0x42), (0x85, 0x7E), (0x86, 200), (0x87, 0)):
        write(reg, value)
    blocks(40)
    assert adapter.load(0x4090) == 0x40 | 63  # above 32 it does not rise
    assert adapter.load(0x4040) == 0x40 | 63 and adapter.load(0x4070) == 0x40
    write(0x80, 0x02)
    blocks(30)
    rng = random.Random(3)
    for _ in range(12):
        load([rng.randrange(256) for _ in range(64)], [rng.randrange(256) for _ in range(rng.randrange(34))])
        for _ in range(8):
            for reg in rng.sample(range(0x80, 0x8B), rng.randrange(1, 7)):
                write(reg, rng.choice((rng.randrange(256), rng.randrange(16), rng.randrange(128))))
            blocks(rng.randrange(1, 5))
            assert adapter.load(0x4092) == 0x40 | chip.env[0x84].gain
    # Verify exact hardware pitch: 1789773 * pitch / 2^22 Hz (pitch=1032 -> 440.37 Hz).
    load([63 if i < 32 else 0 for i in range(64)], [0] * 32)
    for reg, value in ((0x89, 0), (0x80, 0xBF), (0x84, 0x80), (0x85, 0), (0x87, 0x80), (0x82, 8), (0x83, 4)):
        write(reg, value)
    pitch_samples = []
    for _ in range(150):
        saved = cpu.context_save()
        cpu.mem_write(OUT + 128, bytes(256))
        cpu.reg_write(UC_ARM_REG_R0, OUT)
        cpu.reg_write(UC_ARM_REG_R1, OUT + 128)
        cpu.reg_write(UC_ARM_REG_R2, OUT + 256)
        fc.call("render_wave")
        cpu.context_restore(saved)
        pitch_samples += struct.unpack("<32h", cpu.mem_read(OUT, 64))
        chip.block()
    s = pitch_samples[960:]
    xs = [i for i in range(1, len(s)) if s[i - 1] <= 0 < s[i]]
    measured = 48000.0 * (len(xs) - 1) / (xs[-1] - xs[0])
    expected_hz = 1789773.0 * 1032.0 / (1 << 22)
    assert abs(measured - expected_hz) / expected_hz < 0.001, (measured, expected_hz)
    # The shortest envelopes at the highest rates cost the most.
    for reg, value in ((0x8A, 1), (0x80, 0x40), (0x84, 0x40), (0x86, 255), (0x87, 15), (0x82, 255), (0x83, 15), (0x89, 0)):
        write(reg, value)
    blocks(6)
    # Verify FDS stereo panning on slot 6 (hard L, center, hard R).
    load([63 if i < 32 else 0 for i in range(64)], [0] * 32)
    for reg, value in ((0x89, 0), (0x80, 0xBF), (0x84, 0x80), (0x85, 0), (0x87, 0x80), (0x82, 8), (0x83, 4)):
        write(reg, value)
    for pan_val, mode in ((0, "L"), (64, "C"), (128, "R")):
        fc.ctrl_transfer(0x41, 0x5A, (6 << 8) | pan_val, 0, b"")
        blocks(1)
        m = struct.unpack("<32h", cpu.mem_read(OUT, 64))
        l = struct.unpack("<32i", cpu.mem_read(OUT + 128, 128))
        r = struct.unpack("<32i", cpu.mem_read(OUT + 256, 128))
        if mode == "L":
            assert max(map(abs, l)) > 1000 and all(v == 0 for v in r)
        elif mode == "R":
            assert all(v == 0 for v in l) and max(map(abs, r)) > 1000
        else:
            assert l == r and list(l) == [x >> 1 for x in m]
    print(f"[PASS] Disk System wave, modulator, envelopes and filter match a CPU-cycle model: {worst} modeled clocks/block")


if __name__ == "__main__":
    test()
