use tsc_synth::registers::{BLOCK_SIZE, EgParams, LfoParams, Patch, SampleEntry, Slot, reg};
use tsc_synth::tables::{EGT, LFOINC};
use tsc_synth::SoundChip;

use crate::analysis::{
    HarmonicAnalysis, SR, SpectralRef, analyze_pitch_sync, estimate_bandwidth_hz,
};
use crate::opna_voice::{
    MucomVoice, render_opna_voice, render_opna_voice_opts, split_alg4_stack,
    stack_detune_bend_units,
};

/// Sample tier / strategy used to approximate an OPNA FM voice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleTier {
    /// Single-cycle (or 2-cycle for ML=0) 8-bit loop (~128–256 bytes).
    Tier1SingleCycle,
    /// Two-stage optimized minimal attack + minimal sustain loop + post-loop Filter EG.
    Tier2RichAttackLoop,
    /// Pattern B2: Raw attack + envelope-frozen exact-beat seamless loop + EG.
    Tier2FrozenBeatLoop,
    /// Pattern B1: Short attack + tiny loop + TSC-16 Sine LFO AM for slow sustain swell.
    Tier2LfoSwell,
    /// Pattern A: ALG=4 split into 2 tiny detuned voices (with 1-voice fallback).
    Tier2DualVoice,
    /// Short 8-bit one-shot for fast percussive / metallic sounds.
    Tier3OneShot,
}

impl SampleTier {
    pub fn label(self) -> &'static str {
        match self {
            Self::Tier1SingleCycle => "T1:1cyc",
            Self::Tier2RichAttackLoop => "T2:atk+loop",
            Self::Tier2FrozenBeatLoop => "T2:frz+loop",
            Self::Tier2LfoSwell => "T2:atk+LFO",
            Self::Tier2DualVoice => "T2:2v-detun",
            Self::Tier3OneShot => "T3:oneshot",
        }
    }
}

/// Fitted TSC-16 sample(s) + patch(es) + evaluation metrics.
#[derive(Debug, Clone)]
pub struct FittedVoice {
    pub voice_id: usize,
    pub name: String,
    pub tier: SampleTier,
    pub sample_rate_hz: u32,
    pub atk_ms: f64,
    pub loop_ms: f64,
    pub pcm_i8: Vec<i8>,
    pub sample_entry: SampleEntry,
    pub patch_fitted: Patch,
    /// Optional second voice for Pattern A (`ALG=4` 2-voice detune layering).
    pub voice2: Option<(Vec<i8>, SampleEntry, Patch, i16, i16)>,
    pub lsd_fallback_db: Option<f64>,
    pub lsd_no_filter_db: f64,
    pub lsd_fitted_db: f64,
    pub opna_audio: Vec<f32>,
    pub tsc_fallback_audio: Option<Vec<f32>>,
    pub tsc_fitted_audio: Vec<f32>,
}

impl FittedVoice {
    pub fn total_pcm_bytes(&self) -> usize {
        self.pcm_i8.len() + self.voice2.as_ref().map(|v| v.0.len()).unwrap_or(0)
    }
}

/// Map a duration in seconds to the nearest TSC-16 EG time code (0..=127).
pub fn sec_to_eg_time(sec: f64) -> u8 {
    if sec <= 0.0004 {
        return 0;
    }
    let target_blocks = (sec * 1500.0).round() as u32;
    let mut best_c = 1u8;
    let mut best_err = u32::MAX;
    for c in 1..=127u8 {
        let err = EGT[c as usize].abs_diff(target_blocks);
        if err < best_err {
            best_err = err;
            best_c = c;
        }
    }
    best_c
}

/// Render a single note on `tsc_synth::SoundChip` with an 8-bit PCM sample and patch.
pub fn render_tsc_voice(
    pcm_i8: &[i8],
    entry: SampleEntry,
    patch: Patch,
    midi_note: u8,
    hold_sec: f64,
    release_sec: f64,
) -> Vec<f32> {
    let mut chip = SoundChip::new();

    chip.write_reg(reg::DATA_TGT, 0);
    chip.write_reg(reg::DATA_ADDR_0, 0);
    chip.write_reg(reg::DATA_ADDR_1, 0);
    chip.write_reg(reg::DATA_ADDR_2, 0);
    for &b in pcm_i8 {
        chip.write_reg(reg::DATA, b as u8);
    }

    chip.write_reg(reg::DATA_TGT, 1);
    chip.write_reg(reg::DATA_ADDR_0, 0);
    chip.write_reg(reg::DATA_ADDR_1, 0);
    chip.write_reg(reg::DATA_ADDR_2, 0);
    for b in entry.to_bytes() {
        chip.write_reg(reg::DATA, b);
    }

    chip.write_reg(reg::DATA_TGT, 2);
    chip.write_reg(reg::DATA_ADDR_0, 0);
    chip.write_reg(reg::DATA_ADDR_1, 0);
    chip.write_reg(reg::DATA_ADDR_2, 0);
    for b in patch.to_bytes() {
        chip.write_reg(reg::DATA, b);
    }

    chip.write_reg(reg::MASTER_VOL, 127);
    chip.write_reg(reg::REV_LEVEL, 0);

    let vbase = reg::VOICE_BASE;
    chip.write_reg(vbase + reg::voice::PATCH, 0);
    chip.write_reg(vbase + reg::voice::VOLUME, 127);
    chip.write_reg(vbase + reg::voice::PAN, 0);
    chip.write_reg(vbase + reg::voice::SEND, 0);
    let pitch: u16 = (midi_note as u16) << 8;
    chip.write_reg(vbase + reg::voice::PITCH_LO, (pitch & 0xFF) as u8);
    chip.write_reg(vbase + reg::voice::PITCH_HI, (pitch >> 8) as u8);
    chip.write_reg(vbase + reg::voice::KEY, 0x80);

    let hold_blocks = ((hold_sec * SR) / BLOCK_SIZE as f64).round() as usize;
    let total_blocks = (((hold_sec + release_sec) * SR) / BLOCK_SIZE as f64).round() as usize;
    let mut out = Vec::with_capacity(total_blocks * BLOCK_SIZE);

    for blk in 0..total_blocks {
        if blk == hold_blocks {
            chip.write_reg(vbase + reg::voice::KEY, 0x00);
        }
        let bo = chip.render_block();
        for i in 0..BLOCK_SIZE {
            out.push(bo.m[i] as f32 / 32768.0);
        }
    }
    out
}

