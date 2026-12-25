"""Exercise the compiled RP2350 MIDI engine and FC composite device."""
from pathlib import Path
import re
import struct
from elftools.elf.elffile import ELFFile
from unicorn import Uc, UC_ARCH_ARM, UC_MODE_THUMB, UC_MODE_MCLASS, UC_HOOK_MEM_READ
from unicorn.arm_const import UC_ARM_REG_SP, UC_ARM_REG_R9, UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2
from test_fc_mapper import STOP
from test_fc_upload import Device, USB, RAM, STORE, encode, image, upload


def call(fc, name, *args):
    for reg, arg in zip((UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2), args):
        fc.cpu.reg_write(reg, arg)
    fc.call(name)


def render(fc):
    addr = 0x2007ff00  # unused tail of SRAM data, outside the growing code section
    call(fc, "chip_render_block", addr, addr + 64, addr + 128)
    return bytes(fc.cpu.mem_read(addr, 128))


def reset_bus(fc):
    fc.put(USB + 0x50, 1 << 19)
    fc.call("poll")


def config(fc):
    fc.cpu.mem_write(RAM, struct.pack("<BBHHH", 128, 6, 512, 0, 255))
    fc.put(USB + 0x50, 1 << 17)
    fc.call("poll")
    data = bytes(fc.cpu.mem_read(RAM + 256, 64))
    assert data[:5] == bytes([9, 2, 125, 0, 3])
    fc.put(USB + 0x58, 1)
    fc.call("poll")
    assert fc.cpu.mem_read(RAM + 128, 4) == struct.pack("<I", 0x843d)
    data += bytes(fc.cpu.mem_read(RAM + 256, 61))
    pos = 0
    endpoints = []
    while pos < len(data):
        assert data[pos] >= 2
        if data[pos + 1] == 5:
            endpoints.append(data[pos + 2])
        pos += data[pos]
    assert pos == 125 and endpoints == [1, 2, 130]
    fc.ctrl_transfer(0, 9, 1, 0, 0)


def send(fc, data):
    fc.cpu.mem_write(RAM + 448, bytes(data))
    fc.put(RAM + 148, len(data))
    fc.put(USB + 0x58, 32)
    fc.call("poll")
    for _ in range(9):
        if fc.cpu.mem_read(RAM + 149, 1)[0] & 4:
            return
        fc.call("poll")
    raise AssertionError("EP2 did not rearm")


def sysex(fc, msg):
    for i in range(0, len(msg), 3):
        chunk = msg[i:i + 3]
        cin = 4 if i + 3 < len(msg) else 4 + len(chunk)
        send(fc, [cin] + chunk + [0] * (3 - len(chunk)))


def pico_device():
    fw = Path("target/aun-pico2-eval/pico2_eval")
    fc = Device.__new__(Device)
    cpu = fc.cpu = Uc(UC_ARCH_ARM, UC_MODE_THUMB | UC_MODE_MCLASS)
    for addr, length in [(0x10000000, 0x100000), (0x20000000, 0x82000),
                         (RAM, 0x11000), (0xD0000000, 0x1000)]:
        cpu.mem_map(addr, length)
    with fw.with_suffix(".elf").open("rb") as f:
        for segment in ELFFile(f).iter_segments():
            cpu.mem_write(segment["p_vaddr"], segment.data())
    symbols = fw.with_suffix(".sym").read_text()
    fc.address = lambda name: int(re.search(rf"^([0-9A-Fa-f]+) .*__{name}_\d+$", symbols, re.M)[1], 16)
    fc.call("init_luts")
    call(fc, "reset", 1)
    fc.call("init_usb_midi")
    cpu.reg_write(UC_ARM_REG_R9, 0x20081000)
    cpu.reg_write(UC_ARM_REG_SP, 0x20081FFC)

    def usb_step(sie, bs):
        fc.put(USB + 0x50, sie)
        fc.put(USB + 0x58, bs)
        # Stop at the next poll. Emulated registers lack write-one-to-clear.
        polls = []
        def poll(uc, *args):
            if polls:
                uc.emu_stop()
            polls.append(1)
        hook = cpu.hook_add(UC_HOOK_MEM_READ, poll, begin=USB + 0x50, end=USB + 0x50)
        ctx = cpu.context_save()
        cpu.emu_start(fc.address("core1_usb_midi_loop") | 1, STOP, count=10000)
        cpu.context_restore(ctx)
        cpu.hook_del(hook)
        assert len(polls) == 2

    cpu.mem_write(RAM, struct.pack("<BBHHH", 128, 6, 512, 0, 255))
    usb_step(1 << 17, 0)
    desc = bytes(cpu.mem_read(RAM + 256, 64))
    usb_step(0, 1)
    desc += bytes(cpu.mem_read(RAM + 256, 37))
    assert desc[2] == 101 and desc[75] == 1 and desc[89] == 129
    cpu.mem_write(RAM, struct.pack("<BBHHH", 0, 9, 1, 0, 0))
    usb_step(1 << 17, 0)
    assert cpu.mem_read(RAM + 12, 4) == struct.pack("<I", 0xA8000180)
    assert cpu.mem_read(RAM + 8, 4) == struct.pack("<I", 0xA8000200)
    return fc, usb_step


