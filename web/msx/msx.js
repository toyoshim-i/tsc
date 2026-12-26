"use strict";
if (typeof module !== "undefined") Object.assign(globalThis, require("../common/image.js"));
// MSX ROM inspection and conversion to the cartridge's USB image.
// tools/msx_upload.py implements the same rules. tools/test_msx_web.py compares them.

const MAPPERS = {ascii8: "ASCII 8K", konami4: "コナミ（SCC なし）", scc: "コナミ SCC", ascii16: "ASCII 16K"};
// What the firmware runs. Images up to 32 KiB need no mapper and run as ASCII8.
const SUPPORTED = {ascii8: 0, konami4: 1, scc: 2};
const MAX_SIZE = 2 << 20;
// Address of a bank register -> mappers that have it there.
const REGISTERS = {
  0x5000: ["scc"], 0x9000: ["scc"], 0xb000: ["scc"],
  0x8000: ["konami4"], 0xa000: ["konami4"],
  0x6800: ["ascii8"], 0x7800: ["ascii8"], 0x77ff: ["ascii16"],
  0x6000: ["konami4", "ascii8", "ascii16"],
  0x7000: ["scc", "ascii8", "ascii16"],
};

const startsAt = (rom, at, text) => [...text].every((c, i) => rom[at + i] === c.charCodeAt(0));

// Guess from the bank registers that the code writes with LD (nn),A. ROM files do not name their mapper.
function guessMapper(rom) {
  if (rom.length <= 32768) return "ascii8";
  for (let i = 0; i <= 504; ++i) if (startsAt(rom, i, "TSC16MSX")) return "ascii8";
  const votes = {scc: 0, konami4: 0, ascii8: 0, ascii16: 0};
  for (let i = 0; i + 2 < rom.length; ++i)
    if (rom[i] === 0x32) for (const mapper of REGISTERS[rom[i + 1] | rom[i + 2] << 8] || []) votes[mapper]++;
  // ASCII8 shares two registers with ASCII16. Without its own ones it loses the tie.
  if (votes.ascii8) votes.ascii8--;
  const best = Math.max(...Object.values(votes));
  return best ? Object.keys(votes).findLast(mapper => votes[mapper] === best) : null;
}

// Returns the guess, the mapper to use and why the cartridge cannot run the image.
function inspect(rom, chosen = "") {
  const reasons = [], info = {valid: false, reasons};
  if (!rom.length || rom.length > MAX_SIZE)
    reasons.push(`ROM のサイズ（${kib(rom.length)}）には対応していません。使えるのは 2 MiB までです。`);
  else if (startsAt(rom, 0, "AB")) {
    info.valid = true;
    info.large = rom.length > 32768;
    info.guess = guessMapper(rom);
    info.mapper = chosen || info.guess;
    if (!info.mapper) reasons.push("マッパーを判定できませんでした。分かる場合は下で選んでください。");
    else if (!(info.mapper in SUPPORTED)) reasons.push(`マッパー（${MAPPERS[info.mapper]}）には対応していません。`);
  } else if (startsAt(rom, 0x4000, "AB"))
    reasons.push("0000h から始まる ROM には対応していません。カートリッジが使えるのは 4000h〜BFFFh だけです。");
  else reasons.push("MSX のカートリッジ ROM ではありません（先頭に AB がありません）。");
  return info;
}

// Fill whole banks, and repeat small images over the 32 KiB that the cartridge covers.
function encode(rom, info) {
  const size = Math.ceil(rom.length / 8192) * 8192, data = new Uint8Array(Math.max(size, 32768)).fill(255);
  for (let i = 0; i + size <= data.length; i += size) data.set(rom, i);
  const header = new Uint8Array(64), view = new DataView(header.buffer);
  header.set([84, 83, 67, 49, SUPPORTED[info.mapper]]);
  view.setUint16(6, data.length / 8192, true);
  view.setUint32(8, crc32(header.subarray(4, 8), data), true);
  return {header, data};
}

if (typeof module !== "undefined") module.exports = {inspect, encode};
