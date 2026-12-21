//! `spc2tsc`: Convert SNES SPC700 (`.spc`) BRR samples, loops, ADSR envelopes,
//! and S-DSP echo settings into playable TSC-16 `.tscbank` / `.tscpatch` files.
//!
//! Usage:
//!   cargo run -p spc2tsc -- <input.spc> [-o output.tscbank] [--patches-dir dir] [--no-autopitch]

mod midi;
mod trace;

use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use tsc_ui::bank::{
    MidiChannelConfig, PatchParams, PatchReverb, PatchSet, StandalonePatch, StandaloneSample,
};

const SPC_HEADER_MAGIC: &[u8] = b"SNES-SPC700 Sound File Data";
const SPC_ARAM_OFFSET: usize = 0x100;
const SPC_ARAM_SIZE: usize = 0x10000;
const SPC_DSP_OFFSET: usize = 0x10100;
const SPC_DSP_SIZE: usize = 0x80;
const SPC_MIN_SIZE: usize = SPC_DSP_OFFSET + SPC_DSP_SIZE;
pub(crate) const SDSP_NATIVE_RATE: u32 = 32_000;

#[derive(Debug, Clone)]
pub(crate) struct DecodedBrr {
    pub(crate) samples: Vec<i16>,
    pub(crate) loop_enabled: bool,
    pub(crate) loop_start: u32,
    pub(crate) start_addr: u16,
    pub(crate) loop_addr: u16,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct VoiceHint {
    pub(crate) adsr1: u8,
    pub(crate) adsr2: u8,
    pub(crate) echo_on: bool,
    pub(crate) pan: i8,
}

fn clamp_i16(v: i32) -> i32 {
    v.clamp(-32768, 32767)
}

/// Authentic SNES S-DSP 15-bit wraparound clipping used in BRR filter feedback.
fn clip_brr(v: i32) -> i32 {
    let clamped = clamp_i16(v);
    // S-DSP clamps to 16-bit signed then wraps to 15-bit signed (bit 14 sign-extended)
    ((clamped << 17) >> 17) as i32
}

/// Decode a single BRR sample from 64 KB ARAM starting at `start_addr`.
pub(crate) fn decode_brr(
    aram: &[u8; SPC_ARAM_SIZE],
    start_addr: u16,
    loop_addr: u16,
) -> Option<DecodedBrr> {
    if start_addr == 0 {
        return None;
    }

    let mut samples = Vec::new();
    let mut addr = start_addr as usize;
    let mut p1: i32 = 0;
    let mut p2: i32 = 0;
    let mut loop_start: Option<u32> = None;
    let mut loop_enabled = false;
    let mut seen_blocks = HashSet::new();

    // Hard cap at 4096 blocks (65,536 samples = ~2.0s @ 32 kHz)
    for _ in 0..4096 {
        if !seen_blocks.insert(addr) {
            return None;
        }
        if addr == loop_addr as usize {
            loop_start = Some(samples.len() as u32);
        }

        let hdr = aram[addr];
        let shift = (hdr >> 4) & 0x0F;
        let filter = (hdr >> 2) & 0x03;
        let flag_loop = (hdr & 0x02) != 0;
        let flag_end = (hdr & 0x01) != 0;

        for b in 0..8usize {
            let byte = aram[(addr + 1 + b) & 0xFFFF];
            for nib_idx in 0..2 {
                let raw = if nib_idx == 0 {
                    (byte >> 4) & 0x0F
                } else {
                    byte & 0x0F
                };
                let signed = if raw >= 8 {
                    (raw as i32) - 16
                } else {
                    raw as i32
                };

                let mut s = if shift <= 12 {
                    (signed << shift) >> 1
                } else {
                    // S-DSP invalid shift 13..15 behavior: -2048 or 0
                    if signed < 0 { -2048 } else { 0 }
                };

                match filter {
                    0 => {}
                    1 => {
                        s += p1 + ((-p1) >> 4);
                    }
                    2 => {
                        s += (p1 << 1) + ((-((p1 << 1) + p1)) >> 5) - p2 + (p2 >> 4);
                    }
                    3 => {
                        s += (p1 << 1) + ((-(p1 + (p1 << 2) + (p1 << 3))) >> 6) - p2
                            + (((p2 << 1) + p2) >> 4);
                    }
                    _ => {}
                }

                let out = clip_brr(s);
                p2 = p1;
                p1 = out;
                // S-DSP shifts 15-bit BRR output left by 1 into 16-bit PCM
                samples.push((out << 1).clamp(-32768, 32767) as i16);
            }
        }

        addr = (addr + 9) & 0xFFFF;
        if flag_end {
            loop_enabled = flag_loop;
            break;
        }
    }

    if samples.len() < 16 {
        return None;
    }

    // Reject completely silent or degenerate garbage slots
    let peak = samples.iter().map(|&s| (s as i32).abs()).max().unwrap_or(0);
    if peak < 128 {
        return None;
    }

    let ls = if loop_enabled {
        match loop_start {
            Some(ls) if (ls as usize) < samples.len() => ls,
            _ => {
                // Loop bit set but loop_addr was not on a visited block boundary: treat as one-shot
                loop_enabled = false;
                0
            }
        }
    } else {
        0
    };

    Some(DecodedBrr {
        samples,
        loop_enabled,
        loop_start: ls,
        start_addr,
        loop_addr,
    })
}

/// Estimate MIDI `(root_note, fine_cents)` for a looped sample at 32 kHz via autocorrelation.
pub(crate) fn estimate_loop_pitch(samples: &[i16], loop_start: usize) -> Option<(u8, i16)> {
    let region = &samples[loop_start..];
    let len = region.len();
    if len < 16 {
        return None;
    }

    // Remove DC mean from loop region
    let mean: f64 = region.iter().map(|&s| s as f64).sum::<f64>() / len as f64;
    let x: Vec<f64> = region.iter().map(|&s| s as f64 - mean).collect();
    let energy: f64 = x.iter().map(|&v| v * v).sum();
    if energy < 1e-3 {
        return None;
    }

    // Short single-cycle loops (16..=256 samples): check if the loop itself is 1 or N cycles
    let max_lag = len.min(1024);
    let min_lag = 16usize.min(len);

    // Circular autocorrelation over the loop region (exact for looped waves!)
    let mut best_lag = 0usize;
    let mut best_corr = -1.0f64;

    // First look for the shortest lag with very strong periodicity (>= 0.85) so we don't pick 2x/3x period
    let mut corrs = vec![0.0f64; max_lag + 1];
    for lag in min_lag..=max_lag {
        let mut num = 0.0f64;
        for i in 0..len {
            num += x[i] * x[(i + lag) % len];
        }
        let c = num / energy;
        corrs[lag] = c;
        if c > best_corr {
            best_corr = c;
            best_lag = lag;
        }
    }

    if best_corr < 0.45 || best_lag == 0 {
        return None;
    }

    // Prefer the earliest local peak that reaches >= 92% of the global maximum correlation
    let threshold = (best_corr * 0.92).max(0.75);
    for lag in (min_lag + 1)..max_lag {
        if corrs[lag] >= threshold && corrs[lag] >= corrs[lag - 1] && corrs[lag] >= corrs[lag + 1] {
            best_lag = lag;
            break;
        }
    }

    // Parabolic interpolation around best_lag for sub-sample accuracy
    let period = if best_lag > min_lag && best_lag < max_lag {
        let y0 = corrs[best_lag - 1];
        let y1 = corrs[best_lag];
        let y2 = corrs[best_lag + 1];
        let denom = y0 - 2.0 * y1 + y2;
        if denom.abs() > 1e-9 {
            best_lag as f64 + 0.5 * (y0 - y2) / denom
        } else {
            best_lag as f64
        }
    } else {
        best_lag as f64
    };

    let freq = (SDSP_NATIVE_RATE as f64) / period;
    if !(20.0..=8000.0).contains(&freq) {
        return None;
    }

    let midi_f = 69.0 + 12.0 * (freq / 440.0).log2();
    let root = midi_f.round().clamp(0.0, 127.0) as u8;
    let fine = ((midi_f - root as f64) * 100.0)
        .round()
        .clamp(-100.0, 100.0) as i16;
    Some((root, fine))
}

/// Map S-DSP Echo registers (`EFB`, `EDL`, `EVOL_L/R`) to TSC-16 `PatchReverb`.
fn extract_sdsp_reverb(dsp: &[u8; SPC_DSP_SIZE]) -> PatchReverb {
    let evol_l = (dsp[0x2C] as i8).unsigned_abs();
    let evol_r = (dsp[0x3C] as i8).unsigned_abs();
    let evol = evol_l.max(evol_r).min(127);
    let efb = (dsp[0x0D] as i8).unsigned_abs().min(127);
    let edl = dsp[0x7D] & 0x0F; // 0..15 -> 0..240 ms

    let level = ((evol as u32 * 96) / 127).min(127) as u8;
    let time = ((efb as u32 * 100) / 127).clamp(24, 110) as u8;
    let predly = ((edl as u32) * 16).min(100) as u8;
    PatchReverb {
        level,
        time,
        damp: 40,
        predly,
    }
}

/// SNES S-DSP envelope counter periods (in 32 kHz samples) for rate index `0..=31`.
const SDSP_RATE_PERIOD: [u16; 32] = [
    0, 2048, 1536, 1280, 1024, 768, 640, 512, 384, 320, 256, 192, 160, 128, 96, 80, 64, 48, 40,
    32, 24, 20, 16, 12, 10, 8, 6, 5, 4, 3, 2, 1,
];

/// TSC-16 EG time table (in 32-sample control blocks @ 1500 blocks/sec), matching `tsc-synth`.
const TSC_EGT: [u32; 128] = [
    0, 2, 2, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 10, 11, 12, 13, 14, 16,
    17, 19, 20, 22, 24, 26, 29, 31, 34, 37, 40, 44, 48, 52, 57, 62, 68, 74, 81, 88, 96, 105, 114,
    124, 136, 148, 161, 176, 192, 209, 228, 249, 272, 296, 323, 352, 384, 419, 457, 498, 543, 592,
    646, 704, 768, 838, 913, 996, 1086, 1184, 1292, 1409, 1536, 1675, 1827, 1992, 2172, 2369,
    2583, 2817, 3072, 3350, 3653, 3984, 4344, 4738, 5166, 5634, 6144, 6700, 7306, 7968, 8689,
    9475, 10333, 11268, 12288, 13400, 14613, 15936, 17378, 18951, 20666, 22536, 24576, 26800,
    29226, 31871, 34756, 37901, 41332, 45073, 49152, 53601, 58452, 63742, 69511, 75803, 82663,
];

/// Map a duration in seconds to the nearest TSC-16 `eg_time` parameter (`0..=127`).
fn secs_to_egt(secs: f64) -> u8 {
    if secs <= 0.0005 {
        return 0;
    }
    let target = secs * 1500.0;
    let mut best_idx = 1u8;
    let mut best_err = f64::INFINITY;
    for (i, &blocks) in TSC_EGT.iter().enumerate().skip(1) {
        let err = ((blocks as f64) - target).abs();
        if err < best_err {
            best_err = err;
            best_idx = i as u8;
        }
    }
    best_idx
}

/// Map S-DSP `ADSR1/2` to TSC-16 `PatchParams` using exact S-DSP counter rates and
/// TSC-16's 96 dB logarithmic EG0 attenuation curve.
pub(crate) fn build_patch_params(loop_enabled: bool, hint: Option<VoiceHint>) -> PatchParams {
    let mut params = PatchParams {
        level: 8,
        send: if hint.map(|h| h.echo_on).unwrap_or(true) {
            56
        } else {
            0
        },
        pan: hint.map(|h| h.pan).unwrap_or(0),
        ..PatchParams::default()
    };

    if let Some(h) = hint {
        if (h.adsr1 & 0x80) != 0 {
            let ar = (h.adsr1 & 0x0F) as usize; // 0..15 (15 = instant)
            let dr = ((h.adsr1 >> 4) & 0x07) as usize; // 0..7
            let sl = ((h.adsr2 >> 5) & 0x07) as usize; // 0..7 (7 = 8/8 full sustain)
            let sr = (h.adsr2 & 0x1F) as usize; // 0..31 (0 = infinite sustain)

            // Attack: S-DSP ramps linearly in amplitude (64 steps of +32 / 2047), which
            // reaches -14 dB by 20% and -6 dB by 50% of the attack duration. Because TSC-16's
            // EG0 ramps linearly in dB (-96..0 dB), starting from level 0 wastes 75% of the
            // attack time climbing out of silence. Start non-instant attacks at level 88
            // (-30 dB, click-free) with 0.65x duration to match S-DSP's perceived swell.
            let (atk, atk_start_lvl) = if ar == 15 {
                (0u8, 0i8)
            } else {
                let secs = 64.0 * (SDSP_RATE_PERIOD[ar * 2 + 1] as f64) / (SDSP_NATIVE_RATE as f64);
                (secs_to_egt(secs * 0.65), 88i8)
            };

            // Sustain level: linear (sl+1)/8 mapped to TSC-16's 96 dB (16 halvings) EG0 scale
            let sl_lin = (sl + 1) as f64 / 8.0;
            let sus_lvl = (127.0 + (127.0 / 16.0) * sl_lin.log2())
                .round()
                .clamp(0.0, 127.0) as i8;

            // Decay1: exponential (255/256 per tick) from 1.0 down to (sl+1)/8
            let dec = if sl == 7 {
                0
            } else {
                let ticks = -sl_lin.ln() / (256.0_f64 / 255.0).ln();
                let secs =
                    ticks * (SDSP_RATE_PERIOD[dr * 2 + 16] as f64) / (SDSP_NATIVE_RATE as f64);
                secs_to_egt(secs)
            };

            // Decay2 (Sustain Rate): exponential decay from sus_lvl all the way down to 0 (-96 dB)
            let (sus_decay_t, sus_end_lvl) = if sr == 0 {
                (0u8, sus_lvl)
            } else {
                // ln(65536) / ln(256/255) = 2832.1 ticks for full 96 dB decay
                let ticks_full = 2832.1 * (sus_lvl as f64 / 127.0);
                let secs = ticks_full * (SDSP_RATE_PERIOD[sr] as f64) / (SDSP_NATIVE_RATE as f64);
                (secs_to_egt(secs), 0i8)
            };

            // S-DSP KOF release is a fixed ~8 ms linear fade (~12 blocks -> EGT[25] = 12)
            let rel = 25u8;

            params.eg_time[0] = [0, atk, dec, sus_decay_t, rel];
            params.eg_level[0] = [atk_start_lvl, 127, sus_lvl, sus_end_lvl, 0];
            return params;
        }
    }

    if !loop_enabled {
        // One-shot without live ADSR hint: no Volume EG so it plays cleanly to sample end
        params.slot_eg = [3; 4];
        params.slot_dest = [0; 4];
        params.slot_depth = [0; 4];
        return params;
    }

    // Default clean looped instrument envelope
    params.eg_time[0] = [0, 0, 0, 0, 25];
    params.eg_level[0] = [0, 127, 127, 127, 0];
    params
}

fn read_ascii_trimmed(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end])
        .trim()
        .chars()
        .filter(|c| c.is_ascii_graphic() || *c == ' ')
        .collect::<String>()
        .trim()
        .to_string()
}

