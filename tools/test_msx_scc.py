"""Verify compiled MSX SCC (051649) audio, PIO1 PSG snooping, stereo panning, reverb, Flash store, and MIDI switch."""
import math
from pathlib import Path
import re
import struct
import sys

from capstone import Cs, CS_ARCH_ARM, CS_MODE_MCLASS, CS_MODE_THUMB
from elftools.elf.elffile import ELFFile
from unicorn import UC_ARCH_ARM, UC_HOOK_CODE, UC_HOOK_MEM_READ, UC_HOOK_MEM_WRITE, UC_MODE_MCLASS, UC_MODE_THUMB, Uc
from unicorn.arm_const import (
    UC_ARM_REG_LR, UC_ARM_REG_PC, UC_ARM_REG_R0, UC_ARM_REG_R1,
    UC_ARM_REG_R2, UC_ARM_REG_R3, UC_ARM_REG_R9, UC_ARM_REG_SP,
)

sys.path.insert(0, str(Path(__file__).parent))
from msx_upload import PAN_PRESETS, encode_msx, parse_pan
from test_cartridge_bus import PioSM, parse_u32_array

ROOT = Path(__file__).resolve().parents[1]
ELF = ROOT / "target/aun-rp2350b-msx/rp2350b_msx.elf"
STOP = 0x20080FFC
USB = 0x50110000
RAM = 0x50100000
DMA_CH6_WRITE = 0x50000184
OUT = 0x2007E000

PAN_GAIN = [round(256.0 * math.sqrt(2.0) * math.sin(i * math.pi / 256.0)) for i in range(129)]


def load_elf():
    syms = {}
    segs = []
    with ELF.open("rb") as f:
        elf = ELFFile(f)
        for seg in elf.iter_segments():
            if seg["p_type"] == "PT_LOAD" and seg["p_filesz"]:
                segs.append((seg["p_paddr"], seg["p_vaddr"], seg.data()))
        symtab = elf.get_section_by_name(".symtab")
        for sym in symtab.iter_symbols():
            if sym.name and "__bb" not in sym.name:
                syms[sym.name] = sym["st_value"] & ~1
    return syms, segs


SYMS, SEGS = load_elf()


def find_fn(suffix):
    pat = re.compile(rf"(?:^|__){re.escape(suffix)}_\d+$")
    matches = [addr for name, addr in SYMS.items() if pat.search(name)]
    assert len(matches) == 1, f"expected 1 match for {suffix}, got {matches} ({[n for n in SYMS if suffix in n]})"
    return matches[0]