/// Render 2 detuned voices simultaneously on `tsc_synth::SoundChip` (for Pattern A `ALG=4`).
#[allow(clippy::too_many_arguments)]
pub fn render_tsc_dual_voice(
    pcm0: &[i8],
    entry0: SampleEntry,
    patch0: Patch,
    bend0: i16,
    pcm1: &[i8],
    mut entry1: SampleEntry,
    mut patch1: Patch,
    bend1: i16,
    midi_note: u8,
    hold_sec: f64,
    release_sec: f64,
) -> Vec<f32> {
    let mut chip = SoundChip::new();

    // Upload PCM0 at offset 0, PCM1 right after (even-aligned)
    let off1 = ((pcm0.len() + 1) & !1) as u32;
    chip.write_reg(reg::DATA_TGT, 0);
    chip.write_reg(reg::DATA_ADDR_0, 0);
    chip.write_reg(reg::DATA_ADDR_1, 0);
    chip.write_reg(reg::DATA_ADDR_2, 0);
    for &b in pcm0 {
        chip.write_reg(reg::DATA, b as u8);
    }
    if (pcm0.len() & 1) != 0 {
        chip.write_reg(reg::DATA, 0);
    }
    for &b in pcm1 {
        chip.write_reg(reg::DATA, b as u8);
    }

    // Offset entry1 pointers by off1
    entry1.start += off1;
    entry1.loop_start += off1;
    entry1.loop_end += off1;
    patch1.sample = 1;

    // Upload SampleEntry 0 & 1
    chip.write_reg(reg::DATA_TGT, 1);
    chip.write_reg(reg::DATA_ADDR_0, 0);
    chip.write_reg(reg::DATA_ADDR_1, 0);
    chip.write_reg(reg::DATA_ADDR_2, 0);
    for b in entry0.to_bytes() {
        chip.write_reg(reg::DATA, b);
    }
    for b in entry1.to_bytes() {
        chip.write_reg(reg::DATA, b);
    }

    // Upload Patch 0 & 1
    chip.write_reg(reg::DATA_TGT, 2);
    chip.write_reg(reg::DATA_ADDR_0, 0);
    chip.write_reg(reg::DATA_ADDR_1, 0);
    chip.write_reg(reg::DATA_ADDR_2, 0);
    for b in patch0.to_bytes() {
        chip.write_reg(reg::DATA, b);
    }
    for b in patch1.to_bytes() {
        chip.write_reg(reg::DATA, b);
    }

    chip.write_reg(reg::MASTER_VOL, 127);
    chip.write_reg(reg::REV_LEVEL, 0);

    let pitch: u16 = (midi_note as u16) << 8;
    for (vi, (p_idx, bend)) in [(0u8, bend0), (1u8, bend1)].iter().enumerate() {
        let vbase = reg::VOICE_BASE + (vi as u16) * reg::VOICE_STRIDE;
        chip.write_reg(vbase + reg::voice::PATCH, *p_idx);
        chip.write_reg(vbase + reg::voice::VOLUME, 127);
        chip.write_reg(vbase + reg::voice::PAN, 0);
        chip.write_reg(vbase + reg::voice::SEND, 0);
        chip.write_reg(vbase + reg::voice::PITCH_LO, (pitch & 0xFF) as u8);
        chip.write_reg(vbase + reg::voice::PITCH_HI, (pitch >> 8) as u8);
        let bb = bend.to_le_bytes();
        chip.write_reg(vbase + reg::voice::BEND_LO, bb[0]);
        chip.write_reg(vbase + reg::voice::BEND_HI, bb[1]);
        chip.write_reg(vbase + reg::voice::KEY, 0x80);
    }

    let hold_blocks = ((hold_sec * SR) / BLOCK_SIZE as f64).round() as usize;
    let total_blocks = (((hold_sec + release_sec) * SR) / BLOCK_SIZE as f64).round() as usize;
    let mut out = Vec::with_capacity(total_blocks * BLOCK_SIZE);

    for blk in 0..total_blocks {
        if blk == hold_blocks {
            for vi in 0..2u16 {
                let vbase = reg::VOICE_BASE + vi * reg::VOICE_STRIDE;
                chip.write_reg(vbase + reg::voice::KEY, 0x00);
            }
        }
        let bo = chip.render_block();
        for i in 0..BLOCK_SIZE {
            out.push(bo.m[i] as f32 / 32768.0);
        }
    }
    out
}

