"""Saving to Flash while the game runs, with the power gone at any moment.

The compiled journal runs against a modeled flash chip that refuses reads
while a command is pending.
"""
from collections import Counter
from concurrent.futures import ProcessPoolExecutor, as_completed
import random
import struct
import time
import zlib

from unicorn import UC_HOOK_CODE, UC_HOOK_MEM_WRITE
from unicorn.arm_const import UC_ARM_REG_R4, UC_ARM_REG_R5, UC_ARM_REG_R9, UC_ARM_REG_SP

from fc_upload import backup, change_save, saves, upload
from test_fc_save import legacy_record
from test_fc_upload import Device, LOG, STORE, encode

REGION = 1 << 20
PAUSE, LONGEST = 750, 6000  # blocks
LOOP = 0x2000DE00  # free, behind the code of both overlays


def game(seed):
    return encode(b"NES\x1a" + bytes([1, 1, 0x13]) + bytes(9) + bytes([seed]) * 24576)


def flash(fc):
    return tuple(bytes(fc.cpu.mem_read(a, n)) for a, n in ((STORE, 0x40000), (0x14240000, 0x180000), (LOG, 0xC00000)))


class Memory:
    """Battery RAM of a running game, or the disk sides."""

    def __init__(self, fc, address=None, size=8192, marks=None):
        self.fc, self.size, self.marks = fc, size, marks
        if address is None:
            fc.cycle(0)
            assert fc.cycle(0xE102) == 1
            fc.cycle(0x5024, 1)
            fc.cycle(0x5025, 0xA5)
            stores = []
            hook = fc.cpu.hook_add(UC_HOOK_MEM_WRITE, lambda c, t, a, n, v, u: stores.append(a) if v == 0xA7 and n == 1 else None,
                                   begin=0x20000000, end=0x2007FFFF)
            old = fc.cycle(0x6000)
            fc.cycle(0x6000, 0xA7)
            fc.cpu.hook_del(hook)
            address = stores[-1]
            fc.cycle(0x6000, old)
        self.address = address

    def read(self):
        return bytes(self.fc.cpu.mem_read(self.address, self.size))

    def write(self, at, data):
        self.fc.cpu.mem_write(self.address + at, data)
        if self.marks:
            for page in range(at >> 8, (at + len(data) - 1 >> 8) + 1):
                self.fc.cpu.mem_write(self.marks + page, b"\1")

    def step(self, n=1):
        """Audio blocks, in a small loop beside the firmware."""
        # push {r4, r5, r6, lr}; loop: blx r5; subs r4, #1; bne loop; pop {r4, r5, r6, pc}
        core1 = self.fc.cpu.context_save()
        self.fc.cpu.mem_write(LOOP, bytes.fromhex("70b5 a847 013c fcd1 70bd"))
        self.fc.cpu.reg_write(UC_ARM_REG_R4, n)
        self.fc.cpu.reg_write(UC_ARM_REG_R5, self.fc.address("journal__step") | 1)
        self.fc.run(LOOP)
        self.fc.cpu.context_restore(core1)

    def settle(self, limit=40):
        """Run until a whole pause passes without a command."""
        while limit:
            count = len(self.fc.nor.commands)
            self.step(LONGEST + 200)
            if count == len(self.fc.nor.commands):
                return
            limit -= 1
        raise AssertionError("the journal never comes to rest")


def reboot(fc):
    return Device(*flash(fc))


