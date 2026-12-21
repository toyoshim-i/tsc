// TSC-16 AudioWorkletProcessor running the Aun-compiled wasm32 sound core.
// 48 kHz AudioContext runs 4 x 32-sample blocks = 128 samples with zero resampling
// (100% bit-exact pass-through). Other sample rates use lightweight linear resampling.

const BLOCK_SIZE = 32;
const CHIP_SR = 48000;
const INV_32768 = 1.0 / 32768.0;

class Tsc16Processor extends AudioWorkletProcessor {
  constructor() {
    super();
    this.ex = null;
    this.outL = null;
    this.outR = null;
    this.blockPos = BLOCK_SIZE;
    this.resamplePhase = 0.0;
    this.prevL = 0.0;
    this.prevR = 0.0;
    this.curL = 0.0;
    this.curR = 0.0;
    this.lastMask = -1;
    this.maskCounter = 0;
    this.pendingMsgs = [];

    // Worklet-timed SMF sequencer (32-sample / 0.667 ms chip-block accuracy, zero UI jitter)
    this.smfStream = null;
    this.smfAno = null;
    this.smfCursor = 0;
    this.smfBlock = 0;
    this.smfDurationBlocks = 0;
    this.smfEndBlocks = 0;
    this.smfLoopStartBlocks = 0;
    this.smfLoopEndBlocks = 0;
    this.smfPlaying = false;
    this.smfLooping = true;
    this.smfReportCounter = 0;

    this.port.onmessage = (ev) => {
      const msg = ev.data;
      if (msg.type === "init") {
        try {
          const mod = new WebAssembly.Module(msg.wasmBytes);
          const inst = new WebAssembly.Instance(mod, {});
          this.ex = inst.exports;
          this.ex.tsc_midi_reset(0);
          this.outL = new Int16Array(this.ex.memory.buffer, this.ex.tsc_out_l_ptr(), BLOCK_SIZE);
          this.outR = new Int16Array(this.ex.memory.buffer, this.ex.tsc_out_r_ptr(), BLOCK_SIZE);
          this.blockPos = BLOCK_SIZE;
          for (const q of this.pendingMsgs) {
            this.handleCmd(q);
          }
          this.pendingMsgs.length = 0;
          this.port.postMessage({ type: "ready", sampleRate });
        } catch (err) {
          this.port.postMessage({ type: "error", message: String(err) });
        }
        return;
      }
      if (!this.ex) {
        this.pendingMsgs.push(msg);
        return;
      }
      this.handleCmd(msg);
    };
  }

  execRegs(data) {
    if (!data || data.length === 0) return;
    const ex = this.ex;
    for (let i = 0; i < data.length; i++) {
      const packed = data[i];
      ex.tsc_write_reg(packed >>> 8, packed & 0xff);
    }
  }

  execMidi(data, isSmf) {
    if (!data || data.length === 0) return;
    const ex = this.ex;
    if (isSmf) {
      for (let i = 0; i < data.length; i++) {
        ex.tsc_midi_smf_event(data[i]);
      }
    } else {
      for (let i = 0; i < data.length; i++) {
        ex.tsc_midi_packet(data[i]);
      }
    }
  }

  seekSmfCursor(targetBlock) {
    const stream = this.smfStream;
    if (!stream) {
      this.smfCursor = 0;
      return;
    }
    let cur = 0;
    const len = stream.length;
    while (cur + 1 < len && stream[cur] < targetBlock) {
      cur += 2 + stream[cur + 1];
    }
    this.smfCursor = cur;
  }

  reportSmfPos() {
    this.port.postMessage({
      type: "smfPos",
      block: this.smfBlock,
      playing: this.smfPlaying,
    });
  }