#[inline]
fn sample_catmull(buf: &[f32], pos: f64) -> f64 {
    let idx = pos.floor() as isize;
    let frac = pos - idx as f64;
    let get = |k: isize| -> f64 {
        if k < 0 || (k as usize) >= buf.len() {
            0.0
        } else {
            buf[k as usize] as f64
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
    ((c3 * frac + c2) * frac + c1) * frac + c0
}

fn build_tier1_single_cycle(
    opna_clean: &[f32],
    analysis: &HarmonicAnalysis,
    cycles: usize,
) -> (Vec<i8>, SampleEntry) {
    let n = if cycles >= 2 { 256usize } else { 128usize };
    let period = analysis.period_samples;

    let peak_rms = analysis
        .rms
        .iter()
        .fold(0.0f64, |a, &b| a.max(b))
        .max(1e-9);
    let mut brightest_frame = 1usize.min(analysis.harm_mag.len().saturating_sub(1));
    let mut best_bright = -1.0f64;
    for (m, mags) in analysis.harm_mag.iter().enumerate() {
        if m == 0 || analysis.rms[m] < peak_rms * 0.25 {
            continue;
        }
        let f_peak = mags.iter().copied().fold(0.0f64, f64::max).max(1e-9);
        // Broadband harmonic richness (H1..H16): prefers full low-mid body + upper harmonics
        // rather than a Bessel-null hollow-mid frame with only extreme high-order aliasing.
        let score: f64 = mags
            .iter()
            .take(16)
            .map(|&v| (1.0 + (v / f_peak) * 10.0).ln())
            .sum();
        if score > best_bright {
            best_bright = score;
            brightest_frame = m;
        }
    }

    let t_start = (brightest_frame as f64) * analysis.hop_sec * SR;
    let mut wave = vec![0.0f64; n];
    for i in 0..n {
        let pos = t_start + (i as f64) * period / (n as f64);
        wave[i] = sample_catmull(opna_clean, pos);
    }

    let mean: f64 = wave.iter().sum::<f64>() / (n as f64);
    let mut peak = 1e-9f64;
    for v in &mut wave {
        *v -= mean;
        peak = peak.max(v.abs());
    }
    let pcm_i8: Vec<i8> = wave
        .iter()
        .map(|&v| ((v / peak) * 122.0).round().clamp(-127.0, 127.0) as i8)
        .collect();

    let rate = (440.0 * (n as f64) / (cycles as f64)).round() as u32;
    let entry = SampleEntry {
        start: 0,
        loop_start: 0,
        loop_end: n as u32,
        rate,
        flags: SampleEntry::FLAG_LOOP,
    };
    (pcm_i8, entry)
}

fn build_looped_pcm_from_resampled(
    resampled: &[f64],
    atk_cycles: usize,
    loop_cycles: usize,
    one_cyc: usize,
    fs_exact: f64,
    midi_note: u8,
) -> (Vec<i8>, SampleEntry, f64, f64) {
    let loop_start = atk_cycles * one_cyc;
    let loop_len = loop_cycles * one_cyc;
    let total_len = (loop_start + loop_len).min(resampled.len());
    let actual_loop_len = total_len.saturating_sub(loop_start).max(1);
    let mut buf = resampled[..total_len].to_vec();

    let xfade = (one_cyc / 2)
        .clamp(8, (actual_loop_len / 4).max(8))
        .min(actual_loop_len);
    if loop_start >= xfade {
        for i in 0..xfade {
            let t = (i as f64) / (xfade as f64);
            let a = buf[total_len - xfade + i];
            let b = resampled[loop_start - xfade + i];
            buf[total_len - xfade + i] = a * (1.0 - t) + b * t;
        }
    } else if total_len + xfade <= resampled.len() {
        for i in 0..xfade {
            let t = (i as f64) / (xfade as f64);
            let a = buf[total_len - xfade + i];
            let b = resampled[i];
            buf[total_len - xfade + i] = a * (1.0 - t) + b * t;
        }
    }

    let peak = buf.iter().fold(1e-9f64, |a, &v| a.max(v.abs()));
    let pcm_i8: Vec<i8> = buf
        .iter()
        .map(|&v| ((v / peak) * 122.0).round().clamp(-127.0, 127.0) as i8)
        .collect();

    let rate = (fs_exact * 2.0f64.powf((69.0 - midi_note as f64) / 12.0)).round() as u32;
    let entry = SampleEntry {
        start: 0,
        loop_start: loop_start as u32,
        loop_end: total_len as u32,
        rate,
        flags: SampleEntry::FLAG_LOOP,
    };
    let atk_ms = (loop_start as f64) / fs_exact * 1000.0;
    let loop_ms = (actual_loop_len as f64) / fs_exact * 1000.0;
    (pcm_i8, entry, atk_ms, loop_ms)
}

/// Build a clean Tier 2 sample following the universal factorization principle:
/// - **Attack head (`0..loop_start`)**: verbatim from the real OPNA render (`opna_48k`),
///   capturing the exact FM attack bite/swell.
/// - **Loop body (`loop_start..loop_end`)**: **1 exact cycle** (`2` cycles if `ML=0`) from
///   an **envelope-frozen, zero-detune** (`freeze_env=true, zero_detune=true`) OPNA render!
///   Because there is ZERO decay and ZERO detune drift inside the loop body, there is
///   never any sawtooth decay modulation (like `ebassy`) or loop seam jump, and the loop
///   stays ultra-compact (3–24 ms)!
fn build_attack_plus_stationary_loop(
    voice: &MucomVoice,
    opna_48k: &[f32],
    analysis: &HarmonicAnalysis,
    spec_ref: &SpectralRef,
    f0_hz: f64,
    midi_note: u8,
    cycles: usize,
    hold_sec: f64,
    release_sec: f64,
    min_sr_hz: f64,
) -> (Vec<i8>, SampleEntry, f64, f64, u32) {
    let bw_hz = estimate_bandwidth_hz(opna_48k);
    let target_sr = (bw_hz * 2.25).clamp(min_sr_hz, 32_000.0);
    let one_cyc = ((target_sr * (cycles as f64) / f0_hz).round() as usize).clamp(32, 512);
    let fs_exact = f0_hz * (one_cyc as f64) / (cycles as f64);
    let cyc_sec = (cycles as f64) / f0_hz;
    let ratio = SR / fs_exact;

    // Render stationary (envelope-frozen, DT=0) OPNA waveform and extract 1 exact clean cycle
    let (stat_48k, _) = render_opna_voice_opts(voice, midi_note, 0.25, 0.02, true, true);
    let stat_start_48k = (0.04 * SR).round(); // after initial FB settle
    let mut stat_cyc = Vec::with_capacity(one_cyc);
    for i in 0..one_cyc {
        let pos = stat_start_48k + (i as f64) * ratio;
        stat_cyc.push(sample_catmull(&stat_48k, pos));
    }
    let stat_mean: f64 = stat_cyc.iter().sum::<f64>() / (one_cyc as f64);
    for v in &mut stat_cyc {
        *v -= stat_mean;
    }

    // Resample attack region of real OPNA audio
    let max_atk_sec = 0.26f64.min(hold_sec * 0.40);
    let max_atk_samples = ((max_atk_sec * fs_exact).ceil() as usize) + one_cyc * 2;
    let mut atk_resampled = Vec::with_capacity(max_atk_samples);
    for i in 0..max_atk_samples {
        atk_resampled.push(sample_catmull(opna_48k, (i as f64) * ratio));
    }

    let rms_of = |s: &[f64]| -> f64 {
        let e: f64 = s.iter().map(|&v| v * v).sum();
        (e / s.len().max(1) as f64).sqrt().max(1e-6)
    };
    let stat_rms = rms_of(&stat_cyc);

    // Helper to splice `[0..ac*one_cyc]` (real OPNA attack) + `[1 stationary cycle]`
    // with exact phase-rotation alignment & RMS level matching at `loop_start`!
    let build_splice = |ac: usize| -> (Vec<i8>, SampleEntry, f64, f64) {
        let loop_start = ac * one_cyc;
        let total_len = loop_start + one_cyc;
        let mut buf = Vec::with_capacity(total_len);
        buf.extend_from_slice(&atk_resampled[..loop_start]);

        // Match stationary cycle RMS to the end of the attack head
        let gain = if loop_start >= one_cyc {
            let tail_rms = rms_of(&atk_resampled[loop_start - one_cyc..loop_start]);
            (tail_rms / stat_rms).clamp(0.15, 4.0)
        } else {
            1.0
        };

        // Find best circular phase rotation of `stat_cyc` to match the attack tail seamlessly
        let best_rot = if loop_start >= one_cyc {
            let tail = &atk_resampled[loop_start - one_cyc..loop_start];
            let mut br = 0usize;
            let mut best_corr = f64::NEG_INFINITY;
            for r in 0..one_cyc {
                let mut c = 0.0f64;
                for i in 0..one_cyc {
                    c += tail[i] * stat_cyc[(i + r) % one_cyc];
                }
                if c > best_corr {
                    best_corr = c;
                    br = r;
                }
            }
            br
        } else {
            0usize
        };

        for i in 0..one_cyc {
            buf.push(stat_cyc[(i + best_rot) % one_cyc] * gain);
        }

        // Crossfade last half-cycle of attack into stationary cycle for invisible handoff
        let xfade = (one_cyc / 2).clamp(8, 32).min(loop_start);
        if xfade > 0 {
            for i in 0..xfade {
                let t = (i as f64) / (xfade as f64);
                let idx = loop_start - xfade + i;
                let a = buf[idx];
                let b = stat_cyc[(one_cyc - xfade + i + best_rot) % one_cyc] * gain;
                buf[idx] = a * (1.0 - t) + b * t;
            }
        }

        let peak = buf.iter().fold(1e-9f64, |a, &v| a.max(v.abs()));
        let pcm_i8: Vec<i8> = buf
            .iter()
            .map(|&v| ((v / peak) * 122.0).round().clamp(-127.0, 127.0) as i8)
            .collect();

        let rate = (fs_exact * 2.0f64.powf((69.0 - midi_note as f64) / 12.0)).round() as u32;
        let entry = SampleEntry {
            start: 0,
            loop_start: loop_start as u32,
            loop_end: total_len as u32,
            rate,
            flags: SampleEntry::FLAG_LOOP,
        };
        let atk_ms = (loop_start as f64) / fs_exact * 1000.0;
        let loop_ms = (one_cyc as f64) / fs_exact * 1000.0;
        (pcm_i8, entry, atk_ms, loop_ms)
    };

    // Stage 2: Search minimal attack length (15 ms .. 220 ms)
    let atk_ms_grid: &[f64] = &[15.0, 35.0, 60.0, 90.0, 125.0, 165.0, 210.0];
    let max_ac = (max_atk_samples / one_cyc).saturating_sub(2).max(1);
    let mut cand_ac: Vec<usize> = Vec::new();
    for &ms in atk_ms_grid {
        let ac = ((ms * 0.001 / cyc_sec).round() as usize).clamp(1, max_ac);
        if !cand_ac.contains(&ac) {
            cand_ac.push(ac);
        }
    }

    let atk_eval_end = (0.40 * SR).round() as usize;
    let mut scores: Vec<(usize, f64)> = Vec::new();
    let mut best_err = f64::MAX;
    for &ac in &cand_ac {
        let atk_sec = (ac as f64) * cyc_sec;
        let vol_eg_a = init_volume_eg(&analysis.rms, analysis.hop_sec, hold_sec, atk_sec);
        let base_p_a = make_base_patch(vol_eg_a, false, analysis.peak_amp, atk_sec);
        let (pcm, entry, _, _) = build_splice(ac);
        let cand = render_tsc_voice(&pcm, entry, base_p_a, midi_note, hold_sec, release_sec);
        let err = spec_ref.distance_db_range(&cand, 0, atk_eval_end);
        if err < best_err {
            best_err = err;
        }
        scores.push((ac, err));
    }

    let best_ac = scores
        .iter()
        .find(|&&(_, err)| err <= best_err + 0.35)
        .map(|&(ac, _)| ac)
        .unwrap_or(cand_ac[0]);

    let (pcm_i8, entry, atk_ms, loop_ms) = build_splice(best_ac);
    (pcm_i8, entry, atk_ms, loop_ms, fs_exact.round() as u32)
}

fn solve_minimal_attack_and_loop(
    opna_48k: &[f32],
    analysis: &HarmonicAnalysis,
    spec_ref: &SpectralRef,
    f0_hz: f64,
    midi_note: u8,
    cycles: usize,
    hold_sec: f64,
    release_sec: f64,
    max_loop_ms: f64,
) -> (Vec<i8>, SampleEntry, f64, f64, u32) {
    let bw_hz = estimate_bandwidth_hz(opna_48k);
    let target_sr = (bw_hz * 2.25).clamp(16_000.0, 32_000.0);
    let one_cyc = ((target_sr * (cycles as f64) / f0_hz).round() as usize).clamp(32, 512);
    let fs_exact = f0_hz * (one_cyc as f64) / (cycles as f64);

    let hold_resampled_len = ((hold_sec * fs_exact).ceil() as usize).max(one_cyc * 4);
    let ratio = SR / fs_exact;
    let mut resampled = Vec::with_capacity(hold_resampled_len);
    for i in 0..hold_resampled_len {
        resampled.push(sample_catmull(opna_48k, (i as f64) * ratio));
    }

    let cyc_sec = (cycles as f64) / f0_hz;
    let max_hold_cycles = (hold_resampled_len / one_cyc).saturating_sub(1);

    // Stage 1: Minimal Loop Length on Sustain Tail
    let t_sus_sec = 0.20f64.min(hold_sec * 0.30);
    let sus_atk_cycles = ((t_sus_sec / cyc_sec).round() as usize).clamp(1, max_hold_cycles / 3);
    let sus_start_48k = ((sus_atk_cycles as f64) * cyc_sec * SR).round() as usize;
    let hold_end_48k = (hold_sec * SR).round() as usize;

    let loop_ms_grid: &[f64] = &[
        0.0, 5.0, 10.0, 18.0, 30.0, 48.0, 72.0, 105.0, 145.0, 195.0, 255.0, 320.0, 390.0,
    ];
    let mut cand_loop_cycles: Vec<usize> = Vec::new();
    for &ms in loop_ms_grid {
        if ms > max_loop_ms && !cand_loop_cycles.is_empty() {
            break;
        }
        let lc = if ms <= 0.1 {
            1usize
        } else {
            ((ms * 0.001 / cyc_sec).round() as usize).max(1)
        };
        if sus_atk_cycles + lc + 1 <= max_hold_cycles && !cand_loop_cycles.contains(&lc) {
            cand_loop_cycles.push(lc);
        }
    }
    if cand_loop_cycles.is_empty() {
        cand_loop_cycles.push(1);
    }

    let vol_eg_sus = init_volume_eg(
        &analysis.rms,
        analysis.hop_sec,
        hold_sec,
        (sus_atk_cycles as f64) * cyc_sec,
    );
    let base_p_sus = make_base_patch(
        vol_eg_sus,
        false,
        analysis.peak_amp,
        (sus_atk_cycles as f64) * cyc_sec,
    );

    let mut stage1_scores: Vec<(usize, f64)> = Vec::new();
    let mut best_sus_err = f64::MAX;
    for &lc in &cand_loop_cycles {
        let (pcm, entry, _, _) = build_looped_pcm_from_resampled(
            &resampled,
            sus_atk_cycles,
            lc,
            one_cyc,
            fs_exact,
            midi_note,
        );
        let cand = render_tsc_voice(&pcm, entry, base_p_sus, midi_note, hold_sec, release_sec);
        let err = spec_ref.distance_db_range(&cand, sus_start_48k, hold_end_48k);
        if err < best_sus_err {
            best_sus_err = err;
        }
        stage1_scores.push((lc, err));
    }

    let best_loop_cycles = stage1_scores
        .iter()
        .find(|&&(_, err)| err <= best_sus_err + 0.35)
        .map(|&(lc, _)| lc)
        .unwrap_or(cand_loop_cycles[0]);

    // Stage 2: Minimal Attack Length
    let first_cyc_peak = resampled[..one_cyc.min(resampled.len())]
        .iter()
        .fold(0.0f64, |a, &v| a.max(v.abs()));
    let whole_peak = resampled
        .iter()
        .fold(1e-9f64, |a, &v| a.max(v.abs()));
    let allow_zero_atk = first_cyc_peak >= whole_peak * 0.65;

    let atk_ms_grid: &[f64] = &[0.0, 15.0, 35.0, 60.0, 90.0, 125.0, 165.0, 210.0, 250.0];
    let mut cand_atk_cycles: Vec<usize> = Vec::new();
    for &ms in atk_ms_grid {
        if ms <= 0.1 && !allow_zero_atk {
            continue;
        }
        let ac = if ms <= 0.1 {
            0usize
        } else {
            ((ms * 0.001 / cyc_sec).round() as usize).max(1)
        };
        if ac + best_loop_cycles + 1 <= max_hold_cycles && !cand_atk_cycles.contains(&ac) {
            cand_atk_cycles.push(ac);
        }
    }
    if cand_atk_cycles.is_empty() {
        cand_atk_cycles.push(1.min(max_hold_cycles.saturating_sub(best_loop_cycles)));
    }

    let atk_eval_end_48k = (0.40 * SR).round() as usize;
    let mut stage2_scores: Vec<(usize, f64)> = Vec::new();
    let mut best_atk_err = f64::MAX;
    for &ac in &cand_atk_cycles {
        let atk_sec = (ac as f64) * cyc_sec;
        let vol_eg_a = init_volume_eg(&analysis.rms, analysis.hop_sec, hold_sec, atk_sec);
        let base_p_a = make_base_patch(vol_eg_a, false, analysis.peak_amp, atk_sec);
        let (pcm, entry, _, _) = build_looped_pcm_from_resampled(
            &resampled,
            ac,
            best_loop_cycles,
            one_cyc,
            fs_exact,
            midi_note,
        );
        let cand = render_tsc_voice(&pcm, entry, base_p_a, midi_note, hold_sec, release_sec);
        let err = spec_ref.distance_db_range(&cand, 0, atk_eval_end_48k);
        if err < best_atk_err {
            best_atk_err = err;
        }
        stage2_scores.push((ac, err));
    }

    let best_atk_cycles = stage2_scores
        .iter()
        .find(|&&(_, err)| err <= best_atk_err + 0.35)
        .map(|&(ac, _)| ac)
        .unwrap_or(cand_atk_cycles[0]);

    let (pcm_i8, entry, atk_ms, loop_ms) = build_looped_pcm_from_resampled(
        &resampled,
        best_atk_cycles,
        best_loop_cycles,
        one_cyc,
        fs_exact,
        midi_note,
    );
    (pcm_i8, entry, atk_ms, loop_ms, fs_exact.round() as u32)
}

fn build_tier3_oneshot(
    opna_48k: &[f32],
    midi_note: u8,
    max_ms: f64,
) -> (Vec<i8>, SampleEntry, f64, u32) {
    let bw_hz = estimate_bandwidth_hz(opna_48k);
    let target_sr = (bw_hz * 2.25).clamp(16_000.0, 28_000.0);
    let peak = opna_48k
        .iter()
        .fold(1e-9f32, |a, &v| a.max(v.abs())) as f64;

    let thresh = peak * 0.008;
    let max_samples_48k = ((max_ms * 0.001 * SR) as usize).min(opna_48k.len());
    let mut end_48k = max_samples_48k;
    while end_48k > 256 && (opna_48k[end_48k - 1] as f64).abs() < thresh {
        end_48k -= 1;
    }
    end_48k = (end_48k + 128).min(max_samples_48k);

    let out_len = ((end_48k as f64) * target_sr / SR).round() as usize;
    let ratio = SR / target_sr;
    let mut pcm_i8 = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = (i as f64) * ratio;
        let v = sample_catmull(opna_48k, pos);
        let fade = if i + 32 > out_len {
            (out_len - i) as f64 / 32.0
        } else {
            1.0
        };
        pcm_i8.push(((v / peak) * fade * 122.0).round().clamp(-127.0, 127.0) as i8);
    }

    let rate = (target_sr * 2.0f64.powf((69.0 - midi_note as f64) / 12.0)).round() as u32;
    let entry = SampleEntry {
        start: 0,
        loop_start: 0,
        loop_end: pcm_i8.len() as u32,
        rate,
        flags: 0,
    };
    let dur_ms = (pcm_i8.len() as f64) / target_sr * 1000.0;
    (pcm_i8, entry, dur_ms, target_sr.round() as u32)
}

fn init_volume_eg(rms: &[f64], hop_sec: f64, hold_sec: f64, hold_until_sec: f64) -> EgParams {
    let hold_frames = ((hold_sec / hop_sec).round() as usize).min(rms.len());
    let peak = rms[..hold_frames]
        .iter()
        .fold(0.0f64, |a, &b| a.max(b))
        .max(1e-9);

    if hold_until_sec > 0.001 {
        let ls_idx =
            ((hold_until_sec / hop_sec).round() as usize).min(hold_frames.saturating_sub(1));
        let ls_rms = rms[ls_idx].max(peak * 0.02);
        let to_rel_level = |r: f64| -> i8 {
            let db = (20.0 * (r / ls_rms).max(1e-5).log10()).clamp(-96.0, 0.0);
            ((db + 96.0) / 96.0 * 127.0).round().clamp(0.0, 127.0) as i8
        };

        let rem = hold_frames.saturating_sub(ls_idx);
        let d1_idx = (ls_idx + rem / 3).min(hold_frames.saturating_sub(1));
        let d2_idx = hold_frames.saturating_sub(1);
        let l2 = to_rel_level(rms[d1_idx]);
        let l3 = to_rel_level(rms[d2_idx]);

        let t_hold = sec_to_eg_time(hold_until_sec);
        let t_d1 = sec_to_eg_time((d1_idx.saturating_sub(ls_idx)) as f64 * hop_sec);
        let t_d2 = sec_to_eg_time((d2_idx.saturating_sub(d1_idx)) as f64 * hop_sec);

        let sus_rms = rms.get(d2_idx).copied().unwrap_or(0.0);
        let mut rel_frames = 1usize;
        if sus_rms > peak * 0.005 {
            for i in hold_frames..rms.len() {
                rel_frames = i - hold_frames + 1;
                if rms[i] < sus_rms * 0.02 {
                    break;
                }
            }
        }
        let t_rel = sec_to_eg_time(rel_frames as f64 * hop_sec).max(8);

        return EgParams {
            time: [t_hold, 0, t_d1, t_d2, t_rel],
            level: [127, 127, l2, l3, 0],
            ks: 0,
        };
    }

    let to_eg_level = |r: f64| -> i8 {
        let db = (20.0 * (r / peak).max(1e-5).log10()).clamp(-96.0, 0.0);
        ((db + 96.0) / 96.0 * 127.0).round().clamp(0.0, 127.0) as i8
    };

    let mut peak_idx = 0usize;
    for i in 0..hold_frames {
        if rms[i] >= peak * 0.92 {
            peak_idx = i;
            break;
        }
    }

    let l0 = if peak_idx == 0 {
        127
    } else {
        to_eg_level(rms[0])
    };
    let l1 = 127i8;
    let t_atk = sec_to_eg_time(peak_idx as f64 * hop_sec);

    let rem = hold_frames.saturating_sub(peak_idx);
    let d1_idx = (peak_idx + rem / 4).min(hold_frames.saturating_sub(1));
    let d2_idx = hold_frames.saturating_sub(1);
    let l2 = to_eg_level(rms[d1_idx]);
    let l3 = to_eg_level(rms[d2_idx]);
    let t_d1 = sec_to_eg_time((d1_idx.saturating_sub(peak_idx)) as f64 * hop_sec);
    let t_d2 = sec_to_eg_time((d2_idx.saturating_sub(d1_idx)) as f64 * hop_sec);

    let sus_rms = rms.get(d2_idx).copied().unwrap_or(0.0);
    let mut rel_frames = 1usize;
    if sus_rms > peak * 0.005 {
        for i in hold_frames..rms.len() {
            rel_frames = i - hold_frames + 1;
            if rms[i] < sus_rms * 0.02 {
                break;
            }
        }
    }
    let t_rel = sec_to_eg_time(rel_frames as f64 * hop_sec).max(8);

    EgParams {
        time: [0, t_atk, t_d1, t_d2, t_rel],
        level: [l0, l1, l2, l3, 0],
        ks: 0,
    }
}

fn make_base_patch(vol_eg: EgParams, use_filter: bool, ref_peak: f64, hold_until_sec: f64) -> Patch {
    let mut p = Patch::default();
    p.sample = 0;
    let att_db = (-20.0 * (ref_peak / 0.953).clamp(0.01, 1.0).log10()).clamp(0.0, 48.0);
    p.level = (att_db / 0.75).round().clamp(0.0, 64.0) as u8;
    p.eg[0] = vol_eg;
    p.slots[0] = Slot {
        eg: 0,
        dest: 1,
        depth: 127,
    };
    for i in 1..4 {
        p.slots[i] = Slot {
            eg: 3,
            dest: 0,
            depth: 0,
        };
    }

    if use_filter {
        p.filter_mode = 1;
        p.filter_keytrack = 64;
        p.filter_reso = 6;
        let rel_t = vol_eg.time[4].max(32);
        if hold_until_sec > 0.001 {
            let t_hold = sec_to_eg_time(hold_until_sec);
            p.filter_cutoff = 19500;
            p.eg[1] = EgParams {
                time: [t_hold, 0, 50, 75, rel_t],
                level: [127, 127, 72, 48, 40],
                ks: 0,
            };
            p.slots[1] = Slot {
                eg: 1,
                dest: 3,
                depth: 72,
            };
        } else {
            p.filter_cutoff = 17664;
            p.eg[1] = EgParams {
                time: [0, 8, 45, 70, rel_t],
                level: [64, 127, 56, 36, 28],
                ks: 0,
            };
            p.slots[1] = Slot {
                eg: 1,
                dest: 3,
                depth: 64,
            };
        }
    }
    p
}

#[allow(clippy::too_many_arguments)]
fn optimize_patch(
    pcm_i8: &[i8],
    entry: SampleEntry,
    mut best_patch: Patch,
    midi_note: u8,
    hold_sec: f64,
    release_sec: f64,
    spec_ref: &SpectralRef,
    optimize_filter: bool,
    preserve_attack_hold: bool,
    lfo_init: Option<(u8, u8)>,
) -> (Patch, f64) {
    let eval = |p: &Patch| -> f64 {
        let cand = render_tsc_voice(pcm_i8, entry, *p, midi_note, hold_sec, release_sec);
        spec_ref.distance_db(&cand)
    };

    if let Some((init_rate, init_depth)) = lfo_init {
        // Sine (0) + KeySync (bit3) + AmpOn (bit5) — AM ONLY (no pitch wobble!)
        // Use EG[2] -> Slot[2] (dest 8: LFO Amplitude) so LFO stays at 0 during the raw PCM
        // attack head and smoothly fades in once the sustain loop begins!
        best_patch.lfo = LfoParams {
            mode: 1 << 3,
            rate: init_rate,
            pitch_depth: 0,
            amp_depth: init_depth,
            cutoff_depth: 0,
        };
        if preserve_attack_hold {
            let hold_t = best_patch.eg[0].time[0];
            best_patch.eg[2] = EgParams {
                time: [hold_t, 28, 0, 0, best_patch.eg[0].time[4].max(32)],
                level: [0, 127, 127, 127, 127],
                ks: 0,
            };
            best_patch.slots[2] = Slot {
                eg: 2,
                dest: 8, // LFO Amplitude
                depth: 127,
            };
        }
        if optimize_filter {
            best_patch.slots[3] = Slot {
                eg: 3,   // LFO source!
                dest: 3, // Filter Cutoff
                depth: 24,
            };
        }
    }

    let mut best_loss = eval(&best_patch);
    let step_scales: [i32; 3] = [16, 6, 2];

    for &step in &step_scales {
        for _round in 0..2 {
            let mut improved = false;

            macro_rules! try_u8 {
                ($field:expr, $lo:expr, $hi:expr, $st:expr) => {{
                    let orig = $field;
                    for &dir in &[-$st, $st] {
                        let cand_val = (orig as i32 + dir).clamp($lo, $hi) as u8;
                        if cand_val == orig {
                            continue;
                        }
                        $field = cand_val;
                        let loss = eval(&best_patch);
                        if loss + 1e-4 < best_loss {
                            best_loss = loss;
                            improved = true;
                            break;
                        } else {
                            $field = orig;
                        }
                    }
                }};
            }

            macro_rules! try_i8 {
                ($field:expr, $lo:expr, $hi:expr, $st:expr) => {{
                    let orig = $field;
                    for &dir in &[-$st, $st] {
                        let cand_val = (orig as i32 + dir).clamp($lo, $hi) as i8;
                        if cand_val == orig {
                            continue;
                        }
                        $field = cand_val;
                        let loss = eval(&best_patch);
                        if loss + 1e-4 < best_loss {
                            best_loss = loss;
                            improved = true;
                            break;
                        } else {
                            $field = orig;
                        }
                    }
                }};
            }

            try_u8!(best_patch.level, 0, 96, step.max(1));

            if preserve_attack_hold {
                try_u8!(best_patch.eg[0].time[0], 0, 100, step);
            } else {
                try_u8!(best_patch.eg[0].time[1], 0, 120, step);
                try_i8!(best_patch.eg[0].level[0], 0, 127, step);
            }
            try_u8!(best_patch.eg[0].time[2], 0, 127, step);
            try_u8!(best_patch.eg[0].time[3], 0, 127, step);
            try_u8!(best_patch.eg[0].time[4], 4, 127, step);
            if lfo_init.is_some() {
                // Keep Volume EG flat/monotonic during sustain so EG0 never fakes a one-shot dip
                // and LFO carries 100% of the periodic AM swell!
                best_patch.eg[0].level[2] = 127;
                try_i8!(best_patch.eg[0].level[3], 100, 127, step);
            } else {
                let min_l2 = best_patch.eg[0].level[3] as i32;
                try_i8!(best_patch.eg[0].level[2], min_l2, 127, step);
                let max_l3 = best_patch.eg[0].level[2] as i32;
                try_i8!(best_patch.eg[0].level[3], 0, max_l3, step);
            }

            if let Some((init_rate, init_depth)) = lfo_init {
                let r_lo = (init_rate as i32 - 3).clamp(16, 100);
                let r_hi = (init_rate as i32 + 3).clamp(16, 100);
                let d_lo = (init_depth as i32).clamp(6, 127);
                let d_hi = (init_depth as i32 + 24).clamp(6, 127);
                try_u8!(best_patch.lfo.rate, r_lo, r_hi, (step / 4).max(1));
                try_u8!(best_patch.lfo.amp_depth, d_lo, d_hi, (step / 2).max(1));
                // Allow LFO to blend in slightly earlier around the attack->loop handoff
                let base_hold = best_patch.eg[0].time[0] as i32;
                let h_lo = (base_hold - 18).max(0);
                let h_hi = (base_hold + 4).min(78);
                try_u8!(best_patch.eg[2].time[0], h_lo, h_hi, (step / 2).max(1));
                try_u8!(best_patch.eg[2].time[1], 8, 48, (step / 2).max(1));
                if optimize_filter {
                    // LFO -> Filter Cutoff depth (bipolar: in-phase or opposite-phase timbral sweep!)
                    try_i8!(best_patch.slots[3].depth, -96, 96, step);
                }
            }

            if optimize_filter {
                let cut_step = step * 160;
                let orig_cut = best_patch.filter_cutoff;
                for &dir in &[-cut_step, cut_step] {
                    let cand_val = (orig_cut as i32 + dir).clamp(4000, 31000) as u16;
                    if cand_val == orig_cut {
                        continue;
                    }
                    best_patch.filter_cutoff = cand_val;
                    let loss = eval(&best_patch);
                    if loss + 1e-4 < best_loss {
                        best_loss = loss;
                        improved = true;
                        break;
                    } else {
                        best_patch.filter_cutoff = orig_cut;
                    }
                }

                // Allow higher Q (up to 72) so LP resonance can track moving FM Bessel formant peaks
                try_u8!(best_patch.filter_reso, 0, 72, step);

                // Coupled (cutoff, reso) move: lowering cutoff while raising Q shifts energy from
                // flat passband into a resonant formant peak without stalling in a local minimum.
                let orig_c = best_patch.filter_cutoff;
                let orig_r = best_patch.filter_reso;
                let r_step = (step / 2).max(2);
                for &(dc, dr) in &[(-cut_step, r_step), (cut_step, -r_step)] {
                    let nc = (orig_c as i32 + dc).clamp(4000, 31000) as u16;
                    let nr = (orig_r as i32 + dr).clamp(0, 72) as u8;
                    if nc == orig_c && nr == orig_r {
                        continue;
                    }
                    best_patch.filter_cutoff = nc;
                    best_patch.filter_reso = nr;
                    let loss = eval(&best_patch);
                    if loss + 1e-4 < best_loss {
                        best_loss = loss;
                        improved = true;
                        break;
                    } else {
                        best_patch.filter_cutoff = orig_c;
                        best_patch.filter_reso = orig_r;
                    }
                }
                try_i8!(best_patch.slots[1].depth, 0, 127, step);

                let min_flt_hold = if preserve_attack_hold {
                    (best_patch.eg[0].time[0] as i32 - 6).max(0)
                } else {
                    0
                };
                try_u8!(best_patch.eg[1].time[0], min_flt_hold, 100, step);
                if !preserve_attack_hold {
                    try_u8!(best_patch.eg[1].time[1], 0, 120, step);
                    try_i8!(best_patch.eg[1].level[0], -64, 127, step);
                    try_i8!(best_patch.eg[1].level[1], -64, 127, step);
                }
                try_u8!(best_patch.eg[1].time[2], 0, 127, step);
                try_u8!(best_patch.eg[1].time[3], 0, 127, step);
                let min_flt_rel = best_patch.eg[0].time[4] as i32;
                try_u8!(best_patch.eg[1].time[4], min_flt_rel, 127, step);
                try_i8!(best_patch.eg[1].level[2], -64, 127, step);
                try_i8!(best_patch.eg[1].level[3], -64, 127, step);
                let min_flt_rel_lvl = (best_patch.eg[1].level[3] as i32 - 12).clamp(-64, 127);
                try_i8!(best_patch.eg[1].level[4], min_flt_rel_lvl, 127, step);
            }

            if !improved {
                break;
            }
        }
    }

    (best_patch, best_loss)
}

/// Pattern A: Split an `ALG=4` detuned 2-carrier OPNA voice into two tiny independent voices
/// (`S1->S2` and `S3->S4`), each fitted with `DT=0` so they need only a short attack + 1-cycle
/// loop, and recombined with exact OPNA hardware detune offsets (`BEND`)!
fn fit_alg4_dual_voice(
    voice: &MucomVoice,
    midi_note: u8,
    hold_sec: f64,
    release_sec: f64,
) -> FittedVoice {
    let (opna_full, _) = render_opna_voice(voice, midi_note, hold_sec, release_sec, false);
    let spec_full = SpectralRef::new(&opna_full);

    // Split into Stack 0 (S1->S2) and Stack 1 (S3->S4) with zero internal detune
    let mut stack0 = split_alg4_stack(voice, 0);
    let mut stack1 = split_alg4_stack(voice, 1);
    for op in &mut stack0.ops {
        op.dt = 0;
    }
    for op in &mut stack1.ops {
        op.dt = 0;
    }

    // Fit each stack with short loop cap (<= 30 ms) — no detune inside a single stack!
    let f0 = fit_single_voice_inner(&stack0, midi_note, hold_sec, release_sec, Some(SampleTier::Tier2RichAttackLoop), 30.0, false);
    let f1 = fit_single_voice_inner(&stack1, midi_note, hold_sec, release_sec, Some(SampleTier::Tier2RichAttackLoop), 30.0, false);

    let bend0 = stack_detune_bend_units(voice, 0, midi_note);
    let bend1 = stack_detune_bend_units(voice, 1, midi_note);

    let tsc_dual = render_tsc_dual_voice(
        &f0.pcm_i8,
        f0.sample_entry,
        f0.patch_fitted,
        bend0,
        &f1.pcm_i8,
        f1.sample_entry,
        f1.patch_fitted,
        bend1,
        midi_note,
        hold_sec,
        release_sec,
    );
    let lsd_dual = spec_full.distance_db(&tsc_dual);

    // 1-voice fallback: play Stack 1 (lower octave carrier in orc1, or unison in orc2/orc004)
    // boosted by ~+5 dB (6 level units) to match dual-voice loudness
    let mut fb_patch = f1.patch_fitted;
    fb_patch.level = fb_patch.level.saturating_sub(6);
    let tsc_fb = render_tsc_voice(&f1.pcm_i8, f1.sample_entry, fb_patch, midi_note, hold_sec, release_sec);
    let lsd_fb = spec_full.distance_db(&tsc_fb);

    FittedVoice {
        voice_id: voice.id,
        name: if voice.name.is_empty() {
            format!("v{:03}", voice.id)
        } else {
            voice.name.clone()
        },
        tier: SampleTier::Tier2DualVoice,
        sample_rate_hz: f0.sample_rate_hz.max(f1.sample_rate_hz),
        atk_ms: f0.atk_ms.max(f1.atk_ms),
        loop_ms: f0.loop_ms.max(f1.loop_ms),
        pcm_i8: f0.pcm_i8,
        sample_entry: f0.sample_entry,
        patch_fitted: f0.patch_fitted,
        voice2: Some((f1.pcm_i8, f1.sample_entry, f1.patch_fitted, bend0, bend1)),
        lsd_fallback_db: Some(lsd_fb),
        lsd_no_filter_db: f0.lsd_no_filter_db,
        lsd_fitted_db: lsd_dual,
        opna_audio: opna_full,
        tsc_fallback_audio: Some(tsc_fb),
        tsc_fitted_audio: tsc_dual,
    }
}

/// Map an LFO frequency in Hz to the nearest TSC-16 `LFOINC` rate code (0..=127).
fn hz_to_lfo_rate(hz: f64) -> u8 {
    let mut best_c = 64u8;
    let mut best_err = f64::MAX;
    for c in 0..=127u8 {
        let f = (LFOINC[c as usize] as f64) / (4_294_967_296.0) * 1500.0;
        let err = (f - hz).abs();
        if err < best_err {
            best_err = err;
            best_c = c;
        }
    }
    best_c
}

/// Detect whether a *sustained* voice's RMS has a strong periodic swell/pulse (like `brs1` or `v085`),
/// excluding decaying bells/plucks (like `p_bell`).
/// Returns `Some((lfo_rate_code, amp_depth))` measured directly from peak-to-trough!
fn estimate_sustain_lfo(rms: &[f64], hop_sec: f64, hold_sec: f64) -> Option<(u8, u8)> {
    let start = ((0.20 / hop_sec).round() as usize).min(rms.len());
    let end = ((hold_sec / hop_sec).round() as usize).min(rms.len());
    if end <= start + 20 {
        return None;
    }
    let overall_peak = rms[..end].iter().fold(0.0f64, |a, &b| a.max(b)).max(1e-9);
    // Reject decaying voices (like p_bell) whose tail drops below 30% of peak
    let tail_rms = rms[end.saturating_sub(5)..end]
        .iter()
        .copied()
        .sum::<f64>()
        / 5.0;
    if tail_rms < overall_peak * 0.30 {
        return None;
    }

    let slice = &rms[start..end];
    let (max_idx, &max_v) = slice
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())?;
    let interior_end = slice.len().saturating_sub(12).max(1);
    let (min_idx, &min_v) = slice[..interior_end]
        .iter()
        .enumerate()
        .min_by(|a, b| a.1.partial_cmp(b.1).unwrap())?;
    if min_v < max_v * 0.15 || max_v < 1e-3 {
        return None;
    }
    let max_after_min = slice[min_idx..]
        .iter()
        .fold(0.0f64, |a, &b| a.max(b));
    if max_after_min <= min_v * 1.12 {
        return None;
    }
    let half_period_sec = ((min_idx as isize - max_idx as isize).unsigned_abs() as f64) * hop_sec;
    if half_period_sec < 0.08 {
        return None;
    }
    let freq_hz = 1.0 / (2.0 * half_period_sec);
    let rate_code = hz_to_lfo_rate(freq_hz);
    // Peak-to-trough depth in dB; TSC-16 amp_depth full scale (127) ≈ 47.6 dB (0.375 dB/unit).
    let depth_db = 20.0 * (max_v / min_v).log10();
    let amp_depth = ((depth_db / 0.375) * 1.30).round().clamp(6.0, 100.0) as u8;
    Some((rate_code, amp_depth))
}

