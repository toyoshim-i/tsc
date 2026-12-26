"""USB save management through the compiled firmware."""
import struct
import zlib
from fc_upload import backup, change_save, checked_header, saves, save_command
from test_fc_save import Device, game, launch, snapshot, upload


def disk_archive(key, pages):
    """A backup with `pages` = {number: 256 bytes}."""
    data = sum(1 << page for page in pages).to_bytes(128, "little")
    data += b"".join(pages[page] for page in sorted(pages))
    return checked_header(struct.pack("<4sII", b"TSB2", key, zlib.crc32(data))) + data


def check_disk():
    """Disk saves: backup, restore, cancellation and deletion, mounted or not."""
    import test_fc_fds as disk
    header, image = disk.encode_disk(disk.DISK[:2 * 65500], disk.BIOS)
    key = int.from_bytes(header[8:12], "little")
    fc = Device()
    upload(fc, *game(1))
    launch(fc, 0)
    fc.cycle(0x6000, 17)
    fc.cycle(0x7FFF, 17)
    upload(fc, header, image)
    battery = int.from_bytes(game(1)[0][8:12], "little")
    base = 0x20000000 + bytes(fc.cpu.mem_read(0x20000000, 0x80000)).index(image[8192:8192 + 256])

    def mounted(fc, pages):
        want = bytearray(image[8192:])
        for page, data in pages.items():
            want[page * 256:page * 256 + 256] = data
        return bytes(fc.cpu.mem_read(base, len(want))) == want

    def rejected(fc, archive, seq):
        """Send a restore that must fail in its last packet or before."""
        fc.ctrl_transfer(0x41, 0x52, 0, 0, b"")
        fc.write(1, save_command(key, seq, archive))
        fc.write(1, archive[16:-1] + bytes([archive[-1] ^ 1]))
        state = struct.unpack("<4sII", fc.ctrl_transfer(0xC1, 0x51, 0, 0, 12))[1]
        fc.ctrl_transfer(0x41, 0x52, 0, 0, b"")
        return state == 3

    assert mounted(fc, {})
    few = {page: bytes([page & 255, 1]) * 128 for page in (0, 31, 32, 300, 511)}
    # Exactly one group, more than one, a single page and none.
    many = {page: bytes([page & 255, 2]) * 128 for page in range(5, 5 + 64 * 7, 7)}
    more = {page: bytes([page & 255, 3]) * 128 for page in range(200)}
    for pages in (few, many, more, {3: b"one!" * 64}, {}, few):
        archive = disk_archive(key, pages)
        change_save(fc, key, archive)
        assert saves(fc)[key][2:] == (len(pages), True) and battery in saves(fc)
        assert mounted(fc, pages) and backup(fc, key) == archive
        assert mounted(Device(*full(fc)), pages)
    kept, seq = backup(fc, key), saves(fc)[key][0]
    other = disk_archive(key, more)
    assert rejected(fc, other, seq) and rejected(fc, other, seq + 1)
    assert mounted(fc, few) and backup(fc, key) == kept
    for size in (0, 64, 128, 128 + 64, 128 + 256 * 64, len(other) - 16 - 64):
        fc.write(1, save_command(key, seq, other))
        fc.write(1, other[16:16 + size])
        assert mounted(Device(*full(fc)), few), size  # power gone here
        fc.ctrl_transfer(0x41, 0x52, 0, 0, b"")
        assert mounted(fc, few) and backup(fc, key) == kept, size
    # Another game is mounted.
    upload(fc, *game(1))
    launch(fc, 17)
    change_save(fc, key, other)
    launch(fc, 17)
    assert backup(fc, key) == other
    change_save(fc, key, None)
    assert list(saves(fc)) == [battery]
    fc = Device(*full(fc))
    change_save(fc, key, kept)
    upload(fc, header, image)
    assert mounted(fc, few)
    change_save(fc, key, None)
    assert mounted(fc, {}) and list(saves(fc)) == [battery]


def full(fc):
    store, _, log = snapshot(fc)
    return store, bytes(fc.cpu.mem_read(0x14240000, 0x180000)), log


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