  handleCmd(msg) {
    const ex = this.ex;
    if (msg.type === "regs") {
      this.execRegs(msg.data);
    } else if (msg.type === "midi") {
      this.execMidi(msg.data, false);
    } else if (msg.type === "bank") {
      const { header, meta, programs, masterVol, applyRouting } = msg;
      for (let i = 0; i < header.length; i++) {
        ex.tsc_midi_set_bank_header_byte(i, header[i]);
      }
      for (let i = 0; i < meta.length; i++) {
        ex.tsc_midi_set_bank_meta_byte(i, meta[i]);
      }
      ex.tsc_midi_set_bank_loaded(1);
      if (applyRouting !== false) {
        ex.tsc_midi_apply_bank();
        for (let c = 0; c < programs.length; c++) {
          ex.tsc_midi_set_channel_program(c, programs[c]);
        }
      } else {
        for (let i = 0; i < 4; i++) {
          ex.tsc_write_reg(0x041 + i, header[12 + i]);
        }
      }
      ex.tsc_write_reg(0x040, masterVol & 0x7f);
    } else if (msg.type === "audition") {
      ex.tsc_midi_trigger_audition(msg.prog & 0x3f, msg.note & 0x7f, msg.vel & 0x7f, msg.keyOn ? 1 : 0);
    } else if (msg.type === "bulk") {
      const { target, addr, bytes } = msg;
      ex.tsc_write_reg(0x053, target & 0xff);
      ex.tsc_write_reg(0x050, addr & 0xff);
      ex.tsc_write_reg(0x051, (addr >>> 8) & 0xff);
      ex.tsc_write_reg(0x052, (addr >>> 16) & 0xff);
      for (let i = 0; i < bytes.length; i++) {
        ex.tsc_write_reg(0x054, bytes[i]);
      }
    } else if (msg.type === "reset") {
      ex.tsc_midi_reset(0);
      this.blockPos = BLOCK_SIZE;
    } else if (msg.type === "smfLoad") {
      ex.tsc_midi_smf_stop();
      this.smfStream = msg.stream || null;
      this.smfAno = null;
      this.smfDurationBlocks = msg.durationBlocks | 0;
      this.smfEndBlocks = msg.endBlocks | 0;
      const loopStart = Math.max(0, msg.loopStartBlocks | 0);
      const loopEnd = Math.max(0, msg.loopEndBlocks | 0);
      this.smfHasLoopMarkers = loopEnd > loopStart;
      this.smfLoopStartBlocks = this.smfHasLoopMarkers ? loopStart : 0;
      this.smfLoopEndBlocks = this.smfHasLoopMarkers ? loopEnd : 0;
      this.smfLooping = !!msg.looping;
      this.smfBlock = Math.max(0, msg.startBlock | 0);
      this.smfPlaying = !!msg.playing;
      this.smfReportCounter = 0;
      if (msg.stateRegs && msg.stateRegs.length > 0) {
        this.execMidi(msg.stateRegs, true);
      }
      this.seekSmfCursor(this.smfBlock);
      this.reportSmfPos();
    } else if (msg.type === "smfPlay") {
      if (this.smfStream) {
        if (this.smfBlock >= this.smfDurationBlocks) {
          this.smfBlock = 0;
          this.smfCursor = 0;
        }
        this.smfPlaying = true;
        this.reportSmfPos();
      }
    } else if (msg.type === "smfPause") {
      this.smfPlaying = false;
      ex.tsc_midi_smf_stop();
      this.reportSmfPos();
    } else if (msg.type === "smfStop") {
      this.smfPlaying = false;
      this.smfBlock = 0;
      this.smfCursor = 0;
      ex.tsc_midi_smf_stop();
      this.reportSmfPos();
    } else if (msg.type === "smfSeek") {
      ex.tsc_midi_smf_stop();
      if (msg.stateRegs && msg.stateRegs.length > 0) {
        this.execMidi(msg.stateRegs, true);
      }
      this.smfBlock = Math.max(0, Math.min(msg.block | 0, this.smfDurationBlocks));
      this.seekSmfCursor(this.smfBlock);
      this.reportSmfPos();
    } else if (msg.type === "smfLoop") {
      this.smfLooping = !!msg.looping;
    }
  }

