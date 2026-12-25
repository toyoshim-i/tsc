"""Exercise mapper 1 through the USB loader and compiled Core 1 loop."""
from test_cartridge_bus import BUF_IN_NS, BUS_SW_NS, SYNC_CYC, NS_PER_CYC, test_fc_pio as pio_cycles
from test_fc_upload import Device, image, encode, upload
from test_fc_mapper import FSTAT, TXF, UC_HOOK_CODE, UC_HOOK_MEM_READ, UC_HOOK_MEM_WRITE
from capstone import Cs, CS_ARCH_ARM, CS_MODE_THUMB, CS_MODE_MCLASS


def test():
    fc = Device()
    raw = bytearray(image(7))
    raw[4], raw[6] = 2, 0x11
    raw[16:16] = bytes([5]) * 16384
    # Make the last byte distinct in each window to catch offset masking errors.
    raw[16 + 16383], raw[16 + 32767] = 0xA5, 0xA7
    upload(fc, *encode(bytes(raw)))
    assert fc.cycle(0xE101) == 2 and fc.cycle(0xE102) == 1
    for addr, value in [(0x5021, 2), (0x5024, 1)]:
        fc.cycle(addr, value)
        fc.cycle(0xE000)
        fc.cycle(0xE001)
    fc.cycle(0x5025, 0xA5)
    fc.check(list(range(8)), 2)
    decoder = Cs(CS_ARCH_ARM, CS_MODE_THUMB | CS_MODE_MCLASS)
    ticks = end = 0
    polls, replies, worst = [], [], [0, 0, 0, 0]
    costs = {}

    def count(cpu, pc, size, user):
        nonlocal ticks, end
        if pc not in costs:
            ins = next(decoder.disasm(cpu.mem_read(pc, size), pc))
            op = ins.mnemonic.split(".")[0]
            costs[pc] = 1 + op.startswith(("ldr", "str"))
            if op in ("push", "pop"):
                costs[pc] += ins.op_str.count(",") + 1
        ticks += costs[pc] + (pc != end)
        end = pc + size

    fc.cpu.ctl_flush_tb()
    trace = fc.cpu.hook_add(UC_HOOK_CODE, count)
    flash_reads = []
    flash = fc.cpu.hook_add(UC_HOOK_MEM_READ, lambda cpu, access, addr, *args: flash_reads.append(addr),
                            begin=0x10000000, end=0x14FFFFFF)
    fc.cpu.hook_add(UC_HOOK_MEM_READ, lambda *args: polls.append(ticks), begin=FSTAT, end=FSTAT)
    fc.cpu.hook_add(UC_HOOK_MEM_WRITE, lambda *args: replies.append(ticks), begin=TXF, end=TXF)

    def cycle(a, v=None):
        polls.clear()
        replies.clear()
        result = fc.cycle(a, v)
        assert len(polls) >= 2
        i = int(v is None)
        worst[3] = max(worst[3], polls[-1] - polls[-2])
        worst[i] = max(worst[i], polls[1] - polls[0])
        if replies:
            worst[2] = max(worst[2], replies[0] - polls[0])
        return result

    def serial(a, value, rmw=False):
        for i in range(5):
            cycle(a, value >> i & 1)
            if rmw:
                cycle(a, 1 - (value >> i & 1))
            reads = [cycle(addr) for addr in (0x8000, 0xC000, 0x8001)]
        return reads[:2]

    def settle():
        # CHR changes reach the pins within five reads.
        for _ in range(2):
            cycle(0x8000)

    for mode in range(4):
        for bank in range(2):
            serial(0x8000, 12)
            serial(0xFFFF, bank)
            expected = ([5, 7], [5, 7], [5, 5 + 2 * bank], [5 + 2 * bank, 7])[mode]
            assert serial(0x9FFF, mode << 2) == expected
            assert [cycle(0xBFFF), cycle(0xFFFF)] == [0xA0 | n for n in expected]
    for mirror in range(4):
        serial(0x8000, 28 | mirror)
        serial(0xA000, 29, True)
        serial(0xC000, 26)
        settle()
        fc.check([20,21,22,23,8,9,10,11], mirror ^ 2)
        serial(0x8000, 12 | mirror)
        settle()
        fc.check(list(range(16,24)), mirror ^ 2)
    serial(0x8000, 8)
    cycle(0x8000, 1)
    cycle(0x8000, 0x80)
    assert cycle(0x8000) == 7 and cycle(0xC000) == 7
    assert serial(0xE000, 0) == [5, 7]
    # Keep the late-write and full-cycle guards independent of PRG latency.
    # The next read arrives 47 clocks after a write. A write that ends just
    # after it waits in the FIFO, which the bus stream checks charge.
    assert all(n <= cap for n, cap in zip(worst, (49, 83, 21, 5))), worst
    sm0, sm1, _ = pio_cycles()
    latency = BUF_IN_NS + BUS_SW_NS + (SYNC_CYC + sm0 + sm1 + worst[2] + worst[3] - 1) * NS_PER_CYC
    assert latency <= 232, latency
    print(f"[PASS] MMC1 write/read/response/idle clocks {worst}, modeled worst {latency:.1f} ns")
    assert not flash_reads, flash_reads
    fc.cpu.hook_del(flash)
    fc.cpu.hook_del(trace)
    # M2 can stop in the middle of a deferred update. The first dummy
    # read on reset must return control to the loader before vector fetch.
    for bit in range(5):
        fc.cycle(0x8000, 0)
        if bit < 4:
            for _ in range(3):
                fc.cycle(0x8000)
    fc.call("rearm_game")
    fc.cycle(0)
    assert (fc.cycle(0xFFFC), fc.cycle(0xFFFD)) == (0, 0xE0)
    assert fc.cycle(0xE100) == 2
    # Re-enter the MMC1 loop and request USB takeover with M2 running.
    fc.cycle(0x5024, 1)
    fc.cycle(0x5025, 0xA5)
    assert fc.cycle(0x8000) == 5
    header, data = encode(image(17))
    fc.ctrl_transfer(0x41, 0x52, 0, 0, b"")
    fc.write(1, header)
    fc.cycle(0x8000)
    assert fc.cycle(0x9000) == 0 and fc.cycle(0xE100) == 0
    for offset in range(0, len(data), 4096):
        fc.write(1, data[offset:offset + 4096])
    assert fc.cycle(0xE100) == 2
    assert fc.cycle(0xE102) == 3


if __name__ == "__main__":
    test()
