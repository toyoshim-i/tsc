"use strict";
// Reverb and pan of the stereo jack. They go with the ROM, outside its CRC, and also act on a running game.

const PAN_PRESETS = [
  {id: "standard", name: "標準（L 4 2 1 3 5 R）", values: [64, 51, 77, 38, 90, 45, 64, 83]},
  {id: "wide", name: "ワイド", values: [64, 42, 86, 19, 109, 29, 64, 99]},
  {id: "bass", name: "ベース中央", values: [48, 80, 64, 35, 64, 42, 64, 86]},
  {id: "mono", name: "モノラル", values: [64, 64, 64, 64, 64, 64, 64, 64]},
];
const PAN_CENTER = 64;
const REQUEST_REVERB = 0x56, REQUEST_PAN = 0x5a;

function formatPan(value) {
  const percent = Math.round((value - PAN_CENTER) * 100 / PAN_CENTER);
  return percent ? (percent < 0 ? "L" : "R") + Math.abs(percent) : "C";
}

// Fills #audio. The library needs a "pans" kind for the user's own sets.
function audioPanel(library, product, note = "") {
  $("audio").innerHTML = `
<p><label>ステレオ端子のリバーブ
<select id="reverb"><option value="0">なし</option><option value="1">弱</option><option value="2">中</option><option value="3">強</option></select></label></p>
<div class="pan-box">
<h3>ステレオ端子の疑似ステレオ（パン）</h3>
<div class="pan-row">
<select id="panPreset" aria-label="パンのプリセットまたはユーザーセット"></select>
<button id="deletePan" type="button" class="local">削除</button>
</div>
<div class="pan-row">
<input id="panName" type="text" maxlength="40" placeholder="ユーザーセット名" aria-label="ユーザーセット名">
<button id="savePan" type="button" class="local">保存</button>
</div>
<div id="panChannels"></div>
<p class="pan-note">各チャンネルの定位を L〜C〜R で調整できます（スライダーをダブルクリックで中央に戻ります）。リバーブとパンの設定は ROM と一緒に保存します。起動中のゲームでは、USB をつないだまま変えると、その場で試せます。</p>
</div>`;
  $("audio").querySelector(".pan-note").append(note);
  const reverb = $("reverb"), preset = $("panPreset"), name = $("panName");
  const pan = PAN_PRESETS[0].values.slice();
  const channels = pan.map((_, i) => {
    const row = document.createElement("div"), label = document.createElement("label");
    const slider = document.createElement("input"), out = document.createElement("output");
    row.className = "pan-ch";
    Object.assign(slider, {id: "panCh" + i, type: "range", min: 0, max: 2 * PAN_CENTER});
    label.htmlFor = slider.id;
    slider.oninput = () => { setPan(i, +slider.value); showPresets(); sendLive(); };
    slider.ondblclick = () => { slider.value = PAN_CENTER; slider.oninput(); };
    row.append(label, slider, out);
    $("panChannels").append(row);
    return {row, label, slider, out};
  });

  const live = new Map(); // changes that the cartridge has not received
  let busy = false;
  function setPan(i, value) {
    pan[i] = value;
    channels[i].slider.value = value;
    channels[i].out.textContent = formatPan(value);
    live.set("pan" + i, {request: REQUEST_PAN, value: i << 8 | value});
  }
  // Only for a cartridge that the user has already permitted.
  async function sendLive() {
    if (busy) return;
    busy = true;
    let device;
    try {
      if (!navigator.usb || send.disabled) return;
      device = (await navigator.usb.getDevices()).find(d => d.vendorId === VENDOR && d.productId === product && !d.opened);
      if (!device) return;
      await claim(device);
      while (live.size) {
        const batch = [...live.values()];
        live.clear();
        for (const change of batch)
          if ((await device.controlTransferOut({requestType: "vendor", recipient: "interface", index: 0, ...change})).status !== "ok") return;
      }
      message.textContent = "起動中のゲームに反映しました。保存するには転送してください。";
    } catch (err) { console.warn("live audio", err); }
    finally {
      live.clear();
      if (device?.opened) await device.close().catch(() => {});
      busy = false;
    }
  }
  reverb.onchange = () => {
    live.set("reverb", {request: REQUEST_REVERB, value: +reverb.value});
    sendLive();
  };

  const allSets = () => [...PAN_PRESETS, ...library.list("pans")];
  const userSet = () => library.get("pans", preset.value);
  function showPresets(id = allSets().find(set => set.values.every((value, i) => value === pan[i]))?.id || "") {
    const group = (label, sets) => {
      const el = document.createElement("optgroup");
      el.label = label;
      el.append(...sets.map(set => new Option(set.name, set.id)));
      return el;
    };
    const users = library.list("pans");
    preset.replaceChildren(group("プリセット", PAN_PRESETS), ...(users.length ? [group("ユーザーセット", users)] : []),
      ...(id ? [] : [new Option("カスタム（未保存）", "")]));
    preset.value = id;
    $("deletePan").disabled = !userSet();
    if (userSet()) name.value = userSet().name;
  }
  preset.onchange = () => {
    const set = allSets().find(set => set.id === preset.value);
    if (!set) return;
    set.values.forEach((value, i) => setPan(i, value));
    showPresets(set.id);
    sendLive();
  };
  $("savePan").onclick = async () => {
    const title = name.value.trim(), values = pan.slice();
    if (!title) { message.textContent = "ユーザーセット名を入力してください。"; name.focus(); return; }
    const old = library.list("pans").find(set => set.name === title), id = old?.id || crypto.randomUUID();
    const kept = await library.put("pans", {id, name: title, time: Date.now(), values});
    showPresets();
    message.textContent = `ユーザーセット「${title}」を${old ? "上書き" : ""}保存しました。${kept ? "" : NOT_KEPT}`;
  };
  $("deletePan").onclick = async () => {
    const set = userSet();
    if (!set || !confirm(`ユーザーセット「${set.name}」を削除しますか？`)) return;
    await library.remove("pans", set.id);
    name.value = "";
    showPresets();
    message.textContent = `ユーザーセット「${set.name}」を削除しました。`;
  };

  pan.forEach((value, i) => setPan(i, value));
  live.clear();
  showPresets();
  library.ready.then(() => showPresets());
  return {
    // One label per channel, or null for a channel that the ROM does not have. No labels hide the panel.
    show(labels) {
      $("audio").hidden = !labels;
      labels?.forEach((text, i) => {
        channels[i].row.hidden = !text;
        channels[i].label.textContent = text;
      });
    },
    // The transfer header with these settings. The CRC does not cover them, so the save key stays the same.
    header(plain) {
      const header = plain.slice();
      if ($("audio").hidden) return header;
      header[12] = +reverb.value;
      pan.forEach((value, i) => header[16 + i] = value + 1);
      return header;
    },
  };
}
