//! Bit-exact differential parity tests comparing the Aun-compiled AArch64 sound core
//! (`AunSoundChip`) against the Rust reference implementation (`tsc_synth::SoundChip`).

use tsc_synth::{
    DataTarget, EgParams, LfoParams, NOISE_SAMPLE, PATCH_SIZE, Patch, SAMPLE_ENTRY_SIZE,
    SampleEntry, SoundChip, reg,
};
use tsc_synth_aun::AunSoundChip;

struct DualChip {
    rust: SoundChip,
    aun: AunSoundChip,
}

impl DualChip {
    fn new() -> Self {
        Self {
            rust: SoundChip::new(),
            aun: AunSoundChip::new(),
        }
    }

    fn write_reg(&mut self, offset: u16, value: u8) {
        self.rust.write_reg(offset, value);
        self.aun.write_reg(offset, value);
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
            let a = self.aun.render_block();
            if r.l.iter().any(|&s| s != 0) || r.r.iter().any(|&s| s != 0) {
                any_nonzero = true;
            }
            assert_eq!(
                a.l, r.l,
                "[{label}] L channel mismatch at block {b}:\naun={:?}\nrust={:?}",
                a.l, r.l
            );
            assert_eq!(
                a.r, r.r,
                "[{label}] R channel mismatch at block {b}:\naun={:?}\nrust={:?}",
                a.r, r.r
            );
            assert_eq!(
                a.m, r.m,
                "[{label}] M channel mismatch at block {b}:\naun={:?}\nrust={:?}",
                a.m, r.m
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
fn parity_sine_fm_filter_lfo_reverb() {
    let mut dual = DualChip::new();
    dual.load_sine(0, 0);

    // Patch 0: Carrier with SVF LP, LFO vibrato+tremolo, EG0 vol, EG1 cutoff, reverb send
    let mut car = basic_patch(0);
    car.filter_mode = 1; // LP
    car.filter_cutoff = 76 * 256;
    car.filter_keytrack = 32;
    car.filter_reso = 48;
    car.pan = -16;
    car.send = 96;
    car.lfo = LfoParams {
        mode: 1 << 3, // Sine + KeySync
        rate: 88,
        pitch_depth: 16,
        amp_depth: 24,
        cutoff_depth: 0,
    };
    car.eg[1] = EgParams {
        time: [4, 24, 40, 52, 32],
        level: [0, 127, 48, 32, 0],
        ks: 2,
    };
    car.slots[1] = tsc_synth::registers::Slot {
        eg: 1,
        dest: 3, // Cutoff
        depth: 64,
    };

    // Patch 1: FM Modulator
    let mut mod_p = basic_patch(0);
    mod_p.level = 20;

    // Patch 2: Noise + BP filter
    let mut noise_p = basic_patch(NOISE_SAMPLE);
    noise_p.filter_mode = 2; // BP
    noise_p.filter_cutoff = 84 * 256;
    noise_p.filter_reso = 80;
    noise_p.pan = 24;
    noise_p.send = 64;

    dual.write_data(DataTarget::Patch, 0, &car.to_bytes());
    dual.write_data(DataTarget::Patch, PATCH_SIZE as u32, &mod_p.to_bytes());
    dual.write_data(DataTarget::Patch, (PATCH_SIZE * 2) as u32, &noise_p.to_bytes());

    // Enable 24kHz FDN reverb
    dual.write_reg(reg::REV_LEVEL, 110);
    dual.write_reg(reg::REV_TIME, 72);
    dual.write_reg(reg::REV_DAMP, 36);
    dual.write_reg(reg::REV_PREDLY, 12);

    // Voice 0 (mod) -> Voice 1 (carrier), Voice 2 (noise)
    dual.write_reg(reg::voice_reg(0, reg::voice::PATCH), 1);
    dual.write_pitch(0, 81 * 256); // A5 modulator
    dual.write_reg(reg::voice_reg(1, reg::voice::PATCH), 0);
    dual.write_pitch(1, 69 * 256); // A4 carrier
    dual.write_reg(reg::voice_reg(1, reg::voice::LINK), 1);
    dual.write_reg(reg::voice_reg(1, reg::voice::KEY), 0x80);

    dual.write_reg(reg::voice_reg(2, reg::voice::PATCH), 2);
    dual.write_pitch(2, 64 * 256);
    dual.write_reg(reg::voice_reg(2, reg::voice::KEY), 0x80);

    // 100 blocks of FM + SVF + LFO + Noise + Reverb
    dual.assert_blocks_exact(100, "fm+svf+lfo+noise+reverb key-on");

    // Key-off and verify release + reverb tail bit-exactness
    dual.write_reg(reg::voice_reg(1, reg::voice::KEY), 0x00);
    dual.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x00);
    dual.write_reg(reg::voice_reg(2, reg::voice::KEY), 0x00);
    dual.assert_blocks_exact(150, "release+reverb-tail");
}

#[test]
fn parity_portamento_pingpong_8bit_and_sfx() {
    let mut dual = DualChip::new();

    // 8-bit ping-pong sample at PCM offset 0x10000 (tests bank 2 in 8x32KB PCM split!)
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
        flags: SampleEntry::FLAG_LOOP | SampleEntry::FLAG_PING_PONG, // 8-bit ping-pong
    };
    dual.write_data(DataTarget::SampleTable, 0, &entry.to_bytes());

    let mut p = basic_patch(0);
    p.porta_time = 24;
    p.porta_mode = 0;
    p.filter_mode = 3; // HP
    p.filter_cutoff = 48 * 256;
    p.filter_reso = 32;
    dual.write_data(DataTarget::Patch, 0, &p.to_bytes());

    // Start note on voice 0, then glide via portamento to a higher note
    dual.write_reg(reg::voice_reg(0, reg::voice::PATCH), 0);
    dual.write_pitch(0, 60 * 256);
    dual.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x80);
    dual.assert_blocks_exact(20, "8bit-pingpong-initial");

