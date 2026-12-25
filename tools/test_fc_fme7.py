"""Exercise the compiled FME-7 loop (mapper 69) and its CPU-cycle IRQ."""
from pathlib import Path
import random

from unicorn import UC_HOOK_MEM_READ, UC_HOOK_MEM_WRITE

from test_cartridge_bus import configure_sm, parse_u32_array
from test_fc_mapper import check_bus_stream
from test_fc_upload import Device, encode, upload

FETCH = (0xFFF0, None, 7)
BOOT = [(0xE102, None, 69), (0x5024, 69, None), (0xE102, None, 69), (0x5025, 0xA5, None)]
BOOT += [(0x205, None, None)] * 7


class Model:
    def __init__(self):
        self.pages = [0, 1, 6, 7]
        self.banks = list(range(8))
        self.mirror = self.command = self.low = 0
        self.ram = {}
        self.cycles = []

    def store(self, addr, value, reads=3):
        self.cycles.append((addr, value, None))
        if addr >> 13 == 4:
            self.command = value & 15
        elif addr >> 13 == 5:
            if self.command < 8:
                self.banks[self.command] = value & 31
            elif self.command == 8:
                self.low = value
            elif self.command < 12:
                self.pages[self.command - 9] = value & 7
            elif self.command == 12:
                self.mirror = value & 3
        elif addr >> 13 == 3 and self.low >> 6 == 3:
            self.ram[addr] = value
        self.cycles += [FETCH] * reads

    def read(self, addr):
        if addr >= 0x8000:
            value = self.pages[(addr >> 13) - 4]
        elif self.low < 64 or 128 <= self.low < 192:
            value = self.low & 7
        else:
            value = self.ram.get(addr, 0) if self.low >= 192 else None
        self.cycles.append((addr, None, value))

    def command_store(self, command, value, reads=3):
        self.store(0x8000 + 0x1FF * command, 0xF0 | command)
        self.store(0xA000 + 0x1FF * command, value, reads)

    def windows(self):
        for window in (3, 4, 5, 6, 7):
            for offset in (0, 0x1FFF):
                self.read(window * 8192 + offset)
        self.cycles.append(FETCH)


def program(model):
    # Every register, then random ones, each followed by all windows.
    rng = random.Random(69)
    for command in range(13):
        model.command_store(command, 0xFE - command)
        model.windows()
    for _ in range(60):
        command = rng.randrange(13)
        model.command_store(command, rng.randrange(256))
        model.store(0x6000 + rng.randrange(4) * 0xAAA, rng.randrange(256), 1)
        model.windows()
    for low in (0xC0, 0x40, 0x80, 0x05, 0xC3):
        model.command_store(8, low)
        model.store(0x6000, low, 1)
        model.windows()
    # Code that runs in one window may bank another one and use it at once.
    model.command_store(9, 5, 0)
    model.read(0x8000)
    model.command_store(8, 0x02, 0)
    model.read(0x7FFF)
    # Read-modify-write stores write twice without a read between them.
    for command, value in ((10, 3), (3, 9), (12, 2), (8, 0xC0), (13, 0x81), (14, 7), (15, 1)):
        model.store(0x9FFF, command)
        model.store(0xBFFF, value, 0)
        model.store(0xBFFF, value + 1, 3)
        model.windows()
    for addr in (0xC000, 0xDFFF, 0xE000, 0xFFFF):
        model.store(addr, 0xFF)
        model.windows()


def check_banks(fc):
    model = Model()
    model.cycles = list(BOOT)
    model.cycles += [(0xFFFC, None, 7), (0xFFFD, None, 7), FETCH]
    program(model)
    check_bus_stream(fc, 69, model.cycles, len(BOOT))
    fc.check(model.banks, model.mirror)
    model.cycles.clear()
    # Same again at any speed, checking the CHR map after every command.
    rng = random.Random(5)
    for _ in range(200):
        model.command_store(rng.randrange(13), rng.randrange(256), 4)
        for addr, value, expected in model.cycles:
            assert fc.cycle(addr, value) == expected
        model.cycles.clear()
        fc.check(model.banks, model.mirror)


