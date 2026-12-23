use std::collections::HashMap;
use std::path::Path;

use fmpack::opna::Opna;
use tsc_synth::registers::{BLOCK_SIZE, EgParams, LfoParams, Patch, SampleEntry, Slot, reg};
use tsc_synth::SoundChip;

use crate::fitter::{FittedVoice, fit_opna_voice};
use crate::mucom_mml::{AdpcmSample, MmlEvent, MucomSong};
use crate::opna_voice::{MucomVoice, midi_to_opna_fnum, stack_detune_bend_units};
use crate::wav_out::write_wav_stereo_48k;

/// Authentic MUCOM88 FM volume (`v0..15`) -> YM2608 carrier TL value (0.75 dB/unit).
/// In MUCOM88 (`music2.asm` `STVOL`), `v` directly sets carrier TL rather than adding to voice base TL.
const FM_VOL_TL: [u8; 16] = [42, 40, 37, 34, 32, 29, 26, 24, 21, 18, 16, 13, 10, 8, 5, 2];

/// Flattened per-tick action for synchronized playback on both OPNA and TSC-16.
#[derive(Debug, Clone)]
enum TimedAction {
    FmVoice { ch: usize, voice_id: usize },
    FmVol { ch: usize, vol: usize },
    FmPan { ch: usize, pan: u8 },
    FmDetune { ch: usize, detune: i32 },
    FmSoftLfo {
        ch: usize,
        delay: u32,
        speed: u32,
        delta: i32,
        count: u32,
    },
    FmSoftLfoEnable { ch: usize, enable: bool },
    FmKeyOn { ch: usize, midi: u8, tied: bool },
    FmKeyOff { ch: usize },

    SsgVol { ch: usize, vol: usize },
    SsgDetune { ch: usize, detune: i32 },
    SsgEnv { ch: usize, env: [u8; 6] },
    SsgKeyOn { ch: usize, midi: u8, tied: bool },
    SsgKeyOff { ch: usize },

    RhythmHit { mask: usize },

    AdpcmVoice { id: usize },
    AdpcmVol { vol: i32 },
    AdpcmPan { pan: u8 },
    AdpcmKeyOn { midi: u8 },
}

/// Build a tick-indexed timeline of actions from a compiled `MucomSong`.
fn build_timeline(song: &MucomSong) -> (Vec<Vec<TimedAction>>, f64, usize) {
    let fm_map: &[(char, usize)] = &[
        ('A', 0),
        ('B', 1),
        ('C', 2),
        ('H', 3),
        ('I', 4),
        ('J', 5),
    ];
    let ssg_map: &[(char, usize)] = &[('D', 0), ('E', 1), ('F', 2)];

    let mut tempo_bpm = 189.0f64;
    let mut max_ticks = 0usize;

    // First pass: find total song length (ticks) and tempo
    for events in song.channels.values() {
        let mut t = 0usize;
        for ev in events {
            match ev {
                MmlEvent::Tempo(bpm) => tempo_bpm = *bpm,
                MmlEvent::Note { ticks, .. } | MmlEvent::Rest { ticks } => t += *ticks as usize,
                _ => {}
            }
        }
        if t > max_ticks {
            max_ticks = t;
        }
    }

    let mut timeline: Vec<Vec<TimedAction>> = vec![Vec::new(); max_ticks + 48];

    // Schedule FM channels
    for &(ch_char, fm_ch) in fm_map {
        let Some(events) = song.channels.get(&ch_char) else {
            continue;
        };
        let mut t = 0usize;
        for ev in events {
            match ev {
                MmlEvent::Voice(v) => timeline[t].push(TimedAction::FmVoice {
                    ch: fm_ch,
                    voice_id: *v,
                }),
                MmlEvent::Volume(v) => timeline[t].push(TimedAction::FmVol {
                    ch: fm_ch,
                    vol: (*v).clamp(0, 15) as usize,
                }),
                MmlEvent::Pan(p) => timeline[t].push(TimedAction::FmPan {
                    ch: fm_ch,
                    pan: *p,
                }),
                MmlEvent::Detune(d) => timeline[t].push(TimedAction::FmDetune {
                    ch: fm_ch,
                    detune: *d,
                }),
                MmlEvent::SoftLfo {
                    delay,
                    speed,
                    delta,
                    count,
                } => timeline[t].push(TimedAction::FmSoftLfo {
                    ch: fm_ch,
                    delay: *delay,
                    speed: *speed,
                    delta: *delta,
                    count: *count,
                }),
                MmlEvent::SoftLfoEnable(enable) => timeline[t].push(TimedAction::FmSoftLfoEnable {
                    ch: fm_ch,
                    enable: *enable,
                }),
                MmlEvent::Note {
                    midi,
                    ticks,
                    gate_ticks,
                    tied_from_prev,
                } => {
                    timeline[t].push(TimedAction::FmKeyOn {
                        ch: fm_ch,
                        midi: *midi,
                        tied: *tied_from_prev,
                    });
                    if *gate_ticks < *ticks {
                        let off_t = (t + *gate_ticks as usize).min(timeline.len() - 1);
                        timeline[off_t].push(TimedAction::FmKeyOff { ch: fm_ch });
                    }
                    t += *ticks as usize;
                }
                MmlEvent::Rest { ticks } => {
                    timeline[t].push(TimedAction::FmKeyOff { ch: fm_ch });
                    t += *ticks as usize;
                }
                _ => {}
            }
        }
        let end_t = t.min(timeline.len() - 1);
        timeline[end_t].push(TimedAction::FmKeyOff { ch: fm_ch });
    }

    // Schedule SSG channels
    for &(ch_char, ssg_ch) in ssg_map {
        let Some(events) = song.channels.get(&ch_char) else {
            continue;
        };
        let mut t = 0usize;
        for ev in events {
            match ev {
                MmlEvent::Volume(v) => timeline[t].push(TimedAction::SsgVol {
                    ch: ssg_ch,
                    vol: (*v).clamp(0, 15) as usize,
                }),
                MmlEvent::Detune(d) => timeline[t].push(TimedAction::SsgDetune {
                    ch: ssg_ch,
                    detune: *d,
                }),
                MmlEvent::SsgEnv(e) => timeline[t].push(TimedAction::SsgEnv {
                    ch: ssg_ch,
                    env: *e,
                }),
                MmlEvent::Note {
                    midi,
                    ticks,
                    gate_ticks,
                    tied_from_prev,
                } => {
                    timeline[t].push(TimedAction::SsgKeyOn {
                        ch: ssg_ch,
                        midi: *midi,
                        tied: *tied_from_prev,
                    });
                    if *gate_ticks < *ticks {
                        let off_t = (t + *gate_ticks as usize).min(timeline.len() - 1);
                        timeline[off_t].push(TimedAction::SsgKeyOff { ch: ssg_ch });
                    }
                    t += *ticks as usize;
                }
                MmlEvent::Rest { ticks } => {
                    timeline[t].push(TimedAction::SsgKeyOff { ch: ssg_ch });
                    t += *ticks as usize;
                }
                _ => {}
            }
        }
        let end_t = t.min(timeline.len() - 1);
        timeline[end_t].push(TimedAction::SsgKeyOff { ch: ssg_ch });
    }

    // Schedule Rhythm channel G
    if let Some(events) = song.channels.get(&'G') {
        let mut t = 0usize;
        let mut cur_mask = 8usize; // default HH
        for ev in events {
            match ev {
                MmlEvent::Voice(m) => cur_mask = *m,
                MmlEvent::Note { ticks, .. } => {
                    timeline[t].push(TimedAction::RhythmHit { mask: cur_mask });
                    t += *ticks as usize;
                }
                MmlEvent::Rest { ticks } => t += *ticks as usize,
                _ => {}
            }
        }
    }

    // Schedule ADPCM channel K
    if let Some(events) = song.channels.get(&'K') {
        let mut t = 0usize;
        for ev in events {
            match ev {
                MmlEvent::Voice(id) => timeline[t].push(TimedAction::AdpcmVoice { id: *id }),
                MmlEvent::Volume(v) => timeline[t].push(TimedAction::AdpcmVol { vol: *v }),
                MmlEvent::Pan(p) => timeline[t].push(TimedAction::AdpcmPan { pan: *p }),
                MmlEvent::Note { midi, ticks, .. } => {
                    timeline[t].push(TimedAction::AdpcmKeyOn { midi: *midi });
                    t += *ticks as usize;
                }
                MmlEvent::Rest { ticks } => t += *ticks as usize,
                _ => {}
            }
        }
    }

    (timeline, tempo_bpm, max_ticks)
}

/// Write an OPNA FM voice to `opna` channel `ch` (0..=5), setting carrier TL directly from `vol_tl`
/// (matching MUCOM88 `STVOL` behavior).
fn opna_load_fm_voice(opna: &mut Opna, ch: usize, voice: &MucomVoice, vol_tl: u8) {
    let port = if ch < 3 { 0u8 } else { 1u8 };
    let c = (ch % 3) as u8;
    let carriers: [bool; 4] = match voice.alg {
        0..=3 => [false, false, false, true],
        4 => [false, false, true, true],
        5 | 6 => [false, true, true, true],
        _ => [true, true, true, true],
    };
    for (slot_idx, op) in voice.ops.iter().enumerate() {
        let off = c + (slot_idx as u8) * 4;
        let tl = if carriers[slot_idx] {
            vol_tl.min(127)
        } else {
            op.tl & 127
        };
        opna.write_reg(port, 0x30 + off, ((op.dt & 7) << 4) | (op.ml & 15));
        opna.write_reg(port, 0x40 + off, tl);
        opna.write_reg(port, 0x50 + off, ((op.ks & 3) << 6) | (op.ar & 31));
        opna.write_reg(port, 0x60 + off, op.dr & 31);
        opna.write_reg(port, 0x70 + off, op.sr & 31);
        opna.write_reg(port, 0x80 + off, ((op.sl & 15) << 4) | (op.rr & 15));
        opna.write_reg(port, 0x90 + off, 0);
    }
    opna.write_reg(port, 0xB0 + c, ((voice.fb & 7) << 3) | (voice.alg & 7));
}

fn opna_update_fm_tl(opna: &mut Opna, ch: usize, voice: &MucomVoice, vol_tl: u8) {
    let port = if ch < 3 { 0u8 } else { 1u8 };
    let c = (ch % 3) as u8;
    let carriers: [bool; 4] = match voice.alg {
        0..=3 => [false, false, false, true],
        4 => [false, false, true, true],
        5 | 6 => [false, true, true, true],
        _ => [true, true, true, true],
    };
    for (slot_idx, _op) in voice.ops.iter().enumerate() {
        if carriers[slot_idx] {
            let off = c + (slot_idx as u8) * 4;
            opna.write_reg(port, 0x40 + off, vol_tl.min(127));
        }
    }
}

fn opna_set_fm_pitch(opna: &mut Opna, ch: usize, midi: u8, detune: i32) {
    let port = if ch < 3 { 0u8 } else { 1u8 };
    let c = (ch % 3) as u8;
    let (block, fnum, _) = midi_to_opna_fnum(midi);
    let fnum_dt = (fnum as i32 + detune).clamp(1, 2047) as u16;
    opna.write_reg(port, 0xA4 + c, ((block & 7) << 3) | (((fnum_dt >> 8) & 7) as u8));
    opna.write_reg(port, 0xA0 + c, (fnum_dt & 0xFF) as u8);
}

fn opna_key_on(opna: &mut Opna, ch: usize, on: bool) {
    let ch_code = if ch < 3 { ch as u8 } else { (ch as u8) + 1 }; // YM2608: 0,1,2, 4,5,6
    opna.write_reg(0, 0x28, if on { 0xF0 | ch_code } else { ch_code });
}

fn opna_pan_byte(pan: u8) -> u8 {
    match pan {
        1 => 0x40, // R
        2 => 0x80, // L
        _ => 0xC0, // C
    }
}

/// Simple software mixer for ADPCM-B + synthesized rhythm hits on the OPNA reference render
/// (since OPNA's internal 8KB rhythm ROM is proprietary hardware ROM).
struct SoftSamplePlayer {
    active_adpcm: Option<(Vec<i16>, f64, f64, f32, f32)>, // (pcm, pos, inc, gl, gr)
    hh_env: f32,
    rim_env: f32,
    bd_phase: f32,
    bd_env: f32,
    rng: u32,
}

impl SoftSamplePlayer {
    fn new() -> Self {
        Self {
            active_adpcm: None,
            hh_env: 0.0,
            rim_env: 0.0,
            bd_phase: 0.0,
            bd_env: 0.0,
            rng: 0x1234_5678,
        }
    }

    fn trigger_adpcm(&mut self, sample: &AdpcmSample, midi: u8, vol: i32, pan: u8) {
        // MUCOM88 ADPCM-B PCMNMB table (YM2608 7.9872 MHz, fs_max = 55,467 Hz):
        // o1 c (MIDI 24) = (0x49BA + 200) * 55467 / 65536 = 16,144 Hz
        // o1 e (MIDI 28) = (0x5CE4 + 200) * 55467 / 65536 = 20,296 Hz
        let rate_hz = 16_144.0 * 2.0f64.powf((midi as f64 - 24.0) / 12.0);
        let inc = rate_hz / 48_000.0;
        let gain = ((vol.clamp(0, 255) as f32) / 64.0).min(1.6) * 0.42;
        let (gl, gr) = match pan {
            1 => (gain * 0.25, gain),
            2 => (gain, gain * 0.25),
            _ => (gain * 0.85, gain * 0.85),
        };
        self.active_adpcm = Some((sample.pcm_i16.clone(), 0.0, inc, gl, gr));
    }

    fn trigger_rhythm(&mut self, mask: usize) {
        if (mask & 0x08) != 0 || (mask & 0x04) != 0 {
            self.hh_env = if (mask & 0x04) != 0 { 0.14 } else { 0.08 };
        }
        if (mask & 0x20) != 0 || (mask & 0x02) != 0 {
            self.rim_env = 0.14;
        }
        if (mask & 0x01) != 0 {
            self.bd_env = 0.24;
            self.bd_phase = 0.0;
        }
    }

    fn next_48k(&mut self) -> (f32, f32) {
        let mut l = 0.0f32;
        let mut r = 0.0f32;
        if let Some((ref pcm, ref mut pos, inc, gl, gr)) = self.active_adpcm {
            let idx = *pos as usize;
            if idx + 1 < pcm.len() {
                let frac = (*pos - idx as f64) as f32;
                let s = (pcm[idx] as f32 * (1.0 - frac) + pcm[idx + 1] as f32 * frac) / 32768.0;
                l += s * gl;
                r += s * gr;
                *pos += inc;
            } else {
                self.active_adpcm = None;
            }
        }
        // Simple metallic noise hi-hat / rim / kick
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        let noise = ((self.rng as i32) >> 16) as f32 / 32768.0;

        if self.hh_env > 1e-4 {
            let s = noise * self.hh_env;
            l += s;
            r += s;
            self.hh_env *= 0.9978;
        }
        if self.rim_env > 1e-4 {
            let s = noise * self.rim_env;
            l += s;
            r += s;
            self.rim_env *= 0.9965;
        }
        if self.bd_env > 1e-4 {
            let freq = 55.0 + 110.0 * (self.bd_env / 0.24);
            self.bd_phase += freq / 48_000.0;
            let s = (self.bd_phase * std::f32::consts::TAU).sin() * self.bd_env;
            l += s;
            r += s;
            self.bd_env *= 0.9990;
        }
        (l, r)
    }
}

