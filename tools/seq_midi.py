"""Upload a format-0 SMF to RP2350 sequence RAM or play a Flash address."""
import argparse
from pathlib import Path
import struct


def registers(writes):
    data = bytearray([240, 125, 1])
    for offset, value in writes:
        data.extend((offset & 127, offset >> 7, value & 15, (value >> 4) & 15))
    return bytes(data + b'\xf7')


def messages(song, address=0, loop=False):
    """None selects Flash. Each USB message carries its own destination."""
    flash = song is None
    if flash:
        if not 0 <= address <= 0x1000000 - 22:
            raise ValueError('Flash offset outside 24-bit address space')
    else:
        if not 0 <= address <= 32768 - len(song):
            raise ValueError('song does not fit in 32 KiB sequence RAM')
        if len(song) < 22:
            raise ValueError('truncated SMF')
        magic, n, fmt, tracks, division, tag, size = struct.unpack_from('>4sIHHH4sI', song)
        if (magic, n, fmt, tracks, tag) != (b'MThd', 6, 0, 1, b'MTrk') or not 0 < division < 32768:
            raise ValueError('expected SMF format 0 with PPQN timing')
        if size > len(song) - 22:
            raise ValueError('truncated MTrk')
        yield registers([(0x30, 0)])
        for off in range(0, len(song), 224):
            pos = address + off
            data = bytearray([240, 125, 2, 3, pos & 127, (pos >> 7) & 127, pos >> 14, 0])
            for i in range(off, min(len(song), off + 224), 7):
                group = song[i:i + 7]
                data.append(sum((b >> 7) << j for j, b in enumerate(group)))
                data.extend(b & 127 for b in group)
            yield bytes(data + b'\xf7')
    yield registers([(0x48, address), (0x49, address >> 8), (0x4a, address >> 16),
                     (0x31, int(flash) | (2 if loop else 0)), (0x30, 1)])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument('--ram', type=Path, metavar='FILE.mid')
    source.add_argument('--flash', type=lambda s: int(s, 0), metavar='OFFSET')
    source.add_argument('--command', choices=['stop', 'play', 'fade', 'pause'])
    parser.add_argument('--offset', type=lambda s: int(s, 0), default=0, help='RAM byte offset')
    parser.add_argument('--loop', action='store_true', help='repeat SMF markers A to B')
    dest = parser.add_mutually_exclusive_group(required=True)
    dest.add_argument('--syx', type=Path, help='write a SysEx file')
    dest.add_argument('--port', help='MIDI output name (requires mido and python-rtmidi)')
    args = parser.parse_args()
    if args.offset and not args.ram:
        parser.error('--offset is only for RAM uploads')
    if args.command and args.loop:
        parser.error('--loop requires --ram or --flash')
    try:
        if args.command:
            cmd = ['stop', 'play', 'fade', 'pause'].index(args.command)
            frames = [registers([(0x30, cmd)])]
        elif args.ram:
            frames = list(messages(args.ram.read_bytes(), args.offset, args.loop))
        else:
            frames = list(messages(None, args.flash, args.loop))
        if args.syx:
            args.syx.write_bytes(b''.join(frames))
        else:
            import mido
            with mido.open_output(args.port) as port:
                for frame in frames:
                    port.send(mido.Message.from_bytes(frame))
    except (ImportError, OSError, ValueError) as error:
        parser.error(str(error))


if __name__ == '__main__':
    main()
