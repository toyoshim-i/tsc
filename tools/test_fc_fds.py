"""Exercise the compiled Disk System adapter: PRG RAM, timer IRQ and disk transfer.

The disk image and the BIOS are made up here. No original data is needed.
"""
from concurrent.futures import ProcessPoolExecutor
import random

from unicorn import UC_HOOK_MEM_WRITE
from unicorn.arm_const import UC_ARM_REG_R4, UC_ARM_REG_R5

from fc_upload import encode_disk
from test_fc_mapper import check_bus_stream
from test_fc_upload import Device, upload

BOOT = [(0xE102, None, 20), (0x5024, 20, None), (0xE102, None, 20), (0x5025, 0xA5, None)]
BOOT += [(0x205, None, None)] * 7
IRQ = 1 << 26
FETCH = 0xE123
LOOP = 0x2000DE00  # free, behind the code of both overlays


def disk_id(side, name=b"ABC "):
    return b"\x7E" + name + bytes([0, side & 1, side >> 1, 0, 0])


def blocks(side):
    """Blocks of a made-up disk side: volume, count and three files."""
    rng = random.Random(side)
    out = [(b"\x01*NINTENDO-HVC*" + disk_id(side)).ljust(56, b"\x11"), b"\x02\x03"]
    for i, size in enumerate((1, 300, 40)):
        out.append(b"\x03" + bytes([i, i]) + b"FILENAME" + b"\0\x60" + size.to_bytes(2, "little") + b"\0")
        out.append(b"\x04" + rng.randbytes(size))
    return out


BIOS = bytes((i * 5 + (i >> 8)) & 255 for i in range(8186)) + b"\x00\xe1\x00\xe0\x00\xe2"
DISK = b"".join(b"".join(blocks(s)).ljust(65500, b"\0") for s in range(4))


class Adapter:
    """One CPU cycle at a time, with the /IRQ pin and a log for replays."""

    def __init__(self, sides=4, header=b""):
        self.fc = fc = Device()
        upload(fc, *encode_disk(header + DISK[:sides * 65500], BIOS))
        self.line = 0
        self.mux = []
        fc.cpu.hook_add(UC_HOOK_MEM_WRITE, self.pin, begin=0xD0000038, end=0xD0000043)
        pad = 0x40028000 + (26 * 2 + 1) * 4
        fc.cpu.hook_add(UC_HOOK_MEM_WRITE, lambda c, a, addr, size, v, u: self.mux.append(v), begin=pad, end=pad)
        self.boot()

    def boot(self):
        self.fc.cycle(0)
        for addr, value, expected in BOOT:
            assert self.fc.cycle(addr, value) == expected
        self.now = 0
        self.log = []

    def pin(self, cpu, access, addr, size, value, user):
        if value & IRQ:
            assert addr in (0xD0000038, 0xD0000040)
            self.line = int(addr == 0xD0000038)

    def cycle(self, addr=FETCH, value=None):
        reply = self.fc.cycle(addr, value)
        self.log.append((addr, value, reply))
        self.now += 1
        return reply

    def idle(self, n=1):
        for _ in range(n):
            self.cycle()

    def audio(self, blocks):
        """Audio blocks, in a small loop beside the firmware."""
        # push {r4, r5, r6, lr}; loop: blx r5; subs r4, #1; bne loop; pop {r4, r5, r6, pc}
        cpu = self.fc.cpu
        saved = cpu.context_save()
        cpu.mem_write(LOOP, bytes.fromhex("70b5 a847 013c fcd1 70bd"))
        cpu.reg_write(UC_ARM_REG_R4, blocks)
        cpu.reg_write(UC_ARM_REG_R5, self.fc.address("change_disk") | 1)
        self.fc.run(LOOP)
        cpu.context_restore(saved)

    def ask(self, wanted, addr=0x6200):
        """Leave a disk ID the way the BIOS does."""
        for i, value in enumerate(wanted):
            self.store(addr + i, value)
        self.store(0, addr & 255)
        self.store(1, addr >> 8)

    def store(self, addr, value, reads=3):
        self.cycle(addr, value)
        self.idle(reads)

    def load(self, addr):
        self.idle(3)
        return self.cycle(addr)

    def wait(self, limit):
        start = self.now
        while not self.line:
            self.idle()
            assert self.now - start < limit, "no interrupt"
        return self.now