/// Render the full `disco1.muc` song on BOTH `fmpack::opna::Opna` and `tsc_synth::SoundChip`,
/// writing `disco1_opna.wav` and `disco1_tsc16.wav` (48 kHz stereo).
pub fn render_disco1_comparison(
    song: &MucomSong,
    voice_bank: &[u8],
    adpcm_bank: &HashMap<usize, AdpcmSample>,
    out_dir: &Path,
) {
    let (timeline, timer_b_val, total_ticks) = build_timeline(song);
    // In MUCOM88, `tN` is the YM2608 Timer B register value (0..=255), NOT BPM!
    // Timer B ticks every 16 FM samples = 2304 master clocks at 7.9872 MHz:
    //   sec_per_tick = 2304 * (256 - timer_b) / 7_987_200
    let sec_per_tick = 2304.0 * (256.0 - timer_b_val.clamp(0.0, 255.0)) / 7_987_200.0;
    let effective_bpm = 60.0 / (sec_per_tick * 24.0);
    let total_sec = (total_ticks as f64) * sec_per_tick + 1.5;
    println!(
        "=== Rendering full disco1.muc ({} ticks, TimerB={}, BPM={:.2}, duration={:.1}s) ===",
        total_ticks, timer_b_val as i32, effective_bpm, total_sec
    );

    // 1. Fit all 10 FM voices used in disco1.muc (applying Notch LFO @ 140 ms to brs1 & v085!)
    let disco1_voices: &[(usize, u8)] = &[
        (104, 67),
        (21, 64),
        (125, 40),
        (134, 64),
        (85, 64),
        (90, 52),
        (91, 52),
        (108, 52),
        (93, 67),
        (59, 57),
    ];

    let mut opna_voices: HashMap<usize, MucomVoice> = HashMap::new();
    let mut fitted_fm: HashMap<usize, FittedVoice> = HashMap::new();
    println!("Fitting 10 FM voices for TSC-16...");
    for &(vid, ref_note) in disco1_voices {
        let mv = MucomVoice::from_bank(voice_bank, vid).unwrap();
        // Fit at carrier TL = 0 (0 dB reference) so `FM_VOL_TL[v]` on TSC-16 matches OPNA 1:1!
        let mut mv_tl0 = mv.clone();
        match mv_tl0.alg {
            0..=3 => mv_tl0.ops[3].tl = 0,
            4 => {
                mv_tl0.ops[2].tl = 0;
                mv_tl0.ops[3].tl = 0;
            }
            5 | 6 => {
                mv_tl0.ops[1].tl = 0;
                mv_tl0.ops[2].tl = 0;
                mv_tl0.ops[3].tl = 0;
            }
            _ => {
                for op in &mut mv_tl0.ops {
                    op.tl = 0;
                }
            }
        }
        let mut fv = fit_opna_voice(&mv_tl0, ref_note, 0.90, 0.45, None);
        // Apply the user-selected #5 Notch LFO @ 140 ms to brs1 (@21) and v085 (@85)!
        if vid == 21 || vid == 85 {
            let mut p = fv.patch_fitted;
            p.lfo = LfoParams {
                mode: 1 << 3, // Sine + KeySync only (pure Notch phaser, zero volume wobble!)
                rate: 80,     // 3.04 Hz
                pitch_depth: 0,
                amp_depth: 0,
                cutoff_depth: 18,
            };
            p.filter_mode = 4; // Notch
            p.filter_cutoff = 60 * 256 + 26 * 256; // +2.2 oct above reference note 60
            p.filter_keytrack = 64; // 100% keytrack so Notch tracks every note in the song!
            p.filter_reso = 16;
            p.eg[1] = EgParams {
                time: [70, 0, 44, 0, p.eg[0].time[4].max(32)], // 140 ms attack bypass -> smooth drop
                level: [127, 127, 0, 0, 0],
                ks: 2,
            };
            p.slots[1] = Slot { eg: 1, dest: 3, depth: 96 };
            p.eg[2] = EgParams {
                time: [70, 44, 0, 0, p.eg[0].time[4].max(32)],
                level: [0, 127, 127, 127, 127],
                ks: 2,
            };
            p.slots[2] = Slot { eg: 2, dest: 8, depth: 127 };
            fv.patch_fitted = p;
        }
        opna_voices.insert(vid, mv);
        fitted_fm.insert(vid, fv);
    }

    let total_48k = (total_sec * 48_000.0).round() as usize;
    let samples_per_tick_48k = sec_per_tick * 48_000.0;

    // =========================================================================
    // A. Render OPNA Reference via `fmpack::opna::Opna` (MML verification)
    // =========================================================================
    println!("Rendering OPNA reference (disco1_opna.wav)...");
    let mut opna = Opna::new_with_ram();
    opna.write_reg(0, 0x07, 0x38);
    for ch in 0..6 {
        let port = if ch < 3 { 0 } else { 1 };
        opna.write_reg(port, 0xB4 + (ch % 3) as u8, 0xC0);
    }
    let mut opna_fm_vid = [104usize; 6];
    let mut opna_fm_vol = [12usize; 6];
    let mut opna_fm_dt = [0i32; 6];
    let mut opna_ssg_vol = [10usize; 3];
    let mut opna_ssg_dt = [0i32; 3];
    let mut opna_ssg_env = [[255u8, 255, 255, 190, 0, 10]; 3];
    let mut opna_ssg_active = [false; 3];
    let mut opna_ssg_tick_age = [0u32; 3];
    let mut opna_adpcm_id = 1usize;
    let mut opna_adpcm_vol = 46i32;
    let mut opna_adpcm_pan = 3u8;
    let mut soft_player = SoftSamplePlayer::new();

    let mut opna_l = Vec::with_capacity(total_48k);
    let mut opna_r = Vec::with_capacity(total_48k);
    let fs_opna = 7_987_200.0 / 144.0;
    let mut opna_phase = 0.0f64;
    let opna_ratio = fs_opna / 48_000.0;
    let mut cur_opna_l = 0.0f32;
    let mut cur_opna_r = 0.0f32;
    let mut next_tick = 0usize;

    for s_idx in 0..total_48k {
        let tick_now = ((s_idx as f64) / samples_per_tick_48k).floor() as usize;
        while next_tick <= tick_now && next_tick < timeline.len() {
            for act in &timeline[next_tick] {
                match *act {
                    TimedAction::FmVoice { ch, voice_id } => {
                        opna_fm_vid[ch] = voice_id;
                        if let Some(v) = opna_voices.get(&voice_id) {
                            opna_load_fm_voice(&mut opna, ch, v, FM_VOL_TL[opna_fm_vol[ch]]);
                        }
                    }
                    TimedAction::FmVol { ch, vol } => {
                        opna_fm_vol[ch] = vol;
                        if let Some(v) = opna_voices.get(&opna_fm_vid[ch]) {
                            opna_update_fm_tl(&mut opna, ch, v, FM_VOL_TL[vol]);
                        }
                    }
                    TimedAction::FmPan { ch, pan } => {
                        let port = if ch < 3 { 0 } else { 1 };
                        opna.write_reg(port, 0xB4 + (ch % 3) as u8, opna_pan_byte(pan));
                    }
                    TimedAction::FmDetune { ch, detune } => opna_fm_dt[ch] = detune,
                    TimedAction::FmKeyOn { ch, midi, tied } => {
                        if !tied {
                            opna_key_on(&mut opna, ch, false);
                        }
                        opna_set_fm_pitch(&mut opna, ch, midi, opna_fm_dt[ch]);
                        if !tied {
                            opna_key_on(&mut opna, ch, true);
                        }
                    }
                    TimedAction::FmKeyOff { ch } => opna_key_on(&mut opna, ch, false),
                    TimedAction::SsgVol { ch, vol } => opna_ssg_vol[ch] = vol,
                    TimedAction::SsgDetune { ch, detune } => opna_ssg_dt[ch] = detune,
                    TimedAction::SsgEnv { ch, env } => opna_ssg_env[ch] = env,
                    TimedAction::SsgKeyOn { ch, midi, tied } => {
                        let freq = 440.0 * 2.0f64.powf((midi as f64 - 69.0) / 12.0);
                        let tp_base = (124_800.0 / freq).round() as i32;
                        let tp = (tp_base - opna_ssg_dt[ch] / 4).clamp(1, 4095) as u16;
                        opna.write_reg(0, (ch * 2) as u8, (tp & 0xFF) as u8);
                        opna.write_reg(0, (ch * 2 + 1) as u8, ((tp >> 8) & 0x0F) as u8);
                        if !tied {
                            opna_ssg_active[ch] = true;
                            opna_ssg_tick_age[ch] = 0;
                        }
                    }
                    TimedAction::SsgKeyOff { ch } => {
                        opna_ssg_active[ch] = false;
                        opna.write_reg(0, 0x08 + ch as u8, 0);
                    }
                    TimedAction::RhythmHit { mask } => soft_player.trigger_rhythm(mask),
                    TimedAction::AdpcmVoice { id } => opna_adpcm_id = id,
                    TimedAction::AdpcmVol { vol } => opna_adpcm_vol = vol,
                    TimedAction::AdpcmPan { pan } => opna_adpcm_pan = pan,
                    TimedAction::AdpcmKeyOn { midi } => {
                        if let Some(samp) = adpcm_bank.get(&opna_adpcm_id) {
                            soft_player.trigger_adpcm(samp, midi, opna_adpcm_vol, opna_adpcm_pan);
                        }
                    }
                    TimedAction::FmSoftLfo { .. } | TimedAction::FmSoftLfoEnable { .. } => {}
                }
            }
            for ch in 0..3 {
                if opna_ssg_active[ch] {
                    let env = opna_ssg_env[ch];
                    let base_v = opna_ssg_vol[ch] as f32;
                    let scale = if env[5] >= 200 {
                        (1.0 - (opna_ssg_tick_age[ch] as f32) * 0.08).max(0.25)
                    } else {
                        (1.0 - (opna_ssg_tick_age[ch] as f32) * 0.015).max(0.70)
                    };
                    let lvl = (base_v * scale).round().clamp(0.0, 15.0) as u8;
                    opna.write_reg(0, 0x08 + ch as u8, lvl);
                    opna_ssg_tick_age[ch] += 1;
                }
            }
            next_tick += 1;
        }
        opna_phase += opna_ratio;
        while opna_phase >= 1.0 {
            let s = opna.next_sample_split();
            let ssg_sum = ((s.ssg[0] as f32 + s.ssg[1] as f32 + s.ssg[2] as f32) / 4095.0 - 0.5)
                * 0.10;
            cur_opna_l = (s.fm.0 as f32 / 32768.0) * 0.85 + ssg_sum;
            cur_opna_r = (s.fm.1 as f32 / 32768.0) * 0.85 + ssg_sum;
            opna_phase -= 1.0;
        }
        let (sl, sr) = soft_player.next_48k();
        opna_l.push((cur_opna_l + sl * 0.65).clamp(-1.0, 1.0));
        opna_r.push((cur_opna_r + sr * 0.65).clamp(-1.0, 1.0));
    }
    let opna_wav = out_dir.join("disco1_opna.wav");
    write_wav_stereo_48k(&opna_wav, &opna_l, &opna_r).expect("write disco1_opna.wav");
    println!("  OPNA   : {}", opna_wav.display());

    // =========================================================================
    // B. Render TSC-16 Version via `tsc_synth::SoundChip`
    // =========================================================================
    println!("Uploading bank to TSC-16 SoundChip...");
    let mut chip = SoundChip::new();
    let mut pcm_cursor = 0u32;
    let mut sample_cursor = 0u8;
    let mut patch_cursor = 0u8;

    let mut upload_sample = |chip: &mut SoundChip, pcm: &[i8], mut entry: SampleEntry| -> u8 {
        // Align to 2 bytes
        pcm_cursor = (pcm_cursor + 1) & !1;
        let off = pcm_cursor;
        chip.write_reg(reg::DATA_TGT, 0);
        chip.write_reg(reg::DATA_ADDR_0, (off & 0xFF) as u8);
        chip.write_reg(reg::DATA_ADDR_1, ((off >> 8) & 0xFF) as u8);
        chip.write_reg(reg::DATA_ADDR_2, ((off >> 16) & 0xFF) as u8);
        for &b in pcm {
            chip.write_reg(reg::DATA, b as u8);
        }
        pcm_cursor += pcm.len() as u32;

        entry.start += off;
        entry.loop_start += off;
        entry.loop_end += off;

        let s_idx = sample_cursor;
        let s_off = (s_idx as u32) * 16;
        chip.write_reg(reg::DATA_TGT, 1);
        chip.write_reg(reg::DATA_ADDR_0, (s_off & 0xFF) as u8);
        chip.write_reg(reg::DATA_ADDR_1, ((s_off >> 8) & 0xFF) as u8);
        chip.write_reg(reg::DATA_ADDR_2, 0);
        for b in entry.to_bytes() {
            chip.write_reg(reg::DATA, b);
        }
        sample_cursor += 1;
        s_idx
    };

    let mut upload_patch = |chip: &mut SoundChip, patch: Patch| -> u8 {
        let p_idx = patch_cursor;
        let p_off = (p_idx as u32) * 64;
        chip.write_reg(reg::DATA_TGT, 2);
        chip.write_reg(reg::DATA_ADDR_0, (p_off & 0xFF) as u8);
        chip.write_reg(reg::DATA_ADDR_1, ((p_off >> 8) & 0xFF) as u8);
        chip.write_reg(reg::DATA_ADDR_2, 0);
        for b in patch.to_bytes() {
            chip.write_reg(reg::DATA, b);
        }
        patch_cursor += 1;
        p_idx
    };

    // Upload 10 FM voices (primary patch + optional partner patch for ALG=4 2-voice detune!)
    // Compensate for each voice's base carrier TL so `VOICE.VOLUME` matches MUCOM88's direct TL replacement!
    let mut fm_sram_bytes = 0u32;
    let mut fm_patch_map: HashMap<usize, (u8, Option<u8>)> = HashMap::new();
    for &(vid, _) in disco1_voices {
        let fv = &fitted_fm[&vid];
        let s0 = upload_sample(&mut chip, &fv.pcm_i8, fv.sample_entry);
        fm_sram_bytes += (fv.pcm_i8.len() as u32 + 1) & !1;
        let mut p0 = fv.patch_fitted;
        p0.sample = s0;
        p0.send = 16;
        let p0_idx = upload_patch(&mut chip, p0);

        let p1_opt = if let Some((ref pcm1, entry1, mut p1, _, _)) = fv.voice2 {
            let s1 = upload_sample(&mut chip, pcm1, entry1);
            fm_sram_bytes += (pcm1.len() as u32 + 1) & !1;
            p1.sample = s1;
            p1.send = 16;
            Some(upload_patch(&mut chip, p1))
        } else {
            None
        };
        fm_patch_map.insert(vid, (p0_idx, p1_opt));
    }

    // Upload 6 ADPCM-B samples used in disco1.muc (@1, 3, 5, 6, 8, 14) as 8-bit one-shots
    let mut adpcm_sram_bytes = 0u32;
    let mut adpcm_patch_map: HashMap<usize, u8> = HashMap::new();
    for &id in &[1usize, 3, 5, 6, 8, 14] {
        if let Some(samp) = adpcm_bank.get(&id) {
            let pcm_i8: Vec<i8> = samp
                .pcm_i16
                .iter()
                .map(|&s| (s >> 8).clamp(-127, 127) as i8)
                .collect();
            // MUCOM88 PCMNMB table: o1 c (MIDI 24) = 16,144 Hz, o1 e (MIDI 28) = 20,296 Hz
            let rate_a4 = (16_144.0 * 2.0f64.powf((69.0 - 24.0) / 12.0)).round() as u32;
            let entry = SampleEntry {
                start: 0,
                loop_start: 0,
                loop_end: pcm_i8.len() as u32,
                rate: rate_a4,
                flags: 0,
            };
            let s_idx = upload_sample(&mut chip, &pcm_i8, entry);
            adpcm_sram_bytes += (pcm_i8.len() as u32 + 1) & !1;
            let mut p = Patch::default();
            p.sample = s_idx;
            p.level = 18; // ~-6 dB lower so drums sit naturally with FM
            p.send = 12;
            for i in 0..4 {
                p.slots[i] = Slot { eg: 3, dest: 0, depth: 0 };
            }
            adpcm_patch_map.insert(id, upload_patch(&mut chip, p));
        }
    }
    drop(upload_sample);

    // Upload 2 SSG patches using BUILT-IN Square 247 (0 bytes SRAM!)
    let mut make_ssg_patch = |pluck: bool| -> u8 {
        let mut p = Patch::default();
        p.sample = 247; // Built-in Square 50% (0 bytes!)
        p.level = 24;   // -9 dB quieter so PSG blends naturally under FM
        p.send = 12;
        p.eg[0] = if pluck {
            EgParams {
                time: [0, 0, 36, 60, 20],
                level: [127, 127, 92, 64, 0],
                ks: 0,
            }
        } else {
            EgParams {
                time: [0, 0, 50, 80, 28],
                level: [127, 127, 114, 108, 0],
                ks: 0,
            }
        };
        p.slots[0] = Slot { eg: 0, dest: 1, depth: 127 };
        for i in 1..4 {
            p.slots[i] = Slot { eg: 3, dest: 0, depth: 0 };
        }
        upload_patch(&mut chip, p)
    };
    let ssg_sustain_patch = make_ssg_patch(false);
    let ssg_pluck_patch = make_ssg_patch(true);

    // Upload 2 Rhythm patches using BUILT-IN Noise 255 + SVF (0 bytes SRAM!)
    let hh_patch = {
        let mut p = Patch::default();
        p.sample = 255; // Built-in xorshift Noise (0 bytes!)
        p.level = 12;
        p.filter_mode = 3; // HP
        p.filter_cutoff = 112 * 256; // crisp hi-hat (~5 kHz HPF)
        p.filter_reso = 24;
        p.eg[0] = EgParams {
            time: [0, 0, 24, 34, 20],
            level: [127, 127, 60, 0, 0],
            ks: 0,
        };
        p.slots[0] = Slot { eg: 0, dest: 1, depth: 127 };
        for i in 1..4 {
            p.slots[i] = Slot { eg: 3, dest: 0, depth: 0 };
        }
        upload_patch(&mut chip, p)
    };
    let rim_patch = {
        let mut p = Patch::default();
        p.sample = 255;
        p.level = 10;
        p.filter_mode = 2; // BP
        p.filter_cutoff = 92 * 256;
        p.filter_reso = 40;
        p.eg[0] = EgParams {
            time: [0, 0, 22, 32, 20],
            level: [127, 127, 50, 0, 0],
            ks: 0,
        };
        p.slots[0] = Slot { eg: 0, dest: 1, depth: 127 };
        for i in 1..4 {
            p.slots[i] = Slot { eg: 3, dest: 0, depth: 0 };
        }
        upload_patch(&mut chip, p)
    };

    // Global TSC-16 settings (subtle studio reverb)
    chip.write_reg(reg::MASTER_VOL, 120);
    chip.write_reg(reg::REV_LEVEL, 20);
    chip.write_reg(reg::REV_TIME, 48);
    chip.write_reg(reg::REV_DAMP, 64);
    chip.write_reg(reg::REV_PREDLY, 12);

    println!(
        "TSC-16 SRAM breakdown: FM = {} B ({:.1} KiB), ADPCM = {} B ({:.1} KiB), SSG = 0 B, Rhythm = 0 B | TOTAL = {} B ({:.1} KiB / 256 KiB = {:.1}%)",
        fm_sram_bytes,
        fm_sram_bytes as f64 / 1024.0,
        adpcm_sram_bytes,
        adpcm_sram_bytes as f64 / 1024.0,
        pcm_cursor,
        pcm_cursor as f64 / 1024.0,
        (pcm_cursor as f64 / 262144.0) * 100.0
    );

    println!("Rendering TSC-16 version (disco1_tsc16.wav)...");
    let mut tsc_fm_vid = [104usize; 6];
    let mut tsc_fm_vol = [12usize; 6];
    let mut tsc_fm_pan = [0i8; 6];
    let mut tsc_fm_dt = [0i32; 6];
    // Partner voice assignment for ALG=4 dual-voice detune (voices 12..15)
    let mut fm_partner_voice: [Option<usize>; 6] = [None; 6];
    let mut partner_owner: [Option<usize>; 4] = [None; 4]; // voices 12..15
    let mut fallback_count = 0usize;
    let mut dual_count = 0usize;

    let mut tsc_ssg_vol = [10usize; 3];
    let mut tsc_ssg_dt = [0i32; 3];
    let mut tsc_ssg_pluck = [false; 3];
    let mut tsc_adpcm_id = 1usize;
    let mut tsc_adpcm_vol = 46i32;
    let mut tsc_adpcm_pan = 0i8;

    let write_voice_pitch_bend = |chip: &mut SoundChip, v: usize, midi: u8, bend: i16| {
        let vb = reg::VOICE_BASE + (v as u16) * reg::VOICE_STRIDE;
        let pitch: u16 = (midi as u16) << 8;
        chip.write_reg(vb + reg::voice::PITCH_LO, (pitch & 0xFF) as u8);
        chip.write_reg(vb + reg::voice::PITCH_HI, (pitch >> 8) as u8);
        let bb = bend.to_le_bytes();
        chip.write_reg(vb + reg::voice::BEND_LO, bb[0]);
        chip.write_reg(vb + reg::voice::BEND_HI, bb[1]);
    };

    let total_blocks = (total_48k + BLOCK_SIZE - 1) / BLOCK_SIZE;
    let mut tsc_l = Vec::with_capacity(total_blocks * BLOCK_SIZE);
    let mut tsc_r = Vec::with_capacity(total_blocks * BLOCK_SIZE);

    let mut next_tick = 0usize;
    for blk in 0..total_blocks {
        let s_idx = blk * BLOCK_SIZE;
        let tick_now = ((s_idx as f64) / samples_per_tick_48k).floor() as usize;
        while next_tick <= tick_now && next_tick < timeline.len() {
            for act in &timeline[next_tick] {
                match *act {
                    TimedAction::FmVoice { ch, voice_id } => {
                        // Release any old partner voice
                        if let Some(pv) = fm_partner_voice[ch].take() {
                            let vb = reg::VOICE_BASE + (pv as u16) * reg::VOICE_STRIDE;
                            chip.write_reg(vb + reg::voice::KEY, 0x00);
                            partner_owner[pv - 12] = None;
                        }
                        tsc_fm_vid[ch] = voice_id;
                    }
                    TimedAction::FmVol { ch, vol } => {
                        tsc_fm_vol[ch] = vol;
                        let tv = (127i32 - (FM_VOL_TL[vol] as i32) * 2).clamp(0, 127) as u8;
                        let vb = reg::VOICE_BASE + (ch as u16) * reg::VOICE_STRIDE;
                        chip.write_reg(vb + reg::voice::VOLUME, tv);
                        if let Some(pv) = fm_partner_voice[ch] {
                            let pvb = reg::VOICE_BASE + (pv as u16) * reg::VOICE_STRIDE;
                            chip.write_reg(pvb + reg::voice::VOLUME, tv);
                        }
                    }
                    TimedAction::FmPan { ch, pan } => {
                        let tp: i8 = match pan {
                            1 => 48,  // R
                            2 => -48, // L
                            _ => 0,   // C
                        };
                        tsc_fm_pan[ch] = tp;
                        let vb = reg::VOICE_BASE + (ch as u16) * reg::VOICE_STRIDE;
                        chip.write_reg(vb + reg::voice::PAN, tp as u8);
                        if let Some(pv) = fm_partner_voice[ch] {
                            let pvb = reg::VOICE_BASE + (pv as u16) * reg::VOICE_STRIDE;
                            chip.write_reg(pvb + reg::voice::PAN, tp as u8);
                        }
                    }
                    TimedAction::FmDetune { ch, detune } => tsc_fm_dt[ch] = detune,
                    TimedAction::FmKeyOn { ch, midi, tied } => {
                        let vid = tsc_fm_vid[ch];
                        let Some(&(p0, p1_opt)) = fm_patch_map.get(&vid) else {
                            continue;
                        };
                        let tv = (127i32 - (FM_VOL_TL[tsc_fm_vol[ch]] as i32) * 2).clamp(0, 127) as u8;
                        // Approximate MUCOM88 D detune in 1/256 semitone units (~2 units per D)
                        let dt_bend = (tsc_fm_dt[ch] * 2).clamp(-1024, 1024) as i16;
                        let vb = reg::VOICE_BASE + (ch as u16) * reg::VOICE_STRIDE;

                        if let Some(p1) = p1_opt {
                            // Pattern A: ALG=4 2-voice detune (or 1-voice fallback if voices 12..15 full!)
                            let pv_opt = fm_partner_voice[ch].or_else(|| {
                                for slot in 0..4 {
                                    if partner_owner[slot].is_none() {
                                        partner_owner[slot] = Some(ch);
                                        fm_partner_voice[ch] = Some(12 + slot);
                                        return Some(12 + slot);
                                    }
                                }
                                None
                            });
                            let mv = &opna_voices[&vid];
                            let b0 = stack_detune_bend_units(mv, 0, midi).saturating_add(dt_bend);
                            let b1 = stack_detune_bend_units(mv, 1, midi).saturating_add(dt_bend);

                            chip.write_reg(vb + reg::voice::PATCH, p0);
                            chip.write_reg(vb + reg::voice::PAN, tsc_fm_pan[ch] as u8);
                            if let Some(pv) = pv_opt {
                                dual_count += 1;
                                chip.write_reg(vb + reg::voice::VOLUME, tv);
                                write_voice_pitch_bend(&mut chip, ch, midi, b0);
                                let pvb = reg::VOICE_BASE + (pv as u16) * reg::VOICE_STRIDE;
                                chip.write_reg(pvb + reg::voice::PATCH, p1);
                                chip.write_reg(pvb + reg::voice::VOLUME, tv);
                                chip.write_reg(pvb + reg::voice::PAN, tsc_fm_pan[ch] as u8);
                                write_voice_pitch_bend(&mut chip, pv, midi, b1);
                                if !tied {
                                    chip.write_reg(vb + reg::voice::KEY, 0x80);
                                    chip.write_reg(pvb + reg::voice::KEY, 0x80);
                                }
                            } else {
                                // 1-voice fallback!
                                fallback_count += 1;
                                chip.write_reg(vb + reg::voice::VOLUME, tv.saturating_add(12).min(127));
                                write_voice_pitch_bend(&mut chip, ch, midi, dt_bend);
                                if !tied {
                                    chip.write_reg(vb + reg::voice::KEY, 0x80);
                                }
                            }
                        } else {
                            chip.write_reg(vb + reg::voice::PATCH, p0);
                            chip.write_reg(vb + reg::voice::VOLUME, tv);
                            chip.write_reg(vb + reg::voice::PAN, tsc_fm_pan[ch] as u8);
                            write_voice_pitch_bend(&mut chip, ch, midi, dt_bend);
                            if !tied {
                                chip.write_reg(vb + reg::voice::KEY, 0x80);
                            }
                        }
                    }
                    TimedAction::FmKeyOff { ch } => {
                        let vb = reg::VOICE_BASE + (ch as u16) * reg::VOICE_STRIDE;
                        chip.write_reg(vb + reg::voice::KEY, 0x00);
                        if let Some(pv) = fm_partner_voice[ch].take() {
                            let pvb = reg::VOICE_BASE + (pv as u16) * reg::VOICE_STRIDE;
                            chip.write_reg(pvb + reg::voice::KEY, 0x00);
                            partner_owner[pv - 12] = None;
                        }
                    }
                    TimedAction::SsgVol { ch, vol } => {
                        tsc_ssg_vol[ch] = vol;
                        let v = 6 + ch;
                        let tv = (127i32 - ((15 - vol) as i32) * 5).clamp(0, 127) as u8;
                        let vb = reg::VOICE_BASE + (v as u16) * reg::VOICE_STRIDE;
                        chip.write_reg(vb + reg::voice::VOLUME, tv);
                    }
                    TimedAction::SsgDetune { ch, detune } => tsc_ssg_dt[ch] = detune,
                    TimedAction::SsgEnv { ch, env } => tsc_ssg_pluck[ch] = env[5] >= 200,
                    TimedAction::SsgKeyOn { ch, midi, tied } => {
                        let v = 6 + ch;
                        let vb = reg::VOICE_BASE + (v as u16) * reg::VOICE_STRIDE;
                        let p = if tsc_ssg_pluck[ch] {
                            ssg_pluck_patch
                        } else {
                            ssg_sustain_patch
                        };
                        let tv = (127i32 - ((15 - tsc_ssg_vol[ch]) as i32) * 5).clamp(0, 127) as u8;
                        chip.write_reg(vb + reg::voice::PATCH, p);
                        chip.write_reg(vb + reg::voice::VOLUME, tv);
                        chip.write_reg(vb + reg::voice::PAN, 0);
                        let dt_bend = (tsc_ssg_dt[ch] * 2).clamp(-1024, 1024) as i16;
                        write_voice_pitch_bend(&mut chip, v, midi, dt_bend);
                        if !tied {
                            chip.write_reg(vb + reg::voice::KEY, 0x80);
                        }
                    }
                    TimedAction::SsgKeyOff { ch } => {
                        let v = 6 + ch;
                        let vb = reg::VOICE_BASE + (v as u16) * reg::VOICE_STRIDE;
                        chip.write_reg(vb + reg::voice::KEY, 0x00);
                    }
                    TimedAction::RhythmHit { mask } => {
                        if (mask & 0x0C) != 0 {
                            let vb = reg::VOICE_BASE + 10 * reg::VOICE_STRIDE;
                            chip.write_reg(vb + reg::voice::PATCH, hh_patch);
                            chip.write_reg(vb + reg::voice::VOLUME, if (mask & 0x04) != 0 { 115 } else { 88 });
                            chip.write_reg(vb + reg::voice::PAN, 20);
                            write_voice_pitch_bend(&mut chip, 10, 69, 0);
                            chip.write_reg(vb + reg::voice::KEY, 0x80);
                        }
                        if (mask & 0x22) != 0 {
                            let vb = reg::VOICE_BASE + 11 * reg::VOICE_STRIDE;
                            chip.write_reg(vb + reg::voice::PATCH, rim_patch);
                            chip.write_reg(vb + reg::voice::VOLUME, 100);
                            chip.write_reg(vb + reg::voice::PAN, (-20i8) as u8);
                            write_voice_pitch_bend(&mut chip, 11, 69, 0);
                            chip.write_reg(vb + reg::voice::KEY, 0x80);
                        }
                    }
                    TimedAction::AdpcmVoice { id } => tsc_adpcm_id = id,
                    TimedAction::AdpcmVol { vol } => tsc_adpcm_vol = vol,
                    TimedAction::AdpcmPan { pan } => {
                        tsc_adpcm_pan = match pan {
                            1 => 44,
                            2 => -44,
                            _ => 0,
                        };
                    }
                    TimedAction::AdpcmKeyOn { midi } => {
                        if let Some(&p_idx) = adpcm_patch_map.get(&tsc_adpcm_id) {
                            let vb = reg::VOICE_BASE + 9 * reg::VOICE_STRIDE;
                            let tv = ((tsc_adpcm_vol.clamp(0, 64) * 127) / 48).clamp(0, 127) as u8;
                            chip.write_reg(vb + reg::voice::PATCH, p_idx);
                            chip.write_reg(vb + reg::voice::VOLUME, tv);
                            chip.write_reg(vb + reg::voice::PAN, tsc_adpcm_pan as u8);
                            write_voice_pitch_bend(&mut chip, 9, midi, 0);
                            chip.write_reg(vb + reg::voice::KEY, 0x80);
                        }
                    }
                    TimedAction::FmSoftLfo { .. } | TimedAction::FmSoftLfoEnable { .. } => {}
                }
            }
            next_tick += 1;
        }

        let bo = chip.render_block();
        for i in 0..BLOCK_SIZE {
            tsc_l.push(bo.l[i] as f32 / 32768.0);
            tsc_r.push(bo.r[i] as f32 / 32768.0);
        }
    }

    let tsc_wav = out_dir.join("disco1_tsc16.wav");
    write_wav_stereo_48k(&tsc_wav, &tsc_l, &tsc_r).expect("write disco1_tsc16.wav");

    println!(
        "Done! ALG=4 2-voice triggers = {}, 1-voice fallbacks = {}",
        dual_count, fallback_count
    );
    println!("  TSC-16 : {}", tsc_wav.display());
}

