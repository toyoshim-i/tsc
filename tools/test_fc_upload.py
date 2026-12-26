"""Run the actual USB polling, slot storage and CPU loader against modeled hardware."""
import struct
from unicorn import UC_HOOK_CODE, UC_HOOK_MEM_READ, UC_HOOK_MEM_WRITE
from unicorn.arm_const import UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2, UC_ARM_REG_R3
from py65.devices.mpu6502 import MPU
from test_fc_mapper import Cartridge, STOP, TABLE, UC_ARM_REG_LR, UC_ARM_REG_SP, UC_ARM_REG_R9, UC_ARM_REG_PC
from fc_upload import encode, upload

USB = 0x50110000
RAM = 0x50100000
STORE = 0x143C0000
AREA = 0x14040000  # the native player and its songs
LOG = 0x14400000
QMI = 0x400D0000


class Nor:
    """The flash chip behind the direct mode of the QMI. Nothing may read it
    while a command runs. A command takes `delay` status reads."""

    def __init__(self, cpu):
        self.cpu = cpu
        self.delay, self.busy, self.unlocked = 2, 0, False
        self.command = None  # bytes since the chip select went low
        self.commands = []   # (code, offset) of all that changed the chip
        self.cut = None      # leaves this many commands before the power goes
        cpu.mem_map(QMI, 4096)
        cpu.hook_add(UC_HOOK_MEM_WRITE, self.on_write, begin=QMI, end=QMI + 4095)
        cpu.hook_add(UC_HOOK_MEM_READ, self.on_read, begin=QMI, end=QMI + 4095)
        self.guards = []

    def on_xip(self, cpu, *args):
        raise AssertionError(f"flash read during a command: {args}")

    def guard(self, on):
        for hook in self.guards:
            self.cpu.hook_del(hook)
        self.guards = [self.cpu.hook_add(kind, self.on_xip, begin=0x10000000, end=0x14FFFFFF)
                       for kind in (UC_HOOK_MEM_READ, UC_HOOK_CODE) if on]

    def on_read(self, cpu, access, addr, size, value, user):
        if addr == QMI:
            cpu.mem_write(addr, struct.pack("<I", 0x800))  # TX empty, a reply waits
        elif addr == QMI + 8:
            assert self.command == [5, 0]
            cpu.mem_write(addr, struct.pack("<I", int(self.busy > 0)))
            self.busy = max(0, self.busy - 1)
            if not self.busy:
                self.guard(False)

    def on_write(self, cpu, access, addr, size, value, user):
        if addr == QMI:
            if value & 4 and self.command is None:
                assert value & 1
                self.command = []
            elif not value & 4 and self.command is not None:
                command, self.command = self.command, None
                self.run(command)
        elif addr == QMI + 4:
            assert self.command is not None and bool(value & 0x100000) == (self.command != [5])
            self.command.append(value & 255)

    def run(self, data):
        code = data[0]
        if code == 5:
            return
        assert not self.busy
        if code == 6:
            assert len(data) == 1
            self.unlocked = True
            return
        offset = int.from_bytes(bytes(data[1:4]), "big")
        assert self.unlocked and 0x400000 <= offset < 0x1000000
        self.unlocked = False
        at = 0x14000000 + offset
        last = False
        if self.cut is not None:
            if self.cut == 0:
                return
            self.cut -= 1
            last = self.cut == 0  # the power goes in the middle of it
        if code == 0x20:
            assert len(data) == 4 and offset % 4096 == 0
            old = bytes(self.cpu.mem_read(at, 4096))
            self.cpu.mem_write(at, b"\xff" * 2048 + old[2048:] if last else b"\xff" * 4096)
        else:
            assert code == 2 and len(data) == 260 and offset % 256 == 0
            assert self.cpu.mem_read(at, 256) == b"\xff" * 256
            self.cpu.mem_write(at, bytes(data[4:])[:100 if last else 256])
        self.commands.append((code, offset))
        self.busy = self.delay
        self.guard(self.busy > 0)