def check_memory(a):
    rng = random.Random(1)
    ram = {}
    for addr in [0x6000, 0x7FFF, 0x8000, 0x9FFF, 0xA000, 0xBFFF, 0xC000, 0xDFFF] + [rng.randrange(0x6000, 0xE000) for _ in range(300)]:
        ram[addr] = rng.randrange(256)
        a.store(addr, ram[addr])
    for addr, value in ram.items():
        assert a.cycle(addr) == value
    for addr in (0xE000, 0xFFFF, 0xF123):
        a.store(addr, 0x5A)
        assert a.cycle(addr) == BIOS[addr - 0xE000]
    # Nothing answers for the console's own registers and memory.
    for addr in (0, 0x7FF, 0x2002, 0x2007, 0x4015, 0x4016, 0x4017, 0x4020, 0x402F, 0x4098, 0x5000, 0x5FFF):
        assert a.cycle(addr) is None, hex(addr)
    assert a.cycle(0x4033) == 0x80
    assert a.cycle(0x4034) == a.cycle(0x4080) == 0x40  # like an open bus


def check_mirroring(a):
    for value, mode in ((0x2E, 1), (0x26, 0), (0x2E, 1)):
        a.store(0x4025, value, 6)
        a.fc.check(list(range(8)), mode)


def check_timer(a):
    # The first IRQ comes reload + 1 cycles after the store. `start` is one
    # cycle before it.
    a.store(0x4023, 0)
    a.store(0x4020, 10)
    a.store(0x4021, 0)
    a.store(0x4022, 3)
    a.idle(50)
    assert not a.line, "timer runs with the adapter disabled"
    a.store(0x4023, 0x83)
    for n in (20, 149, 300, 1000):
        a.store(0x4020, n & 255)
        a.store(0x4021, n >> 8)
        start = a.now
        a.store(0x4022, 2)
        assert a.wait(n + 5) - start == n + 2, (n, a.now - start)
        assert a.load(0x4030) & 3 == 1 and not a.line
        assert a.load(0x4030) & 3 == 0
        a.idle(n + 20)
        assert not a.line, "single shot repeated"
        a.store(0x4022, 3)
        last = None
        for _ in range(4):
            now = a.wait(n + 5)
            assert last is None or now - last == n + 1
            last = now
            a.load(0x4030)
        a.idle(n + 5)
        assert a.line
        a.store(0x4022, 0)
        assert not a.line and a.load(0x4030) & 1 == 0
    a.store(0x4022, 3)
    a.wait(2000)
    a.store(0x4023, 0)
    assert not a.line
    a.store(0x4023, 0x83)


def start_motor(a):
    a.store(0x4025, 0x2E)
    assert a.load(0x4032) & 7 == 2
    a.store(0x4025, 0x2F)
    a.idle(500)
    assert a.load(0x4032) & 7 == 2
    a.store(0x4025, 0x2D)
    start = a.now
    while a.load(0x4032) & 2:
        assert a.now - start < 50200
    assert a.now - start > 49900


def read_block(a, size, irq=True):
    a.idle(400)  # the CPU waits out the gap
    a.store(0x4025, 0xED if irq else 0x6D)
    data, times = [], []
    for i in range(size + 2):
        if irq:
            times.append(a.wait(1200))
        else:
            # The start mark sets the flag as well. Throw it away.
            if not i:
                while not a.load(0x4030) & 2:
                    pass
                assert a.load(0x4031) == 0x80
            while not a.load(0x4030) & 2:
                assert not a.line
        data.append(a.load(0x4031))
        assert not a.line
    a.store(0x4025, 0x2D)
    # The steps that lead to a byte differ by a few cycles.
    gaps = [after - before for before, after in zip(times, times[1:])]
    assert all(146 <= gap <= 152 for gap in gaps), gaps
    return bytes(data[:-2])


def write_block(a, data):
    a.store(0x4025, 0x29)  # write mode, zeros for the gap
    a.store(0x4024, 0)
    a.idle(1000)
    a.store(0x4024, 0x80)
    a.store(0x4025, 0xE9)
    for value in data:
        a.wait(400)
        a.store(0x4024, value)
        assert not a.line
    a.wait(400)
    a.store(0x4024, 0)  # comes too late to be written
    a.store(0x4025, 0x79)  # checksum
    a.idle(500)
    a.store(0x4025, 0x2D)


def check_disk(a, side=0):
    want = blocks(side)
    start_motor(a)
    for i, block in enumerate(want):
        assert read_block(a, len(block), i % 3 != 2) == block, i
    # Past the last block the head runs to the end and the drive stops.
    start = a.now
    a.store(0x4025, 0xED)
    while not a.load(0x4032) & 2:
        assert not a.line and a.now - start < 400000
    # A block left early does not disturb the next one.
    start_motor(a)
    read_block(a, 10)
    a.idle(60 * 149)
    assert read_block(a, 2) == want[1]


