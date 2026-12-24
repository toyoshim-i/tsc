"""Count executed Thumb instructions on release RP2350 images, not elapsed cycles."""
import argparse
from collections import Counter
from hashlib import sha256
from pathlib import Path
import re
import struct

from elftools.elf.elffile import ELFFile
from unicorn import Uc, UC_ARCH_ARM, UC_MODE_THUMB, UC_MODE_MCLASS, UC_HOOK_CODE, UC_HOOK_MEM_READ
from unicorn.arm_const import (UC_ARM_REG_PC, UC_ARM_REG_LR, UC_ARM_REG_R0, UC_ARM_REG_R1,
                               UC_ARM_REG_R2, UC_ARM_REG_R3, UC_ARM_REG_SP, UC_ARM_REG_R9)

IMAGES = {'fc': 'rp2350b_fc', 'pico': 'pico2_eval', 'msx': 'rp2350b_msx'}
STOP = 0x20081ff0
OUT = 0x20081000
CYCLES_PER_BLOCK = 150_000_000 * 32 // 48_000
# Empirical Cortex-M33 CPI: Pico 2 hardware DWT cycles measured at d69e8e6 divided by this
# profiler's counts for the same source and compiler. 1.113 at idle, 1.131..1.141 on O1/16,
# F3, X1, P1, P2, P3 and P5. Measure again after large changes to the generated code.
EST_CPI = 1.14
INSN_BUDGET = int(CYCLES_PER_BLOCK / EST_CPI)


class Image:
    def __init__(self, target):
        name = IMAGES[target]
        base = Path('target', 'aun-' + name.replace('_', '-'), name)
        self.cpu = cpu = Uc(UC_ARCH_ARM, UC_MODE_THUMB | UC_MODE_MCLASS)
        for addr, size in [(0x10000000, 0x400000), (0x20000000, 0x82000), (0x50000000, 4096)]:
            cpu.mem_map(addr, size)
        with base.with_suffix('.elf').open('rb') as f:
            elf = ELFFile(f)
            segs = [s for s in elf.iter_segments() if s['p_type'] == 'PT_LOAD']
            # Load Flash LMA copies first, then SRAM VMA; for FC overlays sharing
            # the same SramCode window, load Synth (largest overlay) last so synth
            # functions are resident without needing a state swap.
            overlay_vmas = set()
            seen = set()
            for seg in segs:
                v = seg['p_vaddr']
                if v in seen:
                    overlay_vmas.add(v)
                seen.add(v)
            for seg in segs:
                p, v, d = seg['p_paddr'], seg['p_vaddr'], seg.data()
                if p != v and 0x10000000 <= p < 0x10400000:
                    cpu.mem_write(p, d)
                if v not in overlay_vmas:
                    cpu.mem_write(v, d)
            for v in overlay_vmas:
                best = max((s for s in segs if s['p_vaddr'] == v), key=lambda s: s['p_filesz'])
                cpu.mem_write(v, best.data())
        symbols = base.with_suffix('.sym').read_text()
        self.fn = {}
        for addr, name in re.findall(r'^([0-9a-fA-F]+) (__\S+?)_\d+$', symbols, re.M):
            if '__bb' in name:
                continue
            if '__ovlclone_' in name:
                if not name.endswith('__ovlclone_0_1'):
                    continue
                name = name[:-len('__ovlclone_0_1')]
            self.fn[name.rsplit('__', 1)[-1]] = int(addr, 16)
        self.msx = target == 'msx'
        self.call('init_luts')
        if self.msx:
            self.call('chip_reset')
        else:
            self.call('reset', 0)
        self.blank = bytes(cpu.mem_read(0x20000000, 0x82000))

    def call(self, fn, *args):
        cpu = self.cpu
        cpu.reg_write(UC_ARM_REG_R9, 0x20080000)
        cpu.reg_write(UC_ARM_REG_SP, OUT)
        cpu.reg_write(UC_ARM_REG_LR, STOP | 1)
        for reg, val in zip((UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2, UC_ARM_REG_R3), args):
            cpu.reg_write(reg, val)
        cpu.emu_start(self.fn[fn] | 1, STOP, count=2_000_000)
        assert cpu.reg_read(UC_ARM_REG_PC) == STOP, fn

    def write(self, reg, value):
        # MSX inlines the register queue in the main loop. Use its compiled
        # application function, after opening the block snapshot.
        self.call('apply_event' if self.msx else 'chip_write_reg', reg, value)

    def data(self, target, data):
        for reg in (80, 81, 82):
            self.write(reg, 0)
        self.write(83, target)
        for b in data:
            self.write(84, b)

    def render(self):
        self.call('chip_render_block', OUT, OUT + 64, OUT + 128)

    def sync(self):
        # Copy the telemetry (and, on MSX, the voice registers) into the page the host reads.
        # The page itself lives above the output buffers here.
        page = OUT + 1024
        if self.msx:
            self.call('chip_sync_read_mirror', page)
            self.call('seq_sync_read_mirror', page)
        elif 'chip_sync_sound_page' in self.fn:
            self.call('chip_sync_sound_page', page)
            self.call('seq_sync_sound_page', page)

    def setup(self, voices, width=2, length=1024, mode=1, filt=0, heavy=False,
              link=0, pitch=69, noise=False, send=0, rate=48000):
        self.cpu.mem_write(0x20000000, self.blank)
        if self.msx:
            self.call('ev_begin_block')
        patch = bytearray(64)
        patch[0] = 255 if noise else 0
        patch[2:9] = bytes([0, 112, filt, 0, 127, 0, send])
        if heavy:
            patch[11:16] = bytes([5, 100, 16, 40, 40])
            patch[16:49] = bytes([0, 48, 64, 0, 40, 110, 127, 90, 90, 0, 0]) * 3
            for i, dest in enumerate([1, 2, 3, 8]):
                patch[49 + 2*i:51 + 2*i] = bytes([(i % 3) * 64 + dest, 127 if not i else 8])
        self.data(0, bytes(range(256)) * 8)
        self.data(1, struct.pack('<IIII', 0, 0, length * width,
                                 rate | ((mode | (4 if width == 2 else 0)) << 24)))
        self.data(2, patch)
        self.write(65, 48)
        for i in range(voices):
            reg = 256 + 16*i
            self.write(reg + 3, pitch)
            self.write(reg + 4, 100)
            self.write(reg + 7, 127)
            self.write(reg + 12, int(link == 1 and i % 2))
            if not link or i % 2:
                self.write(reg, 128)
        for _ in range(3):
            if not self.msx:
                self.call('seq_step')
            self.render()
            self.sync()

    def measure(self, action):
        hits = Counter()
        reads = Counter()
        def execute(cpu, pc, size, _):
            hits[pc] += 1
        def read(cpu, access, addr, size, value, _):
            reads[addr] += 1
        # Unicorn attaches code hooks at translation time.
        self.cpu.ctl_flush_tb()
        code = self.cpu.hook_add(UC_HOOK_CODE, execute)
        data = self.cpu.hook_add(UC_HOOK_MEM_READ, read, begin=0x10000000, end=0x10ffffff)
        action()
        self.cpu.hook_del(code)
        self.cpu.hook_del(data)
        self.cpu.ctl_flush_tb()
        return sum(hits.values()), sum(n for pc, n in hits.items() if pc < 0x20000000), sum(reads.values())


