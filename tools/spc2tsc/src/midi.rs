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
/// TSC-16 MIDI router uses ±2 semitones pitch bend range.
const PITCH_BEND_SEMITONES: f64 = 2.0;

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

/// Build a trace-guided `PatchSet` and matching SMF Format 1 byte stream.
pub fn build_bank_and_midi(
    trace: &SpcTrace,
    title: &str,
    autopitch: bool,
) -> Result<(PatchSet, Vec<u8>, Vec<String>), String> {
    let mut log_lines = Vec::new();
    let reverb = reverb_from_echo(trace.echo);

    // 1. Collect all unique instruments actually keyed on during playback.
    let mut full_order: Vec<(InstKey, VoiceInstrument)> = Vec::new();
    let mut full_seen: HashMap<InstKey, usize> = HashMap::new();
    for ev in &trace.events {
        if let TraceEventKind::KeyOn { inst, .. } = ev.kind {
            let key = make_inst_key(inst, false);
            if !full_seen.contains_key(&key) {
                full_seen.insert(key, full_order.len());
                full_order.push((key, inst));
            }
        }
    }

    if full_order.is_empty() {
        return Err("No S-DSP KeyOn events were recorded during SPC trace".to_string());
    }

    let compact = full_order.len() > 64;
    let mut inst_order: Vec<(InstKey, VoiceInstrument)> = Vec::new();
    let mut inst_seen: HashMap<InstKey, usize> = HashMap::new();
    if compact {
        for ev in &trace.events {
            if let TraceEventKind::KeyOn { inst, .. } = ev.kind {
                let key = make_inst_key(inst, true);
                if !inst_seen.contains_key(&key) {
                    inst_seen.insert(key, inst_order.len());
                    inst_order.push((key, inst));
                }
            }
        }
    } else {
        inst_order = full_order;
    }

    // 2. Decode BRR samples and construct StandalonePatch entries.
    let dir_base = (trace.dir_page as usize) << 8;
    let mut pool: Vec<StandalonePatch> = Vec::new();
    let mut key_to_ref: HashMap<InstKey, PatchPitchRef> = HashMap::new();

    for (key, inst) in inst_order {
        if pool.len() >= 64 {
            break;
        }
        let slot = pool.len() as u8;
        let hint = VoiceHint {
            adsr1: inst.adsr1,
            adsr2: inst.adsr2,
            echo_on: true,
            pan: 0,
        };

        if inst.noise {
            let mut params = build_patch_params(true, Some(hint));
            params.pan = 0;
            params.send = 127;
            pool.push(StandalonePatch {
                name: format!("SPC {:02X} Noise", inst.srcn),
                builtin_sample: None,
                use_noise: true,
                params,
                sample: None,
                fm_mod: None,
                reverb,
            });
            key_to_ref.insert(
                key,
                PatchPitchRef {
                    slot,
                    root_note: 60,
                    fine_cents: 0,
                    is_noise: true,
                },
            );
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

        let (root_note, fine_cents) = if autopitch && brr.loop_enabled {
            estimate_loop_pitch(&brr.samples, brr.loop_start as usize).unwrap_or((69, 0))
        } else {
            (69, 0)
        };

        let mut pcm = Vec::with_capacity(brr.samples.len() * 2);
        for &s in &brr.samples {
            pcm.extend_from_slice(&s.to_le_bytes());
        }

        let kind = if brr.loop_enabled { "Loop" } else { "1Shot" };
        let mut params = build_patch_params(brr.loop_enabled, Some(hint));
        // Keep patch pan neutral and send full so MIDI CC 10 & CC 91 control them directly.
        params.pan = 0;
        params.send = 127;

        let sample = StandaloneSample {
            name: format!("BRR_{:02X}", inst.srcn),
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

        log_lines.push(format!(
            "  #{slot:02} SRCN={:02X} ADSR={:02X}/{:02X}  {:>5} smpl ({:>4.1} KB)  {:<5}  root=N{root_note}({fine_cents:+}c)",
            inst.srcn,
            inst.adsr1,
            inst.adsr2,
            brr.samples.len(),
            (brr.samples.len() * 2) as f32 / 1024.0,
            kind,
        ));

        pool.push(StandalonePatch {
            name: format!("SPC {:02X} {kind}", inst.srcn),
            builtin_sample: None,
            use_noise: false,
            params,
            sample: Some(sample),
            fm_mod: None,
            reverb,
        });
        key_to_ref.insert(
            key,
            PatchPitchRef {
                slot,
                root_note,
                fine_cents,
                is_noise: false,
            },
        );
    }

    if pool.is_empty() {
        return Err("No valid BRR/noise instruments found for traced events".to_string());
    }

    // 3. Configure PatchSet for 8 MIDI channels (ch 1..=8), 2 voices each = 16 voices total.
    let mut patches: Vec<Option<StandalonePatch>> = vec![None; 64];
    let mut slot_refs: Vec<Option<usize>> = vec![None; 64];
    for (i, p) in pool.iter().take(64).enumerate() {
        patches[i] = Some(p.clone());
        slot_refs[i] = Some(i);
    }

    let mut midi_channels = [MidiChannelConfig::default(); 16];
    for ch in 0..8 {
        midi_channels[ch] = MidiChannelConfig {
            enabled: true,
            fm_2op: false,
            polyphony: 2,
            program: 0,
        };
    }

    // 4. Convert traced voice events into per-channel MIDI event lists.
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

    // Initialize channel defaults at tick 0.
    for v in 0..8u8 {
        let trk = &mut voice_tracks[v as usize];
        trk.push((0, MidiMsg::ControlChange(v, 7, 127)));
        trk.push((0, MidiMsg::ControlChange(v, 10, 64)));
        trk.push((0, MidiMsg::ControlChange(v, 11, 127)));
        trk.push((0, MidiMsg::ControlChange(v, 91, 0)));
        trk.push((0, MidiMsg::PitchBend(v, 8192)));
    }

    for ev in &trace.events {
        let v = (ev.voice & 0x07) as usize;
        let ch = v as u8;
        let tick = cycle_to_tick(ev.cycle);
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

                let key = make_inst_key(inst, compact);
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
                let (vol, pan) = vol_pan_from_sdsp(vol_l, vol_r, gain_scale, st.cc_pan);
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
                    let pb = semitones_to_pitch_bend(midi_f - note as f64);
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
                    let pb = semitones_to_pitch_bend(midi_f - note as f64);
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
                    let (vol, pan) = vol_pan_from_sdsp(vol_l, vol_r, gain_scale, st.cc_pan);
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

    for v in 0..8 {
        if let Some(prog) = initial_prog[v] {
            midi_channels[v].program = prog;
        }
    }

    let patch_set = PatchSet {
        pool,
        slot_refs,
        patches,
        master_vol: 127,
        rev_level: reverb.level,
        rev_time: reverb.time,
        rev_damp: reverb.damp,
        rev_predly: reverb.predly,
        midi_channels,
    };

    let smf = encode_smf(title, &voice_tracks);
    let secs = trace.total_cycles as f64 / SPC_CLOCK_HZ as f64;
    log_lines.insert(
        0,
        format!(
            "Traced SPC '{title}' ({secs:.1}s, DIR=0x{:02X}, Echo lvl={} time={} pre={}ms): {} patches, {} notes across 8 channels",
            trace.dir_page,
            reverb.level,
            reverb.time,
            reverb.predly,
            patch_set.pool.len(),
            total_notes
        ),
    );

    Ok((patch_set, smf, log_lines))
}

fn cycle_to_tick(cycle: u64) -> u64 {
    ((cycle as f64) * TICKS_PER_SEC / (SPC_CLOCK_HZ as f64)).round() as u64
}

fn sdsp_pitch_to_midi(pitch: u16, root_note: u8, fine_cents: i16) -> f64 {
    let p = (pitch.max(1) as f64) / 4096.0;
    (root_note as f64) + (fine_cents as f64 / 100.0) + 12.0 * p.log2()
}

fn semitones_to_pitch_bend(semitones: f64) -> u16 {
    let norm = (semitones / PITCH_BEND_SEMITONES).clamp(-1.0, 1.0);
    (8192.0 + norm * 8191.0).round().clamp(0.0, 16383.0) as u16
}

/// Convert S-DSP linear voice volume (`VOL_L`, `VOL_R`, `gain_scale`) into
/// TSC-16 logarithmic MIDI volume (`0..=127`, 16 steps per 6 dB) and pan (`0..=127`).
fn vol_pan_from_sdsp(vol_l: i8, vol_r: i8, gain_scale: u8, prev_pan: u8) -> (u8, u8) {
    let al = (vol_l as i32).abs();
    let ar = (vol_r as i32).abs();
    let lin = ((al.max(ar).min(127) * (gain_scale as i32)) as f64) / (127.0 * 127.0);
    // TSC-16 attenuation is `(127 - vol) * 16` where 256 units = -6 dB (amplitude / 2),
    // so `vol = 127 + 16 * log2(lin)` matches S-DSP linear loudness to the dB.
    let vol = if lin <= 0.0 {
        0
    } else {
        (127.0 + 16.0 * lin.log2()).round().clamp(1.0, 127.0) as u8
    };
    let sum = al + ar;
    let pan = if sum > 0 {
        (64 + ((ar - al) * 63) / sum).clamp(0, 127) as u8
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

fn encode_smf(title: &str, voice_tracks: &[Vec<(u64, MidiMsg)>; 8]) -> Vec<u8> {
    let mut out = Vec::new();
    let ntrks: u16 = 1 + 8;

    // MThd: Format 1, 9 tracks (1 tempo + 8 voice tracks), PPQN = 480.
    out.extend_from_slice(b"MThd");
    out.extend_from_slice(&6u32.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&ntrks.to_be_bytes());
    out.extend_from_slice(&PPQN.to_be_bytes());

    // Track 0: Title + Tempo (120 BPM).
    let mut meta = Vec::new();
    let title_bytes = title.as_bytes();
    write_vlq(&mut meta, 0);
    meta.extend_from_slice(&[0xFF, 0x03]);
    write_vlq(&mut meta, title_bytes.len() as u32);
    meta.extend_from_slice(title_bytes);

    write_vlq(&mut meta, 0);
    meta.extend_from_slice(&[
        0xFF,
        0x51,
        0x03,
        ((TEMPO_US_PER_QUARTER >> 16) & 0xFF) as u8,
        ((TEMPO_US_PER_QUARTER >> 8) & 0xFF) as u8,
        (TEMPO_US_PER_QUARTER & 0xFF) as u8,
    ]);
    // End of track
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
        write_vlq(&mut body, 0);
        body.extend_from_slice(&[0xFF, 0x2F, 0x00]);
        out.extend_from_slice(&wrap_track(&body));
    }

    out
}
