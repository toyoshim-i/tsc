#!/usr/bin/env python3
"""Cycle-accurate RP2350 PIO v1 & cartridge bus timing regression test suite.

Parses the actual PIO machine code and register configs directly from:
  - aun/msx/bus.aun
  - aun/fc/bus.aun
  - aun/fc/chr.aun
and verifies both functional correctness (skew, writes, refresh, /RESET,
zero-glitch SM1 output, Hi-Z release) and end-to-end timing budgets against
the compiled ARM Thumb-2 assembly (if present in target/).
"""

from __future__ import annotations

import math
import os
import re
import sys
from dataclasses import dataclass, field, replace
from typing import Dict, List, Optional, Tuple

CLK_MHZ = 150.0
NS_PER_CYC = 1000.0 / CLK_MHZ  # 6.6667 ns
BUF_IN_NS = 5.0   # 74LVC245A
SYNC_CYC = 2      # RP2350 2-stage GPIO input synchronizer
BUS_SW_NS = 1.0   # 74CB3T3245
ROMSEL_NS = 38.0  # Famicom M2 rise to /ROMSEL fall (74LS139 maximum)


# ---------------------------------------------------------------------------
# Minimal Cycle-Accurate RP2350 PIO v1 Emulator
# ---------------------------------------------------------------------------
@dataclass
class PioSM:
    name: str
    mem: List[int]
    pc: int = 0
    wrap_bottom: int = 0
    wrap_top: int = 31
    jmp_pin: int = 0
    in_base: int = 0
    out_base: int = 0
    out_count: int = 32
    autopush: bool = False
    push_thresh: int = 32
    in_shiftdir_right: bool = False
    out_shiftdir_right: bool = False

    x: int = 0
    y: int = 0
    isr: int = 0
    isr_bits: int = 0
    osr: int = 0
    osr_bits: int = 0
    delay: int = 0
    tx_fifo: List[int] = field(default_factory=list)
    rx_fifo: List[int] = field(default_factory=list)
    out_pins: int = 0
    out_pindirs: int = 0
    irq_flags: int = 0

    def exec_forced(self, instr: int, gpio_in: int = 0) -> None:
        """Execute a single forced instruction (written to SMx_INSTR)."""
        self._exec_one(instr, gpio_in, forced=True)

    def step(self, gpio_in: int) -> None:
        """Advance state machine by 1 PIO clock cycle."""
        if self.delay > 0:
            self.delay -= 1
            return
        instr = self.mem[self.pc]
        self._exec_one(instr, gpio_in, forced=False)

    def _advance_pc(self) -> None:
        if self.pc == self.wrap_top:
            self.pc = self.wrap_bottom
        else:
            self.pc = (self.pc + 1) & 0x1F

    def _write_pins_field(self, val: int, is_pindirs: bool) -> None:
        mask = ((1 << self.out_count) - 1) if self.out_count < 32 else 0xFFFFFFFF
        v = val & mask
        if is_pindirs:
            self.out_pindirs = v
        else:
            self.out_pins = v

    def _exec_one(self, instr: int, gpio_in: int, forced: bool) -> None:
        op = (instr >> 13) & 0x7
        delay = (instr >> 8) & 0x1F  # side-set unused in our programs
        arg1 = (instr >> 5) & 0x7
        arg2 = instr & 0x1F

        stalled = False
        jumped = False

        if op == 0:  # JMP
            cond = arg1
            target = arg2
            take = False
            if cond == 0:
                take = True
            elif cond == 1:
                take = self.x == 0
            elif cond == 2:
                take = self.x != 0
                self.x = (self.x - 1) & 0xFFFFFFFF
            elif cond == 3:
                take = self.y == 0
            elif cond == 4:
                take = self.y != 0
                self.y = (self.y - 1) & 0xFFFFFFFF
            elif cond == 5:
                take = self.x != self.y
            elif cond == 6:
                take = ((gpio_in >> self.jmp_pin) & 1) != 0
            elif cond == 7:
                take = self.osr_bits < 32
            if take:
                self.pc = target
                jumped = True

        elif op == 1:  # WAIT
            pol = (arg1 >> 2) & 1
            src = arg1 & 3
            idx = arg2
            if src == 0:  # WAIT pol GPIO idx
                level = (gpio_in >> idx) & 1
                if level != pol:
                    stalled = True
            elif src == 2 and pol and idx < 8:  # WAIT 1 IRQ consumes the flag
                stalled = not (self.irq_flags & (1 << idx))
                self.irq_flags &= ~(1 << idx)
            else:
                raise NotImplementedError(f"WAIT src={src} not supported")

        elif op == 2:  # IN
            src = arg1
            bit_count = 32 if arg2 == 0 else arg2
            if src == 0:  # PINS
                raw = (gpio_in >> self.in_base) & 0xFFFFFFFF
            elif src == 1:
                raw = self.x
            elif src == 2:
                raw = self.y
            elif src == 3:
                raw = 0
            else:
                raise NotImplementedError(f"IN src={src} not supported")
            mask = (1 << bit_count) - 1 if bit_count < 32 else 0xFFFFFFFF
            bits = raw & mask
            if self.in_shiftdir_right:
                self.isr = ((self.isr >> bit_count) | (bits << (32 - bit_count))) & 0xFFFFFFFF
            else:
                self.isr = (((self.isr << bit_count) & 0xFFFFFFFF) | bits) & 0xFFFFFFFF
            self.isr_bits = min(32, self.isr_bits + bit_count)
            if self.autopush and self.isr_bits >= self.push_thresh:
                if len(self.rx_fifo) < 4:
                    self.rx_fifo.append(self.isr)
                self.isr = 0
                self.isr_bits = 0

        elif op == 3:  # OUT
            dest = arg1
            bit_count = 32 if arg2 == 0 else arg2
            mask = (1 << bit_count) - 1 if bit_count < 32 else 0xFFFFFFFF
            if self.out_shiftdir_right:
                val = self.osr & mask
                self.osr = (self.osr >> bit_count) & 0xFFFFFFFF
            else:
                val = (self.osr >> (32 - bit_count)) & mask
                self.osr = (self.osr << bit_count) & 0xFFFFFFFF
            self.osr_bits = min(32, self.osr_bits + bit_count)
            if dest == 0:  # PINS
                self._write_pins_field(val, is_pindirs=False)
            elif dest == 1:
                self.x = val
            elif dest == 2:
                self.y = val
            elif dest == 3:  # NULL
                pass
            elif dest == 4:  # PINDIRS
                self._write_pins_field(val, is_pindirs=True)
            else:
                raise NotImplementedError(f"OUT dest={dest} not supported")

        elif instr == 0x8090:  # PIO v1 MOV OSR, RXFIFO[Y]
            self.osr = self.rx_fifo[self.y]
            self.osr_bits = 0

        elif op == 4:  # PUSH / PULL
            is_pull = (arg1 >> 2) & 1
            if_cond = (arg1 >> 1) & 1
            block = arg1 & 1
            if is_pull:
                if self.tx_fifo:
                    self.osr = self.tx_fifo.pop(0)
                    self.osr_bits = 0
                elif block:
                    stalled = True
                else:
                    self.osr = self.x
                    self.osr_bits = 0
            else:
                if len(self.rx_fifo) < 4:
                    self.rx_fifo.append(self.isr)
                    self.isr = 0
                    self.isr_bits = 0
                elif block:
                    stalled = True

        elif op == 5:  # MOV (RP2350 PIO v1: dest 3 = PINDIRS, dest 4 = EXEC)
            dest = arg1
            mop = (arg2 >> 3) & 3
            src = arg2 & 7
            if src == 0:
                val = (gpio_in >> self.in_base) & 0xFFFFFFFF
            elif src == 1:
                val = self.x
            elif src == 2:
                val = self.y
            elif src == 3:
                val = 0
            elif src == 6:
                val = self.isr
            elif src == 7:
                val = self.osr
            else:
                raise NotImplementedError(f"MOV src={src} not supported")
            if mop == 1:
                val = (~val) & 0xFFFFFFFF
            elif mop == 2:
                val = int(f"{val:032b}"[::-1], 2)

            if dest == 0:  # PINS
                self._write_pins_field(val, is_pindirs=False)
            elif dest == 1:
                self.x = val
            elif dest == 2:
                self.y = val
            elif dest == 3:  # PINDIRS (RP2350 PIO v1!)
                self._write_pins_field(val, is_pindirs=True)
            elif dest == 4:  # EXEC
                self._exec_one(val & 0xFFFF, gpio_in, forced=True)
                return
            elif dest == 5:  # PC
                self.pc = val & 0x1F
                jumped = True
            elif dest == 6:
                self.isr = val
                self.isr_bits = 0
            elif dest == 7:
                self.osr = val
                self.osr_bits = 0

        elif 0xC000 <= instr <= 0xC007:  # IRQ SET
            self.irq_flags |= 1 << (instr & 7)

        elif op == 7:  # SET
            dest = arg1
            val = arg2
            if dest == 0:
                self._write_pins_field(val, is_pindirs=False)
            elif dest == 1:
                self.x = val
            elif dest == 2:
                self.y = val
            elif dest == 4:
                self._write_pins_field(val, is_pindirs=True)
            else:
                raise NotImplementedError(f"SET dest={dest} not supported")
        else:
            raise NotImplementedError(f"PIO op={op} instr=0x{instr:04X}")

        if not stalled:
            if not forced:
                self.delay = delay
                if not jumped:
                    self._advance_pc()