def pico():
    fc, usb_step = pico_device()
    cpu = fc.cpu
    cpu.mem_write(RAM + 384, bytes([9, 159, 69, 120]))
    fc.put(RAM + 140, 4)
    usb_step(0, 8)
    fc.call("spsc_drain_to_core")
    reads = []
    cpu.hook_add(UC_HOOK_MEM_READ, lambda uc, typ, addr, *args: reads.append(addr),
                 begin=0x10000000, end=0x100fffff)
    audio = b"".join(render(fc) for _ in range(16))
    assert any(audio)
    assert not reads, reads[:3]
    print("[PASS] Pico 2 EP1, Core 1 queue, shared MIDI, audio and SRAM LUTs")
    return audio


def xfer():
    fc = Device()
    destinations = []
    for target, size in enumerate([262144, 4096, 4096, 32768]):
        for off, value in [(0, 0x41234), (4, 7), (8, size - 7)]:
            for i in range(3):
                fc.cycle(0x5120 + off + i, value >> (8 * i) & 255)
                fc.cycle(0x8000)
        fc.cycle(0x5123, target | 128)
        fc.cycle(0x8000)
        assert fc.cycle(0x5100) == 1
        fc.call("service_xfer")
        src, dst, n, ctrl = struct.unpack("<4I", fc.cpu.mem_read(0x50000100, 16))
        assert (src, n) == (0x10041234, 7), (src, dst, n, ctrl)
        assert ctrl & 1 and (ctrl >> 13 & 15) == 4
        assert 0x2000E000 <= dst - size + 7 < dst < 0x20080000
        destinations.append((dst - size + 7, dst + 7))
        fc.put(0x5000010C, ctrl | (1 << 26))
        fc.call("service_xfer")
        assert fc.cycle(0x5123) == target | 128
        fc.put(0x5000010C, ctrl)
        fc.call("service_xfer")
        assert fc.cycle(0x5123) == target
        fc.cycle(0x5124, 8)
        fc.cycle(0x8000)
        fc.cycle(0x5123, target | 128)
        fc.cycle(0x8000)
        fc.call("service_xfer")
        assert fc.cycle(0x5100) == 128
        assert fc.cycle(0x5123) == target
    regions = sorted(destinations)
    assert all(a[1] <= b[0] for a, b in zip(regions, regions[1:]))
    print("[PASS] XFER channel 4, four target bounds, BUSY and error readback")


