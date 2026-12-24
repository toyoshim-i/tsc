//! Differential scenarios shared by every Aun target: each one drives the Aun core and the Rust
//! reference (`tsc_synth::SoundChip`) with the same register writes and compares the output
//! sample by sample. List new scenarios in `parity_tests!` so that all targets run them.

use tsc_synth::{
    BlockOutput, DataTarget, EgParams, LfoParams, NOISE_SAMPLE, PATCH_SIZE, Patch,
    SAMPLE_ENTRY_SIZE, SampleEntry, SoundChip, reg,
};

/// One Aun-compiled chip under test, reset and ready after `new`.
pub trait AunChip {
    fn new() -> Self;
    fn write_reg(&mut self, offset: u16, value: u8);
    fn read_reg(&mut self, offset: u16) -> u8;
    fn is_voice_active(&mut self, voice: usize) -> bool;
    fn render_block(&mut self) -> BlockOutput;
    /// A DATA port burst (`tsc_write_data` where the target exports it): the same as writing
    /// DATA_ADDR 0..2, DATA_TGT and then each byte to DATA. `data.len()` is at most 256.
    fn write_data_burst(&mut self, tgt: u8, addr: u32, data: &[u8]) {
        burst_as_writes(|o, v| self.write_reg(o, v), tgt, addr, data);
    }
}

/// The register writes a DATA port burst stands for, in order.
pub fn burst_as_writes(mut write: impl FnMut(u16, u8), tgt: u8, addr: u32, data: &[u8]) {
    write(reg::DATA_ADDR_0, addr as u8);
    write(reg::DATA_ADDR_1, (addr >> 8) as u8);
    write(reg::DATA_ADDR_2, (addr >> 16) as u8);
    write(reg::DATA_TGT, tgt);
    for &b in data {
        write(reg::DATA, b);
    }
}

/// Instantiates every scenario as a `#[test]` for the given chip.
#[macro_export]
macro_rules! parity_tests {
    ($chip:ty) => {
        $crate::parity_tests!(@each $chip:
            sine_fm_filter_lfo_reverb,
            portamento_pingpong_8bit_and_sfx,
            no_vol_eg_with_pitch_eg_loops_until_key_off,
            svf_max_cutoff_no_overflow,
            all_16_builtin_rom_waveforms,
            soft_clip_with_overlapping_voices,
            looped_16bit_pcm_with_lead_in,
            multiple_loop_wraps_per_sample,
            lfo_cutoff_and_delayed_amp,
            oscillator_paths_fuzz,
            control_paths_fuzz,
            data_burst_matches_register_writes,
            voice_readback_around_sfx,
            telemetry_readback,
        );
    };
    (@each $chip:ty: $($name:ident,)*) => {
        $(#[test]
        fn $name() {
            $crate::scenarios::$name::<$chip>();
        })*
    };
}

pub struct Dual<C> {
    rust: SoundChip,
    aun: C,
}

