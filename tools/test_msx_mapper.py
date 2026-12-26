"""Run the compiled Core 1 bus loop for every MSX mapper and compare each byte it returns with a model."""
from pathlib import Path
import random
import struct
import sys

from unicorn import UC_HOOK_MEM_READ, UC_HOOK_MEM_WRITE
from unicorn.arm_const import UC_ARM_REG_R9, UC_ARM_REG_SP

sys.path.insert(0, str(Path(__file__).parent))
from msx_upload import MAPPER_IDS
from test_msx_scc import STOP, MsxDevice, find_fn

PIO0 = 0x50200000
FSTAT, TXF1, RXF0, RXF2, RXF3 = (PIO0 + x for x in (0x04, 0x14, 0x20, 0x28, 0x2C))
EMPTY = {"r": 1 << 8, "w": 1 << 10, "reset": 1 << 11}
BANKS = 32
IDLE = 1 << 28 | 7 << 25  # /RESET, /WR, /RD and /MREQ high


class Model:
    """8 KiB pages at $4000, $6000, $8000 and $A000."""

    def __init__(self, mapper, rom):
        self.mapper, self.rom = mapper, rom
        self.reset()

    def reset(self):
        self.pages = [0, 1, 0, 1] if self.mapper == "ascii16" else [0, 1, 2, 3]
        self.scc, self.wave = False, bytearray(128)

    def write(self, addr, value):
        if not 0x4000 <= addr < 0xC000:
            return
        page = (addr - 0x4000) >> 13
        if self.mapper == "ascii8" and 0x6000 <= addr < 0x8000:
            self.pages[(addr - 0x6000) >> 11] = value % BANKS
        elif self.mapper == "ascii16" and (0x6000 <= addr < 0x6800 or 0x7000 <= addr < 0x7800):
            first = 2 if addr >= 0x7000 else 0
            self.pages[first:first + 2] = value * 2 % BANKS, (value * 2 + 1) % BANKS
        elif self.mapper == "konami4" and addr >= 0x6000:
            self.pages[page] = value % BANKS
        elif self.mapper == "scc":
            if self.scc and 0x9800 <= addr < 0xA000:
                if addr & 0xFF < 0x80:
                    self.wave[addr & 0xFF] = value
            elif addr & 0x1FFF in range(0x1000, 0x1800):
                self.pages[page] = value % BANKS
                if page == 2:
                    self.scc = value & 0x3F == 0x3F

    def read(self, addr):
        if self.scc and 0x9800 <= addr < 0xA000:
            return self.wave[addr & 0xFF] if addr & 0xFF < 0x80 else 0xFF
        return self.rom[self.pages[(addr - 0x4000) >> 13] * 8192 + (addr & 0x1FFF)]


class Core1:
    def __init__(self, mapper, rom):
        opts = MAPPER_IDS[mapper] | BANKS << 16
        meta = struct.pack("<4I", 0x314D5354, opts, 0, opts ^ 0xFFFFFFFF).ljust(0x1000, b"\xff")
        self.dev = MsxDevice(rom.ljust(0x200000, b"\xff"), meta)
        self.queue, self.out = [], []
        cpu = self.dev.cpu
        cpu.hook_add(UC_HOOK_MEM_READ, self._read, begin=PIO0, end=PIO0 + 0x2F)
        cpu.hook_add(UC_HOOK_MEM_WRITE, lambda c, a, addr, size, value, u: self.out.append(value), begin=TXF1, end=TXF1)
        cpu.reg_write(UC_ARM_REG_R9, 0x20081000)
        cpu.reg_write(UC_ARM_REG_SP, 0x20081FF8)

    def _read(self, cpu, access, addr, size, value, user):
        if addr == FSTAT:
            if not self.queue:
                cpu.emu_stop()
            visible = self.queue[0][0] if self.queue else None
            cpu.mem_write(FSTAT, struct.pack("<I", sum(bit for kind, bit in EMPTY.items() if kind != visible)))
        elif addr in (RXF0, RXF2, RXF3):
            kind, word = self.queue.pop(0)
            assert addr == {"r": RXF0, "w": RXF2, "reset": RXF3}[kind]
            cpu.mem_write(addr, struct.pack("<I", word))

    def run(self, events):
        """Restart the loop with these bus cycles, each visible only after the one before it."""
        self.queue, self.out = list(events), []
        self.dev.cpu.emu_start(find_fn("core1_msx_bus_loop") | 1, STOP, count=20_000_000)
        assert not self.queue
        return self.out


def read_cycle(addr):
    return "r", (IDLE ^ 1 << 26 ^ 1 << 25) | addr


def write_cycle(addr, value):
    return "w", (IDLE ^ 1 << 27 ^ 1 << 25) | value << 16 | addr


rng = random.Random(1)
image = rng.randbytes(BANKS * 8192)
for mapper in MAPPER_IDS:
    model, core = Model(mapper, image), Core1(mapper, image)
    registers = {"ascii8": [0x6000, 0x6800, 0x7000, 0x7800], "ascii16": [0x6000, 0x6800, 0x7000, 0x7800],
                 "konami4": [0x4000, 0x6000, 0x8000, 0xA000], "scc": [0x5000, 0x7000, 0x9000, 0xB000]}[mapper]
    events, expected = [], []
    for step in range(6000):
        roll = rng.random()
        if roll < 0.002:
            events.append(("reset", 0))
            model.reset()
        elif roll < 0.35:
            addr, value = rng.choice(registers) + rng.choice([0, rng.randrange(0x800)]), rng.randrange(256)
            if mapper == "scc" and roll < 0.2:
                addr, value = (0x9000, 0x3F) if roll < 0.05 else (0x9800 + rng.randrange(0x800), value)
            elif roll < 0.03:
                addr = rng.randrange(0x10000)
            if mapper == "ascii8" and 0x5000 <= addr < 0x6000:
                continue  # the extended I/O has its own tests
            events.append(write_cycle(addr, value))
            model.write(addr, value)
        else:
            addr = rng.choice([rng.randrange(0x4000, 0xC000), 0x9800 + rng.randrange(0x800)])
            events.append(read_cycle(addr))
            expected.append(model.read(addr))
    got = core.run(events)
    assert len(got) == len(expected), (mapper, len(got), len(expected))
    wrong = [i for i, (a, b) in enumerate(zip(got, expected)) if a != b]
    assert not wrong, (mapper, wrong[:5], len(wrong))
    print(f"[PASS] MSX {mapper}: {len(expected)} reads over {len(events)} bus cycles match the model")
