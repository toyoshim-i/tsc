"use strict";
if (typeof module !== "undefined") Object.assign(globalThis, require("../common/image.js"));
// iNES / NES 2.0 / Disk System inspection and conversion to the cartridge's USB image.
// tools/fc_upload.py implements the same rules. tools/test_fc_web.py compares them.

const MAPPERS = {
  0: "NROM", 1: "MMC1", 2: "UxROM", 3: "CNROM", 4: "MMC3", 5: "MMC5", 7: "AxROM", 9: "MMC2", 10: "MMC4",
  11: "Color Dreams", 13: "CPROM", 15: "100-in-1", 16: "Bandai FCG", 18: "Jaleco SS88006", 19: "Namco 163",
  21: "VRC4a/c", 22: "VRC2a", 23: "VRC2b/4e", 24: "VRC6a", 25: "VRC4b/d", 26: "VRC6b", 30: "UNROM 512",
  32: "Irem G-101", 33: "Taito TC0190", 34: "BNROM/NINA-001", 48: "Taito TC0690", 64: "RAMBO-1", 65: "Irem H3001",
  66: "GxROM", 67: "Sunsoft-3", 68: "Sunsoft-4", 69: "Sunsoft FME-7/5B", 70: "Bandai 74161", 71: "Camerica",
  72: "Jaleco JF-17", 73: "VRC3", 75: "VRC1", 76: "Namco 109", 78: "Irem 74161", 79: "NINA-003/006",
  80: "Taito X1-005", 82: "Taito X1-017", 85: "VRC7", 87: "Jaleco 74139", 88: "Namco 118", 89: "Sunsoft-2",
  92: "Jaleco JF-19", 93: "Sunsoft-2", 94: "UN1ROM", 95: "Namco 118", 97: "Irem TAM-S1", 99: "VS. System",
  105: "NES-EVENT", 118: "TxSROM", 119: "TQROM", 140: "Jaleco JF-11/14", 152: "Bandai 74161", 154: "Namco 118",
  159: "Bandai FCG", 180: "UNROM", 184: "Sunsoft-1", 185: "CNROM", 206: "Namco 118 / DxROM", 210: "Namco 175/340",
  228: "Action 52", 232: "Camerica Quattro",
};
// Maximum PRG and CHR ROM sizes in KiB.
// NROM runs as a CNROM whose CHR banks are all alike.
const SUPPORTED = {0: [32, 8], 1: [256, 128], 2: [256, 8], 3: [32, 512], 4: [256, 256], 19: [256, 256], 24: [256, 256], 26: [256, 256],
  69: [256, 256]};

// Returns the header fields, plus why the cartridge cannot run the image.
function inspect(rom) {
  if (rom.length < 16 || rom[0] !== 78 || rom[1] !== 69 || rom[2] !== 83 || rom[3] !== 26)
    return {valid: false, reasons: ["NES ファイル（iNES / NES 2.0 形式）ではありません。"]};
  const f6 = rom[6], f7 = rom[7], nes2 = (f7 & 12) === 8;
  // Old tools wrote text over bytes 7 to 15, so byte 7 means nothing there.
  const junk = !nes2 && rom.subarray(12, 16).some(x => x !== 0);
  const kind = junk ? 0 : f7 & 3;
  const size = (low, high, unit) => high === 15 ? 2 ** (low >> 2) * ((low & 3) * 2 + 1) : ((high << 8) | low) * unit;
  const prg = size(rom[4], nes2 ? rom[9] & 15 : 0, 16384), chr = size(rom[5], nes2 ? rom[9] >> 4 : 0, 8192);
  const mapper = (f6 >> 4) | (junk ? 0 : f7 & 240) | (nes2 ? (rom[8] & 15) << 8 : 0);
  const sub = nes2 ? rom[8] >> 4 : 0;
  const shift = n => n ? 64 << n : 0;
  const ram = nes2 ? shift(rom[10] & 15) + shift(rom[10] >> 4) : 0;
  const chrRam = nes2 ? shift(rom[11] & 15) + shift(rom[11] >> 4) : chr ? 0 : 8192;
  const info = {valid: true, format: nes2 ? "NES 2.0" : "iNES", mapper, sub, name: MAPPERS[mapper] || "",
    prg, chr, ram, chrRam, vertical: !!(f6 & 1), battery: !!(f6 & 2), four: !!(f6 & 8), pal: nes2 && (rom[12] & 3) === 1,
    offset: 16 + (f6 & 4 ? 512 : 0)};
  const why = info.reasons = [], limit = SUPPORTED[mapper], power = n => (n & (n - 1)) === 0;
  if (kind) why.push("VS. System・PlayChoice-10 などのアーケード用 ROM です。");
  if (!limit) why.push(`マッパー ${mapper}${info.name ? "（" + info.name + "）" : ""}には対応していません。`);
  if (f6 & 4) why.push("トレーナー付きの ROM には対応していません。");
  if (info.four) why.push("4 画面 VRAM の ROM には対応していません。");
  if (limit) {
    if (mapper === 1 && sub === 5) why.push("PRG を固定した MMC1（SEROM 系）には対応していません。");
    if (mapper === 4 && sub === 1) why.push("MMC6 には対応していません。");
    // Submappers 4 and 5 have louder sound. Without PRG RAM the battery keeps the chip RAM.
    if (mapper === 19 && nes2 && ![0, 2, 3].includes(sub)) why.push("Namco 163 は、サブマッパー 2 と 3（または指定なし）だけに対応しています。");
    if (mapper === 19 && nes2 && info.battery && !ram) why.push("Namco 163 の内蔵 RAM へのセーブには対応していません。");
    const noRam = [0, 2, 3].includes(mapper);
    if (noRam && info.battery) why.push(`${info.name} ではバッテリーセーブを使えません。`);
    if (prg > limit[0] * 1024) why.push(`PRG ROM が ${kib(prg)} です。このマッパーで使えるのは ${limit[0]} KiB までです。`);
    else if (prg < 16384 || !power(prg)) why.push(`PRG ROM のサイズ（${kib(prg)}）には対応していません。`);
    if (chr > limit[1] * 1024) why.push(`CHR ROM が ${kib(chr)} です。このマッパーで使えるのは ${limit[1]} KiB までです。`);
    else if (chr && (chr < 8192 || !power(chr))) why.push(`CHR ROM のサイズ（${kib(chr)}）には対応していません。`);
    if (ram > (noRam ? 0 : 8192)) why.push(`PRG RAM が ${kib(ram)} 必要です。${noRam ? "このマッパーでは使えません。" : "使えるのは 8 KiB までです。"}`);
    if (chr ? chrRam : chrRam !== 8192) why.push(`CHR RAM の構成（${kib(chrRam)}）には対応していません。`);
  }
  if (rom.length !== info.offset + prg + chr)
    why.push(`ファイルサイズがヘッダーと一致しません（${(info.offset + prg + chr).toLocaleString()} バイトのはずが ${rom.length.toLocaleString()} バイト）。`);
  return info;
}

