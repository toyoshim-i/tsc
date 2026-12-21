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
        ctx.resume().catch(() => {});
      }
      return true;
    }
    if (starting) {
      if (ctx && ctx.state === "suspended") {
        ctx.resume().catch(() => {});
      }
      return false;
    }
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
      for (const item of pendingQueue) {
        node.port.postMessage(item.msg, item.transfer || []);
      }
      pendingQueue = [];
      running = true;
      if (ctx.state === "suspended") {
        ctx.resume().catch(() => {});
      }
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
    sendMidi(u32Array) {
      if (!u32Array || u32Array.length === 0) return;
      const copy = new Uint32Array(u32Array);
      postWorklet({ type: "midi", data: copy }, [copy.buffer]);
    },
    sendBankMeta(headerU8, metaU8, programsU8, masterVol, applyRouting) {
      const header = new Uint8Array(headerU8);
      const meta = new Uint8Array(metaU8);
      const programs = new Uint8Array(programsU8);
      postWorklet(
        { type: "bank", header, meta, programs, masterVol: masterVol | 0, applyRouting: !!applyRouting },
        [header.buffer, meta.buffer, programs.buffer]
      );
    },
    sendAudition(prog, note, vel, keyOn) {
      postWorklet({ type: "audition", prog: prog | 0, note: note | 0, vel: vel | 0, keyOn: !!keyOn });
    },
    sendBulk(target, addr, u8Array) {
      if (!u8Array || u8Array.length === 0) return;
      const copy = new Uint8Array(u8Array);
      postWorklet({ type: "bulk", target: target | 0, addr: addr | 0, bytes: copy }, [copy.buffer]);
    },
    smfLoad(streamU32, anoU32, stateRegsU32, durationBlocks, endBlocks, loopStartBlocks, loopEndBlocks, startBlock, playing, looping) {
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
          loopStartBlocks: loopStartBlocks | 0,
          loopEndBlocks: loopEndBlocks | 0,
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

  // Web MIDI input queue & output registry
  const midiQueue = [];
  let midiInputs = 0;
  let midiState = "unavailable";
  let midiAccess = null;
  let midiSysexEnabled = false;
  let selectedSmfOutput = "wasm";
  let bankSending = false;
  let syxAckWaiter = null;

  function updateSendBankButton() {
    const btn = document.getElementById("smf_send_bank");
    if (!btn) return;
    const hasOut = !!getSelectedMidiOutput();
    btn.disabled = !hasOut || !midiSysexEnabled || bankSending;
    if (!hasOut) {
      btn.title = "Select a Web MIDI output (FM-1, Pico 2 or FC) to enable SysEx bank transfer";
    } else if (!midiSysexEnabled) {
      btn.title = "Browser SysEx permission is required for bank transfer";
    } else if (bankSending) {
      btn.title = "Transferring ROM BANK...";
    } else {
      btn.title = "Send current ROM BANK (TSC16.BNK) to the selected synth via USB-MIDI SysEx";
    }
  }

  function getSelectedMidiOutput() {
    if (!midiAccess || !selectedSmfOutput || !selectedSmfOutput.startsWith("midi:")) return null;
    const id = selectedSmfOutput.slice(5);
    return midiAccess.outputs.get(id) || null;
  }

  function refreshMidiOutputs() {
    const sel = document.getElementById("smf_out");
    if (!sel) return;
    const prev = selectedSmfOutput;
    while (sel.options.length > 1) sel.remove(1);
    let foundPrev = prev === "wasm";
    if (midiAccess) {
      for (const output of midiAccess.outputs.values()) {
        if (output.state === "disconnected") continue;
        const val = "midi:" + output.id;
        const opt = document.createElement("option");
        opt.value = val;
        opt.textContent = "MIDI: " + (output.name || output.id);
        sel.appendChild(opt);
        if (val === prev) foundPrev = true;
      }
    }
    if (!foundPrev) {
      midiOutStop();
      selectedSmfOutput = "wasm";
      sel.value = "wasm";
      smfCommands.push({ kind: "setOutput", name: "wasm", bytes: new Uint8Array(0), value: 0 });
    } else {
      sel.value = prev;
    }
    updateSendBankButton();
  }

  function bindMidiInputs(access) {
    midiAccess = access;
    midiInputs = 0;
    for (const input of access.inputs.values()) {
      midiInputs++;
      input.onmidimessage = (ev) => {
        const d = ev.data;
        if (!d || d.length === 0) return;
        // Intercept TSC-16 SysEx ACK frames: F0 7D 54 53 7F <cmd> <status> [seq_lo seq_hi] F7
        if (d[0] === 0xf0 && d.length >= 8 && d[1] === 0x7d && d[2] === 0x54 && d[3] === 0x53 && d[4] === 0x7f) {
          if (syxAckWaiter) syxAckWaiter(d);
          return;
        }
        if (d[0] === 0xf0) return;
        const b0 = d[0] || 0;
        const b1 = d.length > 1 ? d[1] : 0;
        const b2 = d.length > 2 ? d[2] : 0;
        midiQueue.push((b0 << 16) | (b1 << 8) | b2);
      };
    }
    midiState = midiInputs > 0 ? midiInputs + " MIDI In" : "No MIDI";
    refreshMidiOutputs();
  }

  function setTransferStatus(msg, isError) {
    const statusEl = document.getElementById("smf_status");
    if (!statusEl) return;
    statusEl.textContent = msg || "";
    statusEl.style.color = isError ? "#f87171" : "#4ade80";
  }

  function pack7Bit(rawSlice) {
    const out = [];
    for (let i = 0; i < rawSlice.length; i += 7) {
      let hi = 0;
      const chunkLen = Math.min(7, rawSlice.length - i);
      const hiPos = out.length;
      out.push(0);
      for (let k = 0; k < chunkLen; k++) {
        const b = rawSlice[i + k];
        if (b & 0x80) hi |= (1 << k);
        out.push(b & 0x7f);
      }
      out[hiPos] = hi;
    }
    return out;
  }

  function sendSysExAndWaitAck(out, frame, expectCmd, timeoutMs) {
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        if (syxAckWaiter) syxAckWaiter = null;
        reject(new Error("SysEx ACK timeout (cmd 0x" + expectCmd.toString(16) + ")"));
      }, timeoutMs || 3000);
      syxAckWaiter = (d) => {
        if (d[5] !== expectCmd || d[d.length - 1] !== 0xf7) return;
        if (expectCmd === 2 && d[6] === 0 &&
            (d.length !== 10 || d[7] !== frame[5] || d[8] !== frame[6])) return;
        syxAckWaiter = null;
        clearTimeout(timer);
        resolve(d);
      };
      try {
        out.send(frame);
      } catch (e) {
        clearTimeout(timer);
        syxAckWaiter = null;
        reject(e);
      }
    });
  }

  async function sendBankSysEx(bnkU8) {
    if (bankSending) return;
    const out = getSelectedMidiOutput();
    if (!out) {
      setTransferStatus("No Web MIDI output selected", true);
      return;
    }
    if (!midiSysexEnabled) {
      setTransferStatus("SysEx permission denied", true);
      return;
    }
    const bytes = new Uint8Array(bnkU8 || 0);
    if (bytes.length < 9280) {
      setTransferStatus("Invalid bank image", true);
      return;
    }
    bankSending = true;
    updateSendBankButton();
    midiOutPause();
    try {
      setTransferStatus("Sending bank 0%...", false);
      const len = bytes.length;
      const beginFrame = [
        0xf0, 0x7d, 0x54, 0x53, 0x01,
        len & 0x7f, (len >>> 7) & 0x7f, (len >>> 14) & 0x7f, (len >>> 21) & 0x7f, (len >>> 28) & 0x0f,
        0xf7,
      ];
      const beginAck = await sendSysExAndWaitAck(out, beginFrame, 0x01, 4000);
      if (beginAck[6] !== 0) {
        throw new Error("Device rejected bank BEGIN (code " + beginAck[6] + ")");
      }

      const CHUNK = 512;
      const totalChunks = Math.ceil(len / CHUNK);
      for (let seq = 0; seq < totalChunks; seq++) {
        const off = seq * CHUNK;
        const slice = bytes.subarray(off, Math.min(off + CHUNK, len));
        const packed = pack7Bit(slice);
        const frame = [0xf0, 0x7d, 0x54, 0x53, 0x02, seq & 0x7f, (seq >>> 7) & 0x7f, ...packed, 0xf7];
        const ack = await sendSysExAndWaitAck(out, frame, 0x02, 4000);
        if (ack[6] !== 0) {
          throw new Error("DATA error at chunk " + seq + " (code " + ack[6] + ")");
        }
        if ((seq & 3) === 0 || seq + 1 === totalChunks) {
          const pct = Math.round(((seq + 1) / totalChunks) * 100);
          setTransferStatus("Sending bank " + pct + "%...", false);
        }
      }

      setTransferStatus("Committing bank...", false);
      const commitAck = await sendSysExAndWaitAck(out, [0xf0, 0x7d, 0x54, 0x53, 0x03, 0xf7], 0x03, 6000);
      if (commitAck[6] !== 0) {
        throw new Error("Bank CRC/load failed (code " + commitAck[6] + ")");
      }
      setTransferStatus("Bank sent to " + (out.name || "device") + " (" + (len / 1024).toFixed(1) + " KiB)", false);
    } catch (err) {
      console.error("[TSC-16 SysEx Bank]", err);
      setTransferStatus(String(err.message || err), true);
    } finally {
      bankSending = false;
      updateSendBankButton();
    }
  }

  // Hardware-timestamped Web MIDI Output SMF sequencer (100 ms lookahead via MIDIOutput.send)
  let moEvents = null; // Float64Array [timeSec, status, d1, d2, ...]
  let moDurationSec = 0;
  let moLoopStartSec = 0;
  let moLoopEndSec = 0;
  let moPlaying = false;
  let moLooping = true;
  let moStartPerfMs = 0;
  let moPosSec = 0;
  let moCursor = 0;
  let moTimer = null;

  function moSendRaw(out, st, d1, d2, tsMs) {
    const hi = st & 0xf0;
    const msg = (hi === 0xc0 || hi === 0xd0) ? [st & 0xff, d1 & 0x7f] : [st & 0xff, d1 & 0x7f, d2 & 0x7f];
    try {
      if (tsMs !== undefined) out.send(msg, tsMs);
      else out.send(msg);
    } catch (_) {}
  }

  function moSendAllNotesOff(out) {
    if (!out) return;
    try {
      if (typeof out.clear === "function") out.clear();
    } catch (_) {}
    for (let ch = 0; ch < 16; ch++) {
      moSendRaw(out, 0xb0 | ch, 123, 0);
    }
  }

  function moSendStateTriples(out, stateBytes) {
    if (!out || !stateBytes || stateBytes.length < 3) return;
    for (let i = 0; i + 2 < stateBytes.length; i += 3) {
      moSendRaw(out, stateBytes[i], stateBytes[i + 1], stateBytes[i + 2]);
    }
  }

  function moSeekCursor(targetSec) {
    if (!moEvents) { moCursor = 0; return; }
    let idx = 0;
    const len = moEvents.length;
    while (idx + 3 < len && moEvents[idx] < targetSec) idx += 4;
    moCursor = idx;
  }

  function moTick() {
    if (!moPlaying || !moEvents) return;
    const out = getSelectedMidiOutput();
    if (!out) {
      midiOutPause();
      return;
    }
    const now = performance.now();
    const len = moEvents.length;

    for (let guard = 0; guard < 2 && moPlaying; guard++) {
      const rawPosSec = (now - moStartPerfMs) * 0.001;
      moPosSec = Math.max(0, rawPosSec);
      const horizonSec = rawPosSec + 0.10;

      const loopEnd = (moLooping && moLoopEndSec > moLoopStartSec) ? moLoopEndSec : moDurationSec;
      while (moCursor + 3 < len && moEvents[moCursor] <= horizonSec) {
        const evSec = moEvents[moCursor];
        if (moLooping && moLoopEndSec > moLoopStartSec && evSec >= moLoopEndSec) {
          break;
        }
        const tsMs = moStartPerfMs + evSec * 1000.0;
        moSendRaw(out, moEvents[moCursor + 1] | 0, moEvents[moCursor + 2] | 0, moEvents[moCursor + 3] | 0, tsMs);
        moCursor += 4;
      }

      if (loopEnd > 0 && horizonSec >= loopEnd) {
        if (moLooping) {
          const span = Math.max(0.001, loopEnd - moLoopStartSec);
          moStartPerfMs += span * 1000.0;
          moSeekCursor(moLoopStartSec);
          continue;
        } else if (rawPosSec >= moDurationSec) {
          moPlaying = false;
          moPosSec = moDurationSec;
          moStopTimer();
          moSendAllNotesOff(out);
        }
      }
      break;
    }
  }

  window.addEventListener("beforeunload", () => {
    midiOutStop();
  });

  function moStartTimer() {
    if (moTimer !== null) return;
    moTimer = setInterval(moTick, 25);
  }

  function moStopTimer() {
    if (moTimer !== null) {
      clearInterval(moTimer);
      moTimer = null;
    }
  }

  function midiOutLoad(eventsF64, stateU8, durationSec, loopStartSec, loopEndSec, startSec, playing, looping) {
    const out = getSelectedMidiOutput();
    moSendAllNotesOff(out);
    moEvents = new Float64Array(eventsF64 || 0);
    moDurationSec = Math.max(0, Number(durationSec) || 0);
    moLoopStartSec = Math.max(0, Number(loopStartSec) || 0);
    moLoopEndSec = Math.max(0, Number(loopEndSec) || moDurationSec);
    moLooping = !!looping;
    moPosSec = Math.max(0, Math.min(Number(startSec) || 0, moDurationSec));
    moSendStateTriples(out, stateU8);
    moSeekCursor(moPosSec);
    moPlaying = !!(playing && out && moEvents.length > 0);
    if (moPlaying) {
      moStartPerfMs = performance.now() - moPosSec * 1000.0;
      moTick();
      moStartTimer();
    } else {
      moStopTimer();
    }
  }

  function midiOutPlay() {
    const out = getSelectedMidiOutput();
    if (!out || !moEvents || moEvents.length === 0) return;
    if (moDurationSec > 0 && moPosSec >= moDurationSec) {
      moPosSec = 0;
      moCursor = 0;
    }
    moStartPerfMs = performance.now() - moPosSec * 1000.0;
    moPlaying = true;
    moTick();
    moStartTimer();
  }

  function midiOutPause() {
    if (moPlaying) {
      moPosSec = Math.max(0, Math.min((performance.now() - moStartPerfMs) * 0.001, moDurationSec));
    }
    moPlaying = false;
    moStopTimer();
    moSendAllNotesOff(getSelectedMidiOutput());
  }

  function midiOutStop() {
    moPlaying = false;
    moPosSec = 0;
    moCursor = 0;
    moStopTimer();
    moSendAllNotesOff(getSelectedMidiOutput());
  }

  function midiOutSeek(targetSec, stateU8) {
    const out = getSelectedMidiOutput();
    moSendAllNotesOff(out);
    moPosSec = Math.max(0, Math.min(Number(targetSec) || 0, moDurationSec));
    moSendStateTriples(out, stateU8);
    moSeekCursor(moPosSec);
    if (moPlaying) {
      moStartPerfMs = performance.now() - moPosSec * 1000.0;
      moTick();
    }
  }

  function midiOutSetLoop(looping) {
    moLooping = !!looping;
  }

  if (navigator.requestMIDIAccess) {
    midiState = "Init...";
    navigator.requestMIDIAccess({ sysex: true }).then(
      (access) => {
        midiSysexEnabled = true;
        bindMidiInputs(access);
        access.onstatechange = () => bindMidiInputs(access);
      },
      () => {
        navigator.requestMIDIAccess({ sysex: false }).then(
          (access) => {
            midiSysexEnabled = false;
            bindMidiInputs(access);
            access.onstatechange = () => bindMidiInputs(access);
          },
          () => {
            midiState = "MIDI Denied";
          }
        );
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

    const outSel = document.getElementById("smf_out");
    if (outSel) {
      refreshMidiOutputs();
      outSel.addEventListener("change", () => {
        const nextVal = outSel.value || "wasm";
        if (nextVal !== selectedSmfOutput) {
          if (selectedSmfOutput.startsWith("midi:")) {
            midiOutStop();
          }
          selectedSmfOutput = nextVal;
          updateSendBankButton();
          smfCommands.push({ kind: "setOutput", name: nextVal, bytes: new Uint8Array(0), value: 0 });
        }
      });
    }

    const sendBankBtn = document.getElementById("smf_send_bank");
    if (sendBankBtn) {
      sendBankBtn.addEventListener("click", () => {
        smfCommands.push({ kind: "sendBankToFm1", name: "", bytes: new Uint8Array(0), value: 0 });
      });
      updateSendBankButton();
    }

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
    sendBankSysEx,
    midiOutLoad,
    midiOutPlay,
    midiOutPause,
    midiOutStop,
    midiOutSeek,
    midiOutSetLoop,
    midiOutGetPosSec() {
      if (moPlaying) {
        const p = (performance.now() - moStartPerfMs) * 0.001;
        return moDurationSec > 0 ? Math.max(0, Math.min(p, moDurationSec)) : Math.max(0, p);
      }
      return moPosSec;
    },
    midiOutIsPlaying() {
      return moPlaying;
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
