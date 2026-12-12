//! Bit-exact differential parity tests comparing the Aun-compiled WebAssembly
//! (`synth-aun/wasm32.aun` executed in Node.js V8) against the Rust reference
//! implementation (`tsc_synth::SoundChip`).

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use tsc_synth::{
    BLOCK_SIZE, BlockOutput, DataTarget, EgParams, LfoParams, NOISE_SAMPLE, PATCH_SIZE, Patch,
    SAMPLE_ENTRY_SIZE, SampleEntry, SoundChip, reg,
};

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

struct WasmChip {
    child: Child,
    stdin: ChildStdin,
    stdout: ChildStdout,
}

impl WasmChip {
    fn new() -> Self {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let repo_root = manifest_dir.parent().unwrap().parent().unwrap();
        let wasm_path = repo_root.join("target/aun-wasm/wasm32.wasm");
        if !wasm_path.exists() {
            let aun_bin = repo_root.join("third_party/aun/target/release/aun");
            let status = Command::new(aun_bin)
                .args([
                    "build",
                    "--release",
                    "--format",
                    "wasm",
                    repo_root.join("synth-aun/wasm32.aun").to_str().unwrap(),
                    "-o",
                    repo_root.join("target/aun-wasm").to_str().unwrap(),
                ])
                .status()
                .expect("failed to build wasm32.aun");
            assert!(status.success(), "aun wasm build failed");
        }

        let mut child = Command::new("node")
            .args(["-e", NODE_HARNESS, wasm_path.to_str().unwrap()])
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

struct DualWasmChip {
    rust: SoundChip,
    wasm: WasmChip,
}

impl DualWasmChip {
    fn new() -> Self {
        Self {
            rust: SoundChip::new(),
            wasm: WasmChip::new(),
        }
    }

    fn write_reg(&mut self, offset: u16, value: u8) {
        self.rust.write_reg(offset, value);
        self.wasm.write_reg(offset, value);
    }

    fn write_data(&mut self, target: DataTarget, addr: u32, bytes: &[u8]) {
        self.write_reg(reg::DATA_TGT, target as u8);
        self.write_reg(reg::DATA_ADDR_0, (addr & 0xFF) as u8);
        self.write_reg(reg::DATA_ADDR_1, ((addr >> 8) & 0xFF) as u8);
        self.write_reg(reg::DATA_ADDR_2, ((addr >> 16) & 0xFF) as u8);
        for &b in bytes {
            self.write_reg(reg::DATA, b);
        }
    }

    fn write_pitch(&mut self, voice: usize, pitch: u16) {
        let le = pitch.to_le_bytes();
        self.write_reg(reg::voice_reg(voice, reg::voice::PITCH_LO), le[0]);
        self.write_reg(reg::voice_reg(voice, reg::voice::PITCH_HI), le[1]);
    }

    fn load_sine(&mut self, sample_num: u8, pcm_offset: u32) {
        let mut pcm = Vec::with_capacity(1024 * 2);
        for i in 0..1024 {
            let s = (32000.0 * (2.0 * std::f64::consts::PI * (i as f64) / 1024.0).sin()).round()
                as i16;
            pcm.extend_from_slice(&s.to_le_bytes());
        }
        self.write_data(DataTarget::Pcm, pcm_offset, &pcm);
        let entry = SampleEntry {
            start: pcm_offset,
            loop_start: pcm_offset,
            loop_end: pcm_offset + 1024 * 2,
            rate: 440 * 1024,
            flags: SampleEntry::FLAG_LOOP | SampleEntry::FLAG_16BIT,
        };
        self.write_data(
            DataTarget::SampleTable,
            (sample_num as u32) * (SAMPLE_ENTRY_SIZE as u32),
            &entry.to_bytes(),
        );
    }

    fn assert_blocks_exact(&mut self, blocks: usize, label: &str) {
        let mut any_nonzero = false;
        for b in 0..blocks {
            let r = self.rust.render_block();
            let w = self.wasm.render_block();
            if r.l.iter().any(|&s| s != 0) || r.r.iter().any(|&s| s != 0) {
                any_nonzero = true;
            }
            assert_eq!(
                w.l, r.l,
                "[{label}] L channel mismatch at block {b}:\nwasm={:?}\nrust={:?}",
                w.l, r.l
            );
            assert_eq!(
                w.r, r.r,
                "[{label}] R channel mismatch at block {b}:\nwasm={:?}\nrust={:?}",
                w.r, r.r
            );
            assert_eq!(
                w.m, r.m,
                "[{label}] M channel mismatch at block {b}:\nwasm={:?}\nrust={:?}",
                w.m, r.m
            );
        }
        assert!(any_nonzero, "[{label}] expected non-zero audio");
    }
}

fn basic_patch(sample: u8) -> Patch {
    let mut p = Patch {
        sample,
        level: 4,
        filter_mode: 0,
        pan: 0,
        send: 0,
        ..Patch::default()
    };
    p.eg[0] = EgParams {
        time: [0, 8, 32, 48, 24],
        level: [0, 127, 96, 80, 0],
        ks: 1,
    };
    for s in &mut p.slots {
        s.eg = 3;
        s.dest = 0;
    }
    p.slots[0] = tsc_synth::registers::Slot {
        eg: 0,
        dest: 1,
        depth: 127,
    };
    p
}

#[test]
fn wasm_parity_sine_fm_filter_lfo_reverb() {
    let mut dual = DualWasmChip::new();
    dual.load_sine(0, 0);

    let mut car = basic_patch(0);
    car.filter_mode = 1;
    car.filter_cutoff = 76 * 256;
    car.filter_keytrack = 32;
    car.filter_reso = 48;
    car.pan = -16;
    car.send = 96;
    car.lfo = LfoParams {
        mode: (1 << 3) | (1 << 4) | (1 << 5),
        rate: 88,
        amp: 64,
        pitch_depth: 16,
        amp_depth: 24,
    };
    car.eg[1] = EgParams {
        time: [4, 24, 40, 52, 32],
        level: [0, 127, 48, 32, 0],
        ks: 2,
    };
    car.slots[1] = tsc_synth::registers::Slot {
        eg: 1,
        dest: 3,
        depth: 64,
    };

    let mut mod_p = basic_patch(0);
    mod_p.level = 20;

    let mut noise_p = basic_patch(NOISE_SAMPLE);
    noise_p.filter_mode = 2;
    noise_p.filter_cutoff = 84 * 256;
    noise_p.filter_reso = 80;
    noise_p.pan = 24;
    noise_p.send = 64;

    dual.write_data(DataTarget::Patch, 0, &car.to_bytes());
    dual.write_data(DataTarget::Patch, PATCH_SIZE as u32, &mod_p.to_bytes());
    dual.write_data(
        DataTarget::Patch,
        (PATCH_SIZE * 2) as u32,
        &noise_p.to_bytes(),
    );

    dual.write_reg(reg::REV_LEVEL, 110);
    dual.write_reg(reg::REV_TIME, 72);
    dual.write_reg(reg::REV_DAMP, 36);
    dual.write_reg(reg::REV_PREDLY, 12);

    dual.write_reg(reg::voice_reg(0, reg::voice::PATCH), 1);
    dual.write_pitch(0, 81 * 256);
    dual.write_reg(reg::voice_reg(1, reg::voice::PATCH), 0);
    dual.write_pitch(1, 69 * 256);
    dual.write_reg(reg::voice_reg(1, reg::voice::LINK), 1);
    dual.write_reg(reg::voice_reg(1, reg::voice::KEY), 0x80);

    dual.write_reg(reg::voice_reg(2, reg::voice::PATCH), 2);
    dual.write_pitch(2, 64 * 256);
    dual.write_reg(reg::voice_reg(2, reg::voice::KEY), 0x80);

    dual.assert_blocks_exact(100, "wasm fm+svf+lfo+noise+reverb key-on");

    dual.write_reg(reg::voice_reg(1, reg::voice::KEY), 0x00);
    dual.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x00);
    dual.write_reg(reg::voice_reg(2, reg::voice::KEY), 0x00);
    dual.assert_blocks_exact(150, "wasm release+reverb-tail");
}

#[test]
fn wasm_parity_portamento_pingpong_8bit_and_sfx() {
    let mut dual = DualWasmChip::new();

    let mut pcm8 = Vec::with_capacity(256);
    for i in 0..256 {
        let s = (100.0 * (2.0 * std::f64::consts::PI * (i as f64) / 256.0).sin()).round() as i8;
        pcm8.push(s as u8);
    }
    dual.write_data(DataTarget::Pcm, 0x10000, &pcm8);
    let entry = SampleEntry {
        start: 0x10000,
        loop_start: 0x10000 + 32,
        loop_end: 0x10000 + 256,
        rate: 24_000,
        flags: SampleEntry::FLAG_LOOP | SampleEntry::FLAG_PING_PONG,
    };
    dual.write_data(DataTarget::SampleTable, 0, &entry.to_bytes());

    let mut p = basic_patch(0);
    p.porta_time = 24;
    p.porta_mode = 0;
    p.filter_mode = 3;
    p.filter_cutoff = 48 * 256;
    p.filter_reso = 32;
    dual.write_data(DataTarget::Patch, 0, &p.to_bytes());

    dual.write_reg(reg::voice_reg(0, reg::voice::PATCH), 0);
    dual.write_pitch(0, 60 * 256);
    dual.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x80);
    dual.assert_blocks_exact(20, "wasm 8bit-pingpong-initial");

