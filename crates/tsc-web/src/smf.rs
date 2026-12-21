//! Zero-dependency Standard MIDI File (SMF Format 0 & 1) parser and playback sequencer
//! for the TSC-16 Web Synthesizer.

#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SmfEventKind {
    NoteOff { ch: u8, note: u8 },
    NoteOn { ch: u8, note: u8, vel: u8 },
    ControlChange { ch: u8, cc: u8, val: u8 },
    ProgramChange { ch: u8, program: u8 },
    PitchBend { ch: u8, normalized: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SmfEvent {
    pub time_sec: f64,
    pub kind: SmfEventKind,
}

#[derive(Debug, Clone)]
pub struct SmfSong {
    pub name: String,
    pub events: Vec<SmfEvent>,
    pub duration_sec: f64,
    /// Optional Falcom-style SMF Marker loop points (`FF 06 01 41` "A" -> `FF 06 01 42` "B").
    pub loop_start_sec: Option<f64>,
    pub loop_end_sec: Option<f64>,
    /// Bitmask of MIDI channels `0..16` that contain at least one Note On.
    pub used_channels: u16,
    /// Peak simultaneous active notes per MIDI channel (for auto-routing).
    pub channel_max_poly: [u8; 16],
}

#[derive(Debug, Clone, Copy)]
struct RawEvent {
    tick: u64,
    order: usize,
    kind: RawKind,
}

#[derive(Debug, Clone, Copy)]
enum RawKind {
    Midi(SmfEventKind),
    Tempo(u32),
    MarkerA,
    MarkerB,
    EndOfTrack,
}

fn read_u16_be(data: &[u8], pos: &mut usize) -> Result<u16, String> {
    if *pos + 2 > data.len() {
        return Err("Unexpected EOF reading u16".into());
    }
    let v = u16::from_be_bytes([data[*pos], data[*pos + 1]]);
    *pos += 2;
    Ok(v)
}

fn read_u32_be(data: &[u8], pos: &mut usize) -> Result<u32, String> {
    if *pos + 4 > data.len() {
        return Err("Unexpected EOF reading u32".into());
    }
    let v = u32::from_be_bytes([
        data[*pos],
        data[*pos + 1],
        data[*pos + 2],
        data[*pos + 3],
    ]);
    *pos += 4;
    Ok(v)
}

fn read_vlq(data: &[u8], pos: &mut usize) -> Result<u32, String> {
    let mut val: u32 = 0;
    for _ in 0..4 {
        if *pos >= data.len() {
            return Err("Unexpected EOF reading VLQ".into());
        }
        let b = data[*pos];
        *pos += 1;
        val = (val << 7) | (b & 0x7f) as u32;
        if (b & 0x80) == 0 {
            return Ok(val);
        }
    }
    Ok(val)
}

impl SmfSong {
    pub fn parse(name: impl Into<String>, data: &[u8]) -> Result<Self, String> {
        let mut pos = 0usize;
        if data.len() < 14 || &data[0..4] != b"MThd" {
            return Err("Not a valid MIDI file (missing MThd header)".into());
        }
        pos += 4;
        let hdr_len = read_u32_be(data, &mut pos)? as usize;
        if hdr_len < 6 || pos + hdr_len > data.len() {
            return Err("Invalid MThd header length".into());
        }
        let format = read_u16_be(data, &mut pos)?;
        let num_tracks = read_u16_be(data, &mut pos)?;
        let division = read_u16_be(data, &mut pos)?;
        if format > 2 {
            return Err(format!("Unsupported SMF format {format}"));
        }
        // Skip any extra header bytes
        pos = 8 + hdr_len;

        let mut raw_events: Vec<RawEvent> = Vec::new();
        let mut order: usize = 0;
        let mut tracks_parsed: u16 = 0;

        while pos + 8 <= data.len() && tracks_parsed < num_tracks {
            let chunk_id = &data[pos..pos + 4];
            pos += 4;
            let chunk_len = read_u32_be(data, &mut pos)? as usize;
            let chunk_end = pos.saturating_add(chunk_len).min(data.len());
            if chunk_id != b"MTrk" {
                pos = chunk_end;
                continue;
            }
            tracks_parsed += 1;

            let mut tick: u64 = 0;
            let mut running_status: u8 = 0;
            while pos < chunk_end {
                let delta = match read_vlq(data, &mut pos) {
                    Ok(d) => d as u64,
                    Err(_) => break,
                };
                tick = tick.saturating_add(delta);
                if pos >= chunk_end {
                    break;
                }

                let first = data[pos];
                let status = if first & 0x80 != 0 {
                    pos += 1;
                    if first < 0xF0 {
                        running_status = first;
                    } else if first == 0xF0 || first == 0xF7 {
                        running_status = 0;
                    }
                    first
                } else {
                    if running_status == 0 {
                        break;
                    }
                    running_status
                };

                if status == 0xFF {
                    if pos >= chunk_end {
                        break;
                    }
                    let meta_type = data[pos];
                    pos += 1;
                    let meta_len = match read_vlq(data, &mut pos) {
                        Ok(l) => l as usize,
                        Err(_) => break,
                    };
                    let meta_end = pos.saturating_add(meta_len).min(chunk_end);
                    if meta_type == 0x51 && meta_len == 3 && pos + 3 <= chunk_end {
                        let us_per_q = ((data[pos] as u32) << 16)
                            | ((data[pos + 1] as u32) << 8)
                            | (data[pos + 2] as u32);
                        if us_per_q > 0 {
                            raw_events.push(RawEvent {
                                tick,
                                order,
                                kind: RawKind::Tempo(us_per_q),
                            });
                            order += 1;
                        }
                    } else if meta_type == 0x06 && meta_len == 1 && pos < chunk_end {
                        match data[pos] {
                            b'A' => {
                                raw_events.push(RawEvent {
                                    tick,
                                    order,
                                    kind: RawKind::MarkerA,
                                });
                                order += 1;
                            }
                            b'B' => {
                                raw_events.push(RawEvent {
                                    tick,
                                    order,
                                    kind: RawKind::MarkerB,
                                });
                                order += 1;
                            }
                            _ => {}
                        }
                    } else if meta_type == 0x2F {
                        raw_events.push(RawEvent {
                            tick,
                            order,
                            kind: RawKind::EndOfTrack,
                        });
                        order += 1;
                        break;
                    }
                    pos = meta_end;
                } else if status == 0xF0 || status == 0xF7 {
                    let syx_len = match read_vlq(data, &mut pos) {
                        Ok(l) => l as usize,
                        Err(_) => break,
                    };
                    pos = pos.saturating_add(syx_len).min(chunk_end);
                } else {
                    let kind = status & 0xF0;
                    let ch = status & 0x0F;
                    let need_two = !matches!(kind, 0xC0 | 0xD0);
                    let need_bytes = if need_two { 2 } else { 1 };
                    if pos + need_bytes > chunk_end {
                        break;
                    }
                    let d1 = data[pos] & 0x7F;
                    let d2 = if need_two { data[pos + 1] & 0x7F } else { 0 };
                    pos += need_bytes;

                    let ev = match kind {
                        0x80 => Some(SmfEventKind::NoteOff { ch, note: d1 }),
                        0x90 => {
                            if d2 == 0 {
                                Some(SmfEventKind::NoteOff { ch, note: d1 })
                            } else {
                                Some(SmfEventKind::NoteOn {
                                    ch,
                                    note: d1,
                                    vel: d2,
                                })
                            }
                        }
                        0xB0 => Some(SmfEventKind::ControlChange {
                            ch,
                            cc: d1,
                            val: d2,
                        }),
                        0xC0 => Some(SmfEventKind::ProgramChange { ch, program: d1 }),
                        0xE0 => {
                            let raw14 = (d1 as u16) | ((d2 as u16) << 7);
                            let normalized = (raw14 as f32 / 8192.0) - 1.0;
                            Some(SmfEventKind::PitchBend { ch, normalized })
                        }
                        _ => None,
                    };
                    if let Some(ev) = ev {
                        raw_events.push(RawEvent {
                            tick,
                            order,
                            kind: RawKind::Midi(ev),
                        });
                        order += 1;
                    }
                }
            }
            pos = chunk_end;
        }

        raw_events.sort_by_key(|e| (e.tick, e.order));

        // Convert ticks to seconds using the merged tempo map
        let is_smpte = (division & 0x8000) != 0;
        let smpte_ticks_per_sec = if is_smpte {
            let fps_raw = -((division >> 8) as i8) as f64;
            let fps = if (fps_raw - 29.0).abs() < 0.5 {
                29.97
            } else {
                fps_raw.max(1.0)
            };
            let subframes = (division & 0x00FF).max(1) as f64;
            fps * subframes
        } else {
            0.0
        };
        let tpqn = (division & 0x7FFF).max(1) as f64;

        let mut cur_tick: u64 = 0;
        let mut cur_sec: f64 = 0.0;
        let mut us_per_q: u32 = 500_000; // Default 120 BPM

        let mut events: Vec<SmfEvent> = Vec::with_capacity(raw_events.len());
        let mut used_channels: u16 = 0;
        let mut active_notes = [[false; 128]; 16];
        let mut active_count = [0u8; 16];
        let mut channel_max_poly = [0u8; 16];

        let mut end_of_track_sec: f64 = 0.0;
        let mut loop_start_sec: Option<f64> = None;
        let mut loop_end_sec: Option<f64> = None;
        for raw in raw_events {
            if raw.tick > cur_tick {
                let dt_ticks = (raw.tick - cur_tick) as f64;
                if is_smpte {
                    cur_sec += dt_ticks / smpte_ticks_per_sec;
                } else {
                    cur_sec += (dt_ticks / tpqn) * (us_per_q as f64 * 1e-6);
                }
                cur_tick = raw.tick;
            }
            match raw.kind {
                RawKind::Tempo(us) => {
                    us_per_q = us;
                }
                RawKind::MarkerA => {
                    if loop_start_sec.is_none() {
                        loop_start_sec = Some(cur_sec);
                    }
                }
                RawKind::MarkerB => {
                    if let Some(a_sec) = loop_start_sec {
                        if loop_end_sec.is_none() && cur_sec > a_sec {
                            loop_end_sec = Some(cur_sec);
                        }
                    }
                }
                RawKind::EndOfTrack => {
                    if cur_sec > end_of_track_sec {
                        end_of_track_sec = cur_sec;
                    }
                }
                RawKind::Midi(kind) => {
                    match kind {
                        SmfEventKind::NoteOn { ch, note, vel } if vel > 0 => {
                            let c = (ch & 0x0F) as usize;
                            let n = (note & 0x7F) as usize;
                            used_channels |= 1u16 << c;
                            if !active_notes[c][n] {
                                active_notes[c][n] = true;
                                active_count[c] = active_count[c].saturating_add(1);
                                if active_count[c] > channel_max_poly[c] {
                                    channel_max_poly[c] = active_count[c];
                                }
                            }
                        }
                        SmfEventKind::NoteOff { ch, note } => {
                            let c = (ch & 0x0F) as usize;
                            let n = (note & 0x7F) as usize;
                            if active_notes[c][n] {
                                active_notes[c][n] = false;
                                active_count[c] = active_count[c].saturating_sub(1);
                            }
                        }
                        SmfEventKind::ControlChange { ch, cc: 120 | 123, .. } => {
                            let c = (ch & 0x0F) as usize;
                            active_notes[c] = [false; 128];
                            active_count[c] = 0;
                        }
                        _ => {}
                    }
                    events.push(SmfEvent {
                        time_sec: cur_sec,
                        kind,
                    });
                }
            }
        }

        if events.is_empty() {
            return Err("MIDI file contains no playable events".into());
        }
        let last_ev_sec = events.last().map(|e| e.time_sec).unwrap_or(0.0);
        let duration_sec = end_of_track_sec.max(last_ev_sec);
        if loop_end_sec.is_none() {
            loop_start_sec = None;
        }

        Ok(Self {
            name: name.into(),
            events,
            duration_sec,
            loop_start_sec,
            loop_end_sec,
            used_channels,
            channel_max_poly,
        })
    }
}

#[derive(Debug, Default)]
pub struct SmfPlayer {
    pub song: Option<SmfSong>,
    pub playing: bool,
    pub looping: bool,
    pub apply_program_change: bool,
    pub pos_sec: f64,
    pub next_idx: usize,
}

impl SmfPlayer {
    pub fn new() -> Self {
        Self {
            song: None,
            playing: false,
            looping: true,
            apply_program_change: true,
            pos_sec: 0.0,
            next_idx: 0,
        }
    }

    pub fn load(&mut self, name: impl Into<String>, data: &[u8]) -> Result<(), String> {
        let song = SmfSong::parse(name, data)?;
        self.song = Some(song);
        self.pos_sec = 0.0;
        self.next_idx = 0;
        self.playing = true;
        Ok(())
    }

    pub fn stop(&mut self) {
        self.playing = false;
        self.pos_sec = 0.0;
        self.next_idx = 0;
    }

    /// Seek to `target_sec`, calling `dispatch_state` for all non-note controller/program/bend
    /// events prior to `target_sec` so channel state stays consistent.
    #[allow(dead_code)]
    pub fn seek(&mut self, target_sec: f64, mut dispatch_state: impl FnMut(&SmfEvent)) {
        let Some(song) = &self.song else {
            return;
        };
        let clamped = target_sec.clamp(0.0, song.duration_sec);
        self.pos_sec = clamped;
        let idx = song
            .events
            .partition_point(|e| e.time_sec < clamped);
        for ev in &song.events[..idx] {
            match ev.kind {
                SmfEventKind::ControlChange { .. }
                | SmfEventKind::ProgramChange { .. }
                | SmfEventKind::PitchBend { .. } => dispatch_state(ev),
                SmfEventKind::NoteOn { .. } | SmfEventKind::NoteOff { .. } => {}
            }
        }
        self.next_idx = idx;
    }

    /// Advance playback by `dt_sec`. Returns `true` if the caller should send All-Notes-Off
    /// (e.g. when the song reached the end or wrapped around to loop).
    #[allow(dead_code)]
    pub fn advance(&mut self, dt_sec: f64, mut dispatch: impl FnMut(&SmfEvent)) -> bool {
        if !self.playing {
            return false;
        }
        let Some(song) = &self.song else {
            self.playing = false;
            return false;
        };

        // Clamp delta so background tab switches don't blast minutes of notes at once
        let dt = dt_sec.clamp(0.0, 0.1);
        self.pos_sec += dt;

        while self.next_idx < song.events.len() && song.events[self.next_idx].time_sec <= self.pos_sec {
            dispatch(&song.events[self.next_idx]);
            self.next_idx += 1;
        }

        if self.next_idx >= song.events.len() && self.pos_sec >= song.duration_sec + 0.25 {
            if self.looping {
                self.pos_sec = 0.0;
                self.next_idx = 0;
            } else {
                self.playing = false;
                self.pos_sec = song.duration_sec;
            }
            return true;
        }
        false
    }
}

/// Format seconds as `M:SS`.
pub fn format_time(sec: f64) -> String {
    let total = sec.max(0.0) as u32;
    let m = total / 60;
    let s = total % 60;
    format!("{m}:{s:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_minimal_smf() -> Vec<u8> {
        let mut out = Vec::new();
        // MThd: format 0, 1 track, 480 tpqn
        out.extend_from_slice(b"MThd");
        out.extend_from_slice(&6u32.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&480u16.to_be_bytes());

        // MTrk
        let mut trk = Vec::new();
        // Delta 0: Set Tempo 500_000 us (120 BPM -> 0.5s per quarter)
        trk.extend_from_slice(&[0x00, 0xFF, 0x51, 0x03, 0x07, 0xA1, 0x20]);
        // Delta 0: Program Change ch 0 -> 3
        trk.extend_from_slice(&[0x00, 0xC0, 0x03]);
        // Delta 0: Note On ch 0, note 60, vel 100
        trk.extend_from_slice(&[0x00, 0x90, 60, 100]);
        // Delta 480 (0x83, 0x60): Running status Note On ch 0, note 60, vel 0 (= Note Off)
        trk.extend_from_slice(&[0x83, 0x60, 60, 0]);
        // Delta 0: Set Tempo 250_000 us (240 BPM -> 0.25s per quarter)
        trk.extend_from_slice(&[0x00, 0xFF, 0x51, 0x03, 0x03, 0xD0, 0x90]);
        // Delta 0: Note On ch 1, note 64, vel 90
        trk.extend_from_slice(&[0x00, 0x91, 64, 90]);
        // Delta 480: Note Off ch 1, note 64, vel 0
        trk.extend_from_slice(&[0x83, 0x60, 0x81, 64, 0]);
        // End of track
        trk.extend_from_slice(&[0x00, 0xFF, 0x2F, 0x00]);

        out.extend_from_slice(b"MTrk");
        out.extend_from_slice(&(trk.len() as u32).to_be_bytes());
        out.extend_from_slice(&trk);
        out
    }

    #[test]
    fn parses_running_status_and_tempo_changes() {
        let data = build_minimal_smf();
        let song = SmfSong::parse("test.mid", &data).expect("parse failed");
        assert_eq!(song.events.len(), 5);
        assert_eq!(song.used_channels, 0b11);
        assert_eq!(song.channel_max_poly[0], 1);
        assert_eq!(song.channel_max_poly[1], 1);
        assert!((song.events[0].time_sec - 0.0).abs() < 1e-6);
        assert!((song.events[2].time_sec - 0.5).abs() < 1e-6);
        assert!((song.events[4].time_sec - 0.75).abs() < 1e-6);
        assert!((song.duration_sec - 0.75).abs() < 1e-6);
    }

    #[test]
    fn player_advances_and_seeks() {
        let data = build_minimal_smf();
        let mut player = SmfPlayer::new();
        player.looping = false;
        player.load("test.mid", &data).unwrap();

        let mut fired = Vec::new();
        player.advance(0.05, |e| fired.push(e.kind));
        assert_eq!(fired.len(), 2); // PC + NoteOn 60

        fired.clear();
        player.seek(0.55, |e| fired.push(e.kind));
        // Only ProgramChange should be replayed on seek
        assert_eq!(fired, vec![SmfEventKind::ProgramChange { ch: 0, program: 3 }]);
        assert_eq!(player.next_idx, 4);
    }

    #[test]
    fn parses_falcom_ab_marker_loop() {
        let mut trk = Vec::new();
        // 120 BPM (0.5s/beat @ 480 TPQN)
        trk.extend_from_slice(&[0x00, 0xFF, 0x51, 0x03, 0x07, 0xA1, 0x20]);
        trk.extend_from_slice(&[0x00, 0x90, 60, 100]);
        // At beat 1 (0.5s): Marker "A"
        trk.extend_from_slice(&[0x83, 0x60, 0x80, 60, 0]);
        trk.extend_from_slice(&[0x00, 0xFF, 0x06, 0x01, b'A']);
        trk.extend_from_slice(&[0x00, 0x90, 64, 100]);
        // At beat 3 (1.5s): Note-Off before Marker "B"
        trk.extend_from_slice(&[0x87, 0x40, 0x80, 64, 0]);
        trk.extend_from_slice(&[0x00, 0xFF, 0x06, 0x01, b'B']);
        trk.extend_from_slice(&[0x00, 0xFF, 0x2F, 0x00]);

        let mut smf = Vec::new();
        smf.extend_from_slice(b"MThd");
        smf.extend_from_slice(&6u32.to_be_bytes());
        smf.extend_from_slice(&0u16.to_be_bytes());
        smf.extend_from_slice(&1u16.to_be_bytes());
        smf.extend_from_slice(&480u16.to_be_bytes());
        smf.extend_from_slice(b"MTrk");
        smf.extend_from_slice(&(trk.len() as u32).to_be_bytes());
        smf.extend_from_slice(&trk);

        let song = SmfSong::parse("loop.mid", &smf).expect("parse failed");
        assert!((song.loop_start_sec.unwrap() - 0.5).abs() < 1e-6);
        assert!((song.loop_end_sec.unwrap() - 1.5).abs() < 1e-6);
    }

    #[test]
    fn parses_real_mid_files_if_present() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tmp/actr-01.mid");
        if let Ok(bytes) = std::fs::read(&path) {
            let song = SmfSong::parse("actr-01.mid", &bytes).expect("parse real mid");
            assert!(song.events.len() > 100);
            assert!(song.duration_sec > 10.0);
            assert_ne!(song.used_channels, 0);
        }
    }
}
