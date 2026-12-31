"""Exercise compiled Core 1 code with emulated PIO FIFOs and PRG DMA.

Run after building rp2350b_fc. Requires unicorn, capstone and pyelftools.
"""
from pathlib import Path
import re
import struct

from capstone import Cs, CS_ARCH_ARM, CS_MODE_THUMB, CS_MODE_MCLASS
from unicorn import UC_HOOK_CODE
from elftools.elf.elffile import ELFFile
from unicorn import Uc, UC_ARCH_ARM, UC_MODE_THUMB, UC_MODE_MCLASS, UC_HOOK_MEM_WRITE, UC_HOOK_MEM_READ
from unicorn.arm_const import UC_ARM_REG_LR, UC_ARM_REG_SP, UC_ARM_REG_R9, UC_ARM_REG_PC

FW = Path("target/aun-rp2350b-fc/rp2350b_fc")
TABLE = 0x50300128
FSTAT = 0x50200004
RXF = 0x50200020
TXF = 0x50200014
STOP = 0x2000DF00
GPIO_IN = 0xD0000004
READ = 1 << 24


class Cartridge:
    def __init__(self, legacy=True):
        self.cpu = cpu = Uc(UC_ARCH_ARM, UC_MODE_THUMB | UC_MODE_MCLASS)
        for base, length in [(0x10000000, 0x100000), (0x20000000, 0x82000),
                             (0x50000000, 0x1000), (0x50200000, 0x1000), (0x50300000, 0x1000),
                             (0x50400000, 0x1000), (0x40028000, 0x1000), (0xD0000000, 0x1000)]:
            cpu.mem_map(base, length)
        with FW.with_suffix(".elf").open("rb") as f:
            seen_vaddr = set()
            for segment in ELFFile(f).iter_segments():
                data = segment.data()
                cpu.mem_write(segment["p_paddr"], data)
                if segment["p_vaddr"] not in seen_vaddr:
                    cpu.mem_write(segment["p_vaddr"], data)
                    seen_vaddr.add(segment["p_vaddr"])
        symbols = FW.with_suffix(".sym").read_text()

        def address(fn):
            m = re.search(rf"^([0-9A-Fa-f]+) .*__{fn}_\d+$", symbols, re.M)
            if m is None:
                # Sibling overlay cloning appends __ovlclone_<m>_<s>_<id>; Game overlay (0_2) is active during USB game tests.
                m = re.search(rf"^([0-9A-Fa-f]+) .*__{fn}__ovlclone_\d+_\d+_\d+$", symbols, re.M)
            return int(m[1], 16)

        self.address = address
        cpu.reg_write(UC_ARM_REG_SP, 0x20081FFC)
        cpu.reg_write(UC_ARM_REG_R9, 0x20080000)
        cpu.reg_write(UC_ARM_REG_LR, STOP | 1)
        cpu.hook_add(UC_HOOK_MEM_WRITE, self.on_write, begin=0x50000000, end=0x503001FF)
        cpu.hook_add(UC_HOOK_MEM_READ, self.on_rx, begin=RXF, end=RXF)
        # DMA channels stop at once, so CHAN_ABORT always reads back as zero.
        cpu.hook_add(UC_HOOK_MEM_READ, lambda c, *_: c.mem_write(0x50000464, bytes(4)),
                     begin=0x50000464, end=0x50000464)
        self.stores = []
        for page in range(8):
            cpu.mem_write(0x10040000 + page * 8192, bytes([page]) * 8192)
        for fn in ("init_vrc6", "init_apu", "init_chr", "init_stage1_boot_stub", "load_initial_prg_rom"):
            cpu.reg_write(UC_ARM_REG_LR, STOP | 1)
            cpu.emu_start(address(fn) | 1, STOP, count=40000)
            assert cpu.reg_read(UC_ARM_REG_PC) == STOP, fn
        self.put(FSTAT, 256)
        cpu.reg_write(UC_ARM_REG_LR, STOP | 1)
        cpu.emu_start(address("core1_trampoline") | 1, STOP, count=100)
        assert self.cycle(0xFFFC) == 0 and self.cycle(0xFFFD) == 0xE0
        assert self.cycle(0xE100) == 1
        if legacy:
            self.cycle(0x5025, 0xA5)  # loader exits from internal RAM

    def put(self, addr, val):
        if addr == RXF and val & READ:
            # /ROMSEL has not settled in a read sample. The pins have it.
            self.cpu.mem_write(GPIO_IN, struct.pack("<I", val))
            val |= 0x8000
        self.cpu.mem_write(addr, struct.pack("<I", val))

    def on_write(self, cpu, access, addr, size, val, user):
        if addr == 0x5000008C:
            src, dst, count = struct.unpack("<III", cpu.mem_read(0x50000080, 12))
            cpu.mem_write(dst, bytes(cpu.mem_read(src, count << (val >> 2 & 3))))
        elif TABLE <= addr < TABLE + 16:
            assert size == 4 and addr % 4 == 0
            self.stores.append(addr)
        elif addr == TXF:
            self.response = val & 255

    def on_rx(self, cpu, access, addr, size, val, user):
        self.put(FSTAT, 256)  # RXEMPTY once the sole bus sample is consumed

    def cycle(self, addr, data=None):
        self.response = None
        self.put(RXF, (addr ^ 0x8000) | ((0x100 if data is None else data) << 16) | (1 << 25))
        self.put(FSTAT, 0)
        self.cpu.emu_start(self.cpu.reg_read(UC_ARM_REG_PC) | 1, STOP, count=200)
        if data is not None and 0x5024 <= addr <= 0x5027:
            self.cycle(0x205)  # the next opcode fetch lets Core 1 apply it
        return self.response

    def write(self, reg, val):
        self.stores.clear()
        assert self.cycle(reg, val) is None
        assert self.cycle(0x8000) == 1
        assert not self.stores
        assert self.cycle(0x8001) == 1

    def check(self, banks, mode):
        words = struct.unpack("<8H", self.cpu.mem_read(TABLE, 16))
        mask = 0x3FF
        for pin in range(42, 48):
            ctrl = int.from_bytes(self.cpu.mem_read(0x40028004 + pin * 8, 4), "little")
            if ctrl == 0x2007:
                mask &= ~(1 << (pin - 38))
        for slot, word in enumerate(words):
            nt = (slot & 1, (slot >> 1) & 1, 0, 1)[mode]
            assert word & mask == ((banks[slot] << 1) | nt) & mask, (slot, word, banks, mode)


