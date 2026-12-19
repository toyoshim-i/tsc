//! The Aun core compiled to WebAssembly and executed in Node.js.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use tsc_synth::{BLOCK_SIZE, BlockOutput};

const NODE_HARNESS: &str = r#"
const fs = require("fs");
const wasmPath = process.argv[1];
const bytes = fs.readFileSync(wasmPath);
const inst = new WebAssembly.Instance(new WebAssembly.Module(bytes), {});
const ex = inst.exports;
ex.tsc_reset();
const outL = new Uint8Array(ex.memory.buffer, ex.tsc_out_l_ptr(), 64);
const outR = new Uint8Array(ex.memory.buffer, ex.tsc_out_r_ptr(), 64);
const outM = new Uint8Array(ex.memory.buffer, ex.tsc_out_m_ptr(), 64);
const outBuf = Buffer.allocUnsafe(192);
const fdIn = 0;
const fdOut = 1;
const cmd = Buffer.allocUnsafe(4);

function readExact(buf, len) {
  let got = 0;
  while (got < len) {
    const n = fs.readSync(fdIn, buf, got, len - got, null);
    if (n === 0) return false;
    got += n;
  }
  return true;
}

while (readExact(cmd, 1)) {
  const op = cmd[0];
  if (op === 1) {
    readExact(cmd, 3);
    ex.tsc_write_reg(cmd[0] | (cmd[1] << 8), cmd[2]);
  } else if (op === 2) {
    ex.tsc_render_block_internal();
    outBuf.set(outL, 0);
    outBuf.set(outR, 64);
    outBuf.set(outM, 128);
    fs.writeSync(fdOut, outBuf);
  } else if (op === 3) {
    readExact(cmd, 2);
    cmd[0] = ex.tsc_read_reg(cmd[0] | (cmd[1] << 8)) & 0xff;
    fs.writeSync(fdOut, cmd.subarray(0, 1));
  } else if (op === 4) {
    readExact(cmd, 1);
    cmd[0] = ex.tsc_is_voice_active(cmd[0]) ? 1 : 0;
    fs.writeSync(fdOut, cmd.subarray(0, 1));
  } else if (op === 5) {
    readExact(cmd, 1);
    ex.tsc_midi_reset(cmd[0]);
  } else if (op === 6) {
    readExact(cmd, 4);
    ex.tsc_midi_packet((cmd[0] | (cmd[1] << 8) | (cmd[2] << 16) | (cmd[3] << 24)) >>> 0);
  } else if (op === 7) {
    readExact(cmd, 4);
    ex.tsc_midi_set_bank_header_byte(cmd[0] | (cmd[1] << 8), cmd[2]);
  } else if (op === 8) {
    readExact(cmd, 4);
    ex.tsc_midi_set_bank_meta_byte(cmd[0] | (cmd[1] << 8), cmd[2]);
  } else if (op === 9) {
    readExact(cmd, 1);
    ex.tsc_midi_set_bank_loaded(cmd[0]);
  } else if (op === 10) {
    ex.tsc_midi_apply_bank();
  } else if (op === 11) {
    readExact(cmd, 2);
    ex.tsc_midi_set_channel_program(cmd[0], cmd[1]);
  } else if (op === 12) {
    readExact(cmd, 4);
    ex.tsc_midi_trigger_audition(cmd[0], cmd[1], cmd[2], cmd[3]);
  }
}
"#;

pub struct WasmChip {
    child: Child,
    stdin: ChildStdin,
    stdout: ChildStdout,
}