def check_basics():
    fc = Device()
    upload(fc, *game(1))
    ram = Memory(fc)
    assert ram.read() == bytes(8192)
    ram.settle()
    assert fc.nor.commands == [(0x20, 0x400000 + i * 4096) for i in range(3)], "only the spare sectors"
    rng = random.Random(1)
    want = bytearray(8192)
    for turn in range(12):
        count = len(fc.nor.commands)
        for _ in range(rng.randrange(1, 9)):
            at, data = rng.randrange(8000), rng.randbytes(rng.randrange(1, 190))
            ram.write(at, data)
            want[at:at + len(data)] = data
        ram.settle()
        assert len(fc.nor.commands) - count < 45
        assert ram.read() == want
        if turn % 3 == 2:
            fc = reboot(fc)  # the console goes off without a warning
            ram = Memory(fc)
        assert Memory(reboot(fc)).read() == want, turn
    # Another game does not see it, and the first one gets it back.
    fc = reboot(fc)
    upload(fc, *game(2))
    other = Memory(fc)
    assert other.read() == bytes(8192)
    other.write(100, b"second")
    other.settle()
    upload(fc, *game(1))
    assert Memory(fc).read() == want
    upload(fc, *game(2))
    assert Memory(fc).read()[100:106] == b"second"


def check_speed():
    """A save of 8 KiB is safe soon after the last store."""
    fc = Device()
    upload(fc, *game(1))
    ram = Memory(fc)
    ram.settle()
    fc.nor.delay = 1
    data = random.Random(2).randbytes(8192)
    ram.write(0, data)
    count = 0
    while True:
        pages = len(fc.nor.commands)
        ram.step()
        count += 1
        if len(fc.nor.commands) != pages and fc.nor.commands[-1] == (2, 0x400000):
            break
        assert count < 2000
    assert Memory(reboot(fc)).read() == data
    assert count < PAUSE + 150, count
    print(f"       8 KiB are safe {count / 1500:.2f} s after the store at the latest")


def cut_at(state, change, address, size, marks, first, seed):
    """Lose the power during every command that saves `change`."""
    rng = random.Random(seed)
    cut = first
    while True:
        fc = Device(*state)
        ram = Memory(fc, address, size, marks)
        before = ram.read()
        for at, data in change:
            ram.write(at, data)
        after = ram.read()
        fc.nor.cut = cut
        ram.settle()
        done = fc.nor.cut > 0
        back = Memory(reboot(fc), address, size, marks).read()
        assert back == (after if done else before) or back == after, cut
        if done:
            return cut
        cut += rng.randrange(1, 4)


def check_cuts(part):
    fc = Device()
    upload(fc, *game(1))
    ram = Memory(fc)
    rng = random.Random(3)
    ram.write(0, rng.randbytes(3000))
    ram.settle()
    ram.write(5000, rng.randbytes(700))
    ram.settle()
    change = [(at, rng.randbytes(300)) for at in (200, 2900, 7000)]
    assert cut_at(flash(fc), change, None, 8192, None, part + 1, part) > 10


