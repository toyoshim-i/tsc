//! Built-in procedural waveforms and factory standalone patches so the VST3
//! is immediately playable without external WAV files.

use crate::bank::{FmPairMeta, PatchParams, StandalonePatch, StandaloneSample};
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
    }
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
        use_noise: false,
        params,
        sample: Some(sample),
        fm_pair: FmPairMeta::default(),
    }
}

pub fn factory_patches() -> Vec<StandalonePatch> {
    let mut list = Vec::with_capacity(21);

    // 00: FM E.Piano (Carrier) -> pairs with 01 (ratio x1.0 or x3.0)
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
        list.push(StandalonePatch {
            name: "FM E.Piano".to_string(),
            use_noise: false,
            params,
            sample: Some(wave_sine_1024()),
            fm_pair: FmPairMeta {
                mod_patch: 1,
                pitch_offset: 3072, // x2.0 bell tine shimmer
            },
        });
    }

    // 01: FM EP Mod (Modulator)
    {
        let mut params = PatchParams {
            level: 28,
            send: 0,
            ..PatchParams::default()
        };
        params.eg_time[0] = [0, 2, 46, 62, 34];
        params.eg_level[0] = [0, 127, 52, 16, 0];
        params.eg_ks[0] = 2;
        list.push(StandalonePatch {
            name: "FM EP Mod".to_string(),
            use_noise: false,
            params,
            sample: Some(wave_sine_1024()),
            fm_pair: FmPairMeta::default(),
        });
    }

    // 02: FM Brass (Carrier)
    {
        let mut params = PatchParams {
            level: 8,
            send: 48,
            ..PatchParams::default()
        };
        params.eg_time[0] = [0, 24, 44, 60, 36];
        params.eg_level[0] = [0, 127, 112, 108, 0];
        list.push(StandalonePatch {
            name: "FM Brass".to_string(),
            use_noise: false,
            params,
            sample: Some(wave_sine_1024()),
            fm_pair: FmPairMeta {
                mod_patch: 3,
                pitch_offset: 0, // x1.0
            },
        });
    }

    // 03: FM Brass Mod (Swelling modulator)
    {
        let mut params = PatchParams {
            level: 22,
            send: 0,
            ..PatchParams::default()
        };
        params.eg_time[0] = [0, 34, 48, 60, 32];
        params.eg_level[0] = [16, 127, 92, 84, 0];
        list.push(StandalonePatch {
            name: "FM Brass Mod".to_string(),
            use_noise: false,
            params,
            sample: Some(wave_sine_1024()),
            fm_pair: FmPairMeta::default(),
        });
    }

    // 04: FM Slap Bass (Carrier)
    {
        let mut params = PatchParams {
            level: 4,
            send: 16,
            ..PatchParams::default()
        };
        params.eg_time[0] = [0, 2, 44, 64, 28];
        params.eg_level[0] = [0, 127, 96, 60, 0];
        list.push(StandalonePatch {
            name: "FM Slap Bass".to_string(),
            use_noise: false,
            params,
            sample: Some(wave_sine_1024()),
            fm_pair: FmPairMeta {
                mod_patch: 5,
                pitch_offset: 3072, // x2.0
            },
        });
    }

    // 05: FM Bass Mod
    {
        let mut params = PatchParams {
            level: 20,
            send: 0,
            ..PatchParams::default()
        };
        params.eg_time[0] = [0, 1, 36, 48, 24];
        params.eg_level[0] = [0, 127, 48, 16, 0];
        list.push(StandalonePatch {
            name: "FM Bass Mod".to_string(),
            use_noise: false,
            params,
            sample: Some(wave_sine_1024()),
            fm_pair: FmPairMeta::default(),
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
            use_noise: false,
            params,
            sample: Some(wave_pulse_1024("Pulse25_1024", 0.25)),
            fm_pair: FmPairMeta::default(),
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
            use_noise: false,
            params,
            sample: Some(wave_pulse_1024("Pulse12_1024", 0.125)),
            fm_pair: FmPairMeta::default(),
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
            use_noise: false,
            params,
            sample: Some(wave_triangle_1024()),
            fm_pair: FmPairMeta::default(),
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
            use_noise: false,
            params,
            sample: Some(wave_saw_1024()),
            fm_pair: FmPairMeta::default(),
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
            use_noise: false,
            params,
            sample: Some(wave_saw_1024()),
            fm_pair: FmPairMeta::default(),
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
            use_noise: false,
            params,
            sample: Some(wave_organ_1024()),
            fm_pair: FmPairMeta::default(),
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
            use_noise: false,
            params,
            sample: Some(wave_pluck_ks()),
            fm_pair: FmPairMeta::default(),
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
            use_noise: false,
            params,
            sample: Some(wave_bell_1024()),
            fm_pair: FmPairMeta::default(),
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
            use_noise: true,
            params,
            sample: None,
            fm_pair: FmPairMeta::default(),
        });
    }

    list
}