def check_bus_stream(fc, mapper, cycles, game_start):
    """Replay (address, write byte or None, expected reply or None) at M2 speed.

    The FIFO can absorb a long RAM-only handoff. Charge any backlog to
    the following PRG response, including jitter from the previous cycle.
    """
    from test_cartridge_bus import (BUF_IN_NS, BUS_SW_NS, ROMSEL_NS, SYNC_CYC, NS_PER_CYC,
                                    test_fc_pio)
    name = f"USB mapper {mapper} loader + RMW" if mapper else "Native loader + CHR"
    # The mapper loops spend two more clocks than the resident one.
    cap, cap_ns = (28, 250) if mapper not in (0, 3) else (24, 220)
    sm0, sm1, _ = test_fc_pio()
    cpu = fc.cpu
    context = cpu.context_save()
    regions = [(a, bytes(cpu.mem_read(a, n))) for a, n in
               ((0x2000E000, 0x74000), (0x50200000, 4096), (0x50300000, 4096), (0x50400000, 4096))]
    decoder = Cs(CS_ARCH_ARM, CS_MODE_THUMB | CS_MODE_MCLASS)
    costs = {}
    worst = [0, 0, 0, 0]
    earliest = 1000
    depth = 0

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

    def poll(cpu, access, addr, size, val, user):
        nonlocal index
        if index == len(cycles):
            cpu.emu_stop()
            return
        if ticks < arrivals[index]:
            return
        a, value, _ = cycles[index]
        fc.put(RXF, (a ^ 0x8000) | ((0x100 if value is None else value) << 16) | (1 << 25))
        fc.put(FSTAT, 0)
        index += 1

    def dequeue(cpu, access, addr, size, val, user):
        nonlocal depth
        pending = sum(t <= ticks for t in arrivals[index - 1:])
        depth = max(depth, pending)
        assert 1 <= pending <= 4, (name, index, pending)

    def pins(cpu, access, addr, size, val, user):
        # Core 1 must not look at /ROMSEL before it settles. The pin
        # synchronizer cancels out with the one that detected M2. `ticks`
        # already charges both clocks of this load.
        nonlocal earliest
        if cycles[index - 1][1] is None:
            earliest = min(earliest, sm0 + ticks - 2 - arrivals[index - 1])

    def reply(cpu, access, addr, size, val, user):
        i = index - 1
        replies.append((i, val & 255))
        latency = ticks - arrivals[i]
        stage = int(i >= game_start)
        if stage and mapper in (1, 4, 19, 20, 24, 26, 69) and 0x6000 <= cycles[i][0] < 0x8000:
            stage = 2
        if stage and not mapper and 0x5000 <= cycles[i][0] < 0x8000:
            stage = 3
        # The Disk System registers are looked up after the memory. The CPU
        # takes the data at the end of M2, about 350 ns after it rose.
        limit = cap
        if stage and mapper == 20 and 0x4030 <= cycles[i][0] < 0x4098:
            stage, limit = 3, 31
        if stage and mapper == 19 and 0x4800 <= cycles[i][0] < 0x6000:
            stage, limit = 3, 31
        # Unlike the static RXF-to-TXF check, this includes the two
        # instructions leaving the FSTAT spin loop and any queued work.
        worst[stage] = max(worst[stage], latency)
        assert latency <= limit, (name, period, phase, i, hex(cycles[i][0]), latency)

    cpu.ctl_flush_tb()
    hooks = [cpu.hook_add(UC_HOOK_CODE, count),
             cpu.hook_add(UC_HOOK_MEM_READ, poll, begin=FSTAT, end=FSTAT),
             cpu.hook_add(UC_HOOK_MEM_READ, dequeue, begin=RXF, end=RXF),
             cpu.hook_add(UC_HOOK_MEM_READ, pins, begin=GPIO_IN, end=GPIO_IN),
             cpu.hook_add(UC_HOOK_MEM_WRITE, reply, begin=TXF, end=TXF)]
    expected = [(i, value) for i, (_, _, value) in enumerate(cycles) if value is not None]
    for period in (83, 84):
        for phase in range(5):
            cpu.context_restore(context)
            for base, data in regions:
                cpu.mem_write(base, data)
            ticks = end = index = 0
            replies = []
            arrivals = [20 + phase + i * period + (36 if v is not None else 0)
                        for i, (_, v, _) in enumerate(cycles)]
            cpu.emu_start(cpu.reg_read(UC_ARM_REG_PC) | 1, STOP, count=100 * len(cycles) + 500)
            assert index == len(cycles) and replies == expected, (name, replies, expected)
            assert all(worst[:2]), "Each stage needs at least one PRG read"
    for hook in hooks:
        cpu.hook_del(hook)
    ns = [BUF_IN_NS + BUS_SW_NS + (SYNC_CYC + sm0 + sm1 + n) * NS_PER_CYC for n in worst]
    settled = earliest * NS_PER_CYC
    assert settled >= ROMSEL_NS + BUF_IN_NS, (name, settled)
    assert max(ns[:3]) <= cap_ns and ns[3] <= (270 if mapper in (19, 20) else cap_ns), ns
    assert depth <= 2, (name, depth)
    ram = f", RAM {ns[2]:.1f} ns" if worst[2] else ""
    if worst[3]:
        ram += f", registers{'' if mapper else ' and PRG page 3'} {ns[3]:.1f} ns"
    print(f"[PASS] {name}: loader {ns[0]:.1f} ns, game {ns[1]:.1f} ns{ram}, RX FIFO peak {depth}/4")


