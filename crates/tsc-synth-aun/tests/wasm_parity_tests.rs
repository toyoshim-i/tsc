//! Bit-exact differential parity tests comparing the Aun-compiled WebAssembly
//! (`synth-aun/wasm32.aun` executed in Node.js V8) against the Rust reference
//! implementation (`tsc_synth::SoundChip`).

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::LazyLock;
use tsc_synth::{BLOCK_SIZE, BlockOutput};

mod aun_build;
mod scenarios;

use scenarios::AunChip;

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
  }
}
"#;

static WASM: LazyLock<PathBuf> = LazyLock::new(|| {
    let source = aun_build::repo_root().join("synth-aun/wasm32.aun");
    aun_build::aun_build(&source, "aun-wasm", &["--format", "wasm"]).join("wasm32.wasm")
});

struct WasmChip {
    child: Child,
    stdin: ChildStdin,
    stdout: ChildStdout,
}

impl AunChip for WasmChip {
    fn new() -> Self {
        let mut child = Command::new("node")
            .args(["-e", NODE_HARNESS, WASM.to_str().unwrap()])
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

    fn write_reg(&mut self, offset: u16, value: u8) {
        let le = offset.to_le_bytes();
        self.stdin.write_all(&[1, le[0], le[1], value]).unwrap();
    }

    fn read_reg(&mut self, offset: u16) -> u8 {
        let le = offset.to_le_bytes();
        self.stdin.write_all(&[3, le[0], le[1]]).unwrap();
        self.stdin.flush().unwrap();
        let mut b = [0u8; 1];
        self.stdout.read_exact(&mut b).unwrap();
        b[0]
    }

    fn is_voice_active(&mut self, voice: usize) -> bool {
        self.stdin.write_all(&[4, voice as u8]).unwrap();
        self.stdin.flush().unwrap();
        let mut b = [0u8; 1];
        self.stdout.read_exact(&mut b).unwrap();
        b[0] != 0
    }

    fn render_block(&mut self) -> BlockOutput {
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
}

impl Drop for WasmChip {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

parity_tests!(WasmChip);
