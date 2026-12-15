"""USB save management through the compiled firmware."""
import struct
import zlib
from fc_upload import backup, change_save, checked_header, saves, save_command
from test_fc_save import Device, game, launch, snapshot, upload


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
    launch(Device(snapshot(fc)), 0)
    change_save(fc, key, data)
    launch(Device(snapshot(fc)), 17)
    other = int.from_bytes(game(2)[0][8:12], "little")
    pattern = bytes(range(256)) * 32
    archive = checked_header(struct.pack("<4sII", b"TSB1", other, zlib.crc32(pattern))) + pattern
    change_save(fc, other, archive)
    assert backup(fc, other) == archive and backup(fc, key) == data
    change_save(fc, other, None)
    assert other not in saves(fc) and backup(fc, key) == data
    print("[PASS] USB backup, CRC, cancellation, restore and deletion across reboot")


if __name__ == "__main__":
    test()
