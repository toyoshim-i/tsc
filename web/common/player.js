"use strict";
// The music player of the TSC-16 and its songs on a cartridge.
//
// The player image starts with a directory of up to 32 songs. Each song has a
// sound bank (.tscbnk) and a MIDI file elsewhere in the Flash. A copy of the
// sector with the directory lets the songs outlive a damaged or missing player.
// docs/fc-cartridge-spec.md and docs/msx-cartridge-spec.md describe the USB requests.

const SECTOR = 4096, MAX_SONGS = 32, TITLE = 32, COMPOSER = 16, MEGA = 1 << 20;
const FC = 0x1617, MSX = 0x1618;
// Offsets from the start of the chip, or from the image if named so.
const PLAYERS = {
  [FC]: {
    name: "ファミコン", image: "../players/fc.bin", base: 0x40000, copy: 0x4f000, songs: [0x50000, 0x240000], kept: 0x50000,
    count: 8, check: 12, entries: 0x10, build: 0x1ffc, tags: [[0, "TSC16FC\0"]], origin: 0,
    read: (view, at) => ({
      title: text(view, at, TITLE), composer: text(view, at + 32, COMPOSER),
      bank: view.getUint32(at + 48, true) & 0xffffff, smf: view.getUint32(at + 51, true) & 0xffffff,
      flags: view.getUint8(at + 54), reverb: view.getUint8(at + 55),
      crcs: [view.getUint32(at + 56, true), view.getUint32(at + 60, true)],
    }),
    write(view, at, song) {
      putText(view, at, song.title, TITLE, 32);
      putText(view, at + 32, song.composer, COMPOSER, 32);
      view.setUint32(at + 48, song.bank, true);
      view.setUint32(at + 51, song.smf, true);
      view.setUint8(at + 54, song.flags);
      view.setUint8(at + 55, song.reverb);
      song.crcs.forEach((crc, i) => view.setUint32(at + 56 + i * 4, crc, true));
    },
    // The player shows this in place of a title.
    empty(view) { putText(view, 0x10, "NO SONGS", TITLE + COMPOSER, 32); },
  },
  // A game overwrites the first songs of a packed ROM, but nothing above 4 MiB.
  [MSX]: {
    name: "MSX", image: "../players/msx.bin", base: 0x40000, copy: 0x400000, songs: [0x401000, 0x1000000], kept: 0x400000,
    count: 0x7f4, check: 0x7f8, entries: 0x800, build: 0x7e0, tags: [[0x10, "TSC16MSX"], [0x7f0, "TSCD"]], origin: 0x40000,
    read: (view, at, i) => ({
      title: text(view, at + 16, TITLE), composer: text(view, at + 48, COMPOSER),
      bank: view.getUint32(at, true), smf: view.getUint32(at + 4, true),
      flags: view.getUint8(at + 12), reverb: view.getUint8(at + 13),
      crcs: [view.getUint32(0x600 + i * 8, true), view.getUint32(0x604 + i * 8, true)],
    }),
    write(view, at, song, i) {
      view.setUint32(at, song.bank, true);
      view.setUint32(at + 4, song.smf, true);
      view.setUint32(at + 8, song.smfSize, true);
      view.setUint8(at + 12, song.flags);
      view.setUint8(at + 13, song.reverb);
      putText(view, at + 16, song.title, TITLE, 0);
      putText(view, at + 48, song.composer, COMPOSER, 0);
      song.crcs.forEach((crc, j) => view.setUint32(0x600 + i * 8 + j * 4, crc, true));
    },
    empty() {},
  },
};
const OLD_FIRMWARE = "カートリッジのファームウェアが古いため、楽曲管理を使えません。新しい版に更新してください。";

const viewOf = bytes => new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
const text = (view, at, size) =>
  Array.from({length: size}, (_, i) => String.fromCharCode(view.getUint8(at + i))).join("").replace(/\0.*/s, "").trimEnd();
