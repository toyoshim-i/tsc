"""Keep the console RAM of a game without a battery. The compiled firmware, the
loader and RESTORE run against a 6502 and modeled Flash."""
from concurrent.futures import ProcessPoolExecutor
import random

from py65.devices.mpu6502 import MPU
from unicorn import UC_HOOK_MEM_WRITE

from fc_upload import backup, change_save, encode, saves, upload
from test_fc_journal import Memory, flash, reboot
from test_fc_mapper import check_bus_stream
from test_fc_upload import Device

KEEP = 131
START = 0x8000


def rom(code, mapper=3, fill=0xEA):
    prg = bytearray(code.ljust(32768, bytes([fill])))
    prg[0x7FFA:] = bytes([0, 0x80] * 3)
    return b"NES\x1a" + bytes([2, 4 if mapper else 1, mapper << 4 | 1]) + bytes(9) + bytes(prg) + \
        b"".join(bytes([i + 1]) * 8192 for i in range(4 if mapper else 1))


# A warm start keeps the counter at $0300. A cold one, without the signature
# in $07F0, clears the RAM. Then count once and stop.
CLEAR = bytes.fromhex("9500 9d0001 9d0002 9d0003 9d0004 9d0005 9d0006 9d0007 e8")  # sta $00,x ..., inx
COLD = bytes.fromhex("a200 8a") + CLEAR + bytes([0xD0, 254 - len(CLEAR)])  # ldx #0, txa, CLEAR, bne
COLD += bytes.fromhex("a95a 8df007 a9a5 8df107")
GAME = bytes.fromhex("78 a2ff 9a"                          # sei, ldx #$ff, txs
                     "adf007 c95a d007"                    # lda $07f0, cmp #$5a, bne cold
                     "adf107 c9a5 f0") + bytes([len(COLD)])  # lda $07f1, cmp #$a5, beq warm
GAME += COLD + bytes.fromhex("ee0003 a901 8d0080")         # warm: inc $0300, CHR bank 1
GAME += b"\x4c" + (START + len(GAME)).to_bytes(2, "little")  # jmp *


class Console:
    """A 6502 whose every access goes over the cartridge bus."""

    def __init__(self, fc, ram=None, select=False):
        self.fc, self.select = fc, select
        self.ram = bytearray(ram or random.Random(9).randbytes(2048))  # power-on noise
        self.pad = 0

    def __getitem__(self, a):
        if not isinstance(a, int):
            return [self[i] for i in range(*a.indices(65536))]
        value = self.fc.cycle(a)
        if a < 0x2000:
            assert value is None
            return self.ram[a & 2047]
        if a == 0x2002:
            return 128
        if a == 0x4016:
            self.pad += 1
            return 0x40 | (self.select and self.pad == 3)
        if a < 0x6000:
            return 0
        assert value is not None, hex(a)
        return value

    def __setitem__(self, a, value):
        assert self.fc.cycle(a, value) is None
        if a < 0x2000:
            self.ram[a & 2047] = value
        if a == 0x4016:
            self.pad = 0
        if a == 0x5027:
            self.fc.call("stage_chr")

    def run(self, reset=None):
        # test_fc_upload.py covers the first part of the loader. Start at its
        # `launch`, where the CHR data is in place.
        self.fc.cycle(0)
        code = bytes(self.fc.cycle(0xE000 + i) for i in range(178))
        for reg, value in ((0x5020, 0), (0x5021, self.fc.cycle(0xE101)), (0x5024, self.fc.cycle(0xE102))):
            self[reg] = value
            self.fc.cycle(0xE000)
        cpu = MPU(memory=self, pc=0xE000 + code.index(bytes.fromhex("a209bd9ee0")))
        cpu.sp = 0xFF
        for _ in range(400000):
            old = cpu.pc
            if reset and old == START:
                reset(self)
                reset = None
            cpu.step()
            if cpu.pc == old and cpu.pc >= 0x8000 and cpu.pc < 0xE000:
                return self
        raise AssertionError(hex(cpu.pc))


def live(fc):
    """The copy that follows the game."""
    stores = []
    hook = fc.cpu.hook_add(UC_HOOK_MEM_WRITE, lambda c, t, a, n, v, u: stores.append(a) if n == 1 else None,
                           begin=0x20000000, end=0x2007FFFF)
    copy = Memory(fc, 0, 2048)
    before = bytes(fc.cpu.mem_read(0x20000000, 0x80000))
    fc.cycle(0x0555, 0x77)
    fc.cycle(0x8000)
    fc.cpu.hook_del(hook)
    assert len(stores) == 1, stores
    copy.address = stores[0] - 0x555
    copy.write(0x555, before[stores[0] - 0x20000000:][:1])
    return copy