    dual.write_pitch(0, 72 * 256);
    dual.assert_blocks_exact(40, "8bit-pingpong-portamento");

    // Trigger SFX on voice 15 using the looped sample (must play one-shot!)
    let mask = (1u16 << 15).to_le_bytes();
    dual.write_reg(reg::SFX_GROUP_BASE, mask[0]);
    dual.write_reg(reg::SFX_GROUP_BASE + 1, mask[1]);
    dual.write_reg(reg::SFX_CTRL, 0x80);
    dual.write_reg(reg::SFX_VOLPAN, 0xE3); // vol 14, pan +3
    dual.write_reg(reg::SFX_NUM, 0);
    dual.assert_blocks_exact(20, "sfx-oneshot-with-portamento");

    assert_eq!(dual.rust.is_voice_active(15), dual.aun.is_voice_active(15));
    assert_eq!(
        dual.rust.read_reg(reg::voice_reg(15, reg::voice::SEND)),
        dual.aun.read_reg(reg::voice_reg(15, reg::voice::SEND))
    );
}

#[test]
fn parity_lfo_cutoff_and_delayed_amp() {
    let mut dual = DualChip::new();
    // Use built-in Saw (251) so SVF Notch / Cutoff modulation is rich in harmonics
    let mut p = basic_patch(251);
    p.filter_mode = 4; // Notch
    p.filter_cutoff = 72 * 256;
    p.filter_reso = 24;
    p.lfo = LfoParams {
        mode: 1 << 3, // Sine + KeySync
        rate: 80,     // ~3.04 Hz
        pitch_depth: 4,
        amp_depth: 12,
        cutoff_depth: 24,
    };
    // EG[2] -> Slot dest 8 (LFO Amplitude fade-in)
    p.eg[2] = EgParams {
        time: [10, 24, 0, 0, 20],
        level: [0, 127, 127, 127, 0],
        ks: 0,
    };
    p.slots[1] = tsc_synth::registers::Slot { eg: 2, dest: 8, depth: 127 }; // EG2 -> LFO Amp
    dual.write_data(DataTarget::Patch, 0, &p.to_bytes());

    dual.write_reg(reg::voice_reg(0, reg::voice::PATCH), 0);
    dual.write_pitch(0, 60 * 256);
    dual.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x80);
    dual.assert_blocks_exact(120, "lfo-slots-sustain");

    dual.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x00);
    dual.assert_blocks_exact(40, "lfo-slots-release");
}
