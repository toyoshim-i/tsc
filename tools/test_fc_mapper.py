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
STOP = 0x2000FF00


class Cartridge:
    def __init__(self, legacy=True):
        self.cpu = cpu = Uc(UC_ARCH_ARM, UC_MODE_THUMB | UC_MODE_MCLASS)
        for base, length in [(0x10000000, 0x100000), (0x20000000, 0x82000),
                             (0x50000000, 0x1000), (0x50200000, 0x1000), (0x50300000, 0x1000)]:
            cpu.mem_map(base, length)
        with FW.with_suffix(".elf").open("rb") as f:
            for segment in ELFFile(f).iter_segments():
                cpu.mem_write(segment["p_vaddr"], segment.data())
        symbols = FW.with_suffix(".sym").read_text()

        def address(fn):
            return int(re.search(rf"^([0-9A-Fa-f]+) .*__{fn}_\d+$", symbols, re.M)[1], 16)

        self.address = address
        cpu.reg_write(UC_ARM_REG_SP, 0x20081FFC)
        cpu.reg_write(UC_ARM_REG_R9, 0x20080000)
        cpu.reg_write(UC_ARM_REG_LR, STOP | 1)
        cpu.hook_add(UC_HOOK_MEM_WRITE, self.on_write, begin=0x50000000, end=0x503001FF)
        cpu.hook_add(UC_HOOK_MEM_READ, self.on_rx, begin=RXF, end=RXF)
        self.stores = []
        for page in range(8):
            cpu.mem_write(0x10040000 + page * 8192, bytes([page]) * 8192)
        for fn in ("init_chr", "init_stage1_boot_stub", "load_initial_prg_rom"):
            cpu.emu_start(address(fn) | 1, STOP, count=2000)
            assert cpu.reg_read(UC_ARM_REG_PC) == STOP, fn
        self.put(FSTAT, 256)
        cpu.emu_start(address("core1_trampoline") | 1, STOP, count=100)
        assert self.cycle(0xFFFC) == 0 and self.cycle(0xFFFD) == 0xE0
        assert self.cycle(0xE100) == 1
        if legacy:
            self.cycle(0x5025, 0xA5)  # loader exits from internal RAM

    def put(self, addr, val):
        self.cpu.mem_write(addr, struct.pack("<I", val))

    def on_write(self, cpu, access, addr, size, val, user):
        if addr == 0x5000008C:
            src, dst, count = struct.unpack("<III", cpu.mem_read(0x50000080, 12))
            cpu.mem_write(dst, bytes(cpu.mem_read(src, count)))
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
        return self.response

    def write(self, reg, val):
        self.stores.clear()
        assert self.cycle(reg, val) is None
        assert self.cycle(0x8000) == 1
        assert not self.stores
        assert self.cycle(0x8001) == 1

    def check(self, banks, mode):
        words = struct.unpack("<8H", self.cpu.mem_read(TABLE, 16))
        for slot, word in enumerate(words):
            nt = (slot & 1, (slot >> 1) & 1, 0, 1)[mode]
            assert word == (banks[slot] << 1) | nt, (slot, word, banks, mode)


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


def main():
    fc = Cartridge()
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
        fc.cycle(0x5012, page)
        fc.cycle(0x5010, 7)
        fc.cycle(0x5011, 0x80)
        assert fc.cycle(page * 8192) == 7
        assert fc.cycle(0xFFFC) == 4
    check_write_timing()
    print("[PASS] Compiled FC mapper, PRG reads and atomic slot updates")


if __name__ == "__main__":
    main()