class MsxDevice:
    def __init__(self, flash_rom=None, flash_meta=None):
        u = self.cpu = Uc(UC_ARCH_ARM, UC_MODE_THUMB | UC_MODE_MCLASS)
        for addr, size in [
            (0x00000000, 0x1000),
            (0x10000000, 0x400000),
            (0x14000000, 0x1000000),
            (0x20000000, 0x82000),
            (0x40020000, 0x1000),
            (0x400D0000, 0x1000),
            (0x400E0000, 0x1000),
            (0x50000000, 0x1000),
            (0x50100000, 0x11000),
            (0x50200000, 0x1000),
            (0x50300000, 0x1000),
            (0xD0000000, 0x1000),
            (0xE000E000, 0x1000),
        ]:
            u.mem_map(addr, size)
        u.mem_write(0x10040000, flash_rom or b"\xff" * 0x200000)
        u.mem_write(0x14040000, flash_rom or b"\xff" * 0x200000)
        u.mem_write(0x103FF000, flash_meta or b"\xff" * 0x1000)
        u.mem_write(0x143FF000, flash_meta or b"\xff" * 0x1000)
        for paddr, vaddr, data in SEGS:
            u.mem_write(paddr, data)
            if vaddr != paddr:
                u.mem_write(vaddr, data)
        # BootROM stubs: 0x100 lookup, 0x102 flash_op, 0x104 nop_ok (flush/xip_mode)
        u.mem_write(0x14, struct.pack("<I", 0x01010000))  # LOOKUP @ 0x16 = 0x0101
        u.mem_write(0x100, b"\x70\x47\x70\x47\x70\x47")
        u.hook_add(UC_HOOK_CODE, self._rom, begin=0x100, end=0x105)
        u.mem_write(0x40020008, struct.pack("<I", 0xFFFFFFFF))  # RESETS_RESET_DONE
        u.mem_write(0x400E0810, struct.pack("<I", 1))  # FLASH_LOCK
        # DMA Ch2 memcpy stub: load_initial_msx_rom / load_page
        u.hook_add(UC_HOOK_MEM_WRITE, self._dma_ch2, begin=0x5000008C, end=0x5000008F)
        # RP2350 DMA_ABORT self-clears once channels stop
        u.hook_add(UC_HOOK_MEM_READ, lambda cpu, *a: cpu.mem_write(0x50000464, b"\0\0\0\0"), begin=0x50000464, end=0x50000467)
        # Single-core test: patch Core 1 Flash pause/resume handshakes to immediate BX LR
        for name in ("pause_core1_for_flash", "resume_core1_from_flash"):
            u.mem_write(find_fn(name), b"\x70\x47")

        self.decoder = Cs(CS_ARCH_ARM, CS_MODE_THUMB | CS_MODE_MCLASS)
        self.costs = {}
        self.ticks = self.end = 0

        self.call("init_luts")
        self.call("init_msx_pio")
        self.call("boot")
        self.call("sync_overlay")
        self.call("usb__init")

    def _dma_ch2(self, cpu, access, addr, size, value, user):
        if value & 1:
            src = int.from_bytes(cpu.mem_read(0x50000080, 4), "little")
            dst = int.from_bytes(cpu.mem_read(0x50000084, 4), "little")
            cnt = int.from_bytes(cpu.mem_read(0x50000088, 4), "little")
            width = 1 << ((value >> 2) & 3)
            data = cpu.mem_read(src, cnt * width)
            cpu.mem_write(dst, bytes(data))
            cpu.mem_write(addr, struct.pack("<I", value & ~(1 << 26)))

    def _rom(self, cpu, pc, size, user):
        r0, r1, r2, r3 = [cpu.reg_read(r) for r in (UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2, UC_ARM_REG_R3)]
        if pc == 0x100:
            cpu.reg_write(UC_ARM_REG_R0, 0x103 if r0 == 0x4F46 else 0x105)
        elif pc == 0x102:
            flags, addr, n, buf = r0, r1, r2, r3
            if flags == 0x100:
                fill = b"\xff" * n
                self._store(addr, fill)
            else:
                data = bytes(cpu.mem_read(buf, n))
                self._store(addr, data)
            cpu.reg_write(UC_ARM_REG_R0, 0)
        else:
            cpu.reg_write(UC_ARM_REG_R0, 0)

    def _store(self, addr, data):
        if addr < 0x10400000:
            self.cpu.mem_write(addr, data)
        self.cpu.mem_write(addr + 0x04000000, data)

    def _count(self, cpu, pc, size, user):
        if pc not in self.costs:
            ins = next(self.decoder.disasm(cpu.mem_read(pc, size), pc))
            op = ins.mnemonic.split(".")[0]
            cost = 1 + op.startswith(("ldr", "str"))
            if op in ("push", "pop", "ldm", "stm"):
                cost += ins.op_str.count(",") + 1
            self.costs[pc] = 12 if op in ("udiv", "sdiv") else cost
        self.ticks += self.costs[pc] + (pc != self.end)
        self.end = pc + size

    def call(self, name, *args, timed=False):
        addr = find_fn(name)
        u = self.cpu
        saved = u.context_save()
        u.reg_write(UC_ARM_REG_R9, 0x20080000)
        u.reg_write(UC_ARM_REG_SP, 0x20081000)
        u.reg_write(UC_ARM_REG_LR, STOP | 1)
        for reg, val in zip((UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2, UC_ARM_REG_R3), args):
            u.reg_write(reg, val)
        self.ticks = self.end = 0
        if timed:
            u.ctl_flush_tb()
        hook = u.hook_add(UC_HOOK_CODE, self._count) if timed else None
        u.emu_start(addr | 1, STOP, count=20_000_000)
        assert u.reg_read(UC_ARM_REG_PC) == STOP, f"{name} did not return (pc={u.reg_read(UC_ARM_REG_PC):#x})"
        if hook is not None:
            u.hook_del(hook)
            u.ctl_flush_tb()
        u.context_restore(saved)
        return self.ticks

    def ctrl_transfer(self, bm, req, val, idx, length=0):
        self.cpu.mem_write(RAM, struct.pack("<BBHHH", bm, req, val, idx, length))
        self.cpu.mem_write(USB + 0x50, struct.pack("<I", 1 << 17))
        self.cpu.mem_write(USB + 0x58, struct.pack("<I", 0))
        self.call("poll_common")
        self.call("sync_overlay")
        reply = int.from_bytes(self.cpu.mem_read(RAM + 128, 4), "little")
        size = reply & 1023
        assert (reply & 0xFC00) == 0xA400, f"USB request stalled/failed: req={req:#x} val={val:#x} reply={reply:#x}"
        # Simulate EP0 status/IN completion (bs & 1) for SWITCH / NEXT_ADDR
        self.cpu.mem_write(USB + 0x50, struct.pack("<I", 0))
        self.cpu.mem_write(USB + 0x58, struct.pack("<I", 1))
        self.call("poll_common")
        self.call("sync_overlay")
        return bytes(self.cpu.mem_read(RAM + 256, size))

    def upload(self, header, data, reverb=0, pan=None):
        pan_bytes = header[16:24] if pan is None else bytes(v + 1 for v in pan)
        header = header[:12] + bytes([reverb]) + header[13:16] + pan_bytes + header[24:]
        self.ctrl_transfer(0x00, 0x09, 1, 0, 0)
        self.ctrl_transfer(0x41, 0x52, 0, 0, 0)
        self.write(header + data)
        self.call("sync_overlay")
        st = struct.unpack("<4sII", self.ctrl_transfer(0xC1, 0x51, 0, 0, 12))
        assert st == (b"TSC1", 2, len(data)), st

    def write(self, data):
        for i in range(0, len(data), 64):
            self.cpu.mem_write(RAM + 0x180, data[i:i + 64])
            self.cpu.mem_write(RAM + 35 * 4, struct.pack("<I", 64))
            self.cpu.mem_write(USB + 0x50, struct.pack("<I", 0))
            self.cpu.mem_write(USB + 0x58, struct.pack("<I", 8))
            self.call("poll_common")

    def diag(self):
        return struct.unpack("<16I", self.ctrl_transfer(0xC1, 0x53, 0, 0, 64))


