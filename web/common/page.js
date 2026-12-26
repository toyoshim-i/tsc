"use strict";
// What the ROM transfer pages share: the file drop, the verdict and the menu of earlier ROMs.

const $ = id => document.getElementById(id);
const file = $("file"), roms = $("roms"), send = $("send"), progress = $("progress"), message = $("message");
const hex = n => n.toString(16).padStart(8,"0");
const NOT_KEPT = "このブラウザには保存できませんでした。ページを閉じるまでは一覧から選べます。";

function rows(list, pairs) {
  list.replaceChildren(...pairs.flatMap(([term, text]) => {
    const dt = document.createElement("dt"), dd = document.createElement("dd");
    dt.textContent = term;
    dd.textContent = text;
    return [dt, dd];
  }));
}
function showVerdict(title, reasons, facts) {
  const ok = !reasons.length;
  $("title").textContent = title;
  $("verdict").textContent = ok ? "対応しています" : "対応していません";
  $("verdict").className = ok ? "" : "no";
  $("reasons").replaceChildren(...reasons.map(text => {
    const li = document.createElement("li");
    li.textContent = text;
    return li;
  }));
  $("reasons").hidden = ok;
  rows($("facts"), facts);
  send.hidden = !ok;
  send.disabled = !navigator.usb;
  $("card").hidden = false;
}
// Returns a function that fills the menu and selects one ROM.
function romMenu(library, open) {
  function show(id = "") {
    const list = library.list("roms");
    roms.replaceChildren(new Option("以前に使った ROM から選ぶ",""),...list.map(rom => new Option(rom.name,rom.id)));
    roms.value = id;
    $("forgetRom").disabled = !id;
    $("history").hidden = !list.length;
  }
  roms.onchange = () => {
    const rom = library.get("roms",roms.value);
    $("forgetRom").disabled = !rom;
    if (rom) open(rom);
  };
  $("forgetRom").onclick = async () => {
    await library.remove("roms",roms.value);
    show();
  };
  return show;
}
function acceptFiles(load) {
  const drop = $("drop");
  file.onchange = () => { load(file.files[0]); file.value = ""; };
  document.ondragover = ev => { ev.preventDefault(); drop.classList.add("over"); };
  document.ondragleave = ev => { if (!ev.relatedTarget) drop.classList.remove("over"); };
  document.ondrop = ev => {
    ev.preventDefault();
    drop.classList.remove("over");
    load(ev.dataTransfer.files[0]);
  };
}
// The music player as a ROM without a file. Returns a function that shows or hides its note.
function playerPreset(product, select) {
  const note = shown => { $("presetNote").hidden = !shown; };
  $("preset").onclick = () => {
    if (file.disabled) return;
    roms.value = "";
    $("forgetRom").disabled = true;
    progress.hidden = true;
    if (navigator.usb) message.textContent = "";
    showVerdict("TSC-16 音楽プレイヤー", [], [["マッパー", "TSC-16（このカートリッジ専用）"], ["本体", PLAYERS[product].name]]);
    select();
    note(true);
  };
  return note;
}