/// Render each MUCOM88 channel (`A..K`) in isolation on BOTH OPNA and TSC-16 (first 32 seconds),
/// print a per-channel RMS dB & LSD diagnostic table, and save per-channel A/B WAVs
/// (`ch_<X>_ab.wav`: 16s OPNA -> 16s TSC-16) so every discrepancy is immediately visible!
pub fn run_channel_check(
    song: &MucomSong,
    voice_bank: &[u8],
    adpcm_bank: &HashMap<usize, AdpcmSample>,
    out_dir: &Path,
) {
    use crate::analysis::SpectralRef;

    let ch_dir = out_dir.join("channels");
    std::fs::create_dir_all(&ch_dir).expect("mkdir channels");

    println!("=== Per-Channel OPNA vs TSC-16 Diagnostic (first 32s of disco1.muc) ===");
    println!(
        "{:<4} {:<10} | {:>10} {:>10} {:>9} | {:>9}",
        "Ch", "Type", "OPNA RMS", "TSC RMS", "Vol Diff", "LSD"
    );
    println!("{}", "-".repeat(66));

    let order: &[(char, &str)] = &[
        ('A', "FM Bass"),
        ('B', "FM Pad/Mel"),
        ('C', "FM Mel"),
        ('H', "FM Pad/Brs"),
        ('I', "FM Stab"),
        ('J', "FM Lead/Cb"),
        ('D', "SSG 1"),
        ('E', "SSG 2"),
        ('F', "SSG 3"),
        ('G', "Rhythm"),
        ('K', "ADPCM"),
    ];

    // Keep Tempo from channel K in every isolated solo song!
    let tempo_ev = song
        .channels
        .get(&'K')
        .and_then(|evs| {
            evs.iter()
                .find(|e| matches!(e, MmlEvent::Tempo(_)))
                .cloned()
        })
        .unwrap_or(MmlEvent::Tempo(189.0));

    for &(ch, label) in order {
        let Some(evs) = song.channels.get(&ch) else {
            continue;
        };
        let mut solo_map = HashMap::new();
        let mut solo_evs = vec![tempo_ev.clone()];
        solo_evs.extend(evs.iter().cloned());
        solo_map.insert(ch, solo_evs);
        let solo_song = MucomSong { channels: solo_map };

        // Render solo into temp buffers via render_disco1_comparison? Better: render 32s directly!
        let (opna_m, tsc_m) = render_solo_32s(&solo_song, voice_bank, adpcm_bank);

        let rms_db = |s: &[f32]| -> f64 {
            let e: f64 = s.iter().map(|&x| (x as f64) * (x as f64)).sum();
            let r = (e / s.len().max(1) as f64).sqrt();
            20.0 * r.max(1e-6).log10()
        };
        let o_db = rms_db(&opna_m);
        let t_db = rms_db(&tsc_m);
        let spec = SpectralRef::new(&opna_m);
        let lsd = spec.distance_db(&tsc_m);

        println!(
            "{:<4} {:<10} | {:>8.1}dB {:>8.1}dB {:>+7.1}dB | {:>7.2}dB",
            ch,
            label,
            o_db,
            t_db,
            t_db - o_db,
            lsd
        );

        // Save 16s OPNA -> 0.5s silence -> 16s TSC-16 A/B WAV
        let n16 = (16.0 * 48_000.0) as usize;
        let gap = vec![0.0f32; (0.5 * 48_000.0) as usize];
        let mut ab = Vec::new();
        ab.extend_from_slice(&opna_m[..n16.min(opna_m.len())]);
        ab.extend_from_slice(&gap);
        ab.extend_from_slice(&tsc_m[..n16.min(tsc_m.len())]);
        crate::wav_out::write_wav_mono_48k(&ch_dir.join(format!("ch_{}_ab.wav", ch)), &ab)
            .expect("write ch wav");
    }
    println!("\nPer-channel A/B WAVs written to {}", ch_dir.display());
}

