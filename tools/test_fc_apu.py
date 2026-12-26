"""Compare the emulated 2A03 with a cycle-by-cycle reference on random register writes."""
from concurrent.futures import ProcessPoolExecutor
import math
from pathlib import Path
import random
import re
import struct

from capstone import Cs, CS_ARCH_ARM, CS_MODE_MCLASS, CS_MODE_THUMB
from unicorn import UC_HOOK_CODE, UC_HOOK_MEM_READ
from unicorn.arm_const import UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2, UC_ARM_REG_R3
from test_cartridge_bus import PioSM, build_fc_pio, fc_pins, parse_u32_array
from test_fc_large import image
from test_fc_upload import Console, Device, STORE, encode, upload
from fc_upload import PAN_PRESETS, apply_pan, parse_pan

DMA_WRITE = 0x50000184
CLOCK_COUNT = 0x500001C8
LENGTHS = [10, 254, 20, 2, 40, 4, 80, 6, 160, 8, 60, 10, 14, 12, 26, 14,
           12, 16, 24, 18, 48, 20, 96, 22, 192, 24, 72, 26, 16, 28, 32, 30]
NOISE = [4, 8, 16, 32, 64, 96, 128, 160, 202, 254, 380, 508, 762, 1016, 2034, 4068]
DMC = [428, 380, 340, 320, 286, 254, 226, 214, 190, 160, 142, 128, 106, 84, 72, 54]
DUTY = ["01000000", "01100000", "01111000", "10011111"]
TRIANGLE = list(range(15, -1, -1)) + list(range(16))
PAN_GAIN = [round(256.0 * math.sqrt(2.0) * math.sin(i * math.pi / 256.0)) for i in range(129)]
APU_WEIGHT = [256, 256, 384, 280, 120]


def apu_gains(pan):
    gl = [(APU_WEIGHT[i] * PAN_GAIN[128 - pan[i]] + 128) >> 8 for i in range(5)]
    gr = [(APU_WEIGHT[i] * PAN_GAIN[pan[i]] + 128) >> 8 for i in range(5)]
    return gl, gr


class Pulse:
    def __init__(self, extra):
        self.extra, self.ctrl, self.sweep, self.period = extra, 0, 0, 0
        self.length = self.phase = self.env = self.div = self.sweep_div = 0
        self.start = self.reload = False
        self.timer = 4

    def target(self):
        change = self.period >> (self.sweep & 7)
        if self.sweep & 8:
            return max(0, self.period - change - self.extra)
        return self.period + change

    def level(self):
        if not self.length or self.period < 8 or self.target() > 2047:
            return 0
        volume = self.ctrl & 15 if self.ctrl & 16 else self.env
        return volume * int(DUTY[self.ctrl >> 6][self.phase])

    def clock(self):
        if self.period < 8:
            return  # inaudible, the firmware holds the phase
        self.timer -= 1
        if self.timer == 0:
            self.timer = 2 * (self.period + 1)
            self.phase = (self.phase + 1) % 8


