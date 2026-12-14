"""Battery-backed game tests with the compiled loader and modeled NOR flash."""
import struct
from test_fc_upload import Device, STORE, encode, upload


def game(seed):
    return encode(b"NES\x1a" + bytes([1, 1, 0x13]) + bytes(9) + bytes([seed]) * 24576)


def launch(fc, value):
    fc.cycle(0)
    assert fc.cycle(0xE102) == 1
    fc.cycle(0x5024, 1)
    fc.cycle(0x5025, 0xA5)
    assert fc.cycle(0x6000) == value
    assert fc.cycle(0x7FFF) == value


def snapshot(fc):
    return bytes(fc.cpu.mem_read(STORE, 0x40000))


def check_failure(first):
    from unicorn.arm_const import UC_ARM_REG_R0

    class Interrupted(Device):
        fail = True

        def rom(self, cpu, pc, size, user):
            if self.fail and pc == 0x102 and cpu.reg_read(UC_ARM_REG_R0) == 0x10100:
                cpu.reg_write(UC_ARM_REG_R0, 1)
                return
            super().rom(cpu, pc, size, user)

    fc = Interrupted(first)
    launch(fc, 17)
    fc.cycle(0x6000, 33)
    fc.cycle(0x7FFF, 33)
    fc.call("power_down")
    assert struct.unpack("<4sII", fc.ctrl_transfer(0xC1, 0x51, 0, 0, 12))[1] == 3
    launch(Device(snapshot(fc)), 17)
    launch(fc, 33)
    fc.fail = False
    fc.call("power_down")
    launch(Device(snapshot(fc)), 33)
    print("[PASS] failed Flash program preserves RAM and previous record for retry")


def check_capacity(first):
    import zlib

    # Fill eight more keys beside the real game. Leave the last slot
    # for atomic replacement, then exercise recycling of an old revision.
    flash = bytearray(first)
    slots = [base + 0x11000 + n * 0x3000 for base in (0, 0x20000) for n in range(5)]
    empty = [pos for pos in slots if flash[pos:pos + 4] != b"SAV1"]
    for seq, pos in enumerate(empty[:8], 2):
        data = bytes([seq]) * 8192
        key = 100 + seq
        crc = zlib.crc32(data) ^ 0xFFFFFFFF
        check = zlib.crc32(data + struct.pack("<II", key, seq)) ^ 0xFFFFFFFF
        struct.pack_into("<4sIIII", flash, pos, b"SAV1", seq, key, crc, check)
        flash[pos + 256:pos + 8448] = data
    fc = Device(bytes(flash))
    try:
        upload(fc, *game(2))
    except RuntimeError as exc:
        assert "full" in str(exc)
    else:
        raise AssertionError("Used the last spare for another game")
    assert snapshot(fc) == flash
    launch(fc, 17)
    for value in (23, 24):
        fc.cycle(0x6000, value)
        fc.cycle(0x7FFF, value)
        fc.call("power_down")
        launch(fc, value)
    final = snapshot(fc)
    for pos in empty[:8]:
        assert final[pos:pos + 0x3000] == flash[pos:pos + 0x3000]
    launch(Device(final), 24)
    print("[PASS] full save area preserves other games and permits updates")


def test():
    fc = Device()
    upload(fc, *game(1))
    launch(fc, 0)
    fc.cycle(0x6000, 17)
    fc.cycle(0x7FFF, 17)
    fc.call("power_down")
    first = snapshot(fc)
    assert first.count(b"SAV1") == 1
    launch(Device(first), 17)
    launch(fc, 17)
    fc.call("power_down")
    assert snapshot(fc) == first
    launch(fc, 17)
    fc.cycle(0x6000, 42)
    fc.cycle(0x7FFF, 42)
    fc.call("power_down")
    second = snapshot(fc)
    assert second.count(b"SAV1") == 2
    launch(Device(second), 42)
    latest = next(i for i in range(0, len(second), 4096)
                  if second[i:i + 8] == struct.pack("<4sI", b"SAV1", 2))
    for index in (latest, latest + 4, latest + 256, latest + 8447):
        broken = bytearray(second)
        broken[index] ^= 1
        launch(Device(bytes(broken)), 17)
    print("[PASS] save, unchanged RAM, reset and damaged record fallback")
    launch(fc, 42)
    fc.cycle(0x6000, 73)
    fc.cycle(0x7FFF, 73)
    upload(fc, *game(2))
    launch(fc, 0)
    upload(fc, *game(1))
    launch(fc, 73)
    print("[PASS] upload flush and per-image isolation")
    check_failure(first)
    check_capacity(first)


if __name__ == "__main__":
    test()