def check_wrap():
    """Fill both halves of the region several times."""
    fc = Device()
    fc.nor.delay = 0
    upload(fc, *game(1))
    ram = Memory(fc)
    rng = random.Random(4)
    ram.write(0, rng.randbytes(8192))
    halves = set()
    for turn in range(260):
        ram.write(rng.randrange(16) * 256, rng.randbytes(4096))
        if turn % 40 == 39:
            want = ram.read()
            ram.settle()
            assert Memory(reboot(fc)).read() == want
        else:
            ram.step(LONGEST + 60)
        halves |= {(o - 0x400000) // (REGION // 2) for c, o in fc.nor.commands}
    assert halves == {0, 1}, halves


def check_busy_game():
    """A game that uses the RAM all the time still gets saved, but rarely."""
    fc = Device()
    fc.nor.delay = 0
    upload(fc, *game(1))
    ram = Memory(fc)
    ram.settle()
    ends = []
    for block in range(0, 26000, 25):
        ram.write(512 + block % 200, bytes([block // 25 & 255]))
        count = len(fc.nor.commands)
        ram.step(25)
        if block == 12000:
            ram.write(4000, b"a real save")
        if len(fc.nor.commands) != count:
            ends.append(block)
    sweeps = [b for a, b in zip([-999] + ends, ends) if b - a > 300]
    gaps = [b - a for a, b in zip(sweeps, sweeps[1:])]
    assert gaps[-1] > 5900 and max(gaps) < 6200, gaps
    assert Memory(reboot(fc)).read()[4000:4011] == b"a real save"
    ram.settle()
    ram.write(4000, b"another one")
    ram.step(PAUSE + 100)
    assert Memory(reboot(fc)).read()[4000:4011] == b"another one", "back to the short pause"


def check_bad_chip():
    """A page that does not take its data starts the half again."""
    fc = Device()
    upload(fc, *game(1))
    ram = Memory(fc)
    ram.write(0, b"before")
    ram.settle()
    seen = []

    def damage(cpu, access, addr, size, value, user):
        if value & 4 or len(seen) >= 1:
            return
        code, offset = fc.nor.commands[-1]
        if code == 2:
            seen.append(offset)
            cpu.mem_write(0x14000000 + offset + 9, b"\0")
    ram.write(0, b"after!")
    ram.write(4096, b"more")
    fc.cpu.hook_add(UC_HOOK_MEM_WRITE, damage, begin=0x400D0000, end=0x400D0000)
    count = len(fc.nor.commands)
    while len(fc.nor.commands) == count:
        ram.step()
    ram.settle()
    assert seen
    back = Memory(reboot(fc)).read()
    assert back[:6] == b"after!" and back[4096:4100] == b"more"


def check_old_saves():
    header, image = game(1)
    key = int.from_bytes(header[8:12], "little")
    fc = Device()
    upload(fc, header, image)
    store, extended, log = flash(fc)
    old = random.Random(5).randbytes(8192)
    fc = Device(legacy_record(store, 0, 1, key, old), extended, log)
    ram = Memory(fc)
    assert ram.read() == old
    ram.settle()
    fc = reboot(fc)
    ram = Memory(fc)
    ram.write(0, b"new")
    ram.settle()
    assert Memory(reboot(fc)).read() == b"new" + old[3:]
    assert bytes(fc.cpu.mem_read(LOG, 4)) == b"SAV2"


def check_capacity():
    fc = Device()
    for seed in range(1, 13):
        upload(fc, *game(seed))
        ram = Memory(fc)
        ram.write(0, bytes([seed]) * 300)
        assert fc.call("power_down") is None  # with USB power
    state = flash(fc)
    try:
        upload(fc, *game(13))
    except RuntimeError as exc:
        assert "full" in str(exc)
    else:
        raise AssertionError("A thirteenth game has no room")
    assert flash(fc)[2] == state[2]
    assert Memory(fc).read()[:300] == bytes([12]) * 300
    for seed in (5, 1, 12):
        upload(fc, *game(seed))
        assert Memory(fc).read()[:300] == bytes([seed]) * 300


def check_songs():
    """The songs of the native player take regions from the end."""
    fc = Device()

    def reserve(count, sector=0x14040000):
        fc.cpu.mem_write(sector, b"TSC16FC\0" + bytes([1, count]))

    def write(at, data):
        command = b"TSF1" + struct.pack("<3I", at, len(data), zlib.crc32(data))
        fc.ctrl_transfer(0x41, 0x52, 0, 0, b"")
        fc.write(1, (command + struct.pack("<I", zlib.crc32(command))).ljust(64, b"\0"))
        if fc.ctrl_transfer(0xC1, 0x51, 0, 0, 12)[4] == 3:
            return False
        fc.write(1, data)
        assert fc.ctrl_transfer(0xC1, 0x51, 0, 0, 12)[4] == 2
        assert fc.cpu.mem_read(0x14000000 + at, len(data)) == data
        return True

    def save(seed):
        upload(fc, *game(seed))
        Memory(fc).write(0, bytes([seed]) * 300)
        fc.call("power_down")

    def used():
        return fc.ctrl_transfer(0xC1, 0x59, 0, 0, 12)[8:]

    data = random.Random(3).randbytes(8192)
    assert not write(0xFFE000, data)
    reserve(9, 0x1404F000)  # only the copy is left
    assert write(0xFFE000, data) and write(0x700000, data)
    assert not write(0x6FF000, data) and not write(0x3FF000, data)
    save(1)
    save(2)
    # This game has not saved yet, but its region counts.
    upload(fc, *game(3))
    assert used() == bytes([7, 0, 0, 0])
    Memory(fc).write(0, b"\3" * 300)
    # Its first save goes to Flash before songs can take the region.
    reserve(10)
    assert not write(0x6FE000, data) and not write(0x600000, data) and write(0x700000, data)
    try:
        upload(fc, *game(4))
    except RuntimeError as exc:
        assert "full" in str(exc)
    else:
        raise AssertionError("The other regions belong to the songs")
    for seed in (1, 2, 3):  # also the one in a region that the songs claim
        upload(fc, *game(seed))
        assert Memory(fc).read()[:300] == bytes([seed]) * 300
    assert fc.cpu.mem_read(0x14FFE000, 8192) == data
    # Without the songs their regions are free again.
    reserve(0)
    reserve(0, 0x1404F000)
    save(4)
    assert used() == bytes([15, 0, 0, 0])


def check_disk():
    """The drive marks what it writes, and all four sides come back."""
    import test_fc_fds as disk
    a = disk.Adapter()
    ones = Counter()
    hook = a.fc.cpu.hook_add(UC_HOOK_MEM_WRITE, lambda c, t, addr, n, v, u: ones.update([addr]) if n == 1 and v == 1 else None,
                             begin=0x20000000, end=0x2007FFFF)
    want = disk.blocks(0)
    disk.start_motor(a)
    for block in want[:4]:
        disk.read_block(a, len(block))
    ones.clear()
    want[4] = want[4][:-3] + b"\x05\0\0"
    for block in want[4:5] + [b"\x04SAVED"]:
        disk.write_block(a, block)
    a.fc.cpu.hook_del(hook)
    sram = bytes(a.fc.cpu.mem_read(0x20000000, 0x80000))
    base = 0x20000000 + sram.index(disk.DISK[:70])
    size = 4 * 65536
    page = sram.index(b"\x04SAVED", base - 0x20000000) - (base - 0x20000000) >> 8
    # A mark comes with every byte that the head writes.
    marks = [addr - page for addr, n in ones.items() if n == len(want[4]) + 6]
    assert len(marks) == 1, marks
    ram = Memory(a.fc, base, size, marks[0])
    ram.settle()
    assert len(a.fc.nor.commands) < 12
    now = ram.read()
    assert b"\x04SAVED" in now
    b = disk.Adapter.__new__(disk.Adapter)
    b.fc = Device(*flash(a.fc))
    b.line, b.mux = 0, []
    b.fc.cpu.hook_add(UC_HOOK_MEM_WRITE, b.pin, begin=0xD0000038, end=0xD0000043)
    b.boot()
    assert Memory(b.fc, base, size, marks[0]).read() == now
    # Rewrite almost everything, which takes many groups.
    fc = reboot(a.fc)
    fc.nor.delay = 0
    ram = Memory(fc, base, size, marks[0])
    rng = random.Random(6)
    for side in range(4):
        ram.write(side * 65536 + 100, rng.randbytes(60000))
    ram.settle()
    for _ in range(3):
        ram.write(rng.randrange(4) * 65536 + 100, rng.randbytes(60000))
        ram.settle()
    want = ram.read()
    fc = reboot(fc)
    ram = Memory(fc, base, size, marks[0])
    assert ram.read() == want
    ram.write(70000, b"x" * 1000)
    fc.call("power_down")
    want = ram.read()
    fc = reboot(fc)
    ram = Memory(fc, base, size, marks[0])
    assert ram.read() == want
    # Through a backup, with groups that replace pages of the first sweep.
    (key, entry), = saves(fc).items()
    archive = backup(fc, key)
    pages = [i for i in range(1024) if archive[16 + i // 8] >> i % 8 & 1]
    assert len(pages) == entry[2] > 900
    assert archive[144:] == b"".join(want[i * 256:i * 256 + 256] for i in pages)
    change_save(fc, key, None)
    assert ram.read() != want and not saves(fc)
    change_save(fc, key, archive)
    assert ram.read() == want
    assert Memory(reboot(fc), base, size, marks[0]).read() == want
    # Cut off a sweep of three groups.
    state = flash(a.fc)
    change = [(side * 65536 + 256, rng.randbytes(12000)) for side in range(3)]
    for cut in (1, 3, 30, 64, 65, 66, 100, 129, 130, 131, 140):
        fc = Device(*state)
        ram = Memory(fc, base, size, marks[0])
        for at, data in change:
            ram.write(at, data)
        fc.nor.cut, fc.nor.delay = cut, 0
        ram.settle()
        assert Memory(reboot(fc), base, size, marks[0]).read() == now, cut


def check_loop(mapper):
    """The whole audio loop of a game leaves the flash alone during a command."""
    import test_fc_fds as disk
    if mapper == 20:
        fc = disk.Adapter(1).fc
    else:
        fc = Device()
        rom = b"NES\x1a" + bytes([2, 1, (mapper & 15) << 4 | 2, mapper & 240]) + bytes(8)
        upload(fc, *encode(rom + b"\x55" * 40960))
        fc.cycle(0)
        fc.cycle(0x5024, mapper)
        fc.cycle(0x5025, 0xA5)
        for _ in range(4):
            fc.cycle(0x8000)
    for base in (0x40020000, 0x40038000, 0x400A8000):  # resets, pads and PWM
        fc.cpu.mem_map(base, 0x1000)
    for name in ("init_luts", "init_pwm_sdm"):
        fc.call(name)
    if mapper != 20:
        ram = Memory(fc, find_ram(fc, mapper))
        ram.write(700, b"in the loop")
    fc.nor.delay = 40
    blocks = [0]
    ready = fc.address("nor__ready")
    commands = len(fc.nor.commands)

    def count(cpu, pc, size, user):
        blocks[0] += 1
        if blocks[0] >= 7000:
            cpu.emu_stop()
    core1 = fc.cpu.context_save()
    hook = fc.cpu.hook_add(UC_HOOK_CODE, count, begin=ready, end=ready + 1)
    fc.cpu.reg_write(UC_ARM_REG_R9, 0x20080000)
    fc.cpu.reg_write(UC_ARM_REG_SP, 0x20081000)
    fc.cpu.emu_start(fc.address("Game__run_audio") | 1, 0)
    fc.cpu.hook_del(hook)
    fc.cpu.context_restore(core1)
    assert blocks[0] == 7000
    done = fc.nor.commands[commands:]
    assert len(done) >= 3 and (mapper == 20 or (2, 0x400000) in done), done


def find_ram(fc, mapper):
    if mapper != 1:
        enable = {4: (0xA001, 0x80), 24: (0xB003, 0x80), 69: None}[mapper]
        if enable:
            fc.cycle(*enable)
        else:
            fc.cycle(0x8000, 8)
            fc.cycle(0x8000)
            fc.cycle(0xA000, 0xC0)
        for _ in range(4):
            fc.cycle(0x8000)
    stores = []
    hook = fc.cpu.hook_add(UC_HOOK_MEM_WRITE, lambda c, t, a, n, v, u: stores.append(a) if v == 0xA7 and n == 1 else None,
                           begin=0x20000000, end=0x2007FFFF)
    fc.cycle(0x6000, 0xA7)
    fc.cycle(0x8000)
    fc.cpu.hook_del(hook)
    return stores[-1]


CHECKS = [(check_basics,), (check_speed,), (check_wrap,), (check_busy_game,), (check_bad_chip,), (check_old_saves,),
          (check_capacity,), (check_songs,), (check_disk,)] + [(check_cuts, i) for i in range(3)] + [(check_loop, m) for m in (1, 4, 24, 69, 20)]


def timed(check, *args):
    start = time.monotonic()
    check(*args)
    return f"{check.__name__}{args} {time.monotonic() - start:.0f} s"


if __name__ == "__main__":
    with ProcessPoolExecutor(6) as pool:
        for result in as_completed([pool.submit(timed, *check) for check in CHECKS]):
            print("      ", result.result(), flush=True)
    print("[PASS] saves of battery RAM and disks without USB power, power cuts, wear and old records")
