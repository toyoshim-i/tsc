//! Built-in procedural waveforms and factory standalone patches so the VST3
//! is immediately playable without external WAV files.

use crate::bank::{FmModulator, PatchParams, PatchReverb, StandalonePatch, StandaloneSample};
use std::f64::consts::PI;

// ---------------------------------------------------------------------------
// 1-Cycle Waveforms (L0 = 1024, 16-bit, 2 KB each, RATE = 440 * 1024 = 450560)
// ---------------------------------------------------------------------------

fn make_cycle_1024(name: &str, f: impl Fn(f64) -> f64) -> StandaloneSample {
    let mut pcm = Vec::with_capacity(1024 * 2);
    for i in 0..1024 {
        let phase = (i as f64) / 1024.0;
        let s = (f(phase) * 30000.0).round().clamp(-32768.0, 32767.0) as i16;
        pcm.extend_from_slice(&s.to_le_bytes());
    }
    StandaloneSample {
        name: name.to_string(),
        pcm,
        is_16bit: true,
        loop_enabled: true,
        ping_pong: false,
        start: 0,
        loop_start: 0,
        loop_end: 1024,
        source_rate: 440 * 1024,
        root_note: 69,
        fine_cents: 0,
        pack_16bit: None,
        pack_rate: None,
    }
}

pub fn wave_sine_1024() -> StandaloneSample {
    make_cycle_1024("Sine_1024", |p| (2.0 * PI * p).sin())
}

pub fn wave_triangle_1024() -> StandaloneSample {
    make_cycle_1024("Tri_1024", |p| {
        let mut acc = 0.0;
        for k in 0..8 {
            let h = (2 * k + 1) as f64;
            let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
            acc += sign * (2.0 * PI * h * p).sin() / (h * h);
        }
        acc * 0.82
    })
}

pub fn wave_saw_1024() -> StandaloneSample {
    make_cycle_1024("Saw_1024", |p| {
        let mut acc = 0.0;
        for h in 1..=24 {
            acc += (2.0 * PI * (h as f64) * p).sin() / (h as f64);
        }
        acc * 0.62
    })
}

pub fn wave_pulse_1024(name: &str, duty: f64) -> StandaloneSample {
    make_cycle_1024(name, |p| {
        let mut acc = 0.0;
        for h in 1..=24 {
            let hf = h as f64;
            let amp = (PI * hf * duty).sin() / hf;
            acc += amp * (2.0 * PI * hf * p).cos();
        }
        acc * 0.72
    })
}

pub fn wave_organ_1024() -> StandaloneSample {
    make_cycle_1024("Organ_1024", |p| {
        let t = 2.0 * PI * p;
        (t.sin() * 0.45
            + (2.0 * t).sin() * 0.30
            + (3.0 * t).sin() * 0.22
            + (4.0 * t).sin() * 0.16
            + (6.0 * t).sin() * 0.10
            + (8.0 * t).sin() * 0.08)
            * 0.85
    })
}

pub fn wave_bell_1024() -> StandaloneSample {
    make_cycle_1024("Bell_1024", |p| {
        let t = 2.0 * PI * p;
        (t.sin() * 0.50
            + (2.0 * t).sin() * 0.25
            + (5.0 * t).sin() * 0.20
            + (7.0 * t).sin() * 0.14
            + (11.0 * t).sin() * 0.09)
            * 0.85
    })
}

// ---------------------------------------------------------------------------
// Procedural One-Shot Drums & Plucked PCM (24 kHz, compact for 256 KB SRAM)
// ---------------------------------------------------------------------------

struct Lcg(u32);
impl Lcg {
    fn next_f64(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        ((self.0 >> 8) as f64 / 8_388_608.0) - 1.0
    }
}

fn encode_8bit_oneshot(name: &str, sr: u32, samples: &[f64]) -> StandaloneSample {
    let mut pcm = Vec::with_capacity(samples.len());
    for &s in samples {
        let v = (s * 127.0).round().clamp(-128.0, 127.0) as i8;
        pcm.push(v as u8);
    }
    StandaloneSample {
        name: name.to_string(),
        pcm,
        is_16bit: false,
        loop_enabled: false,
        ping_pong: false,
        start: 0,
        loop_start: 0,
        loop_end: samples.len() as u32,
        source_rate: sr,
        root_note: 69,
        fine_cents: 0,
        pack_16bit: None,
        pack_rate: None,
    }
}

pub fn wave_kick_909() -> StandaloneSample {
    let sr = 24_000u32;
    let len = 3_600usize; // 150 ms (~3.6 KB)
    let mut out = Vec::with_capacity(len);
    let mut phase = 0.0f64;
    for i in 0..len {
        let t = i as f64 / sr as f64;
        let freq = 48.0 + 180.0 * (-t * 42.0).exp();
        phase += 2.0 * PI * freq / sr as f64;
        let body = phase.sin() * (-t * 16.0).exp();
        let click = (2.0 * PI * 1400.0 * t).sin() * (-t * 240.0).exp() * 0.45;
        out.push((body + click).tanh());
    }
    encode_8bit_oneshot("Kick_909", sr, &out)
}