# ---------------------------------------------------------------------------
# Source Parser for PIO Programs & Register Configs
# ---------------------------------------------------------------------------
def parse_u32_array(src: str, name: str) -> List[int]:
    m = re.search(rf"const\s+{name}\s*:\s*\[u32;\s*\d+\]\s*=\s*\[(.*?)\];", src, re.S)
    if not m:
        raise ValueError(f"Array {name} not found")
    body = re.sub(r"//.*", "", m.group(1))
    vals = re.findall(r"(?<![A-Za-z0-9_])(0x[0-9A-Fa-f_]+|\d+)(?:u32)?", body)
    return [int(v.replace("_", ""), 0) for v in vals]


def eval_u32_expr(expr: str) -> int:
    clean = re.sub(r"//.*", "", expr)
    clean = re.sub(r"u32\b", "", clean).replace("_", "").strip()
    return int(eval(f"({clean})", {"__builtins__": {}}, {}))


def parse_reg_writes(src: str, reg: str) -> List[int]:
    return [eval_u32_expr(m.group(1)) for m in re.finditer(rf"{reg}\s*=\s*([^;]+);", src)]


def configure_sm(src: str, mem: List[int], sm_idx: int, name: str, prefix: str = "PIO0_") -> PioSM:
    execctrl = parse_reg_writes(src, f"{prefix}SM{sm_idx}_EXECCTRL")[-1]
    shiftctrl = parse_reg_writes(src, f"{prefix}SM{sm_idx}_SHIFTCTRL")[-1]
    pinctrl = parse_reg_writes(src, f"{prefix}SM{sm_idx}_PINCTRL")[-1]
    instrs = parse_reg_writes(src, f"{prefix}SM{sm_idx}_INSTR")

    sm = PioSM(
        name=name,
        mem=mem,
        jmp_pin=(execctrl >> 24) & 0x1F,
        wrap_top=(execctrl >> 12) & 0x1F,
        wrap_bottom=(execctrl >> 7) & 0x1F,
        autopush=bool((shiftctrl >> 16) & 1),
        in_shiftdir_right=bool((shiftctrl >> 18) & 1),
        out_shiftdir_right=bool((shiftctrl >> 19) & 1),
        push_thresh=((shiftctrl >> 20) & 0x1F) or 32,
        out_base=pinctrl & 0x1F,
        in_base=(pinctrl >> 15) & 0x1F,
        out_count=(pinctrl >> 20) & 0x3F,
    )
    for ins in instrs:
        sm.exec_forced(ins)
    return sm


# ---------------------------------------------------------------------------
# Functional PIO Tests: MSX Bus
# ---------------------------------------------------------------------------
def build_msx_pio() -> Tuple[PioSM, PioSM, PioSM, PioSM]:
    src = open("aun/msx/bus.aun").read()
    mem = [0] * 32
    for i, v in enumerate(parse_u32_array(src, "PIO_MSX_SM0_PROG")):
        mem[i] = v
    for i, v in enumerate(parse_u32_array(src, "PIO_MSX_SM2_PROG")):
        mem[4 + i] = v
    for i, v in enumerate(parse_u32_array(src, "PIO_MSX_SM3_PROG")):
        mem[8 + i] = v
    for i, v in enumerate(parse_u32_array(src, "PIO_MSX_SM1_PROG")):
        mem[14 + i] = v
    return (
        configure_sm(src, mem, 0, "MSX_SM0_RD"),
        configure_sm(src, mem, 1, "MSX_SM1_OUT"),
        configure_sm(src, mem, 2, "MSX_SM2_WR"),
        configure_sm(src, mem, 3, "MSX_SM3_RST"),
    )


def msx_pins(addr=0, data=0, sltsl=1, mreq=1, rd=1, wr=1, reset=1) -> int:
    return (
        (addr & 0xFFFF)
        | ((data & 0xFF) << 16)
        | ((sltsl & 1) << 24)
        | ((mreq & 1) << 25)
        | ((rd & 1) << 26)
        | ((wr & 1) << 27)
        | ((reset & 1) << 28)
    )


