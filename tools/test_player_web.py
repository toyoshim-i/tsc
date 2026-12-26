"""Run the song page's code against the compiled firmware of both cartridges.

Build both firmware images and the site first (tools/build_site.sh). Requires Node.js.
"""
import base64
import importlib.util
import json
from pathlib import Path
import struct
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).parent))
from fc_upload import encode, upload
from msx_upload import encode_msx
import test_fc_upload
import test_msx_scc

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = r"""
const fs = require("fs"), vm = require("vm"), assert = require("assert");
const [site, product] = [process.argv[1], +process.argv[2]];
const {songs: demo} = JSON.parse(fs.readFileSync(process.argv[3]));
const lines = require("readline").createInterface({input: process.stdin})[Symbol.asyncIterator]();
async function ask(request) {
  fs.writeSync(1, JSON.stringify(request) + "\n");
  return JSON.parse((await lines.next()).value);
}
const element = {};
globalThis.document = {getElementById: () => element};
globalThis.$ = () => element;
globalThis.fetch = async url => new Response(fs.readFileSync(site + "/songs/" + url), {headers: {"Content-Type": "application/wasm"}});
const names = ["image", "usb", "smf", "player"];
vm.runInThisContext(names.map(name => fs.readFileSync(`${site}/common/${name}.js`, "utf8").replace('"use strict";', "")).join("\n"));

let refuse = 1; // the first requests after plugging in can fail
const device = {
  productId: product,
  async controlTransferIn({request, value, index}, length) {
    if (refuse && refuse--) return {status: "stall"};
    const reply = await ask({request, value, index, length});
    if (!reply) return {status: "stall"};
    const data = Buffer.from(reply, "base64");
    return {status: "ok", data: new DataView(data.buffer, data.byteOffset, data.length)};
  },
  async controlTransferOut({request, value, index}) {
    await ask({request, value, index, length: 0});
    return {status: "ok"};
  },
  async transferOut(ep, bytes) {
    await ask({bytes: Buffer.from(bytes).toString("base64")});
    return {status: "ok", bytesWritten: bytes.length};
  },
};
const bytes = text => new Uint8Array(Buffer.from(text, "base64"));
const titles = player => player.songs.map(song => song.title);

(async () => {
  let player = await readPlayer(device);
  assert(!player.installed && !player.songs.length);
  const layout = player.layout;

  assert.equal(await installPlayer(device), 0);
  player = await readPlayer(device);
  assert(player.installed && player.active && !player.songs.length && await isCurrent(player));

  await ask({running: true});
  refuse = 5;
  assert.equal(await readPlayer(device), null); // old firmware

  const added = demo.map(([title, composer, bank, smf]) =>
    ({title: playerText(title, 32), composer: playerText(composer, 16), files: {bank: bytes(bank), smf: toFormat0(bytes(smf))}}));
  const steps = [];
  await saveSongs(device, player, added, (done, total, {title}) => steps.push([done, total, title]));
  assert(steps[0][0] === 0 && steps.at(-1)[0] === steps[0][1] && steps.at(-1)[2] === added.at(-1).title);
  assert(steps.every(([done, total], i) => total === steps[0][1] && (!i || done >= steps[i - 1][0])));
  player = await readPlayer(device);
  assert.deepEqual(titles(player), added.map(song => song.title));
  assert.deepEqual(player.songs.map(song => song.composer), added.map(song => song.composer));
  for (const [i, song] of player.songs.entries()) for (const kind of ["bank", "smf"]) {
    const file = added[i].files[kind];
    assert.equal(song[kind + "Size"], file.length);
    const found = await readFlash(device, song[kind] + layout.origin, Math.ceil(file.length / 64) * 64);
    assert.deepEqual(Buffer.from(found.subarray(0, file.length)), Buffer.from(file));
  }

  await ask({directory: true});

  // Delete one, move one and add one that shares a bank.
  const [first, second, third] = player.songs;
  const again = {title: "AGAIN", composer: "", files: {bank: added[0].files.bank, smf: added[2].files.smf.slice()}};
  again.files.smf[again.files.smf.length - 5] ^= 1;
  await saveSongs(device, player, [third, again, first]);
  player = await readPlayer(device);
  assert.deepEqual(titles(player), [third.title, "AGAIN", first.title]);
  assert.equal(player.songs[1].bank, first.bank);
  assert.equal(player.songs[1].smf, second.bank);

  // A game takes over. Its songs stay on the cartridge.
  await ask({game: true});
  player = await readPlayer(device);
  if (product === FC) {
    assert(player.installed && !player.active);
    await startPlayer(device);
  } else {
    assert(!player.installed);
    assert.equal(await installPlayer(device), 3);
  }
  player = await readPlayer(device);
  assert(player.installed && player.active && await isCurrent(player));
  assert.deepEqual(titles(player), [third.title, "AGAIN", first.title]);
  assert(player.songs.every(song => song.bankSize && song.smfSize));

  // Songs beyond the first area share the room with the saves.
  if (product === FC) {
    assert.equal(player.saves, 0);
    await assert.rejects(writeFlash(device, 0xff0000, new Uint8Array(1)));
    await assert.rejects(writeFlash(device, 0x23f000, new Uint8Array(0x1c2000)));
    const extra = {title: "EXTRA", composer: "", files: {bank: added[1].files.bank.slice(), smf: added[1].files.smf.slice()}};
    extra.files.bank[70] ^= 1;
    extra.files.smf[extra.files.smf.length - 5] ^= 1;
    const before = player.songs, area = layout.songs[1];
    layout.songs[1] = Math.max(...before.flatMap(song => [song.bank + song.bankSize, song.smf + song.smfSize].map(roundUp)));
    const full = [];
    for (let i = 0; ; ++i) { // fill what is left between the songs
      const bank = extra.files.bank.slice();
      bank[80] = i;
      full.push({...extra, files: {bank, smf: extra.files.smf}});
      const {songs} = planSongs(layout, [...before, ...full], player.saves);
      if (songs.at(-1).bank >= 0x400000) break;
    }
    await saveSongs(device, player, [...before, ...full]);
    player = await readPlayer(device);
    const high = player.songs.at(-1);
    assert(high.bank + roundUp(high.bankSize) === 0x1000000 || high.smf >= 0x400000);
    assert.equal(player.sector[layout.reserved], 1);
    const found = await readFlash(device, high.bank, Math.ceil(high.bankSize / 64) * 64);
    assert.deepEqual(Buffer.from(found.subarray(0, high.bankSize)), Buffer.from(full.at(-1).files.bank));
    await installPlayer(device); // an update keeps the regions
    player = await readPlayer(device);
    assert.equal(player.sector[layout.reserved], 1);
    await saveSongs(device, player, before);
    player = await readPlayer(device);
    assert.equal(player.sector[layout.reserved], 0);
    layout.songs[1] = area;
  }

  // The firmware refuses its own area, saves and games.
  for (const at of [0x3f000, 0x240000, 0x3c0000])
    await assert.rejects(writeFlash(device, at, new Uint8Array(1)), /Flash|対応/);
  await assert.rejects(writeFlash(device, 0x23f000, new Uint8Array(8192)));
  await assert.rejects(readFlash(device, 0, 64));
  await assert.rejects(readFlash(device, 0x240000, 64));

  // A write that stopped in the directory leaves the copy.
  await ask({damage: layout.base});
  player = await readPlayer(device);
  assert(!player.installed && player.songs.length === 3);
  await installPlayer(device);
  assert.equal((await readPlayer(device)).songs.length, 3);
  await saveSongs(device, await readPlayer(device), []);
  assert((await readPlayer(device)).installed);
  await ask({done: true});
})().catch(err => { console.error(err); process.exit(1); });
"""
UNIT = r"""
const fs = require("fs"), vm = require("vm"), assert = require("assert");
const site = process.argv[1];
globalThis.fetch = async url => new Response(fs.readFileSync(site + "/songs/" + url), {headers: {"Content-Type": "application/wasm"}});
vm.runInThisContext(["image", "smf", "player"].map(name =>
  fs.readFileSync(`${site}/common/${name}.js`, "utf8").replace('"use strict";', "")).join("\n"));
const chunk = (tag, data) => [...Buffer.from(tag), 0, 0, data.length >> 8, data.length & 255, ...data];
const file = (format, ...tracks) => new Uint8Array([...chunk("MThd", [0, format, 0, tracks.length, 0, 96]), ...tracks.flatMap(t => chunk("MTrk", t))]);
const end = [0, 255, 0x2f, 0];
// Running status, a long delta, SysEx and equal times, where the first track goes first.
const a = [0, 255, 6, 1, 65, 0x81, 0, 255, 6, 1, 66, ...end];
const b = [0, 0x90, 60, 100, 0x81, 0, 60, 0, 0, 0xf0, 2, 1, 0xf7, 0, 0xc0, 5, 0x10, 0xff, 0x2f, 0];
const merged = [0, 255, 6, 1, 65, 0, 0x90, 60, 100, 0x81, 0, 255, 6, 1, 66, 0, 0x90, 60, 0, 0, 0xf0, 2, 1, 0xf7, 0, 0xc0, 5, 0x10, 255, 0x2f, 0];
assert.deepEqual([...toFormat0(file(1, a, b))], [...file(0, merged)]);
assert.deepEqual([...toFormat0(file(0, b))], [...file(0, b)]);
assert(hasLoop(toFormat0(file(1, a, b))) && !hasLoop(file(0, b)));
for (const bad of [new Uint8Array(40), file(2, a), file(1, a).slice(0, -6), file(1, [0, 60, 1], b)]) assert.throws(() => toFormat0(bad));
assert.equal(playerText("ＡＢc_d～あ!", 4), "ABC_");

// Full cartridges.
const layout = PLAYERS[FC], bank = new Uint8Array(272384 - 128), smf = new Uint8Array(100);
const songs = n => Array.from({length: n}, (_, i) => {
  const own = bank.slice();
  own[20] = i;
  return {title: "A", composer: "", files: {bank: own, smf}};
});
const plan = planSongs(layout, songs(7));
assert.equal(plan.blobs.length, 8); // one MIDI file for all
assert.equal(plan.free, 0x1f0000 - 7 * 274432 - 4096);
assert.equal(planSongs(layout, songs(8)), null);
// A gap in the middle is used again.
const kept = plan.songs.filter((_, i) => i !== 3), next = planSongs(layout, [...kept, songs(9)[8]]);
assert.equal(next.songs.at(-1).bank, plan.songs[3].bank);
// More songs go down from the end, above the saves.
const spaces = saves => songSpace(layout, saves).slice(1).flat();
assert.deepEqual(spaces(null), []);
assert.deepEqual(spaces(0), [0x500000, 0x1000000]); // room for one save
assert.deepEqual(spaces(5), [0x700000, 0x1000000]); // that is the second region
assert.deepEqual(spaces(7), [0x800000, 0x1000000]);
assert.deepEqual(spaces(0x7ff), [0x1000000, 0x1000000]);
assert.deepEqual(spaces(0xfff), [0x1000000, 0x1000000]);
const more = planSongs(layout, songs(12), 7);
assert.equal(more.blobs.at(-1).at, 0x1000000 - 5 * 274432);
assert.deepEqual([more.regions, more.games], [2, 7]);
assert.equal(more.free, 0x1f0000 - 7 * 274432 - 4096 + 8 * MEGA - 5 * 274432);
assert.equal(planSongs(layout, songs(32), 0xf).games, 1);
assert.equal(planSongs(layout, songs(32), 0x1f), null);
for (const {at, bytes} of more.blobs)
  assert(more.blobs.every(other => other.at === at || other.at >= at + bytes.length || other.at + other.bytes.length <= at));
// Its new place is used again as well.
const rest = more.songs.filter((_, i) => i !== 8);
assert.equal(planSongs(layout, [...rest, songs(13)[12]], 7).songs.at(-1).bank, more.songs[8].bank);
// A full directory changes nothing else in the first sector.
for (const [product, own] of [[FC, [[8, 16], [16, 16 + 48 * 64]]], [MSX, [[0x100, 0x280], [0x3f4, 0x3fc], [0x400, 0x1000]]]]) {
  const layout = PLAYERS[product], image = new Uint8Array(fs.readFileSync(site + "/songs/" + layout.image)).slice(0, SECTOR);
  assert.equal(limitOf(layout, image), 48);
  const songs = Array.from({length: 48}, (_, i) => ({title: "T".repeat(32), composer: "C".repeat(16), bank: 0x500000 + i, smf: 0x600000 + i,
    smfSize: 0xffffff, flags: 255, reverb: 127, crcs: [~i >>> 0, i]}));
  const sector = withSongs(layout, image, songs);
  for (let i = 0; i < SECTOR; ++i) assert(sector[i] === image[i] || own.some(([a, b]) => i >= a && i < b), i);
  songs.forEach((song, i) => {
    const got = layout.read(viewOf(sector), layout.entries + i * 64, i);
    for (const key of Object.keys(got)) assert.deepEqual(got[key], song[key]);
  });
}
assert.equal(limitOf(layout, new Uint8Array(SECTOR)), 32);
(async () => {
  // A page from before a change of the directory does not touch the cartridge.
  await assert.rejects(imageOf({...PLAYERS[MSX], tags: [[0x7f0, "TSCD"]]}), /再読み込み/);
  await assert.rejects(bankImage(new Uint8Array(20000)));
  await assert.rejects(bankImage(Buffer.from("{")));
  const {bank: image, cut} = await bankImage(fs.readFileSync(process.argv[2]));
  assert(!cut);
  assert.deepEqual(Buffer.from((await bankImage(image)).bank), Buffer.from(image));
  const damaged = image.slice();
  damaged[100] ^= 1;
  await assert.rejects(bankImage(damaged));
  process.stdout.write(Buffer.from(image).toString("base64"));
})().catch(err => { console.error(err); process.exit(1); });
"""