def check_psg_pio_snooper():
    """Verify PIO1 SM0 captures Z80 OUT ($A0/$A1) with skew tolerance and ignores reads/idle."""
    src = (ROOT / "aun/msx/psg.aun").read_text()
    mem = parse_u32_array(src, "SNOOP_PROG")
    sm = PioSM(name="psg", mem=mem, pc=0, wrap_bottom=0, wrap_top=4,
               in_base=0, jmp_pin=27, autopush=True, push_thresh=32)

    def pins(port, data, wr=1, iorq=1, mreq=1, reset=1):
        return (port & 0xFF) | ((data & 0xFF) << 16) | (mreq << 25) | (wr << 27) | (reset << 28) | (iorq << 30)

    # 1. Unmodified Rev 1 (GPIO 30 pulled High): never captures even during /WR low.
    for _ in range(40):
        sm.step(pins(0xA0, 0x07, wr=0, iorq=1, mreq=0))
    assert not sm.rx_fifo

    # 2. I/O READ (/IORQ=0, /WR=1): never captures.
    for _ in range(40):
        sm.step(pins(0xA2, 0x55, wr=1, iorq=0, mreq=1))
    for _ in range(10):
        sm.step(pins(0xA2, 0x55, wr=1, iorq=1, mreq=1))
    assert not sm.rx_fifo

    # 3. I/O WRITE with /IORQ falling 3 cycles BEFORE /WR: captures exact port & data once.
    for _ in range(3):
        sm.step(pins(0xA0, 0x08, wr=1, iorq=0, mreq=1))
    for _ in range(30):
        sm.step(pins(0xA0, 0x08, wr=0, iorq=0, mreq=1))
    for _ in range(5):
        sm.step(pins(0xA0, 0x08, wr=1, iorq=1, mreq=1))
    assert len(sm.rx_fifo) == 1
    w0 = sm.rx_fifo.pop(0)
    assert (w0 & 0x5A000000) == 0x12000000 and (w0 & 0xFF) == 0xA0 and ((w0 >> 16) & 0xFF) == 0x08

    # 4. I/O WRITE with /WR falling BEFORE /IORQ: captures exact port & data once.
    for _ in range(3):
        sm.step(pins(0xA1, 0x0F, wr=0, iorq=1, mreq=1))
    for _ in range(30):
        sm.step(pins(0xA1, 0x0F, wr=0, iorq=0, mreq=1))
    for _ in range(5):
        sm.step(pins(0xA1, 0x0F, wr=1, iorq=1, mreq=1))
    assert len(sm.rx_fifo) == 1
    w1 = sm.rx_fifo.pop(0)
    assert (w1 & 0x5A000000) == 0x12000000 and (w1 & 0xFF) == 0xA1 and ((w1 >> 16) & 0xFF) == 0x0F