    dual.write_pitch(0, 72 * 256);
    dual.assert_blocks_exact(40, "wasm 8bit-pingpong-portamento");

    let mask = (1u16 << 15).to_le_bytes();
    dual.write_reg(reg::SFX_GROUP_BASE, mask[0]);
    dual.write_reg(reg::SFX_GROUP_BASE + 1, mask[1]);
    dual.write_reg(reg::SFX_CTRL, 0x80);
    dual.write_reg(reg::SFX_VOLPAN, 0xE3);
    dual.write_reg(reg::SFX_NUM, 0);
    dual.assert_blocks_exact(20, "wasm sfx-oneshot-with-portamento");

    assert_eq!(dual.rust.is_voice_active(15), dual.wasm.is_voice_active(15));
    assert_eq!(
        dual.rust.read_reg(reg::voice_reg(15, reg::voice::SEND)),
        dual.wasm.read_reg(reg::voice_reg(15, reg::voice::SEND))
    );
}

#[test]
fn wasm_parity_no_vol_eg_with_pitch_eg_loops_until_key_off() {
    let mut dual = DualWasmChip::new();

    // 1024-sample 16-bit looped sine
    let mut pcm_bytes = Vec::with_capacity(1024 * 2);
    for i in 0..1024 {
        let s = (30000.0 * (2.0 * std::f64::consts::PI * (i as f64) / 1024.0).sin()).round() as i16;
        pcm_bytes.extend_from_slice(&s.to_le_bytes());
    }
    dual.write_data(DataTarget::Pcm, 0, &pcm_bytes);
    let entry = SampleEntry {
        start: 0,
        loop_start: 0,
        loop_end: 1024 * 2,
        rate: 440 * 1024,
        flags: SampleEntry::FLAG_LOOP | SampleEntry::FLAG_16BIT,
    };
    dual.write_data(DataTarget::SampleTable, 0, &entry.to_bytes());

    // EG0 -> None, EG1 -> Pitch (+64)
    let mut p = basic_patch(0);
    p.slots[0].dest = 0; // EG0 -> None
    p.slots[1].eg = 1;
    p.slots[1].dest = 2; // EG1 -> Pitch
    p.slots[1].depth = 64;
    p.eg[1] = EgParams {
        time: [0, 10, 40, 0, 20],
        level: [0, 127, 64, 64, 0],
        ks: 0,
    };
    dual.write_data(DataTarget::Patch, 0, &p.to_bytes());

    dual.write_reg(reg::voice_reg(0, reg::voice::PATCH), 0);
    dual.write_pitch(0, 60 * 256);
    dual.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x80);

    // 150 blocks = 4800 samples (~100 ms): must keep looping and stay active in BOTH Rust and Wasm
    dual.assert_blocks_exact(150, "wasm no-vol-eg pitch-eg sustain");
    assert!(dual.rust.is_voice_active(0));
    assert!(dual.wasm.is_voice_active(0));

    // Key-off stops immediately (silent on next block)
    dual.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x00);
    let r = dual.rust.render_block();
    let w = dual.wasm.render_block();
    assert_eq!(r.m, w.m);
    assert!(!dual.rust.is_voice_active(0));
    assert!(!dual.wasm.is_voice_active(0));
}