  stepSmfBlock() {
    if (this.smfLooping && this.smfHasLoopMarkers && this.smfBlock >= this.smfLoopEndBlocks) {
      this.smfBlock = this.smfLoopStartBlocks;
      this.seekSmfCursor(this.smfLoopStartBlocks);
      this.reportSmfPos();
    } else if (this.smfBlock >= this.smfEndBlocks) {
      this.ex.tsc_midi_smf_stop();
      if (this.smfLooping) {
        this.smfBlock = 0;
        this.smfCursor = 0;
        this.reportSmfPos();
      } else {
        this.smfPlaying = false;
        this.smfBlock = this.smfDurationBlocks;
        this.reportSmfPos();
        return;
      }
    }
    const stream = this.smfStream;
    const ex = this.ex;
    if (stream) {
      let cur = this.smfCursor;
      const len = stream.length;
      const blk = this.smfBlock;
      while (cur + 1 < len && stream[cur] <= blk) {
        const count = stream[cur + 1];
        const end = cur + 2 + count;
        for (let i = cur + 2; i < end && i < len; i++) {
          ex.tsc_midi_smf_event(stream[i]);
        }
        cur = end;
      }
      this.smfCursor = cur;
    }
    this.smfBlock++;
    if (++this.smfReportCounter >= 16) {
      this.smfReportCounter = 0;
      this.reportSmfPos();
    }
  }

  renderOneChipBlock() {
    if (this.smfPlaying) {
      this.stepSmfBlock();
    }
    this.ex.tsc_render_block_internal();
  }

  nextChipSample() {
    if (this.blockPos >= BLOCK_SIZE) {
      this.renderOneChipBlock();
      this.blockPos = 0;
    }
    const idx = this.blockPos++;
    return [this.outL[idx] * INV_32768, this.outR[idx] * INV_32768];
  }

  process(_inputs, outputs) {
    const output = outputs[0];
    if (!output || output.length === 0) return true;
    const chL = output[0];
    const chR = output.length > 1 ? output[1] : null;

    if (!this.ex) {
      chL.fill(0);
      if (chR) chR.fill(0);
      return true;
    }

    const frames = chL.length;
    const exact48k = Math.abs(sampleRate - CHIP_SR) < 1.0;

    if (exact48k && frames % BLOCK_SIZE === 0) {
      for (let base = 0; base < frames; base += BLOCK_SIZE) {
        this.renderOneChipBlock();
        const outL = this.outL;
        const outR = this.outR;
        if (chR) {
          for (let i = 0; i < BLOCK_SIZE; i++) {
            chL[base + i] = outL[i] * INV_32768;
            chR[base + i] = outR[i] * INV_32768;
          }
        } else {
          for (let i = 0; i < BLOCK_SIZE; i++) {
            chL[base + i] = outL[i] * INV_32768;
          }
        }
      }
    } else {
      const step = CHIP_SR / sampleRate;
      for (let i = 0; i < frames; i++) {
        while (this.resamplePhase >= 1.0) {
          this.resamplePhase -= 1.0;
          this.prevL = this.curL;
          this.prevR = this.curR;
          const [nl, nr] = this.nextChipSample();
          this.curL = nl;
          this.curR = nr;
        }
        const f = this.resamplePhase;
        chL[i] = this.prevL + (this.curL - this.prevL) * f;
        if (chR) chR[i] = this.prevR + (this.curR - this.prevR) * f;
        this.resamplePhase += step;
      }
    }

    if (++this.maskCounter >= 4) {
      this.maskCounter = 0;
      const mask = this.ex.tsc_voice_active_mask() & 0xffff;
      if (mask !== this.lastMask) {
        this.lastMask = mask;
        this.port.postMessage({ type: "mask", mask });
      }
    }

    return true;
  }
}

registerProcessor("tsc16-processor", Tsc16Processor);
