"""USB save management through the compiled firmware."""
import struct
import zlib
from fc_upload import backup, change_save, checked_header, saves, save_command
from test_fc_save import Device, game, launch, snapshot, upload


def check_disk():
    """A disk save is listed and can be deleted."""
    import test_fc_fds as disk
    header, image = disk.encode_disk(disk.DISK[:65500], disk.BIOS)
    key = int.from_bytes(header[8:12], "little")
    fc = Device()
    upload(fc, *game(1))
    launch(fc, 0)
    fc.cycle(0x6000, 17)
    fc.cycle(0x7FFF, 17)
    upload(fc, header, image)
    # A sweep with one page, as test_fc_journal.py writes them.
    page = bytes(range(256))
    words = lambda data: struct.unpack(f"<{len(data) // 4}I", data)

    def mix(value, data):
        for word in data:
            value = (value ^ word) * 0x9E3779B1 & 0xFFFFFFFF
            value ^= value >> 15
        return value
    seed = 0x811C9DC5
    head = struct.pack("<4s4I", b"SAV2", key, 1, 1 | 256 | 512, mix(seed, [mix(seed, words(page))])) + bytes(232)
    head += struct.pack("<I", mix(seed, words(head)))
    fc.cpu.mem_write(0x14500000, head + page)
    entry = saves(fc)[key]
    assert entry[2] is None and len(saves(fc)) == 2
    change_save(fc, key, None)
    assert list(saves(fc)) == [int.from_bytes(game(1)[0][8:12], "little")]


def test():
    fc = Device()
    header, payload = game(1)
    key = int.from_bytes(header[8:12], "little")
    upload(fc, header, payload)
    launch(fc, 0)
    assert not saves(fc)
    fc.cycle(0x6000, 17)
    fc.cycle(0x7FFF, 17)
    fc.call("power_down")
    data = backup(fc, key)
    assert data[16:] == b"\x11" + bytes(8190) + b"\x11"
    launch(fc, 17)
    fc.cycle(0x6000, 42)
    fc.cycle(0x7FFF, 42)
    fc.call("power_down")
    before = snapshot(fc)
    for k, buf in [(key ^ 1, data), (key, data[:-1]), (key, data[:-1] + b"x")]:
        try:
            change_save(fc, k, buf)
        except ValueError:
            pass
        else:
            raise AssertionError("Accepted mismatched backup")
    seq = saves(fc)[key][0]
    for n in (4096, 8192):
        fc.ctrl_transfer(0x41, 0x52, 0, 0, b"")
        fc.write(1, save_command(key, seq, data))
        fc.write(1, bytes(n))
        fc.ctrl_transfer(0x41, 0x52, 0, 0, b"")
        assert snapshot(fc) == before
    change_save(fc, key, data)
    launch(fc, 17)
    assert backup(fc, key) == data
    fc.ctrl_transfer(0x41, 0x52, 0, 0, b"")
    fc.write(1, save_command(key, seq, None))
    assert backup(fc, key) == data  # stale deletion
    change_save(fc, key, None)
    assert not saves(fc)
    launch(fc, 0)
    launch(Device(*snapshot(fc)), 0)
    change_save(fc, key, data)
    launch(Device(*snapshot(fc)), 17)
    other = int.from_bytes(game(2)[0][8:12], "little")
    pattern = bytes(range(256)) * 32
    archive = checked_header(struct.pack("<4sII", b"TSB1", other, zlib.crc32(pattern))) + pattern
    change_save(fc, other, archive)
    assert backup(fc, other) == archive and backup(fc, key) == data
    change_save(fc, other, None)
    assert other not in saves(fc) and backup(fc, key) == data
    check_disk()
    print("[PASS] USB backup, CRC, cancellation, restore and deletion across reboot")


if __name__ == "__main__":
    test()