#[test]
fn wasm_parity_svf_max_cutoff_no_overflow() {
    let mut dual = DualWasmChip::new();

    // 1024-sample 16-bit looped saw
    let mut pcm_bytes = Vec::with_capacity(1024 * 2);
    for i in 0..1024 {
        let s = (((i as i32) * 60 - 30720).clamp(-32768, 32767)) as i16;
        pcm_bytes.extend_from_slice(&s.to_le_bytes());
    }
    dual.write_data(DataTarget::Pcm, 0, &pcm_bytes);
    let entry = SampleEntry {
        start: 0,
        loop_start: 0,
        loop_end: 1024 * 2,
        rate: 440 * 1024,
        flags: SampleEntry::FLAG_LOOP | SampleEntry::FLAG_16BIT,
    };
    dual.write_data(DataTarget::SampleTable, 0, &entry.to_bytes());

    // Test LP (1), BP (2), HP (3), Notch (4) at max cutoff (135*256 + EG -> clamped to 34815)
    for mode in 1u8..=4u8 {
        let mut p = basic_patch(0);
        p.filter_mode = mode;
        p.filter_cutoff = 135 * 256;
        p.filter_reso = 0; // worst-case k = KT[0] = 2.0 in Q28 -> largest denom (~1.03e10)
        p.slots[1].eg = 0;
        p.slots[1].dest = 3; // Cutoff EG (+24576 -> clamps fc to 34815)
        p.slots[1].depth = 127;
        dual.write_data(DataTarget::Patch, 0, &p.to_bytes());

        dual.write_reg(reg::voice_reg(0, reg::voice::PATCH), 0);
        dual.write_pitch(0, 60 * 256);
        dual.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x80);
        dual.assert_blocks_exact(16, &format!("wasm svf-max-cutoff mode={mode}"));
        dual.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x00);
        for _ in 0..20 {
            let r = dual.rust.render_block();
            let w = dual.wasm.render_block();
            assert_eq!(r.m, w.m);
        }
    }
}

