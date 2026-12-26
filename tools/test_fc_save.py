"""Battery-backed games with USB power: what is left after the console goes off."""
import struct
import zlib

from test_fc_upload import Device, LOG, STORE, encode, upload

OLD_SLOTS = [base + 0x11000 + n * 0x3000 for base in (0, 0x20000) for n in range(5)]


def game(seed):
    return encode(b"NES\x1a" + bytes([1, 1, 0x13]) + bytes(9) + bytes([seed]) * 24576)


def launch(fc, value):
    fc.cycle(0)
    assert fc.cycle(0xE102) == 1
    fc.cycle(0x5024, 1)
    fc.cycle(0x5025, 0xA5)
    assert fc.cycle(0x6000) == value
    assert fc.cycle(0x7FFF) == value


def change(fc, value):
    fc.cycle(0x6000, value)
    fc.cycle(0x7FFF, value)


def snapshot(fc):
    return bytes(fc.cpu.mem_read(STORE, 0x40000)), None, bytes(fc.cpu.mem_read(LOG, 0xC00000))


def legacy_record(store, slot, seq, key, data):
    """Add a save the way older firmware stored it."""
    pos = OLD_SLOTS[slot]
    crc = zlib.crc32(data) ^ 0xFFFFFFFF
    check = zlib.crc32(data + struct.pack("<II", key, seq)) ^ 0xFFFFFFFF
    store = bytearray(store)
    struct.pack_into("<4sIIII", store, pos, b"SAV1", seq, key, crc, check)
    store[pos + 256:pos + 8448] = data
    return bytes(store)


def check_failure(first):
    from unicorn.arm_const import UC_ARM_REG_R0

    class Interrupted(Device):
        fail = True

        def rom(self, cpu, pc, size, user):
            if self.fail and pc == 0x102 and cpu.reg_read(UC_ARM_REG_R0) == 0x10100:
                cpu.reg_write(UC_ARM_REG_R0, 1)
                return
            super().rom(cpu, pc, size, user)

    fc = Interrupted(*first)
    launch(fc, 17)
    change(fc, 33)
    fc.call("power_down")
    assert struct.unpack("<4sII", fc.ctrl_transfer(0xC1, 0x51, 0, 0, 12))[1] == 3
    launch(Device(*snapshot(fc)), 17)
    launch(fc, 33)
    fc.fail = False
    fc.call("power_down")
    launch(Device(*snapshot(fc)), 33)
    print("[PASS] failed Flash program preserves RAM and previous record for retry")


def test():
    fc = Device()
    upload(fc, *game(1))
    launch(fc, 0)
    change(fc, 17)
    fc.call("power_down")
    first = snapshot(fc)
    launch(Device(*first), 17)
    launch(fc, 17)
    fc.call("power_down")
    assert snapshot(fc) == first
    launch(fc, 17)
    change(fc, 42)
    fc.call("power_down")
    second = snapshot(fc)
    launch(Device(*second), 42)
    # The newer half of the region. Damage anywhere brings back the older one.
    half = max((0, 0x80000), key=lambda pos: struct.unpack_from("<I", second[2], pos + 8)[0])
    pages = struct.unpack_from("<I", second[2], half + 12)[0] & 255
    for index in (0, 4, 12, 255, 256, 255 + pages * 256):
        broken = bytearray(second[2])
        broken[half + index] ^= 1
        launch(Device(second[0], None, bytes(broken)), 17)
    print("[PASS] save, unchanged RAM, reset and damaged record fallback")
    launch(fc, 42)
    change(fc, 73)
    upload(fc, *game(2))
    launch(fc, 0)
    upload(fc, *game(1))
    launch(fc, 73)
    print("[PASS] upload flush and per-image isolation")
    check_failure(first)


if __name__ == "__main__":
    test()