class Device(Cartridge):
    def __init__(self, flash=None, extended=None, log=None):
        super().__init__(legacy=False)
        u = self.cpu
        for addr, size in [(0, 4096), (AREA, 0x200000), (0x14240000, 0xDC0000), (0x400E0000, 4096), (RAM, 0x11000)]:
            u.mem_map(addr, size)
        u.mem_write(STORE, flash or b"\xff" * 0x40000)
        u.mem_write(LOG, log or b"\xff" * 0xC00000)
        u.mem_write(AREA, bytes(u.mem_read(0x10040000, 0xC0000)) + b"\xff" * 0x140000)
        self.nor = Nor(u)
        if extended is not None:
            u.mem_write(0x14240000, extended)
        self.put(0x400E0810, 2)
        self.put(0x14, 0x01010000)
        u.mem_write(0x100, b"\x70\x47\x70\x47\x70\x47")  # lookup, flash_op and flush return via BX LR
        u.hook_add(UC_HOOK_CODE, self.rom, begin=0x100, end=0x104)
        self.call("boot")
        if flash is None:
            self.cycle(0x5025, 0xA5)
        self.ctrl_transfer(0, 9, 1, 0, 0)

    def call(self, name):
        self.run(self.address(name))

    def run(self, address):
        u = self.cpu
        saved = u.context_save()
        u.reg_write(UC_ARM_REG_R9, 0x20080000)
        u.reg_write(UC_ARM_REG_SP, 0x20081000)
        u.reg_write(UC_ARM_REG_LR, STOP | 1)
        u.emu_start(address | 1, STOP, count=150000000)
        assert u.reg_read(UC_ARM_REG_PC) == STOP
        u.context_restore(saved)
        self.put(USB + 0x50, 0)
        self.put(USB + 0x58, 0)

    def rom(self, cpu, pc, size, user):
        assert cpu.reg_read(UC_ARM_REG_SP) % 8 == 0
        flags, addr, n, buf = [cpu.reg_read(r) for r in (UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2, UC_ARM_REG_R3)]
        if pc == 0x100:
            assert addr == 4
            cpu.reg_write(UC_ARM_REG_R0, {0x4F46: 0x103, 0x4346: 0x105}[flags])
            return
        if pc == 0x104:  # until then the cache keeps the old contents
            cpu.mem_write(0x10040000, bytes(cpu.mem_read(AREA, 0xC0000)))
            return
        assert 0x10040000 <= addr <= 0x11000000 - n and addr % n == 0
        addr += 0x4000000
        if flags == 256:
            assert n == 4096
            cpu.mem_write(addr, b"\xff" * n)
        else:
            assert flags == 0x10100 and n == 256
            assert cpu.mem_read(addr, n) == b"\xff" * n
            cpu.mem_write(addr, bytes(cpu.mem_read(buf, n)))
        cpu.reg_write(UC_ARM_REG_R0, 0)

    def ctrl_transfer(self, kind, req, val, idx, data, timeout=0):
        n = data if isinstance(data, int) else len(data)
        self.cpu.mem_write(RAM, struct.pack("<BBHHH", kind, req, val, idx, n))
        self.put(USB + 0x50, 1 << 17)
        self.call("poll")
        reply = int.from_bytes(self.cpu.mem_read(RAM + 128, 4), "little")
        size = reply & 1023
        # Hosts ask for 255 bytes of a string and accept a short reply.
        assert reply == 0xA400 | size and (size == n or (val >> 8 == 3 and size < n))
        return bytes(self.cpu.mem_read(RAM + 256, size))

    def write(self, ep, data, timeout=0):
        assert ep == 1
        for off in range(0, len(data), 64):
            assert self.cpu.mem_read(RAM + 141, 1)[0] & 4
            self.cpu.mem_write(RAM + 384, data[off:off + 64])
            self.put(RAM + 140, 0x8040)
            self.put(USB + 0x58, 8)
            self.call("poll")
        return len(data)


def image(seed):
    prg = bytearray([seed] * 16384)
    prg[-4:-2] = b"\x34\x81"
    return b"NES\x1a" + bytes([1, 4, 0x31]) + bytes(9) + prg + b"".join(bytes([i ^ seed]) * 8192 for i in range(4))


