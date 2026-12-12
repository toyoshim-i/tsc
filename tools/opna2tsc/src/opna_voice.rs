use fmpack::opna::{Opna, OPNA_SAMPLE_RATE_PC88};

/// One operator of a 4-operator OPN/OPNA FM voice.
#[derive(Debug, Clone, Copy)]
pub struct OpnaOp {
    pub dt: u8,
    pub ml: u8,
    pub tl: u8,
    pub ks: u8,
    pub ar: u8,
    pub dr: u8,
    pub sr: u8,
    pub sl: u8,
    pub rr: u8,
}

/// Decoded MUCOM88 voice entry (32 bytes in .dat voice bank).
///
/// MUCOM88 stores operators in hardware slot order: `[S1, S3, S2, S4]`,
/// corresponding to YM2608 register offsets `+0, +4, +8, +12`.
#[derive(Debug, Clone)]
pub struct MucomVoice {
    pub id: usize,
    pub name: String,
    pub alg: u8,
    pub fb: u8,
    pub ops: [OpnaOp; 4],
}

impl MucomVoice {
    pub fn from_bank(bank: &[u8], id: usize) -> Option<Self> {
        let off = id * 32;
        if off + 32 > bank.len() {
            return None;
        }
        let rec = &bank[off..off + 32];
        let p = &rec[1..26];
        let name = String::from_utf8_lossy(&rec[26..32])
            .trim_matches(|c: char| c == '\0' || c == ' ')
            .to_string();
        let fb = (p[24] >> 3) & 7;
        let alg = p[24] & 7;
        let mut ops = [OpnaOp {
            dt: 0,
            ml: 0,
            tl: 0,
            ks: 0,
            ar: 0,
            dr: 0,
            sr: 0,
            sl: 0,
            rr: 0,
        }; 4];
        for i in 0..4 {
            ops[i] = OpnaOp {
                dt: (p[i] >> 4) & 7,
                ml: p[i] & 15,
                tl: p[4 + i] & 127,
                ks: (p[8 + i] >> 6) & 3,
                ar: p[8 + i] & 31,
                dr: p[12 + i] & 31,
                sr: p[16 + i] & 31,
                sl: (p[20 + i] >> 4) & 15,
                rr: p[20 + i] & 15,
            };
        }
        Some(Self {
            id,
            name,
            alg,
            fb,
            ops,
        })
    }

    /// True if any operator uses ML=0 (0.5x sub-octave multiplier), which means
    /// the true fundamental period may be 2x the nominal note period.
    pub fn has_half_mul(&self) -> bool {
        self.ops.iter().any(|op| op.ml == 0)
    }
}

/// Convert MIDI note to YM2608 (block, fnum) and exact resulting frequency in Hz.
pub fn midi_to_opna_fnum(midi_note: u8) -> (u8, u16, f64) {
    let fs_opna = 7_987_200.0 / 144.0;
    let target_hz = 440.0 * 2.0f64.powf((midi_note as f64 - 69.0) / 12.0);
    // Find block (0..=7) so fnum sits cleanly in [512..=1536] when possible.
    let mut best_block = 4u8;
    let mut best_fnum = 1040u16;
    let mut best_err = f64::MAX;
    for block in 0..=7u8 {
        let scale = (1u64 << (21 - block)) as f64;
        let fnum_f = target_hz * scale / fs_opna;
        let fnum = (fnum_f.round() as i64).clamp(1, 2047) as u16;
        let actual_hz = fs_opna * (fnum as f64) / scale;
        let err = (actual_hz - target_hz).abs() / target_hz;
        // Prefer larger fnum (better pitch precision) when error is similar
        if err < best_err || ((err - best_err).abs() < 1e-5 && fnum > best_fnum && fnum <= 1800) {
            best_err = err;
            best_block = block;
            best_fnum = fnum;
        }
    }
    let actual_hz = fs_opna * (best_fnum as f64) / ((1u64 << (21 - best_block)) as f64);
    (best_block, best_fnum, actual_hz)
}

