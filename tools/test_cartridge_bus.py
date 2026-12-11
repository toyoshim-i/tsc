#!/usr/bin/env python3
"""Cycle-accurate RP2350 PIO v1 & cartridge bus timing regression test suite.

Parses the actual PIO machine code and register configs directly from:
  - synth-aun/rp2350b_msx_bus.aun
  - synth-aun/rp2350b_fc_bus.aun
and verifies both functional correctness (skew, writes, refresh, /RESET,
zero-glitch SM1 output, Hi-Z release) and end-to-end timing budgets against
the compiled ARM Thumb-2 assembly (if present in target/).
"""

from __future__ import annotations

import os
import re
import sys
from dataclasses import dataclass, field
from typing import Dict, List, Optional, Tuple

CLK_MHZ = 150.0
NS_PER_CYC = 1000.0 / CLK_MHZ  # 6.6667 ns
BUF_IN_NS = 5.0   # 74LVC245A
SYNC_CYC = 2      # RP2350 2-stage GPIO input synchronizer
BUS_SW_NS = 1.0   # 74CB3T3245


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
    vals = re.findall(r"(?<![A-Za-z0-9_])(0x[0-9A-Fa-f_]+|\d+)(?:u32)?", m.group(1))
    return [int(v.replace("_", ""), 0) for v in vals]


def eval_u32_expr(expr: str) -> int:
    clean = re.sub(r"//.*", "", expr)
    clean = re.sub(r"u32\b", "", clean).replace("_", "").strip()
    return int(eval(clean, {"__builtins__": {}}, {}))


def parse_reg_writes(src: str, reg: str) -> List[int]:
    return [eval_u32_expr(m.group(1)) for m in re.finditer(rf"{reg}\s*=\s*([^;]+);", src)]


def configure_sm(src: str, mem: List[int], sm_idx: int, name: str) -> PioSM:
    execctrl = parse_reg_writes(src, f"PIO0_SM{sm_idx}_EXECCTRL")[-1]
    shiftctrl = parse_reg_writes(src, f"PIO0_SM{sm_idx}_SHIFTCTRL")[-1]
    pinctrl = parse_reg_writes(src, f"PIO0_SM{sm_idx}_PINCTRL")[-1]
    instrs = parse_reg_writes(src, f"PIO0_SM{sm_idx}_INSTR")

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
    src = open("synth-aun/rp2350b_msx_bus.aun").read()
    mem = [0] * 32
    for i, v in enumerate(parse_u32_array(src, "PIO_MSX_SM0_PROG")):
        mem[i] = v
    for i, v in enumerate(parse_u32_array(src, "PIO_MSX_SM2_PROG")):
        mem[4 + i] = v
    for i, v in enumerate(parse_u32_array(src, "PIO_MSX_SM3_PROG")):
        mem[8 + i] = v
    for i, v in enumerate(parse_u32_array(src, "PIO_MSX_SM1_PROG")):
        mem[12 + i] = v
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
        assert sm1.pc == 12, f"SM1 jumped out of loop (pc={sm1.pc}) - check 0xA063 encoding!"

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

    # 4. MSX /RESET with no slot activity -> SM3 pushes 1 event
    rst_low = msx_pins(sltsl=1, mreq=1, rd=1, wr=1, reset=0)
    for _ in range(8):
        for sm in (sm0, sm1, sm2, sm3):
            sm.step(rst_low)
    for _ in range(4):
        for sm in (sm0, sm1, sm2, sm3):
            sm.step(idle)
    assert len(sm3.rx_fifo) == 1, f"SM3 /RESET missed (fifo={len(sm3.rx_fifo)})"
    sm3.rx_fifo.pop(0)
    assert not sm0.rx_fifo and not sm2.rx_fifo

    return worst_sm0_cyc, worst_sm1_cyc


# ---------------------------------------------------------------------------
# Functional PIO Tests: Famicom Bus
# ---------------------------------------------------------------------------
def build_fc_pio() -> Tuple[PioSM, PioSM]:
    src = open("synth-aun/rp2350b_fc_bus.aun").read()
    mem = [0] * 32
    for i, v in enumerate(parse_u32_array(src, "PIO_SM0_PROG")):
        mem[i] = v
    for i, v in enumerate(parse_u32_array(src, "PIO_SM1_PROG")):
        mem[8 + i] = v
    return (
        configure_sm(src, mem, 0, "FC_SM0_CAP"),
        configure_sm(src, mem, 1, "FC_SM1_OUT"),
    )