def test():
    reference = pico()
    fc = Device()
    fc.call("init_luts")
    call(fc, "reset", 1)
    reset_bus(fc)
    config(fc)
    def voice(v, offset):
        fc.call("sync_read_mirror")  # Core 0 does this after every block
        return fc.cycle(0x5200 + v * 16 + offset)
    def cc(k, v):
        send(fc, [11, 176, k, v])
    send(fc, [9, 144, 69, 120])
    assert [voice(0, i) for i in range(5)] == [128, 0, 0, 69, 120]
    reads = []
    hook = fc.cpu.hook_add(UC_HOOK_MEM_READ, lambda uc, typ, addr, *args: reads.append(addr),
                           begin=0x10000000, end=0x100fffff)
    assert b"".join(render(fc) for _ in range(16)) == reference
    fc.cpu.hook_del(hook)
    assert not reads, reads[:3]
    cc(7, 80)
    cc(11, 90)
    assert voice(0, 4) == 120 * 80 * 90 // 16129
    cc(76, 55)
    assert voice(0, 11) == 247
    send(fc, [14, 224, 0, 96])
    assert voice(0, 9) == 1
    for k, v in [(101, 0), (100, 0), (6, 12), (38, 50), (99, 1), (6, 2)]:
        cc(k, v)
    assert [voice(0, 8), voice(0, 9)] == [64, 6]
    cc(120, 0)
    assert voice(0, 0) == 0
    send(fc, [9, 159, 60, 90, 9, 159, 64, 90, 9, 159, 67, 90])
    assert [voice(v, 3) for v in range(8, 11)] == [60, 64, 67]
    body = [64, 1, 16, 0, 2] + [0] * 14
    sysex(fc, [240, 65, 16, 66, 18] + body + [0, 247])
    assert voice(8, 0) == 128  # invalid checksum preserves the old map
    sysex(fc, [240, 65, 16, 66, 18] + body + [-sum(body) & 127, 247])
    assert voice(8, 0) == 0
    for note in [60, 61, 62]:
        send(fc, [9, 144, note, 100])
    assert [voice(v, 3) for v in range(2)] == [62, 61]
    sysex(fc, [240, 125, 1, 4, 2, 5, 3, 247])
    assert voice(0, 4) == 53
    send(fc, [9, 144, 62, 0])
    assert voice(0, 0) == 0 and voice(1, 0) == 128
    send(fc, [12, 192, 23, 0, 9, 144, 70, 80])
    assert voice(0, 1) == 23 and voice(1, 1) == 0
    # PCM at byte 4096, seven low bytes with alternating high bits.
    sysex(fc, [240, 125, 2, 0, 0, 32, 0, 0, 85, 1, 2, 3, 4, 5, 6, 7, 247])
    render(fc)
    assert bytes([129, 2, 131, 4, 133, 6, 135]) in bytes(fc.cpu.mem_read(0x2000f000, 0x71000))
    reset_bus(fc)
    assert voice(0, 0) == 0
    print("[PASS] USB descriptors, audio, CC, RPN, GS reserve, voice stealing and SysEx")
    config(fc)
    upload(fc, *encode(image(42)))
    reset_bus(fc)
    assert fc.ctrl_transfer(128, 6, 512, 0, 25)[2:5] == bytes([25, 0, 1])
    fc.ctrl_transfer(0, 9, 1, 0, 0)
    # Once the game owns the bus, a mode request must stall.
    fc.cycle(0x5024, 3)
    fc.cycle(0x5025, 0xA5)
    fc.cpu.mem_write(RAM, struct.pack("<BBHHH", 0x41, 0x55, 0, 0, 0))
    fc.put(USB + 0x50, 1 << 17)
    fc.call("poll")
    assert fc.cpu.mem_read(RAM + 128, 4) == struct.pack("<I", 0x800)
    fc.call("rearm_game")
    before = bytes(fc.cpu.mem_read(STORE, 0x40000))
    fc.ctrl_transfer(0x41, 0x55, 0, 0, b"")
    fc.put(USB + 0x58, 1)
    for _ in range(151):
        fc.call("poll")
    reset_bus(fc)
    config(fc)
    send(fc, [9, 144, 69, 100])
    assert any(b"".join(render(fc) for _ in range(16)))
    assert fc.cpu.mem_read(STORE, 0x40000) == before
    assert Device(before).cycle(0xE102) == 3
    print("[PASS] temporary synth mode preserves the cartridge")


if __name__ == "__main__":
    xfer()
    test()