impl WasmChip {
    pub fn load(wasm: &Path) -> Self {
        let mut child = Command::new("node")
            .args(["-e", NODE_HARNESS, wasm.to_str().unwrap()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("failed to spawn node for Wasm parity test");
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        Self {
            child,
            stdin,
            stdout,
        }
    }

    pub fn write_reg(&mut self, offset: u16, value: u8) {
        let le = offset.to_le_bytes();
        self.stdin.write_all(&[1, le[0], le[1], value]).unwrap();
    }

    pub fn read_reg(&mut self, offset: u16) -> u8 {
        let le = offset.to_le_bytes();
        self.stdin.write_all(&[3, le[0], le[1]]).unwrap();
        self.stdin.flush().unwrap();
        let mut b = [0u8; 1];
        self.stdout.read_exact(&mut b).unwrap();
        b[0]
    }

    pub fn is_voice_active(&mut self, voice: usize) -> bool {
        self.stdin.write_all(&[4, voice as u8]).unwrap();
        self.stdin.flush().unwrap();
        let mut b = [0u8; 1];
        self.stdout.read_exact(&mut b).unwrap();
        b[0] != 0
    }

    pub fn render_block(&mut self) -> BlockOutput {
        self.stdin.write_all(&[2]).unwrap();
        self.stdin.flush().unwrap();
        let mut raw = [0u8; 192];
        self.stdout.read_exact(&mut raw).unwrap();
        let mut out = BlockOutput::default();
        for i in 0..BLOCK_SIZE {
            out.l[i] = i16::from_le_bytes([raw[i * 2], raw[i * 2 + 1]]);
            out.r[i] = i16::from_le_bytes([raw[64 + i * 2], raw[64 + i * 2 + 1]]);
            out.m[i] = i16::from_le_bytes([raw[128 + i * 2], raw[128 + i * 2 + 1]]);
        }
        out
    }

    #[allow(dead_code)]
    pub fn midi_reset(&mut self, patch: bool) {
        self.stdin.write_all(&[5, patch as u8]).unwrap();
    }

    #[allow(dead_code)]
    pub fn midi_packet(&mut self, word: u32) {
        let le = word.to_le_bytes();
        self.stdin
            .write_all(&[6, le[0], le[1], le[2], le[3]])
            .unwrap();
    }

    #[allow(dead_code)]
    pub fn midi_trigger_audition(&mut self, prog: u8, note: u8, vel: u8, key_on: bool) {
        self.stdin
            .write_all(&[12, prog, note, vel, key_on as u8])
            .unwrap();
    }

    #[allow(dead_code)]
    pub fn upload_bank_bnk(&mut self, bnk: &[u8], programs: &[u8; 16], master_vol: u8) {
        assert!(bnk.len() >= 9280);
        let pcm_len = u32::from_le_bytes([bnk[8], bnk[9], bnk[10], bnk[11]]) as usize;
        self.write_bulk(0, 0, &bnk[9280..9280 + pcm_len]);
        self.write_bulk(1, 0, &bnk[5184..9280]);
        self.write_bulk(2, 0, &bnk[1088..5184]);
        for (i, &b) in bnk[0..64].iter().enumerate() {
            let le = (i as u16).to_le_bytes();
            self.stdin.write_all(&[7, le[0], le[1], b, 0]).unwrap();
        }
        for (i, &b) in bnk[64..1088].iter().enumerate() {
            let le = (i as u16).to_le_bytes();
            self.stdin.write_all(&[8, le[0], le[1], b, 0]).unwrap();
        }
        self.stdin.write_all(&[9, 1, 10]).unwrap();
        self.write_reg(0x040, master_vol & 0x7f);
        for (c, &p) in programs.iter().enumerate() {
            self.stdin.write_all(&[11, c as u8, p.min(63)]).unwrap();
        }
    }

    #[allow(dead_code)]
    fn write_bulk(&mut self, target: u8, addr: u32, bytes: &[u8]) {
        self.write_reg(0x053, target);
        self.write_reg(0x050, (addr & 0xff) as u8);
        self.write_reg(0x051, ((addr >> 8) & 0xff) as u8);
        self.write_reg(0x052, ((addr >> 16) & 0xff) as u8);
        for &b in bytes {
            self.write_reg(0x054, b);
        }
    }
}

impl Drop for WasmChip {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