def check_write(a):
    want = blocks(0)
    start_motor(a)
    for block in want[:4]:
        read_block(a, len(block))
    want[4] = want[4][:-3] + b"\x05\0\0"
    want[5] = b"\x04SAVED"
    for block in want[4:6]:
        write_block(a, block)
    start_motor(a)
    for block in want[:6]:
        assert read_block(a, len(block)) == block
    before = a.fc.cpu.mem_read(0x14240000, 0x180000)
    assert DISK[:65500] in bytes(before), "Flash must keep the original"


def check_restart(a):
    a.store(0x6000, 0x77)
    a.store(0x4020, 0)
    a.store(0x4021, 0)
    a.store(0x4022, 3, 5)
    assert a.line
    a.mux.clear()
    a.fc.call("rearm_game")
    assert not a.line and a.mux == [6, 5]
    a.fc.cycle(0)
    assert a.fc.cycle(0xFFFC) == 0 and a.fc.cycle(0xFFFD) == 0xE0
    a.boot()
    assert a.cycle(0x6000) == 0x77 and a.cycle(0xE000) == BIOS[0]
    a.idle(100)
    assert not a.line and a.load(0x4032) & 7 == 2


def spin_up(a):
    """Start the motor and return the side that comes under the head."""
    a.store(0x4025, 0x2D, 6)
    a.audio(2)
    start = a.now
    while a.load(0x4032) & 2:
        assert a.now - start < 50200
    a.audio(2)
    first = read_block(a, 56)
    a.store(0x4025, 0x2E, 6)
    assert a.load(0x4032) & 3 == 2
    a.audio(1)
    return next(side for side in range(4) if blocks(side)[0] == first)


def check_side_ids():
    a = Adapter()
    any_disk = b"\xFF" * 10
    assert spin_up(a) == 0
    for side in (1, 3, 2, 0, 1):
        a.ask(disk_id(side))
        assert spin_up(a) == side
    a.ask(any_disk)
    assert spin_up(a) == 1, "the present side is good enough"
    a.ask(disk_id(2, b"XYZ "))
    assert spin_up(a) == 1, "no side has this ID"
    a.ask(any_disk[:6] + b"\0\0\xFF\xFF")  # what the BIOS boots
    assert spin_up(a) == 0
    a.ask(any_disk[:6] + b"\1\1\xFF\xFF", 0xDFF6)
    assert spin_up(a) == 3
    a.store(0, 0x00)  # in the console's RAM
    a.store(1, 0x03)
    assert spin_up(a) == 3


def poll(a, times):
    for _ in range(times):
        a.load(0x4032)
        a.audio(50)  # once per frame


def check_disk_change():
    a = Adapter()
    # The BIOS polls a few times per load and all the time while it spins up.
    for _ in range(3):
        poll(a, 10)
        assert spin_up(a) == 0
    poll(a, 15)
    a.audio(6000)
    poll(a, 15)
    assert a.load(0x4032) & 1 == 0, "polls far apart"
    a.audio(6000)
    ejections = []
    a.fc.cpu.hook_add(UC_HOOK_MEM_WRITE, lambda c, t, addr, size, value, u: ejections.append(addr) if value == 0x47 else None,
                      begin=0x20000000, end=0x20081000)
    # A game that waits for the player sees the disk leave and come back.
    poll(a, 22)
    assert a.load(0x4032) & 7 == 7
    a.store(0x4025, 0x2D, 6)
    a.idle(60000)
    assert a.load(0x4032) & 7 == 7, "an empty drive must not start"
    a.store(0x4025, 0x2E, 6)
    poll(a, 60)
    assert a.load(0x4032) & 1
    poll(a, 20)
    assert a.load(0x4032) & 7 == 2
    poll(a, 100)
    assert a.load(0x4032) & 1 == 0, "the new disk must stay for a while"
    assert spin_up(a) == 1, "without an ID the next side comes"
    # The ID decides where there is one.
    a.ask(disk_id(1))
    poll(a, 22)
    assert a.load(0x4032) & 1
    a.audio(4000)
    assert spin_up(a) == 1
    # The motor starts in the moment of the ejection, while Core 0 still
    # takes the drive for parked.
    a.audio(10000)
    for _ in range(25):
        a.load(0x4032)
    a.store(0x4025, 0x2D, 6)
    phase = ejections[0] - 8 + (104 + 8) * 4
    assert a.fc.cpu.mem_read(phase, 4) == b"\5\0\0\0"
    a.fc.cpu.mem_write(phase, b"\6\0\0\0")
    a.audio(1)
    a.fc.cpu.mem_write(phase, b"\5\0\0\0")
    assert a.load(0x4032) & 7 == 7
    a.audio(1)
    assert a.load(0x4032) & 7 == 2
    a.idle(50000)
    assert a.load(0x4032) & 7 == 0
    a.fc.call("rearm_game")
    a.fc.cycle(0)
    a.boot()
    assert spin_up(a) == 0, "a restart inserts the first side"