pub fn wave_snare_crisp() -> StandaloneSample {
    let sr = 24_000u32;
    let len = 4_000usize; // ~167 ms (~4 KB)
    let mut rng = Lcg(0xCAFE_BABE);
    let mut out = Vec::with_capacity(len);
    let mut lp = 0.0f64;
    for i in 0..len {
        let t = i as f64 / sr as f64;
        let tone = (2.0 * PI * (185.0 + 40.0 * (-t * 40.0).exp()) * t).sin() * (-t * 28.0).exp();
        let raw = rng.next_f64();
        lp += (raw - lp) * 0.45;
        let hp_noise = (raw - lp * 0.5) * (-t * 18.0).exp();
        out.push((tone * 0.65 + hp_noise * 0.75).clamp(-1.0, 1.0));
    }
    encode_8bit_oneshot("Snare_Crisp", sr, &out)
}

pub fn wave_hihat(name: &str, len: usize, decay: f64) -> StandaloneSample {
    let sr = 24_000u32;
    let mut rng = Lcg(0x1357_9BDF);
    let mut out = Vec::with_capacity(len);
    let mut prev = 0.0f64;
    for i in 0..len {
        let t = i as f64 / sr as f64;
        let n = rng.next_f64();
        let hp = n - prev * 0.85;
        prev = n;
        let metal = ((2.0 * PI * 3210.0 * t).sin()
            + (2.0 * PI * 4730.0 * t).sin()
            + (2.0 * PI * 6890.0 * t).sin())
            * 0.18;
        let env = (-t * decay).exp();
        out.push(((hp * 0.65 + metal) * env).clamp(-1.0, 1.0));
    }
    encode_8bit_oneshot(name, sr, &out)
}

pub fn wave_tom_mid() -> StandaloneSample {
    let sr = 24_000u32;
    let len = 4_800usize; // 200 ms (~4.8 KB)
    let mut out = Vec::with_capacity(len);
    let mut phase = 0.0f64;
    for i in 0..len {
        let t = i as f64 / sr as f64;
        let freq = 115.0 + 75.0 * (-t * 22.0).exp();
        phase += 2.0 * PI * freq / sr as f64;
        let s = phase.sin() * (-t * 14.0).exp();
        out.push(s);
    }
    encode_8bit_oneshot("Tom_Mid", sr, &out)
}

pub fn wave_clap_808() -> StandaloneSample {
    let sr = 24_000u32;
    let len = 4_400usize;
    let mut rng = Lcg(0xDEAD_BEEF);
    let mut out = Vec::with_capacity(len);
    let mut lp = 0.0f64;
    for i in 0..len {
        let t = i as f64 / sr as f64;
        let burst = if t < 0.030 {
            let sub = (t % 0.010) / 0.010;
            (1.0 - sub).powf(2.5)
        } else {
            (-((t - 0.030) * 20.0)).exp() * 0.8
        };
        let n = rng.next_f64();
        lp += (n - lp) * 0.35;
        let bp = (n - lp) * 1.4;
        out.push((bp * burst).clamp(-1.0, 1.0));
    }
    encode_8bit_oneshot("Clap_808", sr, &out)
}

/// Karplus-Strong plucked string sample (A3 = 220 Hz at 24 kHz, looped tail, ~8 KB).
pub fn wave_pluck_ks() -> StandaloneSample {
    let sr = 24_000u32;
    let period = 109usize; // 24000 / 220.18 Hz ≈ A3 (MIDI 57)
    let total = 4_096usize;
    let mut rng = Lcg(0x2468_ACE0);
    let mut buf = vec![0.0f64; total];
    for s in buf.iter_mut().take(period) {
        *s = rng.next_f64();
    }
    for i in period..total {
        buf[i] = 0.496 * (buf[i - period] + buf[i - period + 1]);
    }
    let mut pcm = Vec::with_capacity(total * 2);
    for &s in &buf {
        let v = (s * 30000.0).round().clamp(-32768.0, 32767.0) as i16;
        pcm.extend_from_slice(&v.to_le_bytes());
    }
    StandaloneSample {
        name: "Pluck_KS".to_string(),
        pcm,
        is_16bit: true,
        loop_enabled: true,
        ping_pong: false,
        start: 0,
        loop_start: (total - period * 4) as u32,
        loop_end: total as u32,
        source_rate: sr,
        root_note: 57, // A3 -> RATE automatically scales to A4
        fine_cents: 0,
        pack_16bit: None,
        pack_rate: None,
    }
}

// ---------------------------------------------------------------------------
// Compact 16-bit Looped & One-Shot PCM Waveforms (~24 kHz)
// ---------------------------------------------------------------------------