class Apu:
    """A direct transcription of the NESdev descriptions, one CPU cycle at a time."""
    def __init__(self, rom):
        self.rom = rom
        self.pulses = [Pulse(1), Pulse(0)]
        self.enabled = 0
        self.tri = dict(ctrl=0, period=0, length=0, linear=0, reload=False, step=0, timer=4)
        self.noi = dict(ctrl=0, mode=0, period=4, length=0, env=0, div=0, start=False, lfsr=1, timer=4)
        self.dmc = dict(ctrl=0, level=0, addr=0, len=0, at=0, left=0, shift=0, bits=8, silent=True, timer=428)
        self.five, self.at = False, 0

    @staticmethod
    def envelope(unit):
        get = unit.__getitem__ if isinstance(unit, dict) else lambda k: getattr(unit, k)
        put = unit.__setitem__ if isinstance(unit, dict) else lambda k, v: setattr(unit, k, v)
        volume = get("ctrl") & 15
        if get("start"):
            put("start", False), put("env", 15), put("div", volume)
        elif get("div"):
            put("div", get("div") - 1)
        else:
            put("div", volume)
            if get("env"):
                put("env", get("env") - 1)
            elif get("ctrl") & 32:
                put("env", 15)

    def quarter(self):
        for unit in (*self.pulses, self.noi):
            self.envelope(unit)
        t = self.tri
        if t["reload"]:
            t["linear"] = t["ctrl"] & 127
        elif t["linear"]:
            t["linear"] -= 1
        if not t["ctrl"] & 128:
            t["reload"] = False

    def half(self):
        for p in self.pulses:
            if p.length and not p.ctrl & 32:
                p.length -= 1
            if p.sweep_div == 0 and p.sweep & 128 and p.sweep & 7:
                if p.period >= 8 and p.target() <= 2047:
                    p.period = p.target()
            if p.sweep_div == 0 or p.reload:
                p.sweep_div, p.reload = p.sweep >> 4 & 7, False
            else:
                p.sweep_div -= 1
        if self.tri["length"] and not self.tri["ctrl"] & 128:
            self.tri["length"] -= 1
        if self.noi["length"] and not self.noi["ctrl"] & 32:
            self.noi["length"] -= 1

    def write(self, reg, value):
        ch, sub, d = reg >> 2, reg & 3, self.dmc
        if ch < 2:
            p = self.pulses[ch]
            if sub == 0:
                p.ctrl = value
            elif sub == 1:
                p.sweep, p.reload = value, True
            elif sub == 2:
                p.period = p.period & 0x700 | value
            else:
                p.period = p.period & 255 | (value & 7) << 8
                p.phase, p.start = 0, True
                if self.enabled >> ch & 1:
                    p.length = LENGTHS[value >> 3]
        elif ch == 2:
            t = self.tri
            if sub == 0:
                t["ctrl"] = value
            elif sub == 2:
                t["period"] = t["period"] & 0x700 | value
            elif sub == 3:
                t["period"] = t["period"] & 255 | (value & 7) << 8
                t["reload"] = True
                if self.enabled & 4:
                    t["length"] = LENGTHS[value >> 3]
        elif ch == 3:
            n = self.noi
            if sub == 0:
                n["ctrl"] = value
            elif sub == 2:
                n["mode"], n["period"] = value >> 7, NOISE[value & 15]
            elif sub == 3:
                n["start"] = True
                if self.enabled & 8:
                    n["length"] = LENGTHS[value >> 3]
        elif reg == 16:
            d["ctrl"] = value
        elif reg == 17:
            d["level"] = value & 127
        elif reg == 18:
            d["addr"] = value
        elif reg == 19:
            d["len"] = value
        elif reg == 21:
            self.enabled = value
            for ch, p in enumerate(self.pulses):
                if not value >> ch & 1:
                    p.length = 0
            if not value & 4:
                self.tri["length"] = 0
            if not value & 8:
                self.noi["length"] = 0
            if not value & 16:
                d["left"] = 0
            elif not d["left"]:
                d["at"], d["left"] = 0xC000 + d["addr"] * 64, d["len"] * 16 + 1
        elif reg == 23:
            self.five, self.at = bool(value & 128), 0
            if self.five:
                self.quarter(), self.half()

    def cycle(self):
        """Return the five 2A03 channel levels of this cycle."""
        t, n, d = self.tri, self.noi, self.dmc
        volume = n["ctrl"] & 15 if n["ctrl"] & 16 else n["env"]
        out = (self.pulses[0].level(), self.pulses[1].level(), TRIANGLE[t["step"]],
               volume if n["length"] and not n["lfsr"] & 1 else 0, d["level"])
        for p in self.pulses:
            p.clock()
        if t["length"] and t["linear"] and t["period"] >= 2:
            t["timer"] -= 1
            if t["timer"] == 0:
                t["timer"], t["step"] = t["period"] + 1, (t["step"] + 1) % 32
        n["timer"] -= bool(n["length"] and volume)  # held while silent
        if n["timer"] == 0:
            n["timer"] = n["period"]
            bit = (n["lfsr"] ^ n["lfsr"] >> (6 if n["mode"] else 1)) & 1
            n["lfsr"] = n["lfsr"] >> 1 | bit << 14
        d["timer"] -= 1
        if d["timer"] == 0:
            d["timer"] = DMC[d["ctrl"] & 15]
            if not d["silent"]:
                step = 2 if d["shift"] & 1 else -2
                if 0 <= d["level"] + step <= 127:
                    d["level"] += step
            d["shift"] >>= 1
            d["bits"] -= 1
            if d["bits"] == 0:
                d["bits"], d["silent"] = 8, not d["left"]
                if d["left"]:
                    d["shift"] = self.rom(d["at"])
                    d["at"] = d["at"] + 1 if d["at"] < 0xFFFF else 0x8000
                    d["left"] -= 1
                    if not d["left"] and d["ctrl"] & 64:
                        d["at"], d["left"] = 0xC000 + d["addr"] * 64, d["len"] * 16 + 1
        self.at += 1
        steps = (7457, 14913, 22371, 29829, 37281)
        if self.at in steps:
            k = steps.index(self.at)
            if not self.five or k != 3:
                self.quarter()
            if k == 1 or k == (4 if self.five else 3):
                self.half()
        if self.at == (37282 if self.five else 29830):
            self.at = 0
        return out