/// Return the ARAM address immediately after the BRR sample starting at `start_addr`
/// (i.e. one past its END-flagged block), or `None` if no END block is reached.
fn brr_end_addr(aram: &[u8; SPC_ARAM_SIZE], start_addr: u16) -> Option<u16> {
    let mut addr = start_addr as usize;
    for _ in 0..4096 {
        let hdr = aram[addr];
        addr = (addr + 9) & 0xFFFF;
        if (hdr & 0x01) != 0 {
            return Some(addr as u16);
        }
    }
    None
}

/// One instrument extracted from a single `.spc` dump.
#[derive(Debug, Clone)]
struct ExtractedPatch {
    srcn: u8,
    patch: StandalonePatch,
    /// Whether `patch.params` were derived from a live S-DSP voice (ADSR / pan / echo).
    has_hint: bool,
}

/// All instruments extracted from a single `.spc` dump.
#[derive(Debug, Clone)]
struct ExtractedSpc {
    title: String,
    dir_page: u8,
    reverb: PatchReverb,
    patches: Vec<ExtractedPatch>,
    log_lines: Vec<String>,
}

/// Extract every valid BRR instrument referenced by the S-DSP sample directory.
///
/// With `contiguous_dir`, the directory is walked from SRCN 0 and stops at the first entry
/// whose start address does not immediately follow the previous sample's END block. Many
/// sound drivers load the instrument set as one contiguous blob, so this cleanly rejects
/// stale pointers left over from previously played songs and random data past the table.
fn extract_spc(
    data: &[u8],
    base_name: &str,
    autopitch: bool,
    contiguous_dir: bool,
) -> Result<ExtractedSpc, String> {
    if data.len() < SPC_MIN_SIZE {
        return Err(format!(
            "File too small for SPC700 dump ({} bytes, need >= {})",
            data.len(),
            SPC_MIN_SIZE
        ));
    }
    if !data.starts_with(SPC_HEADER_MAGIC) {
        return Err("Missing 'SNES-SPC700 Sound File Data' header".to_string());
    }

    let song_title = read_ascii_trimmed(&data[0x2E..0x4E]);
    let title = if !song_title.is_empty() {
        song_title
    } else {
        base_name.to_string()
    };

    let mut aram = [0u8; SPC_ARAM_SIZE];
    aram.copy_from_slice(&data[SPC_ARAM_OFFSET..SPC_ARAM_OFFSET + SPC_ARAM_SIZE]);
    let mut dsp = [0u8; SPC_DSP_SIZE];
    dsp.copy_from_slice(&data[SPC_DSP_OFFSET..SPC_DSP_OFFSET + SPC_DSP_SIZE]);

    let reverb = extract_sdsp_reverb(&dsp);
    let eon = dsp[0x4D];

    // Collect voice hints per SRCN from active/configured S-DSP voices 0..7
    let mut voice_hints: HashMap<u8, VoiceHint> = HashMap::new();
    for v in 0..8usize {
        let base = v * 0x10;
        let vl = (dsp[base] as i8) as i32;
        let vr = (dsp[base + 1] as i8) as i32;
        let srcn = dsp[base + 4];
        let adsr1 = dsp[base + 5];
        let adsr2 = dsp[base + 6];
        let sum = vl.abs() + vr.abs();
        let pan = if sum > 0 {
            (((vr.abs() - vl.abs()) * 63) / sum).clamp(-64, 63) as i8
        } else {
            0
        };
        voice_hints.entry(srcn).or_insert(VoiceHint {
            adsr1,
            adsr2,
            echo_on: (eon & (1 << v)) != 0,
            pan,
        });
    }

    let dir_page = dsp[0x5D];
    let dir_base = (dir_page as usize) << 8;

    let mut seen_addrs: HashSet<(u16, u16)> = HashSet::new();
    let mut patches: Vec<ExtractedPatch> = Vec::new();
    let mut log_lines: Vec<String> = Vec::new();
    let mut expected_start: Option<u16> = None;

    for srcn in 0..=255u8 {
        let entry_off = (dir_base + (srcn as usize) * 4) & 0xFFFF;
        let start_addr = u16::from_le_bytes([aram[entry_off], aram[(entry_off + 1) & 0xFFFF]]);
        let loop_addr = u16::from_le_bytes([
            aram[(entry_off + 2) & 0xFFFF],
            aram[(entry_off + 3) & 0xFFFF],
        ]);

        if contiguous_dir {
            if start_addr == 0 || start_addr == 0xFFFF {
                break;
            }
            if expected_start.is_some_and(|e| e != start_addr) {
                break;
            }
            let Some(end) = brr_end_addr(&aram, start_addr) else {
                break;
            };
            expected_start = Some(end);
        }

        // Skip empty/uninitialized entries or pointers inside the directory itself
        if start_addr == 0 || start_addr == 0xFFFF || !seen_addrs.insert((start_addr, loop_addr)) {
            continue;
        }

        let Some(brr) = decode_brr(&aram, start_addr, loop_addr) else {
            continue;
        };

        let (root_note, fine_cents) = if autopitch && brr.loop_enabled {
            estimate_loop_pitch(&brr.samples, brr.loop_start as usize).unwrap_or((69, 0))
        } else {
            (69, 0)
        };

        let mut pcm = Vec::with_capacity(brr.samples.len() * 2);
        for &s in &brr.samples {
            pcm.extend_from_slice(&s.to_le_bytes());
        }

        let hint = voice_hints.get(&srcn).copied();
        let kind = if brr.loop_enabled { "Loop" } else { "1Shot" };
        let patch_name = format!("SPC {:02X} {kind}", srcn);
        let smpl_name = format!("BRR_{srcn:02X}");

        let sample = StandaloneSample {
            name: smpl_name,
            pcm,
            is_16bit: true,
            loop_enabled: brr.loop_enabled,
            ping_pong: false,
            start: 0,
            loop_start: brr.loop_start,
            loop_end: brr.samples.len() as u32,
            source_rate: SDSP_NATIVE_RATE,
            root_note,
            fine_cents,
            pack_16bit: None,
            pack_rate: None,
        };

        let params = build_patch_params(brr.loop_enabled, hint);
        log_lines.push(format!(
            "  #{:03} SRCN={srcn:02X} @${:04X}/${:04X}  {:>5} smpl ({:>4.1} KB)  {:<5}  loop={}  root=N{root_note}({fine_cents:+}c){}",
            patches.len(),
            brr.start_addr,
            brr.loop_addr,
            brr.samples.len(),
            (brr.samples.len() * 2) as f32 / 1024.0,
            kind,
            brr.loop_start,
            if hint.is_some() { "  [DSP voice]" } else { "" }
        ));

        patches.push(ExtractedPatch {
            srcn,
            patch: StandalonePatch {
                name: patch_name,
                builtin_sample: None,
                use_noise: false,
                params,
                sample: Some(sample),
                fm_mod: None,
                reverb,
            },
            has_hint: hint.is_some(),
        });
    }

    if patches.is_empty() {
        return Err(format!(
            "No valid BRR samples found in DIR page 0x{dir_page:02X}"
        ));
    }

    log_lines.insert(
        0,
        format!(
            "SPC '{title}' (DIR=0x{dir_page:02X}, Echo lvl={} time={} pre={}ms): extracted {} BRR samples",
            reverb.level,
            reverb.time,
            reverb.predly,
            patches.len()
        ),
    );

    Ok(ExtractedSpc {
        title,
        dir_page,
        reverb,
        patches,
        log_lines,
    })
}