/// Fast 32-second mono renderer for a single isolated channel on both OPNA and TSC-16.
fn render_solo_32s(
    song: &MucomSong,
    voice_bank: &[u8],
    adpcm_bank: &HashMap<usize, AdpcmSample>,
) -> (Vec<f32>, Vec<f32>) {
    let tmp_dir = std::env::temp_dir().join("opna2tsc_solo_tmp");
    std::fs::create_dir_all(&tmp_dir).ok();
    // Reuse exact same pipeline on a truncated 32s timeline!
    // (Quickly fit only voices actually used in `song`!)
    let (timeline, timer_b_val, _) = build_timeline(song);
    let sec_per_tick = 2304.0 * (256.0 - timer_b_val.clamp(0.0, 255.0)) / 7_987_200.0;
    let total_48k = (32.0 * 48_000.0) as usize;
    let samples_per_tick_48k = sec_per_tick * 48_000.0;

    // Collect FM voices used in this solo song
    let mut used_vids: Vec<usize> = Vec::new();
    for evs in song.channels.values() {
        for ev in evs {
            if let MmlEvent::Voice(v) = *ev {
                if !used_vids.contains(&v) {
                    used_vids.push(v);
                }
            }
        }
    }
    let ref_note_for = |vid: usize| -> u8 {
        match vid {
            125 => 40,
            90 | 91 | 108 => 52,
            59 => 57,
            21 | 85 | 134 => 64,
            _ => 67,
        }
    };

    let mut opna_voices: HashMap<usize, MucomVoice> = HashMap::new();
    let mut fitted_fm: HashMap<usize, FittedVoice> = HashMap::new();
    for &vid in &used_vids {
        if let Some(mv) = MucomVoice::from_bank(voice_bank, vid) {
            if matches!(vid, 21 | 59 | 85 | 90 | 91 | 93 | 104 | 108 | 125 | 134) {
                let mut mv_tl0 = mv.clone();
                match mv_tl0.alg {
                    0..=3 => mv_tl0.ops[3].tl = 0,
                    4 => { mv_tl0.ops[2].tl = 0; mv_tl0.ops[3].tl = 0; }
                    5 | 6 => { mv_tl0.ops[1].tl = 0; mv_tl0.ops[2].tl = 0; mv_tl0.ops[3].tl = 0; }
                    _ => { for op in &mut mv_tl0.ops { op.tl = 0; } }
                }
                let mut fv = fit_opna_voice(&mv_tl0, ref_note_for(vid), 0.90, 0.45, None);
                if vid == 21 || vid == 85 {
                    let mut p = fv.patch_fitted;
                    p.lfo = LfoParams { mode: 1 << 3, rate: 80, pitch_depth: 0, amp_depth: 0, cutoff_depth: 18 };
                    p.filter_mode = 4;
                    p.filter_cutoff = 60 * 256 + 26 * 256;
                    p.filter_keytrack = 64;
                    p.filter_reso = 16;
                    p.eg[1] = EgParams { time: [70, 0, 44, 0, p.eg[0].time[4].max(32)], level: [127, 127, 0, 0, 0], ks: 2 };
                    p.slots[1] = Slot { eg: 1, dest: 3, depth: 96 };
                    p.eg[2] = EgParams { time: [70, 44, 0, 0, p.eg[0].time[4].max(32)], level: [0, 127, 127, 127, 127], ks: 2 };
                    p.slots[2] = Slot { eg: 2, dest: 8, depth: 127 };
                    fv.patch_fitted = p;
                }
                opna_voices.insert(vid, mv);
                fitted_fm.insert(vid, fv);
            }
        }
    }

    // --- OPNA 32s ---
    let mut opna = Opna::new_with_ram();
    opna.write_reg(0, 0x07, 0x38);
    for ch in 0..6 {
        opna.write_reg(if ch < 3 { 0 } else { 1 }, 0xB4 + (ch % 3) as u8, 0xC0);
    }
    let mut opna_fm_vid = [104usize; 6];
    let mut opna_fm_vol = [12usize; 6];
    let mut opna_fm_dt = [0i32; 6];
    let mut opna_ssg_vol = [10usize; 3];
    let mut opna_ssg_dt = [0i32; 3];
    let mut opna_ssg_env = [[255u8, 255, 255, 190, 0, 10]; 3];
    let mut opna_ssg_active = [false; 3];
    let mut opna_ssg_tick_age = [0u32; 3];
    let mut opna_adpcm_id = 1usize;
    let mut opna_adpcm_vol = 46i32;
    let mut opna_adpcm_pan = 3u8;
    let mut soft_player = SoftSamplePlayer::new();

    let mut opna_m = Vec::with_capacity(total_48k);
    let fs_opna = 7_987_200.0 / 144.0;
    let mut opna_phase = 0.0f64;
    let opna_ratio = fs_opna / 48_000.0;
    let mut cur_o = 0.0f32;
    let mut next_tick = 0usize;

    for s_idx in 0..total_48k {
        let tick_now = ((s_idx as f64) / samples_per_tick_48k).floor() as usize;
        while next_tick <= tick_now && next_tick < timeline.len() {
            for act in &timeline[next_tick] {
                match *act {
                    TimedAction::FmVoice { ch, voice_id } => {
                        opna_fm_vid[ch] = voice_id;
                        if let Some(v) = opna_voices.get(&voice_id) {
                            opna_load_fm_voice(&mut opna, ch, v, FM_VOL_TL[opna_fm_vol[ch]]);
                        }
                    }
                    TimedAction::FmVol { ch, vol } => {
                        opna_fm_vol[ch] = vol;
                        if let Some(v) = opna_voices.get(&opna_fm_vid[ch]) {
                            opna_update_fm_tl(&mut opna, ch, v, FM_VOL_TL[vol]);
                        }
                    }
                    TimedAction::FmPan { ch, pan } => {
                        opna.write_reg(if ch < 3 { 0 } else { 1 }, 0xB4 + (ch % 3) as u8, opna_pan_byte(pan));
                    }
                    TimedAction::FmDetune { ch, detune } => opna_fm_dt[ch] = detune,
                    TimedAction::FmKeyOn { ch, midi, tied } => {
                        if !tied { opna_key_on(&mut opna, ch, false); }
                        opna_set_fm_pitch(&mut opna, ch, midi, opna_fm_dt[ch]);
                        if !tied { opna_key_on(&mut opna, ch, true); }
                    }
                    TimedAction::FmKeyOff { ch } => opna_key_on(&mut opna, ch, false),
                    TimedAction::SsgVol { ch, vol } => opna_ssg_vol[ch] = vol,
                    TimedAction::SsgDetune { ch, detune } => opna_ssg_dt[ch] = detune,
                    TimedAction::SsgEnv { ch, env } => opna_ssg_env[ch] = env,
                    TimedAction::SsgKeyOn { ch, midi, tied } => {
                        let freq = 440.0 * 2.0f64.powf((midi as f64 - 69.0) / 12.0);
                        let tp = ((124_800.0 / freq).round() as i32 - opna_ssg_dt[ch] / 4).clamp(1, 4095) as u16;
                        opna.write_reg(0, (ch * 2) as u8, (tp & 0xFF) as u8);
                        opna.write_reg(0, (ch * 2 + 1) as u8, ((tp >> 8) & 0x0F) as u8);
                        if !tied { opna_ssg_active[ch] = true; opna_ssg_tick_age[ch] = 0; }
                    }
                    TimedAction::SsgKeyOff { ch } => {
                        opna_ssg_active[ch] = false;
                        opna.write_reg(0, 0x08 + ch as u8, 0);
                    }
                    TimedAction::RhythmHit { mask } => soft_player.trigger_rhythm(mask),
                    TimedAction::AdpcmVoice { id } => opna_adpcm_id = id,
                    TimedAction::AdpcmVol { vol } => opna_adpcm_vol = vol,
                    TimedAction::AdpcmPan { pan } => opna_adpcm_pan = pan,
                    TimedAction::AdpcmKeyOn { midi } => {
                        if let Some(samp) = adpcm_bank.get(&opna_adpcm_id) {
                            soft_player.trigger_adpcm(samp, midi, opna_adpcm_vol, opna_adpcm_pan);
                        }
                    }
                    TimedAction::FmSoftLfo { .. } | TimedAction::FmSoftLfoEnable { .. } => {}
                }
            }
            for ch in 0..3 {
                if opna_ssg_active[ch] {
                    let env = opna_ssg_env[ch];
                    let scale = if env[5] >= 200 {
                        (1.0 - (opna_ssg_tick_age[ch] as f32) * 0.08).max(0.25)
                    } else {
                        (1.0 - (opna_ssg_tick_age[ch] as f32) * 0.015).max(0.70)
                    };
                    let lvl = ((opna_ssg_vol[ch] as f32) * scale).round().clamp(0.0, 15.0) as u8;
                    opna.write_reg(0, 0x08 + ch as u8, lvl);
                    opna_ssg_tick_age[ch] += 1;
                }
            }
            next_tick += 1;
        }
        opna_phase += opna_ratio;
        while opna_phase >= 1.0 {
            let s = opna.next_sample_split();
            // High-pass DC-free SSG mix (unipolar 0..4095 per channel -> only center active channels)
            let mut ssg = 0.0f32;
            for ch in 0..3 {
                if opna_ssg_active[ch] {
                    ssg += (s.ssg[ch] as f32 / 4095.0 - 0.5) * 0.09;
                }
            }
            let fm = ((s.fm.0 as f32 + s.fm.1 as f32) * 0.5 / 32768.0) * 0.85;
            cur_o = fm + ssg;
            opna_phase -= 1.0;
        }
        let (sl, sr) = soft_player.next_48k();
        opna_m.push((cur_o + (sl + sr) * 0.5 * 0.65).clamp(-1.0, 1.0));
    }

    // --- TSC-16 32s ---
    let mut chip = SoundChip::new();
    let mut pcm_cursor = 0u32;
    let mut sample_cursor = 0u8;
    let mut patch_cursor = 0u8;
    let mut upload_sample = |chip: &mut SoundChip, pcm: &[i8], mut entry: SampleEntry| -> u8 {
        pcm_cursor = (pcm_cursor + 1) & !1;
        let off = pcm_cursor;
        chip.write_reg(reg::DATA_TGT, 0);
        chip.write_reg(reg::DATA_ADDR_0, (off & 0xFF) as u8);
        chip.write_reg(reg::DATA_ADDR_1, ((off >> 8) & 0xFF) as u8);
        chip.write_reg(reg::DATA_ADDR_2, ((off >> 16) & 0xFF) as u8);
        for &b in pcm { chip.write_reg(reg::DATA, b as u8); }
        pcm_cursor += pcm.len() as u32;
        entry.start += off; entry.loop_start += off; entry.loop_end += off;
        let s_idx = sample_cursor;
        let s_off = (s_idx as u32) * 16;
        chip.write_reg(reg::DATA_TGT, 1);
        chip.write_reg(reg::DATA_ADDR_0, (s_off & 0xFF) as u8);
        chip.write_reg(reg::DATA_ADDR_1, ((s_off >> 8) & 0xFF) as u8);
        chip.write_reg(reg::DATA_ADDR_2, 0);
        for b in entry.to_bytes() { chip.write_reg(reg::DATA, b); }
        sample_cursor += 1;
        s_idx
    };
    let mut upload_patch = |chip: &mut SoundChip, patch: Patch| -> u8 {
        let p_idx = patch_cursor;
        let p_off = (p_idx as u32) * 64;
        chip.write_reg(reg::DATA_TGT, 2);
        chip.write_reg(reg::DATA_ADDR_0, (p_off & 0xFF) as u8);
        chip.write_reg(reg::DATA_ADDR_1, ((p_off >> 8) & 0xFF) as u8);
        chip.write_reg(reg::DATA_ADDR_2, 0);
        for b in patch.to_bytes() { chip.write_reg(reg::DATA, b); }
        patch_cursor += 1;
        p_idx
    };

    let mut fm_patch_map: HashMap<usize, (u8, Option<u8>)> = HashMap::new();
    for (&vid, fv) in &fitted_fm {
        let s0 = upload_sample(&mut chip, &fv.pcm_i8, fv.sample_entry);
        let mut p0 = fv.patch_fitted;
        p0.sample = s0;
        p0.send = 0;
        let p0_idx = upload_patch(&mut chip, p0);
        let p1_opt = if let Some((ref pcm1, entry1, mut p1, _, _)) = fv.voice2 {
            let s1 = upload_sample(&mut chip, pcm1, entry1);
            p1.sample = s1;
            p1.send = 0;
            Some(upload_patch(&mut chip, p1))
        } else { None };
        fm_patch_map.insert(vid, (p0_idx, p1_opt));
    }
    let mut adpcm_patch_map: HashMap<usize, u8> = HashMap::new();
    for &id in &[1usize, 3, 5, 6, 8, 14] {
        if let Some(samp) = adpcm_bank.get(&id) {
            let pcm_i8: Vec<i8> = samp.pcm_i16.iter().map(|&s| (s >> 8).clamp(-127, 127) as i8).collect();
            // MUCOM88 PCMNMB table: o1 c (MIDI 24) = 16,144 Hz, o1 e (MIDI 28) = 20,296 Hz
            let rate_a4 = (16_144.0 * 2.0f64.powf((69.0 - 24.0) / 12.0)).round() as u32;
            let entry = SampleEntry { start: 0, loop_start: 0, loop_end: pcm_i8.len() as u32, rate: rate_a4, flags: 0 };
            let s_idx = upload_sample(&mut chip, &pcm_i8, entry);
            let mut p = Patch::default();
            p.sample = s_idx; p.level = 18; p.send = 0;
            for i in 0..4 { p.slots[i] = Slot { eg: 3, dest: 0, depth: 0 }; }
            adpcm_patch_map.insert(id, upload_patch(&mut chip, p));
        }
    }
    drop(upload_sample);

    let mut make_ssg = |pluck: bool| -> u8 {
        let mut p = Patch::default();
        p.sample = 247; p.level = 24; p.send = 0;
        p.eg[0] = if pluck {
            EgParams { time: [0, 0, 36, 60, 20], level: [127, 127, 92, 64, 0], ks: 0 }
        } else {
            EgParams { time: [0, 0, 50, 80, 28], level: [127, 127, 114, 108, 0], ks: 0 }
        };
        p.slots[0] = Slot { eg: 0, dest: 1, depth: 127 };
        for i in 1..4 { p.slots[i] = Slot { eg: 3, dest: 0, depth: 0 }; }
        upload_patch(&mut chip, p)
    };
    let ssg_sus = make_ssg(false);
    let ssg_plk = make_ssg(true);
    let hh_p = {
        let mut p = Patch::default();
        p.sample = 255; p.level = 12; p.filter_mode = 3; p.filter_cutoff = 112 * 256; p.filter_reso = 24;
        p.eg[0] = EgParams { time: [0, 0, 24, 34, 20], level: [127, 127, 60, 0, 0], ks: 0 };
        p.slots[0] = Slot { eg: 0, dest: 1, depth: 127 };
        for i in 1..4 { p.slots[i] = Slot { eg: 3, dest: 0, depth: 0 }; }
        upload_patch(&mut chip, p)
    };
    let rim_p = {
        let mut p = Patch::default();
        p.sample = 255; p.level = 10; p.filter_mode = 2; p.filter_cutoff = 92 * 256; p.filter_reso = 40;
        p.eg[0] = EgParams { time: [0, 0, 22, 32, 20], level: [127, 127, 50, 0, 0], ks: 0 };
        p.slots[0] = Slot { eg: 0, dest: 1, depth: 127 };
        for i in 1..4 { p.slots[i] = Slot { eg: 3, dest: 0, depth: 0 }; }
        upload_patch(&mut chip, p)
    };

    chip.write_reg(reg::MASTER_VOL, 120);
    chip.write_reg(reg::REV_LEVEL, 0);

    let mut tsc_fm_vid = [104usize; 6];
    let mut tsc_fm_vol = [12usize; 6];
    let mut tsc_fm_dt = [0i32; 6];
    let mut fm_partner: [Option<usize>; 6] = [None; 6];
    let mut partner_owner: [Option<usize>; 4] = [None; 4];
    let mut tsc_ssg_vol = [10usize; 3];
    let mut tsc_ssg_dt = [0i32; 3];
    let mut tsc_ssg_pluck = [false; 3];
    let mut tsc_adpcm_id = 1usize;
    let mut tsc_adpcm_vol = 46i32;

    let write_pb = |chip: &mut SoundChip, v: usize, midi: u8, bend: i16| {
        let vb = reg::VOICE_BASE + (v as u16) * reg::VOICE_STRIDE;
        let pitch: u16 = (midi as u16) << 8;
        chip.write_reg(vb + reg::voice::PITCH_LO, (pitch & 0xFF) as u8);
        chip.write_reg(vb + reg::voice::PITCH_HI, (pitch >> 8) as u8);
        let bb = bend.to_le_bytes();
        chip.write_reg(vb + reg::voice::BEND_LO, bb[0]);
        chip.write_reg(vb + reg::voice::BEND_HI, bb[1]);
    };

    let total_blocks = (total_48k + BLOCK_SIZE - 1) / BLOCK_SIZE;
    let mut tsc_m = Vec::with_capacity(total_blocks * BLOCK_SIZE);
    let mut next_tick = 0usize;
    for blk in 0..total_blocks {
        let tick_now = (((blk * BLOCK_SIZE) as f64) / samples_per_tick_48k).floor() as usize;
        while next_tick <= tick_now && next_tick < timeline.len() {
            for act in &timeline[next_tick] {
                match *act {
                    TimedAction::FmVoice { ch, voice_id } => {
                        if let Some(pv) = fm_partner[ch].take() {
                            chip.write_reg(reg::VOICE_BASE + (pv as u16) * reg::VOICE_STRIDE + reg::voice::KEY, 0);
                            partner_owner[pv - 12] = None;
                        }
                        tsc_fm_vid[ch] = voice_id;
                    }
                    TimedAction::FmVol { ch, vol } => {
                        tsc_fm_vol[ch] = vol;
                        let tv = (127i32 - (FM_VOL_TL[vol] as i32) * 2).clamp(0, 127) as u8;
                        chip.write_reg(reg::VOICE_BASE + (ch as u16) * reg::VOICE_STRIDE + reg::voice::VOLUME, tv);
                        if let Some(pv) = fm_partner[ch] {
                            chip.write_reg(reg::VOICE_BASE + (pv as u16) * reg::VOICE_STRIDE + reg::voice::VOLUME, tv);
                        }
                    }
                    TimedAction::FmDetune { ch, detune } => tsc_fm_dt[ch] = detune,
                    TimedAction::FmKeyOn { ch, midi, tied } => {
                        let vid = tsc_fm_vid[ch];
                        if let Some(&(p0, p1_opt)) = fm_patch_map.get(&vid) {
                            let tv = (127i32 - (FM_VOL_TL[tsc_fm_vol[ch]] as i32) * 2).clamp(0, 127) as u8;
                            let dt_b = (tsc_fm_dt[ch] * 2).clamp(-1024, 1024) as i16;
                            let vb = reg::VOICE_BASE + (ch as u16) * reg::VOICE_STRIDE;
                            if let Some(p1) = p1_opt {
                                let pv = fm_partner[ch].or_else(|| {
                                    for s in 0..4 {
                                        if partner_owner[s].is_none() {
                                            partner_owner[s] = Some(ch);
                                            fm_partner[ch] = Some(12 + s);
                                            return Some(12 + s);
                                        }
                                    }
                                    None
                                });
                                let mv = &opna_voices[&vid];
                                let b0 = stack_detune_bend_units(mv, 0, midi).saturating_add(dt_b);
                                let b1 = stack_detune_bend_units(mv, 1, midi).saturating_add(dt_b);
                                chip.write_reg(vb + reg::voice::PATCH, p0);
                                chip.write_reg(vb + reg::voice::VOLUME, tv);
                                write_pb(&mut chip, ch, midi, b0);
                                if let Some(pv) = pv {
                                    let pvb = reg::VOICE_BASE + (pv as u16) * reg::VOICE_STRIDE;
                                    chip.write_reg(pvb + reg::voice::PATCH, p1);
                                    chip.write_reg(pvb + reg::voice::VOLUME, tv);
                                    write_pb(&mut chip, pv, midi, b1);
                                    if !tied {
                                        chip.write_reg(vb + reg::voice::KEY, 0x80);
                                        chip.write_reg(pvb + reg::voice::KEY, 0x80);
                                    }
                                } else if !tied {
                                    chip.write_reg(vb + reg::voice::KEY, 0x80);
                                }
                            } else {
                                chip.write_reg(vb + reg::voice::PATCH, p0);
                                chip.write_reg(vb + reg::voice::VOLUME, tv);
                                write_pb(&mut chip, ch, midi, dt_b);
                                if !tied { chip.write_reg(vb + reg::voice::KEY, 0x80); }
                            }
                        }
                    }
                    TimedAction::FmKeyOff { ch } => {
                        chip.write_reg(reg::VOICE_BASE + (ch as u16) * reg::VOICE_STRIDE + reg::voice::KEY, 0);
                        if let Some(pv) = fm_partner[ch].take() {
                            chip.write_reg(reg::VOICE_BASE + (pv as u16) * reg::VOICE_STRIDE + reg::voice::KEY, 0);
                            partner_owner[pv - 12] = None;
                        }
                    }
                    TimedAction::SsgVol { ch, vol } => {
                        tsc_ssg_vol[ch] = vol;
                        let tv = (127i32 - ((15 - vol) as i32) * 5).clamp(0, 127) as u8;
                        chip.write_reg(reg::VOICE_BASE + ((6 + ch) as u16) * reg::VOICE_STRIDE + reg::voice::VOLUME, tv);
                    }
                    TimedAction::SsgDetune { ch, detune } => tsc_ssg_dt[ch] = detune,
                    TimedAction::SsgEnv { ch, env } => tsc_ssg_pluck[ch] = env[5] >= 200,
                    TimedAction::SsgKeyOn { ch, midi, tied } => {
                        let v = 6 + ch;
                        let vb = reg::VOICE_BASE + (v as u16) * reg::VOICE_STRIDE;
                        let tv = (127i32 - ((15 - tsc_ssg_vol[ch]) as i32) * 5).clamp(0, 127) as u8;
                        chip.write_reg(vb + reg::voice::PATCH, if tsc_ssg_pluck[ch] { ssg_plk } else { ssg_sus });
                        chip.write_reg(vb + reg::voice::VOLUME, tv);
                        write_pb(&mut chip, v, midi, (tsc_ssg_dt[ch] * 2).clamp(-1024, 1024) as i16);
                        if !tied { chip.write_reg(vb + reg::voice::KEY, 0x80); }
                    }
                    TimedAction::SsgKeyOff { ch } => {
                        chip.write_reg(reg::VOICE_BASE + ((6 + ch) as u16) * reg::VOICE_STRIDE + reg::voice::KEY, 0);
                    }
                    TimedAction::RhythmHit { mask } => {
                        if (mask & 0x0C) != 0 {
                            let vb = reg::VOICE_BASE + 10 * reg::VOICE_STRIDE;
                            chip.write_reg(vb + reg::voice::PATCH, hh_p);
                            chip.write_reg(vb + reg::voice::VOLUME, if (mask & 0x04) != 0 { 115 } else { 88 });
                            write_pb(&mut chip, 10, 69, 0);
                            chip.write_reg(vb + reg::voice::KEY, 0x80);
                        }
                        if (mask & 0x22) != 0 {
                            let vb = reg::VOICE_BASE + 11 * reg::VOICE_STRIDE;
                            chip.write_reg(vb + reg::voice::PATCH, rim_p);
                            chip.write_reg(vb + reg::voice::VOLUME, 100);
                            write_pb(&mut chip, 11, 69, 0);
                            chip.write_reg(vb + reg::voice::KEY, 0x80);
                        }
                    }
                    TimedAction::AdpcmVoice { id } => tsc_adpcm_id = id,
                    TimedAction::AdpcmVol { vol } => tsc_adpcm_vol = vol,
                    TimedAction::AdpcmKeyOn { midi } => {
                        if let Some(&p_idx) = adpcm_patch_map.get(&tsc_adpcm_id) {
                            let vb = reg::VOICE_BASE + 9 * reg::VOICE_STRIDE;
                            let tv = ((tsc_adpcm_vol.clamp(0, 64) * 127) / 48).clamp(0, 127) as u8;
                            chip.write_reg(vb + reg::voice::PATCH, p_idx);
                            chip.write_reg(vb + reg::voice::VOLUME, tv);
                            write_pb(&mut chip, 9, midi, 0);
                            chip.write_reg(vb + reg::voice::KEY, 0x80);
                        }
                    }
                    _ => {}
                }
            }
            next_tick += 1;
        }
        let bo = chip.render_block();
        for i in 0..BLOCK_SIZE {
            tsc_m.push(bo.m[i] as f32 / 32768.0);
        }
    }
    (opna_m, tsc_m)
}