def check_single_side():
    single = Adapter(1)
    poll(single, 100)
    assert single.load(0x4032) & 7 == 2, "nothing to change to"


def traffic(a):
    """Everything at once: disk and timer interrupts, their handlers and RAM stores."""
    rng = random.Random(9)
    a.idle()
    a.store(0x4023, 0x83)
    a.store(0x4020, 30)
    a.store(0x4021, 0)
    a.store(0x4025, 0x2D)
    a.store(0x4022, 3)
    a.idle(5)
    for _ in range(700):
        kind = rng.randrange(7)
        if a.line and kind < 5:
            for i in range(3):
                a.cycle(0x1F0 - i, i)  # interrupt pushes
            a.cycle(0xFFFE)
            a.cycle(0xFFFF)
            a.load(0x4030)
            a.load(0x4031)
        elif kind == 0:
            addr = rng.randrange(0x6000, 0xE000)
            a.cycle(addr)
            a.cycle(addr, 1)
            a.store(addr, rng.randrange(256), rng.randrange(1, 4))
            a.cycle(addr)
        elif kind == 1:
            a.store(0x4025, rng.choice((0xED, 0xE5, 0xED, 0xE9, 0xF9, 0x2D)), 5)
        elif kind == 2 and rng.randrange(3) == 0:
            a.store(rng.randrange(0x4040, 0x408B), rng.randrange(256), rng.randrange(2, 5))
            a.cycle(0x4090)
        elif kind == 2:
            a.store(*rng.choice(((0x4020, 30), (0x4020, 99), (0x4022, 2), (0x4022, 3), (0x4024, 2), (0x4024, 3))))
        else:
            a.idle(rng.randrange(1, 20))
            a.cycle(0, rng.randrange(256))
            a.cycle(1, rng.randrange(256))
            a.cycle(FETCH)
            a.cycle(0x4032)


def motor_start(a):
    """Stop and start the motor and read a register soon after. The BIOS checks the battery at $4033."""
    a.cycle()
    for reads in (3, 4, 5, 8):
        for value in (0x26, 0x27, 0x25):
            a.store(0x4026, 0xFF, 5)
            a.cycle(0x4033)
            a.store(0x4025, value, reads)
            assert a.cycle(0x4033) == 0x80
            a.idle(2)


def check_timing(sequence=traffic, spin_up=49995):
    # Record what the loop answers at leisure, then replay it at full speed.
    logs = []
    for replay in (False, True):
        a = Adapter(1)
        if spin_up:
            a.store(0x4025, 0x2D)
            a.idle(spin_up)  # before the measured part
        if not replay:
            a.log = []
            sequence(a)
            logs = a.log
        else:
            check_bus_stream(a.fc, 20, logs, 1)


def check_motor_start():
    check_timing(motor_start, 0)


def check_registers():
    a = Adapter()
    check_memory(a)
    check_mirroring(a)
    check_timer(a)
    check_restart(a)


def check_reads():
    check_disk(Adapter())


def check_writes():
    check_write(Adapter())


def check_empty_drive():
    # Without a disk the BIOS sees an empty drive that never starts.
    a = Adapter(0)
    assert a.load(0x4032) & 7 == 7
    a.store(0x4025, 0x2D)
    a.idle(60000)
    assert a.load(0x4032) & 7 == 7 and not a.line


CHECKS = (check_registers, check_reads, check_writes, check_empty_drive, check_side_ids, check_disk_change,
          check_single_side, check_timing, check_motor_start)

if __name__ == "__main__":
    with ProcessPoolExecutor(len(CHECKS)) as pool:
        for result in [pool.submit(check) for check in CHECKS]:
            result.result()
    print("[PASS] Disk System RAM, timer IRQ, drive status, block reads and writes, side change, restart")