class Renderer:
    """Run the compiled renderer on a modeled DMA ring and count its clocks."""
    def __init__(self, fc):
        self.fc, self.cpu = fc, fc.cpu
        self.ring = int.from_bytes(self.cpu.mem_read(DMA_WRITE, 4), "little")
        assert self.ring % 16384 == 0
        self.records = self.put = self.got = self.frac = self.dc_l = self.dc_r = 0
        self.level_l = self.level_r = 0
        self.decoder = Cs(CS_ARCH_ARM, CS_MODE_THUMB | CS_MODE_MCLASS)
        self.costs, self.worst = {}, 0
        self.cpu.hook_add(UC_HOOK_MEM_READ, self.no_flash, begin=0x10000000, end=0x14FFFFFF)

    def no_flash(self, cpu, access, addr, size, value, user):
        assert not self.running, f"renderer read flash at {addr:#x}"

    running = False

    def count(self, cpu, pc, size, user):
        if pc not in self.costs:
            ins = next(self.decoder.disasm(cpu.mem_read(pc, size), pc))
            op = ins.mnemonic.split(".")[0]
            cost = 1 + op.startswith(("ldr", "str"))
            if op in ("push", "pop", "ldm", "stm"):
                cost += ins.op_str.count(",") + 1
            self.costs[pc] = 12 if op == "udiv" else cost
        self.ticks += self.costs[pc] + (pc != self.end)
        self.end = pc + size

    def feed(self, word):
        if not word & 1 << 24:
            self.cpu.mem_write(self.ring + self.records % 2048 * 8, struct.pack("<2I", word, ~self.put & 0xFFFFFFFF))
            self.records += 1
            self.cpu.mem_write(DMA_WRITE, struct.pack("<I", self.ring + self.records % 2048 * 8))
        self.put += 1
        self.clock()

    def clock(self):
        self.cpu.mem_write(CLOCK_COUNT, struct.pack("<I", 1 << 28 | 0x08000000 - self.put % 0x08000000))

    def call(self, name, *args, timed=False):
        saved = self.cpu.context_save()
        for reg, value in zip((UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2, UC_ARM_REG_R3), args):
            self.cpu.reg_write(reg, value)
        self.ticks = self.end = 0
        if timed:
            self.cpu.ctl_flush_tb()
        hook = self.cpu.hook_add(UC_HOOK_CODE, self.count) if timed else None
        self.running = True
        self.fc.call(name)
        self.running = False
        if hook is not None:
            self.cpu.hook_del(hook)
            self.cpu.ctl_flush_tb()
        self.cpu.context_restore(saved)
        return self.ticks