def test_msx_pio() -> Tuple[int, int]:
    sm0, sm1, sm2, sm3 = build_msx_pio()
    idle = msx_pins()

    # 1. MSX Read across all /SLTSL vs /RD edge orderings:
    #    - skew = 0:   simultaneous /SLTSL and /RD
    #    - skew = +5:  /SLTSL lags /RD by 33 ns (decoder delay)
    #    - skew = -21: /SLTSL leads /RD by 140 ns (un-gated address decode)
    worst_sm0_cyc = 0
    worst_sm1_cyc = 0
    for skew_cyc, addr, resp_byte in [
        (0, 0x4000, 0x5A),
        (5, 0x7FFF, 0xA5),
        (-21, 0x5234, 0x3C),
    ]:
        for _ in range(4):
            for sm in (sm0, sm1, sm2, sm3):
                sm.step(idle)
        if skew_cyc > 0:
            # /MREQ and /RD fall first; /SLTSL falls skew_cyc later
            for _ in range(skew_cyc):
                p = msx_pins(addr=addr, sltsl=1, mreq=0, rd=0, wr=1, reset=1)
                for sm in (sm0, sm1, sm2, sm3):
                    sm.step(p)
        elif skew_cyc < 0:
            # /SLTSL falls early while /RD is still high
            for _ in range(-skew_cyc):
                p = msx_pins(addr=addr, sltsl=0, mreq=1, rd=1, wr=1, reset=1)
                for sm in (sm0, sm1, sm2, sm3):
                    sm.step(p)
            assert not sm0.rx_fifo, "SM0 falsely triggered before /RD fell!"
        # Both /SLTSL and /RD are now low
        rd_active = msx_pins(addr=addr, sltsl=0, mreq=0, rd=0, wr=1, reset=1)
        capture_cyc = None
        for c in range(1, 12):
            for sm in (sm0, sm1, sm2, sm3):
                sm.step(rd_active)
            if sm0.rx_fifo and capture_cyc is None:
                capture_cyc = c
        assert capture_cyc is not None, f"MSX Read missed capture (skew={skew_cyc}c)"
        assert capture_cyc <= 3, f"MSX SM0 capture too slow (skew={skew_cyc}c): {capture_cyc}c > 3c"
        worst_sm0_cyc = max(worst_sm0_cyc, capture_cyc)
        assert len(sm0.rx_fifo) == 1 and not sm2.rx_fifo and not sm3.rx_fifo
        word = sm0.rx_fifo.pop(0)
        assert (word & 0xFFFF) == addr, f"Captured wrong addr 0x{word & 0xFFFF:04X}"
        assert ((word >> 26) & 1) == 0 and ((word >> 24) & 1) == 0

        # Drive response via SM1 and verify zero stale-data glitch
        sm1.tx_fifo.append(resp_byte)
        drive_cyc = None
        for c in range(1, 10):
            sm1.step(rd_active)
            if sm1.out_pindirs != 0:
                assert sm1.out_pindirs == 0xFF, f"Partial pindirs: 0x{sm1.out_pindirs:02X}"
                assert sm1.out_pins == resp_byte, (
                    f"SM1 bus glitch! Drove stale 0x{sm1.out_pins:02X} instead of 0x{resp_byte:02X}"
                )
                if drive_cyc is None:
                    drive_cyc = c
        assert drive_cyc is not None and drive_cyc <= 3, f"MSX SM1 drive too slow: {drive_cyc}c"
        worst_sm1_cyc = max(worst_sm1_cyc, drive_cyc)

        # Release /RD & /SLTSL -> SM1 must immediately return to Hi-Z
        for _ in range(4):
            for sm in (sm0, sm1, sm2, sm3):
                sm.step(idle)
        assert sm1.out_pindirs == 0x00, f"SM1 failed to return to Hi-Z (pindirs=0x{sm1.out_pindirs:02X})"
        assert sm1.pc == 14, f"SM1 jumped out of loop (pc={sm1.pc}) - check 0xA063 encoding!"

    # 1b. Back-to-back reads while /SLTSL stays continuously low
    for addr in (0x4100, 0x4101):
        rd_p = msx_pins(addr=addr, sltsl=0, mreq=0, rd=0, wr=1, reset=1)
        for _ in range(6):
            for sm in (sm0, sm1, sm2, sm3):
                sm.step(rd_p)
        assert len(sm0.rx_fifo) == 1 and (sm0.rx_fifo.pop(0) & 0xFFFF) == addr, (
            f"Back-to-back read failed with /SLTSL held low at 0x{addr:04X}"
        )
        # Only /RD returns high between cycles; /SLTSL stays low
        between = msx_pins(addr=addr + 1, sltsl=0, mreq=1, rd=1, wr=1, reset=1)
        for _ in range(4):
            for sm in (sm0, sm1, sm2, sm3):
                sm.step(between)
    for _ in range(4):
        for sm in (sm0, sm1, sm2, sm3):
            sm.step(idle)

    # 2. MSX Write (/SLTSL & /MREQ low 1T before /WR falls)
    for addr, val in [(0x5FFF, 0x55), (0x5FFF, 0xAA), (0x6000, 0x03)]:
        pre_wr = msx_pins(addr=addr, data=0x00, sltsl=0, mreq=0, rd=1, wr=1, reset=1)
        for _ in range(42):
            for sm in (sm0, sm1, sm2, sm3):
                sm.step(pre_wr)
        wr_low = msx_pins(addr=addr, data=val, sltsl=0, mreq=0, rd=1, wr=0, reset=1)
        for _ in range(20):
            for sm in (sm0, sm1, sm2, sm3):
                sm.step(wr_low)
        for _ in range(6):
            for sm in (sm0, sm1, sm2, sm3):
                sm.step(idle)
        assert not sm0.rx_fifo, "SM0 falsely triggered on MSX Write!"
        assert len(sm2.rx_fifo) == 1, f"SM2 expected 1 write, got {len(sm2.rx_fifo)}"
        w = sm2.rx_fifo.pop(0)
        assert (w & 0xFFFF) == addr and ((w >> 16) & 0xFF) == val and ((w >> 27) & 1) == 0

    # 3. Refresh & Other-Slot Reads/Writes -> zero events
    for p in [
        msx_pins(addr=0x4000, sltsl=1, mreq=0, rd=0, wr=1, reset=1),  # other slot read
        msx_pins(addr=0x6000, sltsl=1, mreq=0, rd=1, wr=0, reset=1),  # other slot write
        msx_pins(addr=0x0012, sltsl=0, mreq=0, rd=1, wr=1, reset=1),  # refresh
    ]:
        for _ in range(10):
            for sm in (sm0, sm1, sm2, sm3):
                sm.step(p)
        for _ in range(4):
            for sm in (sm0, sm1, sm2, sm3):
                sm.step(idle)
    assert not sm0.rx_fifo and not sm2.rx_fifo and not sm3.rx_fifo

    # 4a. Short /RESET noise glitch (< 7 us) must be rejected by SM3 deglitch filter
    rst_low = msx_pins(sltsl=1, mreq=1, rd=1, wr=1, reset=0)
    for _ in range(50):
        for sm in (sm0, sm1, sm2, sm3):
            sm.step(rst_low)
    for _ in range(40):
        for sm in (sm0, sm1, sm2, sm3):
            sm.step(idle)
    assert len(sm3.rx_fifo) == 0, f"SM3 /RESET falsely triggered on 333 ns glitch (fifo={len(sm3.rx_fifo)})"

    # 4b. Genuine MSX /RESET (> 7.04 us low) with no slot activity -> SM3 pushes 1 event
    for _ in range(1100):
        for sm in (sm0, sm1, sm2, sm3):
            sm.step(rst_low)
    for _ in range(4):
        for sm in (sm0, sm1, sm2, sm3):
            sm.step(idle)
    assert len(sm3.rx_fifo) == 1, f"SM3 /RESET missed genuine reset (fifo={len(sm3.rx_fifo)})"
    sm3.rx_fifo.pop(0)
    assert not sm0.rx_fifo and not sm2.rx_fifo

    return worst_sm0_cyc, worst_sm1_cyc


# ---------------------------------------------------------------------------
# Functional PIO Tests: Famicom Bus
# ---------------------------------------------------------------------------
def build_fc_pio() -> Tuple[PioSM, PioSM, PioSM, PioSM]:
    src = open("aun/fc/bus.aun").read()
    mem = [0] * 32
    for i, v in enumerate(parse_u32_array(src, "PIO_SM0_PROG")):
        mem[i] = v
    for i, v in enumerate(parse_u32_array(src, "PIO_SM1_PROG")):
        mem[8 + i] = v
    mem[6:8] = parse_u32_array(src, "PIO_SM3_OUTPUT")
    mem[13:25] = parse_u32_array(src, "PIO_SM2_PROG")
    mem[25:32] = parse_u32_array(src, "PIO_SM3_PROG")
    src = src.split("pub fn init_pio_fc_bus() {")[1].split("\n}")[0]
    assert len(mem) == 32 and parse_reg_writes(src, "PIO0_CTRL") == [0, 3]
    assert parse_reg_writes(src, "PIO0_SM3_CLKDIV") == [1 << 16]
    assert parse_reg_writes(src, "PIO0_SM2_CLKDIV") == [1 << 16]
    return (
        configure_sm(src, mem, 0, "FC_SM0_CAP"),
        configure_sm(src, mem, 1, "FC_SM1_OUT"),
        configure_sm(src, mem, 2, "FC_SM2_A12"),
        configure_sm(src, mem, 3, "FC_SM3_COUNTER"),
    )


def test_fc_a12() -> None:
    _, _, initial, _ = build_fc_pio()
    assert (initial.pc, initial.jmp_pin, initial.in_base) == (13, 30, 25)
    a12, m2 = 1 << 30, 1 << 25

    def drive(sm, pins, clocks):
        events = 0
        for _ in range(clocks):
            sm.step(pins)
            if sm.irq_flags:
                events += 1
                sm.irq_flags = 0  # model an immediate consumer
        assert not sm.out_pindirs and not sm.rx_fifo
        return events

    for width in (52, 53):
        for period in (83, 84):
            for phase in range(8):
                sm = replace(initial)
                assert drive(sm, a12, 16 + phase) == 0
                for edges in (0, 1, 2, 3, 4, 2, 3):
                    for _ in range(edges):
                        assert drive(sm, m2, width) == 0
                        assert drive(sm, 0, period - width) == 0
                    assert drive(sm, a12, 2 * period) == int(edges >= 3)
                # An A12 pulse within one M2 high phase must disarm
                # the partially completed count, even between M2 samples.
                for _ in range(2):
                    drive(sm, m2, width)
                    drive(sm, 0, period - width)
                assert drive(sm, m2, 12 + phase) == 0
                assert drive(sm, m2 | a12, 24) == 0
                drive(sm, m2, width - 36 - phase)
                drive(sm, 0, period - width)
                assert drive(sm, a12, period) == 0
    for level in (0, m2):
        sm = replace(initial)
        for _ in range(5):
            assert drive(sm, level, 512) == drive(sm, level | a12, 32) == 0