def fc_device():
    dev = test_fc_upload.Device()

    def game():
        rom = bytearray(test_fc_upload.image(42))
        upload(dev, *encode(bytes(rom)))
    return dev, dev.ctrl_transfer, lambda data: dev.write(1, data), game


def msx_device():
    dev = test_msx_scc.MsxDevice()
    dev.ctrl_transfer(0, 9, 1, 0, 0)

    def game():
        header, data, *_ = encode_msx((b"AB\x10\x40" + bytes(12) + b"\x32\x00\x50\x32\x00\x90").ljust(131072, b"\x55"), "scc")
        dev.upload(header, data)
    return dev, dev.ctrl_transfer, dev.write, game


def check_directory(dev, product, songs):
    """The directory must have the fields where the players and pack_flash.py have them."""
    sector = bytes(dev.cpu.mem_read(0x14040000, 4096))
    assert sector[8 if product == 0x1617 else 0x3F4] == len(songs)
    for i, (title, composer, bank, smf) in enumerate(songs):
        title, composer = title.upper().encode()[:32], composer.upper().encode()[:16]
        if product == 0x1617:
            entry = sector[0x10 + i * 64:][:64]
            assert entry[:48] == title.ljust(32) + composer.ljust(16) and entry[54:56] == bytes([3, bank[12]])
            at = [int.from_bytes(entry[k:k + 3], "little") for k in (48, 51)]
        else:
            entry = sector[0x400 + i * 64:][:64]
            assert entry[16:] == title.ljust(32, b"\0") + composer.ljust(16, b"\0") and entry[12:14] == bytes([3, bank[12]])
            *at, size = struct.unpack("<3I", entry[:12])
            assert size == len(smf)
            at = [x + 0x40000 for x in at]
        assert dev.cpu.mem_read(0x14000000 + at[0], len(bank)) == bank and dev.cpu.mem_read(0x14000000 + at[1], len(smf)) == smf


