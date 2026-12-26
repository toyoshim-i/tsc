"use strict";
// WebUSB transfer of a ROM image to a TSC-16 cartridge (protocol TSC1).

const VENDOR = 0x16c0;

async function claim(device) {
  await device.open();
  if (!device.configuration) await device.selectConfiguration(1);
  await device.claimInterface(0);
}
async function connect(...products) {
  const device = await navigator.usb.requestDevice({filters:products.map(productId => ({vendorId:VENDOR,productId}))});
  try { await claim(device); }
  catch (err) {
    await device.close().catch(() => {});
    throw err;
  }
  return device;
}
// `progressed` gets the number of bytes that the cartridge has.
async function transfer(device, header, data, progressed = () => {}) {
  const progress = $("progress"), message = $("message");
  progress.max = data.length;
  progress.value = 0;
  progress.hidden = !data.length;
  const request = {requestType:"vendor", recipient:"interface", value:0, index:0};
  async function status() {
    const result = await device.controlTransferIn({...request, request:0x51}, 12);
    if (result.status !== "ok" || result.data.byteLength !== 12 || result.data.getUint32(0,true) !== 0x31435354)
      throw Error("TSC-16 の転送プロトコルを確認できません（応答: " + result.status + " " +
        [...new Uint8Array(result.data?.buffer || 0)].map(x => x.toString(16).padStart(2,"0")).join("") + "）。");
    const state = result.data.getUint32(4,true), count = result.data.getUint32(8,true);
    return {state, count};
  }
  function check(state) {
    if (state === 4) throw Error("セーブ領域がいっぱいです。使わないセーブか、音楽プレイヤーの曲を減らしてください。");
    if (state === 3) throw Error("Flash 書き込みまたは CRC 検証に失敗しました。");
  }
  async function waitFor(expected, bytes) {
    const deadline = Date.now() + 5000;
    do {
      const {state,count} = await status();
      if (state === expected && count === bytes) return;
      check(state);
      await new Promise(resolve => setTimeout(resolve, 25));
    } while (Date.now() < deadline);
    throw Error("カートリッジの応答がタイムアウトしました。");
  }
  async function write(bytes) {
    const result = await device.transferOut(1, bytes);
    if (result.status !== "ok" || result.bytesWritten !== bytes.length) throw Error("USB 転送が中断されました。");
  }
  // The first request after plugging in can fail. Say so if it keeps failing.
  for (let retry = 0;; ++retry) {
    try { await status(); break; }
    catch (err) {
      if (retry === 4) throw err;
      console.warn("status request", retry, err);
      await new Promise(resolve => setTimeout(resolve, 200));
    }
  }
  if ((await device.controlTransferOut({...request,request:0x52})).status !== "ok") throw Error("転送を開始できません。");
  await write(header);
  // The cartridge is done with an empty transfer at once.
  if (data.length) try { await waitFor(1,0); }
  catch (err) {
    if ((await status()).state === 3) throw Error("カートリッジのファームウェアがこの ROM に対応していません。新しい版に更新してください。");
    throw err;
  }
  for (let i = 0; i < data.length; i += 4096) {
    await write(data.subarray(i,i+4096));
    const {state,count} = await status();
    check(state);
    progress.value = count;
    progressed(count);
    message.textContent = "転送中 " + Math.floor(count / 1024) + " / " + data.length/1024 + " KiB";
  }
  await waitFor(2,data.length);
  progress.value = data.length;
  progressed(data.length);
}

// Turn a cartridge that holds a game into a USB-MIDI synth until the next power-on.
const MIDI_READY = "USB の再接続後に MIDI 出力先を選択してください。";
async function enterMidi(device) {
  if (device.configuration.interfaces.length > 1)
    throw Error("MIDI 端子があります。ROM 転送直後は本体の電源を切り、USB を挿し直してから切り替えてください。");
  const result = await device.controlTransferOut({requestType:"vendor", recipient:"interface", request:0x55, value:0, index:0});
  if (result.status !== "ok") throw Error("本体の電源を切ってから再試行してください。");
}