def test_fc_counter() -> None:
    _, _, edge, counter = build_fc_pio()
    assert (counter.pc, counter.x, counter.y) == (25, 0, 0)

    def pulse(edges=3):
        # Both state machines share the same IRQ register. Model one clock
        # of propagation from SM2 to the WAIT instruction on SM3.
        for tick in range(edges * 84 + 32):
            pins = (1 << 30) if tick >= edges * 84 else (1 << 25 if tick % 84 < 52 else 0)
            edge.step(pins)
            counter.step(pins)
            counter.irq_flags |= edge.irq_flags
            edge.irq_flags = 0
        assert counter.pc == 25 and not counter.out_pindirs
        result = counter.x, counter.irq_flags
        counter.irq_flags = 0
        return result

    def latch(value):
        counter.tx_fifo.append(value)
        counter.exec_forced(0x80A0)  # pull block
        counter.exec_forced(0xA047)  # mov y, osr

    for value in (0, 1, 2, 17, 255):
        latch(value)
        assert pulse() == (value, 0 if value else 2)
        assert pulse(2) == (value, 0)
        for count in reversed(range(value)):
            assert pulse() == (count, 0 if count else 2)
    latch(9)
    assert pulse() == (9, 0)
    latch(3)
    assert pulse() == (8, 0)
    counter.exec_forced(0xE020)  # reload request clears X immediately
    assert pulse(1) == (0, 0)
    assert pulse() == (3, 0)


def check_fc_irq_latency():
    # Sweep M2 phase with a synchronized A12 rise after qualification.
    # Check internal IRQ 1 and GPIO 26 output enable for both zero paths.
    # Input synchronization and electrical propagation are excluded.
    _, _, initial, idle = build_fc_pio()
    worst = 0
    for period in (83, 84):
        for width in (52, 53):
            ready = replace(initial)
            for tick in range(3 * period):
                ready.step(1 << 25 if tick % period < width else 0)
            for phase in range(period):
                for count in (0, 1):
                    edge, counter = replace(ready), replace(idle, x=count)
                    counter.exec_forced(0xA0CB)  # mov isr, !null
                    for delay in range(1, 10):
                        m2 = (phase + delay - 1) % period < width
                        edge.step((1 << 30) | (m2 << 25))
                        counter.step(0)
                        counter.irq_flags |= edge.irq_flags
                        edge.irq_flags = 0
                        if counter.irq_flags & 2:
                            break
                    assert counter.irq_flags == 2 and counter.x == 0
                    worst = max(worst, delay)
                    counter.step(0)
                    assert counter.out_pindirs == 1 and counter.out_pins == 0
                ready.step(1 << 25 if phase < width else 0)
    assert worst <= 7, worst
    print(f"[PASS] FC  qualified A12 to IRQ 1: {worst}c, GPIO 26 OE: {worst+1}c ({(worst+1)*NS_PER_CYC:.1f} ns)")


def fc_pins(addr=0, romsel=1, data=0, rw=1, m2=0) -> int:
    return (
        (addr & 0x7FFF)
        | ((romsel & 1) << 15)
        | ((data & 0xFF) << 16)
        | ((rw & 1) << 24)
        | ((m2 & 1) << 25)
    )


def check_chr_latency(dec: PioSM) -> None:
    # Change the synchronized address at every phase of each 6/7-clock loop.
    # The old result may still be in flight, but no mixed address is valid.
    worst = 0
    for old in range(8):
        state = replace(dec)
        previous = (old << 1) | (old & 1)
        for _ in range(6 + (old & 1)):
            state.step(old << 12)
        assert state.pc == 0 and state.out_pins == previous
        for phase in range(6 + (old & 1)):
            for new in range(8):
                probe = replace(state)
                expected = (new << 1) | (new & 1)
                first = None
                for cycle in range(1, 22):
                    probe.step(new << 12)
                    context = (old, new, phase, cycle, probe.out_pins)
                    if first is None and probe.out_pins == expected:
                        first = cycle
                    assert probe.out_pins == (previous if first is None else expected), context
                assert first is not None and first <= 13, (old, new, phase, first)
                worst = max(worst, first)
            state.step(old << 12)

    # Allow a clock for asynchronous arrival, plus input synchronization.
    # Board RC, PPU setup and CIRAM access still need scope measurements.
    addr_ns = BUF_IN_NS + (1 + SYNC_CYC + worst) * NS_PER_CYC
    data_ns = addr_ns + 45.0
    fetch_ns = 372.0
    limit_ns = fetch_ns * 0.5  # Reserve half the PPU fetch for unmodeled delays.
    margin_pct = (1.0 - data_ns / fetch_ns) * 100.0
    assert data_ns <= limit_ns, f"FC CHR latency regressed: {data_ns:.2f} ns > {limit_ns:g} ns"
    print(f"[INFO] FC  CHR worst decode={worst}c, address={addr_ns:.1f} ns, "
          f"with SRAM={data_ns:.1f} ns / {fetch_ns:g} ns "
          f"({margin_pct:.1f}% margin, model limit {limit_ns:g} ns)")


def check_m2_timeout(gate: PioSM) -> None:
    # Sweep both roundings of the M2 period and high width at 150 MHz.
    high = 1 << 9
    worst = 0
    for period in (83, 84):
        for width in (52, 53):
            live = replace(gate)
            for tick in range(3 * period):
                live.step(high if tick % period >= period - width else 0)
                if tick < period:
                    assert live.out_pindirs == 0, "OE before first falling edge"
                if tick < 2 * period:
                    continue
                assert live.out_pindirs == 0x3FF and not live.irq_flags
                for level in (0, high):
                    probe = replace(live)
                    released = None
                    for elapsed in range(1, 2 * period + 16):
                        probe.step(level)
                        if probe.out_pindirs == 0 and released is None:
                            released = elapsed
                        assert probe.out_pindirs == (0x3FF if released is None else 0)
                    assert probe.irq_flags == 1
                    assert released is not None and released <= 170, (period, width, tick, level, released)
                    worst = max(worst, released)
    print(f"[INFO] FC  M2 loss to Hi-Z from synchronized input: worst={worst}c "
          f"({worst * NS_PER_CYC:.1f} ns)")


def test_fc_chr() -> None:
    src = open("aun/fc/chr.aun").read()
    hw = open("aun/rp2350/hw.aun").read()
    mem = [0] * 32
    mem[:7] = parse_u32_array(src, "DECODE")
    mem[7] = parse_reg_writes(src, r"PROGRAM\[7u32\]")[0]
    mem[8:21] = parse_u32_array(src, "M2_GATE")
    table = parse_u32_array(src, "IDENTITY_VERTICAL")
    assert len(mem) == 32 and len(table) == 4

    # Resolve the pin constants before using the shared register parser.
    src = src.replace("-%", "-")
    for key in ("PIN_M2", "PIN_CIRAM_A10", "PIN_PPU_A10", "BASE", "OUTPUTS"):
        expr = re.search(rf"const {key}: u32 = ([^;]+);", hw + src)[1]
        src = re.sub(rf"\b{key}\b", str(eval_u32_expr(expr)), src)
    assert parse_reg_writes(src, "GPIOBASE") == [16]
    assert parse_reg_writes(src, "SM0_SHIFTCTRL")[0] & (1 << 14)
    dec = configure_sm(src, mem, 0, "CHR", prefix="")
    for sm in (0, 1):
        assert parse_reg_writes(src, f"SM{sm}_CLKDIV") == [1 << 16]
    dec.rx_fifo = table
    assert dec.in_base == 12 and dec.out_base == 22 and dec.out_count == 10
    check_chr_latency(dec)
    for slot in range(8):
        for _ in range(14):
            dec.step((slot << 12) | 0xFFFF8000)
        assert dec.out_pins == (slot << 1) | (slot & 1)

    # Exercise the high address bits too. The boot map alone uses only B10..B12.
    dec.rx_fifo = [0x03FF0000, 0x020001FF, 0x000103FE, 0x015502AA]
    for slot, expected in enumerate((0, 1023, 511, 512, 1022, 1, 682, 341)):
        for _ in range(14):
            dec.step(slot << 12)
        assert dec.out_pins == expected

    initial = configure_sm(src, mem, 1, "M2", prefix="")
    check_m2_timeout(initial)
    for stopped in (0, 1 << 9):
        gate = replace(initial)
        assert gate.out_base == 22 and gate.out_count == 10
        for _ in range(300):
            gate.step(stopped)
            assert gate.out_pindirs == 0
        for tick in range(1000):
            gate.step((1 << 9) if tick % 84 >= 32 else 0)
            if tick >= 90:
                assert gate.out_pindirs == 0x3FF
        for tick in range(400):
            gate.step(stopped)
            if tick >= 170:
                assert gate.out_pindirs == 0
        for tick in range(168):
            gate.step((1 << 9) if tick % 84 >= 32 else 0)
        assert gate.out_pindirs == 0x3FF


