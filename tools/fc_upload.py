"""Upload an iNES cartridge or manage Flash saves over USB. Keep USB powered and switch the console off before managing saves."""
import argparse
from pathlib import Path
import struct
import time
import zlib


def encode(rom, keep_ram=False):
    """With `keep_ram` the cartridge saves the console's own RAM (NROM and CNROM)."""
    if len(rom) < 16 or rom[:4] != b"NES\x1a":
        raise ValueError("Expected an iNES file")
    prg, chr_count, flags, flags7 = rom[4:8]
    nes2 = flags7 & 12 == 8
    if not nes2 and any(rom[12:16]):
        flags7 = 0  # old tools wrote text over bytes 7 to 15
    mapper = (flags >> 4) | (flags7 & 0xF0)
    if mapper not in (0, 1, 2, 3, 4, 19, 24, 26, 69) or flags7 & 3 or flags & 0x0C or (mapper in (0, 2, 3) and flags & 2):
        raise ValueError("Only mapper 0, 1, 2, 3, 4, 19, 24, 26 or 69 without trainer or four-screen VRAM is supported (battery on 1, 4, 19, 24, 26 and 69)")
    if nes2:
        ram, chr_ram = (sum(64 << n for n in (b & 15, b >> 4) if n) for b in rom[10:12])
        if rom[8] & 15 or rom[9] or rom[8] >> 4 == {1: 5, 4: 1}.get(mapper):
            raise ValueError("Unsupported NES 2.0 mapper, submapper or ROM size")
        # Submappers 4 and 5 have louder sound. Without PRG RAM the battery keeps the chip RAM.
        if mapper == 19 and (rom[8] >> 4 not in (0, 2, 3) or (flags & 2 and not ram)):
            raise ValueError("Namco 163 needs submapper 0, 2 or 3, and PRG RAM with a battery")
        if ram > (0 if mapper in (0, 2, 3) else 8192) or chr_ram != (0 if chr_count else 8192):
            raise ValueError("Unsupported NES 2.0 RAM size")
    if prg not in (1, 2, 4, 8, 16) or (mapper in (0, 3) and prg > 2):
        raise ValueError("Expected power-of-two PRG up to 256 KiB (32 KiB for NROM and CNROM)")
    limit = {0: 1, 1: 16, 2: 1, 3: 64}.get(mapper, 32)
    if chr_count > limit or chr_count & (chr_count - 1):
        raise ValueError(f"Expected CHR RAM or power-of-two CHR up to {limit * 8} KiB")
    split = 16 + prg * 16384
    if len(rom) != split + chr_count * 8192:
        raise ValueError("ROM size disagrees with the iNES header")
    if keep_ram and mapper not in (0, 3):
        raise ValueError("Only NROM and CNROM games can keep the console RAM")
    mapper = mapper or 3  # NROM runs as a CNROM whose CHR banks are all alike
    p, c = max(2, prg), max(4, chr_count)
    image = rom[16:split] * (p // prg)
    image += rom[split:] * (c // chr_count) if chr_count else bytes(32768)
    opts = mapper | ((1 - (flags & 1)) << 8) | ((flags & 2) << 8) | (512 if keep_ram else 0) | (0 if chr_count else 1024)
    if p > 2 or c > 4:
        opts |= (p << 16) | (c << 24)
    crc = zlib.crc32(struct.pack("<I", opts) + image)
    return struct.pack("<4sII52x", b"TSC1", opts, crc), image


SIDE = 65500
BIOS_VECTORS = bytes.fromhex("8be124eec7e1")  # NMI, RESET, IRQ


def encode_disk(disk, bios):
    """Disk System image, up to four sides or none, with the user's own BIOS dump."""
    end = 16 + (bios[4] * 16384 if len(bios) > 16 else 0)
    if bios[:4] == b"NES\x1a" and end <= len(bios) and bios[end - 6:end] == BIOS_VECTORS:
        bios = bios[end - 8192:end]  # wrapped in an iNES file
    if len(bios) != 8192 or bios[-1] < 0xE0:
        raise ValueError("Expected an 8 KiB Disk System BIOS")
    header = 16 if disk[:4] == b"FDS\x1a" else 0
    sides, rest = divmod(len(disk) - header, SIDE)
    if disk and (rest or not 1 <= sides <= 4):
        raise ValueError("Expected 1 to 4 disk sides of 65,500 bytes")
    disk = disk[header:]
    if any(disk[i * SIDE:i * SIDE + 15] != b"\x01*NINTENDO-HVC*" for i in range(sides)):
        raise ValueError("A disk side has no Disk System header")
    image = bios + b"".join(disk[i * SIDE:(i + 1) * SIDE].ljust(65536, b"\0") for i in range(sides))
    opts = 20 | sides << 18 | 1 << 24
    crc = zlib.crc32(struct.pack("<I", opts) + image)
    return struct.pack("<4sII52x", b"TSC1", opts, crc), image


REVERB = ["off", "light", "medium", "deep"]
PAN_PRESETS = {
    "standard": [64, 51, 77, 38, 90, 45, 64, 83],
    "wide": [64, 42, 86, 19, 109, 29, 64, 99],
    "bass-center": [48, 80, 64, 35, 64, 42, 64, 86],
    "mono": [64, 64, 64, 64, 64, 64, 64, 64],
}


def parse_pan(spec):
    """Parse a pan preset name or 5-8 comma-separated positions (-100..100 or L/C/R)."""
    key = spec.strip().lower()
    if key in PAN_PRESETS:
        return list(PAN_PRESETS[key])
    parts = [p.strip() for p in spec.split(",")]
    if not 5 <= len(parts) <= 8:
        raise ValueError(f"Expected preset ({', '.join(PAN_PRESETS)}) or 5-8 pan values")
    values = list(PAN_PRESETS["standard"])
    for idx, part in enumerate(parts):
        tok = part.upper()
        if tok == "C":
            pct = 0
        elif tok.startswith("L") and len(tok) > 1:
            pct = -int(tok[1:])
        elif tok.startswith("R") and len(tok) > 1:
            pct = int(tok[1:])
        else:
            pct = int(tok)
        if not -100 <= pct <= 100:
            raise ValueError(f"Pan value out of range (-100..100): {part}")
        values[idx] = round(64 + pct * 64 / 100)
    return values


def apply_pan(dev, pan):
    if len(pan) != 8 or any(not 0 <= v <= 128 for v in pan):
        raise ValueError("Expected 8 pan values in 0..128")
    for ch, val in enumerate(pan):
        dev.ctrl_transfer(0x41, 0x5A, (ch << 8) | val, 0, b"", 5000)


def upload(dev, header, image, reverb=0, pan=None):
    # Audio settings are outside the image CRC, so they do not change the save key.
    pan_bytes = header[16:24]
    if pan is not None:
        if len(pan) != 8 or any(not 0 <= v <= 128 for v in pan):
            raise ValueError("Expected 8 pan values in 0..128")
        pan_bytes = bytes(v + 1 for v in pan)
    header = header[:12] + bytes([reverb]) + header[13:16] + pan_bytes + header[24:]

    def status():
        magic, state, received = struct.unpack("<4sII", dev.ctrl_transfer(0xC1, 0x51, 0, 0, 12, 5000))
        if magic != b"TSC1":
            raise RuntimeError("Unexpected cartridge protocol")
        return state, received

    status()
    dev.ctrl_transfer(0x41, 0x52, 0, 0, b"", 5000)
    if dev.write(1, header, 5000) != 64:
        raise RuntimeError("Short header write")
    deadline = time.monotonic() + 5
    while True:
        state, count = status()
        if state == 1 and count == 0:
            break
        if state == 4:
            raise RuntimeError("Save storage full")
        if state == 3 or time.monotonic() > deadline:
            raise RuntimeError("Cartridge did not accept upload")
    for offset in range(0, len(image), 4096):
        if dev.write(1, image[offset:offset + 4096], 5000) != 4096:
            raise RuntimeError("Short payload write")
        state, count = status()
        if state == 3:
            raise RuntimeError(f"Flash or CRC error at {count} bytes")
    deadline = time.monotonic() + 5
    while (state, count) != (2, len(image)):
        if state == 3 or time.monotonic() > deadline:
            raise RuntimeError(f"Commit failed (state {state}, {count} bytes)")
        state, count = status()


SAVE_SLOTS = 22


def saves(dev):
    entries = {}
    for slot in range(SAVE_SLOTS):
        try:
            raw = dev.ctrl_transfer(0xC1, 0x53, slot, 0, 16, 5000)
        except OSError:
            raw = b""  # older firmware has fewer
        if bytes(raw[:4]) not in (b"SAV1", b"SAVD"):
            raise RuntimeError("Save management requires newer FC firmware")
        _, seq, key, crc = struct.unpack("<4sIII", raw)
        if seq and (key not in entries or seq > entries[key][0]):
            entries[key] = (seq, slot, crc, bytes(raw[:4]) == b"SAVD")
    return entries


def checked_header(prefix):
    return prefix + struct.pack("<I", zlib.crc32(prefix))


def backup(dev, key):
    entry = saves(dev).get(key)
    if not entry:
        raise ValueError("No committed save for this image")
    _, slot, crc, disk = entry
    if disk:
        # The last field is the number of changed pages.
        data = b"".join(bytes(dev.ctrl_transfer(0xC1, 0x57, i, slot << 8, 64, 5000)) for i in range(2 + crc * 4))
        crc = zlib.crc32(data)
    else:
        data = b"".join(bytes(dev.ctrl_transfer(0xC1, 0x54, slot * 128 + i, 0, 64, 5000)) for i in range(128))
    archive = checked_header(struct.pack("<4sII", b"TSB2" if disk else b"TSB1", key, crc)) + data
    if len(archive) != backup_size(archive) or zlib.crc32(data) != crc or saves(dev).get(key) != entry:
        raise RuntimeError("Save changed or failed CRC during backup")
    return archive


def backup_size(archive):
    """TSB1 holds 8 KiB of battery RAM. TSB2 holds a bit for each of 1024 disk pages and the pages set."""
    if archive[:4] != b"TSB2":
        return 8208
    return 144 + 256 * int.from_bytes(archive[16:144], "little").bit_count()


def save_command(key, seq, archive):
    if archive is None:
        if not seq:
            raise ValueError("No committed save for this image")
        op, crc = b"TSD1", 0
    else:
        magic = b"TSB2" if archive[:4] == b"TSB2" else b"TSB1"
        op = b"TSR2" if magic == b"TSB2" else b"TSR1"
        crc = zlib.crc32(archive[16:])
        if len(archive) != backup_size(archive) or archive[:16] != checked_header(struct.pack("<4sII", magic, key, crc)):
            raise ValueError("Backup has the wrong image key, length or checksum")
    return checked_header(struct.pack("<4sIII", op, key, seq, crc)).ljust(64, b"\0")


def change_save(dev, key, archive):
    seq = saves(dev).get(key, (0,))[0]
    command = save_command(key, seq, archive)
    dev.ctrl_transfer(0x41, 0x52, 0, 0, b"", 5000)
    try:
        if dev.write(1, command, 5000) != 64:
            raise RuntimeError("Short save command")
        size = len(archive) - 16 if archive else 0
        for start in range(-4096, size, 4096):
            count = min(start + 4096, size)
            if count and dev.write(1, archive[16 + start:16 + count], 5000) != count - start:
                raise RuntimeError("Short save write")
            expected = 2 if count == size else 1
            deadline = time.monotonic() + 5
            while True:
                magic, state, received = struct.unpack("<4sII", dev.ctrl_transfer(0xC1, 0x51, 0, 0, 12, 5000))
                if magic == b"TSC1" and (state, received) == (expected, count):
                    break
                if state == 4:
                    raise RuntimeError("Save storage full")
                if state == 3 or time.monotonic() > deadline:
                    raise RuntimeError("Save command failed or revision changed")
                time.sleep(0.005)
    except Exception:
        dev.ctrl_transfer(0x41, 0x52, 0, 0, b"", 5000)
        raise


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("rom", type=Path, nargs="?")
    actions = parser.add_mutually_exclusive_group()
    actions.add_argument("--check", action="store_true", help="validate without connecting")
    actions.add_argument("--midi", action="store_true", help="temporarily switch a saved game to USB MIDI with the console off")
    actions.add_argument("--list-saves", action="store_true")
    actions.add_argument("--backup", type=Path, metavar="FILE")
    actions.add_argument("--restore", type=Path, metavar="FILE")
    actions.add_argument("--delete-save", action="store_true")
    parser.add_argument("--bios", type=Path, metavar="FILE", help="your Disk System BIOS dump, with an FDS image or alone")
    parser.add_argument("--keep-ram", action="store_true", help="save the console RAM of an NROM or CNROM game and start from it. Hold SELECT at power-on to clear it")
    parser.add_argument("--reverb", choices=REVERB, help="stereo jack reverb, stored with ROM or applied to the running game")
    parser.add_argument("--pan", help="stereo jack channel pan preset (standard, wide, bass-center, mono) or 5-8 values (-100..100 or L/C/R)")
    parser.add_argument("--key", type=lambda s: int(s, 16), help="image CRC32 instead of ROM for save commands")
    parser.add_argument("--yes", action="store_true", help="confirm extended Flash use, restore or deletion")
    args = parser.parse_args()
    try:
        pan = parse_pan(args.pan) if args.pan else None
    except ValueError as exc:
        parser.error(str(exc))
    manage = args.backup or args.restore or args.delete_save
    key = args.key
    image_given = args.rom or args.bios
    live = (args.reverb or pan is not None) and not image_given
    if live and (manage or args.list_saves or args.midi or args.check):
        parser.error("--reverb/--pan needs a ROM or no other action")
    if live:
        pass
    elif args.list_saves or args.midi:
        if image_given or key is not None:
            parser.error("--list-saves and --midi take no image")
    elif image_given and key is None:
        rom = args.rom.read_bytes() if args.rom else b""
        disk = args.bios or len(rom) % SIDE in (0, 16)
        if disk and args.keep_ram:
            parser.error("--keep-ram is for NROM and CNROM games")
        if disk and not args.bios:
            parser.error("A Disk System image needs --bios")
        header, image = encode_disk(rom, args.bios.read_bytes()) if disk else encode(rom, args.keep_ram)
        key = int.from_bytes(header[8:12], "little")
        if manage and not header[5] & 2 and not disk:
            parser.error("Select a battery image or a disk")
    elif not manage or image_given or key is None or not 0 <= key <= 0xFFFFFFFF:
        parser.error("Provide a ROM or select one save with --key")
    if image_given and not manage and header[6:8] != bytes(2):
        print("Extended ROM uses Flash 0x240000-0x3BFFFF. Back up existing data before uploading.")
        if not args.check and not args.yes:
            parser.error("Add --yes to allow use of the extended Flash area")
    if args.check:
        print("Validated", args.rom or args.bios, f"CRC32 {key:08x}")
        return
    if (args.restore or args.delete_save) and not args.yes:
        parser.error(f"Add --yes to replace or delete the save for {key:08x}")
    import usb.core
    import usb.util
    devices = list(usb.core.find(find_all=True, idVendor=0x16C0, idProduct=0x1617))
    if len(devices) != 1:
        raise SystemExit(f"Expected one TSC FC cartridge, found {len(devices)}")
    dev = devices[0]
    if dev.get_active_configuration().bConfigurationValue != 1:
        dev.set_configuration()
    usb.util.claim_interface(dev, 0)
    try:
        if live:
            if args.reverb:
                dev.ctrl_transfer(0x41, 0x56, REVERB.index(args.reverb), 0, b"", 5000)
            if pan is not None:
                apply_pan(dev, pan)
            print("Applied to the running game. Upload the ROM with --reverb/--pan to keep it.")
        elif args.midi:
            if dev.get_active_configuration().bNumInterfaces == 1:
                dev.ctrl_transfer(0x41, 0x55, 0, 0, b"", 5000)
                print("MIDI mode requested. Select the MIDI device after USB reconnects.")
            else:
                print("MIDI interface present. If you just uploaded a game, reconnect USB with the console off first.")
        elif args.list_saves:
            for k, (seq, _, crc, disk) in saves(dev).items():
                print(f"{k:08x}  revision {seq}  " + (f"Disk System, {crc * 256} bytes changed" if disk else f"RAM CRC32 {crc:08x}"))
        elif args.backup:
            data = backup(dev, key)
            with args.backup.open("xb") as out:
                out.write(data)
            print("Backed up", f"{key:08x}", args.backup)
        elif manage:
            change_save(dev, key, args.restore.read_bytes() if args.restore else None)
            print("Restored" if args.restore else "Deleted", f"{key:08x}")
        else:
            upload(dev, header, image, REVERB.index(args.reverb or "off"), pan=pan)
            print("Committed", args.rom or args.bios, f"CRC32 {key:08x}")
    finally:
        usb.util.release_interface(dev, 0)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, RuntimeError) as exc:
        raise SystemExit(str(exc)) from exc
