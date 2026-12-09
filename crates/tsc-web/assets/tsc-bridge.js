// Browser bridge for TSC-16 Web: AudioWorklet (Aun wasm32), Web MIDI, and File I/O.
(function () {
  let ctx = null;
  let node = null;
  let starting = false;
  let running = false;
  let actualSr = 48000;
  let voiceMask = 0;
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
})();