def test_fc_dma() -> None:
    audio = open("aun/rp2350/sdm.aun").read()
    bus = open("aun/fc/bus.aun").read()
    for src in (audio, bus):
        assert parse_reg_writes(src, "DMA_BUSY_BIT: u32") == [1 << 26]
    # Resolve the firmware's control words, then decode RP2350 field positions.
    for name, expr in re.findall(r"const (DREQ_PWM_WRAP[789]): u32 = ([^;]+);", audio):
        audio = audio.replace(name, str(eval_u32_expr(expr)))
    for name in ("DMA_CTRL_LR_S8", "DMA_CTRL_M_S9"):
        value = parse_reg_writes(audio, name + ": u32")[0]
        audio = audio.replace(name, str(value))
    assert parse_reg_writes(audio, "DMA_MULTI_CHAN_TRIGGER") == [0b1011]
    for channel, pwm, size in [(0, 8, 2), (1, 9, 1), (3, 7, 2)]:
        ctrl = parse_reg_writes(audio, f"DMA_CH{channel}_AL1_CTRL")[0]
        assert ctrl == ((32 + pwm) << 17) | (channel << 13) | (size << 2) | 0x11
    copy = parse_reg_writes(bus, "DMA_CTRL_MEMCPY_U8: u32")[0]
    assert copy == (63 << 17) | (2 << 13) | 0x51


def test_fc_pio() -> Tuple[int, int, float]:
    sm0, sm1, _, _ = build_fc_pio()
    idle = fc_pins(m2=0)

    # 1. FC Read (R/W=1): immediate capture + zero-glitch SM1 + Hi-Z on M2
    # fall. The console gates /ROMSEL with M2 (74LS139, 38 ns max), so it is
    # still high in this sample. Core 1 takes it from the pins later.
    romsel_cyc = math.ceil((ROMSEL_NS + BUF_IN_NS) / NS_PER_CYC)
    for resp_byte in (0x5A, 0xE7):
        for _ in range(4):
            sm0.step(idle)
            sm1.step(idle)
        rd_p = fc_pins(addr=0x7FFC, romsel=0, rw=1, m2=1)
        cap_cyc = None
        for c in range(1, 16):
            pins = rd_p if c > romsel_cyc else rd_p | 0x8000
            sm0.step(pins)
            sm1.step(pins)
            if sm0.rx_fifo and cap_cyc is None:
                cap_cyc = c
        assert cap_cyc is not None and cap_cyc <= 3, f"FC Read capture slow: {cap_cyc}c"
        w = sm0.rx_fifo.pop(0)
        assert (w & 0x7FFF) == 0x7FFC and ((w >> 24) & 1) == 1
        assert ((w >> 15) & 1) == 1, "A read sample cannot hold a settled /ROMSEL"

        sm1.tx_fifo.append(resp_byte)
        drv_cyc = None
        for c in range(1, 10):
            sm1.step(rd_p)
            if sm1.out_pindirs != 0:
                assert sm1.out_pindirs == 0xFF and sm1.out_pins == resp_byte, "FC SM1 glitch!"
                if drv_cyc is None:
                    drv_cyc = c
        assert drv_cyc is not None and drv_cyc <= 3, f"FC SM1 drive slow: {drv_cyc}c"

        for _ in range(4):
            sm0.step(idle)
            sm1.step(idle)
        assert sm1.out_pindirs == 0x00 and sm1.pc == 8, "FC SM1 failed Hi-Z release!"

    # 2. FC Write (R/W=0): 2A03 data settles at ~200 ns (30 cyc), M2 falls at ~349 ns (52 cyc)
    sample_cyc = None
    for c in range(1, 53):
        # Data invalid (0x00) for first 30 cyc (200 ns), valid (0xC3) afterwards
        d = 0x00 if c <= 30 else 0xC3
        wr_p = fc_pins(addr=0x5104, romsel=1, data=d, rw=0, m2=1)
        sm0.step(wr_p)
        if sm0.rx_fifo and sample_cyc is None:
            sample_cyc = c
    for _ in range(4):
        sm0.step(idle)
    assert sample_cyc is not None, "FC Write missed capture!"
    assert len(sm0.rx_fifo) == 1
    w = sm0.rx_fifo.pop(0)
    assert ((w >> 16) & 0xFF) == 0xC3, f"FC Write sampled stale data 0x{(w >> 16) & 0xFF:02X}!"
    sample_ns = (sample_cyc + SYNC_CYC) * NS_PER_CYC
    # Require comfortable margin after 200 ns data settle AND before 349 ns M2 fall
    assert 220.0 <= sample_ns <= 300.0, (
        f"FC Write sample point {sample_ns:.1f} ns outside safe window [220, 300] ns"
    )
    return cap_cyc, drv_cyc, sample_ns


# ---------------------------------------------------------------------------
# CFG-Based Assembly Timing Verification (No Hardcoded BB Numbers!)
# ---------------------------------------------------------------------------
def parse_arm_blocks(asm_path: str, fn_prefix: str) -> Dict[str, List[str]]:
    text = open(asm_path).read()
    m = re.search(rf"^// fn [^\n]*{re.escape(fn_prefix)}[^\n]*\n(.*?)(?=^// fn |\Z)", text, re.M | re.S)
    if not m:
        raise ValueError(f"Function {fn_prefix} not found in {asm_path}")
    blocks: Dict[str, List[str]] = {}
    cur = None
    for line in m.group(1).splitlines():
        s = line.strip()
        if not s or s.startswith("//") or s.startswith("."):
            continue
        if s.endswith(":"):
            cur = s[:-1]
            blocks[cur] = []
        elif cur is not None:
            blocks[cur].append(s)
    return blocks


def insn_cycles(insn: str, taken_branch: bool = False) -> int:
    op = insn.split()[0]
    if op in ("ldr", "ldrb", "ldrh", "ldrsh", "str", "strb", "strh"):
        return 2
    if op in ("b", "bl"):
        return 2
    if op.startswith("b") and op not in ("bic", "bfc", "bfi"):
        return 2 if taken_branch else 1
    return 1


def measure_core1_rom_read(asm_path: str, fn_prefix: str) -> Tuple[int, int]:
    """Return (spin_loop_cyc, rom_read_path_cyc) by following fallthroughs from spin to PIO0_TXF1."""
    blocks = parse_arm_blocks(asm_path, fn_prefix)
    # 1. Find self-looping spin BB (contains branch back to itself)
    spin_bb = None
    for label, insns in blocks.items():
        if insns and re.match(r"^b\w+\s+" + re.escape(label) + r"$", insns[-1]):
            spin_bb = label
            break
    assert spin_bb is not None, f"Spin loop not found in {fn_prefix}"
    spin_cyc = sum(insn_cycles(i, taken_branch=(idx == len(blocks[spin_bb]) - 1))
                   for idx, i in enumerate(blocks[spin_bb]))

    # 2. Walk fallthrough blocks from spin_bb until str to PIO0_TXF1 (and return to loop)
    labels = list(blocks.keys())
    pos = labels.index(spin_bb) + 1
    read_cyc = 0
    found_txf1 = False
    while pos < len(labels):
        insns = blocks[labels[pos]]
        for ins in insns:
            op = ins.split()[0]
            if op == "b":
                break
            read_cyc += insn_cycles(ins, taken_branch=False)
            # Stop at the FIFO write. The branch back can be conditional
            # when a deferred CHR update runs after sending the response.
            if op == "str" and re.search(r"\[r(?!9,)\d+, #(16|0)\]", ins) and (ins == insns[-1] or insns[-1].startswith("b")):
                found_txf1 = True
                break
        if found_txf1:
            break
        pos += 1
    assert found_txf1, f"ROM read fast-path store to PIO0_TXF1 not found in {fn_prefix}"
    return spin_cyc, read_cyc


