"""Check snapshot reuse and invalidation in compiled FC firmware (Unicorn)."""
from unicorn import UC_HOOK_MEM_READ
from test_rp2350_midi import Device, call


def main():
    fc = Device()
    call(fc, "reset", 0)

    def write(reg, value):
        call(fc, "chip_write_reg", reg, value)

    def data(offset, payload):
        for i in range(3):
            write(80 + i, (offset >> (8 * i)) & 255)
        write(83, 2)
        for byte in payload:
            write(84, byte)

    # Use distinguishable noise patches to find the table and snapshots
    # without depending on compiler-specific SRAM addresses.
    patch = bytes([255]) + bytes(range(1, 64))
    data(0, patch)
    data(64, patch[:-1] + b'B')
    data(63 * 64, patch[:-1] + b'C')

    def locations():
        ram = bytes(fc.cpu.mem_read(0x2000f000, 0x71000))
        pos = ram.find(patch)
        while pos != -1:
            yield 0x2000f000 + pos
            pos = ram.find(patch, pos + 1)

    table, = locations()
    reads = []
    fc.cpu.hook_add(UC_HOOK_MEM_READ, lambda u, a, addr, size, val, ctx: reads.append(size),
                    begin=table, end=table + 4096 - 1)

    def key(v, p, copy):
        reads.clear()
        write(257 + 16 * v, p)
        write(256 + 16 * v, 128)
        assert sum(reads) == (64 if copy else 0), (v, p, sum(reads))

    key(0, 0, True)
    buf, = set(locations()) - {table}
    key(0, 0, False)
    key(15, 0, True)
    key(14, 63, True)
    data(63, b'X')
    assert fc.cpu.mem_read(buf, 64) == patch
    key(0, 0, True)
    assert fc.cpu.mem_read(buf + 63, 1) == b'X'
    key(15, 0, True)
    key(14, 63, False)
    key(0, 1, True)
    key(0, 0, True)
    key(0, 1, True)
    key(0, 1, False)

    # A single DMA crosses the boundary between patches 0 and 1.
    for off, value in [(0, 0x41234), (4, 2), (8, 63)]:
        for i in range(3):
            fc.cycle(0x5120 + off + i, value >> (8 * i) & 255)
            fc.cycle(0x8000)
    fc.cycle(0x5123, 130)
    fc.cycle(0x8000)
    fc.call("service_xfer")
    assert int.from_bytes(fc.cpu.mem_read(0x50000104, 4), 'little') == table + 63
    fc.cpu.mem_write(table + 63, b'YZ')
    fc.call("service_xfer")
    assert fc.cpu.mem_read(buf, 1) == b'\xff'
    key(0, 1, True)
    assert fc.cpu.mem_read(buf, 1) == b'Z'
    key(15, 0, True)
    key(14, 63, False)
    call(fc, "reset", 0)
    key(15, 0, True)
    print("[PASS] patch reuse, shared voices, active snapshots, DATA, DMA and reset")


if __name__ == "__main__":
    main()