/// Build a `PatchSet` (`BANK 0`) whose first 64 slots hold the extracted patches.
fn build_patch_set(pool: Vec<StandalonePatch>, reverb: PatchReverb) -> PatchSet {
    let mut patches: Vec<Option<StandalonePatch>> = vec![None; 64];
    for (i, p) in pool.into_iter().take(64).enumerate() {
        patches[i] = Some(p);
    }

    let mut midi_channels = [MidiChannelConfig::default(); 16];
    midi_channels[0] = MidiChannelConfig {
        enabled: true,
        fm_2op: false,
        polyphony: 8,
        program: 0,
    };

    PatchSet {
        patches,
        master_vol: 127,
        rev_level: reverb.level,
        rev_time: reverb.time,
        rev_damp: reverb.damp,
        rev_predly: reverb.predly,
        midi_channels,
    }
}

#[cfg(test)]
fn convert_spc_bytes(
    data: &[u8],
    base_name: &str,
    autopitch: bool,
) -> Result<(PatchSet, Vec<String>), String> {
    let spc = extract_spc(data, base_name, autopitch, false)?;
    let pool = spc.patches.into_iter().map(|p| p.patch).collect();
    Ok((build_patch_set(pool, spc.reverb), spc.log_lines))
}

/// Identity of a waveform for cross-song de-duplication.
fn sample_key(p: &StandalonePatch) -> Option<(Vec<u8>, bool, u32)> {
    p.sample
        .as_ref()
        .map(|s| (s.pcm.clone(), s.loop_enabled, s.loop_start))
}

