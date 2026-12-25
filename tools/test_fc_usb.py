"""Check that Core 0 keeps serving USB: stale EP0 replies and a stopped mapper loop."""
import struct
from unicorn import UC_HOOK_MEM_WRITE
from unicorn.arm_const import UC_ARM_REG_LR, UC_ARM_REG_PC, UC_ARM_REG_R9, UC_ARM_REG_SP
from test_fc_fds import Adapter
from test_fc_large import image
from test_fc_mapper import FSTAT, RXF, STOP
from test_fc_upload import Console, Device, RAM, USB, encode, upload

SM0_INSTR = 0x502000D8
FRAME = USB + 0x48


def armed(fc):
    return bool(fc.cpu.mem_read(RAM + 129, 1)[0] & 4)


def ask(fc, kind, req, val, n):
    """Send SETUP. The controller answers at once if a buffer is still armed."""
    stale = bytes(fc.cpu.mem_read(RAM + 256, 64)) if armed(fc) else None
    reply = fc.ctrl_transfer(kind, req, val, 0, n)
    return reply if stale is None else stale[:n]


def replies():
    for reset in (False, True):
        fc = Device()
        fc.ctrl_transfer(0x80, 6, 0x100, 0, 18)
        assert armed(fc)
        fc.put(FRAME, 5)
        fc.call("poll")
        assert armed(fc), "reply withdrawn while the host may still read it"
        if reset:
            fc.put(USB + 0x50, 1 << 19)
        else:
            fc.put(FRAME, 25)
        fc.call("poll")
        assert not armed(fc), "abandoned reply left armed"
        assert ask(fc, 0xC1, 0x51, 0, 12)[:4] == b"TSC1"


def pio_word(codes):
    """Run the few SM0 instructions Core 0 injects. IN shifts left."""
    x = isr = 0
    for code in codes:
        if code >> 5 == 0xE021 >> 5:
            x = code & 31
        elif code == 0xA0C1:
            isr = x
        elif code & 0xFFE0 == 0x4060:
            isr = isr << (code & 31 or 32) & 0xFFFFFFFF
        else:
            assert code == 0x8000, hex(code)
            return isr


def cartridge(mapper, p, c):
    fc = Device()
    upload(fc, *encode(image(mapper, p, c)))
    Console(fc).boot_game()
    return fc


def disk_system():
    """M2 stops right after stores that leave work for the next reads."""
    adapter = Adapter(1)
    adapter.store(0x4023, 0x83, 0)
    adapter.store(0x4022, 3)
    adapter.store(0x4025, 0x2D, 0)
    return adapter.fc


def stopped(name, fc):
    """Leave game mode while Core 1 waits for a bus cycle that never comes."""
    u = fc.cpu
    fc.call("power_down")
    codes = []
    u.hook_add(UC_HOOK_MEM_WRITE, lambda cpu, acc, addr, size, val, user: codes.append(val),
               begin=SM0_INSTR, end=SM0_INSTR)
    fc.ctrl_transfer(0x41, 0x55, 0, 0, b"")
    fc.put(USB + 0x58, 1)
    core1 = u.context_save()
    u.reg_write(UC_ARM_REG_R9, 0x20080000)
    u.reg_write(UC_ARM_REG_SP, 0x20081000)
    u.reg_write(UC_ARM_REG_LR, STOP | 1)
    u.emu_start(fc.address("poll") | 1, STOP, count=20000000)
    assert u.reg_read(UC_ARM_REG_PC) != STOP, "Core 0 did not wait for Core 1"
    core0 = u.context_save()
    word = pio_word(codes)
    u.context_restore(core1)
    # Core 0 repeats the word. The Disk System loop needs one per waiting step.
    for _ in range(12 if name == 20 else 1):
        u.mem_write(RXF, struct.pack("<I", word))
        fc.put(FSTAT, 0)
        u.emu_start(u.reg_read(UC_ARM_REG_PC) | 1, STOP, count=400)
    u.context_restore(core0)
    u.emu_start(u.reg_read(UC_ARM_REG_PC) | 1, STOP, count=2000000)
    assert u.reg_read(UC_ARM_REG_PC) == STOP, f"mapper {name}: Core 0 stuck"


if __name__ == "__main__":
    replies()
    print("[PASS] abandoned control replies are withdrawn")
    for game in ((1, 2, 1), (1, 16, 16), (2, 8, 0), (4, 16, 16), (24, 16, 16), (26, 16, 16)):
        stopped(game[0], cartridge(*game))
    stopped(20, disk_system())
    print("[PASS] every mapper loop stops without M2")
