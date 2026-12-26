"""Exercise both SMF sources with compiled RP2350 firmware and a delayed DMA."""
from functools import lru_cache
import struct
from unicorn import UC_HOOK_MEM_WRITE, UC_HOOK_MEM_READ
from test_rp2350_midi import Device, RAM, call, config, pico_device, render, reset_bus, sysex
from seq_midi import messages
from test_rp2350_bank import bank

DMA = 0x50000140
XIP = 0x10000000
EOT = bytes.fromhex('00 ff 2f 00')
A = bytes.fromhex('00 ff 06 01 41')
B = bytes.fromhex('00 ff 06 01 42')


def smf(events, ppqn=750):
    return struct.pack('>4sIHHH4sI', b'MThd', 6, 0, 1, ppqn, b'MTrk', len(events)) + events


def board():
    fc = Device()
    fc.address = lru_cache(None)(fc.address)
    fc.call('init_luts')
    call(fc, 'reset', 1)
    reset_bus(fc)
    config(fc)
    return fc


def write(fc, reg, value):
    fc.cycle(0x5100 + reg, value)
    fc.cycle(0x8000)


def play(fc, start, flags):
    for i in range(3):
        write(fc, 0x48 + i, (start >> (8 * i)) & 255)
    write(fc, 0x31, flags)
    write(fc, 0x30, 1)


def block(fc):
    fc.call('spsc_drain_to_core')
    fc.call('seq_step')
    fc.call('service_xfer')
    fc.call('sync_read_mirror')
    return fc.cycle(0x5100), fc.cycle(0x5200), fc.cycle(0x5203)


def ram(fc, start, data):
    write(fc, 0x53, 3)
    for i in range(3):
        write(fc, 0x50 + i, (start >> (8 * i)) & 255)
    for value in data:
        write(fc, 0x54, value)


def test_ram():
    fc = board()
    song = smf(bytes.fromhex('00 90 3c 60 04 40 60 04 40 00') + EOT)
    addr = 32768 - len(song)
    ram(fc, addr, song)
    play(fc, addr, 0)
    assert block(fc) == (2, 128, 60)
    assert any(b''.join(render(fc) for _ in range(4)))
    write(fc, 0x30, 3)
    assert block(fc)[0] == 0
    assert fc.cycle(0x5204) == 0
    write(fc, 0x30, 1)
    assert block(fc) == (2, 128, 60)
    assert fc.cycle(0x5204) == 96
    for _ in range(2):
        assert block(fc) == (2, 128, 60)
    assert block(fc) == (2, 128, 64)
    for _ in range(4):
        last = block(fc)
    assert last[:2] == (0, 0), last
    play(fc, addr + 1, 0)
    assert block(fc)[0] == 128
    play(fc, 32767, 0)
    assert block(fc)[0] == 128
    print('[PASS] FC DATA port, nonzero offset, running status, pause, resume, EOT and bounds')


def test_xfer():
    fc = board()
    song = smf(bytes.fromhex('00 90 43 60 10 80 43 00') + EOT)
    fc.cpu.mem_write(XIP + 0x78001, song)
    for dst in (0x2041, 0x102):
        for offset, value in [(0x20, 0x78001), (0x24, len(song)), (0x28, dst)]:
            for i in range(3):
                write(fc, offset + i, (value >> (8 * i)) & 255)
        write(fc, 0x23, 0x83)
        playing = 2 if dst == 0x102 else 0
        assert fc.cycle(0x5100) == playing | 1
        fc.call('service_xfer')
        src, address, n, ctrl = struct.unpack('<4I', fc.cpu.mem_read(0x50000100, 16))
        assert src == XIP + 0x78001 and n == len(song)
        fc.cpu.mem_write(address, bytes(fc.cpu.mem_read(src, n)))
        fc.call('service_xfer')
        assert fc.cycle(0x5100) == playing
        play(fc, dst, 0)
        assert block(fc) == (2, 128, 67)
    print('[PASS] Flash to two RAM offsets via XFER, concurrent playing and BUSY bits')


