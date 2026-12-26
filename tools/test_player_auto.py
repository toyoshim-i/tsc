"""Run both player programs against a model of the sequencer registers.

Checks the loop setting, the fade, the advance to the next song and that every
song starts from silence. The programs are compiled here.
"""
from concurrent.futures import ProcessPoolExecutor
import importlib.util
from pathlib import Path

from py65.devices.mpu6502 import MPU
import z80

ROOT = Path(__file__).resolve().parents[1]
SONGS = 48


def packer(name):
    spec = importlib.util.spec_from_file_location(name, ROOT / f'examples/{name}/pack_flash.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def entries(bank, song, flags, size):
    out = bytearray()
    for i in range(SONGS):
        e = bytearray(64)
        e[bank], e[song], e[flags] = i, 0x80 | i, 3
        out += e
    assert len(out) <= size
    return out


class Sound:
    """The registers at $5100, and what the player did to them."""
    def __init__(self):
        self.reg = bytearray(256)
        self.log = []
        self.frame = self.volume = 0

    def write(self, reg, value):
        if reg == 0x40:
            self.volume = value
        elif reg == 0x23:
            # The bank may only change once the song is stopped and silent.
            assert self.volume == 0 and self.reg[0x61] == 0
            assert self.log[-1][1] == 'stop' and self.log[-1][0] < self.frame
            self.bank = self.latch
        elif reg == 0x20:
            self.latch = value
        elif reg == 0x48:
            self.song = value & 0x7F
        elif reg == 0x31:
            self.flags = value
        elif reg == 0x30:
            self.log.append((self.frame, ('stop', 'play', 'fade', 'pause')[value], self.volume))
            if value == 1 and self.reg[0x61] != 3:
                assert self.song == self.bank and self.flags == 3 and self.volume == 127
                self.reg[0x64] = 0
            self.state(value)

    def state(self, value):
        self.reg[0x61] = {0: 0, 1: 1, 2: 2, 3: 3}[value]
        self.reg[0x60] = int(value != 0)
        self.reg[0] = 2 if value in (1, 2) else 0
        self.reg[2] = int(value != 0)
        self.reg[4] = self.reg[5] = self.reg[6] = 40 * self.reg[2]


class Famicom(Sound):
    LOOP, PLAY, STOP, PAUSE, UP, DOWN = 0x20, 0x80, 0x40, 0x10, 0x08, 0x04

    def __init__(self, image):
        super().__init__()
        self.mem = bytearray(65536)
        image = bytearray(image)
        image[8] = SONGS
        listing = entries(48, 51, 54, 3072)
        image[16:16 + len(listing)] = listing
        self.mem[0x6000:] = image
        self.pad = self.shift = self.ctrl = 0
        self.idle = False
        self.cpu = MPU(memory=self)
        self.cpu.pc = image[-4] | image[-3] << 8
        self.run(10)

    def __getitem__(self, a):
        if isinstance(a, slice):
            return self.mem[a]
        if a == 0x400 and not self.mem[a]:
            self.idle = True  # waiting for the NMI
        if a == 0x2002:
            return 0x80
        if a == 0x4016:
            self.shift <<= 1
            return self.shift >> 8 & 1
        if a >> 8 == 0x51:
            return self.reg[a & 255]
        return self.mem[a]

    def __setitem__(self, a, v):
        if a == 0x2000:
            self.ctrl = v
        elif a == 0x4016:
            self.shift = self.pad
        elif a >> 8 == 0x51:
            self.write(a & 255, v)
        else:
            assert a < 0x6000
            self.mem[a] = v

    def run(self, frames):
        for _ in range(frames):
            end = self.cpu.processorCycles + 29780
            self.idle = False
            while self.cpu.processorCycles < end and not self.idle:
                self.cpu.step()
            self.frame += 1
            if self.ctrl & 0x80:
                self.cpu.nmi()

    def press(self, key):
        self.pad = key
        self.run(4)
        self.pad = 0
        self.run(4)


class Msx(Sound):
    # Key matrix rows and bits
    LOOP, PLAY, STOP, PAUSE, UP, DOWN = (4, 1), (8, 0), (5, 0), (4, 5), (8, 5), (8, 6)

    def __init__(self, image, version):
        super().__init__()
        rom = bytearray(image)
        rom[0x3F4] = SONGS
        listing = entries(0, 4, 12, 3072)
        rom[0x400:0x400 + len(listing)] = listing
        self.cpu = cpu = z80.Z80Machine()
        cpu.set_memory_block(0, b'\xc9' * 0x4000)
        cpu.set_memory_block(0x2D, bytes([version]))
        cpu.set_memory_block(0x38, b'\xfb\xc9')
        cpu.set_memory_block(0x4000, bytes(rom[:0x8000]))
        # The registers hide this part of the ROM.
        cpu.set_memory_block(0x5100, bytes(256))
        cpu.mark_addrs(0x5100, 256, cpu.WRITE_MARK)
        cpu.set_write_callback(self.store)
        cpu.set_input_callback(self.port_in)
        cpu.set_output_callback(self.port_out)
        self.key, self.row = None, 0
        cpu.sp = 0xF380
        cpu.pc = rom[2] | rom[3] << 8
        self.run(40)

    def store(self, a, v):
        if a >> 8 == 0x51:
            self.write(a & 255, v)

    def port_in(self, port):
        port &= 255
        if port == 0xA9:
            return 255 ^ (1 << self.key[1] if self.key and self.key[0] == self.row else 0)
        return self.row if port == 0xAA else 0

    def port_out(self, port, value):
        if port & 255 == 0xAA:
            self.row = value & 15

    def run(self, frames):
        cpu = self.cpu
        for _ in range(frames):
            self.reg[0x23] = 0
            cpu.set_memory_block(0x5100, bytes(self.reg))
            cpu.ticks_to_stop = 59736
            cpu.run()
            self.frame += 1
            cpu.memory[0xFC9E] = (cpu.memory[0xFC9E] + 1) & 255
            cpu.on_handle_active_int()

    def press(self, key):
        self.key = key
        self.run(6)
        self.key = None
        self.run(6)


def check(p, name):
    def plays():
        return [e for e in p.log if e[1] == 'play']

    def advance(song, limit):
        """Wait for the next song and return how many frames it took."""
        count, start = len(plays()), p.frame
        while len(plays()) == count:
            p.run(1)
            assert p.frame - start < limit, (name, song, p.volume)
        assert p.song == song, (name, p.song, song)
        p.run(20)
        return p.frame - 20 - start

    # Nothing starts on its own.
    p.run(200)
    assert not plays()

    p.press(p.PLAY)
    p.run(200)
    assert p.song == 0 and len(plays()) == 1

    # Two loops by default, then an even fade.
    p.reg[0x64] = 1
    p.run(300)
    assert p.volume == 127
    p.reg[0x64] = 2
    p.run(100)
    assert 60 < p.volume < 90, p.volume
    # Pausing holds the fade, and more loops cancel it.
    p.press(p.PAUSE)
    held = p.volume
    p.run(100)
    assert p.reg[0x61] == 3 and p.volume == held
    p.press(p.PAUSE)
    p.press(p.LOOP)
    p.run(300)
    assert p.volume == 127 and len(plays()) == 2
    p.reg[0x64] = 3
    frames = advance(1, 400)
    assert 270 < frames < 340, frames

    # Forever
    p.press(p.LOOP)
    p.reg[0x64] = 200
    p.run(600)
    assert p.volume == 127 and p.song == 1
    # One loop
    p.press(p.LOOP)
    advance(2, 400)

    # The next song waits until the last note has died away.
    p.state(0)
    p.reg[5] = 1
    p.run(400)
    assert p.song == 2
    p.reg[5] = 0
    frames = advance(3, 100)
    assert 25 < frames < 60, frames

    # Another song by hand. The cursor followed the songs.
    p.press(p.DOWN)
    p.press(p.PLAY)
    p.run(40)
    assert p.song == 4
    # The first song follows the last.
    for song in range(5, SONGS):
        p.state(0)
        advance(song, 200)
    p.state(0)
    advance(0, 200)
    p.press(p.PLAY)
    p.run(40)
    assert p.song == 0

    # The cursor goes around both ends.
    for key, song in ((p.UP, SONGS - 1), (p.DOWN, 0)):
        p.press(key)
        p.press(p.PLAY)
        p.run(40)
        assert p.song == song

    # Stopping in the fade ends the sequence and restores the volume.
    p.reg[0x64] = 1
    p.run(100)
    assert p.volume < 127
    count = len(plays())
    p.press(p.STOP)
    p.run(400)
    assert p.volume == 127 and len(plays()) == count and p.reg[0x61] == 0

    # A song that cannot play does not start the next.
    p.press(p.PLAY)
    p.run(40)
    count = len(plays())
    p.state(0)
    p.reg[0] = 0x80
    p.run(400)
    assert len(plays()) == count
    print(f'[PASS] {name}: loops, fade, pause, next song and silence before each start')


def run(player, name, *args):
    check(player(*args), name)


if __name__ == '__main__':
    # Compile once before the players run in parallel.
    images = {name: packer(name).build_image() for name in ('fc-player', 'msx2-player')}
    with ProcessPoolExecutor(3) as pool:
        for job in [pool.submit(run, *args) for args in (
                (Famicom, 'Famicom', images['fc-player']),
                (Msx, 'MSX', images['msx2-player'], 0),
                (Msx, 'MSX2', images['msx2-player'], 1))]:
            job.result()