def measure_msx_bank_write(asm_path: str) -> Tuple[int, int]:
    """Statically measure worst-case Core 1 cycles in core1_msx_bus_loop for:
      1) inline bank-write cache HIT (RXF2 dispatch -> PRG_PAGE_SLOT store -> loop back)
      2) inline bank-write cache MISS up to SIO_GPIO_OUT_CLR (/WAIT assert)
    Both Konami4 and ASCII8 inline paths are checked; fails if either falls back to a call before hit or /WAIT."""
    with open(asm_path, "r") as f:
        lines = f.readlines()

    blocks = []
    cur_label = None
    cur_insns = []
    in_fn = False
    for raw in lines:
        s = raw.strip()
        if s.startswith("__msx__bus__core1_msx_bus_loop_") and s.endswith(":"):
            if "__bb" not in s:
                in_fn = True
            if cur_label is not None:
                blocks.append((cur_label, cur_insns))
            cur_label = s[:-1]
            cur_insns = []
        elif in_fn and (s.startswith("// fn ") or s.startswith(".end_sram_code")):
            if cur_label is not None:
                blocks.append((cur_label, cur_insns))
            break
        elif in_fn and s and not s.startswith(".") and not s.startswith("//"):
            cur_insns.append(s)

    bmap = {lbl: insns for lbl, insns in blocks}
    bidx = {lbl: i for i, (lbl, _) in enumerate(blocks)}

    # Find RXF2 dispatch block (branch target of `tst r12, #1024` + `beq <rx2_bb>`)
    rx2_entry = None
    pre_cyc = 0
    for i, (lbl, insns) in enumerate(blocks):
        for j, ins in enumerate(insns):
            if ins.startswith("tst ") and "#1024" in ins and j + 1 < len(insns) and insns[j + 1].startswith("beq "):
                rx2_entry = insns[j + 1].split()[1]
                # Cycles from FSTAT exit (start of bb8) through taken beq to rx2_entry
                pre_cyc = sum(insn_cycles(x, taken_branch=(k == j + 1)) for k, x in enumerate(insns[: j + 2]))
                break
        if rx2_entry:
            break
    assert rx2_entry is not None, "MSX RXF2 dispatch branch not found in core1_msx_bus_loop"

    # Walk all acyclic paths from rx2_entry into:
    #  - cache hit: `strb r12, [r10, r0]` followed by `b <loop_head>`
    #  - cache miss: `movt r0, #0x2000` + `str r0, [r1, #0]` before `bl ...ascii8_switch_miss`
    worst_hit = 0
    worst_miss = 0

    def dfs(lbl: str, acc: int, visited: set) -> None:
        nonlocal worst_hit, worst_miss
        if lbl in visited or lbl not in bmap:
            return
        visited = visited | {lbl}
        insns = bmap[lbl]
        c = acc
        for k, ins in enumerate(insns):
            op = ins.split()[0]
            # Miss /WAIT store (`str r0, [r1, #0]` right after `movt r0, #0x2000`)
            if op == "str" and k > 0 and insns[k - 1] == "movt r0, #0x2000":
                c_wait = c + insn_cycles(ins, taken_branch=False)
                if any("ascii8_switch_miss" in x for x in insns[k + 1 :]):
                    worst_miss = max(worst_miss, c_wait)
                return
            # Hit store (register-indexed `strb ..., [r<base>, r<idx>]` into PRG_PAGE_SLOT)
            # followed by unconditional jump back to the main loop head
            if op == "strb" and re.search(r"\[r(?!9,)\d+, r\d+\]", ins):
                c_hit = c + insn_cycles(ins, taken_branch=False)
                if k + 1 < len(insns) and insns[k + 1].startswith("b "):
                    c_hit += insn_cycles(insns[k + 1], taken_branch=True)
                worst_hit = max(worst_hit, c_hit)
                return
            if op == "bl":
                # Cold path (e.g. handle_msx_ext_write) - not a bank switch
                return
            if op == "b":
                tgt = ins.split()[1]
                # Stop if jumping back to main loop head (out-of-range write)
                if bidx.get(tgt, 9999) < bidx[rx2_entry]:
                    return
                dfs(tgt, c + insn_cycles(ins, taken_branch=True), visited)
                return
            if op.startswith("b") and op != "bl":
                tgt = ins.split()[1]
                if bidx.get(tgt, 9999) >= bidx[rx2_entry]:
                    dfs(tgt, c + insn_cycles(ins, taken_branch=True), visited)
                c += insn_cycles(ins, taken_branch=False)
            else:
                c += insn_cycles(ins, taken_branch=False)
        # Fallthrough to next block
        nxt_i = bidx[lbl] + 1
        if nxt_i < len(blocks):
            dfs(blocks[nxt_i][0], c, visited)

    dfs(rx2_entry, pre_cyc, set())
    assert worst_hit > 0, "MSX inline bank-write cache-hit path not found in core1_msx_bus_loop"
    assert worst_miss > 0, "MSX inline bank-write cache-miss /WAIT path not found in core1_msx_bus_loop"
    return worst_hit, worst_miss


def check_zero_flash_calls(
    asm_path: str,
    sym_path: str,
    root_substr: str,
    allowed_blx_targets: tuple[str, ...] = (),
    skip_fns: tuple[str, ...] = (),
) -> int:
    """Verify every function statically reachable from root_substr resides in SRAM (>= 0x20000000)."""
    sym: dict[str, int] = {}
    with open(sym_path) as f:
        for line in f:
            parts = line.split()
            if len(parts) >= 2:
                sym[parts[1]] = int(parts[0], 16)

    with open(asm_path) as f:
        asm_lines = f.readlines()

    # Collect per-function callees and flag any indirect blx (used for SRAM->Flash far calls)
    fn_calls: dict[str, list[str]] = {}
    fn_blx: dict[str, list[str]] = {}
    cur_fn = None
    for i, line in enumerate(asm_lines):
        s = line.strip()
        if s.endswith(":") and not s.startswith("."):
            lbl = s[:-1]
            if "__bb" not in lbl:
                cur_fn = lbl
                fn_calls.setdefault(cur_fn, [])
                fn_blx.setdefault(cur_fn, [])
        elif cur_fn:
            m_bl = re.match(r"^bl\s+([A-Za-z0-9_]+)", s)
            if m_bl:
                fn_calls[cur_fn].append(m_bl.group(1))
            elif s.startswith("blx "):
                ctx = " ".join(asm_lines[k].strip() for k in range(max(0, i - 3), i + 1))
                if not any(tok in ctx for tok in allowed_blx_targets):
                    fn_blx[cur_fn].append(ctx)

    root = next((k for k in fn_calls if root_substr in k), None)
    assert root is not None, f"{root_substr} symbol not found"

    visited: set[str] = set()
    stack = [root]
    while stack:
        fn = stack.pop()
        if fn in visited or any(tok in fn for tok in skip_fns):
            continue
        visited.add(fn)
        addr = sym.get(fn, 0)
        assert addr >= 0x20000000, f"Reachable function {fn} from {root_substr} is in Flash (0x{addr:08X})!"
        assert not fn_blx.get(fn), f"Reachable function {fn} from {root_substr} has disallowed indirect call: {fn_blx[fn]}"
        for callee in fn_calls.get(fn, []):
            stack.append(callee)
    return len(visited)


