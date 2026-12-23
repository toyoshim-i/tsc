//! Convert traced S-DSP voice events into a paired TSC-16 `PatchSet` and Standard MIDI File (SMF Format 1).

use std::collections::HashMap;
use tsc_ui::bank::{
    MidiChannelConfig, PatchReverb, PatchSet, StandalonePatch, StandaloneSample,
};

use crate::trace::{EchoSnapshot, SPC_CLOCK_HZ, SpcTrace, TraceEventKind, VoiceInstrument};
use crate::{SDSP_NATIVE_RATE, VoiceHint, build_patch_params, decode_brr, estimate_loop_pitch};

const PPQN: u16 = 480;
/// 120 BPM = 500,000 microseconds per quarter note -> 960 ticks/sec (~1.04 ms/tick).
const TEMPO_US_PER_QUARTER: u32 = 500_000;
const TICKS_PER_SEC: f64 = (PPQN as f64) * (1_000_000.0 / TEMPO_US_PER_QUARTER as f64);
/// Minimum MIDI pitch bend range in semitones (expanded per channel via RPN 0 when needed).
const DEFAULT_PITCH_BEND_SEMITONES: u8 = 2;
const MAX_PITCH_BEND_SEMITONES: u8 = 48;
/// 50 ms pre-roll (48 ticks @ 960 ticks/sec) after t=0 PC/CC initialization so hardware
/// MIDI synths never drop or mis-patch the very first note.
const PRE_ROLL_TICKS: u64 = 48;