def serve(product, make, site, songs, demos):
    dev, control, write, game = make()
    with subprocess.Popen(["node", "-e", SCRIPT, site, str(product), songs], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, text=True) as page:
        for line in page.stdout:
            ask, reply = json.loads(line), None
            if "bytes" in ask:
                write(base64.b64decode(ask["bytes"]))
            elif "game" in ask:
                game()
            elif "running" in ask:
                if product == 0x1617:  # the console starts what was just written
                    dev.cycle(0x5025, 0xA5)
                    image = (Path(site) / "players/fc.bin").read_bytes()
                    assert all(dev.cycle(a) == image[a - 0x6000] for a in range(0x8000, 0x10000, 7))
            elif "directory" in ask:
                check_directory(dev, product, demos)
            elif "damage" in ask:
                dev.cpu.mem_write(0x14000000 + ask["damage"], b"\xff" * 4096)
            elif "done" in ask:
                break
            else:
                kind = 0xC1 if ask["length"] else 0x41
                try:
                    out = control(kind, ask["request"], ask["value"], ask["index"], ask["length"] or (b"" if product == 0x1617 else 0))
                    reply = base64.b64encode(out).decode()
                except AssertionError:
                    assert ask["request"] == 0x58, ask
            page.stdin.write(json.dumps(reply) + "\n")
            page.stdin.flush()
        else:
            page.wait()
            raise AssertionError(f"page code failed for {product:#x}")
        page.stdin.write("null\n")
    assert page.returncode == 0