class Console:
    """Exercise BRK, vectors, the upload loop and RAM handoff on a 6502."""
    def __init__(self, fc):
        self.fc = fc
        self.ram = bytearray(65536)
        self.chr = bytearray(fc.cycle(0xE103) * 8192)
        self.addr = 0
        self.high = True
        self.page = 0
        self.ram[0xE000:0xE105] = bytes(fc.cycle(a) for a in range(0xE000, 0xE105))
        assert self.ram[0xE100] == 2
        for a in range(0xFFFA, 0x10000):
            self.ram[a] = fc.cycle(a)
        assert self.ram[0xFFFA:] == b"\x00\xe0" * 3
        assert fc.cycle(0x9000) == 0

    def __getitem__(self, a):
        if a == 0x2002:
            self.high = True
            return 128
        return self.ram[a]

    def __setitem__(self, a, value):
        if 0x5020 <= a <= 0x5027:
            assert self.fc.cycle(a, value) is None
            self.fc.cycle(0xE000)
            self.fc.cycle(0xE001)
            if a == 0x5027:
                self.fc.call("stage_chr")
                self.ram[0xE104] = self.fc.cycle(0xE104)
                assert self.ram[0xE104] == value
            if a == 0x5026:
                v = self.fc.cycle(0x8000)
                assert v == self.fc.cycle(0x9FFF)
                self.ram[0x8000:0xA000] = bytes([v]) * 8192
            if a == 0x5020:
                self.page = value
                self.fc.check(list(range(value * 8, value * 8 + 8)), 0)
            if a == 0x5025:
                for vec in (0xFFFC, 0xFFFD):
                    self.ram[vec] = self.fc.cycle(vec)
        elif a == 0x2006:
            self.addr = value << 8 if self.high else self.addr | value
            self.high = not self.high
        elif a == 0x2007:
            assert self.addr < 8192
            self.chr[self.page * 8192 + self.addr] = value
            self.addr += 1
        else:
            self.ram[a] = value

    def boot_game(self):
        cpu = MPU(memory=self, pc=0x9000)
        for _ in range(50000 * (len(self.chr) // 8192)):
            cpu.step()
            if cpu.pc == 0x8134:
                break
        assert cpu.pc == 0x8134

    def run(self, expected):
        self.boot_game()
        assert self.chr == expected[32768:]
        assert self.fc.cycle(0x8000) == self.fc.cycle(0xC000) == expected[0]
        self.fc.cycle(0xFFFF, 3)
        self.fc.cycle(0x8000)
        self.fc.cycle(0x8001)
        self.fc.check(list(range(24, 32)), 0)


def check_loader_stream(mapper):
    from test_fc_mapper import check_bus_stream
    fc = Device()
    rom = bytearray(image(42))
    rom[6] = (mapper << 4) | 1
    upload(fc, *encode(bytes(rom)))
    cycles = []
    for page in range(4):
        # STX $5026 from RAM, NOP, RTS, STX $5020, then CHR copy.
        cycles += [(0x5026, page, None)] + [(a, None, None) for a in
                  (0x203, 0x204, 0x204, 0x205, 0x1FD, 0x1FE, 0x1FF, 0x205)]
        cycles += [(0x5020, page, None), (0xE100, None, 2), (0xE102, None, mapper)]
        for source in (0x8000, 0x9FFF):
            cycles += [(source, None, page ^ 42), (0x2007, page ^ 42, None), (0xE100, None, 2)]
    cycles += [(0x5021, 2 if mapper == 1 else 0, None), (0xE100, None, 2), (0xE102, None, mapper)]
    cycles += [(0x5024, mapper, None), (0xE100, None, 2), (0xE102, None, mapper)]
    # STA $5025, two NOPs and JMP ($FFFC) from RAM.
    cycles += [(0x5025, 0xA5, None)] + [(a, None, None) for a in
              (0x205, 0x206, 0x206, 0x207, 0x207, 0x208, 0x209)]
    game_start = len(cycles)
    cycles += [(0xFFFC, None, 0x34), (0xFFFD, None, 0x81), (0x8134, None, 42)]
    if mapper == 3:
        # RMW writes old and new values on consecutive cycles.
        cycles += [(0xFFFF, None, 42), (0xFFFF, 42, None), (0xFFFF, 43, None),
                   (0x8000, None, 42), (0x8001, None, 42), (0x8002, None, 42)]
    else:
        for _ in range(5):
            cycles += [(0xA000, None, 42), (0xA000, 42, None), (0xA000, 43, None),
                       (0x8000, None, 42), (0x8001, None, 42), (0x8002, None, 42)]
        cycles += [(0x8000, None, 42)] * 2  # MMC1 spreads a CHR change over five reads
    check_bus_stream(fc, mapper, cycles, game_start)
    # CNROM accepts the last write. MMC1 clocks only the first write.
    fc.check(list(range(24, 32)) if mapper == 3 else list(range(8)), 0 if mapper == 3 else 2)


def test():
    check_loader_stream(1)
    check_loader_stream(3)
    fc = Device()
    assert fc.ctrl_transfer(0x80, 6, 0x100, 0, 18)[8:12] == b"\xc0\x16\x17\x16"
    assert fc.ctrl_transfer(0x80, 6, 0x200, 0, 25)[18:] == bytes([7,5,1,2,64,0,0])
    assert fc.ctrl_transfer(0x80, 6, 0x100, 0, 18)[14:17] == bytes([1, 2, 0])
    assert fc.ctrl_transfer(0x80, 6, 0x300, 0, 255) == bytes([4, 3, 9, 4])
    for index, text in ((1, "TSC-16"), (2, "TSC-16 FC")):
        body = text.encode("utf-16-le")
        assert fc.ctrl_transfer(0x80, 6, 0x300 | index, 0x409, 255) == bytes([len(body) + 2, 3]) + body
    header, payload = encode(image(42))
    upload(fc, header, payload)
    Console(fc).run(payload)
    fc.call("rearm_game")  # console reset or M2 loss with USB power retained
    Console(fc).run(payload)
    second, replacement = encode(image(17))
    fc.ctrl_transfer(0x41, 0x52, 0, 0, b"")
    fc.write(1, second)
    assert fc.cycle(0xE100) == 0
    fc.write(1, replacement[:4096])
    reboot = Device(bytes(fc.cpu.mem_read(STORE, 0x40000)))
    Console(reboot).run(payload)
    try:
        upload(fc, header, replacement)
    except RuntimeError as exc:
        assert "CRC" in str(exc)
    else:
        raise AssertionError("Corrupt image accepted")
    Console(fc).run(payload)
    upload(fc, second, replacement)
    Console(fc).run(replacement)
    reboot = Device(bytes(fc.cpu.mem_read(STORE, 0x40000)))
    Console(reboot).run(replacement)
    # A corrupted newest slot must not mask the previous committed image.
    corrupted = bytearray(fc.cpu.mem_read(STORE, 0x40000))
    corrupted[256] ^= 1
    Console(Device(bytes(corrupted))).run(payload)
    print("[PASS] USB, dual-slot Flash, interruption, CRC rollback, BRK, CHR upload and game reset")


if __name__ == "__main__":
    test()