impl<C: AunChip> Dual<C> {
    fn new() -> Self {
        Self {
            rust: SoundChip::new(),
            aun: C::new(),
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
            let s =
                (32000.0 * (2.0 * std::f64::consts::PI * (i as f64) / 1024.0).sin()).round() as i16;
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
            let w = self.aun.render_block();
            if r.l.iter().any(|&s| s != 0) || r.r.iter().any(|&s| s != 0) {
                any_nonzero = true;
            }
            assert_eq!(
                w.l, r.l,
                "[{label}] L channel mismatch at block {b}:\naun={:?}\nrust={:?}",
                w.l, r.l
            );
            assert_eq!(
                w.r, r.r,
                "[{label}] R channel mismatch at block {b}:\naun={:?}\nrust={:?}",
                w.r, r.r
            );
            assert_eq!(
                w.m, r.m,
                "[{label}] M channel mismatch at block {b}:\naun={:?}\nrust={:?}",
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

pub fn sine_fm_filter_lfo_reverb<C: AunChip>() {
    let mut dual = Dual::<C>::new();
    dual.load_sine(0, 0);

    let mut car = basic_patch(0);
    car.filter_mode = 1;
    car.filter_cutoff = 76 * 256;
    car.filter_keytrack = 32;
    car.filter_reso = 48;
    car.pan = -16;
    car.send = 96;
    car.lfo = LfoParams {
        mode: 1 << 3,
        rate: 88,
        pitch_depth: 16,
        amp_depth: 24,
        cutoff_depth: 16,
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

    dual.assert_blocks_exact(100, "fm+svf+lfo+noise+reverb key-on");

    dual.write_reg(reg::voice_reg(1, reg::voice::KEY), 0x00);
    dual.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x00);
    dual.write_reg(reg::voice_reg(2, reg::voice::KEY), 0x00);
    dual.assert_blocks_exact(150, "release+reverb-tail");
}

pub fn portamento_pingpong_8bit_and_sfx<C: AunChip>() {
    let mut dual = Dual::<C>::new();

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
    dual.assert_blocks_exact(20, "8bit-pingpong-initial");

    dual.write_pitch(0, 72 * 256);
    dual.assert_blocks_exact(40, "8bit-pingpong-portamento");

    let mask = (1u16 << 15).to_le_bytes();
    dual.write_reg(reg::SFX_GROUP_BASE, mask[0]);
    dual.write_reg(reg::SFX_GROUP_BASE + 1, mask[1]);
    dual.write_reg(reg::SFX_CTRL, 0x80);
    dual.write_reg(reg::SFX_VOLPAN, 0xE3);
    dual.write_reg(reg::SFX_NUM, 0);
    dual.assert_blocks_exact(20, "sfx-oneshot-with-portamento");

    assert_eq!(dual.rust.is_voice_active(15), dual.aun.is_voice_active(15));
    assert_eq!(
        dual.rust.read_reg(reg::voice_reg(15, reg::voice::SEND)),
        dual.aun.read_reg(reg::voice_reg(15, reg::voice::SEND))
    );
}

pub fn no_vol_eg_with_pitch_eg_loops_until_key_off<C: AunChip>() {
    let mut dual = Dual::<C>::new();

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
    dual.assert_blocks_exact(150, "no-vol-eg pitch-eg sustain");
    assert!(dual.rust.is_voice_active(0));
    assert!(dual.aun.is_voice_active(0));

    // Key-off stops immediately (silent on next block)
    dual.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x00);
    let r = dual.rust.render_block();
    let w = dual.aun.render_block();
    assert_eq!(r.m, w.m);
    assert!(!dual.rust.is_voice_active(0));
    assert!(!dual.aun.is_voice_active(0));
}

pub fn svf_max_cutoff_no_overflow<C: AunChip>() {
    let mut dual = Dual::<C>::new();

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
        dual.assert_blocks_exact(16, &format!("svf-max-cutoff mode={mode}"));
        dual.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x00);
        for _ in 0..20 {
            let r = dual.rust.render_block();
            let w = dual.aun.render_block();
            assert_eq!(r.m, w.m);
        }
    }
}

pub fn all_16_builtin_rom_waveforms<C: AunChip>() {
    let mut dual = Dual::<C>::new();

    // Test every built-in waveform 240..=255 with ZERO user PCM uploaded!
    for snum in 240u8..=255u8 {
        let p = basic_patch(snum);
        dual.write_data(DataTarget::Patch, 0, &p.to_bytes());
        dual.write_reg(reg::voice_reg(0, reg::voice::PATCH), 0);
        dual.write_pitch(0, 60 * 256);
        dual.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x80);
        dual.assert_blocks_exact(8, &format!("builtin-rom snum={snum}"));
        dual.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x00);
        for _ in 0..16 {
            let r = dual.rust.render_block();
            let w = dual.aun.render_block();
            assert_eq!(r.m, w.m);
        }
    }
}

pub fn soft_clip_with_overlapping_voices<C: AunChip>() {
    let mut dual = Dual::<C>::new();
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
        let wasm = dual.aun.render_block();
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

pub fn looped_16bit_pcm_with_lead_in<C: AunChip>() {
    let mut dual = Dual::<C>::new();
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

pub fn multiple_loop_wraps_per_sample<C: AunChip>() {
    for loop_mode in [0, SampleEntry::FLAG_PING_PONG] {
        let mut dual = Dual::<C>::new();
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

pub fn lfo_cutoff_and_delayed_amp<C: AunChip>() {
    let mut dual = Dual::<C>::new();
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
    p.slots[1] = tsc_synth::registers::Slot {
        eg: 2,
        dest: 8,
        depth: 127,
    }; // EG2 -> LFO Amp
    dual.write_data(DataTarget::Patch, 0, &p.to_bytes());

    dual.write_reg(reg::voice_reg(0, reg::voice::PATCH), 0);
    dual.write_pitch(0, 60 * 256);
    dual.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x80);
    dual.assert_blocks_exact(120, "lfo-slots-sustain");

    dual.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x00);
    dual.assert_blocks_exact(40, "lfo-slots-release");
}

/// Deterministic xorshift for the fuzz scenarios.
struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }

    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
}