fn fit_single_voice_inner(
    voice: &MucomVoice,
    midi_note: u8,
    hold_sec: f64,
    release_sec: f64,
    forced_tier: Option<SampleTier>,
    max_loop_ms: f64,
    allow_lfo_and_frozen: bool,
) -> FittedVoice {
    let (opna_audio, f0_hz) = render_opna_voice(voice, midi_note, hold_sec, release_sec, false);
    let (opna_clean, _) = render_opna_voice(voice, midi_note, hold_sec, release_sec, true);

    let cycles = if voice.has_half_mul() { 2 } else { 1 };
    let eff_f0 = f0_hz / (cycles as f64);

    let hop_sec = 0.010;
    let analysis_real = analyze_pitch_sync(&opna_audio, eff_f0, hop_sec, 32);
    let analysis_clean = analyze_pitch_sync(&opna_clean, eff_f0, hop_sec, 32);
    let spec_ref = SpectralRef::new(&opna_audio);

    let hold_frames = ((hold_sec / hop_sec).round() as usize).min(analysis_real.rms.len());
    let peak_rms = analysis_real.rms[..hold_frames]
        .iter()
        .fold(0.0f64, |a, &b| a.max(b))
        .max(1e-9);
    let rms_at_250ms = analysis_real.rms.get(25).copied().unwrap_or(0.0);
    let is_fast_perc = rms_at_250ms < peak_rms * 0.04;
    let has_detune = voice.ops.iter().any(|op| (op.dt & 3) != 0);
    let lfo_est = if allow_lfo_and_frozen {
        estimate_sustain_lfo(&analysis_real.rms, hop_sec, hold_sec)
    } else {
        None
    };

    let is_slow_swell = has_slow_mod_swell(voice);
    let tier = forced_tier.unwrap_or_else(|| {
        if is_fast_perc {
            SampleTier::Tier3OneShot
        } else if is_slow_swell {
            SampleTier::Tier1SingleCycle
        } else if lfo_est.is_some() {
            SampleTier::Tier2LfoSwell
        } else {
            SampleTier::Tier2RichAttackLoop
        }
    });

    let (pcm_i8, sample_entry, atk_ms, loop_ms, sample_rate_hz) = match tier {
        SampleTier::Tier1SingleCycle => {
            let (p, e) = build_tier1_single_cycle(&opna_clean, &analysis_clean, cycles);
            let l_ms = (cycles as f64) / f0_hz * 1000.0;
            (p, e, 0.0, l_ms, e.rate)
        }
        SampleTier::Tier2LfoSwell => {
            // Keep real OPNA attack + tiny 1-2 cycle loop (3-6 ms); LFO + EG[2] handles sustain swell!
            solve_minimal_attack_and_loop(
                &opna_audio,
                &analysis_real,
                &spec_ref,
                f0_hz,
                midi_note,
                cycles,
                hold_sec,
                release_sec,
                12.0,
            )
        }
        SampleTier::Tier2RichAttackLoop
        | SampleTier::Tier2FrozenBeatLoop
        | SampleTier::Tier2DualVoice => {
            // For decaying voices with long periods (e.g. ebassy, where even 24ms decays),
            // use stationary frozen-env 1-cycle loop so there is ZERO sawtooth decay!
            // For short-period / high-FB voices (psgsnd, 7thv03, orc*, p_bell), 1-2 cycles is
            // only 3-6 ms (zero decay inside the loop!) and preserves exact FB/DT harmonic phase.
            let is_bass_decay = cycles >= 2 || f0_hz < 130.0;
            if is_bass_decay {
                build_attack_plus_stationary_loop(
                    voice,
                    &opna_audio,
                    &analysis_real,
                    &spec_ref,
                    f0_hz,
                    midi_note,
                    cycles,
                    hold_sec,
                    release_sec,
                    16_000.0,
                )
            } else {
                let has_high_ml = voice.ops.iter().any(|op| op.ml >= 8);
                let _ = has_high_ml;
                solve_minimal_attack_and_loop(
                    &opna_audio,
                    &analysis_real,
                    &spec_ref,
                    f0_hz,
                    midi_note,
                    cycles,
                    hold_sec,
                    release_sec,
                    15.0,
                )
            }
        }
        SampleTier::Tier3OneShot => {
            let (p, e, dur, sr) = build_tier3_oneshot(&opna_audio, midi_note, 300.0);
            (p, e, dur, 0.0, sr)
        }
    };
    let _ = (has_detune, max_loop_ms);

    let hold_until_sec = match tier {
        SampleTier::Tier2RichAttackLoop
        | SampleTier::Tier2FrozenBeatLoop
        | SampleTier::Tier2LfoSwell => atk_ms * 0.001,
        _ => 0.0,
    };
    let vol_eg_init = init_volume_eg(&analysis_real.rms, hop_sec, hold_sec, hold_until_sec);

    let base_no_filt = if tier == SampleTier::Tier3OneShot {
        let mut p = make_base_patch(
            EgParams {
                time: [0, 0, 0, 0, 20],
                level: [127, 127, 127, 127, 0],
                ks: 0,
            },
            false,
            analysis_real.peak_amp,
            0.0,
        );
        p.slots[0].eg = 3;
        p.slots[0].dest = 0;
        p
    } else {
        make_base_patch(vol_eg_init, false, analysis_real.peak_amp, hold_until_sec)
    };

    let lfo_init = if tier == SampleTier::Tier2LfoSwell {
        lfo_est
    } else {
        None
    };

    let (patch_no_filter, lsd_no_filter_db) = if tier == SampleTier::Tier3OneShot {
        let mut best_p = base_no_filt;
        let mut best_l = spec_ref.distance_db(&render_tsc_voice(
            &pcm_i8,
            sample_entry,
            best_p,
            midi_note,
            hold_sec,
            release_sec,
        ));
        for lvl in 0..=64u8 {
            let mut p = best_p;
            p.level = lvl;
            let l = spec_ref.distance_db(&render_tsc_voice(
                &pcm_i8,
                sample_entry,
                p,
                midi_note,
                hold_sec,
                release_sec,
            ));
            if l < best_l {
                best_l = l;
                best_p = p;
            }
        }
        (best_p, best_l)
    } else {
        optimize_patch(
            &pcm_i8,
            sample_entry,
            base_no_filt,
            midi_note,
            hold_sec,
            release_sec,
            &spec_ref,
            false,
            hold_until_sec > 0.001,
            lfo_init,
        )
    };

    let (mut patch_fitted, lsd_fitted_db) = if tier == SampleTier::Tier3OneShot {
        (patch_no_filter, lsd_no_filter_db)
    } else {
        let mut start_filt =
            make_base_patch(patch_no_filter.eg[0], true, analysis_real.peak_amp, hold_until_sec);
        start_filt.level = patch_no_filter.level;
        start_filt.lfo = patch_no_filter.lfo;
        if is_slow_swell {
            // Derive initial LP filter sweep directly from the measured OPNA spectral centroid trajectory
            let hold_f = ((hold_sec / hop_sec).round() as usize).min(analysis_real.harm_mag.len());
            let mut centroids: Vec<f64> = Vec::with_capacity(hold_f);
            for m in 0..hold_f {
                let mags = &analysis_real.harm_mag[m];
                let sum_m: f64 = mags.iter().sum();
                if sum_m > 1e-9 && analysis_real.rms[m] > peak_rms * 0.08 {
                    let num: f64 = mags
                        .iter()
                        .enumerate()
                        .map(|(k, &v)| v * ((k + 1) as f64) * eff_f0)
                        .sum();
                    centroids.push(num / sum_m);
                } else {
                    centroids.push(eff_f0);
                }
            }
            let hz_to_fc = |hz: f64| -> f64 {
                ((69.0 + 12.0 * (hz.max(40.0) / 440.0).log2()) * 256.0).clamp(4000.0, 32000.0)
            };
            let kt_ofs = ((midi_note as i64 * 256 - 15_360) * 64) >> 6;
            let f_start = centroids
                .iter()
                .skip(2)
                .take(15)
                .copied()
                .fold(f64::INFINITY, f64::min)
                .min(eff_f0 * 1.8)
                .max(eff_f0 * 1.05);
            let mut peak_idx = 1usize;
            let mut f_peak = f_start;
            for (i, &c) in centroids.iter().enumerate() {
                if c > f_peak {
                    f_peak = c;
                    peak_idx = i;
                }
            }
            let f_end = centroids
                .iter()
                .rev()
                .take(15)
                .sum::<f64>()
                / (15.min(centroids.len()).max(1) as f64);

            let fc_start = hz_to_fc(f_start);
            let fc_peak = hz_to_fc((f_peak * 1.35).max(f_start * 1.8));
            let base_cut = (fc_start - kt_ofs as f64).round().clamp(5000.0, 26000.0) as u16;
            let depth = (((fc_peak - fc_start) * 127.0) / 24_576.0)
                .round()
                .clamp(24.0, 127.0) as i8;
            let t_peak = ((peak_idx as f64) * hop_sec).clamp(0.15, hold_sec);
            let end_lvl = (((hz_to_fc(f_end) - fc_start) / (fc_peak - fc_start).max(256.0)) * 127.0)
                .round()
                .clamp(24.0, 127.0) as i8;
            let rel_t = patch_no_filter.eg[0].time[4].max(32);

            start_filt.filter_mode = 1; // LP
            start_filt.filter_cutoff = base_cut;
            start_filt.filter_reso = 24;
            start_filt.filter_keytrack = 64;
            start_filt.eg[1] = EgParams {
                time: [
                    0,
                    sec_to_eg_time(t_peak),
                    sec_to_eg_time((hold_sec - t_peak).max(0.4)),
                    sec_to_eg_time(hold_sec),
                    rel_t,
                ],
                level: [0, 127, end_lvl, (end_lvl as i32 * 85 / 100) as i8, 24],
                ks: 0,
            };
            start_filt.slots[1] = Slot {
                eg: 1,
                dest: 3,
                depth,
            };
        }
        let (p_opt, l_opt) = optimize_patch(
            &pcm_i8,
            sample_entry,
            start_filt,
            midi_note,
            hold_sec,
            release_sec,
            &spec_ref,
            true,
            hold_until_sec > 0.001,
            lfo_init,
        );
        if l_opt < lsd_no_filter_db {
            (p_opt, l_opt)
        } else {
            (patch_no_filter, lsd_no_filter_db)
        }
    };

    // For slow-swell voices with opposing/distinct operator detune (e.g. M1 DT=6 vs C DT=3),
    // layer a 2nd detuned voice sharing the exact same 256-byte wave (0 extra SRAM!) so real
    // phase interference reproduces the FM detune phasing/chorus organically.
    let mut voice2 = None;
    let mut final_tier = tier;
    let mut final_lsd = lsd_fitted_db;
    if is_slow_swell && voice.alg != 4 && voice.ops[0].dt != voice.ops[3].dt {
        let bend0 = stack_detune_bend_units(voice, 0, midi_note);
        let bend1 = stack_detune_bend_units(voice, 1, midi_note);
        if (bend1 - bend0).abs() >= 4 {
            // Attenuate each voice by ~-3 dB (+4 level steps) so the 2-voice sum matches 1-voice loudness
            patch_fitted.level = patch_fitted.level.saturating_add(4).min(127);
            let p2 = patch_fitted;
            let dual_audio = render_tsc_dual_voice(
                &pcm_i8,
                sample_entry,
                patch_fitted,
                bend0,
                &pcm_i8,
                sample_entry,
                p2,
                bend1,
                midi_note,
                hold_sec,
                release_sec,
            );
            let dual_lsd = spec_ref.distance_db(&dual_audio);
            voice2 = Some((pcm_i8.clone(), sample_entry, p2, bend0, bend1));
            final_tier = SampleTier::Tier2DualVoice;
            final_lsd = dual_lsd;
        }
    }

    let tsc_fitted_audio =
        render_tsc_voice(&pcm_i8, sample_entry, patch_fitted, midi_note, hold_sec, release_sec);

    FittedVoice {
        voice_id: voice.id,
        name: if voice.name.is_empty() {
            format!("v{:03}", voice.id)
        } else {
            voice.name.clone()
        },
        tier: final_tier,
        sample_rate_hz,
        atk_ms,
        loop_ms,
        pcm_i8,
        sample_entry,
        patch_fitted,
        voice2,
        lsd_fallback_db: None,
        lsd_no_filter_db,
        lsd_fitted_db: final_lsd,
        opna_audio,
        tsc_fallback_audio: None,
        tsc_fitted_audio,
    }
}