def scenarios():
    yield 'idle', dict(voices=0)
    for n in [1, 4, 8, 12, 16]:
        yield f'O1/{n}', dict(voices=n)
    for label, options in [
        ('O2', dict(length=16)), ('O3', dict(width=1)), ('O4', dict(length=3)),
        ('O5', dict(length=3, mode=3)), ('O10', dict(length=1, pitch=127)),
        ('O13', dict(noise=True, pitch=127)), ('O14', dict(link=1)),
        ('F1', dict(filt=1)), ('F2', dict(filt=2)),
        ('F3', dict(filt=3)), ('Notch', dict(filt=4)), ('M2', dict(send=127)),
        ('M4', {}), ('X1', dict(filt=3, heavy=True, send=127, link=1, length=2, width=1, mode=3)),
        ('P1', dict(filt=3, heavy=True, send=127)), ('P2', dict(filt=3, heavy=True, send=127)),
        ('P3', {}), ('P4', {}), ('P5', {}), ('P6', {}),
    ]:
        yield label, dict(voices=8 if label == 'P1' else 16, **options)


def check_release(m):
    # Even-numbered held flags clear at key-off, even when the volume EG keeps
    # every voice active. A register mirror alone would miss a bad store.
    m.setup(16, heavy=True)
    if m.msx:
        m.call('ev_begin_block')
    before = m.cpu.mem_read(0x20010000, 0x70000)
    for i in range(0, 16, 2):
        m.write(256 + 16*i, 0)
    if not m.msx:
        m.call('seq_step')
    after = m.cpu.mem_read(0x20010000, 0x70000)
    assert any(after[pos:pos+16] == bytes([0, 1]) * 8 for pos in
               (match.start() for match in re.finditer(b'(?=\x01{16})', before))), 'held flags'


def prime_loop(image):
    # A's next delta starts at byte 255. Long text moves the reader to
    # pages 4 and 5. Model each DMA completing before the next block.
    start = 0x60000 + 228
    track = (bytes.fromhex('00 ff 06 01 41 04 ff 01 86 00') + bytes(768)
             + bytes.fromhex('04 ff 06 01 42 00 ff 01 82 00') + bytes(256)
             + bytes.fromhex('00 ff 2f 00'))
    image.cpu.mem_write(0x10000000 + start, struct.pack(
        '>4sIHHH4sI', b'MThd', 6, 0, 1, 750, b'MTrk', len(track)) + track)
    for i in range(3):
        image.write(72 + i, (start >> (8 * i)) & 255)
    image.write(49, 3)
    image.write(48, 1)
    pages = []
    for _ in range(10):
        image.call('seq_step')
        src, dst, count = struct.unpack('<III', image.cpu.mem_read(0x50000140, 12))
        if count:
            pages.append(src)
            image.cpu.mem_write(dst, bytes(image.cpu.mem_read(src, count * 4)))
            image.cpu.mem_write(0x50000148, bytes(4))
        image.render()
    assert pages == [0x10060000 + i*256 for i in (0, 1, 2, 4, 5)], pages