#[test]
fn wasm_parity_all_16_builtin_rom_waveforms() {
    let mut dual = DualWasmChip::new();

    // Test every built-in waveform 240..=255 with ZERO user PCM uploaded!
    for snum in 240u8..=255u8 {
        let p = basic_patch(snum);
        dual.write_data(DataTarget::Patch, 0, &p.to_bytes());
        dual.write_reg(reg::voice_reg(0, reg::voice::PATCH), 0);
        dual.write_pitch(0, 60 * 256);
        dual.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x80);
        dual.assert_blocks_exact(8, &format!("wasm builtin-rom snum={snum}"));
        dual.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x00);
        for _ in 0..16 {
            let r = dual.rust.render_block();
            let w = dual.wasm.render_block();
            assert_eq!(r.m, w.m);
        }
    }
}

#[test]
fn wasm_parity_soft_clip_with_overlapping_voices() {
    let mut dual = DualWasmChip::new();
    dual.load_sine(0, 0);

    let mut patch = basic_patch(0);
    patch.level = 0;
    patch.send = 127;
    dual.write_data(DataTarget::Patch, 0, &patch.to_bytes());
    dual.write_reg(reg::REV_LEVEL, 127);

    for voice in 0..16 {
        dual.write_reg(reg::voice_reg(voice, reg::voice::PATCH), 0);
        dual.write_pitch(voice, 69 * 256);
        dual.write_reg(reg::voice_reg(voice, reg::voice::KEY), 0x80);
    }

    let mut reached_knee = false;
    let mut reached_full_scale = false;
    for block in 0..200 {
        let rust = dual.rust.render_block();
        let wasm = dual.wasm.render_block();
        assert_eq!(wasm.l, rust.l, "left channel, block {block}");
        assert_eq!(wasm.r, rust.r, "right channel, block {block}");
        assert_eq!(wasm.m, rust.m, "mono channel, block {block}");
        for sample in rust.m {
            reached_knee |= (24_577..32_767).contains(&sample.unsigned_abs());
            reached_full_scale |= sample == i16::MAX || sample == i16::MIN;
        }
    }
    assert!(reached_knee && reached_full_scale);
}

#[test]
fn wasm_parity_looped_16bit_pcm_with_lead_in() {
    let mut dual = DualWasmChip::new();
    dual.load_sine(0, 0);
    let sample = SampleEntry {
        start: 0,
        loop_start: 256 * 2,
        loop_end: 341 * 2,
        rate: 440 * 1024,
        flags: SampleEntry::FLAG_LOOP | SampleEntry::FLAG_16BIT,
    };
    dual.write_data(DataTarget::SampleTable, 0, &sample.to_bytes());
    dual.write_data(DataTarget::Patch, 0, &basic_patch(0).to_bytes());

    for voice in 0..7 {
        dual.write_reg(reg::voice_reg(voice, reg::voice::PATCH), 0);
        dual.write_pitch(voice, (65 + voice as u16) * 256);
        dual.write_reg(reg::voice_reg(voice, reg::voice::KEY), 0x80);
    }

    dual.assert_blocks_exact(100, "16-bit PCM lead-in and repeated loop crossings");
}

#[test]
fn wasm_parity_multiple_loop_wraps_per_sample() {
    for loop_mode in [0, SampleEntry::FLAG_PING_PONG] {
        let mut dual = DualWasmChip::new();
        dual.load_sine(0, 0);
        let sample = SampleEntry {
            start: 64 * 2,
            loop_start: 73 * 2,
            loop_end: 78 * 2,
            rate: 3_072_000,
            flags: SampleEntry::FLAG_LOOP | SampleEntry::FLAG_16BIT | loop_mode,
        };
        dual.write_data(DataTarget::SampleTable, 0, &sample.to_bytes());
        dual.write_data(DataTarget::Patch, 0, &basic_patch(0).to_bytes());
        dual.write_reg(reg::voice_reg(0, reg::voice::PATCH), 0);
        dual.write_pitch(0, 81 * 256);
        dual.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x80);
        dual.assert_blocks_exact(40, "short loop at a high phase increment");
    }
}