/// Top-level voice fitter:
/// - Automatically routes `ALG=4` sustained detuned 2-carrier voices (`orc1 / orc2 / orc004`)
///   to Pattern A (`fit_alg4_dual_voice`: 2 tiny detuned voices + 1-voice fallback)
/// - Routes `ALG != 4` voices with slow sustain swell (`brs1`) to Pattern B1 (LFO AM)
/// - Routes `ALG != 4` detuned sustained voices (`v085`) to Pattern B2 (envelope-frozen seamless loop)
/// - Routes fast percussive voices (`cowb`) to Tier 3 one-shot
/// Returns `true` if any active FM modulator operator has a slow attack (`AR <= 10`, `TL < 60`),
/// indicating a slow timbral/filter swell (e.g. `@103 efc001` in *The Super Shinobi*).
pub fn has_slow_mod_swell(voice: &MucomVoice) -> bool {
    let mod_indices: &[usize] = match voice.alg {
        0..=3 => &[0, 1, 2],
        4 => &[0, 1],
        5 | 6 => &[0],
        _ => &[],
    };
    mod_indices
        .iter()
        .any(|&idx| voice.ops[idx].ar <= 10 && voice.ops[idx].tl < 60)
}

pub fn fit_opna_voice(
    voice: &MucomVoice,
    midi_note: u8,
    hold_sec: f64,
    release_sec: f64,
    forced_tier: Option<SampleTier>,
) -> FittedVoice {
    if forced_tier.is_none() && voice.alg == 4 {
        // Check if both carriers have different DT (detuned 2-carrier pad/strings like orc1/orc2/orc004)
        // and sustain (not a short decaying bell/pluck like p_bell / 7thv03)
        let c0_dt = voice.ops[2].dt;
        let c1_dt = voice.ops[3].dt;
        let sustains = voice.ops[2].sl < 8 && voice.ops[3].sl < 8 && voice.ops[2].sr <= 2;
        if c0_dt != c1_dt && sustains {
            return fit_alg4_dual_voice(voice, midi_note, hold_sec, release_sec);
        }
    }
    fit_single_voice_inner(voice, midi_note, hold_sec, release_sec, forced_tier, 390.0, true)
}