def check_native_stream():
    fc = Cartridge(legacy=False)
    cycles = [(0xFFFC, None, 0), (0xFFFD, None, 0xE0), (0xE100, None, 1)]
    cycles += [(0x5025, 0xA5, None)] + [(a, None, None) for a in
              (0x205, 0x206, 0x206, 0x207, 0x207, 0x208, 0x209)]
    game_start = len(cycles)
    cycles += [(0xFFFC, None, 4), (0xFFFD, None, 4)]
    # Back-to-back absolute stores fetched from PRG, including an
    # opcode/operand fetch straddling the $9FFF/$A000 page boundary.
    for addr, val in [(0x5020, 63), (0x5021, 3), (0x5022, 0x87),
                      (0x5023, 0xFF), (0x5024, 3), (0x8000, 2), (0x5024, 0)]:
        cycles += [(addr, val, None), (0x9FFF, None, 1), (0xA000, None, 2), (0xA001, None, 2)]
    # Late native sound stores, then a tight polling loop with PRG fetches.
    for addr, val in [(0x5200, 128), (0x5153, 3), (0x5154, 77), (0x5148, 0),
                      (0x5149, 0), (0x514A, 6), (0x5131, 3), (0x5130, 1),
                      (0x5120, 0), (0x5124, 4), (0x5123, 130)]:
        cycles += [(addr, val, None)] + [(0x8000, None, 1)] * 3
    for addr, val in [(0x5123, 130), (0x5100, 1)]:
        cycles += [(addr, None, val)] + [(0x8000, None, 1)] * 3
    # Every other readable page: PRG page 3, system registers and voices.
    # A late reply also collides with the opcode fetch that follows it.
    for addr, val in [(0x6000, 0), (0x7FFF, 0), (0x5000, 1), (0x5001, 0),
                      (0x5011, 0), (0x50FF, 0), (0x5200, 0), (0x52FF, 0),
                      (0x4FFF, None), (0x5300, 0), (0x5FFF, 0)]:
        cycles += [(addr, None, val)] + [(0x8000, None, 1)] * 3
    # Bank switch stores: the fetches after them must stay on time.
    for addr, val in [(0x5012, 5), (0x5010, 7), (0x5011, 0x80)]:
        cycles += [(addr, val, None)] + [(0x8000, None, 1)] * 3
    # Stores to RAM, the PPU and the APU, and the three interrupt pushes,
    # must not delay the fetch that follows them either.
    for addr in (0x0000, 0x0209, 0x2000, 0x4010, 0x4017, 0x6000):
        cycles += [(addr, 0x5A, None)] + [(0x8000, None, 1)] * 3
    cycles += [(0x01FF - i, 0xE0, None) for i in range(3)] + [(0xFFFE, None, 4)]
    cycles += [(0x8000, None, 1)] * 6 + [(0xA000, None, 7)]
    check_bus_stream(fc, 0, cycles, game_start)