def measure_msx_ext_io_read(asm_path: str) -> int:
    """Measure worst-case Core 1 cycles from FSTAT spin exit to PIO0_TXF1 write for $5000..$52FF reads."""
    with open(asm_path) as f:
        lines = f.readlines()

    in_fn = False
    blocks = []
    cur_lbl = None
    cur_ins = []
    for raw in lines:
        s = raw.strip()
        if not s or s.startswith("//") or s.startswith(";"):
            continue
        if s.startswith(".align"):
            if in_fn:
                break
            continue
        if s.endswith(":"):
            lbl = s[:-1]
            if not in_fn:
                if "core1_msx_bus_loop" in lbl and "__bb" not in lbl:
                    in_fn = True
                else:
                    continue
            if cur_lbl is not None:
                blocks.append((cur_lbl, cur_ins))
            cur_lbl = lbl
            cur_ins = []
        elif in_fn and not s.startswith("."):
            cur_ins.append(s)
    if cur_lbl is not None:
        blocks.append((cur_lbl, cur_ins))
    assert blocks, "Failed to parse core1_msx_bus_loop"

    bidx = {lbl: i for i, (lbl, _) in enumerate(blocks)}
    # Locate the zero-overhead FSTAT spin loop block (branches back to itself)
    spin_idx = next(
        i for i, (lbl, ins) in enumerate(blocks)
        if any(x.startswith("beq ") and x.split()[1] == lbl for x in ins)
    )
    # Locate the ext-I/O range check block (`sub ..., #20480` -> 0x5000)
    ext_chk_idx = next(
        i for i, (_, ins) in enumerate(blocks)
        if any("#20480" in x for x in ins)
    )

    worst_ext = 0

    def dfs(lbl: str, c: int, in_ext: bool, vis: set[str]):
        nonlocal worst_ext
        if lbl in vis or lbl not in bidx:
            return
        idx = bidx[lbl]
        vis = vis | {lbl}
        insns = blocks[idx][1]
        for ins in insns:
            op = ins.split()[0]
            # PIO0_TXF1 write (`str rX, [r4, #16]` or `#0x0014` -> `str`)
            if op == "str" and ("#16]" in ins or in_ext):
                if in_ext:
                    worst_ext = max(worst_ext, c + insn_cycles(ins))
                return
            if op == "bl":
                return
            if op == "b":
                tgt = ins.split()[1]
                if bidx.get(tgt, 0) > spin_idx:
                    dfs(tgt, c + insn_cycles(ins, taken_branch=True), in_ext, vis)
                return
            if op.startswith("b") and op != "bl":
                tgt = ins.split()[1]
                if idx == ext_chk_idx:
                    # Only take the `blo` branch into the $5000..$52FF ext I/O path
                    dfs(tgt, c + insn_cycles(ins, taken_branch=True), True, vis)
                    return
                if bidx.get(tgt, 0) > spin_idx and not (idx == spin_idx + 1 and op == "beq"):
                    # Skip RX2 write branch (`beq` in bb5) and RX3 reset branch (`bne` in bb13)
                    if idx > spin_idx + 2:
                        dfs(tgt, c + insn_cycles(ins, taken_branch=True), in_ext, vis)
                c += insn_cycles(ins, taken_branch=False)
            else:
                c += insn_cycles(ins, taken_branch=False)
        nxt = idx + 1
        if nxt < len(blocks):
            dfs(blocks[nxt][0], c, in_ext, vis)

    dfs(blocks[spin_idx + 1][0], 0, False, set())
    assert worst_ext > 0, "Could not find inline $5000..$52FF ext I/O read path in core1_msx_bus_loop"
    return worst_ext


def measure_msx_ext_write(asm_path: str) -> int:
    """Measure worst-case Core 1 cycles for $5100..$52FF sound write (RX2 -> handle_msx_ext_write -> loop)."""
    with open(asm_path) as f:
        lines = f.readlines()

    def parse_fn(substr: str):
        in_fn = False
        blocks = []
        cur_lbl = None
        cur_ins = []
        for raw in lines:
            s = raw.strip()
            if not s or s.startswith("//") or s.startswith(";"):
                continue
            if s.startswith(".align"):
                if in_fn:
                    break
                continue
            if s.endswith(":"):
                lbl = s[:-1]
                if not in_fn:
                    if substr in lbl and "__bb" not in lbl:
                        in_fn = True
                    else:
                        continue
                if cur_lbl is not None:
                    blocks.append((cur_lbl, cur_ins))
                cur_lbl = lbl
                cur_ins = []
            elif in_fn and not s.startswith("."):
                cur_ins.append(s)
        if cur_lbl is not None:
            blocks.append((cur_lbl, cur_ins))
        return blocks

    lb = parse_fn("core1_msx_bus_loop")
    ew = parse_fn("handle_msx_ext_write")
    assert lb and ew, "Failed to parse core1_msx_bus_loop / handle_msx_ext_write"

    lbidx = {lbl: i for i, (lbl, _) in enumerate(lb)}
    spin_idx = next(
        i for i, (lbl, ins) in enumerate(lb)
        if any(x.startswith("beq ") and x.split()[1] == lbl for x in ins)
    )
    pre_worst = 0

    def dfs_pre(lbl: str, c: int, vis: set[str]):
        nonlocal pre_worst
        if lbl in vis or lbl not in lbidx:
            return
        vis = vis | {lbl}
        for ins in lb[lbidx[lbl]][1]:
            op = ins.split()[0]
            if op == "bl" and "handle_msx_ext_write" in ins:
                pre_worst = max(pre_worst, c + 3 + 3)  # bl + return branch back to bb1
                return
            if op == "bl":
                return
            if op == "b":
                tgt = ins.split()[1]
                if lbidx.get(tgt, 0) > spin_idx:
                    dfs_pre(tgt, c + insn_cycles(ins, taken_branch=True), vis)
                return
            if op.startswith("b"):
                tgt = ins.split()[1]
                if lbidx.get(tgt, 0) > spin_idx:
                    dfs_pre(tgt, c + insn_cycles(ins, taken_branch=True), vis)
                c += insn_cycles(ins, taken_branch=False)
            else:
                c += insn_cycles(ins, taken_branch=False)
        nxt = lbidx[lbl] + 1
        if nxt < len(lb):
            dfs_pre(lb[nxt][0], c, vis)

    dfs_pre(lb[spin_idx + 1][0], 0, set())

    ewidx = {lbl: i for i, (lbl, _) in enumerate(ew)}
    body_worst = 0

    def dfs_ew(lbl: str, c: int, vis: set[str]):
        nonlocal body_worst
        if lbl in vis or lbl not in ewidx:
            return
        vis = vis | {lbl}
        for ins in ew[ewidx[lbl]][1]:
            op = ins.split()[0]
            if op == "pop" and "pc" in ins:
                body_worst = max(body_worst, c + insn_cycles(ins))
                return
            if op == "bl":
                tgt = ins.split()[1]
                # Only cold handle_sys_write ($5000..$50FF async bank switch) may call out;
                # hot $5100..$52FF sound/XFER writes must stay fully inlined inside handle_msx_ext_write!
                assert "handle_sys_write" in tgt, f"handle_msx_ext_write has unexpected nested call: {ins}"
                return
            if op == "b":
                dfs_ew(ins.split()[1], c + insn_cycles(ins, taken_branch=True), vis)
                return
            if op.startswith("b"):
                dfs_ew(ins.split()[1], c + insn_cycles(ins, taken_branch=True), vis)
                c += insn_cycles(ins, taken_branch=False)
            else:
                c += insn_cycles(ins, taken_branch=False)
        nxt = ewidx[lbl] + 1
        if nxt < len(ew):
            dfs_ew(ew[nxt][0], c, vis)

    dfs_ew(ew[0][0], 0, set())
    assert pre_worst > 0 and body_worst > 0, "Failed to measure MSX ext write path"
    return pre_worst + body_worst


