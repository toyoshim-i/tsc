#!/usr/bin/env python3
"""Upload an MSX ROM image (32 KiB .. 2 MiB) to the RP2350B MSX cartridge over USB.

Uses libusb-1.0 directly via ctypes (no pip dependencies required).
Supports plain .rom/.mx1/.mx2 files or 'archive.zip:FILE.ROM' entries.
"""

from __future__ import annotations

import argparse
import ctypes
import ctypes.util
import pathlib
import re
import struct
import time
import zipfile
import zlib

VID = 0x16C0
PID = 0x1618

MAX_SIZE = 2 * 1024 * 1024
# What the firmware runs. Images up to 32 KiB need no mapper and run as ASCII8.
MAPPER_IDS = {"ascii8": 0, "konami4": 1, "scc": 2}
ALIASES = {"plain": "ascii8", "tsc16": "ascii8"}
REVERB = ["off", "light", "medium", "deep"]
PAN_PRESETS = {
    "standard": [64, 51, 77, 38, 90, 45, 64, 83],
    "wide": [64, 42, 86, 19, 109, 29, 64, 99],
    "bass-center": [48, 80, 64, 35, 64, 42, 64, 86],
    "mono": [64, 64, 64, 64, 64, 64, 64, 64],
}
# Address of a bank register -> mappers that have it there.
REGISTERS = {
    0x5000: ("scc",), 0x9000: ("scc",), 0xB000: ("scc",),
    0x8000: ("konami4",), 0xA000: ("konami4",),
    0x6800: ("ascii8",), 0x7800: ("ascii8",), 0x77FF: ("ascii16",),
    0x6000: ("konami4", "ascii8", "ascii16"),
    0x7000: ("scc", "ascii8", "ascii16"),
}


def read_rom_spec(spec: str) -> tuple[str, bytes]:
    if ":" in spec:
        zip_part, member = spec.rsplit(":", 1)
        zp = pathlib.Path(zip_part)
        if zp.is_file() and zipfile.is_zipfile(zp):
            with zipfile.ZipFile(zp) as zf:
                return f"{zp.name}:{member}", zf.read(member)
    p = pathlib.Path(spec)
    return p.name, p.read_bytes()


def guess_mapper(rom: bytes) -> str | None:
    """Guess from the bank registers that the code writes with LD (nn),A. ROM files do not name their mapper."""
    if len(rom) <= 32768 or b"TSC16MSX" in rom[:512]:
        return "ascii8"
    votes = dict.fromkeys(("scc", "konami4", "ascii8", "ascii16"), 0)
    for match in re.finditer(rb"(?=\x32(..))", rom, re.S):
        for mapper in REGISTERS.get(int.from_bytes(match[1], "little"), ()):
            votes[mapper] += 1
    # ASCII8 shares two registers with ASCII16. Without its own ones it loses the tie.
    if votes["ascii8"]:
        votes["ascii8"] -= 1
    best = max(votes.values())
    return [mapper for mapper, count in votes.items() if count == best][-1] if best else None