/// Render a single note of an OPNA FM voice via `fmpack::opna::Opna`,
/// resampled to 48 kHz mono `f32` in `[-1.0, 1.0]`.
///
/// When `freeze_env` is true, all operators use instant attack (`AR=31`) and zero decay
/// (`DR=0, SR=0`), with decayed modulators held at their sustain attenuation (`TL + SL*4`),
/// producing a 100% stationary waveform with the exact original `DT` detune beating/resonance
/// for click-free, droop-free loop extraction!
///
/// Returns `(samples_48k, exact_fundamental_hz)`.
pub fn render_opna_voice_opts(
    voice: &MucomVoice,
    midi_note: u8,
    hold_sec: f64,
    release_sec: f64,
    zero_detune: bool,
    freeze_env: bool,
) -> (Vec<f32>, f64) {
    let mut opna = Opna::new_with_ram();
    // Enable FM channel 0 L+R pan
    opna.write_reg(0, 0xB4, 0xC0);

    // Load 4 operators into channel 0 (slot offsets +0, +4, +8, +12 = S1, S3, S2, S4)
    for (slot_idx, op) in voice.ops.iter().enumerate() {
        let off = (slot_idx as u8) * 4;
        let dt = if zero_detune { 0 } else { op.dt & 7 };
        let (tl, ar, dr, sr, sl) = if freeze_env {
            // If an operator decays (DR > 0), hold it near its sustain level (SL * 3 dB = SL * 4 TL units)
            let tl_sus = if op.dr > 0 && op.sl < 15 {
                (op.tl as u16 + (op.sl as u16) * 4).min(127) as u8
            } else {
                op.tl & 127
            };
            (tl_sus, 31u8, 0u8, 0u8, 0u8)
        } else {
            (op.tl & 127, op.ar & 31, op.dr & 31, op.sr & 31, op.sl & 15)
        };
        opna.write_reg(0, 0x30 + off, (dt << 4) | (op.ml & 15));
        opna.write_reg(0, 0x40 + off, tl);
        opna.write_reg(0, 0x50 + off, ((op.ks & 3) << 6) | ar);
        opna.write_reg(0, 0x60 + off, dr);
        opna.write_reg(0, 0x70 + off, sr);
        opna.write_reg(0, 0x80 + off, (sl << 4) | (op.rr & 15));
        opna.write_reg(0, 0x90 + off, 0); // SSG-EG off
    }
    opna.write_reg(0, 0xB0, ((voice.fb & 7) << 3) | (voice.alg & 7));

    let (block, fnum, f0_hz) = midi_to_opna_fnum(midi_note);
    opna.write_reg(0, 0xA4, ((block & 7) << 3) | (((fnum >> 8) & 7) as u8));
    opna.write_reg(0, 0xA0, (fnum & 0xFF) as u8);

    // Key-on all 4 slots of channel 0
    opna.write_reg(0, 0x28, 0xF0);

    let fs_opna = OPNA_SAMPLE_RATE_PC88 as f64;
    let hold_native = (hold_sec * fs_opna).round() as usize;
    let rel_native = (release_sec * fs_opna).round() as usize;
    let total_native = hold_native + rel_native;

    let mut native = Vec::with_capacity(total_native);
    for i in 0..total_native {
        if i == hold_native {
            opna.write_reg(0, 0x28, 0x00);
        }
        let s = opna.next_sample_split();
        let mono = (s.fm.0 as f32 + s.fm.1 as f32) * 0.5 / 32768.0;
        native.push(mono);
    }

    let exact_fs_opna = 7_987_200.0 / 144.0;
    let total_48k = ((hold_sec + release_sec) * 48_000.0).round() as usize;
    let mut out = Vec::with_capacity(total_48k);
    let ratio = exact_fs_opna / 48_000.0;
    for i in 0..total_48k {
        let pos = i as f64 * ratio;
        let idx = pos.floor() as isize;
        let frac = (pos - idx as f64) as f32;
        let get = |k: isize| -> f32 {
            if k < 0 {
                native[0]
            } else if (k as usize) >= native.len() {
                0.0
            } else {
                native[k as usize]
            }
        };
        let y0 = get(idx - 1);
        let y1 = get(idx);
        let y2 = get(idx + 1);
        let y3 = get(idx + 2);
        let c0 = y1;
        let c1 = 0.5 * (y2 - y0);
        let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
        let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
        out.push(((c3 * frac + c2) * frac + c1) * frac + c0);
    }

    (out, f0_hz)
}

/// Convenience wrapper for standard (non-frozen) OPNA voice rendering.
pub fn render_opna_voice(
    voice: &MucomVoice,
    midi_note: u8,
    hold_sec: f64,
    release_sec: f64,
    zero_detune: bool,
) -> (Vec<f32>, f64) {
    render_opna_voice_opts(voice, midi_note, hold_sec, release_sec, zero_detune, false)
}

