mod analysis;
mod fitter;
mod mucom_mml;
mod opna_voice;
mod song_render;
mod wav_out;

use std::fs;
use std::path::{Path, PathBuf};

use tsc_synth::registers::{Patch, SampleEntry};
use tsc_ui::bank::{PatchParams, PatchReverb, PatchSet, StandalonePatch, StandaloneSample};

use crate::fitter::{FittedVoice, fit_opna_voice};
use crate::opna_voice::MucomVoice;
use crate::wav_out::write_wav_mono_48k;

/// Convert a fitted `Patch` + `pcm_i8` + `SampleEntry` into a `StandalonePatch` for `.tscbank`.
fn to_standalone_patch(fv: &FittedVoice) -> StandalonePatch {
    let p: Patch = fv.patch_fitted;
    let e: SampleEntry = fv.sample_entry;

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

    let params = PatchParams {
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
    };

    let pcm_u8: Vec<u8> = fv.pcm_i8.iter().map(|&s| s as u8).collect();
    let sample = StandaloneSample {
        name: format!("@{:03}_{}", fv.voice_id, fv.name),
        pcm: pcm_u8,
        is_16bit: false,
        loop_enabled: e.is_loop(),
        ping_pong: e.is_ping_pong(),
        start: e.start,
        loop_start: e.loop_start,
        loop_end: e.loop_end,
        source_rate: e.rate,
        root_note: 69, // RATE is already normalized to A4 (69)
        fine_cents: 0,
        pack_16bit: None,
        pack_rate: None,
    };

    StandalonePatch {
        name: format!("@{:03} {} ({})", fv.voice_id, fv.name, fv.tier.label()),
        builtin_sample: None,
        use_noise: false,
        params,
        sample: Some(sample),
        fm_mod: None,
        reverb: PatchReverb::default(),
    }
}