def main():
    site = str(ROOT / "target/site")
    work = ROOT / "target/test-player-web"
    work.mkdir(parents=True, exist_ok=True)
    spec = importlib.util.spec_from_file_location("packer", ROOT / "examples/msx2-player/pack_flash.py")
    packer = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(packer)
    demos = [packer.make_demo_song_1(), packer.make_demo_song_2(), packer.make_demo_song_3()]
    songs = work / "songs.json"
    songs.write_text(json.dumps({"songs": [[t, c, *(base64.b64encode(x).decode() for x in files)] for t, c, *files in demos]}))

    source = work / "bank.tscbank"
    channel = {"enabled": False, "fm_2op": False, "polyphony": 1, "program": 0}
    source.write_text(json.dumps({"patches": [], "master_vol": 127, "rev_level": 11, "rev_time": 22, "rev_damp": 33,
                                  "rev_predly": 44, "midi_channels": [channel] * 16}) + " " * 4_000_000)  # as large as a real one
    result = subprocess.run(["node", "-e", UNIT, site, str(source)], capture_output=True, text=True)
    assert result.returncode == 0, result.stderr
    image = base64.b64decode(result.stdout)
    assert image[:4] == b"TSCB" and image[12:16] == bytes([11, 22, 33, 44])

    boards = {"fc": (0x1617, fc_device), "msx": (0x1618, msx_device)}
    for name in sys.argv[1:] or boards:
        serve(*boards[name], site, str(songs), demos)
    print("[PASS] MIDI merge, bank conversion, player install, song add/delete/sort, game switch and recovery")


if __name__ == "__main__":
    main()