class Irq:
    """The PIO program behind the compiled register writes."""

    def __init__(self, fc):
        root = Path(__file__).resolve().parents[1]
        src = (root / "aun/fc/fme7.aun").read_text()
        source = src.split("pub fn start() {")[1].split("\n}")[0]
        source += "SM1_CLKDIV = 0x10000u32; SM1_SHIFTCTRL = 0u32; SM1_PINCTRL = (1u32 << 20u32) | 26u32;"
        self.fc = fc
        self.sm = configure_sm(source, parse_u32_array(src, "COUNTER") + [0] * 26, 1, "FME7", "")
        self.enabled = 0
        self.pushed = []
        fc.cpu.hook_add(UC_HOOK_MEM_WRITE, self.write, begin=0x50400000, end=0x504000FF)
        fc.cpu.hook_add(UC_HOOK_MEM_READ, self.pop, begin=0x50400024, end=0x50400024)

    def write(self, cpu, access, addr, size, value, user):
        reg = addr - 0x50400000
        if reg == 0:
            self.enabled = value >> 1 & 1
        elif reg == 0x14:
            self.sm.tx_fifo.append(value)
        elif reg == 0xF0:
            if value == 0x8000:
                self.pushed.append(self.sm.isr)
            else:
                self.sm.exec_forced(value)

    def pop(self, cpu, access, addr, size, value, user):
        cpu.mem_write(addr, self.pushed.pop(0).to_bytes(4, "little"))

    def cycle(self, addr=0xFFF0, value=None):
        """One CPU cycle. M2 rises, Core 1 acts late in the high phase."""
        for t in range(84):
            if t == 40:
                self.fc.cycle(addr, value)
            if self.enabled:
                self.sm.step(1 << 25 if t < 52 else 0)
        assert not self.sm.out_pins and not self.sm.tx_fifo
        return self.sm.out_pindirs


def restart(fc):
    fc.call("rearm_game")
    fc.cycle(0)
    assert fc.cycle(0xFFFC) == 0 and fc.cycle(0xFFFD) == 0xE0
    fc.cycle(0x5024, fc.cycle(0xE102))
    fc.cycle(0x5025, 0xA5)


def check_irq(fc):
    irq = Irq(fc)
    mux = []
    pad = 0x40028000 + (26 * 2 + 1) * 4
    fc.cpu.hook_add(UC_HOOK_MEM_WRITE, lambda c, a, addr, size, v, u: mux.append(v), begin=pad, end=pad)
    restart(fc)
    assert mux == [6, 8] and not irq.enabled and not irq.sm.out_pindirs
    count, control, line = 0xFFFF, 0, 0
    command = lag = 0

    def step(addr=0xFFF0, value=None):
        nonlocal count, control, line, command, lag
        if control & 128:
            count = (count - 1) & 0xFFFF
            if count == 0xFFFF and control & 1:
                line = 1
        if value is not None and addr >> 13 == 4:
            command = value & 15
        elif value is not None and addr >> 13 == 5:
            if command == 13:
                control, line = value, 0
            elif command == 14:
                count = count & 0xFF00 | value
            elif command == 15:
                count = count & 0xFF | value << 8
        result = irq.cycle(addr, value)
        assert result == line, (result, line, count, control)
        lag = 3 if value is not None else max(0, lag - 1)
        if not lag:
            assert irq.sm.x == count, (irq.sm.x, count)

    def store(reg, value):
        step(0x8000, reg)
        for _ in range(3):
            step()
        step(0xA000, value)
        for _ in range(3):
            step()

    # The usual sequence: N - 1, both enable bits, acknowledge and repeat.
    for n in (1, 2, 5, 40, 300):
        store(13, 0)
        store(14, (n - 1) & 255)
        store(15, (n - 1) >> 8)
        store(13, 0x81)
        for _ in range(n + 10):
            step()
        assert line == 1
        store(13, 0)
        assert line == 0
    # The counter runs on after the IRQ and without the IRQ enable bit.
    rng = random.Random(7)
    for _ in range(300):
        reg = rng.randrange(13, 16)
        value = rng.choice((0, 1, 0x80, 0x81, 0x81)) if reg == 13 else rng.choice((0, 0, 1, rng.randrange(256)))
        if reg > 13 and control & 128:
            # A running counter that is at zero around the write is not exact.
            while count < 8 or (count - 7 & 0xFFFF) & (0xFF00 if reg == 14 else 0xFF) == 0:
                step()
        store(reg, value)
        for _ in range(rng.randrange(40)):
            step()
    store(13, 0)
    store(14, 0)
    store(15, 0)
    store(13, 0x81)
    assert line == 1
    # Core 0 releases the line even if M2 has stopped.
    mux.clear()
    fc.call("rearm_game")
    assert not irq.sm.out_pindirs and mux == [6, 8]


def test():
    fc = Device()
    rom = b"NES\x1a" + bytes([4, 4, 0x50, 0x40]) + bytes(8)
    rom += b"".join(bytes([i]) * 8192 for i in range(12))
    upload(fc, *encode(rom))
    fc.cycle(0)
    check_banks(fc)
    check_irq(fc)
    print("[PASS] FME-7 PRG, $6000 window, CHR, mirroring, IRQ counter and loader re-entry")


if __name__ == "__main__":
    test()