function putText(view, at, value, size, fill) {
  for (let i = 0; i < size; ++i) view.setUint8(at + i, i < value.length ? value.charCodeAt(i) : fill);
}
// The players have capital letters, digits and the ASCII symbols between them.
const playerText = (value, size) =>
  value.normalize("NFKC").toUpperCase().replace(/[^\x20-\x5f]/g, "").trim().slice(0, size).trim();
const roundUp = size => Math.ceil(size / SECTOR) * SECTOR;
const checkOf = (layout, sector) => {
  const copy = sector.slice();
  copy.fill(0, layout.check, layout.check + 4);
  return crc32(copy);
};

const vendorRequest = (request, value, index = 0) => ({requestType: "vendor", recipient: "interface", request, value, index});
// The active image, or null if the firmware has no song requests. Zero is the player.
async function activeImage(device) {
  // The first requests after plugging in can fail in any way, so only a
  // firmware that keeps refusing this one is an old one.
  const seen = [];
  for (let retry = 0;; ++retry) {
    let problem;
    try {
      const {status, data} = await device.controlTransferIn(vendorRequest(0x59, 0), 8);
      if (status === "ok" && data.byteLength === 8 && data.getUint32(0, true) === 0x31465354) return data.getUint32(4, true);
      problem = status;
      seen.push(status + (data ? " " + [...new Uint8Array(data.buffer, data.byteOffset, data.byteLength)].map(x => x.toString(16).padStart(2, "0")).join("") : ""));
    } catch (err) { problem = err; seen.push(err.message); }
    if (retry === 4) {
      if (seen.every(text => text.startsWith("stall"))) return null;
      throw Error(`カートリッジから正しい応答がありません。USB を挿し直してください。（応答: ${seen.join(" / ")}）`);
    }
    await new Promise(resolve => setTimeout(resolve, 200));
  }
}
async function readFlash(device, at, size) {
  const out = new Uint8Array(size);
  for (let i = 0; i < size; i += 64) {
    const block = (at + i) / 64;
    const {status, data} = await device.controlTransferIn(vendorRequest(0x58, block & 0xffff, block >> 16 << 8), 64);
    if (status !== "ok" || data.byteLength !== 64) throw Error("カートリッジの内容を読み出せませんでした。");
    out.set(new Uint8Array(data.buffer, data.byteOffset, 64), i);
  }
  return out;
}
function writeFlash(device, at, bytes) {
  const data = new Uint8Array(roundUp(bytes.length)).fill(255), header = new Uint8Array(64), view = viewOf(header);
  data.set(bytes);
  putText(view, 0, "TSF1", 4);
  [at, data.length, crc32(data)].forEach((x, i) => view.setUint32(4 + i * 4, x, true));
  view.setUint32(16, crc32(header.subarray(0, 16)), true);
  return transfer(device, header, data);
}

// Sizes come from the files themselves, so directories from other tools work too.
const bankSize = view => view.getUint32(0, true) === 0x42435354 && view.getUint32(8, true) <= 262144
  ? 0x2440 + view.getUint32(8, true) : 0;
const smfSize = view => view.getUint32(0) === 0x4d546864 && view.getUint32(14) === 0x4d54726b && view.getUint32(18) < MEGA
  ? 22 + view.getUint32(18) : 0;