def check_game(mapper):
    fc = Device()
    header, image = encode(rom(GAME, mapper), keep_ram=True)
    assert header != encode(rom(GAME, mapper))[0]
    upload(fc, header, image)
    # First start: zeros, not power-on noise.
    seen = []
    a = Console(fc).run(lambda c: seen.append(bytes(c.ram)))
    assert seen == [bytes(2048)] and a.ram[0x300] == 1
    assert mapper != 3 or fc.cpu.mem_read(0x50300128, 2) != b"\0\0"
    copy = live(fc)
    assert copy.read() == a.ram, "the copy follows every store"
    copy.settle()
    # The console goes off without USB, comes back with other noise.
    for turn in range(2, 5):
        fc = reboot(fc)
        want = bytes(a.ram)
        seen = []
        a = Console(fc, random.Random(turn).randbytes(2048)).run(lambda c: seen.append(bytes(c.ram)))
        assert seen == [want], "all 2 KiB are back before the game starts"
        assert a.ram[0x300] == turn, "a warm start"
        copy = live(fc)
        assert copy.read() == a.ram
        copy.settle()
    # RESET, before anything new reaches Flash.
    Console(fc, a.ram)
    fc.cycle(0x0123, 0x45)
    fc.cycle(0x8000)
    a.ram[0x123] = 0x45
    want = bytes(a.ram)
    fc.call("power_down")
    seen = []
    a = Console(fc, a.ram).run(lambda c: seen.append(bytes(c.ram)))
    assert seen == [want] and a.ram[0x300] == 5
    # SELECT starts over, and that is what the next start finds.
    fc.call("power_down")
    seen = []
    a = Console(fc, select=True).run(lambda c: seen.append(bytes(c.ram)))
    assert seen == [bytes(2048)] and a.ram[0x300] == 1
    live(fc).settle()
    fc = reboot(fc)
    assert Console(fc).run().ram[0x300] == 2
    # The saves can be managed like any other.
    fc.call("power_down")
    (key, _), = saves(fc).items()
    archive = backup(fc, key)
    assert archive[16 + 0x300] == 2 and len(archive) == 8208
    change_save(fc, key, None)
    assert Console(fc).run().ram[0x300] == 1
    change_save(fc, key, archive)
    assert Console(fc).run().ram[0x300] == 3
    # Without the option nothing is kept, on the same firmware.
    upload(fc, *encode(rom(GAME, mapper)))
    noise = random.Random(8).randbytes(2048)
    seen = []
    Console(fc, noise).run(lambda c: seen.append(bytes(c.ram)))
    # The loader itself uses $00, $01, the stack and $0200.
    assert seen[0][0x20A:] == noise[0x20A:]
    assert fc.cycle(0x6000) is None


def check_freeze():
    """A sweep saves one moment, whatever the game changes meanwhile."""
    fc = Device()
    upload(fc, *encode(rom(GAME), keep_ram=True))
    Console(fc).run()
    copy = live(fc)
    copy.settle()

    def programmed():
        return sum(code == 2 for code, _ in fc.nor.commands)

    def found():
        seen = []
        Console(reboot(fc)).run(lambda c: seen.append(bytes(c.ram)))
        return seen[0]
    copy.write(0, bytes([1]) * 2048)
    count = programmed()
    while programmed() < count + 3:
        copy.step()
    copy.write(0, bytes([2]) * 2048)  # three of eight pages are written
    while programmed() < count + 9:
        copy.step()
    assert found() == bytes([1]) * 2048
    copy.settle()
    assert found() == bytes([2]) * 2048


def check_timing():
    fc = Device()
    upload(fc, *encode(rom(b"", fill=0x55), keep_ram=True))
    fc.cycle(0)
    stub = [fc.cycle(0xE110 + i) for i in range(106)]
    cycles = [(0xE102, None, KEEP), (0x5024, KEEP, None), (0xE102, None, KEEP), (0x5025, 0xA5, None)]
    cycles += [(a, None, None) for a in (0x205, 0x206, 0x206, 0x207, 0x207, 0x208, 0x209)]
    start = len(cycles)
    # LDA $6800,X and STA $0000,X from the loader slot, as fast as they come.
    for i in range(21, 69, 6):
        cycles += [(0x6110 + i + n, None, stub[i + n]) for n in range(3)] + [(0x6800, None, 0)]
        cycles += [(0x6113 + i + n, None, stub[i + 3 + n]) for n in range(3)] + [(0x0000, None, None), (0x0000, 0, None)]
    fetch = (0x8000, None, 0x55)
    cycles += [(0xFFFC, None, 0), (0xFFFD, None, 0x80)] + [fetch] * 3
    # RMW on zero page, interrupt pushes, PPU and APU stores, CHR banks.
    for addr in (0x0000, 0x07FF, 0x1FFF, 0x2000, 0x4017, 0x6000):
        cycles += [(addr, None, None if addr < 0x6000 else 0x78), (addr, 1, None), (addr, 2, None), fetch, fetch]
    cycles += [(0x1FF - i, 0xE0, None) for i in range(3)] + [(0xFFFE, None, 0), fetch]
    cycles += [(0xFFFF, None, 0x80), (0xFFFF, 0, None), (0xFFFF, 3, None), fetch, fetch, (0x0010, 9, None), fetch, fetch]
    check_bus_stream(fc, KEEP, cycles, start)
    fc.check(list(range(24, 32)), 0)


def test():
    checks = [(check_timing,), (check_freeze,), (check_game, 0), (check_game, 3)]
    with ProcessPoolExecutor(4) as pool:
        for job in [pool.submit(*check) for check in checks]:
            job.result()
    print("[PASS] console RAM: every store, power cycles, RESET, SELECT, backup, and games without it")


if __name__ == "__main__":
    test()