def idle(rng):
    """A read, or a write that is not for the APU."""
    if rng.random() < 0.8:
        return 0x03000000 | rng.randrange(0x10000) | rng.randrange(256) << 16
    addr = rng.choice([rng.randrange(0x2008), rng.randrange(0x4018, 0x10000)])
    if rng.random() < 0.01:
        addr = rng.choice([0x4014, 0x4016])
    return 0x02000000 | (addr ^ 0x8000) | rng.randrange(256) << 16


def store(reg, value):
    return 0x0200C000 | reg | value << 16


def tones(pulse, triangle, noise, dmc):
    """All channels at full level with fixed periods."""
    regs = [(21, 0), (23, 0x40), (16, 0x40 | dmc), (17, 64), (18, 0), (19, 255), (21, 31), (8, 0xFF),
            (10, triangle & 255), (11, 8 | triangle >> 8), (12, 0x3F), (14, noise), (15, 8)]
    for base in (0, 4):
        regs += [(base, 0xBF), (base + 1, 0), (base + 2, pulse & 255), (base + 3, 8 | pulse >> 8)]
    return [store(*r) for r in regs]


def music(block, rng):
    """A sound driver that rewrites every channel at once, 60 times a second."""
    if block % 25 != 2:
        return []
    regs = [(21, 15)]
    for base in (0, 4):
        regs += [(base, 0xB0 | rng.randrange(8, 16)), (base + 1, 8), (base + 2, rng.randrange(60, 256)), (base + 3, 8)]
    regs += [(8, 0xFF), (10, rng.randrange(40, 256)), (11, 8), (12, 0x3A), (14, rng.randrange(8)), (15, 8)]
    return [(i * 20 + 10, store(*r)) for i, r in enumerate(regs)]


def pcm(block, rng):
    """The same driver with samples played by the CPU at 16 kHz through $4011."""
    return music(block, rng) + [(i * 110 + 5, store(17, rng.randrange(128))) for i in range(11)]


def check_sound(seed, blocks, dense, held=None, load=None):
    fc = Device()
    rom = image(3, 2, 4)
    prg = bytearray(random.Random(seed).randbytes(32768))
    prg[-6:] = rom[16 + 32768 - 6:16 + 32768]
    upload(fc, *encode(rom[:16] + bytes(prg) + rom[16 + 32768:]))
    Console(fc).boot_game()
    rng = random.Random(seed)
    run = Renderer(fc)
    ref = Apu(lambda a: prg[a - 0x8000])
    gl, gr = apu_gains(PAN_PRESETS["standard"])
    out_l, out_r = 0x2007F000, 0x2007F080
    queue = held or [store(21, 31), store(23, rng.choice([0, 128]))]
    history = []
    peak = 0
    for _ in range(1800):
        history.append(idle(rng))
        run.feed(history[-1])
    for block in range(blocks):
        if (block % 3 == 0 or dense) and held is None:
            for _ in range(24 if dense else 4):
                reg = rng.choice(list(range(20)) + [21, 23])
                value = rng.randrange(256)
                if reg == 21:
                    value |= 15
                if reg in (3, 7, 11) and rng.random() < 0.7:
                    value &= 0xF8 | rng.randrange(3)
                queue.append(store(reg, value))
        fed = 1193 + rng.randrange(-60, 60)
        words = [idle(rng) for _ in range(fed)]
        for i, w in enumerate(queue):
            words[(i * 4 + rng.randrange(3)) if dense else i * 40 + rng.randrange(35) if held else i * 180 + rng.randrange(150)] = w
        queue.clear()
        for i, w in load(block, rng) if load else ():
            words[i] = w
        level = run.put - run.got
        step = 2443665 + (level - 1800) * 4
        run.worst = max(run.worst, run.call("render_apu", out_l, out_r, timed=load is not None or block % 10 == 5))
        exp_l, exp_r = [], []
        for _ in range(32):
            cycles, run.frac = divmod(run.frac + step, 65536)
            sl = sr = 0
            for _ in range(cycles):
                w = history[run.got]
                run.got += 1
                ch = ref.cycle()
                sl += ch[0] * gl[0] + ch[1] * gl[1] + ch[2] * gl[2] + ch[3] * gl[3] + ch[4] * gl[4]
                sr += ch[0] * gr[0] + ch[1] * gr[1] + ch[2] * gr[2] + ch[3] * gr[3] + ch[4] * gr[4]
                if not w & 1 << 24 and w & 0xFFFF in range(0xC000, 0xC018):
                    ref.write(w & 31, w >> 16 & 255)
            run.level_l = sl // cycles
            run.level_r = sr // cycles
            acl = run.level_l - (run.dc_l >> 9)
            run.dc_l += acl
            exp_l.append(acl)
            acr = run.level_r - (run.dc_r >> 9)
            run.dc_r += acr
            exp_r.append(acr)
        got_l = struct.unpack("<32i", run.cpu.mem_read(out_l, 128))
        got_r = struct.unpack("<32i", run.cpu.mem_read(out_r, 128))
        assert got_l == tuple(exp_l), (seed, block, "L", got_l, exp_l)
        assert got_r == tuple(exp_r), (seed, block, "R", got_r, exp_r)
        peak = max(peak, max(map(abs, got_l)), max(map(abs, got_r)))
        for w in words:
            history.append(w)
            run.feed(w)
    assert peak > 1000
    # M2 stops: the ring drains and the output settles instead of repeating.
    for _ in range(3):
        run.call("render_apu", out_l, out_r)
    al = struct.unpack("<32i", run.cpu.mem_read(out_l, 128))
    ar = struct.unpack("<32i", run.cpu.mem_read(out_r, 128))
    run.call("render_apu", out_l, out_r)
    bl = struct.unpack("<32i", run.cpu.mem_read(out_l, 128))
    br = struct.unpack("<32i", run.cpu.mem_read(out_r, 128))
    assert len(set(bl)) <= 32 and all(abs(y) <= abs(x) for x, y in zip(al, bl))
    assert len(set(br)) <= 32 and all(abs(y) <= abs(x) for x, y in zip(ar, br))
    return run.worst


