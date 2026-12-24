#!/usr/bin/env python3
"""Fixed, reproducible RP2350 Cortex-M33 cycle & headroom ruler for TSC-16."""

import re
import sys
from pathlib import Path


def parse_asm(path: Path):
    text = path.read_text()
    funcs = {}
    cur_fn = None
    cur_bb = "entry"
    for line in text.splitlines():
        m_fn = re.match(r"^// fn (\S+)", line.strip())
        if m_fn:
            cur_fn = m_fn.group(1).strip()
            cur_bb = "entry"
            funcs[cur_fn] = {"entry": []}
            continue
        if cur_fn is None:
            continue
        m_lbl = re.match(r"^([a-zA-Z0-9_]+):$", line)
        if m_lbl and "__bb" in m_lbl.group(1):
            cur_bb = "bb" + m_lbl.group(1).split("__bb")[-1]
            funcs[cur_fn].setdefault(cur_bb, [])
            continue
        s = line.strip()
        if s == ".end_sram_code" or s.startswith("__aun_"):
            cur_fn = None
            continue
        if s and not s.startswith((";", ".", "//")):
            funcs[cur_fn][cur_bb].append(s)
    return text, funcs


def bb_cost(insns):
    cyc = 0
    r9 = 0
    for ins in insns:
        op = ins.split()[0].lower()
        if "[r9" in ins:
            r9 += 1
        if op.startswith(("push", "pop", "ldm", "stm")):
            cyc += 1 + ins.count(",") + 1
        elif op.startswith(("ldr", "str")):
            cyc += 2
        elif (
            op.startswith(("bl", "bx", "b.", "b ", "cbz", "cbnz")) or op == "b"
        ):
            cyc += 2
        elif op.startswith("it"):
            cyc += 0
        elif op in ("sdiv", "udiv"):
            cyc += 6
        else:
            cyc += 1
    return len(insns), cyc, r9


def fn_totals(bbs):
    ti = tc = tr9 = 0
    for insns in bbs.values():
        ni, nc, nr9 = bb_cost(insns)
        ti += ni
        tc += nc
        tr9 += nr9
    return ti, tc, tr9


def main():
    root = Path(__file__).resolve().parents[4]
    fc_path = root / "target/aun-rp2350b-fc/rp2350b_fc.asm"
    msx_path = root / "target/aun-rp2350b-msx/rp2350b_msx.asm"
    p2_path = root / "target/aun-pico2-eval/pico2_eval.asm"

    if not fc_path.exists():
        print(f"Missing {fc_path}; build rp2350b_fc first.", file=sys.stderr)
        return 1

    fc_text, fc = parse_asm(fc_path)

    print("=== 1. ScratchX Headroom (limit: 2,048 B) ===")
    for lbl, p in [("rp2350b_fc", fc_path), ("rp2350b_msx", msx_path), ("pico2_eval", p2_path)]:
        if p.exists():
            t = p.read_text()
            offs = [int(m) for m in re.findall(r"\[r9,\s*#(\d+)\]", t)]
            mx = max(offs) if offs else 0
            print(f"  {lbl:12s}: max [r9, #off] = {mx:4d} / 2048 B ({100*mx/2048:4.1f}%)")

    print("\n=== 2. Cortex-M33 DSP & Bit-Op Mnemonics (rp2350b_fc.asm) ===")
    mns = ["smulwb", "smlawb", "smulwt", "smlawt", "smmla", "smull", "smlal", "pkhbt", "ssat", "usat", "rsb", "tst", "ubfx", "ldrsh"]
    counts = [f"{m}={len(re.findall(rf'^\s+{m}\b', fc_text, re.M))}" for m in mns]
    print("  " + "  ".join(counts))
    for name, blocks in fc.items():
        insns = [ins for block in blocks.values() for ins in block]
        sat16 = sum(bool(re.match(r"ssat \w+, #16\b", ins)) for ins in insns)
        smmla = sum(ins.startswith("smmla ") for ins in insns)
        if sat16 or smmla:
            print(f"  {name:34s}: ssat #16={sat16:2d}  smmla={smmla:2d}")

    print("\n=== 3. Hot Function Totals (rp2350b_fc.asm) ===")
    for name in [
        "synth__core__update_voice_control",
        "synth__core__render_osc_16bit_fast",
        "synth__core__render_voice_block",
        "synth__core__render_voice_svf",
        "synth__core__render_voice_mix",
        "synth__core__reverb_process_24k",
        "rp2350__sdm__modulate_ch_u16_strided__ovlclone_0_1",
        "rp2350__sdm__modulate_ch_u16__ovlclone_0_1",
        "fc__bus__core1_bus_loop",
    ]:
        if name in fc:
            ti, tc, tr9 = fn_totals(fc[name])
            print(f"  {name:34s}: {ti:4d} insns | [r9]: {tr9:3d} ({100*tr9/max(1,ti):4.1f}%)")

    print("\n=== 4. Core 1 0-Wait ROM Read Latency (150 MHz, CFG-tracked) ===")
    import sys as _sys
    _sys.path.insert(0, str(Path("tools").resolve()))
    import test_cartridge_bus as _bus
    fc_spin, fc_read = _bus.measure_core1_rom_read(str(fc_path), "core1_bus_loop")
    print(f"  Famicom (<=52c / 350ns): Core1={fc_read:2d}c (+0..{fc_spin-1}c jitter) -> ~{fc_read*1000/150:3.0f} ns (body)")
    if msx_path.exists():
        msx_spin, msx_read = _bus.measure_core1_rom_read(str(msx_path), "core1_msx_bus_loop")
        print(f"  MSX     (<=42c / 280ns): Core1={msx_read:2d}c (+0..{msx_spin-1}c jitter) -> ~{msx_read*1000/150:3.0f} ns (body)")

    print("\n=== 5. Core 0 Hot Loops (per-iteration cycles) ===")
    for fn, bbs in [
        ("synth__core__render_osc_16bit_fast", ["bb1", "bb2", "bb6", "bb7"]),
        ("synth__core__render_voice_svf", ["bb4", "bb5", "bb12", "bb17"]),
        ("synth__core__render_voice_mix", ["bb14", "bb15"]),
        ("synth__core__render_voice_mix", ["bb18", "bb19"]),
    ]:
        if fn in fc:
            tc = tr9 = 0
            parts = []
            for bb in bbs:
                if bb in fc[fn]:
                    _, nc, nr9 = bb_cost(fc[fn][bb])
                    tc += nc
                    tr9 += nr9
                    parts.append(f"{bb}:{nc}c({nr9}r9)")
            print(f"  {fn:34s}: ~{tc:3d} cyc/sample ({tr9:2d}r9) -> {tc*512:7d} cyc/block | {' '.join(parts)}")

    for fn in ["rp2350__sdm__modulate_ch_u16_strided__ovlclone_0_1", "rp2350__sdm__modulate_ch_u16__ovlclone_0_1"]:
        if fn in fc:
            # Sum all loop-body BBs (exclude entry, bb0..bb4)
            loop_bbs = [b for b in fc[fn] if b.startswith("bb") and int(b[2:]) >= 5]
            tc = tr9 = strs = 0
            for b in loop_bbs:
                _, nc, nr9 = bb_cost(fc[fn][b])
                tc += nc
                tr9 += nr9
                strs += sum(1 for i in fc[fn][b] if i.startswith("str") and "[r9" not in i)
            unroll = max(1, strs)
            per_tick = tc / unroll
            print(f"  {fn:34s}: ~{per_tick:4.1f} cyc/tick ({unroll}x unroll, {tr9}r9) -> {int(per_tick*800):6d} cyc/block")

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