/// Every oscillator path at once: 8/16-bit, forward and ping-pong loops from 1 sample up,
/// lead-in, one-shots, FM pairs and chains, high pitches, and frequent re-triggers.
pub fn oscillator_paths_fuzz<C: AunChip>() {
    let mut dual = Dual::<C>::new();
    let mut rng = Rng(std::env::var("TSC_FUZZ_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0x1234_5678));
    let pcm: Vec<u8> = (0..8192).map(|_| rng.next() as u8).collect();
    dual.write_data(DataTarget::Pcm, 0, &pcm);

    // Sample table entries 0..32: (start, loop start, loop end) in samples.
    for n in 0..32u32 {
        let is16 = n % 2 == 0;
        let kind = n / 2 % 4; // 0 forward loop, 1 ping-pong, 2 one-shot, 3 forward loop with lead-in
        let len = match n / 8 {
            0 => 1 + n % 4,
            1 => 4 + rng.below(30),
            2 => 30 + rng.below(100),
            _ => 200 + rng.below(1500),
        };
        let start = rng.below(1000);
        let lead = if kind == 3 { 1 + rng.below(80) } else { 0 };
        let ls = start + lead;
        let le = ls + len;
        let bytes = if is16 { 2 } else { 1 };
        let flags = match kind {
            0 | 3 => SampleEntry::FLAG_LOOP,
            1 => SampleEntry::FLAG_LOOP | SampleEntry::FLAG_PING_PONG,
            _ => 0,
        } | if is16 { SampleEntry::FLAG_16BIT } else { 0 };
        let entry = SampleEntry {
            start: start * bytes,
            loop_start: ls * bytes,
            loop_end: le * bytes,
            rate: [44_100, 450_560, 3_072_000, 16_000_000][rng.below(4) as usize],
            flags,
        };
        dual.write_data(
            DataTarget::SampleTable,
            n * SAMPLE_ENTRY_SIZE as u32,
            &entry.to_bytes(),
        );
    }

    // Patches 0..32 play sample n; even ones hold the volume EG so one-shots keep running ended.
    for n in 0..32u8 {
        let mut p = basic_patch(n);
        if n % 2 == 1 {
            p.slots[0].eg = 3;
        }
        p.eg[0].time = [0, 0, 0, 0, 4];
        p.eg[0].level = [127, 127, 127, 127, 0];
        p.level = 8;
        dual.write_data(
            DataTarget::Patch,
            n as u32 * PATCH_SIZE as u32,
            &p.to_bytes(),
        );
    }

    let mut any_nonzero = false;
    for b in 0..600 {
        for _ in 0..rng.below(4) {
            let v = rng.below(16) as usize;
            match rng.below(8) {
                0..=3 => {
                    dual.write_reg(reg::voice_reg(v, reg::voice::PATCH), rng.below(32) as u8);
                    let pitch = if rng.below(4) == 0 {
                        0xFFFF
                    } else {
                        rng.below(0x8000) as u16 + 0x2000
                    };
                    dual.write_pitch(v, pitch);
                    dual.write_reg(
                        reg::voice_reg(v, reg::voice::LINK),
                        (rng.below(3) == 0) as u8,
                    );
                    dual.write_reg(reg::voice_reg(v, reg::voice::KEY), 0x80);
                }
                4 => dual.write_reg(reg::voice_reg(v, reg::voice::KEY), 0),
                5 => {
                    let bend = rng.next() as u16;
                    dual.write_reg(reg::voice_reg(v, reg::voice::BEND_LO), bend as u8);
                    dual.write_reg(reg::voice_reg(v, reg::voice::BEND_HI), (bend >> 8) as u8);
                }
                6 => dual.write_pitch(v, rng.below(0x10000) as u16),
                _ => {
                    // Silent modulators give FM carriers a zero offset (the one-shot clamp rule).
                    let vol = if rng.below(3) == 0 {
                        0
                    } else {
                        64 + rng.below(64) as u8
                    };
                    dual.write_reg(reg::voice_reg(v, reg::voice::VOLUME), vol);
                }
            }
        }
        let r = dual.rust.render_block();
        let w = dual.aun.render_block();
        any_nonzero |= r.l.iter().any(|&s| s != 0);
        assert_eq!(
            (w.l, w.r, w.m),
            (r.l, r.r, r.m),
            "oscillator fuzz mismatch at block {b}"
        );
    }
    assert!(any_nonzero);
}

/// Control-rate paths: EG stage chains (zero, short and long times, key scaling, key-off at any
/// stage), portamento (legato and not) re-targeted mid-glide, every slot destination, LFO modes,
/// and every filter mode across the cutoff and resonance ranges.
pub fn control_paths_fuzz<C: AunChip>() {
    let mut dual = Dual::<C>::new();
    let mut rng = Rng(std::env::var("TSC_FUZZ_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0x8765_4321));
    dual.load_sine(0, 0);

    for n in 0..16u8 {
        let mut p = basic_patch(0);
        p.level = rng.below(128) as u8;
        p.filter_mode = rng.below(4) as u8;
        p.filter_cutoff = rng.below(0x10000) as u16;
        p.filter_keytrack = rng.next() as i8;
        p.filter_reso = rng.below(128) as u8;
        p.pan = (rng.below(128) as i8) - 64;
        p.send = rng.below(128) as u8;
        p.porta_time = if rng.below(3) == 0 {
            0
        } else {
            rng.below(128) as u8
        };
        p.porta_mode = rng.below(2) as u8;
        p.lfo = LfoParams {
            mode: rng.below(16) as u8,
            rate: rng.below(128) as u8,
            pitch_depth: rng.below(128) as u8,
            amp_depth: rng.below(128) as u8,
            cutoff_depth: rng.below(128) as u8,
        };
        for e in 0..3 {
            let mut time = [0u8; 5];
            for t in &mut time {
                *t = match rng.below(4) {
                    0 => 0,
                    1 => 1 + rng.below(20) as u8,
                    2 => 20 + rng.below(60) as u8,
                    _ => rng.below(128) as u8,
                };
            }
            let mut level = [0i8; 5];
            for l in &mut level {
                *l = rng.next() as i8;
            }
            p.eg[e] = EgParams {
                time,
                level,
                ks: rng.below(4) as u8,
            };
        }
        for slot in &mut p.slots {
            slot.eg = rng.below(4) as u8;
            slot.dest = rng.below(9) as u8;
            slot.depth = rng.next() as i8;
        }
        // Keep a volume EG on most patches so voices also end by release.
        if rng.below(4) != 0 {
            p.slots[0].eg = rng.below(3) as u8;
            p.slots[0].dest = 1;
        }
        dual.write_data(
            DataTarget::Patch,
            n as u32 * PATCH_SIZE as u32,
            &p.to_bytes(),
        );
    }

    let mut any_nonzero = false;
    for b in 0..800 {
        for _ in 0..rng.below(3) {
            let v = rng.below(16) as usize;
            match rng.below(10) {
                0..=2 => {
                    dual.write_reg(reg::voice_reg(v, reg::voice::PATCH), rng.below(16) as u8);
                    dual.write_pitch(v, rng.below(0x8000) as u16 + 0x2000);
                    dual.write_reg(reg::voice_reg(v, reg::voice::KEY), 0x80);
                }
                3 | 4 => dual.write_reg(reg::voice_reg(v, reg::voice::KEY), 0),
                // Pitch changes start (or re-target) portamento.
                5 | 6 => dual.write_pitch(v, rng.below(0x8000) as u16 + 0x2000),
                7 => {
                    let bend = rng.next() as u16;
                    dual.write_reg(reg::voice_reg(v, reg::voice::BEND_LO), bend as u8);
                    dual.write_reg(reg::voice_reg(v, reg::voice::BEND_HI), (bend >> 8) as u8);
                }
                _ => dual.write_reg(reg::voice_reg(v, reg::voice::VOLUME), rng.below(128) as u8),
            }
        }
        let r = dual.rust.render_block();
        let w = dual.aun.render_block();
        any_nonzero |= r.l.iter().any(|&s| s != 0);
        assert_eq!(
            (w.l, w.r, w.m),
            (r.l, r.r, r.m),
            "control fuzz mismatch at block {b}"
        );
    }
    assert!(any_nonzero);
}

/// A DATA port burst on the Aun side against the same bytes written one register at a time on
/// the reference: uploads in chunks, patch rewrites right before a key-on in the same block, bad
/// targets and addresses (status and error code), and enough writes in one block to flush the
/// event queue mid-burst.
pub fn data_burst_matches_register_writes<C: AunChip>() {
    let mut dual = Dual::<C>::new();
    let mut rng = Rng(std::env::var("TSC_FUZZ_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0x1357_9BDF));
    let burst = |dual: &mut Dual<C>, tgt: u8, addr: u32, data: &[u8]| {
        burst_as_writes(|o, v| dual.rust.write_reg(o, v), tgt, addr, data);
        dual.aun.write_data_burst(tgt, addr, data);
        for r in [reg::SND_STATUS, reg::SND_ERRCODE] {
            assert_eq!(dual.aun.read_reg(r), dual.rust.read_reg(r), "status {r:#x} after a burst");
        }
    };

    // PCM: a sine, uploaded in random chunks of 1..=256 bytes.
    let mut pcm = Vec::with_capacity(4096);
    for i in 0..2048 {
        let s = (30000.0 * (2.0 * std::f64::consts::PI * (i as f64) / 2048.0).sin()) as i16;
        pcm.extend_from_slice(&s.to_le_bytes());
    }
    let mut at = 0usize;
    while at < pcm.len() {
        let n = (1 + rng.below(256) as usize).min(pcm.len() - at);
        burst(&mut dual, DataTarget::Pcm as u8, at as u32, &pcm[at..at + n]);
        at += n;
    }
    let entry = SampleEntry {
        start: 0,
        loop_start: 0,
        loop_end: 4096,
        rate: 440 * 2048,
        flags: SampleEntry::FLAG_LOOP | SampleEntry::FLAG_16BIT,
    };
    burst(&mut dual, DataTarget::SampleTable as u8, 0, &entry.to_bytes());

    let mut any_nonzero = false;
    for block in 0..400 {
        for _ in 0..rng.below(4) {
            match rng.below(10) {
                // Rewrite a patch, then key on a voice with it in the same block.
                0..=4 => {
                    let n = rng.below(64) as u8;
                    let mut p = basic_patch(0);
                    p.level = rng.below(128) as u8;
                    p.filter_mode = rng.below(4) as u8;
                    p.filter_cutoff = rng.below(0x10000) as u16;
                    p.filter_reso = rng.below(128) as u8;
                    p.pan = (rng.below(128) as i8) - 64;
                    p.send = rng.below(128) as u8;
                    p.porta_time = rng.below(128) as u8;
                    let bytes = p.to_bytes();
                    burst(&mut dual, DataTarget::Patch as u8, n as u32 * PATCH_SIZE as u32, &bytes);
                    let v = rng.below(16) as usize;
                    dual.write_reg(reg::voice_reg(v, reg::voice::PATCH), n);
                    dual.write_pitch(v, 12000 + rng.below(9000) as u16);
                    dual.write_reg(reg::voice_reg(v, reg::voice::KEY), 0x80);
                }
                // Part of a patch only, mid-table.
                5 => {
                    let len = 1 + rng.below(64) as usize;
                    let data: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
                    let addr = rng.below((64 * PATCH_SIZE - len) as u32);
                    burst(&mut dual, DataTarget::Patch as u8, addr, &data);
                }
                // Out of range or a bad target: the error bit and code.
                6 => {
                    let len = rng.below(9) as usize;
                    let data: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
                    if rng.below(2) == 0 {
                        burst(&mut dual, 4 + rng.below(252) as u8, rng.below(64), &data);
                    } else {
                        burst(&mut dual, DataTarget::Patch as u8, 64 * PATCH_SIZE as u32 - 3, &data);
                    }
                }
                // An empty burst still sets the address and target.
                7 => burst(&mut dual, DataTarget::Seq as u8, rng.below(32768), &[]),
                // Enough bursts in one block to fill and flush the event queue (1024 events).
                8 => {
                    for k in 0..5u32 {
                        let data: Vec<u8> = (0..256).map(|_| rng.next() as u8).collect();
                        burst(&mut dual, DataTarget::Seq as u8, k * 256, &data);
                    }
                }
                _ => {
                    let v = rng.below(16) as usize;
                    dual.write_reg(reg::voice_reg(v, reg::voice::KEY), 0x00);
                }
            }
        }
        let r = dual.rust.render_block();
        let w = dual.aun.render_block();
        any_nonzero |= r.l.iter().any(|&s| s != 0);
        assert_eq!((w.l, w.r, w.m), (r.l, r.r, r.m), "burst parity mismatch at block {block}");
        for v in 0..16 {
            assert_eq!(dual.aun.is_voice_active(v), dual.rust.is_voice_active(v), "voice {v} at block {block}");
        }
        for r in [reg::SND_STATUS, reg::SND_ERRCODE] {
            assert_eq!(dual.aun.read_reg(r), dual.rust.read_reg(r), "status {r:#x} at block {block}");
        }
    }
    assert!(any_nonzero, "expected non-zero audio");
}

/// Voice register readback before and after each render while SFX and voice writes share a
/// block: an SFX resets registers from the next render on, and later writes must still win.
pub fn voice_readback_around_sfx<C: AunChip>() {
    let mut dual = Dual::<C>::new();
    let mut rng = Rng(0x2468_ACE1);
    dual.load_sine(0, 0);
    let check = |dual: &mut Dual<C>, label: &str| {
        for o in 0x100u16..0x140 {
            assert_eq!(dual.aun.read_reg(o), dual.rust.read_reg(o), "{label}: reg {o:#x}");
        }
    };
    for block in 0..300 {
        for _ in 0..rng.below(12) {
            match rng.below(4) {
                0 => dual.write_reg(reg::SFX_CTRL, rng.below(4) as u8 | (rng.below(2) as u8) << 7),
                1 => dual.write_reg(reg::SFX_GROUP_BASE + rng.below(8) as u16, rng.next() as u8),
                2 => dual.write_reg(reg::SFX_NUM, 0),
                _ => dual.write_reg(0x100 + rng.below(4) as u16 * 16 + rng.below(13) as u16, rng.next() as u8),
            }
        }
        check(&mut dual, &format!("block {block} before render"));
        let (r, w) = (dual.rust.render_block(), dual.aun.render_block());
        assert!(w.l == r.l && w.r == r.r && w.m == r.m, "block {block}: audio mismatch");
        check(&mut dual, &format!("block {block} after render"));
    }
}

/// Telemetry readback (active mask, peaks, scope, meters, trigger counters) before and after
/// each render, over enough blocks for the scope ring to wrap many times and across a reset
/// of every voice.
pub fn telemetry_readback<C: AunChip>() {
    let mut dual = Dual::<C>::new();
    let mut rng = Rng(0x1357_9BDF);
    dual.load_sine(0, 0);
    dual.write_reg(reg::MASTER_VOL, 127);
    let check = |dual: &mut Dual<C>, label: &str| {
        for o in (0x002u16..0x008).chain(0x080..0x0A0).chain(0x0C0..0x100) {
            assert_eq!(dual.aun.read_reg(o), dual.rust.read_reg(o), "{label}: reg {o:#x}");
        }
    };
    let mut scopes = std::collections::HashSet::new();
    for block in 0..120 {
        for _ in 0..rng.below(4) {
            let v = 0x100 + rng.below(16) as u16 * 16;
            dual.write_reg(v + reg::voice::PITCH_HI, 40 + rng.below(60) as u8);
            dual.write_reg(v + reg::voice::VOLUME, rng.below(128) as u8);
            dual.write_reg(v, if rng.below(3) == 0 { 0 } else { 0x80 });
        }
        if block % 8 == 0 {
            check(&mut dual, &format!("block {block} before render"));
        }
        let (r, w) = (dual.rust.render_block(), dual.aun.render_block());
        assert!(w.l == r.l && w.r == r.r && w.m == r.m, "block {block}: audio mismatch");
        check(&mut dual, &format!("block {block} after render"));
        scopes.insert((0x0C0u16..0x100).map(|o| dual.rust.read_reg(o)).collect::<Vec<_>>());
    }
    assert!(scopes.len() > 60, "the scope must carry a changing signal");
}
