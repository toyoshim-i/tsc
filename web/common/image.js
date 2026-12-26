"use strict";
// Shared by the ROM inspection of every page, and by the tests in Node.js.
function crc32(...parts) {
  let crc = -1;
  for (const bytes of parts) for (const byte of bytes) {
    crc ^= byte;
    for (let i = 0; i < 8; ++i) crc = (crc >>> 1) ^ ((crc & 1) ? 0xedb88320 : 0);
  }
  return ~crc >>> 0;
}
const kib = bytes => bytes % 1024 ? bytes + " バイト" : bytes / 1024 + " KiB";

if (typeof module !== "undefined") module.exports = {crc32, kib};