/// Split an `ALG=4` OPNA voice into one of its two independent 2-op stacks:
/// - `stack == 0`: `S1 -> S2` (mutes `S4` carrier with `TL=127`)
/// - `stack == 1`: `S3 -> S4` (mutes `S2` carrier with `TL=127`)
pub fn split_alg4_stack(voice: &MucomVoice, stack: usize) -> MucomVoice {
    let mut v = voice.clone();
    if stack == 0 {
        // Mute S4 (index 3) and S3 (index 1)
        v.ops[1].tl = 127;
        v.ops[3].tl = 127;
    } else {
        // Mute S2 (index 2) and S1 (index 0)
        v.ops[0].tl = 127;
        v.ops[2].tl = 127;
    }
    v
}

/// Measure the exact detune pitch offset (in TSC-16 `1/256` semitone units) of an `ALG=4` stack
/// relative to `DT=0`, using YM2608's hardware detune step table (`DT1_TABLE`).
pub fn stack_detune_bend_units(voice: &MucomVoice, stack: usize, midi_note: u8) -> i16 {
    // For ALG=4 (2-carrier): stack 0 -> S2 (idx 2), stack 1 -> S4 (idx 3).
    // For single-carrier cross-detuned swells (e.g. ALG=0): stack 0 -> S1 (idx 0), stack 1 -> S4 (idx 3).
    let op_idx = if voice.alg == 4 {
        if stack == 0 { 2 } else { 3 }
    } else if stack == 0 {
        0
    } else {
        3
    };
    let op = voice.ops[op_idx];
    let dt_mag = (op.dt & 3) as usize;
    if dt_mag == 0 {
        return 0;
    }
    let sign = if (op.dt & 4) != 0 { -1.0 } else { 1.0 };

    // Standard YM2608 DT1_TABLE (key_code 0..=31, dt_mag 0..=3)
    const DT1: [[u8; 4]; 32] = [
        [0, 0, 1, 2], [0, 0, 1, 2], [0, 0, 1, 2], [0, 0, 1, 2],
        [0, 1, 2, 2], [0, 1, 2, 3], [0, 1, 2, 3], [0, 1, 2, 3],
        [0, 1, 2, 4], [0, 1, 3, 4], [0, 1, 3, 4], [0, 1, 3, 5],
        [0, 2, 4, 5], [0, 2, 4, 6], [0, 2, 4, 6], [0, 2, 5, 7],
        [0, 2, 5, 8], [0, 3, 6, 8], [0, 3, 6, 9], [0, 3, 7, 10],
        [0, 4, 8, 11], [0, 4, 8, 12], [0, 4, 9, 13], [0, 5, 10, 14],
        [0, 5, 11, 16], [0, 6, 12, 17], [0, 6, 13, 19], [0, 7, 14, 20],
        [0, 8, 16, 22], [0, 8, 16, 22], [0, 8, 16, 22], [0, 8, 16, 22],
    ];

    let (block, fnum, _f0) = midi_to_opna_fnum(midi_note);
    // YM2608 keycode: (block << 2) | fnum_top2
    let f11 = (fnum >> 10) & 1;
    let f10 = (fnum >> 9) & 1;
    let f9 = (fnum >> 8) & 1;
    let f8 = (fnum >> 7) & 1;
    let kc_low = (f11 << 1) | ((f11 & (f10 | f9 | f8)) | (!f11 & f10 & f9 & f8));
    let kc = (((block as usize) << 2) | (kc_low as usize)).min(31);

    let dt_inc = DT1[kc][dt_mag] as f64;
    let base_inc = ((fnum as u32) << block) as f64 / 2.0; // phase inc before MUL
    let mul = if op.ml == 0 { 0.5 } else { op.ml as f64 };
    // YM2608 applies DT1 before MUL: actual_inc = (base_inc + sign * dt_inc) * mul
    // Wait: relative pitch ratio is (base_inc + sign * dt_inc) / base_inc (independent of MUL? Wait:
    // on YM2608 DT1 is added BEFORE MUL, so ratio = (base_inc + sign * dt_inc) / base_inc!)
    let _ = mul;
    let ratio = ((base_inc + sign * dt_inc) / base_inc).max(0.5);
    let semitones = 12.0 * ratio.log2();
    (semitones * 256.0).round().clamp(-32768.0, 32767.0) as i16
}
