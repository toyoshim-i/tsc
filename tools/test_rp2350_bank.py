"""Send FM-1-compatible bank frames through compiled FC and Pico 2 USB endpoints."""
import struct
import json
import subprocess
from pathlib import Path
import zlib

from test_rp2350_midi import Device, RAM, call, config, pico_device, render, reset_bus, send


def pack(block):
    result = []
    for i in range(0, len(block), 7):
        group = block[i:i + 7]
        result.append(sum((b >> 7) << k for k, b in enumerate(group)))
        result.extend(b & 127 for b in group)
    return result


def frame(cmd, payload):
    msg = [240, 125, 84, 83, cmd] + payload + [247]
    events = bytearray()
    for i in range(0, len(msg), 3):
        piece = msg[i:i + 3]
        events.append(4 if i + 3 < len(msg) else 4 + len(piece))
        events.extend(bytes(piece).ljust(3, b'\0'))
    return events


def request(fc, cmd, payload, status=0):
    events = frame(cmd, payload)
    for i in range(0, len(events), 64):
        send(fc, events[i:i + 64])
    ctrl, = struct.unpack("<I", fc.cpu.mem_read(RAM + 144, 4))
    assert ctrl & 0x8400 == 0x8400, (cmd, hex(ctrl))
    raw = bytes(fc.cpu.mem_read(RAM + 512, ctrl & 1023))
    ack = bytes([4, 240, 125, 84, 4, 83, 127, cmd])
    if cmd == 2 and status != 1:
        ack += bytes([4, status, *payload[:2], 5, 247, 0, 0])
    else:
        ack += bytes([6, status, 247, 0])
    assert raw == ack, (cmd, payload[:3], raw.hex(), ack.hex())
    fc.put(RAM + 144, 0)


def bank():
    # Non-zero sample index, PCM offset and program. The stepped loop
    # crosses sectors and ends halfway through the last one.
    pcm = bytes(16) + bytes([96, 160]) * 256
    b = bytearray(0x2440 + len(pcm))
    struct.pack_into("<4sII", b, 0, b"TSCB", 1, len(pcm))
    b[16:19] = bytes([0, 2, 2])
    b[64 + 9 * 16 + 12:64 + 9 * 16 + 15] = bytes([1, 12, 7])
    for slot in (7, 9):
        offset = 1088 + slot * 64
        b[offset] = 5
        b[offset + 16:offset + 27] = bytes([0, 4, 32, 0, 28, 0, 127, 96, 96, 0, 0])
        b[offset + 49:offset + 51] = bytes([1, 127])
    struct.pack_into("<IIII", b, 5184 + 5 * 16, 16, 16, len(pcm), 48000 | 1 << 24)
    b[9280:] = pcm
    struct.pack_into("<I", b, 60, zlib.crc32(b[64:]))
    return b.ljust((len(b) + 511) & ~511, b'\0')


def transfer(fc, data, status=0):
    request(fc, 1, [(len(data) >> shift) & 127 for shift in range(0, 35, 7)])
    for i in range(0, len(data), 512):
        n = i // 512
        request(fc, 2, [n & 127, n >> 7] + pack(data[i:i + 512]))
    request(fc, 3, [], status)