def check_reverb_tail():
    # The single-block cases finish before feedback has traversed the FDN.
    # Reference PCM from the Rust reference (tsc-synth), including all three 32-sample channels.
    image = Image('fc')
    image.setup(4, send=127)
    for reg, value in [(65, 127), (66, 112), (67, 54), (68, 1)]:
        image.write(reg, value)
    digest = sha256()
    for block in range(512):
        if block == 64:
            for voice in range(4):
                image.write(256 + 16 * voice, 0)
        image.call('seq_step')
        image.render()
        digest.update(image.cpu.mem_read(OUT, 3 * 32 * 2))
    expected = 'c78182179788f1b7dbc2b36aeb8acb6cd93118e3ef83aec91fb5e4e148d96220'
    assert digest.hexdigest() == expected, f'FC reverb PCM changed: {digest.hexdigest()}'


def run(target):
    if target == 'fc':
        check_reverb_tail()
    image = Image(target)
    check_release(image)
    print(target, 'case input+seq render sync SDM total est% XIP-insn XIP-data-reads status')
    cases = list(scenarios())
    if not image.msx:
        cases.extend([('SMF-wait', dict(voices=16)), ('SMF-8', dict(voices=8)),
                      ('SMF-return', dict(voices=16))])
    for label, params in cases:
        image.setup(**params)
        if label == 'SMF-return':
            prime_loop(image)
        elif label.startswith('SMF'):
            track = b''
            if label == 'SMF-8':
                track = b''.join(bytes([0, 0x9f, key, 100]) for key in range(60, 68))
            track += bytes.fromhex('83 60 ff 2f 00')
            image.data(3, struct.pack('>4sIHHH4sI', b'MThd', 6, 0, 1, 480, b'MTrk', len(track)) + track)
            image.call("seq_step")  # Upload is complete before timing Play.
            image.render()
            image.write(48, 1)
            if label == 'SMF-wait':
                image.call('seq_step')
                image.render()

        def events():
            if image.msx:
                image.call('ev_begin_block')
            if label == 'P6':
                image.data(0, bytes(42))
            elif label in ('P4', 'M4'):
                for i in range(16):
                    reg = 256 + 16*i
                    if label == 'M4':
                        image.write(reg + 4, 40)
                    else:
                        for off, val in [(4, 90), (8, 0), (9, 1), (10, 20)]:
                            image.write(reg + off, val)
            elif label in ('P1', 'P2', 'P3', 'P5'):
                # RP2350 USB-MIDI / SMF budget caps heavy channel events at 8 per 32-sample block.
                # P1 keys voices 8..15 over 8 active voices to reach 16.
                voices = range(8, 16) if label == 'P1' else range(8)
                keyon_buf = OUT + 512
                has_burst = 'chip_write_voice_regs' in image.fn
                if has_burst and label != 'P5':
                    image.cpu.mem_write(keyon_buf, bytes([0, 0, 69, 100, 0, 0, 127, 0, 0, 0, 0, 0]))
                for i in voices:
                    reg = 256 + 16*i
                    if label == 'P2':
                        if 'chip_key_off' in image.fn:
                            image.call('chip_key_off', i)
                        else:
                            image.write(reg, 0)
                    if label == 'P5':
                        image.write(reg + 1, 0)
                        image.write(reg, 128)
                    elif has_burst:
                        image.call('chip_write_voice_regs', i, keyon_buf, 128, 1)
                    else:
                        for off, val in enumerate([0, 0, 69, 100, 0, 0, 127, 0, 0, 0, 0, 0], 1):
                            image.write(reg + off, val)
                        image.write(reg, 128)
            if not image.msx:
                image.call('seq_step')

        stages = [events, image.render, image.sync, lambda: image.call('sdm_submit_block', OUT, OUT+64, OUT+128)]
        counts = [image.measure(action) for action in stages]
        if label == 'SMF-return':
            assert image.cpu.mem_read(0x50000148, 4) == bytes(4)
        total, code, data = map(sum, zip(*counts))
        est_pct = total * EST_CPI * 100.0 / CYCLES_PER_BLOCK
        status = 'IPC>1' if total > CYCLES_PER_BLOCK else ('OVER' if total > INSN_BUDGET else '-')
        print(target, label, *(row[0] for row in counts), total, f'{est_pct:.1f}%', code, data,
              status, flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('targets', nargs='*', default=list(IMAGES), metavar='fc|msx|pico')
    for target in parser.parse_args().targets:
        if target not in IMAGES:
            parser.error(f'unknown target {target}')
        run(target)