fn push_vlq(buf: &mut Vec<u8>, mut v: u32) {
    let mut tmp = [0u8; 4];
    let mut n = 0usize;
    tmp[n] = (v & 0x7F) as u8;
    n += 1;
    v >>= 7;
    while v > 0 {
        tmp[n] = ((v & 0x7F) as u8) | 0x80;
        n += 1;
        v >>= 7;
    }
    for i in (0..n).rev() {
        buf.push(tmp[i]);
    }
}

fn patch_to_params(p: &Patch) -> tsc_ui::bank::PatchParams {
    let mut eg_time = [[0u8; 5]; 3];
    let mut eg_level = [[0i8; 5]; 3];
    let mut eg_ks = [0u8; 3];
    for i in 0..3 {
        eg_time[i] = p.eg[i].time;
        eg_level[i] = p.eg[i].level;
        eg_ks[i] = p.eg[i].ks;
    }
    let mut slot_eg = [3u8; 4];
    let mut slot_dest = [0u8; 4];
    let mut slot_depth = [0i8; 4];
    for i in 0..4 {
        slot_eg[i] = p.slots[i].eg;
        slot_dest[i] = p.slots[i].dest;
        slot_depth[i] = p.slots[i].depth;
    }
    tsc_ui::bank::PatchParams {
        level: p.level,
        filter_cutoff: p.filter_cutoff,
        filter_mode: p.filter_mode,
        filter_keytrack: p.filter_keytrack,
        filter_reso: p.filter_reso,
        pan: p.pan,
        send: p.send,
        porta_time: p.porta_time,
        porta_mode: p.porta_mode,
        lfo_mode: p.lfo.mode,
        lfo_rate: p.lfo.rate,
        lfo_pitch_depth: p.lfo.pitch_depth,
        lfo_amp_depth: p.lfo.amp_depth,
        lfo_cutoff_depth: p.lfo.cutoff_depth,
        eg_time,
        eg_level,
        eg_ks,
        slot_eg,
        slot_dest,
        slot_depth,
    }
}