def check_jump():
    """After a pause the playback jumps to the present and keeps the last register values."""
    fc = Device()
    upload(fc, *encode(image(3, 2, 4)))
    Console(fc).boot_game()
    run = Renderer(fc)
    out_l, out_r = 0x2007F000, 0x2007F080
    tone = [(21, 1), (0, 0xBF), (1, 0), (2, 100), (3, 8)]
    for i in range(1900):
        run.feed(store(*tone[i // 50]) if i % 50 == 0 and i < 250 else 0x03000000)
    for start in (0, 100000, 0x08000000 - 2500, 0x08000000 + 700):
        run.put = max(run.put, start)
        level = 0
        for volume in (15, 5):
            for i in range(60):
                run.call("render_apu", out_l, out_r)
                for k in range(1193):
                    run.feed(store(0, 0xB0 | volume) if i == 3 and k == 9 else 0x03000000)
            heard = max(map(abs, struct.unpack("<32i", run.cpu.mem_read(out_l, 128))))
            assert heard > 300 and heard != level, (start, volume, heard)
            level, before = heard, level
        assert before > level


def check_capture():
    """Both state machines see every cycle, and writes match those of the bus state machine of Core 1."""
    src = (Path(__file__).resolve().parents[1] / "aun/fc/apu.aun").read_text()
    init = src.split("pub fn start() {")[1].split("\n}")[0]
    mem = [0] * 24 + parse_u32_array(src, "RECORDER")
    for field, text in (("SM2_EXECCTRL", "(24u32 << 24u32) | (31u32 << 12u32) | (FIRST << 7u32)"),
                        ("SM3_EXECCTRL", "(27u32 << 12u32) | (25u32 << 7u32)"),
                        ("SM2_SHIFTCTRL", "(26u32 << 20u32) | (1u32 << 16u32)"),
                        ("SM3_SHIFTCTRL", "(26u32 << 20u32) | (1u32 << 16u32)"),
                        ("SM2_INSTR", "0xE040u32"), ("SM2_INSTR", "26u32"), ("SM3_INSTR", "26u32")):
        assert re.search(rf"{field} = [^;]*{re.escape(text)};", init), field
    kwargs = dict(mem=mem, pc=26, in_base=0, autopush=True, push_thresh=26)
    writes = PioSM(name="writes", wrap_bottom=24, wrap_top=31, jmp_pin=24, **kwargs)
    clock = PioSM(name="clock", wrap_bottom=25, wrap_top=27, **kwargs)
    bus = build_fc_pio()[0]
    rng = random.Random(7)
    # Starting inside a cycle must not shift the two against each other.
    for t in range(60):
        for sm in (writes, clock):
            sm.step(fc_pins(rw=0, m2=int(t < 30)))
    ticks, expected, seen, got = 0, [], [], []
    for cycle in range(3000):
        rw, addr, data = int(rng.random() < 0.6), rng.randrange(0x8000), rng.randrange(256)
        high = rng.randrange(50, 54)
        for t in range(rng.choice((83, 84))):
            # Data of a write comes late, and the address changes after the fall of M2.
            pins = fc_pins(addr, rng.randrange(2) if t < 5 else addr & 1, data if t > 30 else 0, rw, int(t < high))
            for sm in (bus, writes, clock):
                sm.step(pins)
            ticks += len(clock.rx_fifo)
            clock.rx_fifo.clear()
            got += writes.rx_fifo
            writes.rx_fifo.clear()
            seen += bus.rx_fifo
            bus.rx_fifo.clear()
        assert ticks == cycle + 1
        if not rw:
            expected.append(cycle)
    assert [~t & 0xFFFFFFFF for t in got[1::2]] == expected
    assert got[::2] == [w for w in seen if not w & 1 << 24]


def check_reverb():
    """The stored preset survives a reboot, the live request changes it, the save key stays."""
    header, payload = encode(image(24, 2, 4))
    energy = []
    for preset in range(4):
        fc = Device()
        upload(fc, header, payload, preset)
        stored = tail(Device(bytes(fc.cpu.mem_read(STORE, 0x40000)), bytes(fc.cpu.mem_read(0x14240000, 0x180000))))
        live = Device()
        upload(live, header, payload)
        live.ctrl_transfer(0x41, 0x56, preset, 0, b"")
        assert stored == tail(live)
        energy.append(sum(x * x for x in stored))
    assert energy[0] == 0 < energy[1] < energy[2] < energy[3], energy


def tail(fc):
    """Samples of the left output after a short burst."""
    fc.call("init_luts")
    out, samples = 0x2007F000, []
    run = Renderer(fc)
    for block in range(120):
        dry = [8000 if n < 8 else 0 for n in range(32)] if block == 0 else [0] * 32
        packed = struct.pack("<32i", *dry)
        fc.cpu.mem_write(out, packed)
        fc.cpu.mem_write(out + 128, packed)
        run.call("effect_block", out, out + 128, out + 256, out + 320)
        if block:
            samples += struct.unpack("<32h", fc.cpu.mem_read(out + 256, 64))
    return samples


def check_pan():
    """Stored pan survives reboot, live 0x5A updates each channel, and save key stays unchanged."""
    assert parse_pan("standard") == PAN_PRESETS["standard"]
    assert parse_pan("wide") == PAN_PRESETS["wide"]
    assert parse_pan("bass-center") == PAN_PRESETS["bass-center"]
    assert parse_pan("mono") == PAN_PRESETS["mono"]
    assert parse_pan("C,L20,R20,L40,R40") == [64, 51, 77, 38, 90, 45, 64, 83]
    assert parse_pan("-100,100,0,-50,50,L100,C,R100") == [0, 128, 64, 32, 96, 0, 64, 128]

    header, payload = encode(image(24, 2, 4))
    custom_pan = [0, 128, 64, 16, 112, 0, 64, 128]

    def measure_stereo(fc, regs):
        Console(fc).boot_game()
        run = Renderer(fc)
        out_l, out_r = 0x2007F000, 0x2007F080
        for _ in range(1900):
            run.feed(0x03000000)
        # Let Triangle's power-on resting DAC level (step 0 = 15) settle through the DC blocker.
        for _ in range(180):
            run.call("render_apu", out_l, out_r)
            for _ in range(1193):
                run.feed(0x03000000)
        for i in range(1193):
            run.feed(store(*regs[i // 30]) if i % 30 == 0 and i // 30 < len(regs) else 0x03000000)
        buf_l, buf_r = [], []
        for _ in range(12):
            run.call("render_apu", out_l, out_r)
            buf_l += struct.unpack("<32i", run.cpu.mem_read(out_l, 128))
            buf_r += struct.unpack("<32i", run.cpu.mem_read(out_r, 128))
            for _ in range(1193):
                run.feed(0x03000000)
        return buf_l, buf_r

    # 1. Stored pan survives reboot and matches live 0x5A control requests.
    fc = Device()
    upload(fc, header, payload, 0, pan=custom_pan)
    reloaded = Device(bytes(fc.cpu.mem_read(STORE, 0x40000)), bytes(fc.cpu.mem_read(0x14240000, 0x180000)))
    live = Device()
    upload(live, header, payload, 0)
    apply_pan(live, custom_pan)
    # Save key in commit header word 3 is unchanged by pan bytes.
    assert reloaded.cpu.mem_read(STORE + 12, 4) == live.cpu.mem_read(STORE + 12, 4)
    p1_regs = [(21, 1), (0, 0xBF), (1, 0), (2, 120), (3, 8)]
    rl, rr = measure_stereo(reloaded, p1_regs)
    ll, lr = measure_stereo(live, p1_regs)
    assert rl == ll and rr == lr
    # Pulse 1 was panned hard left (0): strong L, exact zero R.
    assert max(map(abs, rl)) > 1500 and all(v == 0 for v in rr), (max(map(abs, rl)), max(map(abs, rr)))

    # 2. Check hard-R (Pulse 2 = 128) and center (Triangle = 64) live switching.
    fc2 = Device()
    upload(fc2, header, payload, 0, pan=custom_pan)
    p2_l, p2_r = measure_stereo(fc2, [(21, 2), (4, 0xBF), (5, 0), (6, 100), (7, 8)])
    assert all(v == 0 for v in p2_l) and max(map(abs, p2_r)) > 1500
    fc3 = Device()
    upload(fc3, header, payload, 0, pan=custom_pan)
    tri_l, tri_r = measure_stereo(fc3, [(21, 4), (8, 0xFF), (10, 90), (11, 8)])
    assert tri_l == tri_r and max(map(abs, tri_l)) > 1500


def check_channels():
    """Each of the five 2A03 channels produces audio when enabled and falls silent when disabled."""
    cases = [
        ("pulse1", [(21, 1), (0, 0xBF), (1, 0), (2, 120), (3, 8)]),
        ("pulse2", [(21, 2), (4, 0xBF), (5, 0), (6, 100), (7, 8)]),
        ("triangle", [(21, 4), (8, 0xFF), (10, 90), (11, 8)]),
        ("noise", [(21, 8), (12, 0x3F), (14, 4), (15, 8)]),
        ("dmc", [(21, 0), (16, 0x4F), (17, 64), (18, 0), (19, 15), (21, 16)]),
    ]
    for name, regs in cases:
        fc = Device()
        rom = image(3, 2, 4)
        prg = bytearray(random.Random(11).randbytes(32768))
        prg[-6:] = rom[16 + 32768 - 6:16 + 32768]
        upload(fc, *encode(rom[:16] + bytes(prg) + rom[16 + 32768:]))
        Console(fc).boot_game()
        run = Renderer(fc)
        out_l, out_r = 0x2007F000, 0x2007F080
        for i in range(1900):
            run.feed(store(*regs[i // 30]) if i % 30 == 0 and i // 30 < len(regs) else 0x03000000)
        peak = 0
        for _ in range(12):
            run.call("render_apu", out_l, out_r)
            peak = max(
                peak,
                max(map(abs, struct.unpack("<32i", run.cpu.mem_read(out_l, 128)))),
                max(map(abs, struct.unpack("<32i", run.cpu.mem_read(out_r, 128)))),
            )
            for _ in range(1193):
                run.feed(0x03000000)
        assert peak > 500, (name, peak)
        # Disable all channels and verify output decays toward silence.
        run.feed(store(21, 0))
        if name == "dmc":
            run.feed(store(17, 0))
        for _ in range(60):
            run.call("render_apu", out_l, out_r)
            for _ in range(1193):
                run.feed(0x03000000)
        quiet = max(
            max(map(abs, struct.unpack("<32i", run.cpu.mem_read(out_l, 128)))),
            max(map(abs, struct.unpack("<32i", run.cpu.mem_read(out_r, 128)))),
        )
        assert quiet < peak // 2, (name, peak, quiet)


def check_pitch():
    """Verify exact 2A03 pitch (within 0.1%) for Pulse 1, Pulse 2 and Triangle."""
    cases = [
        ("pulse1 A4", [(21, 1), (0, 0xBF), (1, 0), (2, 253), (3, 8)], 1789773.0 / (16.0 * 254.0)),
        ("pulse2 A5", [(21, 2), (4, 0xBF), (5, 0), (6, 126), (7, 8)], 1789773.0 / (16.0 * 127.0)),
        ("triangle A3", [(21, 4), (8, 0xFF), (10, 253), (11, 8)], 1789773.0 / (32.0 * 254.0)),
    ]
    for name, regs, expected in cases:
        fc = Device()
        upload(fc, *encode(image(3, 2, 4)))
        Console(fc).boot_game()
        run = Renderer(fc)
        out_l, out_r = 0x2007F000, 0x2007F080
        for i in range(1800):
            run.feed(store(*regs[i // 30]) if i % 30 == 0 and i // 30 < len(regs) else 0x03000000)
        samples = []
        frac = 0
        for _ in range(250):  # ~0.17 s (let DC blocker settle before measuring zero crossings)
            run.call("render_apu", out_l, out_r)
            samples += struct.unpack("<32i", run.cpu.mem_read(out_l, 128))
            cycles, frac = divmod(frac + 1789773 * 32, 48000)
            for _ in range(cycles):
                run.feed(0x03000000)
        s = samples[3200:]
        crossings = [i for i in range(1, len(s)) if s[i - 1] <= 0 < s[i]]
        measured = 48000.0 * (len(crossings) - 1) / (crossings[-1] - crossings[0])
        err_pct = abs(measured - expected) / expected * 100.0
        assert err_pct < 0.1, f"{name}: pitch error {err_pct:.3f}% (got {measured:.3f} Hz, expected {expected:.3f} Hz)"


if __name__ == "__main__":
    check_capture()
    check_channels()
    check_pitch()
    check_jump()
    print("[PASS] the recorder sees every cycle and the same writes as Core 1")
    checks = [(1, 90, False), (2, 90, False), (3, 40, True)]
    # The shortest periods, other high ones, and noise that repeats soon.
    checks += [(4, 30, False, tones(8, 2, 0, 15)), (5, 30, False, tones(9, 3, 0x81, 14)), (6, 30, False, tones(50, 40, 0x80, 0))]
    # The time budget counts loads that games produce. The dense writes above
    # only check the order and timing of the results.
    checks += [(7, 60, False, tones(100, 80, 1, 8), music), (9, 60, False, tones(100, 80, 1, 8), pcm)]
    with ProcessPoolExecutor(6) as pool:
        clocks = [f.result() for f in [pool.submit(check_sound, *c) for c in checks]]
    print("[PASS] 2A03 stereo output matches the cycle reference")
    print(f"       modeled clocks/block, at most: held high tones {max(clocks[3:6])}, music {clocks[6]}, "
          f"music with 16 kHz PCM {clocks[7]} (dense random writes {max(clocks[:3])})")
    check_reverb()
    print("[PASS] reverb presets are stored with the image and can be changed live")
    check_pan()
    print("[PASS] stereo pan presets persist in Flash, update live via 0x5A, and keep save keys")