def check_write_timing():
    # Trace actual Thumb branches between FIFO polls. Model memory ops as
    # two clocks, push/pop as 1+n and nonsequential fetches as one extra.
    # These are service-time estimates, excluding physical bus contention.
    fc = Cartridge()
    cpu = fc.cpu
    decoder = Cs(CS_ARCH_ARM, CS_MODE_THUMB | CS_MODE_MCLASS)
    clocks = next_pc = 0
    spans = []

    def instruction(cpu, pc, size, user):
        nonlocal clocks, next_pc
        ins = next(decoder.disasm(cpu.mem_read(pc, size), pc))
        op = ins.mnemonic.split(".")[0]
        clocks += 1 + (pc != next_pc) + op.startswith(("ldr", "str"))
        if op in ("push", "pop"):
            clocks += ins.op_str.count(",") + 1
        next_pc = pc + size

    def poll(cpu, access, addr, size, val, user):
        nonlocal clocks
        spans.append(clocks)
        clocks = 0
        if len(spans) == 4:
            cpu.emu_stop()
            return
        fc.put(RXF, (write, 0x03000000, 0x03000001)[len(spans) - 1])
        fc.put(FSTAT, 0)

    cpu.ctl_flush_tb()
    cpu.hook_add(UC_HOOK_CODE, instruction)
    cpu.hook_add(UC_HOOK_MEM_READ, poll, begin=FSTAT, end=FSTAT)
    worst = [0, 0, 0]
    # Enable CNROM before timing both ends of the PRG write window.
    for reg in (0x5020, 0x5021, 0x5022, 0x5023, 0x5024, 0x8000, 0xFFFF):
        for data in (0, 1, 2, 0xFF, 3):
            write = 0x02000000 | (reg ^ 0x8000) | (data << 16)
            spans.clear()
            cpu.emu_start(cpu.reg_read(UC_ARM_REG_PC) | 1, STOP, count=400)
            assert len(spans) == 4
            # 83 whole clocks per M2 period, minus 36 for late writes.
            for i, limit in enumerate((47, 83, 83)):
                worst[i] = max(worst[i], spans[i + 1])
                assert worst[i] <= limit, (reg, data, spans, limit)
    print(f"[PASS] CHR latch/prepare/publish poll intervals (modeled clocks): {worst}")


