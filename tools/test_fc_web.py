"""The web page and tools/fc_upload.py must accept the same ROMs and build the same images. Requires Node.js."""
import base64
import itertools
import json
from hashlib import sha256
from pathlib import Path
import subprocess
import sys
sys.path.insert(0, str(Path(__file__).parent))
from fc_upload import BIOS_VECTORS, SIDE, encode, encode_disk

SCRIPT = """
const {inspect, encode, findBios, isDisk, inspectDisk, encodeDisk} = require(process.argv[1]);
const roms = JSON.parse(require("fs").readFileSync(0));
const bytes = text => new Uint8Array(Buffer.from(text, "base64"));
console.log(JSON.stringify(roms.map(item => {
  const keep = !!item.keep;
  if (keep) item = item.keep;
  const pair = Array.isArray(item), rom = bytes(pair ? item[0] : item), bios = pair && findBios(bytes(item[1]));
  if (pair && !bios) return ["BIOS"];
  if (rom.length && isDisk(rom) !== !!bios) return ["kind"];
  const info = !bios ? inspect(rom) : rom.length ? inspectDisk(rom) : {offset: 0, sides: 0, reasons: []};
  if (info.reasons.length) return info.reasons;
  const {header, data} = bios ? encodeDisk(bios, rom, info) : encode(rom, info, keep);
  return Buffer.concat([header, require("crypto").createHash("sha256").update(data).digest()]).toString("hex");
})));
"""


def rom(mapper, prg=2, chr_count=1, flags=0, low7=0, tail=bytes(8), extra=0):
    head = b"NES\x1a" + bytes([prg, chr_count, (mapper & 15) << 4 | flags, mapper & 0xF0 | low7]) + tail
    return head + bytes((i * 7 + (i >> 8)) & 255 for i in range(prg * 16384 + chr_count * 8192 + extra))


cases = [rom(m, p, c, f) for m, p, c, f in itertools.product(
    (0, 1, 2, 3, 4, 7, 19, 24, 26, 69), (1, 2, 3, 16), (0, 1, 4, 16), (0, 1, 2))]
cases += [rom(m, p, c) for m in (1, 3, 4, 19, 24, 69) for p, c in ((2, 32), (2, 64), (32, 1), (0, 1))]
cases += [rom(4, flags=f) for f in (4, 8)] + [rom(4, extra=1), rom(4)[:-1], b"", b"NES", bytes(64)]
cases += [rom(4, low7=k) for k in (1, 2)] + [rom(1, low7=4, tail=b"iskDude!"), rom(0x41, tail=b"DiskDude")]
# NES 2.0: mapper high/submapper, ROM size high, PRG RAM, CHR RAM, timing.
for m, c, tail in itertools.product((0, 1, 2, 3, 4, 19, 24, 69), (0, 1), (
        (0, 0, 0, 0), (0, 0, 0, 7), (0, 0, 7, 0), (0, 0, 0x70, 0), (0, 0, 0x77, 0), (0, 0, 9, 7), (1, 0, 0, 0),
        (0x10, 0, 0, 0), (0x50, 0, 0, 0), (0, 1, 0, 0), (0, 0x10, 0, 0), (0, 0, 0, 8), (0, 0, 7, 0x70))):
    cases.append(rom(m, 2, c, low7=8, tail=bytes(tail) + bytes(4)))
cases += [rom(19, 2, 1, f, 8, bytes([sub << 4, 0, r]) + bytes(5)) for f in (0, 2) for sub in range(7) for r in (0, 0x70)]

# Disk System images go with a BIOS.
bios = bytes(i * 3 & 255 for i in range(8191)) + b"\xe0"
side = b"\x01*NINTENDO-HVC*" + bytes(i * 7 & 255 for i in range(SIDE - 15))
fds = b"FDS\x1a" + bytes(12)
cases += [(fds + side * n, bios) for n in range(1, 6)] + [(side, bios), (side * 2, bios), (b"", bios)]
cases += [(side + bytes(SIDE), bios), (side + b"x", bios), (fds, bios), (side, bios[:-1]), (side, bytes(8192))]


real = bios[:-6] + BIOS_VECTORS
wrapped = b"NES\x1a" + bytes([2, 1]) + bytes(10) + bytes(24576) + real + bytes(8192)
cases += [(side, wrapped), (b"", wrapped), (side, wrapped[:20000]), (side, rom(0))]
assert encode_disk(side, wrapped) == encode_disk(side, real)


def text(case):
    return [text(part) for part in case] if isinstance(case, tuple) else base64.b64encode(case).decode()


results = json.loads(subprocess.run(
    ["node", "-e", SCRIPT, str(Path(__file__).resolve().parent.parent / "web/fc/nes.js")],
    input=json.dumps([text(c) for c in cases]).encode(), stdout=subprocess.PIPE, check=True).stdout)
assert encode(rom(0, 1, 1)) == encode(rom(3, 1, 1)), "NROM must go out as CNROM"
accepted = 0
for case, web in zip(cases, results, strict=True):
    try:
        header, data = encode_disk(*case) if isinstance(case, tuple) else encode(case)
    except ValueError as exc:
        assert isinstance(web, list) and web, (str(text(case))[:30], str(exc), web)
        continue
    assert web == (header + sha256(data).digest()).hex(), (str(text(case))[:30], web)
    accepted += 1
kept = [rom(0), rom(0, 1, 0, 1), rom(3, 2, 16), rom(3, 1, 4, 1)]
results = json.loads(subprocess.run(
    ["node", "-e", SCRIPT, str(Path(__file__).resolve().parent.parent / "web/fc/nes.js")],
    input=json.dumps([{"keep": text(c)} for c in kept]).encode(), stdout=subprocess.PIPE, check=True).stdout)
for case, web in zip(kept, results, strict=True):
    header, data = encode(case, keep_ram=True)
    assert web == (header + sha256(data).digest()).hex() and header != encode(case)[0]
print(f"[PASS] web page and CLI agree on {len(cases)} images, {accepted} accepted")