def main() -> int:
    msx_sm0, msx_sm1 = test_msx_pio()
    print(f"[PASS] MSX PIO functional tests (skew, write, refresh, /RESET, zero-glitch SM1): SM0={msx_sm0}c, SM1={msx_sm1}c")

    check_fc_irq_latency()
    test_fc_counter()
    print("[PASS] FC  filtered MMC3B counter, latch, reload and zero events")
    test_fc_a12()
    print("[PASS] FC  A12 qualification, pulse rejection and stopped M2")
    test_fc_dma()
    print("[PASS] FC  RP2350 audio and PRG DMA control words")
    test_fc_chr()
    print("[PASS] FC  CHR identity, vertical mirroring, M2 gate and timeout")
    fc_sm0, fc_sm1, fc_wr_ns = test_fc_pio()
    print(f"[PASS] FC  PIO functional tests (read, delayed write, zero-glitch SM1): SM0={fc_sm0}c, SM1={fc_sm1}c, WR sample={fc_wr_ns:.1f} ns")

    # Assembly end-to-end timing regression checks (when .asm build outputs exist)
    fc_asm = "target/aun-rp2350b-fc/rp2350b_fc.asm"
    msx_asm = "target/aun-rp2350b-msx/rp2350b_msx.asm"
    if os.path.exists(fc_asm):
        fc_spin, fc_read = measure_core1_rom_read(fc_asm, "core1_bus_loop")
        fc_e2e_best = BUF_IN_NS + BUS_SW_NS + (SYNC_CYC + fc_sm0 + fc_read + fc_sm1) * NS_PER_CYC
        fc_e2e_worst = fc_e2e_best + max(0, fc_spin - 1) * NS_PER_CYC
        fc_margin_pct = (1.0 - fc_e2e_worst / 350.0) * 100.0
        print(
            f"[INFO] FC  ROM read excluding poll exit: Core1={fc_read}c (+0..{fc_spin-1}c jitter) | "
            f"best={fc_e2e_best:.1f} ns, worst={fc_e2e_worst:.1f} ns / 350 ns ({fc_margin_pct:.1f}% margin)"
        )
        # Regression guard: >= 40% E2E margin (<= 210 ns), Core 1 body <= 24c (160 ns)
        assert fc_read <= 24, f"FC Core 1 ROM read regressed: {fc_read}c > 24c"
        assert fc_e2e_worst <= 210.0, f"FC E2E worst latency regressed: {fc_e2e_worst:.1f} ns > 210.0 ns"
        print("[PASS] FC  static ROM body and jitter budget check")

        fc_sym = "target/aun-rp2350b-fc/rp2350b_fc.sym"
        if os.path.exists(fc_sym):
            n_fc1 = check_zero_flash_calls(
                fc_asm,
                fc_sym,
                "core1_bus_loop",
                allowed_blx_targets=("__aun_overlay_",),
            )
            print(f"[PASS] FC  Core 1 zero-Flash call-graph check ({n_fc1} reachable functions all in SRAM/ScratchY)")
            n_fc0 = check_zero_flash_calls(
                fc_asm,
                fc_sym,
                "FcMode__Synth__run_audio",
                allowed_blx_targets=("__fc__store__rom_call", "__synth__core__sfx_mirror_all", "__synth__core__chip_reset"),
                skip_fns=("__fc__store__power_down", "__fc__usb__", "__synth__midi__reset"),
            )
            print(f"[PASS] FC  Core 0 Synth zero-Flash call-graph check ({n_fc0} real-time functions all in SRAM)")

    if os.path.exists(msx_asm):
        msx_spin, msx_read = measure_core1_rom_read(msx_asm, "core1_msx_bus_loop")
        msx_e2e_best = BUF_IN_NS + BUS_SW_NS + (SYNC_CYC + msx_sm0 + msx_read + msx_sm1) * NS_PER_CYC
        msx_e2e_worst = msx_e2e_best + max(0, msx_spin - 1) * NS_PER_CYC
        # Compare against MSX M1 1-wait (560 ns, 50% margin = 280 ns) and normal 3T read (450 ns)
        msx_m1w_margin = (1.0 - msx_e2e_worst / 560.0) * 100.0
        msx_3t_margin = (1.0 - msx_e2e_worst / 450.0) * 100.0
        print(
            f"[INFO] MSX E2E ROM read: Core1={msx_read}c (+0..{msx_spin-1}c jitter) | "
            f"best={msx_e2e_best:.1f} ns, worst={msx_e2e_worst:.1f} ns "
            f"(M1+1W 560ns: {msx_m1w_margin:.1f}% margin | 3T 450ns: {msx_3t_margin:.1f}% margin)"
        )
        # Regression guard: Core 1 body <= 34c, spin <= 6c, >= 45% M1+1W margin (<= 308 ns)
        assert msx_spin <= 6, f"MSX Core 1 spin jitter regressed: {msx_spin}c > 6c"
        assert msx_read <= 34, f"MSX Core 1 ROM read regressed: {msx_read}c > 34c"
        assert msx_e2e_worst <= 308.0, f"MSX E2E worst latency regressed: {msx_e2e_worst:.1f} ns > 308 ns"
        print("[PASS] MSX E2E timing budget check")

        # Bank-write (cache hit -> next opcode fetch) and (cache miss -> /WAIT assert) timing checks
        # SM2 capture latency: 2-FF sync (2c) + wait0 (1c) + jmp pin [1] (2c) + in (1c) = 6c
        sm2_cap_cyc = SYNC_CYC + 4
        wr_hit_cyc, wr_miss_cyc = measure_msx_bank_write(msx_asm)
        # Worst-case /WR fall -> cache-hit bank update -> next opcode fetch on D0..D7 (M1+1W deadline ~1140 ns)
        wr_hit_e2e_ns = (
            BUF_IN_NS + BUS_SW_NS
            + (sm2_cap_cyc + max(0, msx_spin - 1) + wr_hit_cyc + msx_read + msx_sm1) * NS_PER_CYC
        )
        # Worst-case /WR fall -> inline /WAIT Low at 74LVC1G07 output (3T deadline ~628 ns)
        wr_miss_wait_ns = (
            BUF_IN_NS + 5.0
            + (sm2_cap_cyc + max(0, msx_spin - 1) + wr_miss_cyc) * NS_PER_CYC
        )
        print(
            f"[INFO] MSX bank-write: hit={wr_hit_cyc}c (hit->fetch E2E {wr_hit_e2e_ns:.1f} ns / 1140 ns) | "
            f"miss->/WAIT={wr_miss_cyc}c ({wr_miss_wait_ns:.1f} ns / 628 ns)"
        )
        assert wr_hit_e2e_ns <= 850.0, f"MSX bank-write hit->fetch too slow: {wr_hit_e2e_ns:.1f} ns > 850 ns"
        assert wr_miss_wait_ns <= 520.0, f"MSX bank-write miss->/WAIT too slow: {wr_miss_wait_ns:.1f} ns > 520 ns"
        print("[PASS] MSX bank-write hit->fetch and miss->/WAIT timing budget check")

        # Verify Core 1 never executes QSPI Flash code (0x1000xxxx) on any reachable path
        msx_sym = "target/aun-rp2350b-msx/rp2350b_msx.sym"
        if os.path.exists(msx_sym):
            n_fns = check_zero_flash_calls(msx_asm, msx_sym, "core1_msx_bus_loop")
            print(f"[PASS] MSX Core 1 zero-Flash call-graph check ({n_fns} reachable functions all in SRAM/ScratchY)")

        # Extended I/O ($5000..$52FF) read must fit inside Z80 3T memory read deadline (450 ns)
        ext_read_cyc = measure_msx_ext_io_read(msx_asm)
        ext_read_e2e_ns = (
            BUF_IN_NS + BUS_SW_NS
            + (SYNC_CYC + msx_sm0 + max(0, msx_spin - 1) + ext_read_cyc + msx_sm1) * NS_PER_CYC
        )
        ext_3t_margin = (1.0 - ext_read_e2e_ns / 450.0) * 100.0
        print(
            f"[INFO] MSX ext I/O read ($5000..$52FF): Core1={ext_read_cyc}c | "
            f"worst={ext_read_e2e_ns:.1f} ns / 450 ns ({ext_3t_margin:.1f}% 3T margin)"
        )
        assert ext_read_e2e_ns <= 420.0, f"MSX ext I/O read too slow for Z80 3T: {ext_read_e2e_ns:.1f} ns > 420 ns"
        print("[PASS] MSX ext I/O read 3T timing budget check")

        # Extended I/O ($5100..$52FF) write -> next opcode fetch must fit inside Z80 M1+1W deadline (1140 ns)
        ext_wr_cyc = measure_msx_ext_write(msx_asm)
        ext_wr_e2e_ns = (
            BUF_IN_NS + BUS_SW_NS
            + (sm2_cap_cyc + max(0, msx_spin - 1) + ext_wr_cyc + msx_read + msx_sm1) * NS_PER_CYC
        )
        print(
            f"[INFO] MSX ext I/O write ($5100..$52FF): Core1={ext_wr_cyc}c | "
            f"write->fetch E2E {ext_wr_e2e_ns:.1f} ns / 1140 ns"
        )
        assert ext_wr_e2e_ns <= 850.0, f"MSX ext I/O write->fetch too slow: {ext_wr_e2e_ns:.1f} ns > 850 ns"
        print("[PASS] MSX ext I/O write->fetch timing budget check")

    print("\nALL CARTRIDGE BUS TESTS PASSED.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