def check_scc_and_psg():
    assert parse_pan("standard") == PAN_PRESETS["standard"]
    assert parse_pan("wide") == PAN_PRESETS["wide"]
    assert parse_pan("bass-center") == PAN_PRESETS["bass-center"]
    assert parse_pan("mono") == PAN_PRESETS["mono"]
    assert parse_pan("C,L20,R20,L40,R40") == [64, 51, 77, 38, 90, 45, 64, 83]

    # Build a valid 64 KiB Konami SCC ROM.
    rom = b"AB\x10\x40" + bytes(12) + b"\x32\x00\x50\x32\x00\x70\x32\x00\x90\x32\x00\xB0"
    rom += bytes(65536 - len(rom))
    header, data, mapper, _ = encode_msx(rom, "auto")
    assert mapper == "scc"

    custom_pan = [0, 128, 64, 32, 96, 0, 64, 128]
    dev = MsxDevice()
    dev.upload(header, data, reverb=2, pan=custom_pan)

    # Verify Flash persistence across cold reboot.
    reloaded = MsxDevice(
        bytes(dev.cpu.mem_read(0x10040000, 0x200000)),
        bytes(dev.cpu.mem_read(0x103FF000, 0x1000)),
    )
    assert (reloaded.diag()[1] & 0xFF) == 2  # MAPPER_MODE == 2 (SCC)
    # In game mode, USB config descriptor is vendor-only (25 bytes, 1 interface).
    cfg_game = reloaded.ctrl_transfer(0x80, 0x06, 0x0200, 0, 25)
    assert cfg_game[2] == 25 and cfg_game[4] == 1, cfg_game[:9]

    # Helper to push SCC register writes through handle_msx_write (Core 1 mapper path!).
    def bus_write(d, addr, val):
        # /RESET=1 (bit 28), /WR=0 (bit 27), /RD=1 (bit 26), /MREQ=0 (bit 25)
        word = (addr & 0xFFFF) | ((val & 0xFF) << 16) | (1 << 28) | (1 << 26)
        d.call("handle_msx_write", word)

    # Activate SCC via $9000 = 0x3F and load waveforms (ch0..3; ch4 shares ch3!).
    bus_write(reloaded, 0x9000, 0x3F)
    square = [120 if i < 16 else -120 for i in range(32)]
    saw = [i * 8 - 128 for i in range(32)]
    for i in range(32):
        bus_write(reloaded, 0x9800 + i, square[i] & 0xFF)      # ch 0
        bus_write(reloaded, 0x9820 + i, square[i] & 0xFF)      # ch 1
        bus_write(reloaded, 0x9840 + i, saw[i] & 0xFF)         # ch 2
        bus_write(reloaded, 0x9860 + i, square[i] & 0xFF)      # ch 3 & ch 4 shared

    # 1. Exact pitch check on SCC Ch 0 (period = 253 -> 3579545 / (32 * 254) = 440.40 Hz).
    #    Also check Ch 0 hard-L pan (custom_pan[0] = 0 -> L strong, R exact 0).
    bus_write(reloaded, 0x9880, 253)
    bus_write(reloaded, 0x9881, 0)
    bus_write(reloaded, 0x988A, 15)  # vol 0 = 15
    bus_write(reloaded, 0x988F, 0x01)  # enable ch 0 only

    mono_samples, l_samples, r_samples = [], [], []
    worst_scc = 0
    for _ in range(400):
        ticks = reloaded.call("render_scc", OUT, OUT + 128, OUT + 256, timed=True)
        worst_scc = max(worst_scc, ticks)
        mono_samples += struct.unpack("<16h", reloaded.cpu.mem_read(OUT, 32))
        l_samples += struct.unpack("<16i", reloaded.cpu.mem_read(OUT + 128, 64))
        r_samples += struct.unpack("<16i", reloaded.cpu.mem_read(OUT + 256, 64))
    assert max(map(abs, mono_samples)) > 4000
    assert max(map(abs, l_samples)) > 4000 and all(v == 0 for v in r_samples)
    s = mono_samples[3200:]
    xs = [i for i in range(1, len(s)) if s[i - 1] <= 0 < s[i]]
    measured_hz = 48000.0 * (len(xs) - 1) / (xs[-1] - xs[0])
    expected_hz = 3579545.0 / (32.0 * 254.0)
    assert abs(measured_hz - expected_hz) / expected_hz < 0.001, (measured_hz, expected_hz)

    # 2. Check Ch 1 hard-R (pan=128) and Ch 4 sharing Ch 3 waveform (0x9860..0x987F) + worst-case 5ch clocks.
    bus_write(reloaded, 0x9882, 180)
    bus_write(reloaded, 0x9883, 0)
    bus_write(reloaded, 0x988B, 15)
    bus_write(reloaded, 0x988F, 0x02)  # ch 1 only
    for _ in range(360):
        reloaded.call("render_scc", OUT, OUT + 128, OUT + 256)
    l1 = struct.unpack("<16i", reloaded.cpu.mem_read(OUT + 128, 64))
    r1 = struct.unpack("<16i", reloaded.cpu.mem_read(OUT + 256, 64))
    assert all(v == 0 for v in l1) and max(map(abs, r1)) > 4000

    # Enable all 5 channels at high pitch (period=10) for worst-case clocks.
    for ch in range(5):
        bus_write(reloaded, 0x9880 + ch * 2, 10)
        bus_write(reloaded, 0x9881 + ch * 2, 0)
        bus_write(reloaded, 0x988A + ch, 15)
    bus_write(reloaded, 0x988F, 0x1F)
    for _ in range(10):
        worst_scc = max(worst_scc, reloaded.call("render_scc", OUT, OUT + 128, OUT + 256, timed=True))
    # Verify Ch 4 alone produces audio from shared $9860..$987F waveform
    bus_write(reloaded, 0x9888, 200)
    bus_write(reloaded, 0x9889, 0)
    bus_write(reloaded, 0x988E, 15)
    bus_write(reloaded, 0x988F, 0x10)  # ch 4 only
    for _ in range(4):
        reloaded.call("render_scc", OUT, OUT + 128, OUT + 256)
    m4 = struct.unpack("<16h", reloaded.cpu.mem_read(OUT, 32))
    assert max(map(abs, m4)) > 4000

    # 3. Verify live 0x5A pan update moves Ch 0 from hard-L (0) to hard-R (128).
    reloaded.ctrl_transfer(0x41, 0x5A, (0 << 8) | 128, 0, 0)
    bus_write(reloaded, 0x988F, 0x01)
    for _ in range(360):
        reloaded.call("render_scc", OUT, OUT + 128, OUT + 256)
    l0r = struct.unpack("<16i", reloaded.cpu.mem_read(OUT + 128, 64))
    r0r = struct.unpack("<16i", reloaded.cpu.mem_read(OUT + 256, 64))
    assert all(v == 0 for v in l0r) and max(map(abs, r0r)) > 4000

    # 4. Verify reverb persistence (preset 2 was uploaded) + live 0x56 change.
    def reverb_tail(d):
        dry = struct.pack("<16i", *[8000 if n < 8 else 0 for n in range(16)])
        zero = bytes(64)
        samples = []
        for blk in range(160):
            buf = dry if blk == 0 else zero
            d.cpu.mem_write(OUT, buf)
            d.cpu.mem_write(OUT + 128, buf)
            d.call("effect_block", OUT, OUT + 128, OUT + 256, OUT + 320)
            if blk:
                samples += struct.unpack("<16h", d.cpu.mem_read(OUT + 256, 32))
        return sum(x * x for x in samples)

    e_rev2 = reverb_tail(reloaded)
    assert e_rev2 > 0
    reloaded.ctrl_transfer(0x41, 0x56, 0, 0, 0)
    assert reverb_tail(reloaded) == 0

    # 5. Verify PSG DMA ring drain + stereo panning (slot 5=hard L, slot 6=center, slot 7=hard R) + pitch.
    psg_ring = int.from_bytes(reloaded.cpu.mem_read(DMA_CH6_WRITE, 4), "little")
    assert psg_ring % 1024 == 0
    psg_pos = 0

    def psg_out(reg, val):
        nonlocal psg_pos
        for port, byte in ((0xA0, reg), (0xA1, val)):
            word = port | (byte << 16) | (1 << 28) | (1 << 25)  # /RESET=1, /MREQ=1, /WR=0, /IORQ=0
            reloaded.cpu.mem_write(psg_ring + (psg_pos % 256) * 4, struct.pack("<I", word))
            psg_pos += 1
        reloaded.cpu.mem_write(DMA_CH6_WRITE, struct.pack("<I", psg_ring + (psg_pos % 256) * 4))

    # Ch A (slot 5, pan=0 hard L) at period=254 (440.40 Hz), Ch B/C off; regs 14/15 ignored.
    psg_out(7, 0x3E)
    psg_out(0, 254)
    psg_out(1, 0)
    psg_out(8, 15)
    psg_out(14, 0xAA)  # joystick port, must be ignored
    psg_out(15, 0x55)

    psg_l, psg_r = [], []
    worst_psg = 0
    for _ in range(400):
        reloaded.cpu.mem_write(OUT + 128, bytes(256))
        worst_psg = max(worst_psg, reloaded.call("render_psg", OUT + 128, OUT + 256, timed=True))
        psg_l += struct.unpack("<16i", reloaded.cpu.mem_read(OUT + 128, 64))
        psg_r += struct.unpack("<16i", reloaded.cpu.mem_read(OUT + 256, 64))
    assert max(map(abs, psg_l)) > 3000 and all(v == 0 for v in psg_r)
    sp = psg_l[3200:]
    xp = [i for i in range(1, len(sp)) if sp[i - 1] <= 0 < sp[i]]
    psg_hz = 48000.0 * (len(xp) - 1) / (xp[-1] - xp[0])
    psg_exp = 1789773.0 / (16.0 * 254.0)
    assert abs(psg_hz - psg_exp) / psg_exp < 0.001, (psg_hz, psg_exp)

    # Worst-case PSG clocks (all 3 tone + noise + fast envelope)
    for r, v in ((0, 1), (1, 0), (2, 1), (3, 0), (4, 1), (5, 0), (6, 1), (7, 0), (8, 31), (9, 31), (10, 31), (11, 1), (12, 0), (13, 14)):
        psg_out(r, v)
    for _ in range(10):
        reloaded.cpu.mem_write(OUT + 128, bytes(256))
        worst_psg = max(worst_psg, reloaded.call("render_psg", OUT + 128, OUT + 256, timed=True))

    # 6. Verify 0x41/0x55 temporarily switches SCC cartridge to USB-MIDI composite mode
    #    while keeping Flash metadata intact (cold reboot restores SCC game mode).
    reloaded.ctrl_transfer(0x41, 0x55, 0, 0, 0)
    # The game may still run. Its SCC writes must not reach the synth registers.
    hits = []
    hook = reloaded.cpu.hook_add(UC_HOOK_CODE, lambda *a: hits.append(1), begin=find_fn("chip_write_reg"), end=find_fn("chip_write_reg"))
    bus_write(reloaded, 0x988F, 0x1F)
    reloaded.call("spsc_drain_to_core")
    reloaded.cpu.hook_del(hook)
    assert not hits
    for _ in range(155):
        reloaded.cpu.mem_write(USB + 0x50, struct.pack("<I", 0))
        reloaded.cpu.mem_write(USB + 0x58, struct.pack("<I", 0))
        reloaded.call("poll_common")
    reloaded.cpu.mem_write(USB + 0x50, struct.pack("<I", 1 << 19))  # BUS_RESET
    reloaded.call("poll_common")
    cfg_midi = reloaded.ctrl_transfer(0x80, 0x06, 0x0200, 0, 64)
    assert cfg_midi[2] == 125 and cfg_midi[4] == 3, cfg_midi[:9]
    # Cold reboot restores SCC game mode from Flash!
    rebooted = MsxDevice(
        bytes(reloaded.cpu.mem_read(0x10040000, 0x200000)),
        bytes(reloaded.cpu.mem_read(0x103FF000, 0x1000)),
    )
    assert (rebooted.diag()[1] & 0xFF) == 2
    cfg_back = rebooted.ctrl_transfer(0x80, 0x06, 0x0200, 0, 25)
    assert cfg_back[2] == 25 and cfg_back[4] == 1, cfg_back[:9]

    print(f"[PASS] MSX SCC (051649) + PIO1 PSG snoop + stereo pan + reverb + Flash persistence + MIDI switch")
    print(f"       modeled clocks/block: SCC worst {worst_scc}, PSG worst {worst_psg}")


if __name__ == "__main__":
    check_psg_pio_snooper()
    print("[PASS] PIO1 SM0 PSG snooper captures OUT ($A0/$A1) with skew tolerance and ignores reads/unmodified Rev 1")
    check_scc_and_psg()
