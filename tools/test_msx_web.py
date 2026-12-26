"""The MSX web page and tools/msx_upload.py must accept the same ROMs and build the same images. Requires Node.js."""
import base64
from hashlib import sha256
import json
from pathlib import Path
import random
import subprocess
import sys
sys.path.insert(0, str(Path(__file__).parent))
from msx_upload import REGISTERS, encode_msx, guess_mapper

SCRIPT = """
const {inspect, encode} = require(process.argv[1]);
console.log(JSON.stringify(JSON.parse(require("fs").readFileSync(0)).map(([text, mapper]) => {
  const rom = new Uint8Array(Buffer.from(text, "base64")), info = inspect(rom, mapper);
  if (info.reasons.length) return [info.guess || null];
  const {header, data} = encode(rom, info);
  return Buffer.concat([header, require("crypto").createHash("sha256").update(data).digest()]).toString("hex");
})));
"""


def rom(size, registers=(), start=0):
    """A ROM whose code writes to these registers once each."""
    code = bytes(start) + b"AB\x10\x40" + bytes(12) + b"".join(b"\x32" + r.to_bytes(2, "little") for r in registers)
    return code + bytes(i * 7 & 15 for i in range(size - len(code)))


KONAMI4, SCC = (0x6000, 0x8000, 0xA000), (0x5000, 0x7000, 0x9000, 0xB000)
ASCII8, ASCII16 = (0x6000, 0x6800, 0x7000, 0x7800), (0x6000, 0x7000)
assert guess_mapper(rom(131072, KONAMI4 * 3)) == "konami4"
assert guess_mapper(rom(131072, SCC * 3)) == "scc"
assert guess_mapper(rom(131072, ASCII8 * 3)) == "ascii8"
assert guess_mapper(rom(131072, ASCII16 * 3)) == guess_mapper(rom(131072, (0x6000, 0x77FF))) == "ascii16"
assert guess_mapper(rom(131072)) is None and guess_mapper(rom(32768, SCC)) == "ascii8"
assert guess_mapper(rom(65536, SCC)[:64] + b"TSC16MSX" + bytes(65464)) == "ascii8"

rng = random.Random(1)
roms = [rom(size, KONAMI4) for size in (100, 8192, 10000, 16384, 24576, 32768, 32769, 131072, 200000, 2 << 20, (2 << 20) + 1)]
roms += [rom(131072, r) for r in (KONAMI4, SCC, ASCII8, ASCII16, ())]
roms += [rom(131072, rng.choices(list(REGISTERS), k=rng.randrange(1, 9))) for _ in range(60)]
roms += [b"", b"A", bytes(32768), rom(32768, start=0x4000), rom(65536, start=0x4000), rom(65536, SCC)[:64] + b"TSC16MSX" + bytes(65464)]
# Registers at the very end, and overlapping matches.
roms += [rom(65536)[:-3] + b"\x32\x00\x80", rom(65536)[:-2] + b"\x32\x00", rom(65536)[:-4] + b"\x32\x32\x00\x68"]
cases = [(data, mapper) for data in roms for mapper in ("", "ascii8", "konami4", "scc", "ascii16")]
results = json.loads(subprocess.run(
    ["node", "-e", SCRIPT, str(Path(__file__).resolve().parent.parent / "web/msx/msx.js")],
    input=json.dumps([(base64.b64encode(data).decode(), mapper) for data, mapper in cases]).encode(),
    stdout=subprocess.PIPE, check=True).stdout)
accepted = 0
for (data, mapper), web in zip(cases, results, strict=True):
    try:
        header, image, _, _ = encode_msx(data, mapper or "auto")
    except ValueError as exc:
        assert isinstance(web, list), (len(data), mapper, str(exc))
        continue
    assert web == (header + sha256(image).digest()).hex(), (len(data), mapper, web)
    assert len(image) % 8192 == 0 and len(image) >= 32768 and image.startswith(data)
    accepted += 1
print(f"[PASS] MSX web page and CLI agree on {len(cases)} images, {accepted} accepted")