// Repeat smaller images to 32 KiB of PRG and CHR. CHR RAM starts cleared.
// With `keepRam` the cartridge saves the console's own RAM (NROM and CNROM).
function encode(rom, info, keepRam = false) {
  const p = Math.max(32768, info.prg), c = Math.max(32768, info.chr), split = 16 + info.prg;
  const data = new Uint8Array(p + c), header = new Uint8Array(64);
  for (let i = 0; i < p; i += info.prg) data.set(rom.subarray(16, split), i);
  for (let i = p; info.chr && i < data.length; i += info.chr) data.set(rom.subarray(split), i);
  header.set([84, 83, 67, 49, info.mapper || 3, (info.vertical ? 0 : 1) + (info.battery || keepRam ? 2 : 0) + (info.chr ? 0 : 4)]);
  if (p > 32768 || c > 32768) header.set([p / 16384, c / 8192], 6);
  return sign(header, data, info.battery || keepRam);
}

// `saves`: the cartridge can keep saves for this image.
function sign(header, data, saves) {
  const key = crc32(header.subarray(4, 8), data);
  new DataView(header.buffer).setUint32(8, key, true);
  return {data, header, key, saves};
}

// A Disk System side holds 65,500 bytes and goes out in 64 KiB.
const SIDE = 65500, LABEL = [1, ...[..."*NINTENDO-HVC*"].map(c => c.charCodeAt(0))];
const starts = (bytes, at, magic) => magic.every((x, i) => bytes[at + i] === x);
// NMI, RESET and IRQ vectors of the BIOS.
const VECTORS = [0x8b, 0xe1, 0x24, 0xee, 0xc7, 0xe1];
// The 8 KiB BIOS from a plain dump or from the end of PRG in an iNES file, or null.
function findBios(bytes) {
  if (bytes.length === 8192 && bytes[8191] >= 0xe0) return bytes;
  const end = 16 + bytes[4] * 16384;
  return starts(bytes, 0, [78, 69, 83, 26]) && end > 16 && end <= bytes.length && starts(bytes, end - 6, VECTORS)
    ? bytes.subarray(end - 8192, end) : null;
}
const isDisk = bytes => starts(bytes, 0, [70, 68, 83, 26]) || starts(bytes, 0, LABEL);

function inspectDisk(bytes) {
  const offset = bytes[0] === 70 ? 16 : 0, sides = (bytes.length - offset) / SIDE, reasons = [];
  if (!Number.isInteger(sides) || !sides) reasons.push("ディスクイメージのサイズが 65,500 バイトの倍数ではありません。");
  else if (sides > 4) reasons.push(`ディスクが ${sides} 面あります。使えるのは 4 面までです。`);
  else for (let i = 0; i < sides; ++i)
    if (!starts(bytes, offset + i * SIDE, LABEL)) reasons.push(`${i + 1} 面目がディスクシステムの形式ではありません。`);
  return {offset, sides, reasons};
}

// Without a disk the BIOS waits for one.
function encodeDisk(bios, bytes, info = {offset: 0, sides: 0}) {
  const data = new Uint8Array(8192 + info.sides * 65536), header = new Uint8Array(64);
  data.set(bios);
  for (let i = 0; i < info.sides; ++i)
    data.set(bytes.subarray(info.offset + i * SIDE, info.offset + (i + 1) * SIDE), 8192 + i * 65536);
  header.set([84, 83, 67, 49, 20, 0, info.sides * 4, 1]);
  return sign(header, data, info.sides > 0);
}

if (typeof module !== "undefined") module.exports = {inspect, encode, findBios, isDisk, inspectDisk, encodeDisk};