def encode_msx(rom: bytes, mapper: str = "auto") -> tuple[bytes, bytes, str, int]:
    """web/msx/msx.js implements the same rules. tools/test_msx_web.py compares them."""
    if not 0 < len(rom) <= MAX_SIZE:
        raise ValueError(f"Unsupported ROM size: {len(rom)} bytes (at most 2 MiB)")
    if rom[:2] != b"AB":
        if rom[0x4000:0x4002] == b"AB":
            raise ValueError("The ROM starts at 0000h. The cartridge covers 4000h-BFFFh only")
        raise ValueError("Not an MSX cartridge ROM: no AB header")
    mapper = guess_mapper(rom) if mapper == "auto" else ALIASES.get(mapper, mapper)
    if mapper is None:
        raise ValueError("Unknown mapper. Choose one with --mapper")
    if mapper not in MAPPER_IDS:
        raise ValueError(f"Unsupported mapper: {mapper} (a guess, --mapper overrides it)")

    # Fill whole banks, and repeat small images over the 32 KiB that the cartridge covers.
    image = rom + b"\xff" * (-len(rom) % 8192)
    if len(image) < 32768:
        image = (image * (32768 // len(image))).ljust(32768, b"\xff")
    banks = len(image) // 8192
    opts = MAPPER_IDS[mapper] | (banks << 16)
    crc = zlib.crc32(struct.pack("<I", opts) + image) & 0xFFFFFFFF
    header = struct.pack("<4sII52x", b"TSC1", opts, crc)
    return header, image, mapper, crc


class LibUsbDevice:
    def __init__(self, vid: int, pid: int) -> None:
        lib_name = ctypes.util.find_library("usb-1.0") or "libusb-1.0.so.0"
        self.lib = ctypes.CDLL(lib_name)
        self.lib.libusb_init.argtypes = [ctypes.POINTER(ctypes.c_void_p)]
        self.lib.libusb_init.restype = ctypes.c_int
        self.lib.libusb_exit.argtypes = [ctypes.c_void_p]
        self.lib.libusb_open_device_with_vid_pid.argtypes = [ctypes.c_void_p, ctypes.c_uint16, ctypes.c_uint16]
        self.lib.libusb_open_device_with_vid_pid.restype = ctypes.c_void_p
        self.lib.libusb_close.argtypes = [ctypes.c_void_p]
        self.lib.libusb_claim_interface.argtypes = [ctypes.c_void_p, ctypes.c_int]
        self.lib.libusb_claim_interface.restype = ctypes.c_int
        self.lib.libusb_release_interface.argtypes = [ctypes.c_void_p, ctypes.c_int]
        self.lib.libusb_release_interface.restype = ctypes.c_int
        self.lib.libusb_control_transfer.argtypes = [
            ctypes.c_void_p, ctypes.c_uint8, ctypes.c_uint8,
            ctypes.c_uint16, ctypes.c_uint16, ctypes.c_char_p, ctypes.c_uint16, ctypes.c_uint,
        ]
        self.lib.libusb_control_transfer.restype = ctypes.c_int
        self.lib.libusb_bulk_transfer.argtypes = [
            ctypes.c_void_p, ctypes.c_uint8, ctypes.c_char_p, ctypes.c_int,
            ctypes.POINTER(ctypes.c_int), ctypes.c_uint,
        ]
        self.lib.libusb_bulk_transfer.restype = ctypes.c_int
        self.lib.libusb_error_name.argtypes = [ctypes.c_int]
        self.lib.libusb_error_name.restype = ctypes.c_char_p

        self.ctx = ctypes.c_void_p()
        rc = self.lib.libusb_init(ctypes.byref(self.ctx))
        if rc != 0:
            raise RuntimeError(f"libusb_init failed: {self._err(rc)}")
        self.handle = self.lib.libusb_open_device_with_vid_pid(self.ctx, vid, pid)
        if not self.handle:
            self.lib.libusb_exit(self.ctx)
            raise RuntimeError(
                f"Could not open TSC-16 MSX USB device ({vid:04x}:{pid:04x}). "
                "Check cable connection or USB permissions (sudo / udev rule)."
            )
        rc = self.lib.libusb_claim_interface(self.handle, 0)
        if rc != 0:
            self.lib.libusb_close(self.handle)
            self.lib.libusb_exit(self.ctx)
            raise RuntimeError(f"claim_interface(0) failed: {self._err(rc)}")

    def _err(self, code: int) -> str:
        name = self.lib.libusb_error_name(code)
        return name.decode("ascii", "replace") if name else str(code)

    def ctrl_in(self, bm_req_type: int, b_req: int, w_val: int, w_idx: int, length: int, timeout_ms: int = 5000) -> bytes:
        buf = ctypes.create_string_buffer(length)
        rc = self.lib.libusb_control_transfer(self.handle, bm_req_type, b_req, w_val, w_idx, buf, length, timeout_ms)
        if rc < 0:
            raise RuntimeError(f"ctrl_in(0x{b_req:02x}) failed: {self._err(rc)}")
        return buf.raw[:rc]

    def ctrl_out(self, bm_req_type: int, b_req: int, w_val: int, w_idx: int, data: bytes = b"", timeout_ms: int = 5000) -> int:
        buf = ctypes.create_string_buffer(data, len(data)) if data else None
        rc = self.lib.libusb_control_transfer(self.handle, bm_req_type, b_req, w_val, w_idx, buf, len(data), timeout_ms)
        if rc < 0:
            raise RuntimeError(f"ctrl_out(0x{b_req:02x}) failed: {self._err(rc)}")
        return rc

    def bulk_out(self, ep: int, data: bytes, timeout_ms: int = 5000) -> int:
        buf = ctypes.create_string_buffer(data, len(data))
        transferred = ctypes.c_int(0)
        rc = self.lib.libusb_bulk_transfer(self.handle, ep, buf, len(data), ctypes.byref(transferred), timeout_ms)
        if rc != 0:
            raise RuntimeError(f"bulk_out(EP{ep}) failed: {self._err(rc)} (sent {transferred.value}/{len(data)})")
        return transferred.value

    def close(self) -> None:
        if self.handle:
            self.lib.libusb_release_interface(self.handle, 0)
            self.lib.libusb_close(self.handle)
            self.handle = None
        if self.ctx:
            self.lib.libusb_exit(self.ctx)
            self.ctx = None


def parse_pan(spec: str) -> list[int]:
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


def apply_pan(dev: LibUsbDevice, pan: list[int]) -> None:
    if len(pan) != 8 or any(not 0 <= v <= 128 for v in pan):
        raise ValueError("Expected 8 pan values in 0..128")
    for ch, val in enumerate(pan):
        dev.ctrl_out(0x41, 0x5A, (ch << 8) | val, 0)


def upload_rom(dev: LibUsbDevice, header: bytes, image: bytes, reverb: int = 0, pan: list[int] | None = None) -> None:
    pan_bytes = header[16:24]
    if pan is not None:
        if len(pan) != 8 or any(not 0 <= v <= 128 for v in pan):
            raise ValueError("Expected 8 pan values in 0..128")
        pan_bytes = bytes(v + 1 for v in pan)
    header = header[:12] + bytes([reverb]) + header[13:16] + pan_bytes + header[24:]
    def status() -> tuple[int, int]:
        raw = dev.ctrl_in(0xC1, 0x51, 0, 0, 12)
        magic, state, received = struct.unpack("<4sII", raw)
        if magic != b"TSC1":
            raise RuntimeError(f"Unexpected protocol magic: {magic!r}")
        return state, received

    status()
    dev.ctrl_out(0x41, 0x52, 0, 0)
    if dev.bulk_out(1, header) != 64:
        raise RuntimeError("Short header write")

    deadline = time.monotonic() + 5.0
    while True:
        state, count = status()
        if state == 1 and count == 0:
            break
        if state == 3 or time.monotonic() > deadline:
            raise RuntimeError(f"Cartridge rejected upload (state={state}, count={count})")
        time.sleep(0.005)

    t0 = time.monotonic()
    for offset in range(0, len(image), 4096):
        chunk = image[offset : offset + 4096]
        if dev.bulk_out(1, chunk) != len(chunk):
            raise RuntimeError(f"Short payload write at {offset}")
        state, count = status()
        if state == 3:
            raise RuntimeError(f"Flash or CRC error at {count} bytes")

    deadline = time.monotonic() + 5.0
    while True:
        state, count = status()
        if state == 2 and count == len(image):
            dt = time.monotonic() - t0
            print(f"Committed {len(image)} bytes in {dt:.2f}s ({len(image) / max(dt, 1e-3) / 1024:.1f} KiB/s)")
            return
        if state == 3 or time.monotonic() > deadline:
            raise RuntimeError(f"Commit failed (state={state}, count={count}/{len(image)})")
        time.sleep(0.005)


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("rom", nargs="?", help="ROM path or 'archive.zip:FILE.ROM'")
    ap.add_argument(
        "--mapper",
        choices=["auto", *MAPPER_IDS, *ALIASES],
        default="auto",
        help="Mapper mode (default: auto)",
    )
    ap.add_argument("--check", action="store_true", help="Validate & show detected mapper without connecting")
    ap.add_argument("--status", action="store_true", help="Read live MSX cartridge diagnostic snapshot over USB")
    ap.add_argument("--midi", action="store_true", help="Temporarily switch a saved game cartridge to USB-MIDI mode")
    ap.add_argument("--reverb", choices=REVERB, help="Stereo jack reverb (stored with ROM or applied live)")
    ap.add_argument("--pan", help="Stereo jack channel pan preset (standard, wide, bass-center, mono) or 5-8 values (-100..100 or L/C/R)")
    args = ap.parse_args()
    try:
        pan = parse_pan(args.pan) if args.pan else None
    except ValueError as exc:
        ap.error(str(exc))

    if args.midi:
        if args.rom or args.status or args.check or args.reverb or pan is not None:
            ap.error("--midi takes no other action")
        dev = LibUsbDevice(VID, PID)
        try:
            dev.ctrl_out(0x41, 0x55, 0, 0)
            print("MIDI mode requested. Select the MIDI device after USB reconnects.")
        finally:
            dev.close()
        return

    if (args.reverb or pan is not None) and not args.rom and not args.status and not args.check:
        dev = LibUsbDevice(VID, PID)
        try:
            if args.reverb:
                dev.ctrl_out(0x41, 0x56, REVERB.index(args.reverb), 0)
            if pan is not None:
                apply_pan(dev, pan)
            print("Applied to the running game. Upload the ROM with --reverb/--pan to keep it.")
        finally:
            dev.close()
        return

    if args.status:
        dev = LibUsbDevice(VID, PID)
        try:
            raw_st = dev.ctrl_in(0xC1, 0x51, 0, 0, 12)
            magic, st, rx = struct.unpack("<4sII", raw_st)
            raw_dg = dev.ctrl_in(0xC1, 0x53, 0, 0, 64)
            words = struct.unpack(f"<{len(raw_dg)//4}I", raw_dg)
            hdr_w, flags_w, map_w, fstat = words[:4]
            hdr_b = struct.pack("<I", hdr_w)
            mapper = flags_w & 0xFF
            sys_st = (flags_w >> 8) & 0xFF
            paused = (flags_w >> 16) & 0xFF
            dma_act = (flags_w >> 24) & 0xFF
            bmask = map_w & 0xFFFF
            slots = [(map_w >> (16 + i * 4)) & 0xF for i in range(4)]
            print(
                f"USB store: magic={magic!r} state={st} rx={rx}\n"
                f"MSX bus  : PRG_CACHE[0..3]={hdr_b.hex(' ')} ({hdr_b[:2]!r}) "
                f"mapper={mapper} bank_mask=0x{bmask:04x} sys_status=0x{sys_st:02x} "
                f"paused={paused} dma_act={dma_act} page_slots={slots} pio_fstat=0x{fstat:08x}"
            )
            if len(words) >= 16:
                wr_cnt, miss_cnt, rst_cnt, dma_cyc = words[4:8]
                qmi_tim, qmi_rfmt, sb0, sb1 = words[8:12]
                slot_banks = [(sb0 >> (8 * i)) & 0xFF for i in range(4)] + [
                    (sb1 >> (8 * i)) & 0xFF for i in range(4)
                ]
                wr_log = [f"0x{(w >> 16) & 0xFFFF:04x}=0x{w & 0xFF:02x}" for w in words[12:16] if w]
                print(
                    f"MSX diag : wr={wr_cnt} miss={miss_cnt} rst={rst_cnt} "
                    f"last_dma={dma_cyc} cyc ({dma_cyc / 150.0:.1f} us) "
                    f"qmi_tim=0x{qmi_tim:08x} qmi_rfmt=0x{qmi_rfmt:08x}\n"
                    f"           slot_banks[0..7]={slot_banks} wr_log={wr_log}"
                )
        finally:
            dev.close()
        return

    if not args.rom:
        ap.error("ROM path is required unless --status is given")

    name, raw = read_rom_spec(args.rom)
    try:
        header, image, mapper, crc = encode_msx(raw, args.mapper)
    except ValueError as exc:
        ap.error(f"{name}: {exc}")
    print(f"ROM: {name} | raw={len(raw)} B -> padded={len(image)} B ({len(image)//8192}x8K) | mapper={mapper} | CRC32={crc:08x}")
    if args.check:
        return

    dev = LibUsbDevice(VID, PID)
    try:
        upload_rom(dev, header, image, REVERB.index(args.reverb or "off"), pan=pan)
    finally:
        dev.close()


if __name__ == "__main__":
    main()