def test_bank():
    fc = board()
    old, new = bytearray(bank()), bytearray(bank())
    for slot in (7, 9):
        old[1088 + slot * 64 + 20] = 100  # EG0 release
    # Samples of the new bank which are easy to hear with the old patches
    new[9280:] = bytes([0, 127]) * ((len(new) - 9280) // 2)

    def load(data):
        fc.cpu.mem_write(XIP + 0x80000, bytes(data))
        for i in range(3):
            write(fc, 0x20 + i, 0x80000 >> (8 * i) & 255)
        write(fc, 0x23, 0x84)
        outputs = []
        while fc.cycle(0x5100) & 1:
            fc.call('service_xfer')
            outputs.append(render(fc))
            src, dst, n, ctrl = struct.unpack('<4I', fc.cpu.mem_read(0x50000100, 16))
            fc.cpu.mem_write(dst, bytes(fc.cpu.mem_read(src, n)))
        assert len(outputs) == 6
        return outputs

    load(old)
    write(fc, 0x41, 127)
    ram(fc, 0, smf(bytes.fromhex('00 c1 07 00 91 3c 7f 90 00 81 3c 00') + EOT))
    play(fc, 0, 0)
    for _ in range(100):
        block(fc)
        render(fc)
    write(fc, 0x30, 0)
    block(fc)
    # The note rings on after Stop, but not into the next bank.
    assert all(any(render(fc)) for _ in range(8))
    assert not any(map(any, load(new)))
    assert not any(any(render(fc)) for _ in range(100))
    print('[PASS] A bank load ends ringing notes and the reverb')


def test_usb():
    fc = board()
    song = smf(A + bytes.fromhex('00 90 45 7f 03 80 45 00') + B + EOT)
    for msg in messages(song, 256, True):
        sysex(fc, list(msg))
    for _ in range(10):
        assert block(fc) == (2, 128, 69)
    write(fc, 0x30, 0)
    assert block(fc)[:2] == (0, 0)
    play(fc, 256, 0)
    for _ in range(4):
        last = block(fc)
    assert last[:2] == (0, 0)
    print('[PASS] USB SysEx to RAM, register burst, optional markers and Stop')


def test_stream():
    fc = board()
    # First event after A begins at byte 255. Skip well beyond both
    # saved pages, and put another note in the distant page before B.
    start = 0x60000 + 255 - 22 - len(A)
    skip = bytes.fromhex('00 ff 01 86 00') + bytes(768)
    song = smf(A + bytes.fromhex('00 90 3c 70') + skip +
               bytes.fromhex('06 80 3c 00 00 90 48 70 06 80 48 00') + B +
               bytes.fromhex('00 ff 01 82 00') + bytes(256) + EOT)
    fc.cpu.mem_write(XIP + start, song)
    requests = []
    pending = []
    reads = []

    def trigger(cpu, access, address, size, ctrl, user):
        src, dst, count = struct.unpack('<III', cpu.mem_read(DMA, 12))
        assert not pending and count == 64 and src % 256 == 0
        assert ctrl == (63 << 17 | 5 << 13 | 0x5b)
        requests.append(src)
        pending.append((src, dst, ctrl))

    fc.cpu.hook_add(UC_HOOK_MEM_WRITE, trigger, begin=DMA + 12, end=DMA + 12)
    fc.cpu.hook_add(UC_HOOK_MEM_READ, lambda uc, typ, addr, *args: reads.append(addr),
                    begin=XIP, end=XIP + 0xfffff)
    play(fc, start, 3)
    notes = []
    for i in range(60):
        state, key, note = block(fc)
        assert state == 2, (i, state, requests)
        if key and (not notes or notes[-1][1] != note):
            notes.append((i, note))
        if pending:
            src, dst, ctrl = pending[0]
            if fc.cpu.mem_read(DMA + 15, 1)[0] & 4:
                fc.cpu.mem_write(dst, bytes(fc.cpu.mem_read(src, 256)))
                fc.put(DMA + 12, ctrl)
                pending.clear()
            else:
                fc.put(DMA + 12, ctrl | 1 << 26)
    assert not reads, reads[:5]
    assert len(notes) >= 6, (notes, requests)
    assert requests.count(XIP + 0x60000) == requests.count(XIP + 0x60100) == 1, requests
    # Both distant pages must have replaced the original rolling pages.
    assert requests.count(XIP + 0x60400) >= 2 and requests.count(XIP + 0x60500) >= 2
    for (i, note), (j, other) in zip(notes, notes[1:]):
        assert note != other and j - i == 6, notes
    print('[PASS] Delayed high-priority DMA, no CPU XIP reads, two-page loop cache', notes)


def test_pico():
    fc, step = pico_device()
    # Exercise the command-line sender with multiple absolute-address
    # chunks and a final short 7-bit group.
    song = smf(bytes.fromhex('00 ff 01 82 00') + bytes(256) +
               bytes.fromhex('00 90 45 7f 82 00 80 45 00') + EOT)
    for msg in messages(song, 0x5101):
        events = bytearray()
        for j in range(0, len(msg), 3):
            piece = msg[j:j + 3]
            events.append(4 if j + 3 < len(msg) else 4 + len(piece))
            events.extend(piece.ljust(3, b'\0'))
        for i in range(0, len(events), 64):
            packet = events[i:i+64]
            fc.cpu.mem_write(RAM + 384, bytes(packet))
            fc.put(RAM + 140, len(packet))
            step(0, 8)
            fc.call('spsc_drain_to_core')
            fc.call('seq_step')
            render(fc)
    assert any(b''.join(render(fc) for _ in range(8)))
    print('[PASS] Pico 2 EP1 multipart SMF upload, register command and audio')


def test_control():
    fc = board()
    for bad in (b'\x81' * 4, b'\0\xff\x51\x03\0\0\0', b'\0\xff\x01\x7f', b'\0\x90'):
        ram(fc, 0, smf(bad))
        play(fc, 0, 0)
        assert block(fc)[0] == 128, bad
    ram(fc, 0, smf(A + B + EOT))
    play(fc, 0, 2)
    assert block(fc)[0] == 0
    # Default 750 PPQN gives one tick per block. Double the tempo at tick
    # 3 and verify the initial tempo is restored on the next iteration.
    ram(fc, 0, smf(A + bytes.fromhex('00 90 30 60 03 ff 51 03 03 d0 90 '
                                     '00 90 40 60 04 80 40 00') + B + EOT))
    play(fc, 0, 2)
    assert [block(fc)[2] for _ in range(15)] == [48, 48, 48, 64, 64] * 3
    # The loop flag counts at each B. A pause does not lose the position.
    tail = bytes.fromhex('00 90 43 60 02 80 43 00') + EOT
    ram(fc, 0, smf(A + bytes.fromhex('00 90 30 60 02 80 30 00') + B + tail))
    for flags, change in ((2, 0), (0, 2)):
        play(fc, 0, flags)
        assert block(fc)[2] == 48
        write(fc, 0x30, 3)
        block(fc)
        write(fc, 0x31, change)
        write(fc, 0x30, 1)
        notes = [block(fc)[2] for _ in range(8)]
        assert (67 in notes) == (change == 0), (flags, notes)
        if change:
            write(fc, 0x31, 0)
            assert 67 in [block(fc)[2] for _ in range(4)]
        write(fc, 0x30, 0)
        block(fc)
    ram(fc, 0, smf(A + bytes.fromhex('00 90 30 60 03 ff 51 03 03 d0 90 '
                                     '00 90 40 60 04 80 40 00') + B + EOT))
    play(fc, 0, 2)
    block(fc)
    write(fc, 0x30, 2)
    fc.call("spsc_drain_to_core")
    for _ in range(750):
        fc.call('seq_step')
    fc.call('sync_read_mirror')
    assert 0 < fc.cycle(0x5204) < 96
    for _ in range(749):
        fc.call('seq_step')
    assert block(fc)[:2] == (0, 0)
    print('[PASS] Invalid SMFs, zero-time loop, tempo restoration and Fadeout')


def test_restart():
    fc = board()
    for msg in messages(None, 0x60000, True):
        sysex(fc, list(msg))
    assert block(fc)[0] == 2
    ctrl, = struct.unpack('<I', fc.cpu.mem_read(DMA + 12, 4))
    fc.put(DMA + 12, ctrl | 1 << 26)
    play(fc, 0x70000, 1)
    assert block(fc)[0] == 2
    assert fc.cpu.mem_read(DMA, 4) == struct.pack('<I', XIP + 0x60000)
    fc.put(DMA + 12, ctrl)
    assert block(fc)[0] == 2
    assert fc.cpu.mem_read(DMA, 4) == struct.pack('<I', XIP + 0x70000)
    write(fc, 0x30, 0)
    assert block(fc)[0] == 0
    print('[PASS] Restart during DMA discards the old fill')


if __name__ == '__main__':
    test_ram()
    test_xfer()
    test_bank()
    test_usb()
    test_stream()
    test_control()
    test_restart()
    test_pico()