fn run_lfo_cutoff_demo(bank_bytes: &[u8], out_dir: &Path) {
    use crate::fitter::render_tsc_voice;
    use tsc_synth::registers::Slot;

    let hold_sec = 1.40;
    let release_sec = 0.45;
    let gap = vec![0.0f32; (0.25 * 48_000.0) as usize];
    let big_gap = vec![0.0f32; (0.60 * 48_000.0) as usize];

    let mut all = Vec::new();
    println!("=== LFO -> SVF Cutoff Demo (OPNA | LP Off | LP Med | LP Deep | Notch Phaser) ===");

    for &(vid, midi_note) in &[(21usize, 64u8), (85usize, 64u8)] {
        let voice = MucomVoice::from_bank(bank_bytes, vid).unwrap();
        let fv = fit_opna_voice(&voice, midi_note, hold_sec, release_sec, None);

        // 1. OPNA reference
        let mut seq = Vec::new();
        seq.extend_from_slice(&fv.opna_audio);
        seq.extend_from_slice(&gap);

        // Base patch with LFO active right after short fade-in so sweep is super clear
        let mut p_off = fv.patch_fitted;
        p_off.lfo.cutoff_depth = 0;

        // 2. LFO -> Cutoff OFF
        let a_off = render_tsc_voice(&fv.pcm_i8, fv.sample_entry, p_off, midi_note, hold_sec, release_sec);
        seq.extend_from_slice(&a_off);
        seq.extend_from_slice(&gap);

        // 3. Notch fade-in @ ~60 ms (time[0]=52, smooth drop=40)
        let mut p_n1 = p_off;
        p_n1.lfo.mode = 1 << 3; // Sine + KeySync
        p_n1.lfo.rate = 80; // 3.04 Hz
        p_n1.lfo.amp_depth = 0;
        p_n1.lfo.cutoff_depth = 18;
        p_n1.filter_mode = 4; // Notch
        p_n1.filter_cutoff = (midi_note as u16) * 256 + 26 * 256;
        p_n1.filter_keytrack = 0;
        p_n1.filter_reso = 16;
        p_n1.eg[1] = tsc_synth::registers::EgParams {
            time: [52, 0, 40, 0, p_off.eg[0].time[4].max(32)],
            level: [127, 127, 0, 0, 0],
            ks: 2,
        };
        p_n1.slots[1] = Slot { eg: 1, dest: 3, depth: 96 };
        p_n1.eg[2].time[0] = 52;
        p_n1.eg[2].time[1] = 40;
        let a_n1 = render_tsc_voice(&fv.pcm_i8, fv.sample_entry, p_n1, midi_note, hold_sec, release_sec);
        seq.extend_from_slice(&a_n1);
        seq.extend_from_slice(&gap);

        // 4. Notch fade-in @ ~100 ms (time[0]=62, smooth drop=44)
        let mut p_n2 = p_n1;
        p_n2.eg[1].time[0] = 62;
        p_n2.eg[1].time[2] = 44;
        p_n2.eg[2].time[0] = 62;
        p_n2.eg[2].time[1] = 44;
        let a_n2 = render_tsc_voice(&fv.pcm_i8, fv.sample_entry, p_n2, midi_note, hold_sec, release_sec);
        seq.extend_from_slice(&a_n2);
        seq.extend_from_slice(&gap);

        // 5. Notch fade-in @ ~140 ms (time[0]=70, smooth drop=44)
        let mut p_n3 = p_n1;
        p_n3.eg[1].time[0] = 70;
        p_n3.eg[1].time[2] = 44;
        p_n3.eg[2].time[0] = 70;
        p_n3.eg[2].time[1] = 44;
        let a_n3 = render_tsc_voice(&fv.pcm_i8, fv.sample_entry, p_n3, midi_note, hold_sec, release_sec);
        seq.extend_from_slice(&a_n3);

        let per_path = out_dir.join(format!("lfo_demo_v{:03}_{}.wav", vid, fv.name));
        write_wav_mono_48k(&per_path, &seq).expect("failed to write demo wav");
        println!("  Wrote {}", per_path.display());

        all.extend_from_slice(&seq);
        all.extend_from_slice(&big_gap);
    }

    let all_path = out_dir.join("lfo_cutoff_demo.wav");
    write_wav_mono_48k(&all_path, &all).expect("failed to write combined demo wav");
    println!("  Wrote {}", all_path.display());
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--song" || a == "--ch-check" || a == "--midi") {
        let mut muc_path: Option<PathBuf> = None;
        let mut pack_bits: u8 = 8;
        let mut max_rate: Option<u32> = None;
        let mut rate_div: u32 = 1;
        let mut smf_format: u8 = 0;
        let mut out_suffix = String::new();
        let mut idx = 1usize;
        while idx < args.len() {
            match args[idx].as_str() {
                "--song" | "--ch-check" | "--midi" => {}
                "--smf-format" => {
                    if let Some(v) = args.get(idx + 1).and_then(|s| s.parse::<u8>().ok()) {
                        if v > 1 {
                            eprintln!("Invalid --smf-format value (expected 0 or 1): {v}");
                            std::process::exit(1);
                        }
                        smf_format = v;
                        idx += 1;
                    }
                }
                "--bits" => {
                    if let Some(v) = args.get(idx + 1).and_then(|s| s.parse::<u8>().ok()) {
                        pack_bits = if v >= 16 { 16 } else { 8 };
                        idx += 1;
                    }
                }
                "--max-rate" => {
                    if let Some(v) = args.get(idx + 1).and_then(|s| s.parse::<u32>().ok()) {
                        max_rate = Some(v.clamp(2_000, 48_000));
                        idx += 1;
                    }
                }
                "--rate-div" => {
                    if let Some(v) = args.get(idx + 1).and_then(|s| s.parse::<u32>().ok()) {
                        rate_div = v.clamp(1, 8);
                        idx += 1;
                    }
                }
                "--suffix" => {
                    if let Some(v) = args.get(idx + 1) {
                        out_suffix = v.clone();
                        idx += 1;
                    }
                }
                other if !other.starts_with("--") && muc_path.is_none() => {
                    muc_path = Some(PathBuf::from(other));
                }
                _ => {}
            }
            idx += 1;
        }
        let muc_path = muc_path.unwrap_or_else(|| {
            PathBuf::from("tmp/mucom88win_yk2mml191012/MISTY_BLUE_MML/disco1.muc")
        });
        let base = muc_path.parent().unwrap_or_else(|| Path::new("."));
        let base_stem = muc_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("song")
            .to_string();
        let stem = if out_suffix.is_empty() {
            base_stem.clone()
        } else {
            format!("{base_stem}_{out_suffix}")
        };
        let muc_bytes = fs::read(&muc_path)
            .unwrap_or_else(|e| panic!("read {}: {e}", muc_path.display()));
        let muc_text = String::from_utf8_lossy(&muc_bytes);

        let mut voice_file = "mistyvoice.dat".to_string();
        let mut pcm_file = "mistypcm.bin".to_string();
        for line in muc_text.lines() {
            let l = line.trim();
            if let Some(rest) = l.strip_prefix("#voice") {
                let f = rest.trim();
                if !f.is_empty() {
                    voice_file = f.to_string();
                }
            } else if let Some(rest) = l.strip_prefix("#pcm") {
                let f = rest.trim();
                if !f.is_empty() {
                    pcm_file = f.to_string();
                }
            }
        }

        let song = mucom_mml::parse_mucom_mml(&muc_text);
        let voice_bank = fs::read(base.join(&voice_file))
            .unwrap_or_else(|e| panic!("read {}: {e}", base.join(&voice_file).display()));
        let pcm_bin = fs::read(base.join(&pcm_file)).unwrap_or_default();
        let adpcm_bank = mucom_mml::load_mucom_pcm_bank(&pcm_bin);
        let out_dir = PathBuf::from("tmp/opna2tsc_out");
        fs::create_dir_all(&out_dir).expect("mkdir out");
        let fmt = song_render::ExportFormat {
            pack_16bit: pack_bits == 16,
            max_rate,
            rate_div,
            smf_format,
        };
        if args.iter().any(|a| a == "--ch-check") {
            song_render::run_channel_check(&song, &voice_bank, &adpcm_bank, &out_dir);
        } else if args.iter().any(|a| a == "--midi") {
            song_render::export_mucom_midi_and_bank(
                &song,
                &voice_bank,
                &adpcm_bank,
                &out_dir,
                &base_stem,
                &stem,
                fmt,
            );
        } else {
            song_render::render_disco1_comparison(&song, &voice_bank, &adpcm_bank, &out_dir);
            song_render::export_mucom_midi_and_bank(
                &song,
                &voice_bank,
                &adpcm_bank,
                &out_dir,
                &base_stem,
                &stem,
                fmt,
            );
        }
        return;
    }
    if args.iter().any(|a| a == "--lfo-demo") {
        let voice_dat = PathBuf::from("tmp/mucom88win_yk2mml191012/MISTY_BLUE_MML/mistyvoice.dat");
        let out_dir = PathBuf::from("tmp/opna2tsc_out");
        fs::create_dir_all(&out_dir).expect("failed to create output directory");
        let bank_bytes = fs::read(&voice_dat).expect("failed to read voice dat");
        run_lfo_cutoff_demo(&bank_bytes, &out_dir);
        return;
    }
    let voice_dat = args
        .get(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("tmp/mucom88win_yk2mml191012/MISTY_BLUE_MML/mistyvoice.dat"));
    let out_dir = args
        .get(2)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("tmp/opna2tsc_out"));

    fs::create_dir_all(&out_dir).expect("failed to create output directory");
    let bank_bytes = fs::read(&voice_dat)
        .unwrap_or_else(|e| panic!("failed to read {}: {}", voice_dat.display(), e));

    // The 10 FM voices used in disco1.muc, paired with their musical register in disco1.muc
    let disco1_voices: &[(usize, u8)] = &[
        (104, 67), // psgsnd  (G4)
        (21, 64),  // brs1    (E4)
        (125, 40), // ebassy  (E2)
        (134, 64), // 7thv03  (E4)
        (85, 64),  // v085    (E4)
        (90, 52),  // orc1    (E3)
        (91, 52),  // orc2    (E3)
        (108, 52), // orc004  (E3)
        (93, 67),  // p_bell  (G4)
        (59, 57),  // cowb    (A3)
    ];

    let hold_sec = 0.90;
    let release_sec = 0.45;
    let silence_short = vec![0.0f32; (0.20 * 48_000.0) as usize];
    let silence_gap = vec![0.0f32; (0.45 * 48_000.0) as usize];

    println!("=== OPNA -> TSC-16 Pattern A (2v ALG4) + Pattern B (LFO / Frozen-Loop) Benchmark ===\n");
    println!(
        "{:<5} {:<8} {:<4} | {:<11} {:>6} {:>6} {:>6} {:>7} | {:>8} {:>9}",
        "@ID", "Name", "Note", "Strategy", "SR", "Atk", "Loop", "Bytes", "LSD", "1v-Fback"
    );
    println!("{}", "-".repeat(94));

    let mut patch_set = PatchSet::default_bank();
    for s in 0..64 {
        patch_set.clear_slot(s);
    }

    let mut all_ab_wav: Vec<f32> = Vec::new();
    let mut total_bytes = 0usize;
    let mut slot_cursor = 0usize;

    for &(vid, midi_note) in disco1_voices.iter() {
        let voice = MucomVoice::from_bank(&bank_bytes, vid)
            .unwrap_or_else(|| panic!("voice @{} not found in bank", vid));

        let rich = fit_opna_voice(&voice, midi_note, hold_sec, release_sec, None);
        let bytes = rich.total_pcm_bytes();
        total_bytes += bytes;

        let fb_str = match rich.lsd_fallback_db {
            Some(fb) => format!("{:>6.2}dB", fb),
            None => "      — ".to_string(),
        };

        println!(
            "@{:<4} {:<8} {:<4} | {:<11} {:>4.1}k {:>4.0}ms {:>4.0}ms {:>6}B | {:>6.2}dB {:>9}",
            vid,
            rich.name,
            midi_note,
            rich.tier.label(),
            rich.sample_rate_hz as f64 / 1000.0,
            rich.atk_ms,
            rich.loop_ms,
            bytes,
            rich.lsd_fitted_db,
            fb_str,
        );

        // Save per-voice A/B WAV:
        // - For Pattern A (2-voice): [OPNA] -> [1v Fallback] -> [2v Detuned]
        // - Otherwise: [OPNA] -> [TSC Fitted]
        let mut ab = Vec::new();
        ab.extend_from_slice(&rich.opna_audio);
        ab.extend_from_slice(&silence_short);
        if let Some(ref fb_audio) = rich.tsc_fallback_audio {
            ab.extend_from_slice(fb_audio);
            ab.extend_from_slice(&silence_short);
        }
        ab.extend_from_slice(&rich.tsc_fitted_audio);
        let wav_path = out_dir.join(format!("v{:03}_{}_ab.wav", vid, rich.name));
        write_wav_mono_48k(&wav_path, &ab).expect("failed to write wav");

        // Append to combined showcase WAV: [OPNA] -> [TSC Fitted]
        all_ab_wav.extend_from_slice(&rich.opna_audio);
        all_ab_wav.extend_from_slice(&silence_short);
        all_ab_wav.extend_from_slice(&rich.tsc_fitted_audio);
        all_ab_wav.extend_from_slice(&silence_gap);

        let sp = to_standalone_patch(&rich);
        if slot_cursor < 64 {
            patch_set.set_slot(slot_cursor, Some(sp));
            slot_cursor += 1;
        }
    }

    println!("{}", "-".repeat(94));
    println!(
        "Total PCM SRAM (all 10 FM voices): {} B ({:.2} KiB / 256 KiB = {:.1}%)",
        total_bytes,
        total_bytes as f64 / 1024.0,
        (total_bytes as f64 / 262144.0) * 100.0
    );

    let all_wav_path = out_dir.join("disco1_all10_ab.wav");
    write_wav_mono_48k(&all_wav_path, &all_ab_wav).expect("failed to write showcase wav");

    let bank_path = out_dir.join("disco1_fm.tscbank");
    let json = serde_json::to_string_pretty(&patch_set).expect("failed to serialize tscbank");
    fs::write(&bank_path, json).expect("failed to write tscbank");

    println!("\nOutputs written to {}:", Path::new(&out_dir).display());
    println!("  - {} (OPNA vs TSC-16 showcase for all 10 voices)", all_wav_path.display());
    println!("  - {} (loadable in TSC-16 VST / Web Synth)", bank_path.display());
    println!("  - vNNN_<name>_ab.wav (OPNA -> TSC NoFilter -> TSC Fitted per voice)");
}