#[derive(Debug, Clone, Copy)]
struct PatchPitchRef {
    slot: u8,
    root_note: u8,
    fine_cents: i16,
    is_noise: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum InstKey {
    Full {
        srcn: u8,
        adsr1: u8,
        adsr2: u8,
        noise: bool,
    },
    Compact {
        srcn: u8,
        noise: bool,
    },
}

fn make_inst_key(inst: VoiceInstrument, compact: bool) -> InstKey {
    if compact {
        InstKey::Compact {
            srcn: inst.srcn,
            noise: inst.noise,
        }
    } else {
        // When ADSR is disabled (GAIN mode), collapse adsr2 to 0 so direct-GAIN writes don't explode patch count.
        let (a1, a2) = if (inst.adsr1 & 0x80) != 0 {
            (inst.adsr1, inst.adsr2)
        } else {
            (0, 0)
        };
        InstKey::Full {
            srcn: inst.srcn,
            adsr1: a1,
            adsr2: a2,
            noise: inst.noise,
        }
    }
}

fn reverb_from_echo(echo: EchoSnapshot) -> PatchReverb {
    let evol = echo.evol_l.unsigned_abs().max(echo.evol_r.unsigned_abs()).min(127);
    let efb = echo.efb.unsigned_abs().min(127);
    let level = ((evol as u32 * 96) / 127).min(127) as u8;
    let time = ((efb as u32 * 100) / 127).clamp(24, 110) as u8;
    let predly = ((echo.edl as u32) * 16).min(100) as u8;
    PatchReverb {
        level,
        time,
        damp: 40,
        predly,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum MergedKey {
    Full {
        pcm: Vec<u8>,
        loop_enabled: bool,
        loop_start: u32,
        adsr1: u8,
        adsr2: u8,
        noise: bool,
    },
    WaveOnly {
        pcm: Vec<u8>,
        loop_enabled: bool,
        loop_start: u32,
        noise: bool,
    },
}

struct DecodedSongInst {
    inst: VoiceInstrument,
    pcm: Vec<u8>,
    loop_enabled: bool,
    loop_start: u32,
    sample_count: usize,
    root_note: u8,
    fine_cents: i16,
}

impl DecodedSongInst {
    fn merged_key(&self, wave_only: bool) -> MergedKey {
        if wave_only {
            MergedKey::WaveOnly {
                pcm: self.pcm.clone(),
                loop_enabled: self.loop_enabled,
                loop_start: self.loop_start,
                noise: self.inst.noise,
            }
        } else {
            let (a1, a2) = if (self.inst.adsr1 & 0x80) != 0 {
                (self.inst.adsr1, self.inst.adsr2)
            } else {
                (0, 0)
            };
            MergedKey::Full {
                pcm: self.pcm.clone(),
                loop_enabled: self.loop_enabled,
                loop_start: self.loop_start,
                adsr1: a1,
                adsr2: a2,
                noise: self.inst.noise,
            }
        }
    }
}

/// Build a single trace-guided `PatchSet` and matching SMF byte stream.
#[cfg(test)]
pub fn build_bank_and_midi(
    trace: &SpcTrace,
    title: &str,
    autopitch: bool,
    smf_format: u8,
) -> Result<(PatchSet, Vec<u8>, Vec<String>), String> {
    let (set, mut smfs, logs) =
        build_merged_bank_and_midis(&[(trace, title)], autopitch, smf_format)?;
    Ok((set, smfs.pop().unwrap_or_default(), logs))
}

/// Build ONE shared `PatchSet` across multiple traced `.spc` songs (de-duplicating identical
/// waveforms + ADSR) and emit one SMF byte stream (Format 0 or 1) per song targeting that shared bank.
pub fn build_merged_bank_and_midis(
    songs: &[(&SpcTrace, &str)],
    autopitch: bool,
    smf_format: u8,
) -> Result<(PatchSet, Vec<Vec<u8>>, Vec<String>), String> {
    if songs.is_empty() {
        return Err("No traced SPC inputs provided".to_string());
    }

    let mut log_lines = Vec::new();
    let reverb = songs
        .iter()
        .map(|(tr, _)| reverb_from_echo(tr.echo))
        .find(|r| r.level > 0)
        .unwrap_or_else(|| reverb_from_echo(songs[0].0.echo));

    // 1. Decode every unique instrument keyed on in each song.
    let mut per_song_decoded: Vec<Vec<(InstKey, DecodedSongInst)>> = Vec::with_capacity(songs.len());
    let mut unique_full: HashMap<MergedKey, usize> = HashMap::new();

    for (trace, _title) in songs {
        let dir_base = (trace.dir_page as usize) << 8;
        let mut seen: HashMap<InstKey, usize> = HashMap::new();
        let mut decoded_list: Vec<(InstKey, DecodedSongInst)> = Vec::new();

        for ev in &trace.events {
            let TraceEventKind::KeyOn { inst, .. } = ev.kind else {
                continue;
            };
            let ikey = make_inst_key(inst, false);
            if seen.contains_key(&ikey) {
                continue;
            }
            seen.insert(ikey, decoded_list.len());

            let item = if inst.noise {
                DecodedSongInst {
                    inst,
                    pcm: Vec::new(),
                    loop_enabled: true,
                    loop_start: 0,
                    sample_count: 0,
                    root_note: 60,
                    fine_cents: 0,
                }
            } else {
                let entry_off = (dir_base + (inst.srcn as usize) * 4) & 0xFFFF;
                let start_addr = u16::from_le_bytes([
                    trace.aram_final[entry_off],
                    trace.aram_final[(entry_off + 1) & 0xFFFF],
                ]);
                let loop_addr = u16::from_le_bytes([
                    trace.aram_final[(entry_off + 2) & 0xFFFF],
                    trace.aram_final[(entry_off + 3) & 0xFFFF],
                ]);
                let Some(brr) = decode_brr(&trace.aram_final, start_addr, loop_addr) else {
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
                DecodedSongInst {
                    inst,
                    pcm,
                    loop_enabled: brr.loop_enabled,
                    loop_start: brr.loop_start,
                    sample_count: brr.samples.len(),
                    root_note,
                    fine_cents,
                }
            };

            let mkey = item.merged_key(false);
            let next_id = unique_full.len();
            unique_full.entry(mkey).or_insert(next_id);
            decoded_list.push((ikey, item));
        }

        per_song_decoded.push(decoded_list);
    }

    if unique_full.is_empty() {
        return Err("No valid BRR/noise instruments found for traced events".to_string());
    }

    // If full (waveform + ADSR) patches exceed 64, fall back to de-duplicating by waveform only.
    let wave_only = unique_full.len() > 64;
    let mut pool: Vec<StandalonePatch> = Vec::new();
    let mut merged_to_ref: HashMap<MergedKey, PatchPitchRef> = HashMap::new();
    let mut per_song_maps: Vec<HashMap<InstKey, PatchPitchRef>> = Vec::with_capacity(songs.len());

    for (song_idx, decoded_list) in per_song_decoded.into_iter().enumerate() {
        let mut smap: HashMap<InstKey, PatchPitchRef> = HashMap::new();
        for (ikey, item) in decoded_list {
            let mkey = item.merged_key(wave_only);
            if let Some(&pref) = merged_to_ref.get(&mkey) {
                smap.insert(ikey, pref);
                continue;
            }
            if pool.len() >= 64 {
                continue;
            }
            let slot = pool.len() as u8;
            let hint = VoiceHint {
                adsr1: item.inst.adsr1,
                adsr2: item.inst.adsr2,
                echo_on: true,
                pan: 0,
            };

            let pref = if item.inst.noise {
                let mut params = build_patch_params(true, Some(hint));
                params.level = 0;
                params.pan = 0;
                params.send = 127;
                pool.push(StandalonePatch {
                    name: format!("SPC {:02X} Noise", item.inst.srcn),
                    builtin_sample: None,
                    use_noise: true,
                    params,
                    sample: None,
                    fm_mod: None,
                    reverb,
                });
                log_lines.push(format!(
                    "  #{slot:02} SRCN={:02X} ADSR={:02X}/{:02X}  Noise",
                    item.inst.srcn, item.inst.adsr1, item.inst.adsr2,
                ));
                PatchPitchRef {
                    slot,
                    root_note: 60,
                    fine_cents: 0,
                    is_noise: true,
                }
            } else {
                let kind = if item.loop_enabled { "Loop" } else { "1Shot" };
                let mut params = build_patch_params(item.loop_enabled, Some(hint));
                params.level = 0;
                params.pan = 0;
                params.send = 127;

                let sample = StandaloneSample {
                    name: format!("BRR_{slot:02}_{:02X}", item.inst.srcn),
                    pcm: item.pcm,
                    is_16bit: true,
                    loop_enabled: item.loop_enabled,
                    ping_pong: false,
                    start: 0,
                    loop_start: item.loop_start,
                    loop_end: item.sample_count as u32,
                    source_rate: SDSP_NATIVE_RATE,
                    root_note: item.root_note,
                    fine_cents: item.fine_cents,
                    pack_16bit: None,
                    pack_rate: None,
                };

                log_lines.push(format!(
                    "  #{slot:02} SRCN={:02X} ADSR={:02X}/{:02X}  {:>5} smpl ({:>4.1} KB)  {:<5}  root=N{}({:+}c){}",
                    item.inst.srcn,
                    item.inst.adsr1,
                    item.inst.adsr2,
                    item.sample_count,
                    (item.sample_count * 2) as f32 / 1024.0,
                    kind,
                    item.root_note,
                    item.fine_cents,
                    if songs.len() > 1 {
                        format!("  [from {:02}]", song_idx + 1)
                    } else {
                        String::new()
                    }
                ));

                pool.push(StandalonePatch {
                    name: format!("SPC {:02X} {kind}", item.inst.srcn),
                    builtin_sample: None,
                    use_noise: false,
                    params,
                    sample: Some(sample),
                    fm_mod: None,
                    reverb,
                });
                PatchPitchRef {
                    slot,
                    root_note: item.root_note,
                    fine_cents: item.fine_cents,
                    is_noise: false,
                }
            };

            merged_to_ref.insert(mkey, pref);
            smap.insert(ikey, pref);
        }
        per_song_maps.push(smap);
    }

    if pool.is_empty() {
        return Err("No valid BRR/noise instruments found for traced events".to_string());
    }

    // 2. Configure shared PatchSet for 8 MIDI channels (ch 1..=8), 2 voices each = 16 voices total.
    let mut patches: Vec<Option<StandalonePatch>> = vec![None; 64];
    for (i, p) in pool.iter().take(64).enumerate() {
        patches[i] = Some(p.clone());
    }
    let patch_count = pool.len().min(64);

    let mut midi_channels = [MidiChannelConfig::default(); 16];
    for ch in 0..8 {
        midi_channels[ch] = MidiChannelConfig {
            enabled: true,
            fm_2op: false,
            polyphony: 2,
            program: 0,
        };
    }

    // 3. Emit one SMF per song referencing the shared bank slots.
    let mut smfs = Vec::with_capacity(songs.len());
    let mut total_notes_all = 0usize;

    for (idx, ((trace, title), smap)) in songs.iter().zip(per_song_maps.iter()).enumerate() {
        let (smf, initial_prog, note_count) = trace_to_smf(trace, title, smap, smf_format);
        if idx == 0 {
            for v in 0..8 {
                if let Some(prog) = initial_prog[v] {
                    midi_channels[v].program = prog;
                }
            }
        }
        let secs = trace.total_cycles as f64 / SPC_CLOCK_HZ as f64;
        if songs.len() > 1 {
            log_lines.push(format!(
                "  [{:02}] '{title}' ({secs:.1}s): {note_count} notes, {} bytes SMF",
                idx + 1,
                smf.len()
            ));
        }
        total_notes_all += note_count;
        smfs.push(smf);
    }

    let patch_set = PatchSet {
        patches,
        master_vol: 127,
        rev_level: reverb.level,
        rev_time: reverb.time,
        rev_damp: reverb.damp,
        rev_predly: reverb.predly,
        midi_channels,
    };

    if songs.len() == 1 {
        let (trace, title) = songs[0];
        let secs = trace.total_cycles as f64 / SPC_CLOCK_HZ as f64;
        log_lines.insert(
            0,
            format!(
                "Traced SPC '{title}' ({secs:.1}s, DIR=0x{:02X}, Echo lvl={} time={} pre={}ms): {} patches, {total_notes_all} notes across 8 channels",
                trace.dir_page,
                reverb.level,
                reverb.time,
                reverb.predly,
                patch_count,
            ),
        );
    } else {
        log_lines.insert(
            0,
            format!(
                "Traced {} SPC songs into 1 shared bank ({} patches{}, Echo lvl={} time={} pre={}ms, {total_notes_all} total notes):",
                songs.len(),
                patch_count,
                if wave_only { ", waveform-only dedup" } else { "" },
                reverb.level,
                reverb.time,
                reverb.predly,
            ),
        );
    }

    Ok((patch_set, smfs, log_lines))
}

/// Partition `songs` into the fewest shared banks such that every bank fits strictly within
/// TSC-16 hardware limits (<= 64 patches, <= 240 samples, <= 256 KiB PCM) without dropping
/// any waveforms or ADSR variants.
///
/// Uses greedy best-fit bin packing that assigns each song to the existing bank with the
/// smallest marginal PCM byte increase (maximizing waveform sharing across songs).
pub fn split_songs_into_banks(
    songs: &[(&SpcTrace, &str)],
    autopitch: bool,
    smf_format: u8,
) -> Result<Vec<(Vec<usize>, PatchSet, Vec<Vec<u8>>, Vec<String>)>, String> {
    const MAX_PCM_BYTES: usize = 262_144;
    const MAX_SAMPLES: usize = 240;
    const MAX_PATCHES: usize = 64;

    if songs.is_empty() {
        return Err("No traced SPC inputs provided".to_string());
    }

    type WaveKey = (Vec<u8>, bool, u32);
    struct SongCost {
        patches: Vec<MergedKey>,
        waves: Vec<(WaveKey, usize)>, // (key, aligned byte len)
    }

    // 1. Decode each song's unique patches and waveforms once for fast bin-packing.
    let mut costs: Vec<SongCost> = Vec::with_capacity(songs.len());
    for (trace, _title) in songs {
        let dir_base = (trace.dir_page as usize) << 8;
        let mut seen_inst: std::collections::HashSet<InstKey> = std::collections::HashSet::new();
        let mut seen_patch: std::collections::HashSet<MergedKey> = std::collections::HashSet::new();
        let mut seen_wave: std::collections::HashSet<WaveKey> = std::collections::HashSet::new();
        let mut patches = Vec::new();
        let mut waves = Vec::new();

        for ev in &trace.events {
            let TraceEventKind::KeyOn { inst, .. } = ev.kind else {
                continue;
            };
            let ikey = make_inst_key(inst, false);
            if !seen_inst.insert(ikey) {
                continue;
            }
            if inst.noise {
                let (a1, a2) = if (inst.adsr1 & 0x80) != 0 {
                    (inst.adsr1, inst.adsr2)
                } else {
                    (0, 0)
                };
                let mk = MergedKey::Full {
                    pcm: Vec::new(),
                    loop_enabled: true,
                    loop_start: 0,
                    adsr1: a1,
                    adsr2: a2,
                    noise: true,
                };
                if seen_patch.insert(mk.clone()) {
                    patches.push(mk);
                }
                continue;
            }

            let entry_off = (dir_base + (inst.srcn as usize) * 4) & 0xFFFF;
            let start_addr = u16::from_le_bytes([
                trace.aram_final[entry_off],
                trace.aram_final[(entry_off + 1) & 0xFFFF],
            ]);
            let loop_addr = u16::from_le_bytes([
                trace.aram_final[(entry_off + 2) & 0xFFFF],
                trace.aram_final[(entry_off + 3) & 0xFFFF],
            ]);
            let Some(brr) = decode_brr(&trace.aram_final, start_addr, loop_addr) else {
                continue;
            };
            let mut pcm = Vec::with_capacity(brr.samples.len() * 2);
            for &s in &brr.samples {
                pcm.extend_from_slice(&s.to_le_bytes());
            }
            // Align 16-bit PCM size to 2 bytes (matches PatchSet::pack()).
            let aligned_len = (pcm.len() + 1) & !1;
            let wk: WaveKey = (pcm.clone(), brr.loop_enabled, brr.loop_start);
            if seen_wave.insert(wk.clone()) {
                waves.push((wk, aligned_len));
            }
            let (a1, a2) = if (inst.adsr1 & 0x80) != 0 {
                (inst.adsr1, inst.adsr2)
            } else {
                (0, 0)
            };
            let mk = MergedKey::Full {
                pcm,
                loop_enabled: brr.loop_enabled,
                loop_start: brr.loop_start,
                adsr1: a1,
                adsr2: a2,
                noise: false,
            };
            if seen_patch.insert(mk.clone()) {
                patches.push(mk);
            }
        }
        costs.push(SongCost { patches, waves });
    }

    // 2. Greedy best-fit bin packing (minimize marginal PCM growth per placement).
    struct Bin {
        song_indices: Vec<usize>,
        patches: std::collections::HashSet<MergedKey>,
        waves: std::collections::HashSet<WaveKey>,
        pcm_bytes: usize,
    }

    let mut bins: Vec<Bin> = Vec::new();
    for (idx, cost) in costs.iter().enumerate() {
        let mut best_bin: Option<(usize, usize, usize)> = None; // (bin_idx, add_bytes, add_patches)
        for (bi, bin) in bins.iter().enumerate() {
            let add_patches = cost
                .patches
                .iter()
                .filter(|p| !bin.patches.contains(*p))
                .count();
            if bin.patches.len() + add_patches > MAX_PATCHES {
                continue;
            }
            let mut add_waves = 0usize;
            let mut add_bytes = 0usize;
            for (wk, sz) in &cost.waves {
                if !bin.waves.contains(wk) {
                    add_waves += 1;
                    add_bytes += *sz;
                }
            }
            if bin.waves.len() + add_waves > MAX_SAMPLES {
                continue;
            }
            // Leave a tiny 64-byte alignment margin for PatchSet::pack().
            if bin.pcm_bytes + add_bytes + 64 > MAX_PCM_BYTES {
                continue;
            }
            let better = match best_bin {
                None => true,
                Some((_, best_b, best_p)) => (add_bytes, add_patches) < (best_b, best_p),
            };
            if better {
                best_bin = Some((bi, add_bytes, add_patches));
            }
        }

        let target_bi = if let Some((bi, _, _)) = best_bin {
            bi
        } else {
            bins.push(Bin {
                song_indices: Vec::new(),
                patches: std::collections::HashSet::new(),
                waves: std::collections::HashSet::new(),
                pcm_bytes: 0,
            });
            bins.len() - 1
        };

        let bin = &mut bins[target_bi];
        bin.song_indices.push(idx);
        for p in &cost.patches {
            bin.patches.insert(p.clone());
        }
        for (wk, sz) in &cost.waves {
            if bin.waves.insert(wk.clone()) {
                bin.pcm_bytes += *sz;
            }
        }
    }

    // 3. Build actual PatchSet + SMFs for each packed bin.
    let mut results = Vec::with_capacity(bins.len());
    for bin in bins {
        let group: Vec<(&SpcTrace, &str)> = bin.song_indices.iter().map(|&i| songs[i]).collect();
        let (set, smfs, logs) = build_merged_bank_and_midis(&group, autopitch, smf_format)?;
        results.push((bin.song_indices, set, smfs, logs));
    }
    Ok(results)
}

fn trace_to_smf(
    trace: &SpcTrace,
    title: &str,
    key_to_ref: &HashMap<InstKey, PatchPitchRef>,
    smf_format: u8,
) -> (Vec<u8>, [Option<u8>; 8], usize) {
    let mut voice_tracks: [Vec<(u64, MidiMsg)>; 8] = std::array::from_fn(|_| Vec::new());
    let mut initial_prog: [Option<u8>; 8] = [None; 8];
    let mut total_notes = 0usize;

    #[derive(Clone, Copy)]
    struct ChanState {
        program: Option<u8>,
        active_note: Option<(u8, u8, PatchPitchRef)>,
        cc_expr: u8,
        cc_pan: u8,
        cc_send: u8,
        pitch_bend: u16,
    }

    let mut ch_state = [ChanState {
        program: None,
        active_note: None,
        cc_expr: 127,
        cc_pan: 64,
        cc_send: 0,
        pitch_bend: 8192,
    }; 8];

    // Find song-wide peak linear voice amplitude so the loudest note normalizes to vel=127
    // while preserving exact relative dB balance across all channels.
    let mut peak_lin = 0.0f64;
    for ev in &trace.events {
        let lin = match ev.kind {
            TraceEventKind::KeyOn {
                inst,
                vol_l,
                vol_r,
                ..
            } => {
                let gs = if (inst.adsr1 & 0x80) != 0 {
                    127
                } else if (inst.gain & 0x80) == 0 {
                    inst.gain & 0x7F
                } else {
                    127
                };
                sdsp_linear_amp(vol_l, vol_r, gs)
            }
            TraceEventKind::Volume {
                vol_l,
                vol_r,
                gain_scale,
            } => sdsp_linear_amp(vol_l, vol_r, gain_scale),
            _ => 0.0,
        };
        if lin > peak_lin {
            peak_lin = lin;
        }
    }
    let norm_ref = if peak_lin > 1e-6 { peak_lin } else { 1.0 };

    // Find each voice's first program and required pitch bend range (in semitones) so we can
    // emit Program Change and RPN 0 (Pitch Bend Sensitivity) at tick 0 before pre-roll.
    let mut max_delta_st = [0.0f64; 8];
    let mut scan_active: [Option<(u8, PatchPitchRef)>; 8] = [None; 8];
    for ev in &trace.events {
        let v = (ev.voice & 0x07) as usize;
        match ev.kind {
            TraceEventKind::KeyOn { inst, pitch, .. } => {
                let key = make_inst_key(inst, false);
                if let Some(&pref) = key_to_ref.get(&key) {
                    if initial_prog[v].is_none() {
                        initial_prog[v] = Some(pref.slot);
                    }
                    if !pref.is_noise {
                        let midi_f = sdsp_pitch_to_midi(pitch, pref.root_note, pref.fine_cents);
                        let note = midi_f.round().clamp(0.0, 127.0) as u8;
                        max_delta_st[v] = max_delta_st[v].max((midi_f - note as f64).abs());
                        scan_active[v] = Some((note, pref));
                    } else {
                        scan_active[v] = None;
                    }
                }
            }
            TraceEventKind::KeyOff => {
                scan_active[v] = None;
            }
            TraceEventKind::Pitch { pitch } => {
                if let Some((note, pref)) = scan_active[v] {
                    let midi_f = sdsp_pitch_to_midi(pitch, pref.root_note, pref.fine_cents);
                    max_delta_st[v] = max_delta_st[v].max((midi_f - note as f64).abs());
                }
            }
            _ => {}
        }
    }
    let bend_range: [u8; 8] = std::array::from_fn(|v| {
        (max_delta_st[v].ceil() as u8)
            .clamp(DEFAULT_PITCH_BEND_SEMITONES, MAX_PITCH_BEND_SEMITONES)
    });

    // Initialize channel defaults, RPN 0 (Pitch Bend Sensitivity), and initial Program Change at tick 0.
    for v in 0..8u8 {
        let trk = &mut voice_tracks[v as usize];
        if let Some(prog) = initial_prog[v as usize] {
            ch_state[v as usize].program = Some(prog);
            trk.push((0, MidiMsg::ProgramChange(v, prog)));
        }
        // RPN 0: Pitch Bend Sensitivity (MSB = semitones, LSB = 0 cents), followed by RPN Null.
        trk.push((0, MidiMsg::ControlChange(v, 101, 0)));
        trk.push((0, MidiMsg::ControlChange(v, 100, 0)));
        trk.push((0, MidiMsg::ControlChange(v, 6, bend_range[v as usize])));
        trk.push((0, MidiMsg::ControlChange(v, 38, 0)));
        trk.push((0, MidiMsg::ControlChange(v, 101, 127)));
        trk.push((0, MidiMsg::ControlChange(v, 100, 127)));

        trk.push((0, MidiMsg::ControlChange(v, 7, 127)));
        trk.push((0, MidiMsg::ControlChange(v, 10, 64)));
        trk.push((0, MidiMsg::ControlChange(v, 11, 127)));
        trk.push((0, MidiMsg::ControlChange(v, 91, 0)));
        trk.push((0, MidiMsg::PitchBend(v, 8192)));
    }

    for ev in &trace.events {
        let v = (ev.voice & 0x07) as usize;
        let ch = v as u8;
        let tick = PRE_ROLL_TICKS + cycle_to_tick(ev.cycle);
        let st = &mut ch_state[v];
        let trk = &mut voice_tracks[v];

        match ev.kind {
            TraceEventKind::KeyOn {
                inst,
                pitch,
                vol_l,
                vol_r,
                echo,
            } => {
                // Close any currently held note before retriggering.
                if let Some((prev_note, _, _)) = st.active_note.take() {
                    trk.push((tick, MidiMsg::NoteOff(ch, prev_note, 0)));
                }

                let key = make_inst_key(inst, false);
                let Some(&pref) = key_to_ref.get(&key) else {
                    continue;
                };

                if initial_prog[v].is_none() {
                    initial_prog[v] = Some(pref.slot);
                }
                if st.program != Some(pref.slot) {
                    st.program = Some(pref.slot);
                    trk.push((tick, MidiMsg::ProgramChange(ch, pref.slot)));
                }

                let gain_scale = if (inst.adsr1 & 0x80) != 0 {
                    127
                } else if (inst.gain & 0x80) == 0 {
                    inst.gain & 0x7F
                } else {
                    127
                };
                let (vol, pan) = vol_pan_from_sdsp(vol_l, vol_r, gain_scale, norm_ref, st.cc_pan);
                let send = if echo { 96 } else { 0 };
                let (note_vel, expr) = if vol == 0 { (1u8, 0u8) } else { (vol, 127u8) };

                if pan != st.cc_pan {
                    st.cc_pan = pan;
                    trk.push((tick, MidiMsg::ControlChange(ch, 10, pan)));
                }
                if send != st.cc_send {
                    st.cc_send = send;
                    trk.push((tick, MidiMsg::ControlChange(ch, 91, send)));
                }
                if expr != st.cc_expr {
                    st.cc_expr = expr;
                    trk.push((tick, MidiMsg::ControlChange(ch, 11, expr)));
                }

                let (note, pb) = if pref.is_noise {
                    (60u8, 8192u16)
                } else {
                    let midi_f = sdsp_pitch_to_midi(pitch, pref.root_note, pref.fine_cents);
                    let note = midi_f.round().clamp(0.0, 127.0) as u8;
                    let pb = semitones_to_pitch_bend(midi_f - note as f64, bend_range[v] as f64);
                    (note, pb)
                };

                if pb != st.pitch_bend {
                    st.pitch_bend = pb;
                    trk.push((tick, MidiMsg::PitchBend(ch, pb)));
                }

                trk.push((tick, MidiMsg::NoteOn(ch, note, note_vel)));
                st.active_note = Some((note, note_vel, pref));
                total_notes += 1;
            }
            TraceEventKind::KeyOff => {
                if let Some((note, _, _)) = st.active_note.take() {
                    trk.push((tick, MidiMsg::NoteOff(ch, note, 0)));
                }
            }
            TraceEventKind::Pitch { pitch } => {
                if let Some((note, _, pref)) = st.active_note
                    && !pref.is_noise
                {
                    let midi_f = sdsp_pitch_to_midi(pitch, pref.root_note, pref.fine_cents);
                    let pb = semitones_to_pitch_bend(midi_f - note as f64, bend_range[v] as f64);
                    if pb.abs_diff(st.pitch_bend) >= 8 {
                        st.pitch_bend = pb;
                        trk.push((tick, MidiMsg::PitchBend(ch, pb)));
                    }
                }
            }
            TraceEventKind::Volume {
                vol_l,
                vol_r,
                gain_scale,
            } => {
                if let Some((_, note_vel, _)) = st.active_note {
                    let (vol, pan) =
                        vol_pan_from_sdsp(vol_l, vol_r, gain_scale, norm_ref, st.cc_pan);
                    let expr = (((vol as u32) * 127) / (note_vel.max(1) as u32)).min(127) as u8;
                    if pan.abs_diff(st.cc_pan) >= 2 {
                        st.cc_pan = pan;
                        trk.push((tick, MidiMsg::ControlChange(ch, 10, pan)));
                    }
                    if expr != st.cc_expr {
                        st.cc_expr = expr;
                        trk.push((tick, MidiMsg::ControlChange(ch, 11, expr)));
                    }
                }
            }
            TraceEventKind::Echo { echo } => {
                let send = if echo { 96 } else { 0 };
                if send != st.cc_send {
                    st.cc_send = send;
                    trk.push((tick, MidiMsg::ControlChange(ch, 91, send)));
                }
            }
        }
    }

    let loop_points = detect_loop_ticks(&voice_tracks);
    if let Some((loop_a, loop_b)) = loop_points {
        prepare_tracks_for_loop(&mut voice_tracks, loop_a, loop_b);
        let a_sec = loop_a as f64 / TICKS_PER_SEC;
        let b_sec = loop_b as f64 / TICKS_PER_SEC;
        println!("    Loop markers: A={a_sec:.2}s -> B={b_sec:.2}s (period {:.2}s)", b_sec - a_sec);
    }

    (
        encode_smf(title, &voice_tracks, smf_format, loop_points),
        initial_prog,
        total_notes,
    )
}

/// Detect exact musical loop points `(loop_a_tick, loop_b_tick)` from the deterministic
/// SPC700 `NoteOn` stream so emitted SMFs carry Falcom-style `"A"` / `"B"` loop markers.
fn detect_loop_ticks(voice_tracks: &[Vec<(u64, MidiMsg)>; 8]) -> Option<(u64, u64)> {
    #[derive(Clone, Copy)]
    struct NoteHit {
        tick: u64,
        ch: u8,
        prog: u8,
        note: u8,
    }

    let mut hits: Vec<NoteHit> = Vec::new();
    for (v, trk) in voice_tracks.iter().enumerate() {
        let mut prog = 0u8;
        for &(tick, msg) in trk {
            match msg {
                MidiMsg::ProgramChange(_, p) => prog = p,
                MidiMsg::NoteOn(_, n, vel) if vel > 0 => {
                    hits.push(NoteHit {
                        tick,
                        ch: v as u8,
                        prog,
                        note: n,
                    });
                }
                _ => {}
            }
        }
    }
    hits.sort_by_key(|h| (h.tick, h.ch, h.note));
    if hits.len() < 32 {
        return None;
    }

    const MIN_LOOP_TICKS: u64 = 7_680; // >= 8.0 s at 960 ticks/s (avoids short 2-bar riffs)
    const MIN_MATCH_EVENTS: usize = 24;
    const TICK_TOL: u64 = 4;

    let mut by_key: HashMap<(u8, u8, u8), Vec<usize>> = HashMap::new();
    for (idx, h) in hits.iter().enumerate() {
        by_key.entry((h.ch, h.prog, h.note)).or_default().push(idx);
    }

    let mut best: Option<(usize, u64, u64)> = None; // (match_len, a_tick, b_tick)
    for (i, hi) in hits.iter().enumerate() {
        if i + MIN_MATCH_EVENTS >= hits.len() {
            break;
        }
        // Only need to test earliest matches; once we have a strong full-song match starting earlier, stop.
        if let Some((best_len, best_a, _)) = best {
            if best_len >= 64 && hi.tick > best_a + 1920 {
                break;
            }
        }
        let Some(cands) = by_key.get(&(hi.ch, hi.prog, hi.note)) else {
            continue;
        };
        for &j in cands {
            if j <= i {
                continue;
            }
            let period = hits[j].tick.saturating_sub(hi.tick);
            if period < MIN_LOOP_TICKS {
                continue;
            }
            if j + MIN_MATCH_EVENTS > hits.len() {
                break;
            }
            // Count consecutive matching NoteOn events with matching relative tick offsets.
            let max_k = (hits.len() - j).min(j - i).min(128);
            let mut matched = 0usize;
            for k in 0..max_k {
                let a = hits[i + k];
                let b = hits[j + k];
                if a.ch != b.ch || a.prog != b.prog || a.note != b.note {
                    break;
                }
                let dt_a = a.tick.saturating_sub(hi.tick);
                let dt_b = b.tick.saturating_sub(hits[j].tick);
                if dt_a.abs_diff(dt_b) > TICK_TOL {
                    break;
                }
                matched += 1;
            }
            if matched >= MIN_MATCH_EVENTS {
                let better = match best {
                    None => true,
                    Some((blen, ba, bp)) => {
                        matched > blen + 8
                            || (matched + 8 >= blen && (hi.tick < ba || (hi.tick == ba && period > bp)))
                    }
                };
                if better {
                    best = Some((matched, hi.tick, hits[j].tick));
                }
            }
        }
    }

    best.map(|(_, a, b)| (a, b))
}

fn prepare_tracks_for_loop(
    voice_tracks: &mut [Vec<(u64, MidiMsg)>; 8],
    loop_a: u64,
    loop_b: u64,
) {
    #[derive(Clone, Copy)]
    struct ChSnap {
        prog: u8,
        pan: u8,
        expr: u8,
        send: u8,
        pb: u16,
        active: Option<u8>,
    }
    impl Default for ChSnap {
        fn default() -> Self {
            Self {
                prog: 0,
                pan: 64,
                expr: 127,
                send: 96,
                pb: 8192,
                active: None,
            }
        }
    }
    let apply = |st: &mut ChSnap, msg: MidiMsg| match msg {
        MidiMsg::ProgramChange(_, p) => st.prog = p,
        MidiMsg::ControlChange(_, 10, v) => st.pan = v,
        MidiMsg::ControlChange(_, 11, v) => st.expr = v,
        MidiMsg::ControlChange(_, 91, v) => st.send = v,
        MidiMsg::PitchBend(_, v) => st.pb = v,
        MidiMsg::NoteOn(_, n, vel) if vel > 0 => st.active = Some(n),
        MidiMsg::NoteOff(_, n, _) | MidiMsg::NoteOn(_, n, 0) => {
            if st.active == Some(n) {
                st.active = None;
            }
        }
        _ => {}
    };

    for (v, trk) in voice_tracks.iter_mut().enumerate() {
        let ch = v as u8;
        let mut st_a = ChSnap::default();
        let mut st_b = ChSnap::default();
        let mut kept: Vec<(u64, MidiMsg)> = Vec::with_capacity(trk.len() + 8);
        for &(tick, msg) in trk.iter() {
            if tick >= loop_b {
                break;
            }
            if tick < loop_a {
                apply(&mut st_a, msg);
            }
            apply(&mut st_b, msg);
            kept.push((tick, msg));
        }

        // Only release a note held at B if the same note is NOT already sustaining across A;
        // otherwise let sustaining chords/pads carry seamlessly across the B->A loop boundary!
        if let Some(nb) = st_b.active {
            if st_a.active != Some(nb) {
                kept.push((loop_b, MidiMsg::NoteOff(ch, nb, 0)));
            }
        }

        // Restore any channel controller/program state that drifted between A and B so the
        // looped pass matches the original pass without triggering spurious ProgramChange releases.
        let mut restore: Vec<(u64, MidiMsg)> = Vec::new();
        if st_b.prog != st_a.prog && st_a.active.is_none() {
            restore.push((loop_a, MidiMsg::ProgramChange(ch, st_a.prog)));
        }
        if st_b.pan != st_a.pan {
            restore.push((loop_a, MidiMsg::ControlChange(ch, 10, st_a.pan)));
        }
        if st_b.expr != st_a.expr {
            restore.push((loop_a, MidiMsg::ControlChange(ch, 11, st_a.expr)));
        }
        if st_b.send != st_a.send {
            restore.push((loop_a, MidiMsg::ControlChange(ch, 91, st_a.send)));
        }
        if st_b.pb != st_a.pb {
            restore.push((loop_a, MidiMsg::PitchBend(ch, st_a.pb)));
        }
        if !restore.is_empty() {
            let insert_pos = kept
                .iter()
                .position(|&(t, _)| t >= loop_a)
                .unwrap_or(kept.len());
            kept.splice(insert_pos..insert_pos, restore);
        }

        *trk = kept;
    }
}

fn cycle_to_tick(cycle: u64) -> u64 {
    ((cycle as f64) * TICKS_PER_SEC / (SPC_CLOCK_HZ as f64)).round() as u64
}

fn sdsp_pitch_to_midi(pitch: u16, root_note: u8, fine_cents: i16) -> f64 {
    let p = (pitch.max(1) as f64) / 4096.0;
    (root_note as f64) + (fine_cents as f64 / 100.0) + 12.0 * p.log2()
}

fn semitones_to_pitch_bend(semitones: f64, range_semitones: f64) -> u16 {
    let norm = (semitones / range_semitones.max(1.0)).clamp(-1.0, 1.0);
    (8192.0 + norm * 8191.0).round().clamp(0.0, 16383.0) as u16
}

/// Compute constant-power linear voice amplitude from S-DSP `(VOL_L, VOL_R, gain_scale)`.
fn sdsp_linear_amp(vol_l: i8, vol_r: i8, gain_scale: u8) -> f64 {
    let al = (vol_l as i32).abs() as f64;
    let ar = (vol_r as i32).abs() as f64;
    let mag = (al * al + ar * ar).sqrt();
    (mag / (127.0 * std::f64::consts::SQRT_2)) * (gain_scale as f64 / 127.0)
}

/// Convert S-DSP linear voice volume (`VOL_L`, `VOL_R`, `gain_scale`) normalized against
/// `norm_ref` into TSC-16 logarithmic MIDI volume (`0..=127`, 16 steps per 6 dB) and
/// constant-power pan (`0..=127`, matching `PANL`/`PANR` cosine/sine law).
fn vol_pan_from_sdsp(
    vol_l: i8,
    vol_r: i8,
    gain_scale: u8,
    norm_ref: f64,
    prev_pan: u8,
) -> (u8, u8) {
    let al = (vol_l as i32).abs() as f64;
    let ar = (vol_r as i32).abs() as f64;
    let mag = (al * al + ar * ar).sqrt();
    let lin = (sdsp_linear_amp(vol_l, vol_r, gain_scale) / norm_ref).min(1.0);
    // TSC-16 attenuation is `(127 - vol) * 16` where 256 units = -6 dB (amplitude / 2),
    // so `vol = 127 + 16 * log2(lin)` matches S-DSP linear loudness to the dB.
    let vol = if lin <= 0.0 {
        0
    } else {
        (127.0 + 16.0 * lin.log2()).round().clamp(1.0, 127.0) as u8
    };
    let pan = if mag > 0.0 {
        let theta = ar.atan2(al); // 0 = hard left, pi/4 = center, pi/2 = hard right
        (theta / std::f64::consts::FRAC_PI_2 * 127.0)
            .round()
            .clamp(0.0, 127.0) as u8
    } else {
        prev_pan
    };
    (vol, pan)
}

#[derive(Debug, Clone, Copy)]
enum MidiMsg {
    NoteOff(u8, u8, u8),
    NoteOn(u8, u8, u8),
    ControlChange(u8, u8, u8),
    ProgramChange(u8, u8),
    PitchBend(u8, u16),
}

fn write_vlq(out: &mut Vec<u8>, mut v: u32) {
    let mut buf = [0u8; 5];
    let mut n = 0usize;
    buf[n] = (v & 0x7F) as u8;
    n += 1;
    v >>= 7;
    while v > 0 {
        buf[n] = ((v & 0x7F) as u8) | 0x80;
        n += 1;
        v >>= 7;
    }
    while n > 0 {
        n -= 1;
        out.push(buf[n]);
    }
}

fn wrap_track(body: &[u8]) -> Vec<u8> {
    let mut chunk = Vec::with_capacity(8 + body.len());
    chunk.extend_from_slice(b"MTrk");
    chunk.extend_from_slice(&(body.len() as u32).to_be_bytes());
    chunk.extend_from_slice(body);
    chunk
}

fn push_midi_msg(body: &mut Vec<u8>, msg: MidiMsg) {
    match msg {
        MidiMsg::NoteOff(ch, n, vel) => body.extend_from_slice(&[0x80 | ch, n & 0x7F, vel & 0x7F]),
        MidiMsg::NoteOn(ch, n, vel) => body.extend_from_slice(&[0x90 | ch, n & 0x7F, vel & 0x7F]),
        MidiMsg::ControlChange(ch, cc, val) => {
            body.extend_from_slice(&[0xB0 | ch, cc & 0x7F, val & 0x7F])
        }
        MidiMsg::ProgramChange(ch, prog) => body.extend_from_slice(&[0xC0 | ch, prog & 0x7F]),
        MidiMsg::PitchBend(ch, val) => {
            let lsb = (val & 0x7F) as u8;
            let msb = ((val >> 7) & 0x7F) as u8;
            body.extend_from_slice(&[0xE0 | ch, lsb, msb]);
        }
    }
}

fn encode_smf(
    title: &str,
    voice_tracks: &[Vec<(u64, MidiMsg)>; 8],
    smf_format: u8,
    loop_points: Option<(u64, u64)>,
) -> Vec<u8> {
    let mut out = Vec::new();
    let format: u16 = if smf_format == 1 { 1 } else { 0 };
    let ntrks: u16 = if format == 0 { 1 } else { 1 + 8 };

    // MThd: Format 0 (1 track) or Format 1 (9 tracks: 1 tempo + 8 voice tracks), PPQN = 480.
    out.extend_from_slice(b"MThd");
    out.extend_from_slice(&6u32.to_be_bytes());
    out.extend_from_slice(&format.to_be_bytes());
    out.extend_from_slice(&ntrks.to_be_bytes());
    out.extend_from_slice(&PPQN.to_be_bytes());

    let push_header_meta = |buf: &mut Vec<u8>| {
        let title_bytes = title.as_bytes();
        write_vlq(buf, 0);
        buf.extend_from_slice(&[0xFF, 0x03]);
        write_vlq(buf, title_bytes.len() as u32);
        buf.extend_from_slice(title_bytes);

        write_vlq(buf, 0);
        buf.extend_from_slice(&[
            0xFF,
            0x51,
            0x03,
            ((TEMPO_US_PER_QUARTER >> 16) & 0xFF) as u8,
            ((TEMPO_US_PER_QUARTER >> 8) & 0xFF) as u8,
            (TEMPO_US_PER_QUARTER & 0xFF) as u8,
        ]);
    };

    if format == 0 {
        let mut body = Vec::new();
        push_header_meta(&mut body);

        enum TrackItem {
            Midi(MidiMsg),
            Marker(u8),
        }
        let mut merged: Vec<(u64, usize, usize, TrackItem)> = Vec::new();
        for (v, events) in voice_tracks.iter().enumerate() {
            for (seq, &(tick, msg)) in events.iter().enumerate() {
                merged.push((tick, v + 1, seq, TrackItem::Midi(msg)));
            }
        }
        if let Some((loop_a, loop_b)) = loop_points {
            // Place "A" before notes at loop_a (or after tick-0 setup if loop_a == 0),
            // and "B" after any NoteOff at loop_b.
            let a_prio = if loop_a == 0 { 9 } else { 0 };
            merged.push((loop_a, a_prio, 0, TrackItem::Marker(b'A')));
            merged.push((loop_b, 10, usize::MAX, TrackItem::Marker(b'B')));
        }
        merged.sort_by_key(|&(tick, prio, seq, _)| (tick, prio, seq));

        let mut prev_tick = 0u64;
        for (tick, _, _, item) in merged {
            let delta = tick.saturating_sub(prev_tick) as u32;
            prev_tick = tick.max(prev_tick);
            write_vlq(&mut body, delta);
            match item {
                TrackItem::Midi(msg) => push_midi_msg(&mut body, msg),
                TrackItem::Marker(m) => body.extend_from_slice(&[0xFF, 0x06, 0x01, m]),
            }
        }
        write_vlq(&mut body, 0);
        body.extend_from_slice(&[0xFF, 0x2F, 0x00]);
        out.extend_from_slice(&wrap_track(&body));
        return out;
    }

    // Track 0: Title + Tempo (120 BPM) + optional Falcom A/B loop markers.
    let mut meta = Vec::new();
    push_header_meta(&mut meta);
    let mut meta_tick = 0u64;
    if let Some((loop_a, loop_b)) = loop_points {
        write_vlq(&mut meta, loop_a.saturating_sub(meta_tick) as u32);
        meta.extend_from_slice(&[0xFF, 0x06, 0x01, b'A']);
        meta_tick = loop_a;
        write_vlq(&mut meta, loop_b.saturating_sub(meta_tick) as u32);
        meta.extend_from_slice(&[0xFF, 0x06, 0x01, b'B']);
    }
    write_vlq(&mut meta, 0);
    meta.extend_from_slice(&[0xFF, 0x2F, 0x00]);
    out.extend_from_slice(&wrap_track(&meta));

    // Tracks 1..=8: S-DSP voices 0..=7 on MIDI channels 0..=7.
    for (v, events) in voice_tracks.iter().enumerate() {
        let mut body = Vec::new();
        let name = format!("S-DSP Voice {}", v);
        let name_bytes = name.as_bytes();
        write_vlq(&mut body, 0);
        body.extend_from_slice(&[0xFF, 0x03]);
        write_vlq(&mut body, name_bytes.len() as u32);
        body.extend_from_slice(name_bytes);

        let mut prev_tick = 0u64;
        for &(tick, msg) in events {
            let delta = tick.saturating_sub(prev_tick) as u32;
            prev_tick = tick.max(prev_tick);
            write_vlq(&mut body, delta);
            push_midi_msg(&mut body, msg);
        }
        write_vlq(&mut body, 0);
        body.extend_from_slice(&[0xFF, 0x2F, 0x00]);
        out.extend_from_slice(&wrap_track(&body));
    }

    out
}