def web_to_pico(data):
    # Run the actual Web MIDI frame producer with a simulated output.
    bridge = Path("crates/tsc-web/assets/tsc-bridge.js").read_text()
    script = bridge[bridge.index("  function pack7Bit"):bridge.index("  async function sendBankSysEx")]
    start = bridge.index("  async function sendBankSysEx")
    script += bridge[start:bridge.index("\n  }", start) + 4]
    script += """
    const frames = [];
    let bankSending = false, syxAckWaiter = null, midiSysexEnabled = true;
    function updateSendBankButton() {}
    function midiOutPause() {}
    function setTransferStatus(msg, err) { if (err) throw Error(msg); }
    function getSelectedMidiOutput() {
      return {send(frame) {
        frames.push(frame);
        const cmd = frame[4];
        const seq = cmd === 2 ? frame.slice(5,7) : [];
        syxAckWaiter([240,125,84,83,127,cmd,0,...seq,247]);
      }};
    }
    sendBankSysEx(require('fs').readFileSync(0)).then(() => console.log(JSON.stringify(frames)));
    """
    frames = json.loads(subprocess.check_output(["node", "-e", script], input=data))
    assert len(frames) == 2 + (len(data) + 511) // 512
    fc, step = pico_device()
    for msg in frames:
        cmd = msg[4]
        assert msg[:4] == [240, 125, 84, 83] and msg[-1] == 247
        events = frame(cmd, msg[5:-1])
        for i in range(0, len(events), 64):
            packet = events[i:i + 64]
            fc.cpu.mem_write(RAM + 384, bytes(packet))
            fc.put(RAM + 140, len(packet))
            step(0, 8)
            fc.call("spsc_drain_to_core")
        step(0, 0)
        ctrl, = struct.unpack("<I", fc.cpu.mem_read(RAM + 136, 4))
        assert ctrl & 0x8400 == 0x8400
        ack = bytes(fc.cpu.mem_read(RAM + 512, ctrl & 1023))
        assert ack[7] == cmd and ack[9] == 0, (cmd, ack.hex())
        if cmd == 2:
            assert list(ack[10:12]) == msg[5:7]
        fc.put(RAM + 136, 0)
        step(0, 4)
    fc.cpu.mem_write(RAM + 384, bytes([12, 193, 7, 0, 9, 145, 69, 127]))
    fc.put(RAM + 140, 8)
    step(0, 8)
    fc.call("spsc_drain_to_core")
    assert any(b"".join(render(fc) for _ in range(16)))
    print("[PASS] Web bank frames through Pico 2 EP1 OUT, ACK IN and sampled audio")


def register(fc, addr):
    fc.call("sync_read_mirror")  # Core 0 does this after every block
    return fc.cycle(addr)


def test():
    fc = Device()
    fc.call("init_luts")
    call(fc, "reset", 1)
    reset_bus(fc)
    config(fc)
    request(fc, 0, [], 1)
    request(fc, 2, [0, 0], 2)
    request(fc, 1, [0] * 5, 2)
    request(fc, 1, [0, 80, 0, 0, 0])
    request(fc, 2, [1, 0], 3)
    request(fc, 2, [0, 0, 1], 1)
    request(fc, 3, [], 2)
    data = bank()
    broken = bytearray(data)
    broken[9280] ^= 128
    transfer(fc, broken, 2)
    send(fc, [9, 144, 69, 127])
    assert register(fc, 0x5200) == 0
    send(fc, [12, 193, 7, 0])  # Ignored until a successful COMMIT.
    transfer(fc, data)
    send(fc, [9, 145, 69, 127])
    assert register(fc, 0x5201) == 0
    send(fc, [9, 145, 69, 0])
    send(fc, [9, 144, 69, 127])
    assert register(fc, 0x5200) == 0
    send(fc, [12, 193, 7, 0, 9, 145, 69, 127, 9, 145, 70, 127])
    assert register(fc, 0x5201) == register(fc, 0x5211) == 7
    assert any(b"".join(render(fc) for _ in range(16)))
    send(fc, [12, 194, 9, 0, 9, 146, 60, 120])
    assert [register(fc, a) for a in (0x5221, 0x5223, 0x5231, 0x5233, 0x523C)] == [7, 72, 9, 60, 1]
    print("[PASS] Bank ACKs, CRC, retry, voice reserve, Program Change, sampled audio and FM pairs")

    # Cross the 7-bit sequence boundary and verify the final padded sector.
    pcm = bytes(range(256)) * 1024
    full = data[:9280] + pcm
    struct.pack_into("<I", full, 8, len(pcm))
    struct.pack_into("<I", full, 60, zlib.crc32(full[64:]))
    transfer(fc, full.ljust((len(full) + 511) & ~511, b'\0'))
    assert pcm in bytes(fc.cpu.mem_read(0x2000E000, 0x72000))
    print("[PASS] Full 256 KiB PCM payload in FC SRAM")


if __name__ == "__main__":
    test()
    web_to_pico(bank())