async function readSongs(device, layout, sector) {
  const view = viewOf(sector), songs = [];
  for (let i = 0; i < Math.min(view.getUint8(layout.count), MAX_SONGS); ++i) {
    const song = layout.read(view, layout.entries + i * 64, i);
    const size = async (offset, measure) => {
      const at = offset + layout.origin;
      if (at % 64 || at < layout.base || at + 64 > layout.songs[1]) return 0;
      const bytes = measure(viewOf(await readFlash(device, at, 64)));
      return at + bytes <= layout.songs[1] ? bytes : 0;
    };
    songs.push({...song, bankSize: await size(song.bank, bankSize), smfSize: await size(song.smf, smfSize)});
  }
  return songs;
}
// What is on the cartridge. The songs of the copy count if there is no player.
async function readPlayer(device) {
  const layout = PLAYERS[device.productId], active = await activeImage(device);
  if (active === null) return null;
  const tagged = sector => layout.tags.every(([at, tag]) => text(viewOf(sector), at, tag.length) === tag.replace("\0", "")
    && sector[layout.count] <= MAX_SONGS);
  const sector = await readFlash(device, layout.base, SECTOR);
  // Tools other than this page leave the check at zero.
  const check = viewOf(sector).getUint32(layout.check, true);
  if (tagged(sector) && (!check || check === checkOf(layout, sector))) {
    const word = viewOf(await readFlash(device, layout.base + (layout.build & ~63), 64));
    return {layout, sector, installed: true, active: active === 0, build: word.getUint32(layout.build & 63, true),
      songs: await readSongs(device, layout, sector)};
  }
  const copy = await readFlash(device, layout.copy, SECTOR);
  const usable = tagged(copy) && viewOf(copy).getUint32(layout.check, true) === checkOf(layout, copy);
  const songs = usable ? await readSongs(device, layout, copy) : [];
  return {layout, sector: null, installed: false, active: false, build: 0,
    songs: songs.filter(song => song.bankSize && song.smfSize
      && Math.min(song.bank, song.smf) + layout.origin >= layout.kept)};
}
// The first sector of a player with these songs.
function withSongs(layout, first, songs) {
  const sector = first.slice(0, SECTOR), view = viewOf(sector);
  sector.fill(0, layout.entries, layout.entries + MAX_SONGS * 64);
  sector[layout.count] = songs.length;
  if (!songs.length) layout.empty(view);
  songs.forEach((song, i) => layout.write(view, layout.entries + i * 64, song, i));
  view.setUint32(layout.check, checkOf(layout, sector), true);
  return sector;
}

// Find room for the new songs. Songs with the same bank share it.
// Returns the directory and the files to write, or null if they do not fit.
function planSongs(layout, songs) {
  const used = [], blobs = [], known = new Map(), [first, end] = layout.songs;
  const share = (kind, crc, size, offset) => { if (crc && size) known.set([kind, crc, size].join(), offset); };
  for (const song of songs) if (!song.files) {
    used.push([song.bank + layout.origin, song.bankSize], [song.smf + layout.origin, song.smfSize]);
    share("bank", song.crcs[0], song.bankSize, song.bank);
    share("smf", song.crcs[1], song.smfSize, song.smf);
  }
  const place = (kind, bytes, crc) => {
    const key = [kind, crc, bytes.length].join();
    if (known.has(key)) return known.get(key);
    let at = first;
    for (const [from, size] of used.sort((a, b) => a[0] - b[0])) {
      if (from >= at + roundUp(bytes.length)) break;
      at = Math.max(at, roundUp(from + size));
    }
    if (at + roundUp(bytes.length) > end) return null;
    used.push([at, bytes.length]);
    blobs.push({at, bytes});
    known.set(key, at - layout.origin);
    return at - layout.origin;
  };
  const list = songs.map(song => {
    if (!song.files) return song;
    const {bank, smf} = song.files, crcs = [crc32(bank), crc32(smf)];
    return {title: song.title, composer: song.composer, crcs, bank: place("bank", bank, crcs[0]), smf: place("smf", smf, crcs[1]),
      bankSize: bank.length, smfSize: smf.length, flags: hasLoop(smf) ? 3 : 1, reverb: Math.min(127, bank[12])};
  });
  if (list.some(song => song.bank === null || song.smf === null)) return null;
  // Room that is left, in whole sectors.
  let at = first, free = 0;
  for (const [from, size] of used.sort((a, b) => a[0] - b[0])) {
    free += Math.max(0, Math.floor(from / SECTOR) * SECTOR - at);
    at = Math.max(at, roundUp(from + size));
  }
  return {songs: list, blobs, free: free + Math.max(0, end - at)};
}
async function writeDirectory(device, layout, first, songs) {
  const sector = withSongs(layout, first, songs);
  await writeFlash(device, layout.copy, sector);
  await writeFlash(device, layout.base, sector);
}
// Make these the songs of the installed player. New ones hold their files.
// The directory never names a file that is not complete.
async function saveSongs(device, player, songs) {
  const {layout, sector} = player, plan = planSongs(layout, songs);
  if (songs.length > MAX_SONGS) throw Error(`曲は ${MAX_SONGS} 曲までです。`);
  if (!plan) throw Error("カートリッジの空きが足りません。使わない曲を削除してください。");
  const kept = songs.filter(song => !song.files);
  if (plan.blobs.length && kept.length < player.songs.length) await writeDirectory(device, layout, sector, kept);
  for (const {at, bytes} of plan.blobs) await writeFlash(device, at, bytes);
  await writeDirectory(device, layout, sector, plan.songs);
}

