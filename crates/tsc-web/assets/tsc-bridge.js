// Browser bridge for TSC-16 Web: AudioWorklet (Aun wasm32), Web MIDI, and File I/O.
(function () {
  let ctx = null;
  let node = null;
  let starting = false;
  let running = false;
  let actualSr = 48000;
  let voiceMask = 0;
  let smfWorkletBlock = 0;
  let smfWorkletPlaying = false;
  let pendingQueue = [];
  let lastError = "";

  async function startAudio() {
    if (running) {
      if (ctx && ctx.state === "suspended") {
        await ctx.resume();
      }
      return true;
    }
    if (starting) return false;
    starting = true;
    lastError = "";
    try {
      const AudioCtx = window.AudioContext || window.webkitAudioContext;
      ctx = new AudioCtx({ sampleRate: 48000, latencyHint: "interactive" });
      actualSr = ctx.sampleRate;
      await ctx.audioWorklet.addModule("./tsc-worklet.js");
      const resp = await fetch("./tsc-synth.wasm", { cache: "no-store" });
      if (!resp.ok) throw new Error("Failed to fetch tsc-synth.wasm (" + resp.status + ")");
      const wasmBytes = await resp.arrayBuffer();

      node = new AudioWorkletNode(ctx, "tsc16-processor", {
        numberOfInputs: 0,
        numberOfOutputs: 1,
        outputChannelCount: [2],
      });
      node.port.onmessage = (ev) => {
        const msg = ev.data;
        if (msg.type === "mask") {
          voiceMask = msg.mask | 0;
        } else if (msg.type === "smfPos") {
          smfWorkletBlock = msg.block | 0;
          smfWorkletPlaying = !!msg.playing;
        } else if (msg.type === "error") {
          lastError = msg.message || "Worklet error";
          console.error("[TSC-16 Worklet]", lastError);
        }
      };
      node.port.postMessage({ type: "init", wasmBytes }, [wasmBytes]);
      node.connect(ctx.destination);
      if (ctx.state === "suspended") {
        await ctx.resume();
      }
      for (const item of pendingQueue) {
        node.port.postMessage(item.msg, item.transfer || []);
      }
      pendingQueue = [];
      running = true;
      return true;
    } catch (e) {
      lastError = String(e);
      console.error("[TSC-16 Audio]", e);
      return false;
    } finally {
      starting = false;
    }
  }

  function postWorklet(msg, transfer) {
    if (node) {
      node.port.postMessage(msg, transfer || []);
    } else {
      pendingQueue.push({ msg, transfer });
    }
  }

  window.tscAudio = {
    start() {
      startAudio();
    },
    isRunning() {
      return running && ctx && ctx.state === "running";
    },
    getSampleRate() {
      return actualSr;
    },
    getVoiceMask() {
      return voiceMask;
    },
    getError() {
      return lastError;
    },
    sendRegs(u32Array) {
      if (!u32Array || u32Array.length === 0) return;
      const copy = new Uint32Array(u32Array);
      postWorklet({ type: "regs", data: copy }, [copy.buffer]);
    },
    sendBulk(target, addr, u8Array) {
      if (!u8Array || u8Array.length === 0) return;
      const copy = new Uint8Array(u8Array);
      postWorklet({ type: "bulk", target: target | 0, addr: addr | 0, bytes: copy }, [copy.buffer]);
    },
    smfLoad(streamU32, anoU32, stateRegsU32, durationBlocks, endBlocks, startBlock, playing, looping) {
      const stream = new Uint32Array(streamU32 || 0);
      const ano = new Uint32Array(anoU32 || 0);
      const stateRegs = new Uint32Array(stateRegsU32 || 0);
      smfWorkletBlock = startBlock | 0;
      smfWorkletPlaying = !!playing;
      postWorklet(
        {
          type: "smfLoad",
          stream,
          ano,
          stateRegs,
          durationBlocks: durationBlocks | 0,
          endBlocks: endBlocks | 0,
          startBlock: startBlock | 0,
          playing: !!playing,
          looping: !!looping,
        },
        [stream.buffer, ano.buffer, stateRegs.buffer]
      );
    },
    smfPlay() {
      smfWorkletPlaying = true;
      postWorklet({ type: "smfPlay" });
    },
    smfPause() {
      smfWorkletPlaying = false;
      postWorklet({ type: "smfPause" });
    },
    smfStop() {
      smfWorkletPlaying = false;
      smfWorkletBlock = 0;
      postWorklet({ type: "smfStop" });
    },
    smfSeek(block, stateRegsU32) {
      const stateRegs = new Uint32Array(stateRegsU32 || 0);
      smfWorkletBlock = block | 0;
      postWorklet({ type: "smfSeek", block: block | 0, stateRegs }, [stateRegs.buffer]);
    },
    smfSetLoop(looping) {
      postWorklet({ type: "smfLoop", looping: !!looping });
    },
    smfGetBlock() {
      return smfWorkletBlock;
    },
    smfIsPlaying() {
      return smfWorkletPlaying;
    },
  };

  // Web MIDI input queue
  const midiQueue = [];
  let midiInputs = 0;
  let midiState = "unavailable";

  function bindMidiInputs(access) {
    midiInputs = 0;
    for (const input of access.inputs.values()) {
      midiInputs++;
      input.onmidimessage = (ev) => {
        const d = ev.data;
        if (!d || d.length === 0) return;
        const b0 = d[0] || 0;
        const b1 = d.length > 1 ? d[1] : 0;
        const b2 = d.length > 2 ? d[2] : 0;
        midiQueue.push((b0 << 16) | (b1 << 8) | b2);
      };
    }
    midiState = midiInputs > 0 ? midiInputs + " MIDI In" : "No MIDI";
  }

  if (navigator.requestMIDIAccess) {
    midiState = "Init...";
    navigator.requestMIDIAccess({ sysex: false }).then(
      (access) => {
        bindMidiInputs(access);
        access.onstatechange = () => bindMidiInputs(access);
      },
      () => {
        midiState = "MIDI Denied";
      }
    );
  }

  window.tscMidi = {
    status() {
      return midiState;
    },
    drain() {
      if (midiQueue.length === 0) return new Uint32Array(0);
      const out = new Uint32Array(midiQueue);
      midiQueue.length = 0;
      return out;
    },
  };

  // File I/O helpers (Blob download + <input type="file">)
  const fileResults = [];

  window.tscFiles = {
    downloadBytes(filename, u8Array, mime) {
      const blob = new Blob([new Uint8Array(u8Array)], { type: mime || "application/octet-stream" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = filename;
      document.body.appendChild(a);
      a.click();
      a.remove();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
    },
    pickFile(kind, slot, accept) {
      const input = document.createElement("input");
      input.type = "file";
      input.accept = accept || "";
      input.onchange = () => {
        const file = input.files && input.files[0];
        if (!file) return;
        const reader = new FileReader();
        reader.onload = () => {
          fileResults.push({
            kind,
            slot,
            name: file.name,
            bytes: new Uint8Array(reader.result),
          });
        };
        reader.readAsArrayBuffer(file);
      };
      input.click();
    },
    takeResult() {
      return fileResults.length > 0 ? fileResults.shift() : null;
    },
  };

  // External HTML SMF Player bar & whole-page .mid Drag & Drop bridge
  const smfCommands = [];
  let smfSeeking = false;
  let smfDurSec = 0;
  let lastStateKey = "";
  let lastTimeStr = "";

  function fmtTime(sec) {
    const t = Math.max(0, Math.floor(sec || 0));
    const m = Math.floor(t / 60);
    const s = t % 60;
    return m + ":" + (s < 10 ? "0" + s : String(s));
  }

  function enqueueMidiFile(file) {
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      smfCommands.push({
        kind: "load",
        name: file.name,
        bytes: new Uint8Array(reader.result),
        value: 0,
      });
    };
    reader.readAsArrayBuffer(file);
  }

  function bindSmfDom() {
    const loadBtn = document.getElementById("smf_load");
    const playBtn = document.getElementById("smf_play");
    const stopBtn = document.getElementById("smf_stop");
    const seekEl = document.getElementById("smf_seek");
    const loopBtn = document.getElementById("smf_loop");
    const pcBtn = document.getElementById("smf_pc");
    const autoBtn = document.getElementById("smf_autoroute");
    const overlay = document.getElementById("smf_drop_overlay");
    if (!loadBtn) return;

    loadBtn.addEventListener("click", () => {
      const input = document.createElement("input");
      input.type = "file";
      input.accept = ".mid,.midi,audio/midi";
      input.onchange = () => {
        if (input.files && input.files[0]) enqueueMidiFile(input.files[0]);
      };
      input.click();
    });

    playBtn.addEventListener("click", () => {
      smfCommands.push({ kind: "togglePlay", name: "", bytes: new Uint8Array(0), value: 0 });
    });

    stopBtn.addEventListener("click", () => {
      smfCommands.push({ kind: "stop", name: "", bytes: new Uint8Array(0), value: 0 });
    });

    seekEl.addEventListener("pointerdown", () => { smfSeeking = true; });
    seekEl.addEventListener("pointerup", () => { smfSeeking = false; });
    seekEl.addEventListener("change", () => { smfSeeking = false; });
    seekEl.addEventListener("input", () => {
      if (smfDurSec > 0) {
        const sec = (Number(seekEl.value) / 1000.0) * smfDurSec;
        smfCommands.push({ kind: "seek", name: "", bytes: new Uint8Array(0), value: sec });
      }
    });

    loopBtn.addEventListener("click", () => {
      smfCommands.push({ kind: "toggleLoop", name: "", bytes: new Uint8Array(0), value: 0 });
    });

    pcBtn.addEventListener("click", () => {
      smfCommands.push({ kind: "togglePc", name: "", bytes: new Uint8Array(0), value: 0 });
    });

    autoBtn.addEventListener("click", () => {
      smfCommands.push({ kind: "autoRoute", name: "", bytes: new Uint8Array(0), value: 0 });
    });

    const chBox = document.getElementById("smf_ch_buttons");
    const chAllBtn = document.getElementById("smf_ch_all");
    if (chBox) {
      for (let ch = 0; ch < 16; ch++) {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "smf-ch-btn on unused";
        btn.dataset.ch = String(ch);
        btn.textContent = String(ch + 1);
        btn.title = "Ch " + (ch + 1) + " — Click: Mute, Shift/Right-Click: Solo";
        btn.addEventListener("click", (ev) => {
          const kind = ev.shiftKey ? "soloCh" : "toggleCh";
          smfCommands.push({ kind, name: "", bytes: new Uint8Array(0), value: ch });
        });
        btn.addEventListener("contextmenu", (ev) => {
          ev.preventDefault();
          smfCommands.push({ kind: "soloCh", name: "", bytes: new Uint8Array(0), value: ch });
        });
        chBox.appendChild(btn);
      }
    }
    if (chAllBtn) {
      chAllBtn.addEventListener("click", () => {
        smfCommands.push({ kind: "unmuteAll", name: "", bytes: new Uint8Array(0), value: 0 });
      });
    }

    // Whole-page drag & drop for .mid / .midi files
    let dragDepth = 0;
    const hasFiles = (ev) =>
      ev.dataTransfer && Array.from(ev.dataTransfer.types || []).includes("Files");

    window.addEventListener("dragenter", (ev) => {
      if (!hasFiles(ev)) return;
      ev.preventDefault();
      dragDepth++;
      if (overlay) overlay.classList.add("active");
    });
    window.addEventListener("dragover", (ev) => {
      if (!hasFiles(ev)) return;
      ev.preventDefault();
      ev.dataTransfer.dropEffect = "copy";
    });
    window.addEventListener("dragleave", (ev) => {
      if (!hasFiles(ev)) return;
      dragDepth = Math.max(0, dragDepth - 1);
      if (dragDepth === 0 && overlay) overlay.classList.remove("active");
    });
    window.addEventListener("drop", (ev) => {
      dragDepth = 0;
      if (overlay) overlay.classList.remove("active");
      const files = ev.dataTransfer && ev.dataTransfer.files;
      if (!files || files.length === 0) return;
      const midiFile = Array.from(files).find((f) => /\.(mid|midi)$/i.test(f.name));
      if (midiFile) {
        ev.preventDefault();
        ev.stopPropagation();
        enqueueMidiFile(midiFile);
      }
    }, true);
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", bindSmfDom);
  } else {
    bindSmfDom();
  }

  window.tscSmf = {
    takeCommand() {
      return smfCommands.length > 0 ? smfCommands.shift() : null;
    },
    setState(loaded, name, playing, looping, applyPc, missingCh, posSec, durSec, usedChCount, usedChMask, chMask, errMsg) {
      smfDurSec = durSec || 0;
      const key = [loaded, name, playing, looping, applyPc, missingCh, usedChCount, usedChMask, chMask, errMsg].join("|");
      if (key !== lastStateKey) {
        lastStateKey = key;
        const nameEl = document.getElementById("smf_name");
        const playBtn = document.getElementById("smf_play");
        const stopBtn = document.getElementById("smf_stop");
        const seekEl = document.getElementById("smf_seek");
        const loopBtn = document.getElementById("smf_loop");
        const pcBtn = document.getElementById("smf_pc");
        const autoBtn = document.getElementById("smf_autoroute");
        const statusEl = document.getElementById("smf_status");
        if (!nameEl) return;

        if (loaded) {
          nameEl.textContent = name;
          nameEl.title = name + " (" + usedChCount + " ch)";
          nameEl.classList.remove("empty");
        } else {
          nameEl.textContent = "Drop a .mid file anywhere on this page";
          nameEl.title = "";
          nameEl.classList.add("empty");
        }
        playBtn.disabled = !loaded;
        stopBtn.disabled = !loaded;
        seekEl.disabled = !loaded;
        autoBtn.disabled = !loaded;

        playBtn.textContent = playing ? "⏸" : "▶";
        playBtn.classList.toggle("playing", !!playing);
        playBtn.classList.toggle("primary", !playing);
        loopBtn.setAttribute("aria-pressed", looping ? "true" : "false");
        pcBtn.setAttribute("aria-pressed", applyPc ? "true" : "false");
        autoBtn.classList.toggle("warn", !!(loaded && missingCh));
        autoBtn.title = missingCh
          ? "Some channels in this MIDI are disabled in ROUTING — click to auto-allocate 16 voices"
          : "Auto-allocate TSC-16's 16 voices across this MIDI's active channels";
        if (statusEl) statusEl.textContent = errMsg || "";

        const chBox = document.getElementById("smf_ch_buttons");
        if (chBox) {
          const btns = chBox.children;
          for (let ch = 0; ch < btns.length && ch < 16; ch++) {
            const used = loaded && ((usedChMask >> ch) & 1) !== 0;
            const enabled = ((chMask >> ch) & 1) !== 0;
            btns[ch].classList.toggle("unused", !used);
            btns[ch].classList.toggle("on", enabled);
            btns[ch].classList.toggle("muted", !enabled);
          }
        }
      }

      const timeStr = fmtTime(posSec) + " / " + fmtTime(durSec);
      if (timeStr !== lastTimeStr) {
        lastTimeStr = timeStr;
        const timeEl = document.getElementById("smf_time");
        if (timeEl) timeEl.textContent = timeStr;
      }

      if (!smfSeeking && durSec > 0) {
        const seekEl = document.getElementById("smf_seek");
        if (seekEl) {
          const v = Math.max(0, Math.min(1000, Math.round((posSec / durSec) * 1000)));
          if (Number(seekEl.value) !== v) seekEl.value = String(v);
        }
      }
    },
  };

  // IndexedDB persistence for User Library banks (USER 1, USER 2, ...)
  let loadedLibraryJson = null;
  let libDb = null;

  function openLibDb() {
    return new Promise((resolve) => {
      if (!window.indexedDB) { resolve(null); return; }
      const req = indexedDB.open("tsc16_library", 1);
      req.onupgradeneeded = () => {
        const db = req.result;
        if (!db.objectStoreNames.contains("kv")) db.createObjectStore("kv");
      };
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => resolve(null);
    });
  }

  openLibDb().then((db) => {
    libDb = db;
    if (!db) return;
    try {
      const tx = db.transaction("kv", "readonly");
      const req = tx.objectStore("kv").get("user_library_v3");
      req.onsuccess = () => {
        if (typeof req.result === "string") loadedLibraryJson = req.result;
      };
    } catch (_) {}
  });

  window.tscLibrary = {
    takeLoaded() {
      if (loadedLibraryJson === null) return null;
      const out = loadedLibraryJson;
      loadedLibraryJson = null;
      return out;
    },
    save(json) {
      if (!libDb) return;
      try {
        const tx = libDb.transaction("kv", "readwrite");
        tx.objectStore("kv").put(json, "user_library_v3");
      } catch (_) {}
    },
  };
})();