/// Merge instruments from several `.spc` dumps into one de-duplicated bank.
///
/// Identical waveforms (same PCM and loop point) are kept once, named after the first song
/// that uses them. If the first occurrence had no live S-DSP voice to read ADSR / pan / echo
/// from, the parameters are taken from the first later song that does.
fn merge_spcs(spcs: Vec<ExtractedSpc>) -> (PatchSet, Vec<String>) {
    let mut pool: Vec<StandalonePatch> = Vec::new();
    let mut hinted: Vec<bool> = Vec::new();
    let mut users: Vec<Vec<String>> = Vec::new();
    let mut songs: Vec<HashSet<usize>> = Vec::new();
    let mut srcns: Vec<u8> = Vec::new();
    let mut index: HashMap<(Vec<u8>, bool, u32), usize> = HashMap::new();
    let mut log_lines = Vec::new();

    let bank_reverb = spcs
        .iter()
        .map(|s| s.reverb)
        .find(|r| r.level > 0)
        .unwrap_or_else(|| spcs[0].reverb);
    let song_count = spcs.len();

    for (song_idx, spc) in spcs.into_iter().enumerate() {
        let mut new_count = 0;
        for ep in spc.patches {
            let Some(key) = sample_key(&ep.patch) else {
                continue;
            };
            let user = format!("{:02}:{:02X}", song_idx + 1, ep.srcn);
            if let Some(&idx) = index.get(&key) {
                if !hinted[idx] && ep.has_hint {
                    pool[idx].params = ep.patch.params;
                    pool[idx].reverb = ep.patch.reverb;
                    hinted[idx] = true;
                }
                users[idx].push(user);
                songs[idx].insert(song_idx);
                continue;
            }
            let mut patch = ep.patch;
            patch.name = format!("{} {:02X}", spc.title, ep.srcn);
            if let Some(s) = patch.sample.as_mut() {
                s.name = format!("{}_{:02X}", spc.title.replace(' ', "_"), ep.srcn);
            }
            index.insert(key, pool.len());
            pool.push(patch);
            hinted.push(ep.has_hint);
            users.push(vec![user]);
            songs.push(HashSet::from([song_idx]));
            srcns.push(ep.srcn);
            new_count += 1;
        }
        log_lines.push(format!(
            "[{:02}] '{}' (DIR=0x{:02X}): +{new_count} new",
            song_idx + 1,
            spc.title,
            spc.dir_page
        ));
    }

    // Instruments shared by every input are the driver's resident set: name them as such.
    for (i, p) in pool.iter_mut().enumerate() {
        if song_count > 1 && songs[i].len() == song_count {
            p.name = format!("Common {:02X}", srcns[i]);
            if let Some(s) = p.sample.as_mut() {
                s.name = format!("Common_{:02X}", srcns[i]);
            }
        }
    }

    log_lines.push(format!("Merged pool: {} unique instruments", pool.len()));
    for (i, p) in pool.iter().enumerate() {
        let s = p.sample.as_ref().expect("merged patches have samples");
        log_lines.push(format!(
            "  #{i:03} {:<28} {:>5} smpl  {:<5}  root=N{}({:+}c){}  used by {}",
            p.name,
            s.sample_count(),
            if s.loop_enabled { "Loop" } else { "1Shot" },
            s.root_note,
            s.fine_cents,
            if hinted[i] { "  [DSP voice]" } else { "" },
            users[i].join(" ")
        ));
    }
    if pool.len() > 64 {
        log_lines.push(format!(
            "Warning: {} instruments exceed the 64 PATCH SET slots; extra ones stay in the pool only",
            pool.len()
        ));
    }

    (build_patch_set(pool, bank_reverb), log_lines)
}