def check_pio_install(fc):
    # Compare the compiled cold-start writes with the program exercised
    # by the cycle model. SM2/3 must stay off for native and USB games.
    from test_cartridge_bus import build_fc_pio
    cpu = fc.cpu
    saved = cpu.context_save()
    cpu.reg_write(UC_ARM_REG_LR, STOP | 1)
    cpu.emu_start(fc.address("init_pio_fc_bus") | 1, STOP, count=40000)
    assert cpu.reg_read(UC_ARM_REG_PC) == STOP
    cpu.context_restore(saved)
    base = 0x50200000
    assert int.from_bytes(cpu.mem_read(base, 4), "little") == 3
    mem = struct.unpack("<32I", cpu.mem_read(base + 0x48, 128))
    _, _, edge, counter = build_fc_pio()
    assert list(mem) == edge.mem
    for i, sm in enumerate((edge, counter), start=2):
        clk, ctrl, shift, _, pc, pins = struct.unpack("<6I", cpu.mem_read(base + 0xC8 + i * 24, 24))
        assert clk == 1 << 16 and pc == sm.pc
        assert ctrl == (sm.jmp_pin << 24) | (sm.wrap_top << 12) | (sm.wrap_bottom << 7)
        assert shift == sm.out_shiftdir_right << 19 and pins == (sm.in_base << 15) | ((sm.out_count & 31) << 20) | sm.out_base
    print("[PASS] Compiled FC PIO installation and inactive MMC3 state machines")


def main():
    fc = Cartridge()
    check_pio_install(fc)
    banks = list(range(8))
    fc.check(banks, 0)
    for page in range(5):
        for offset in (0, 8191):
            assert fc.cycle(0x6000 + 8192 * page + offset) == page
    for mode in range(4):
        fc.write(0x5021, mode | 0xFC)
        fc.check(banks, mode)
        for page in range(64):
            fc.write(0x5020, page | 0xC0)
            banks = list(range(page * 8, page * 8 + 8))
            fc.check(banks, mode)
        for slot in range(8):
            for bank in (0, 255, 256, 511, 93 + slot):
                fc.write(0x5022, slot | ((bank >> 8) << 7))
                assert not fc.stores
                fc.write(0x5023, bank & 255)
                assert fc.stores == list(range(TABLE, TABLE + 16, 4))
                banks[slot] = bank
                fc.check(banks, mode)
    # Native PRG writes must not disturb a custom layout. Mode changes
    # alone also preserve the current mapping and CIRAM configuration.
    fc.write(0x8000, 1)
    assert not fc.stores
    fc.check(banks, mode)
    fc.write(0x5024, 3)
    fc.check(banks, mode)
    for mode in range(4):
        fc.write(0x5021, mode)
        for addr in (0x8000, 0x8001, 0x9FFF, 0xA002, 0xC003, 0xE000, 0xFFFF):
            for data in (0xFC, 1, 0x82, 0xFF):
                fc.write(addr, data)
                first = (data & 3) * 8
                banks = list(range(first, first + 8))
                fc.check(banks, mode)
                assert fc.cycle(addr) == (addr >> 13) - 3
    fc.write(0x7FFF, 0)
    fc.check(banks, mode)
    for disabled in (0, 0x83):
        fc.write(0x5024, disabled)
        fc.write(0xFFFF, 0)
        assert not fc.stores
        fc.check(banks, mode)
    for page in range(3, 7):
        for reg, val in ((0x5012, page), (0x5010, 7), (0x5011, 0x80)):
            fc.cycle(reg, val)
            fc.cycle(0xE000)  # the next fetch lets Core 1 apply the store
        # Each step follows one CPU response.
        assert [fc.cycle(0x5011) for _ in range(7)] == [0x80] * 6 + [0]
        assert fc.cycle(0x5000) == 1
        assert fc.cycle(page * 8192) == 7
        assert fc.cycle(0xFFFC) == 4
    check_native_stream()
    check_write_timing()
    print("[PASS] Compiled FC mapper, PRG reads and atomic slot updates")


if __name__ == "__main__":
    main()