const imageOf = async layout => {
  const response = await fetch(layout.image, {cache: "no-cache"});
  if (!response.ok) throw Error("プレイヤーのデータを取得できませんでした。");
  return new Uint8Array(await response.arrayBuffer());
};
const isCurrent = async player =>
  player.build === viewOf(await imageOf(player.layout)).getUint32(player.layout.build, true);
// Start the player of the Famicom cartridge instead of the last game.
async function startPlayer(device) {
  const header = new Uint8Array(64);
  putText(viewOf(header), 0, "TSC1", 4);
  viewOf(header).setUint32(8, crc32(new Uint8Array(4)), true);
  await transfer(device, header, new Uint8Array(0));
}
// Write the player and keep the songs that are on the cartridge.
async function installPlayer(device) {
  const layout = PLAYERS[device.productId], player = await readPlayer(device), image = await imageOf(layout);
  if (device.productId === FC && !player) throw Error(OLD_FIRMWARE);
  if (player) {
    const sector = withSongs(layout, image, player.songs);
    image.set(sector);
    if (player.songs.length) await writeFlash(device, layout.copy, sector);
  }
  if (device.productId === FC) {
    await writeFlash(device, layout.base, image);
    if (!player.active) await startPlayer(device);
  } else {
    const header = new Uint8Array(64);
    putText(viewOf(header), 0, "TSC1", 4);
    viewOf(header).setUint16(6, image.length / 8192, true);
    viewOf(header).setUint32(8, crc32(header.subarray(4, 8), image), true);
    await transfer(device, header, image);
  }
  return player ? player.songs.length : 0;
}

let converter;
// A .tscbnk file, or a .tscbank file converted to one. `cut` tells that some samples did not fit.
async function bankImage(bytes) {
  let cut = false;
  if (bytes[0] === 0x7b || bytes[0] === 0xef) {
    converter ||= WebAssembly.instantiateStreaming(fetch("../players/bank.wasm", {cache: "no-cache"})).then(({instance}) => instance.exports);
    converter.catch(() => { converter = null; });
    const wasm = await converter;
    const at = wasm.reserve(bytes.length); // may replace memory.buffer
    new Uint8Array(wasm.memory.buffer, at, bytes.length).set(bytes);
    const result = wasm.convert();
    if (result === 1) throw Error("音色バンク（.tscbank）として読めません。");
    cut = result === 2;
    bytes = new Uint8Array(wasm.memory.buffer, wasm.result(), wasm.size());
  }
  const size = bytes.length < 0x2440 ? 0 : bankSize(viewOf(bytes));
  const crc = size ? viewOf(bytes).getUint32(60, true) : 0; // zero stands for none
  if (!size || size > bytes.length || (crc && crc !== crc32(bytes.subarray(64, size))))
    throw Error("音色バンク（.tscbnk・.tscbank）として読めません。");
  return {bank: bytes.slice(0, size), cut}; // some files are padded
}