/// Simple biquad bandpass/resonator helper for formant & body shaping.
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Biquad {
    fn bandpass(sr: f64, fc: f64, q: f64) -> Self {
        let w0 = 2.0 * PI * fc / sr;
        let alpha = w0.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        Self {
            b0: alpha / a0,
            b1: 0.0,
            b2: -alpha / a0,
            a1: (-2.0 * w0.cos()) / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn lowpass(sr: f64, fc: f64, q: f64) -> Self {
        let w0 = 2.0 * PI * fc / sr;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        Self {
            b0: ((1.0 - cos_w0) * 0.5) / a0,
            b1: (1.0 - cos_w0) / a0,
            b2: ((1.0 - cos_w0) * 0.5) / a0,
            a1: (-2.0 * cos_w0) / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn process(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

fn encode_16bit_sample(
    name: &str,
    sr: u32,
    root_note: u8,
    loop_enabled: bool,
    loop_start: u32,
    samples: &[f64],
) -> StandaloneSample {
    let peak = samples.iter().fold(0.0f64, |a, &b| a.max(b.abs())).max(1e-6);
    let gain = 29000.0 / peak;
    let mut pcm = Vec::with_capacity(samples.len() * 2);
    for &s in samples {
        let v = (s * gain).round().clamp(-32768.0, 32767.0) as i16;
        pcm.extend_from_slice(&v.to_le_bytes());
    }
    StandaloneSample {
        name: name.to_string(),
        pcm,
        is_16bit: true,
        loop_enabled,
        ping_pong: false,
        start: 0,
        loop_start,
        loop_end: samples.len() as u32,
        source_rate: sr,
        root_note,
        fine_cents: 0,
        pack_16bit: None,
        pack_rate: None,
    }
}

/// SFC Choir "Aah": 3 detuned saws through vowel-A formants (730/1090/2440 Hz), seamless loop.
pub fn wave_sfc_choir_aah() -> StandaloneSample {
    let period = 109usize;
    let sr = (220 * period) as u32; // 23,980 Hz -> period 109 = exact A3 (220 Hz)
    let cycles = 36usize;
    let loop_len = period * cycles; // 3,924 samples (~7.8 KB)
    // Run 2x loop_len and take the second half so filter state wraps seamlessly!
    let total = loop_len * 2;
    let mut f1 = Biquad::bandpass(sr as f64, 730.0, 6.0);
    let mut f2 = Biquad::bandpass(sr as f64, 1090.0, 8.0);
    let mut f3 = Biquad::bandpass(sr as f64, 2440.0, 10.0);
    let mut lp = Biquad::lowpass(sr as f64, 4200.0, 0.707);

    let detunes = [0.0, 1.0 / cycles as f64, -1.0 / cycles as f64];
    let mut out = Vec::with_capacity(loop_len);
    for i in 0..total {
        let p = i as f64 / period as f64;
        let mut raw = 0.0;
        for &dt in &detunes {
            let ph = (p * (1.0 + dt)).fract();
            raw += 2.0 * ph - 1.0;
        }
        raw *= 0.33;
        let y = f1.process(raw) * 1.1 + f2.process(raw) * 0.85 + f3.process(raw) * 0.35;
        let warm = lp.process(y);
        if i >= loop_len {
            out.push(warm);
        }
    }
    encode_16bit_sample("SFC_Choir_Aah", sr, 57, true, 0, &out)
}

/// SFC Strings Ensemble: 5 seamlessly-detuned saws shaped by violin body resonances.
pub fn wave_sfc_strings() -> StandaloneSample {
    let period = 109usize;
    let sr = (220 * period) as u32;
    let cycles = 36usize;
    let loop_len = period * cycles;
    let total = loop_len * 2;

    let mut body1 = Biquad::bandpass(sr as f64, 290.0, 2.2);
    let mut body2 = Biquad::bandpass(sr as f64, 540.0, 2.5);
    let mut air = Biquad::bandpass(sr as f64, 2600.0, 3.0);
    let mut lp = Biquad::lowpass(sr as f64, 5200.0, 0.707);

    let detunes = [
        -2.0 / cycles as f64,
        -1.0 / cycles as f64,
        0.0,
        1.0 / cycles as f64,
        2.0 / cycles as f64,
    ];
    let mut out = Vec::with_capacity(loop_len);
    for i in 0..total {
        let p = i as f64 / period as f64;
        let mut raw = 0.0;
        for (k, &dt) in detunes.iter().enumerate() {
            let ph = (p * (1.0 + dt) + (k as f64 * 0.19)).fract();
            raw += 2.0 * ph - 1.0;
        }
        raw *= 0.2;
        let shaped = raw * 0.35
            + body1.process(raw) * 0.75
            + body2.process(raw) * 0.65
            + air.process(raw) * 0.30;
        let warm = lp.process(shaped);
        if i >= loop_len {
            out.push(warm);
        }
    }
    encode_16bit_sample("SFC_Strings", sr, 57, true, 0, &out)
}

/// SFC Flute: breathy chiff attack + warm looped flute tone (A4 = 440 Hz).
pub fn wave_sfc_flute() -> StandaloneSample {
    let period = 54usize;
    let sr = (440 * period) as u32; // 23,760 Hz -> period 54 = exact A4 (440 Hz)
    let atk_len = period * 28; // ~63 ms breathy attack
    let loop_len = period * 16; // seamless 16-cycle loop
    let total = atk_len + loop_len;
    let mut rng = Lcg(0x5F1C_F107);
    let mut breath_bp = Biquad::bandpass(sr as f64, 1900.0, 3.5);
    let mut out = Vec::with_capacity(total);

    let mut phase = 0.0f64;
    for i in 0..total {
        let t = i as f64 / sr as f64;
        let pitch_env = if i < atk_len {
            1.0 - 0.018 * (-t * 45.0).exp()
        } else {
            1.0
        };
        if i == atk_len {
            // Snap phase cleanly to 0 at loop_start for seamless looping
            phase = 0.0;
        }
        let body = (2.0 * PI * phase).sin() * 0.78
            + (4.0 * PI * phase).sin() * 0.18
            + (6.0 * PI * phase).sin() * 0.05;
        let body_env = (t * 24.0).min(1.0);
        let chiff = breath_bp.process(rng.next_f64()) * (-t * 32.0).exp() * 0.55;
        out.push(body * body_env + chiff);
        phase += pitch_env / period as f64;
    }
    encode_16bit_sample("SFC_Flute", sr, 69, true, atk_len as u32, &out)
}

/// SFC Distortion Guitar: Karplus-Strong A2 (110 Hz) through tube overdrive + cab filter.
pub fn wave_sfc_dist_guitar() -> StandaloneSample {
    let period = 218usize;
    let sr = (110 * period) as u32; // 23,980 Hz -> exact A2 (110 Hz)
    let total = period * 18; // ~3,924 samples (~7.8 KB)
    let mut rng = Lcg(0x6174_A123);
    let mut buf = vec![0.0f64; total];
    for s in buf.iter_mut().take(period) {
        *s = rng.next_f64();
    }
    for i in period..total {
        buf[i] = 0.4985 * (buf[i - period] + buf[i - period + 1]);
    }
    let mut cab_bp = Biquad::bandpass(sr as f64, 1550.0, 1.4);
    let mut cab_lp = Biquad::lowpass(sr as f64, 3600.0, 0.8);
    let mut out = Vec::with_capacity(total);
    for &x in &buf {
        let driven = (x * 5.2 + 0.12).tanh() - 0.12f64.tanh();
        let shaped = cab_lp.process(driven * 0.55 + cab_bp.process(driven) * 0.85);
        out.push(shaped);
    }
    let loop_start = (total - period * 4) as u32;
    encode_16bit_sample("SFC_DistGtr", sr, 45, true, loop_start, &out)
}

/// SFC Marimba: wooden bar modes (1 : 3.98 : 9.6) + short mallet transient (A4 = 440 Hz).
pub fn wave_sfc_marimba() -> StandaloneSample {
    let sr = 24_000u32;
    let len = 3_000usize; // 125 ms (~6 KB)
    let mut rng = Lcg(0xAA12_3456);
    let mut click_bp = Biquad::bandpass(sr as f64, 2200.0, 2.5);
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        let t = i as f64 / sr as f64;
        let f0 = 440.0;
        let m1 = (2.0 * PI * f0 * t).sin() * (-t * 20.0).exp();
        let m2 = (2.0 * PI * f0 * 3.98 * t).sin() * (-t * 65.0).exp() * 0.42;
        let m3 = (2.0 * PI * f0 * 9.6 * t).sin() * (-t * 160.0).exp() * 0.16;
        let mallet = click_bp.process(rng.next_f64()) * (-t * 280.0).exp() * 0.55;
        out.push(m1 + m2 + m3 + mallet);
    }
    encode_16bit_sample("SFC_Marimba", sr, 69, false, 0, &out)
}

/// SFC Timpani: pitch-dropping kettledrum with membrane overtones (A2 = 110 Hz, 8-bit).
pub fn wave_sfc_timpani() -> StandaloneSample {
    let sr = 24_000u32;
    let len = 7_200usize; // 300 ms (~7.2 KB, 8-bit)
    let mut rng = Lcg(0x71AA_9911);
    let mut thump_lp = Biquad::lowpass(sr as f64, 420.0, 0.9);
    let mut out = Vec::with_capacity(len);
    let mut ph1 = 0.0f64;
    let mut ph2 = 0.0f64;
    let mut ph3 = 0.0f64;
    for i in 0..len {
        let t = i as f64 / sr as f64;
        let f = 110.0 * (1.0 + 0.18 * (-t * 36.0).exp());
        ph1 += 2.0 * PI * f / sr as f64;
        ph2 += 2.0 * PI * (f * 1.50) / sr as f64;
        ph3 += 2.0 * PI * (f * 1.98) / sr as f64;
        let env1 = (-t * 7.5).exp();
        let env2 = (-t * 14.0).exp();
        let env3 = (-t * 24.0).exp();
        let thump = thump_lp.process(rng.next_f64()) * (-t * 95.0).exp() * 0.7;
        let s = (ph1.sin() * env1 + ph2.sin() * env2 * 0.45 + ph3.sin() * env3 * 0.25 + thump)
            .tanh();
        out.push(s);
    }
    let mut smpl = encode_8bit_oneshot("SFC_Timpani", sr, &out);
    smpl.root_note = 45; // A2
    smpl
}

/// SFC Orchestra Hit: iconic 90s JRPG minor/fifth brass + strings + timpani + splash stab.
pub fn wave_sfc_orch_hit() -> StandaloneSample {
    let sr = 24_000u32;
    let len = 8_000usize; // ~333 ms (~8 KB, 8-bit)
    let mut rng = Lcg(0x02C4_4170);
    let mut lp = Biquad::lowpass(sr as f64, 4800.0, 0.9);
    let notes_hz = [110.0, 164.81, 220.0, 261.63, 329.63, 440.0, 523.25];
    let mut phases = [0.0f64; 7];
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        let t = i as f64 / sr as f64;
        let env = (t * 90.0).min(1.0) * (-t * 7.5).exp();
        let mut chord = 0.0;
        for (k, &hz) in notes_hz.iter().enumerate() {
            phases[k] = (phases[k] + hz / sr as f64).fract();
            chord += (2.0 * phases[k] - 1.0) * if k < 2 { 0.22 } else { 0.14 };
        }
        let boom = (2.0 * PI * (95.0 + 45.0 * (-t * 35.0).exp()) * t).sin() * (-t * 11.0).exp() * 0.5;
        let splash = rng.next_f64() * (-t * 16.0).exp() * 0.22;
        let y = lp.process((chord * env + boom + splash) * 1.4).tanh();
        out.push(y);
    }
    encode_8bit_oneshot("SFC_OrchHit", sr, &out)
}

/// SFC Pizzicato: short damped plucked string with woody body resonance (A3 = 220 Hz).
pub fn wave_sfc_pizzicato() -> StandaloneSample {
    let period = 109usize;
    let sr = (220 * period) as u32;
    let total = 2_400usize; // 100 ms (~4.8 KB)
    let mut rng = Lcg(0x9122_1CA7);
    let mut buf = vec![0.0f64; total];
    for s in buf.iter_mut().take(period) {
        *s = rng.next_f64();
    }
    for i in period..total {
        buf[i] = 0.482 * (buf[i - period] + buf[i - period + 1]);
    }
    let mut body = Biquad::bandpass(sr as f64, 420.0, 1.8);
    let mut out = Vec::with_capacity(total);
    for (i, &x) in buf.iter().enumerate() {
        let t = i as f64 / sr as f64;
        let env = (-t * 14.0).exp();
        out.push((x * 0.65 + body.process(x) * 0.9) * env);
    }
    encode_16bit_sample("SFC_Pizzicato", sr, 57, false, 0, &out)
}

pub type WaveformGenerator = fn() -> StandaloneSample;

/// Catalog of all built-in waveforms selectable from the Waveform Editor.
pub fn builtin_waveforms() -> Vec<(&'static str, WaveformGenerator)> {
    vec![
        ("Sine 1024 (FM)", wave_sine_1024),
        ("Triangle 1024", wave_triangle_1024),
        ("Saw 1024", wave_saw_1024),
        ("Square 50%", || wave_pulse_1024("Square_1024", 0.5)),
        ("Pulse 25% (NES)", || wave_pulse_1024("Pulse25_1024", 0.25)),
        ("Pulse 12.5% (NES)", || wave_pulse_1024("Pulse12_1024", 0.125)),
        ("Organ Drawbar", wave_organ_1024),
        ("Metallic Bell", wave_bell_1024),
        ("Pluck (Karplus-Strong)", wave_pluck_ks),
        ("Kick 909 (8b)", wave_kick_909),
        ("Snare Crisp (8b)", wave_snare_crisp),
        ("HiHat Closed (8b)", || wave_hihat("HiHat_Cl", 1_600, 65.0)),
        ("HiHat Open (8b)", || wave_hihat("HiHat_Op", 6_400, 12.0)),
        ("Tom Mid (8b)", wave_tom_mid),
        ("Clap 808 (8b)", wave_clap_808),
        ("SFC Choir Aah", wave_sfc_choir_aah),
        ("SFC Strings", wave_sfc_strings),
        ("SFC Flute", wave_sfc_flute),
        ("SFC Dist Guitar", wave_sfc_dist_guitar),
        ("SFC Marimba", wave_sfc_marimba),
        ("SFC Timpani (8b)", wave_sfc_timpani),
        ("SFC Orch Hit (8b)", wave_sfc_orch_hit),
        ("SFC Pizzicato", wave_sfc_pizzicato),
    ]
}

// ---------------------------------------------------------------------------
// 21 Factory Standalone Patches (Ready to play immediately!)
// ---------------------------------------------------------------------------

fn oneshot_drum_patch(name: &str, sample: StandaloneSample, send: u8) -> StandalonePatch {
    let mut params = PatchParams {
        level: 0,
        filter_mode: 0,
        send,
        ..PatchParams::default()
    };
    // No volume EG -> plays as pure one-shot sample to end
    params.slot_eg = [3; 8];
    params.slot_dest = [0; 8];
    params.slot_depth = [0; 8];
    StandalonePatch {
        name: name.to_string(),
        builtin_sample: None,
        use_noise: false,
        params,
        sample: Some(sample),
        fm_mod: None,
        reverb: PatchReverb::default(),
    }
}

pub fn factory_patches() -> Vec<StandalonePatch> {
    let mut list = Vec::with_capacity(21);

    // 00: FM E.Piano (self-contained 2-op FM)
    {
        let mut params = PatchParams {
            level: 6,
            send: 52,
            lfo_mode: (1 << 3) | (1 << 4),
            lfo_rate: 82,
            lfo_amp: 8,
            lfo_pitch_depth: 6,
            ..PatchParams::default()
        };
        params.eg_time[0] = [0, 3, 56, 76, 44];
        params.eg_level[0] = [0, 127, 92, 36, 0];
        params.eg_ks[0] = 1;

        let mut mod_params = PatchParams {
            level: 28,
            send: 0,
            ..PatchParams::default()
        };
        mod_params.eg_time[0] = [0, 2, 46, 62, 34];
        mod_params.eg_level[0] = [0, 127, 52, 16, 0];
        mod_params.eg_ks[0] = 2;

        list.push(StandalonePatch {
            name: "FM E.Piano".to_string(),
            builtin_sample: None,
        use_noise: false,
            params,
            sample: Some(wave_sine_1024()),
            fm_mod: Some(FmModulator {
                pitch_offset: 3072, // x2.0 bell tine shimmer
                builtin_sample: None,
        use_noise: false,
                params: mod_params,
                sample: Some(wave_sine_1024()),
            }),
            reverb: PatchReverb::default(),
        });
    }

    // 01: FM Brass (self-contained 2-op FM)
    {
        let mut params = PatchParams {
            level: 8,
            send: 48,
            ..PatchParams::default()
        };
        params.eg_time[0] = [0, 24, 44, 60, 36];
        params.eg_level[0] = [0, 127, 112, 108, 0];

        let mut mod_params = PatchParams {
            level: 22,
            send: 0,
            ..PatchParams::default()
        };
        mod_params.eg_time[0] = [0, 34, 48, 60, 32];
        mod_params.eg_level[0] = [16, 127, 92, 84, 0];

        list.push(StandalonePatch {
            name: "FM Brass".to_string(),
            builtin_sample: None,
        use_noise: false,
            params,
            sample: Some(wave_sine_1024()),
            fm_mod: Some(FmModulator {
                pitch_offset: 0, // x1.0
                builtin_sample: None,
        use_noise: false,
                params: mod_params,
                sample: Some(wave_sine_1024()),
            }),
            reverb: PatchReverb::default(),
        });
    }

    // 02: FM Slap Bass (self-contained 2-op FM)
    {
        let mut params = PatchParams {
            level: 4,
            send: 16,
            ..PatchParams::default()
        };
        params.eg_time[0] = [0, 2, 44, 64, 28];
        params.eg_level[0] = [0, 127, 96, 60, 0];

        let mut mod_params = PatchParams {
            level: 20,
            send: 0,
            ..PatchParams::default()
        };
        mod_params.eg_time[0] = [0, 1, 36, 48, 24];
        mod_params.eg_level[0] = [0, 127, 48, 16, 0];

        list.push(StandalonePatch {
            name: "FM Slap Bass".to_string(),
            builtin_sample: None,
        use_noise: false,
            params,
            sample: Some(wave_sine_1024()),
            fm_mod: Some(FmModulator {
                pitch_offset: 3072, // x2.0
                builtin_sample: None,
        use_noise: false,
                params: mod_params,
                sample: Some(wave_sine_1024()),
            }),
            reverb: PatchReverb::default(),
        });
    }

    // 06: NES Pulse 25%
    {
        let mut params = PatchParams {
            level: 12,
            send: 36,
            lfo_mode: (1 << 3) | (1 << 4),
            lfo_rate: 88,
            lfo_amp: 12,
            lfo_pitch_depth: 6,
            ..PatchParams::default()
        };
        params.eg_time[0] = [0, 1, 40, 56, 26];
        params.eg_level[0] = [0, 127, 108, 96, 0];
        list.push(StandalonePatch {
            name: "NES Pulse 25%".to_string(),
            builtin_sample: None,
        use_noise: false,
            params,
            sample: Some(wave_pulse_1024("Pulse25_1024", 0.25)),
            fm_mod: None,
        reverb: PatchReverb::default(),
        });
    }

    // 07: NES Pulse 12.5% (Legato Lead)
    {
        let mut params = PatchParams {
            level: 12,
            send: 40,
            porta_time: 22,
            porta_mode: 1, // Legato
            lfo_mode: (1 << 3) | (1 << 4),
            lfo_rate: 90,
            lfo_amp: 16,
            lfo_pitch_depth: 8,
            ..PatchParams::default()
        };
        params.eg_time[0] = [0, 2, 42, 56, 28];
        params.eg_level[0] = [0, 127, 112, 104, 0];
        list.push(StandalonePatch {
            name: "NES Pulse 12%".to_string(),
            builtin_sample: None,
        use_noise: false,
            params,
            sample: Some(wave_pulse_1024("Pulse12_1024", 0.125)),
            fm_mod: None,
        reverb: PatchReverb::default(),
        });
    }

    // 08: Sub Triangle Bass
    {
        let mut params = PatchParams {
            level: 6,
            send: 12,
            ..PatchParams::default()
        };
        params.eg_time[0] = [0, 2, 36, 56, 24];
        params.eg_level[0] = [0, 127, 120, 116, 0];
        list.push(StandalonePatch {
            name: "Sub Triangle".to_string(),
            builtin_sample: None,
        use_noise: false,
            params,
            sample: Some(wave_triangle_1024()),
            fm_mod: None,
        reverb: PatchReverb::default(),
        });
    }

    // 09: Warm Saw Pad (TPT SVF LP + EG1 filter sweep)
    {
        let mut params = PatchParams {
            level: 14,
            filter_mode: 1, // LP
            filter_cutoff: 68 * 256,
            filter_keytrack: 32,
            filter_reso: 32,
            send: 80,
            ..PatchParams::default()
        };
        params.eg_time[0] = [0, 48, 56, 64, 58];
        params.eg_level[0] = [48, 127, 112, 104, 0];
        params.eg_time[1] = [0, 52, 60, 68, 54];
        params.eg_level[1] = [0, 96, 64, 48, 0];
        params.slot_eg[1] = 1;
        params.slot_dest[1] = 3; // Cutoff
        params.slot_depth[1] = 48;
        list.push(StandalonePatch {
            name: "Warm Saw Pad".to_string(),
            builtin_sample: None,
        use_noise: false,
            params,
            sample: Some(wave_saw_1024()),
            fm_mod: None,
        reverb: PatchReverb::default(),
        });
    }

    // 10: Synth Brass (Saw + Punchy LP Filter)
    {
        let mut params = PatchParams {
            level: 10,
            filter_mode: 1, // LP
            filter_cutoff: 60 * 256,
            filter_keytrack: 48,
            filter_reso: 40,
            send: 48,
            ..PatchParams::default()
        };
        params.eg_time[0] = [0, 16, 44, 56, 32];
        params.eg_level[0] = [0, 127, 112, 104, 0];
        params.eg_time[1] = [0, 20, 46, 56, 32];
        params.eg_level[1] = [0, 127, 72, 56, 0];
        params.slot_eg[1] = 1;
        params.slot_dest[1] = 3; // Cutoff
        params.slot_depth[1] = 64;
        list.push(StandalonePatch {
            name: "Synth Brass".to_string(),
            builtin_sample: None,
        use_noise: false,
            params,
            sample: Some(wave_saw_1024()),
            fm_mod: None,
        reverb: PatchReverb::default(),
        });
    }

    // 11: Drawbar Organ
    {
        let mut params = PatchParams {
            level: 10,
            send: 44,
            lfo_mode: (1 << 3) | (1 << 4),
            lfo_rate: 92,
            lfo_amp: 14,
            lfo_pitch_depth: 5,
            ..PatchParams::default()
        };
        params.eg_time[0] = [0, 2, 10, 10, 16];
        params.eg_level[0] = [0, 127, 127, 127, 0];
        list.push(StandalonePatch {
            name: "Drawbar Organ".to_string(),
            builtin_sample: None,
        use_noise: false,
            params,
            sample: Some(wave_organ_1024()),
            fm_mod: None,
        reverb: PatchReverb::default(),
        });
    }

    // 12: Plucked Harp (Karplus-Strong)
    {
        let mut params = PatchParams {
            level: 6,
            send: 68,
            ..PatchParams::default()
        };
        params.eg_time[0] = [0, 1, 56, 72, 48];
        params.eg_level[0] = [0, 127, 84, 24, 0];
        list.push(StandalonePatch {
            name: "Plucked Harp".to_string(),
            builtin_sample: None,
        use_noise: false,
            params,
            sample: Some(wave_pluck_ks()),
            fm_mod: None,
        reverb: PatchReverb::default(),
        });
    }

    // 13: Crystal Bell
    {
        let mut params = PatchParams {
            level: 10,
            send: 88,
            ..PatchParams::default()
        };
        params.eg_time[0] = [0, 1, 60, 76, 62];
        params.eg_level[0] = [0, 127, 68, 12, 0];
        list.push(StandalonePatch {
            name: "Crystal Bell".to_string(),
            builtin_sample: None,
        use_noise: false,
            params,
            sample: Some(wave_bell_1024()),
            fm_mod: None,
        reverb: PatchReverb::default(),
        });
    }

    // 14..19: Procedural Drums (One-Shot)
    list.push(oneshot_drum_patch("Kick 909", wave_kick_909(), 8));
    list.push(oneshot_drum_patch("Snare Crisp", wave_snare_crisp(), 36));
    list.push(oneshot_drum_patch(
        "HiHat Closed",
        wave_hihat("HiHat_Cl", 1_600, 65.0),
        20,
    ));
    list.push(oneshot_drum_patch(
        "HiHat Open",
        wave_hihat("HiHat_Op", 6_400, 12.0),
        32,
    ));
    list.push(oneshot_drum_patch("Tom Mid", wave_tom_mid(), 28));
    list.push(oneshot_drum_patch("Clap 808", wave_clap_808(), 44));

    // 20: Wind Noise (Built-in Noise 255 + Resonant BP sweep)
    {
        let mut params = PatchParams {
            level: 12,
            filter_mode: 2, // BP
            filter_cutoff: 72 * 256,
            filter_reso: 92,
            send: 96,
            ..PatchParams::default()
        };
        params.eg_time[0] = [0, 56, 60, 64, 62];
        params.eg_level[0] = [48, 127, 110, 96, 0];
        params.eg_time[1] = [0, 60, 68, 72, 60];
        params.eg_level[1] = [-24, 64, 16, -8, -40];
        params.slot_eg[1] = 1;
        params.slot_dest[1] = 3; // Cutoff
        params.slot_depth[1] = 64;
        list.push(StandalonePatch {
            name: "Wind Noise".to_string(),
            builtin_sample: Some(255),
            use_noise: true,
            params,
            sample: None,
            fm_mod: None,
        reverb: PatchReverb::default(),
        });
    }

    // 21: SFC Choir Aah (Lush RPG vocal pad)
    {
        let mut params = PatchParams {
            level: 8,
            send: 96,
            lfo_mode: (1 << 3) | (1 << 4),
            lfo_rate: 80,
            lfo_amp: 10,
            lfo_pitch_depth: 5,
            ..PatchParams::default()
        };
        params.eg_time[0] = [0, 46, 56, 64, 58];
        params.eg_level[0] = [44, 127, 118, 114, 0];
        list.push(StandalonePatch {
            name: "SFC Choir Aah".to_string(),
            builtin_sample: None,
        use_noise: false,
            params,
            sample: Some(wave_sfc_choir_aah()),
            fm_mod: None,
        reverb: PatchReverb::default(),
        });
    }

    // 22: SFC Strings (Ensemble pad)
    {
        let mut params = PatchParams {
            level: 8,
            send: 84,
            lfo_mode: (1 << 3) | (1 << 4),
            lfo_rate: 84,
            lfo_amp: 10,
            lfo_pitch_depth: 4,
            ..PatchParams::default()
        };
        params.eg_time[0] = [0, 42, 52, 60, 54];
        params.eg_level[0] = [48, 127, 116, 112, 0];
        list.push(StandalonePatch {
            name: "SFC Strings".to_string(),
            builtin_sample: None,
        use_noise: false,
            params,
            sample: Some(wave_sfc_strings()),
            fm_mod: None,
        reverb: PatchReverb::default(),
        });
    }

    // 23: SFC Flute (Breathy lead with EG1-delayed vibrato!)
    {
        let mut params = PatchParams {
            level: 6,
            send: 72,
            lfo_mode: (1 << 3) | (1 << 4),
            lfo_rate: 86,
            lfo_amp: 0, // driven by EG1 -> Slot 1 (LFO Amp) for delayed vibrato
            lfo_pitch_depth: 10,
            ..PatchParams::default()
        };
        params.eg_time[0] = [0, 14, 40, 56, 36];
        params.eg_level[0] = [32, 127, 116, 112, 0];
        params.eg_time[1] = [48, 56, 0, 0, 32]; // Hold ~50ms then swell vibrato
        params.eg_level[1] = [0, 32, 32, 32, 0];
        params.slot_eg[1] = 1;
        params.slot_dest[1] = 8; // LFO Amplitude
        params.slot_depth[1] = 100;
        list.push(StandalonePatch {
            name: "SFC Flute".to_string(),
            builtin_sample: None,
        use_noise: false,
            params,
            sample: Some(wave_sfc_flute()),
            fm_mod: None,
        reverb: PatchReverb::default(),
        });
    }

    // 24: SFC Dist Guitar
    {
        let mut params = PatchParams {
            level: 6,
            filter_mode: 1, // Subtle LP warmth
            filter_cutoff: 106 * 256,
            filter_reso: 12,
            send: 44,
            ..PatchParams::default()
        };
        params.eg_time[0] = [0, 2, 56, 72, 28];
        params.eg_level[0] = [0, 127, 108, 88, 0];
        list.push(StandalonePatch {
            name: "SFC Dist Gtr".to_string(),
            builtin_sample: None,
        use_noise: false,
            params,
            sample: Some(wave_sfc_dist_guitar()),
            fm_mod: None,
        reverb: PatchReverb::default(),
        });
    }

    // 25: SFC Marimba
    list.push(oneshot_drum_patch("SFC Marimba", wave_sfc_marimba(), 56));
    // 26: SFC Timpani
    list.push(oneshot_drum_patch("SFC Timpani", wave_sfc_timpani(), 76));
    // 27: SFC Orch Hit
    list.push(oneshot_drum_patch("SFC Orch Hit", wave_sfc_orch_hit(), 84));
    // 28: SFC Pizzicato
    list.push(oneshot_drum_patch("SFC Pizzicato", wave_sfc_pizzicato(), 64));

    list
}