fn print_usage() {
    eprintln!(
        "Usage: spc2tsc <input.spc>... [-o output.tscbank] [--bnk output.bnk] [--midi output.mid | --midi-dir dir | --split-banks dir] [--smf-format 0|1] [--duration secs] [--patches-dir dir] [--no-autopitch] [--contiguous-dir]\n\
         \n\
         Multiple inputs are merged into one bank with identical waveforms de-duplicated.\n\
         --bnk, -b <out.bnk>   also export M-VAVE FM-1 TSC16.BNK binary image\n\
         --midi, -m <out.mid>  trace SPC700 playback and emit paired SMF (.mid) + .tscbank\n\
         --midi-dir <dir>      trace multiple SPCs into ONE shared bank + <dir>/<name>.mid per song\n\
         --split-banks <dir>   auto-pack SPCs into minimal non-overflow banks (<dir>/bank01/TSC16.BNK + .mid)\n\
         --smf-format <0|1>    SMF format: 0 (single-track, default) or 1 (multi-track)\n\
         --duration, -d <sec>  trace duration in seconds (default: ID666 tag or 120s)\n\
         --contiguous-dir      only accept directory entries laid out back-to-back from SRCN 0\n\
         \x20                     (rejects stale pointers left by previously loaded songs)"
    );
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        print_usage();
        std::process::exit(if args.is_empty() { 1 } else { 0 });
    }

    let mut inputs: Vec<PathBuf> = Vec::new();
    let mut output: Option<PathBuf> = None;
    let mut bnk_output: Option<PathBuf> = None;
    let mut midi_output: Option<PathBuf> = None;
    let mut midi_dir: Option<PathBuf> = None;
    let mut split_banks_dir: Option<PathBuf> = None;
    let mut smf_format: u8 = 0;
    let mut duration_secs: Option<f64> = None;
    let mut patches_dir: Option<PathBuf> = None;
    let mut autopitch = true;
    let mut contiguous_dir = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--output" => {
                i += 1;
                if i < args.len() {
                    output = Some(PathBuf::from(&args[i]));
                }
            }
            "-b" | "--bnk" => {
                i += 1;
                if i < args.len() {
                    bnk_output = Some(PathBuf::from(&args[i]));
                }
            }
            "-m" | "--midi" => {
                i += 1;
                if i < args.len() {
                    midi_output = Some(PathBuf::from(&args[i]));
                }
            }
            "--midi-dir" => {
                i += 1;
                if i < args.len() {
                    midi_dir = Some(PathBuf::from(&args[i]));
                }
            }
            "--split-banks" => {
                i += 1;
                if i < args.len() {
                    split_banks_dir = Some(PathBuf::from(&args[i]));
                }
            }
            "--smf-format" => {
                i += 1;
                if i < args.len() {
                    match args[i].parse::<u8>() {
                        Ok(f @ (0 | 1)) => smf_format = f,
                        _ => {
                            eprintln!("Invalid --smf-format value (expected 0 or 1): {}", args[i]);
                            std::process::exit(1);
                        }
                    }
                }
            }
            "-d" | "--duration" => {
                i += 1;
                if i < args.len() {
                    match args[i].parse::<f64>() {
                        Ok(s) if s > 0.0 => duration_secs = Some(s),
                        _ => {
                            eprintln!("Invalid --duration value: {}", args[i]);
                            std::process::exit(1);
                        }
                    }
                }
            }
            "--patches-dir" => {
                i += 1;
                if i < args.len() {
                    patches_dir = Some(PathBuf::from(&args[i]));
                }
            }
            "--no-autopitch" => {
                autopitch = false;
            }
            "--contiguous-dir" => {
                contiguous_dir = true;
            }
            s if !s.starts_with('-') => {
                inputs.push(PathBuf::from(s));
            }
            other => {
                eprintln!("Unknown argument: {other}");
                print_usage();
                std::process::exit(1);
            }
        }
        i += 1;
    }

    if inputs.is_empty() {
        print_usage();
        std::process::exit(1);
    }

    if let Some(root_dir) = split_banks_dir {
        let mut traced: Vec<(trace::SpcTrace, String, String)> = Vec::with_capacity(inputs.len());
        for in_path in &inputs {
            let stem = in_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("spc")
                .to_string();
            let bytes = match fs::read(in_path) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("Failed to read {}: {e}", in_path.display());
                    std::process::exit(1);
                }
            };
            if bytes.len() < SPC_MIN_SIZE || !bytes.starts_with(SPC_HEADER_MAGIC) {
                eprintln!("Invalid SPC file: {}", in_path.display());
                std::process::exit(1);
            }
            let song_title = read_ascii_trimmed(&bytes[0x2E..0x4E]);
            let title = if !song_title.is_empty() {
                song_title
            } else {
                stem.clone()
            };
            let dur = duration_secs
                .or_else(|| trace::parse_id666_duration_secs(&bytes).map(|s| s as f64))
                .unwrap_or(120.0);
            let spc_trace = match trace::trace_spc(&bytes, dur) {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("Trace error in {}: {e}", in_path.display());
                    std::process::exit(1);
                }
            };
            traced.push((spc_trace, title, stem));
        }

        let song_refs: Vec<(&trace::SpcTrace, &str)> = traced
            .iter()
            .map(|(tr, title, _)| (tr, title.as_str()))
            .collect();
        let banks = match midi::split_songs_into_banks(&song_refs, autopitch, smf_format) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("Bank split error: {e}");
                std::process::exit(1);
            }
        };

        println!(
            "Packed {} SPC songs into {} non-overflow banks under {}:",
            traced.len(),
            banks.len(),
            root_dir.display()
        );
        for (bi, (indices, set, smfs, _logs)) in banks.into_iter().enumerate() {
            let bank_name = format!("bank{:02}", bi + 1);
            let bdir = root_dir.join(&bank_name);
            if let Err(e) = fs::create_dir_all(&bdir) {
                eprintln!("Failed to create {}: {e}", bdir.display());
                std::process::exit(1);
            }
            let packed = set.pack();
            let (bnk_bytes, _) = set.to_fm1_bnk_bytes();
            let bnk_path = bdir.join("TSC16.BNK");
            let tscbank_path = bdir.join(format!("{bank_name}.tscbank"));
            if let Err(e) = fs::write(&bnk_path, &bnk_bytes) {
                eprintln!("Failed to write {}: {e}", bnk_path.display());
                std::process::exit(1);
            }
            let json = serde_json::to_string_pretty(&set).expect("serialize PatchSet");
            if let Err(e) = fs::write(&tscbank_path, json) {
                eprintln!("Failed to write {}: {e}", tscbank_path.display());
                std::process::exit(1);
            }
            let mut stems = Vec::with_capacity(indices.len());
            for (song_idx, smf) in indices.into_iter().zip(smfs) {
                let stem = &traced[song_idx].2;
                let mid_path = bdir.join(format!("{stem}.mid"));
                if let Err(e) = fs::write(&mid_path, &smf) {
                    eprintln!("Failed to write {}: {e}", mid_path.display());
                    std::process::exit(1);
                }
                stems.push(stem.as_str());
            }
            println!(
                "  {bank_name}: {:>2} songs | {:>5.1}/256.0 KB PCM | {:>2}/240 smpl | {:>2}/64 patches{}{} | {}",
                stems.len(),
                packed.used_pcm_bytes as f32 / 1024.0,
                packed.used_samples,
                packed.used_patches,
                if packed.overflow_pcm { " [PCM OVF]" } else { "" },
                if packed.overflow_samples { " [SMPL OVF]" } else { "" },
                stems.join(", ")
            );
        }
        return;
    }

    let out_path = output.unwrap_or_else(|| inputs[0].with_extension("tscbank"));

    let (set, logs, smf_outputs): (PatchSet, Vec<String>, Vec<(PathBuf, Vec<u8>)>) =
        if midi_output.is_some() || midi_dir.is_some() {
            let mut traced: Vec<(trace::SpcTrace, String, PathBuf)> =
                Vec::with_capacity(inputs.len());
            let dir_target = if let Some(d) = midi_dir.as_ref() {
                Some(d.clone())
            } else if inputs.len() > 1 {
                midi_output.clone()
            } else {
                None
            };
            if let Some(dir) = &dir_target {
                if let Err(e) = fs::create_dir_all(dir) {
                    eprintln!("Failed to create {}: {e}", dir.display());
                    std::process::exit(1);
                }
            }

            for in_path in &inputs {
                let stem = in_path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("spc");
                let bytes = match fs::read(in_path) {
                    Ok(b) => b,
                    Err(e) => {
                        eprintln!("Failed to read {}: {e}", in_path.display());
                        std::process::exit(1);
                    }
                };
                if bytes.len() < SPC_MIN_SIZE || !bytes.starts_with(SPC_HEADER_MAGIC) {
                    eprintln!("Invalid SPC file: {}", in_path.display());
                    std::process::exit(1);
                }
                let song_title = read_ascii_trimmed(&bytes[0x2E..0x4E]);
                let title = if !song_title.is_empty() {
                    song_title
                } else {
                    stem.to_string()
                };
                let dur = duration_secs
                    .or_else(|| trace::parse_id666_duration_secs(&bytes).map(|s| s as f64))
                    .unwrap_or(120.0);

                let spc_trace = match trace::trace_spc(&bytes, dur) {
                    Ok(t) => t,
                    Err(e) => {
                        eprintln!("Trace error in {}: {e}", in_path.display());
                        std::process::exit(1);
                    }
                };
                let smf_path = if let Some(dir) = &dir_target {
                    dir.join(format!("{stem}.mid"))
                } else {
                    midi_output
                        .clone()
                        .unwrap_or_else(|| in_path.with_extension("mid"))
                };
                traced.push((spc_trace, title, smf_path));
            }

            let song_refs: Vec<(&trace::SpcTrace, &str)> = traced
                .iter()
                .map(|(tr, title, _)| (tr, title.as_str()))
                .collect();
            let (set, smfs, logs) =
                match midi::build_merged_bank_and_midis(&song_refs, autopitch, smf_format) {
                Ok(res) => res,
                Err(e) => {
                    eprintln!("MIDI conversion error: {e}");
                    std::process::exit(1);
                }
            };
            let pairs = traced
                .into_iter()
                .zip(smfs)
                .map(|((_, _, path), bytes)| (path, bytes))
                .collect();
            (set, logs, pairs)
        } else {
            let mut spcs = Vec::with_capacity(inputs.len());
            for in_path in &inputs {
                let stem = in_path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("spc");
                let bytes = match fs::read(in_path) {
                    Ok(b) => b,
                    Err(e) => {
                        eprintln!("Failed to read {}: {e}", in_path.display());
                        std::process::exit(1);
                    }
                };
                match extract_spc(&bytes, stem, autopitch, contiguous_dir) {
                    Ok(spc) => spcs.push(spc),
                    Err(e) => {
                        eprintln!("Error in {}: {e}", in_path.display());
                        std::process::exit(1);
                    }
                }
            }

            let (set, logs) = if spcs.len() == 1 {
                let spc = spcs.pop().expect("one input");
                let pool = spc.patches.into_iter().map(|p| p.patch).collect();
                (build_patch_set(pool, spc.reverb), spc.log_lines)
            } else {
                merge_spcs(spcs)
            };
            (set, logs, Vec::new())
        };

    for line in &logs {
        println!("{line}");
    }

    let packed = set.pack();
    println!(
        "Packed chip memory: {:.1}/256.0 KB PCM, {}/240 samples, {}/64 patches{}{}",
        packed.used_pcm_bytes as f32 / 1024.0,
        packed.used_samples,
        packed.used_patches,
        if packed.overflow_pcm {
            " [PCM OVERFLOW]"
        } else {
            ""
        },
        if packed.overflow_samples {
            " [SAMPLE OVERFLOW]"
        } else {
            ""
        },
    );

    let json = serde_json::to_string_pretty(&set).expect("serialize PatchSet");
    if let Err(e) = fs::write(&out_path, json) {
        eprintln!("Failed to write {}: {e}", out_path.display());
        std::process::exit(1);
    }
    println!("Wrote {}", out_path.display());

    if let Some(bnk_path) = bnk_output {
        let (bnk_bytes, _) = set.to_fm1_bnk_bytes();
        if let Err(e) = fs::write(&bnk_path, &bnk_bytes) {
            eprintln!("Failed to write {}: {e}", bnk_path.display());
            std::process::exit(1);
        }
        println!(
            "Wrote {} ({} bytes, M-VAVE FM-1 TSC16.BNK)",
            bnk_path.display(),
            bnk_bytes.len()
        );
    }

    for (midi_path, smf) in smf_outputs {
        if let Err(e) = fs::write(&midi_path, &smf) {
            eprintln!("Failed to write {}: {e}", midi_path.display());
            std::process::exit(1);
        }
        println!("Wrote {} ({} bytes)", midi_path.display(), smf.len());
    }

    if let Some(dir) = patches_dir {
        if let Err(e) = fs::create_dir_all(&dir) {
            eprintln!("Failed to create {}: {e}", dir.display());
            std::process::exit(1);
        }
        let mut wrote = 0usize;
        for (idx, p) in set.patches.iter().enumerate() {
            let Some(p) = p else { continue };
            let fname = format!(
                "{idx:03}_{}.tscpatch",
                p.name.replace([' ', '/', '\\'], "_")
            );
            let ppath = Path::new(&dir).join(fname);
            let pjson = serde_json::to_string_pretty(p).expect("serialize StandalonePatch");
            if let Err(e) = fs::write(&ppath, pjson) {
                eprintln!("Failed to write {}: {e}", ppath.display());
                std::process::exit(1);
            }
            wrote += 1;
        }
        println!(
            "Wrote {} .tscpatch files to {}",
            wrote,
            dir.display()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_synthetic_spc_brr_loop_and_oneshot() {
        let mut spc = vec![0u8; SPC_MIN_SIZE];
        spc[..SPC_HEADER_MAGIC.len()].copy_from_slice(SPC_HEADER_MAGIC);
        spc[0x2E..0x38].copy_from_slice(b"Test Song\0");

        // DIR page = 0x02 (ARAM 0x0200)
        spc[SPC_DSP_OFFSET + 0x5D] = 0x02;
        // Echo settings
        spc[SPC_DSP_OFFSET + 0x2C] = 64;
        spc[SPC_DSP_OFFSET + 0x3C] = 64;
        spc[SPC_DSP_OFFSET + 0x0D] = 80;
        spc[SPC_DSP_OFFSET + 0x7D] = 4;
        spc[SPC_DSP_OFFSET + 0x4D] = 0x01; // Voice 0 echo on

        // Voice 0 uses SRCN 0 with ADSR enabled
        spc[SPC_DSP_OFFSET + 0x00] = 100;
        spc[SPC_DSP_OFFSET + 0x01] = 100;
        spc[SPC_DSP_OFFSET + 0x04] = 0;
        spc[SPC_DSP_OFFSET + 0x05] = 0x80 | 0x3F;
        spc[SPC_DSP_OFFSET + 0x06] = 0xE0;

        // DIR entry 0 -> start 0x1000, loop 0x1000 (2 BRR blocks = 32 samples, looped)
        let dir0 = SPC_ARAM_OFFSET + 0x0200;
        spc[dir0..dir0 + 2].copy_from_slice(&0x1000u16.to_le_bytes());
        spc[dir0 + 2..dir0 + 4].copy_from_slice(&0x1000u16.to_le_bytes());

        // 2-block 32-sample square wave at 0x1000 (shift=10, filter=0)
        let b0 = SPC_ARAM_OFFSET + 0x1000;
        spc[b0] = 0xA0; // shift=10, filter=0, end=0, loop=0
        for i in 1..9 {
            spc[b0 + i] = 0x77; // +7, +7
        }
        let b1 = b0 + 9;
        spc[b1] = 0xA3; // shift=10, filter=0, end=1, loop=1
        for i in 1..9 {
            spc[b1 + i] = 0x99; // -7, -7
        }

        // DIR entry 1 -> start 0x2000 (1-block one-shot)
        let dir1 = dir0 + 4;
        spc[dir1..dir1 + 2].copy_from_slice(&0x2000u16.to_le_bytes());
        spc[dir1 + 2..dir1 + 4].copy_from_slice(&0x2000u16.to_le_bytes());
        let o0 = SPC_ARAM_OFFSET + 0x2000;
        spc[o0] = 0xA1; // shift=10, filter=0, end=1, loop=0
        for i in 1..9 {
            spc[o0 + i] = 0x79; // alternating +7, -7
        }

        let (set, _logs) = convert_spc_bytes(&spc, "test", true).unwrap();
        assert_eq!(set.patches.iter().filter(|p| p.is_some()).count(), 2);

        let s0 = set.patches[0].as_ref().unwrap().sample.as_ref().unwrap();
        assert!(s0.loop_enabled);
        assert_eq!(s0.sample_count(), 32);
        assert_eq!(s0.loop_start, 0);
        // 32-sample cycle @ 32 kHz = 1000 Hz (~MIDI 83 = B5)
        assert!(
            (82..=84).contains(&s0.root_note),
            "got root_note {}",
            s0.root_note
        );

        let s1 = set.patches[1].as_ref().unwrap().sample.as_ref().unwrap();
        assert!(!s1.loop_enabled);
        assert_eq!(s1.sample_count(), 16);

        let packed = set.pack();
        assert!(!packed.overflow_pcm);
        assert_eq!(packed.used_samples, 2);
    }

    /// Build a minimal SPC whose DIR page 0x02 lists `entries` of `(start, loop)` and whose
    /// ARAM holds a one-block looped BRR square at every distinct start address.
    fn synth_spc(title: &[u8], entries: &[(u16, u16)], wave: u8) -> Vec<u8> {
        let mut spc = vec![0u8; SPC_MIN_SIZE];
        spc[..SPC_HEADER_MAGIC.len()].copy_from_slice(SPC_HEADER_MAGIC);
        spc[0x2E..0x2E + title.len()].copy_from_slice(title);
        spc[SPC_DSP_OFFSET + 0x5D] = 0x02;
        // Silence all DSP voices on an SRCN no entry uses so no ADSR hints apply.
        for v in 0..8 {
            spc[SPC_DSP_OFFSET + v * 0x10 + 4] = 0xEE;
        }
        for (n, &(start, lp)) in entries.iter().enumerate() {
            let d = SPC_ARAM_OFFSET + 0x0200 + n * 4;
            spc[d..d + 2].copy_from_slice(&start.to_le_bytes());
            spc[d + 2..d + 4].copy_from_slice(&lp.to_le_bytes());
            let b = SPC_ARAM_OFFSET + start as usize;
            spc[b] = 0xA0;
            spc[b + 1..b + 9].fill(wave);
            spc[b + 9] = 0xA3;
            spc[b + 10..b + 18].fill(0x99);
        }
        spc
    }

    #[test]
    fn contiguous_dir_stops_at_stale_entry() {
        // 0x1000 and 0x1012 are back-to-back (2 blocks = 18 bytes); 0x3000 is a stale pointer.
        let spc = synth_spc(
            b"Song\0",
            &[(0x1000, 0x1000), (0x1012, 0x1012), (0x3000, 0x3000)],
            0x77,
        );
        let all = extract_spc(&spc, "s", false, false).unwrap();
        assert_eq!(all.patches.len(), 3);
        let chained = extract_spc(&spc, "s", false, true).unwrap();
        assert_eq!(
            chained.patches.iter().map(|p| p.srcn).collect::<Vec<_>>(),
            vec![0, 1]
        );
    }

    #[test]
    fn merge_dedups_shared_waveforms_and_names_common_set() {
        let mut a = synth_spc(b"Song A\0", &[(0x1000, 0x1000), (0x1012, 0x1012)], 0x77);
        a[SPC_ARAM_OFFSET + 0x1012 + 1..SPC_ARAM_OFFSET + 0x1012 + 9].fill(0x33);
        // Same resident SRCN 0, different SRCN 1 waveform.
        let mut b = synth_spc(b"Song B\0", &[(0x1000, 0x1000), (0x1012, 0x1012)], 0x77);
        b[SPC_ARAM_OFFSET + 0x1012 + 1..SPC_ARAM_OFFSET + 0x1012 + 9].fill(0x55);

        let spcs = vec![
            extract_spc(&a, "a", false, true).unwrap(),
            extract_spc(&b, "b", false, true).unwrap(),
        ];
        let (set, _logs) = merge_spcs(spcs);
        let names: Vec<&str> = set.patches.iter().flatten().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["Common 00", "Song A 01", "Song B 01"]);
        assert_eq!(set.patches.iter().filter(|p| p.is_some()).count(), 3);
        assert!(!set.pack().overflow_pcm);
    }

    #[test]
    fn traces_spc700_program_into_paired_bank_and_smf() {
        // Build a synthetic SPC whose SPC700 code keys on Voice 0 (SRCN 0, PITCH=$1000),
        // waits one Timer 0 tick, bends pitch to $1100, waits another tick, then keys off and stops.
        let mut spc = vec![0u8; 0x10200];
        spc[..SPC_HEADER_MAGIC.len()].copy_from_slice(SPC_HEADER_MAGIC);
        spc[0x2E..0x39].copy_from_slice(b"Trace Test\0");

        // Initial PC = $0400, SP = $EF
        spc[0x25..0x27].copy_from_slice(&0x0400u16.to_le_bytes());
        spc[0x2B] = 0xEF;

        // DIR page = $02 -> ARAM $0200, SRCN 0 -> start/loop $1000 (2-block looped square wave)
        spc[SPC_DSP_OFFSET + 0x5D] = 0x02;
        let dir0 = SPC_ARAM_OFFSET + 0x0200;
        spc[dir0..dir0 + 2].copy_from_slice(&0x1000u16.to_le_bytes());
        spc[dir0 + 2..dir0 + 4].copy_from_slice(&0x1000u16.to_le_bytes());
        let b0 = SPC_ARAM_OFFSET + 0x1000;
        spc[b0] = 0xA0;
        spc[b0 + 1..b0 + 9].fill(0x77);
        spc[b0 + 9] = 0xA3;
        spc[b0 + 10..b0 + 18].fill(0x99);

        // Enable Timer 0 (target = 64 -> 8ms) in ARAM $F1/$FA
        spc[SPC_ARAM_OFFSET + 0xFA] = 64;
        spc[SPC_ARAM_OFFSET + 0xF1] = 0x01;

        // Assemble tiny SPC700 program at $0400:
        // Helper macro: MOV $F2,#reg (8F reg F2); MOV $F3,#val (8F val F3)
        let mut code: Vec<u8> = Vec::new();
        fn dsp_wr(code: &mut Vec<u8>, reg: u8, val: u8) {
            code.extend_from_slice(&[0x8F, reg, 0xF2, 0x8F, val, 0xF3]);
        }
        dsp_wr(&mut code, 0x00, 100); // V0 VOLL
        dsp_wr(&mut code, 0x01, 100); // V0 VOLR
        dsp_wr(&mut code, 0x02, 0x00); // V0 PITCHL = $00
        dsp_wr(&mut code, 0x03, 0x10); // V0 PITCHH = $10 ($1000 = 32kHz)
        dsp_wr(&mut code, 0x04, 0x00); // V0 SRCN = 0
        dsp_wr(&mut code, 0x05, 0xFF); // V0 ADSR1
        dsp_wr(&mut code, 0x06, 0xE0); // V0 ADSR2
        dsp_wr(&mut code, 0x4C, 0x01); // KON voice 0

        // Wait for Timer 0 ($FD != 0): E4 FD (MOV A,$FD), F0 FC (BEQ -4)
        code.extend_from_slice(&[0xE4, 0xFD, 0xF0, 0xFC]);
        // Clear KON and bend pitch up to $1100
        dsp_wr(&mut code, 0x4C, 0x00);
        dsp_wr(&mut code, 0x03, 0x11);
        // Wait for Timer 0 again
        code.extend_from_slice(&[0xE4, 0xFD, 0xF0, 0xFC]);
        // Key off voice 0
        dsp_wr(&mut code, 0x5C, 0x01);
        // Wait one more tick so S-DSP polls KOF, then STOP ($FF)
        code.extend_from_slice(&[0xE4, 0xFD, 0xF0, 0xFC, 0xFF]);

        let pc_off = SPC_ARAM_OFFSET + 0x0400;
        spc[pc_off..pc_off + code.len()].copy_from_slice(&code);

        let tr = trace::trace_spc(&spc, 0.2).unwrap();
        assert!(tr.events.len() >= 3, "expected KeyOn, Pitch, KeyOff; got {:?}", tr.events);

        let (set, smf0, _logs) = midi::build_bank_and_midi(&tr, "Trace Test", true, 0).unwrap();
        assert_eq!(set.patches.iter().filter(|p| p.is_some()).count(), 1);
        assert!(set.midi_channels[0].enabled);
        assert_eq!(set.midi_channels[0].polyphony, 2);
        assert!(!set.pack().overflow_pcm);
        assert!(smf0.starts_with(b"MThd"));
        assert_eq!(u16::from_be_bytes([smf0[8], smf0[9]]), 0);
        assert_eq!(u16::from_be_bytes([smf0[10], smf0[11]]), 1);
        // Verify MIDI Note On (0x90), Pitch Bend (0xE0), and Note Off (0x80) are present.
        assert!(smf0.windows(1).any(|w| w[0] == 0x90));
        assert!(smf0.windows(1).any(|w| w[0] == 0xE0));
        assert!(smf0.windows(1).any(|w| w[0] == 0x80));

        let (_set1, smf1, _logs1) = midi::build_bank_and_midi(&tr, "Trace Test", true, 1).unwrap();
        assert_eq!(u16::from_be_bytes([smf1[8], smf1[9]]), 1);
        assert_eq!(u16::from_be_bytes([smf1[10], smf1[11]]), 9);
    }
}
