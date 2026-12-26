"use strict";
// The sequencer on the cartridge plays Standard MIDI Files of format 0.

// Merge the tracks of a format 1 file into one. Format 0 files stay as they are.
function toFormat0(bytes) {
  const bad = () => { throw Error("MIDI ファイル（SMF）として読めません。"); };
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const tag = at => String.fromCharCode(...bytes.subarray(at, at + 4));
  if (bytes.length < 22 || tag(0) !== "MThd" || view.getUint32(4) < 6) bad();
  const format = view.getUint16(8), division = view.getUint16(12);
  if (format > 1) throw Error("フォーマット 2 の MIDI ファイルには対応していません。");
  if (!division || division >= 0x8000) throw Error("SMPTE 時間の MIDI ファイルには対応していません。");
  const tracks = [];
  for (let at = 8 + view.getUint32(4); at + 8 <= bytes.length;) {
    const size = view.getUint32(at + 4), end = at + 8 + size;
    if (end > bytes.length) bad();
    if (tag(at) === "MTrk") tracks.push(bytes.subarray(at + 8, end));
    at = end;
  }
  if (!tracks.length) bad();
  if (tracks.length === 1) return smfFile(division, tracks[0]);

  const events = []; // {time, data with its status byte}
  let last = 0;
  for (const track of tracks) {
    let at = 0, time = 0, running = 0;
    const byte = () => at < track.length ? track[at++] : bad();
    const number = () => {
      let value = 0;
      for (let i = 0; i < 4; ++i) {
        const b = byte();
        value = value << 7 | b & 127;
        if (b < 128) return value;
      }
      return bad();
    };
    while (at < track.length) {
      time += number();
      last = Math.max(last, time);
      let status = track[at] >= 128 ? byte() : running;
      if (status < 128) bad();
      if (status < 240) {
        running = status;
        const data = [status, byte()];
        if (status >> 4 !== 12 && status >> 4 !== 13) data.push(byte());
        events.push({time, data});
        continue;
      }
      const start = at, type = status === 255 ? byte() : 0, end = number() + at;
      if (end > track.length) bad();
      if (status === 255 && type === 0x2f) break;
      events.push({time, data: [status, ...track.subarray(start, end)]});
      at = end;
    }
  }
  events.sort((a, b) => a.time - b.time); // stable, so tracks keep their order
  const out = [];
  let time = 0;
  const put = (now, data) => {
    const delta = now - time;
    for (let shift = 21; shift > 0; shift -= 7) if (delta >> shift) out.push(delta >> shift & 127 | 128);
    out.push(delta & 127);
    for (const b of data) out.push(b);
    time = now;
  };
  for (const event of events) put(event.time, event.data);
  put(last, [255, 0x2f, 0]);
  return smfFile(division, out);
}
function smfFile(division, track) {
  const file = new Uint8Array(22 + track.length), view = new DataView(file.buffer);
  file.set([77, 84, 104, 100, 0, 0, 0, 6, 0, 0, 0, 1]);
  view.setUint16(12, division);
  file.set([77, 84, 114, 107], 14);
  view.setUint32(18, track.length);
  file.set(track, 22);
  return file;
}
// Markers named A and B enclose the part to repeat.
function hasLoop(smf) {
  const marker = name => smf.some((b, i) => b === 255 && smf[i + 1] === 6 && smf[i + 2] === 1 && smf[i + 3] === name);
  return marker(65) && marker(66);
}