/// Export `disco1.mid` (SMF Format 0, 16-channel TSC-16 arrangement) and matching
/// `disco1_song.tscbank` (with all FM + SSG + Rhythm + ADPCM patches and 16-voice ROUTING).
/// Target sample pack format options for `export_mucom_midi_and_bank`.
#[derive(Debug, Clone, Copy)]
pub struct ExportFormat {
    pub pack_16bit: bool,
    pub max_rate: Option<u32>,
    pub rate_div: u32,
    pub smf_format: u8,
}

impl Default for ExportFormat {
    fn default() -> Self {
        Self {
            pack_16bit: false,
            max_rate: None,
            rate_div: 1,
            smf_format: 0,
        }
    }
}

/// Export a MUCOM88 song to a Standard MIDI File (`<out_stem>.mid`) + matching TSC-16 bank
/// (`<out_stem>_song.tscbank`) by automatically discovering all used FM voices and ADPCM samples.
pub fn export_mucom_midi_and_bank(
    song: &MucomSong,
    voice_bank: &[u8],
    adpcm_bank: &HashMap<usize, AdpcmSample>,
    out_dir: &Path,
    stem: &str,
    out_stem: &str,
    fmt: ExportFormat,
) {
    use tsc_ui::bank::{
        MidiChannelConfig, PatchReverb, PatchSet, StandalonePatch, StandaloneSample,
    };

    std::fs::create_dir_all(out_dir).expect("mkdir out_dir");

    let (timeline, timer_b, total_ticks) = build_timeline(song);
    let sec_per_tick = 2304.0 * (256.0 - timer_b) / 7_987_200.0;

    // Print per-channel tick lengths to verify MML alignment
    let mut ch_keys: Vec<char> = song.channels.keys().copied().collect();
    ch_keys.sort();
    print!("Channel ticks ({stem}, timer_b={timer_b:.0}, total={total_ticks}):");
    for ch in &ch_keys {
        let mut t = 0u64;
        for ev in &song.channels[ch] {
            match ev {
                MmlEvent::Note { ticks, .. } | MmlEvent::Rest { ticks } => t += *ticks as u64,
                _ => {}
            }
        }
        print!(" {ch}:{t}");
    }
    println!();

    // Auto-discover all FM voice IDs + their median played MIDI note, all ADPCM IDs,
    // and all unique MUCOM88 SSG software envelopes (`E sv,ar,dr,sl,sr,rr`).
    let mut fm_cur_vid = [0usize; 6];
    let mut fm_notes: HashMap<usize, Vec<u8>> = HashMap::new();
    let mut fm_order: Vec<usize> = Vec::new();
    let mut adpcm_ids_set: Vec<usize> = Vec::new();
    let default_ssg_env: [u8; 6] = [255, 255, 255, 255, 0, 255];
    let mut ssg_env_order: Vec<[u8; 6]> = Vec::new();
    let mut ssg_cur_env = [default_ssg_env; 3];

    for acts in &timeline {
        for act in acts {
            match *act {
                TimedAction::FmVoice { ch, voice_id: id } => {
                    fm_cur_vid[ch] = id;
                    if !fm_order.contains(&id) {
                        fm_order.push(id);
                    }
                    fm_notes.entry(id).or_default();
                }
                TimedAction::FmKeyOn { ch, midi, .. } => {
                    let vid = fm_cur_vid[ch];
                    fm_notes.entry(vid).or_default().push(midi);
                }
                TimedAction::SsgEnv { ch, env } => {
                    ssg_cur_env[ch] = env;
                }
                TimedAction::SsgKeyOn { ch, .. } => {
                    let e = ssg_cur_env[ch];
                    if !ssg_env_order.contains(&e) {
                        ssg_env_order.push(e);
                    }
                }
                TimedAction::AdpcmVoice { id } => {
                    if !adpcm_ids_set.contains(&id) {
                        adpcm_ids_set.push(id);
                    }
                }
                _ => {}
            }
        }
    }
    adpcm_ids_set.sort();

    let mut song_voices: Vec<(usize, u8)> = Vec::new();
    for vid in fm_order {
        let mut notes = fm_notes.remove(&vid).unwrap_or_default();
        let ref_note = if notes.is_empty() {
            60
        } else {
            notes.sort();
            notes[notes.len() / 2].clamp(36, 76)
        };
        song_voices.push((vid, ref_note));
    }

    println!(
        "Fitting {} FM voices + {} ADPCM samples for {stem}.mid + {stem}_song.tscbank...",
        song_voices.len(),
        adpcm_ids_set.len()
    );
    let mut opna_voices: HashMap<usize, MucomVoice> = HashMap::new();
    let mut fitted_fm: HashMap<usize, FittedVoice> = HashMap::new();
    for &(vid, ref_note) in &song_voices {
        let Some(mv) = MucomVoice::from_bank(voice_bank, vid) else {
            eprintln!("Warning: FM voice @{vid} not found in voice bank, skipping");
            continue;
        };
        let mut mv_tl0 = mv.clone();
        match mv_tl0.alg {
            0..=3 => mv_tl0.ops[3].tl = 0,
            4 => {
                mv_tl0.ops[2].tl = 0;
                mv_tl0.ops[3].tl = 0;
            }
            5 | 6 => {
                mv_tl0.ops[1].tl = 0;
                mv_tl0.ops[2].tl = 0;
                mv_tl0.ops[3].tl = 0;
            }
            _ => {
                for op in &mut mv_tl0.ops {
                    op.tl = 0;
                }
            }
        }
        let fit_hold = if crate::fitter::has_slow_mod_swell(&mv_tl0) {
            3.20
        } else {
            0.90
        };
        let mut fv = fit_opna_voice(&mv_tl0, ref_note, fit_hold, 1.20, None);
        if stem == "disco1" && (vid == 21 || vid == 85) {
            let mut p = fv.patch_fitted;
            p.lfo = LfoParams {
                mode: 1 << 3,
                rate: 80,
                pitch_depth: 0,
                amp_depth: 0,
                cutoff_depth: 18,
            };
            p.filter_mode = 4; // Notch
            p.filter_cutoff = 60 * 256 + 26 * 256;
            p.filter_keytrack = 64;
            p.filter_reso = 16;
            p.eg[1] = EgParams {
                time: [70, 0, 44, 0, p.eg[0].time[4].max(32)],
                level: [127, 127, 0, 0, 0],
                ks: 0,
            };
            p.slots[1] = Slot { eg: 1, dest: 3, depth: 96 };
            p.eg[2] = EgParams {
                time: [70, 44, 0, 0, p.eg[0].time[4].max(32)],
                level: [0, 127, 127, 127, 127],
                ks: 0,
            };
            p.slots[2] = Slot { eg: 2, dest: 8, depth: 127 };
            fv.patch_fitted = p;
        }
        println!(
            "  @{vid:03} {:<8} (ALG{} ref=N{ref_note:02}) -> {} | {}B | LSD {:.2}dB",
            mv.name,
            mv.alg,
            fv.tier.label(),
            fv.total_pcm_bytes(),
            fv.lsd_fitted_db
        );
        opna_voices.insert(vid, mv);
        fitted_fm.insert(vid, fv);
    }

    // Build PatchSet (`<stem>_song.tscbank`)
    let mut patches: Vec<Option<StandalonePatch>> = vec![None; 64];
    let mut next_slot = 0usize;

    let mut push_patch = |mut sp: StandalonePatch| -> u8 {
        if let Some(ref mut sample) = sp.sample {
            // Apply requested non-destructive pack format (`--bits`, `--rate-div`, `--max-rate`)
            if fmt.pack_16bit != sample.is_16bit {
                sample.pack_16bit = Some(fmt.pack_16bit);
            }
            let mut target_rate = sample.source_rate;
            if fmt.rate_div > 1 {
                target_rate = (target_rate / fmt.rate_div).max(2_000);
            }
            if let Some(mr) = fmt.max_rate {
                // Compare against effective native playback rate at the sample's root note
                let native_rate = sample.source_rate;
                if native_rate > mr {
                    target_rate = target_rate.min(mr);
                }
            }
            if target_rate != sample.source_rate && sample.sample_count() > 64 {
                sample.pack_rate = Some(target_rate);
            }
        }
        let idx = next_slot;
        patches[idx] = Some(sp);
        next_slot += 1;
        idx as u8
    };

    let default_rev = PatchReverb {
        level: 48,
        time: 56,
        damp: 64,
        predly: 12,
    };

    let mut fm_patch_map: HashMap<usize, (u8, Option<u8>)> = HashMap::new();
    for &(vid, ref_note) in &song_voices {
        let Some(fv) = fitted_fm.get(&vid) else {
            continue;
        };
        let mut p0 = fv.patch_fitted;
        p0.send = 116; // -4.1 dB (TSC-16 send is log dB: 0.376 dB/step from 127 = 0 dB)
        let native_sr0 = (fv.sample_entry.rate as f64
            * 2.0f64.powf((ref_note as f64 - 69.0) / 12.0))
        .round()
        .max(1.0) as u32;
        let sample0 = StandaloneSample {
            name: format!("@{:03}_{}", vid, fv.name),
            pcm: fv.pcm_i8.iter().map(|&s| s as u8).collect(),
            is_16bit: (fv.sample_entry.flags & 0x04) != 0,
            loop_enabled: (fv.sample_entry.flags & 0x01) != 0,
            ping_pong: (fv.sample_entry.flags & 0x02) != 0,
            start: fv.sample_entry.start,
            loop_start: fv.sample_entry.loop_start,
            loop_end: fv.sample_entry.loop_end,
            source_rate: native_sr0,
            root_note: ref_note,
            fine_cents: 0,
            pack_16bit: None,
            pack_rate: None,
        };
        let p0_idx = push_patch(StandalonePatch {
            name: format!("@{:03} {}", vid, fv.name),
            sample: Some(sample0),
            builtin_sample: None,
            use_noise: false,
            params: patch_to_params(&p0),
            fm_mod: None,
            reverb: default_rev,
        });

        let p1_opt = if let Some((ref pcm1, entry1, mut p1, _, _)) = fv.voice2 {
            p1.send = 116;
            let native_sr1 = (entry1.rate as f64
                * 2.0f64.powf((ref_note as f64 - 69.0) / 12.0))
            .round()
            .max(1.0) as u32;
            let sample1 = StandaloneSample {
                name: format!("@{:03}_{}_v2", vid, fv.name),
                pcm: pcm1.iter().map(|&s| s as u8).collect(),
                is_16bit: (entry1.flags & 0x04) != 0,
                loop_enabled: (entry1.flags & 0x01) != 0,
                ping_pong: (entry1.flags & 0x02) != 0,
                start: entry1.start,
                loop_start: entry1.loop_start,
                loop_end: entry1.loop_end,
                source_rate: native_sr1,
                root_note: ref_note,
                fine_cents: 0,
                pack_16bit: None,
                pack_rate: None,
            };
            Some(push_patch(StandalonePatch {
                name: format!("@{:03} {} V2", vid, fv.name),
                sample: Some(sample1),
                builtin_sample: None,
                use_noise: false,
                params: patch_to_params(&p1),
                fm_mod: None,
                reverb: default_rev,
            }))
        } else {
            None
        };
        fm_patch_map.insert(vid, (p0_idx, p1_opt));
    }

    // ADPCM-B drum/SFX samples used in the song
    let mut adpcm_patch_map: HashMap<usize, u8> = HashMap::new();
    for &id in &adpcm_ids_set {
        if let Some(samp) = adpcm_bank.get(&id) {
            let pcm_u8: Vec<u8> = samp
                .pcm_i16
                .iter()
                .map(|&s| (s >> 8).clamp(-127, 127) as i8 as u8)
                .collect();
            let mut p = Patch::default();
            p.level = 18;
            p.send = 96; // -11.7 dB (subtle room on drums)
            for i in 0..4 {
                p.slots[i] = Slot { eg: 3, dest: 0, depth: 0 };
            }
            let sample = StandaloneSample {
                name: format!("ADPCM_{id:02}"),
                pcm: pcm_u8.clone(),
                is_16bit: false,
                loop_enabled: false,
                ping_pong: false,
                start: 0,
                loop_start: 0,
                loop_end: pcm_u8.len() as u32,
                // MUCOM88 PCMNMB table: o1 c (MIDI 24) = 16,144 Hz, o1 e (MIDI 28) = 20,296 Hz
                source_rate: 16_144,
                root_note: 24,
                fine_cents: 0,
                pack_16bit: None,
                pack_rate: None,
            };
            let idx = push_patch(StandalonePatch {
                name: format!("ADPCM @{id:02}"),
                sample: Some(sample),
                builtin_sample: None,
                use_noise: false,
                params: patch_to_params(&p),
                fm_mod: None,
                reverb: default_rev,
            });
            adpcm_patch_map.insert(id, idx);
        }
    }

    // SSG built-in Square 247 patches: one per unique MUCOM88 `E sv,ar,dr,sl,sr,rr` envelope,
    // properly calibrated for YM2608 SSG's 3.0103 dB/step volume table vs TSC-16 EG0's 0.7584 dB/unit.
    if ssg_env_order.is_empty() {
        ssg_env_order.push(default_ssg_env);
    }
    let mucom_ssg_env_to_eg = |env: [u8; 6]| -> EgParams {
        const DB_PER_SSG_ENV: f64 = 3.0103 / 16.0; // 0.18814 dB per 8-bit software-env unit
        const DB_PER_TSC_EG: f64 = (4096.0 / 127.0) * (6.0206 / 256.0); // 0.7584 dB per EG0 unit

        let env_to_tsc = |e: u8| -> i8 {
            if e == 0 {
                return 0;
            }
            let att_db = (255.0 - e as f64) * DB_PER_SSG_ENV;
            (127.0 - att_db / DB_PER_TSC_EG).round().clamp(0.0, 127.0) as i8
        };

        let [sv, ar, dr, sl, sr, rr] = env;

        // Attack: sv -> 255 at `ar` env units/tick
        let l0 = env_to_tsc(sv);
        let (l1, t1) = if sv == 255 {
            (127i8, 0u8)
        } else if ar == 0 {
            (l0, 0u8)
        } else {
            let ticks = ((255 - sv) as f64 / ar as f64).max(1.0);
            (127i8, crate::fitter::sec_to_eg_time(ticks * sec_per_tick))
        };

        // Decay1: l1 -> sl at `dr` env units/tick (keep >=1 tick attack accent when sl < 255)
        let (l2, t2) = if sl >= 255 || dr == 0 {
            (l1, 0u8)
        } else {
            let target = env_to_tsc(sl).min(l1);
            let ticks = ((255 - sl) as f64 / dr as f64).max(1.0);
            (target, crate::fitter::sec_to_eg_time(ticks * sec_per_tick))
        };

        // Decay2 (Sustain slope): l2 -> 0 at `sr` env units/tick, matching exact SSG dB/sec slope
        let (l3, t3) = if sr == 0 || l2 == 0 {
            (l2, 0u8)
        } else {
            let db_span = l2 as f64 * DB_PER_TSC_EG;
            let ticks = db_span / (sr as f64 * DB_PER_SSG_ENV);
            (0i8, crate::fitter::sec_to_eg_time(ticks * sec_per_tick))
        };

        // Release: current -> 0 at `rr` env units/tick, matching exact SSG dB/sec slope
        let t4 = if rr == 0 {
            127u8
        } else if rr >= 255 {
            crate::fitter::sec_to_eg_time(0.005)
        } else {
            let ref_l = if l2 > 0 { l2 } else { l1.max(68) };
            let db_span = ref_l as f64 * DB_PER_TSC_EG;
            let ticks = db_span / (rr as f64 * DB_PER_SSG_ENV);
            crate::fitter::sec_to_eg_time(ticks * sec_per_tick)
        };

        EgParams {
            time: [0, t1, t2, t3, t4],
            level: [l0, l1, l2, l3, 0],
            ks: 0,
        }
    };
    let fmt_u8_short = |x: u8| -> String {
        if x == 255 { "FF".to_string() } else { format!("{x}") }
    };
    let mut ssg_patch_map: HashMap<[u8; 6], u8> = HashMap::new();
    for &env in &ssg_env_order {
        let mut p = Patch::default();
        p.level = 18; // Calibrated to PC-8801 OPNA SSG:FM ratio (-2.25 dB vs FM TL=0 level=15)
        p.send = 104; // -8.6 dB
        p.eg[0] = mucom_ssg_env_to_eg(env);
        p.slots[0] = Slot { eg: 0, dest: 1, depth: 127 };
        for i in 1..4 {
            p.slots[i] = Slot { eg: 3, dest: 0, depth: 0 };
        }
        let mut name = format!(
            "SSG {}/{}/{}",
            fmt_u8_short(env[3]),
            fmt_u8_short(env[4]),
            fmt_u8_short(env[5])
        );
        name.truncate(12);
        println!(
            "  SSG E{},{},{},{},{},{} -> '{}' EG0 time={:?} level={:?}",
            env[0], env[1], env[2], env[3], env[4], env[5], name, p.eg[0].time, p.eg[0].level
        );
        let idx = push_patch(StandalonePatch {
            name,
            sample: None,
            builtin_sample: Some(247),
            use_noise: false,
            params: patch_to_params(&p),
            fm_mod: None,
            reverb: default_rev,
        });
        ssg_patch_map.insert(env, idx);
    }
    let default_ssg_patch = ssg_patch_map[&ssg_env_order[0]];

    // 2 Rhythm built-in Noise 255 patches
    let hh_patch = {
        let mut p = Patch::default();
        p.level = 12;
        p.send = 96;
        p.filter_mode = 3; // HP
        p.filter_cutoff = 112 * 256;
        p.filter_reso = 24;
        p.eg[0] = EgParams {
            time: [0, 0, 24, 34, 20],
            level: [127, 127, 60, 0, 0],
            ks: 0,
        };
        p.slots[0] = Slot { eg: 0, dest: 1, depth: 127 };
        for i in 1..4 {
            p.slots[i] = Slot { eg: 3, dest: 0, depth: 0 };
        }
        push_patch(StandalonePatch {
            name: "Rhythm HiHat".to_string(),
            sample: None,
            builtin_sample: None,
            use_noise: true,
            params: patch_to_params(&p),
            fm_mod: None,
            reverb: default_rev,
        })
    };
    let rim_patch = {
        let mut p = Patch::default();
        p.level = 10;
        p.send = 96;
        p.filter_mode = 2; // BP
        p.filter_cutoff = 92 * 256;
        p.filter_reso = 40;
        p.eg[0] = EgParams {
            time: [0, 0, 22, 32, 20],
            level: [127, 127, 50, 0, 0],
            ks: 0,
        };
        p.slots[0] = Slot { eg: 0, dest: 1, depth: 127 };
        for i in 1..4 {
            p.slots[i] = Slot { eg: 3, dest: 0, depth: 0 };
        }
        push_patch(StandalonePatch {
            name: "Rhythm Rim".to_string(),
            sample: None,
            builtin_sample: None,
            use_noise: true,
            params: patch_to_params(&p),
            fm_mod: None,
            reverb: default_rev,
        })
    };

    // Configure all 16 MIDI channels (1 voice each = 16 voices total)
    let mut midi_channels = [MidiChannelConfig::default(); 16];
    let default_fm_p = song_voices
        .first()
        .and_then(|(vid, _)| fm_patch_map.get(vid))
        .map(|&(p0, _)| p0)
        .unwrap_or(0);
    let default_adpcm_p = adpcm_ids_set
        .first()
        .and_then(|id| adpcm_patch_map.get(id))
        .copied()
        .unwrap_or(0);
    for ch in 0..16 {
        let prog = match ch {
            0..=5 => default_fm_p,
            6..=8 => default_ssg_patch,
            9 => default_adpcm_p,
            10 => hh_patch,
            11 => rim_patch,
            _ => default_fm_p,
        };
        midi_channels[ch] = MidiChannelConfig {
            enabled: true,
            fm_2op: false,
            polyphony: 1,
            program: prog,
        };
    }

    // Raise overall bank loudness (+7.5 dB + master_vol 127) to match spc2tsc while preserving
    // relative FM / SSG / ADPCM / Rhythm mix balance.
    for p in patches.iter_mut().flatten() {
        p.params.level = p.params.level.saturating_sub(10);
    }

    let bank = PatchSet {
        patches,
        master_vol: 127,
        rev_level: 48,
        rev_time: 56,
        rev_damp: 64,
        rev_predly: 12,
        midi_channels,
    };
    let packed = bank.pack();
    let bank_path = out_dir.join(format!("{out_stem}_song.tscbank"));
    std::fs::write(&bank_path, serde_json::to_string_pretty(&bank).unwrap())
        .expect("write tscbank");

    // Build SMF (`tpqn = 32` so 1 MUCOM88 tick = 1 MIDI tick!)
    let mut events: Vec<(u32, Vec<u8>)> = Vec::new();
    let mut emit = |tick: u32, bytes: &[u8]| {
        events.push((tick, bytes.to_vec()));
    };

    // Tempo meta-event (us per quarter note = sec_per_tick * 32 * 1e6)
    let us_per_q = (sec_per_tick * 32.0 * 1_000_000.0).round().clamp(1.0, 16_777_215.0) as u32;
    emit(
        0,
        &[
            0xFF,
            0x51,
            0x03,
            ((us_per_q >> 16) & 0xFF) as u8,
            ((us_per_q >> 8) & 0xFF) as u8,
            (us_per_q & 0xFF) as u8,
        ],
    );

    // Set pitch bend sensitivity to +-4 semitones (RPN 0,0 -> CC6 = 4) on all 16 channels
    for ch in 0..16u8 {
        emit(0, &[0xB0 | ch, 101, 0]);
        emit(0, &[0xB0 | ch, 100, 0]);
        emit(0, &[0xB0 | ch, 6, 4]);
        emit(0, &[0xB0 | ch, 38, 0]);
        emit(0, &[0xB0 | ch, 101, 127]);
        emit(0, &[0xB0 | ch, 100, 127]);
        emit(0, &[0xB0 | ch, 91, 127]); // Full channel send (patch.send sets per-instrument amount)
    }

    let bend_to_pb = |bend_q8: i16| -> [u8; 2] {
        // +-4 semitones = +-1024 pitch units -> 0..16383
        let norm = (bend_q8 as f64 / 1024.0).clamp(-1.0, 1.0);
        let raw14 = ((norm + 1.0) * 8192.0).round().clamp(0.0, 16383.0) as u16;
        [(raw14 & 0x7F) as u8, ((raw14 >> 7) & 0x7F) as u8]
    };

    let mut cur_note: [Option<u8>; 16] = [None; 16];
    let mut fm_vid = [104usize; 6];
    let mut fm_vol = [12usize; 6];
    let mut fm_pan = [64u8; 6];
    let mut fm_dt = [0i32; 6];
    let mut fm_base_bend = [0i16; 6];
    let mut fm_partner_base_bend = [0i16; 6];
    let mut fm_partner: [Option<usize>; 6] = [None; 6];
    let mut partner_owner: [Option<usize>; 4] = [None; 4];

    #[derive(Clone, Copy, Default)]
    struct SoftLfoState {
        enabled: bool,
        delay: u32,
        speed: u32,
        delta: i32,
        count: u32,
        delay_rem: u32,
        speed_rem: u32,
        count_rem: u32,
        cur_delta: i32,
        offset_fnum: i32,
    }
    impl SoftLfoState {
        fn reset_phase(&mut self) {
            self.delay_rem = self.delay;
            self.speed_rem = 1;
            // MUCOM88 M-command: `count` is the peak-to-peak half-cycle; initial ramp from center is `count / 2`.
            self.count_rem = (self.count / 2).max(1);
            self.cur_delta = self.delta;
            self.offset_fnum = 0;
        }
    }
    let mut fm_lfo = [SoftLfoState::default(); 6];

    let mut ssg_vol = [10usize; 3];
    let mut ssg_dt = [0i32; 3];
    let mut ssg_env = [default_ssg_env; 3];
    let mut adpcm_id = 1usize;
    let mut adpcm_vol = 46i32;
    let mut adpcm_pan = 64u8;

    for (t, acts) in timeline.iter().enumerate() {
        let tick = t as u32;
        for act in acts {
            match *act {
                TimedAction::FmVoice { ch, voice_id } => {
                    if let Some(pv) = fm_partner[ch].take() {
                        if let Some(n) = cur_note[pv].take() {
                            emit(tick, &[0x80 | (pv as u8), n, 0]);
                        }
                        partner_owner[pv - 12] = None;
                    }
                    fm_vid[ch] = voice_id;
                }
                TimedAction::FmVol { ch, vol } => {
                    fm_vol[ch] = vol;
                    let tv = (127i32 - (FM_VOL_TL[vol] as i32) * 2).clamp(0, 127) as u8;
                    emit(tick, &[0xB0 | (ch as u8), 7, tv]);
                    if let Some(pv) = fm_partner[ch] {
                        emit(tick, &[0xB0 | (pv as u8), 7, tv]);
                    }
                }
                TimedAction::FmPan { ch, pan } => {
                    let cc10: u8 = match pan {
                        1 => 127, // Hard R (+63, OPNA pan=1)
                        2 => 0,   // Hard L (-64, OPNA pan=2)
                        _ => 64,  // C (0)
                    };
                    fm_pan[ch] = cc10;
                    emit(tick, &[0xB0 | (ch as u8), 10, cc10]);
                    if let Some(pv) = fm_partner[ch] {
                        emit(tick, &[0xB0 | (pv as u8), 10, cc10]);
                    }
                }
                TimedAction::FmDetune { ch, detune } => fm_dt[ch] = detune,
                TimedAction::FmSoftLfo {
                    ch,
                    delay,
                    speed,
                    delta,
                    count,
                } => {
                    fm_lfo[ch].enabled = true;
                    fm_lfo[ch].delay = delay;
                    fm_lfo[ch].speed = speed.max(1);
                    fm_lfo[ch].delta = delta;
                    fm_lfo[ch].count = count.max(1);
                    fm_lfo[ch].reset_phase();
                }
                TimedAction::FmSoftLfoEnable { ch, enable } => {
                    fm_lfo[ch].enabled = enable;
                    if !enable {
                        fm_lfo[ch].offset_fnum = 0;
                    } else {
                        fm_lfo[ch].reset_phase();
                    }
                }
                TimedAction::FmKeyOn { ch, midi, tied } => {
                    let vid = fm_vid[ch];
                    let Some(&(p0, p1_opt)) = fm_patch_map.get(&vid) else {
                        continue;
                    };
                    let tv = (127i32 - (FM_VOL_TL[fm_vol[ch]] as i32) * 2).clamp(0, 127) as u8;
                    let dt_bend = (fm_dt[ch] * 2).clamp(-1024, 1024) as i16;

                    if tied && cur_note[ch] == Some(midi) {
                        continue;
                    }
                    fm_lfo[ch].reset_phase();
                    if let Some(old) = cur_note[ch].take() {
                        emit(tick, &[0x80 | (ch as u8), old, 0]);
                    }

                    if let Some(p1) = p1_opt {
                        let pv_opt = fm_partner[ch].or_else(|| {
                            for slot in 0..4 {
                                if partner_owner[slot].is_none() {
                                    partner_owner[slot] = Some(ch);
                                    fm_partner[ch] = Some(12 + slot);
                                    return Some(12 + slot);
                                }
                            }
                            None
                        });
                        let mv = &opna_voices[&vid];
                        let b0 = stack_detune_bend_units(mv, 0, midi).saturating_add(dt_bend);
                        let b1 = stack_detune_bend_units(mv, 1, midi).saturating_add(dt_bend);

                        emit(tick, &[0xC0 | (ch as u8), p0]);
                        emit(tick, &[0xB0 | (ch as u8), 10, fm_pan[ch]]);
                        if let Some(pv) = pv_opt {
                            if let Some(old) = cur_note[pv].take() {
                                emit(tick, &[0x80 | (pv as u8), old, 0]);
                            }
                            fm_base_bend[ch] = b0;
                            fm_partner_base_bend[ch] = b1;
                            let pb0 = bend_to_pb(b0);
                            emit(tick, &[0xB0 | (ch as u8), 7, tv]);
                            emit(tick, &[0xE0 | (ch as u8), pb0[0], pb0[1]]);
                            emit(tick, &[0x90 | (ch as u8), midi, 127]);
                            cur_note[ch] = Some(midi);

                            let pb1 = bend_to_pb(b1);
                            emit(tick, &[0xC0 | (pv as u8), p1]);
                            emit(tick, &[0xB0 | (pv as u8), 7, tv]);
                            emit(tick, &[0xB0 | (pv as u8), 10, fm_pan[ch]]);
                            emit(tick, &[0xE0 | (pv as u8), pb1[0], pb1[1]]);
                            emit(tick, &[0x90 | (pv as u8), midi, 127]);
                            cur_note[pv] = Some(midi);
                        } else {
                            fm_base_bend[ch] = dt_bend;
                            let pb = bend_to_pb(dt_bend);
                            emit(tick, &[0xB0 | (ch as u8), 7, tv.saturating_add(12).min(127)]);
                            emit(tick, &[0xE0 | (ch as u8), pb[0], pb[1]]);
                            emit(tick, &[0x90 | (ch as u8), midi, 127]);
                            cur_note[ch] = Some(midi);
                        }
                    } else {
                        fm_base_bend[ch] = dt_bend;
                        let pb = bend_to_pb(dt_bend);
                        emit(tick, &[0xC0 | (ch as u8), p0]);
                        emit(tick, &[0xB0 | (ch as u8), 7, tv]);
                        emit(tick, &[0xB0 | (ch as u8), 10, fm_pan[ch]]);
                        emit(tick, &[0xE0 | (ch as u8), pb[0], pb[1]]);
                        emit(tick, &[0x90 | (ch as u8), midi, 127]);
                        cur_note[ch] = Some(midi);
                    }
                }
                TimedAction::FmKeyOff { ch } => {
                    if let Some(old) = cur_note[ch].take() {
                        emit(tick, &[0x80 | (ch as u8), old, 0]);
                    }
                    if let Some(pv) = fm_partner[ch].take() {
                        if let Some(old) = cur_note[pv].take() {
                            emit(tick, &[0x80 | (pv as u8), old, 0]);
                        }
                        partner_owner[pv - 12] = None;
                    }
                }
                TimedAction::SsgVol { ch, vol } => {
                    ssg_vol[ch] = vol;
                    let v = 6 + ch;
                    // Authentic YM2149/YM2608 4-bit SSG volume: indexes (v<<1)|1 in 1.5 dB table
                    // -> 3.01 dB/step = 8 TSC-16 reg_volume units/step (0.376 dB/unit); v=0 is silent.
                    let tv = if vol == 0 {
                        0
                    } else {
                        (127i32 - ((15 - vol) as i32) * 8).clamp(1, 127) as u8
                    };
                    emit(tick, &[0xB0 | (v as u8), 7, tv]);
                }
                TimedAction::SsgDetune { ch, detune } => ssg_dt[ch] = detune,
                TimedAction::SsgEnv { ch, env } => ssg_env[ch] = env,
                TimedAction::SsgKeyOn { ch, midi, tied } => {
                    let v = 6 + ch;
                    if tied && cur_note[v] == Some(midi) {
                        continue;
                    }
                    if let Some(old) = cur_note[v].take() {
                        emit(tick, &[0x80 | (v as u8), old, 0]);
                    }
                    let p = ssg_patch_map
                        .get(&ssg_env[ch])
                        .copied()
                        .unwrap_or(default_ssg_patch);
                    let tv = if ssg_vol[ch] == 0 {
                        0
                    } else {
                        (127i32 - ((15 - ssg_vol[ch]) as i32) * 8).clamp(1, 127) as u8
                    };
                    let pb = bend_to_pb((ssg_dt[ch] * 2).clamp(-1024, 1024) as i16);
                    emit(tick, &[0xC0 | (v as u8), p]);
                    emit(tick, &[0xB0 | (v as u8), 7, tv]);
                    emit(tick, &[0xE0 | (v as u8), pb[0], pb[1]]);
                    emit(tick, &[0x90 | (v as u8), midi, 127]);
                    cur_note[v] = Some(midi);
                }
                TimedAction::SsgKeyOff { ch } => {
                    let v = 6 + ch;
                    if let Some(old) = cur_note[v].take() {
                        emit(tick, &[0x80 | (v as u8), old, 0]);
                    }
                }
                TimedAction::RhythmHit { mask } => {
                    if (mask & 0x0C) != 0 {
                        if let Some(old) = cur_note[10].take() {
                            emit(tick, &[0x8A, old, 0]);
                        }
                        let tv = if (mask & 0x04) != 0 { 115 } else { 88 };
                        emit(tick, &[0xCA, hh_patch]);
                        emit(tick, &[0xBA, 7, tv]);
                        emit(tick, &[0xBA, 10, 84]);
                        emit(tick, &[0x9A, 69, 127]);
                        cur_note[10] = Some(69);
                    }
                    if (mask & 0x22) != 0 {
                        if let Some(old) = cur_note[11].take() {
                            emit(tick, &[0x8B, old, 0]);
                        }
                        emit(tick, &[0xCB, rim_patch]);
                        emit(tick, &[0xBB, 7, 100]);
                        emit(tick, &[0xBB, 10, 44]);
                        emit(tick, &[0x9B, 69, 127]);
                        cur_note[11] = Some(69);
                    }
                }
                TimedAction::AdpcmVoice { id } => adpcm_id = id,
                TimedAction::AdpcmVol { vol } => adpcm_vol = vol,
                TimedAction::AdpcmPan { pan } => {
                    adpcm_pan = match pan {
                        1 => 127, // Hard R (+63, OPNA pan=1)
                        2 => 0,   // Hard L (-64, OPNA pan=2)
                        _ => 64,  // C (0)
                    };
                }
                TimedAction::AdpcmKeyOn { midi } => {
                    if let Some(&p_idx) = adpcm_patch_map.get(&adpcm_id) {
                        if let Some(old) = cur_note[9].take() {
                            emit(tick, &[0x89, old, 0]);
                        }
                        let tv = ((adpcm_vol.clamp(0, 64) * 127) / 48).clamp(0, 127) as u8;
                        emit(tick, &[0xC9, p_idx]);
                        emit(tick, &[0xB9, 7, tv]);
                        emit(tick, &[0xB9, 10, adpcm_pan]);
                        emit(tick, &[0x99, midi, 127]);
                        cur_note[9] = Some(midi);
                    }
                }
            }
        }

        // Step MUCOM88 M-command software LFO / pitch bend on active FM channels
        for ch in 0..6 {
            let Some(midi) = cur_note[ch] else {
                continue;
            };
            let lfo = &mut fm_lfo[ch];
            if !lfo.enabled || lfo.delta == 0 {
                continue;
            }
            if lfo.delay_rem > 0 {
                lfo.delay_rem -= 1;
                continue;
            }
            lfo.speed_rem = lfo.speed_rem.saturating_sub(1);
            if lfo.speed_rem == 0 {
                lfo.speed_rem = lfo.speed.max(1);
                lfo.offset_fnum = lfo.offset_fnum.saturating_add(lfo.cur_delta);
                lfo.count_rem = lfo.count_rem.saturating_sub(1);
                if lfo.count_rem == 0 {
                    lfo.cur_delta = -lfo.cur_delta;
                    lfo.count_rem = lfo.count.max(1);
                }
                let fnum = 618.0 * 2.0f64.powf((midi % 12) as f64 / 12.0);
                let ratio = ((fnum + lfo.offset_fnum as f64).max(64.0)) / fnum;
                let lfo_bend_q8 = (12.0 * ratio.log2() * 256.0).round().clamp(-1024.0, 1024.0) as i16;
                let pb0 = bend_to_pb(fm_base_bend[ch].saturating_add(lfo_bend_q8));
                emit(tick, &[0xE0 | (ch as u8), pb0[0], pb0[1]]);
                if let Some(pv) = fm_partner[ch] {
                    if cur_note[pv].is_some() {
                        let pb1 = bend_to_pb(fm_partner_base_bend[ch].saturating_add(lfo_bend_q8));
                        emit(tick, &[0xE0 | (pv as u8), pb1[0], pb1[1]]);
                    }
                }
            }
        }
    }

    // Release any trailing held notes right on the exact song-end bar boundary for seamless looping
    let end_tick = total_ticks as u32;
    for ch in 0..16 {
        if let Some(n) = cur_note[ch].take() {
            emit(end_tick, &[0x80 | (ch as u8), n, 0]);
        }
    }

    // Find MUCOM88 `L` loop point (defaults to tick 0 after initial setup CCs)
    let mut loop_tick: Option<u32> = None;
    for ch_events in song.channels.values() {
        let mut t = 0u32;
        for ev in ch_events {
            match ev {
                MmlEvent::LoopPoint => {
                    loop_tick = Some(match loop_tick {
                        Some(prev) => prev.min(t),
                        None => t,
                    });
                    break;
                }
                MmlEvent::Note { ticks, .. } | MmlEvent::Rest { ticks } => t += *ticks,
                _ => {}
            }
        }
    }
    let loop_a_tick = loop_tick.unwrap_or(0).min(end_tick);
    if end_tick > loop_a_tick {
        // Insert Falcom-style "A" loop start marker right after tick-0 setup (or at loop_a_tick)
        let insert_idx = if loop_a_tick == 0 {
            events
                .iter()
                .position(|(t, b)| *t > 0 || matches!(b.first(), Some(&s) if (s & 0xF0) == 0x90 || (s & 0xF0) == 0xC0))
                .unwrap_or(events.len())
        } else {
            events
                .iter()
                .position(|(t, _)| *t >= loop_a_tick)
                .unwrap_or(events.len())
        };
        events.insert(insert_idx, (loop_a_tick, vec![0xFF, 0x06, 0x01, b'A']));
        events.push((end_tick, vec![0xFF, 0x06, 0x01, b'B']));
    }

    // Assemble SMF Format 0 or Format 1
    let smf_format = if fmt.smf_format == 1 { 1u16 } else { 0u16 };
    let encode_track = |evs: &[(u32, &[u8])], track_name: Option<&str>| -> Vec<u8> {
        let mut body = Vec::new();
        if let Some(name) = track_name {
            let nb = name.as_bytes();
            push_vlq(&mut body, 0);
            body.extend_from_slice(&[0xFF, 0x03]);
            push_vlq(&mut body, nb.len() as u32);
            body.extend_from_slice(nb);
        }
        let mut last_tick = 0u32;
        for &(tick, bytes) in evs {
            let delta = tick.saturating_sub(last_tick);
            last_tick = tick.max(last_tick);
            push_vlq(&mut body, delta);
            body.extend_from_slice(bytes);
        }
        push_vlq(&mut body, end_tick.saturating_sub(last_tick));
        body.extend_from_slice(&[0xFF, 0x2F, 0x00]);
        body
    };

    let tracks: Vec<Vec<u8>> = if smf_format == 0 {
        let refs: Vec<(u32, &[u8])> = events.iter().map(|(t, b)| (*t, b.as_slice())).collect();
        vec![encode_track(&refs, Some(out_stem))]
    } else {
        let mut meta_evs: Vec<(u32, &[u8])> = Vec::new();
        let mut ch_evs: [Vec<(u32, &[u8])>; 16] = std::array::from_fn(|_| Vec::new());
        for (t, b) in &events {
            if let Some(&st) = b.first() {
                if st >= 0x80 && st < 0xF0 {
                    ch_evs[(st & 0x0F) as usize].push((*t, b.as_slice()));
                } else {
                    meta_evs.push((*t, b.as_slice()));
                }
            }
        }
        let mut out_tracks = Vec::new();
        out_tracks.push(encode_track(&meta_evs, Some(out_stem)));
        let ch_names = [
            "FM 1", "FM 2", "FM 3", "FM 4", "FM 5", "FM 6",
            "SSG 1", "SSG 2", "SSG 3", "ADPCM", "Rhythm HH", "Rhythm Rim",
            "FM Pair 1", "FM Pair 2", "FM Pair 3", "FM Pair 4",
        ];
        for (ch, evs) in ch_evs.iter().enumerate() {
            if evs.iter().any(|(_, b)| matches!(b.first(), Some(&s) if (s & 0xF0) == 0x90)) {
                out_tracks.push(encode_track(evs, Some(ch_names[ch])));
            }
        }
        out_tracks
    };

    let mut smf = Vec::new();
    smf.extend_from_slice(b"MThd");
    smf.extend_from_slice(&6u32.to_be_bytes());
    smf.extend_from_slice(&smf_format.to_be_bytes());
    smf.extend_from_slice(&(tracks.len() as u16).to_be_bytes());
    smf.extend_from_slice(&32u16.to_be_bytes()); // 32 ticks per quarter note
    for trk in &tracks {
        smf.extend_from_slice(b"MTrk");
        smf.extend_from_slice(&(trk.len() as u32).to_be_bytes());
        smf.extend_from_slice(trk);
    }

    let mid_path = out_dir.join(format!("{out_stem}.mid"));
    std::fs::write(&mid_path, &smf).expect("write midi");

    println!("Exported SMF + Bank:");
    println!("  MIDI : {} ({} bytes)", mid_path.display(), smf.len());
    println!("  BANK : {}", bank_path.display());
    println!(
        "  SRAM : {} B ({:.2} KiB / 256 KiB = {:.1}%, {} samples, {}-bit, rate_div={}, max_rate={:?})",
        packed.pcm.len(),
        packed.pcm.len() as f64 / 1024.0,
        (packed.pcm.len() as f64 / 262_144.0) * 100.0,
        packed.samples.len(),
        if fmt.pack_16bit { 16 } else { 8 },
        fmt.rate_div,
        fmt.max_rate,
    );
}