def fc_pins(addr=0, romsel=1, data=0, rw=1, m2=0) -> int:
    return (
        (addr & 0x7FFF)
        | ((romsel & 1) << 15)
        | ((data & 0xFF) << 16)
        | ((rw & 1) << 24)
        | ((m2 & 1) << 25)
    )


def test_fc_pio() -> Tuple[int, int, float]:
    sm0, sm1 = build_fc_pio()
    idle = fc_pins(m2=0)

    # 1. FC Read (R/W=1): immediate capture + zero-glitch SM1 + Hi-Z on M2 fall
    for resp_byte in (0x5A, 0xE7):
        for _ in range(4):
            sm0.step(idle)
            sm1.step(idle)
        rd_p = fc_pins(addr=0x7FFC, romsel=0, rw=1, m2=1)
        cap_cyc = None
        for c in range(1, 10):
            sm0.step(rd_p)
            sm1.step(rd_p)
            if sm0.rx_fifo and cap_cyc is None:
                cap_cyc = c
        assert cap_cyc is not None and cap_cyc <= 3, f"FC Read capture slow: {cap_cyc}c"
        w = sm0.rx_fifo.pop(0)
        assert (w & 0x7FFF) == 0x7FFC and ((w >> 15) & 1) == 0 and ((w >> 24) & 1) == 1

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
            if op == "str" and (", #16]" in ins or ", #0]" in ins) and found_txf1 is False:
                # PIO0_TXF1 write is the final store before branching back to loop top
                if insns[-1].startswith("b "):
                    found_txf1 = True
        if found_txf1:
            break
        pos += 1
    assert found_txf1, f"ROM read fast-path store to PIO0_TXF1 not found in {fn_prefix}"
    return spin_cyc, read_cyc


def main() -> int:
    msx_sm0, msx_sm1 = test_msx_pio()
    print(f"[PASS] MSX PIO functional tests (skew, write, refresh, /RESET, zero-glitch SM1): SM0={msx_sm0}c, SM1={msx_sm1}c")

    fc_sm0, fc_sm1, fc_wr_ns = test_fc_pio()
    print(f"[PASS] FC  PIO functional tests (read, delayed write, zero-glitch SM1): SM0={fc_sm0}c, SM1={fc_sm1}c, WR sample={fc_wr_ns:.1f} ns")

    # Assembly end-to-end timing regression checks (when .asm build outputs exist)
    fc_asm = "target/aun-rp2350b-fc/rp2350b_fc.asm"
    msx_asm = "target/aun-rp2350b-msx/rp2350b_msx.asm"
    if os.path.exists(fc_asm):
        fc_spin, fc_read = measure_core1_rom_read(fc_asm, "core1_trampoline")
        fc_e2e_best = BUF_IN_NS + BUS_SW_NS + (SYNC_CYC + fc_sm0 + fc_read + fc_sm1) * NS_PER_CYC
        fc_e2e_worst = fc_e2e_best + max(0, fc_spin - 1) * NS_PER_CYC
        fc_margin_pct = (1.0 - fc_e2e_worst / 350.0) * 100.0
        print(
            f"[INFO] FC  E2E ROM read: Core1={fc_read}c (+0..{fc_spin-1}c jitter) | "
            f"best={fc_e2e_best:.1f} ns, worst={fc_e2e_worst:.1f} ns / 350 ns ({fc_margin_pct:.1f}% margin)"
        )
        # Regression guard: >= 35% E2E margin (<= 227 ns), Core 1 body <= 24c (160 ns)
        assert fc_read <= 24, f"FC Core 1 ROM read regressed: {fc_read}c > 24c"
        assert fc_e2e_worst <= 227.5, f"FC E2E worst latency regressed: {fc_e2e_worst:.1f} ns > 227.5 ns"
        print("[PASS] FC  E2E timing budget check")

    if os.path.exists(msx_asm):
        msx_spin, msx_read = measure_core1_rom_read(msx_asm, "core1_trampoline")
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
        # Regression guard: Core 1 body <= 34c, spin <= 6c, E2E worst <= 315 ns
        assert msx_spin <= 6, f"MSX Core 1 spin jitter regressed: {msx_spin}c > 6c"
        assert msx_read <= 34, f"MSX Core 1 ROM read regressed: {msx_read}c > 34c"
        assert msx_e2e_worst <= 315.0, f"MSX E2E worst latency regressed: {msx_e2e_worst:.1f} ns > 315 ns"
        print("[PASS] MSX E2E timing budget check")

    print("\nALL CARTRIDGE BUS TESTS PASSED.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
