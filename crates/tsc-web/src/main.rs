//! TSC-16 Web Synthesizer: shared `tsc-ui` (egui via `eframe`) + Aun `wasm32` AudioWorklet
//! + Web MIDI + interactive on-screen/computer keyboard.

mod smf;

#[cfg(target_arch = "wasm32")]
mod web_app {
    use crate::smf::{format_time, SmfEvent, SmfEventKind, SmfPlayer};
    use eframe::egui;
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, Mutex};
    use tsc_synth::DataTarget;
    use tsc_ui::gui::{self, FileRequest, FileResult, SharedState, UiState};
    use tsc_ui::ChipSink;
    use wasm_bindgen::prelude::*;

    fn midi_word(status: u8, d1: u8, d2: u8) -> u32 {
        (((status >> 4) as u32) & 0x0f)
            | ((status as u32) << 8)
            | (((d1 & 0x7f) as u32) << 16)
            | (((d2 & 0x7f) as u32) << 24)
    }

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_namespace = tscAudio, js_name = start)]
        fn audio_start();
        #[wasm_bindgen(js_namespace = tscAudio, js_name = isRunning)]
        fn audio_is_running() -> bool;
        #[wasm_bindgen(js_namespace = tscAudio, js_name = getSampleRate)]
        fn audio_sample_rate() -> f64;
        #[wasm_bindgen(js_namespace = tscAudio, js_name = getVoiceMask)]
        fn audio_voice_mask() -> u32;
        #[wasm_bindgen(js_namespace = tscAudio, js_name = getError)]
        fn audio_error() -> String;
        #[wasm_bindgen(js_namespace = tscAudio, js_name = sendRegs)]
        fn audio_send_regs(regs: &[u32]);
        #[wasm_bindgen(js_namespace = tscAudio, js_name = sendMidi)]
        fn audio_send_midi(words: &[u32]);
        #[wasm_bindgen(js_namespace = tscAudio, js_name = sendBankMeta)]
        fn audio_send_bank_meta(
            header: &[u8],
            meta: &[u8],
            programs: &[u8],
            master_vol: u8,
            apply_routing: bool,
        );
        #[wasm_bindgen(js_namespace = tscAudio, js_name = sendAudition)]
        fn audio_send_audition(prog: u8, note: u8, vel: u8, key_on: bool);
        #[wasm_bindgen(js_namespace = tscAudio, js_name = sendBulk)]
        fn audio_send_bulk(target: u8, addr: u32, bytes: &[u8]);
        #[wasm_bindgen(js_namespace = tscAudio, js_name = smfLoad)]
        #[allow(clippy::too_many_arguments)]
        fn audio_smf_load(
            stream: &[u32],
            ano: &[u32],
            state_regs: &[u32],
            duration_blocks: u32,
            end_blocks: u32,
            loop_start_blocks: u32,
            loop_end_blocks: u32,
            start_block: u32,
            playing: bool,
            looping: bool,
        );
        #[wasm_bindgen(js_namespace = tscAudio, js_name = smfPlay)]
        fn audio_smf_play();
        #[wasm_bindgen(js_namespace = tscAudio, js_name = smfPause)]
        fn audio_smf_pause();
        #[wasm_bindgen(js_namespace = tscAudio, js_name = smfStop)]
        fn audio_smf_stop();
        #[wasm_bindgen(js_namespace = tscAudio, js_name = smfSeek)]
        fn audio_smf_seek(block: u32, state_regs: &[u32]);
        #[wasm_bindgen(js_namespace = tscAudio, js_name = smfSetLoop)]
        fn audio_smf_set_loop(looping: bool);
        #[wasm_bindgen(js_namespace = tscAudio, js_name = smfGetBlock)]
        fn audio_smf_get_block() -> u32;
        #[wasm_bindgen(js_namespace = tscAudio, js_name = smfIsPlaying)]
        fn audio_smf_is_playing() -> bool;

        #[wasm_bindgen(js_namespace = tscMidi, js_name = status)]
        fn midi_status() -> String;
        #[wasm_bindgen(js_namespace = tscMidi, js_name = drain)]
        fn midi_drain() -> Vec<u32>;

        #[wasm_bindgen(js_namespace = tscFiles, js_name = downloadBytes)]
        fn files_download_bytes(filename: &str, bytes: &[u8], mime: &str);
        #[wasm_bindgen(js_namespace = tscFiles, js_name = pickFile)]
        fn files_pick_file(kind: &str, slot: u32, accept: &str);
        #[wasm_bindgen(js_namespace = tscFiles, js_name = takeResult)]
        fn files_take_result() -> JsValue;

        #[wasm_bindgen(js_namespace = tscSmf, js_name = takeCommand)]
        fn smf_take_command() -> JsValue;
        #[wasm_bindgen(js_namespace = tscSmf, js_name = sendBankSysEx)]
        fn smf_send_bank_sysex(bytes: &[u8]);
        #[wasm_bindgen(js_namespace = tscSmf, js_name = midiOutLoad)]
        #[allow(clippy::too_many_arguments)]
        fn smf_midi_out_load(
            events: &[f64],
            state_bytes: &[u8],
            duration_sec: f64,
            loop_start_sec: f64,
            loop_end_sec: f64,
            start_sec: f64,
            playing: bool,
            looping: bool,
        );
        #[wasm_bindgen(js_namespace = tscSmf, js_name = midiOutPlay)]
        fn smf_midi_out_play();
        #[wasm_bindgen(js_namespace = tscSmf, js_name = midiOutPause)]
        fn smf_midi_out_pause();
        #[wasm_bindgen(js_namespace = tscSmf, js_name = midiOutStop)]
        fn smf_midi_out_stop();
        #[wasm_bindgen(js_namespace = tscSmf, js_name = midiOutSeek)]
        fn smf_midi_out_seek(target_sec: f64, state_bytes: &[u8]);
        #[wasm_bindgen(js_namespace = tscSmf, js_name = midiOutSetLoop)]
        fn smf_midi_out_set_loop(looping: bool);
        #[wasm_bindgen(js_namespace = tscSmf, js_name = midiOutGetPosSec)]
        fn smf_midi_out_get_pos_sec() -> f64;
        #[wasm_bindgen(js_namespace = tscSmf, js_name = midiOutIsPlaying)]
        fn smf_midi_out_is_playing() -> bool;
        #[wasm_bindgen(js_namespace = tscSmf, js_name = setState)]
        #[allow(clippy::too_many_arguments)]
        fn smf_set_state(
            loaded: bool,
            name: &str,
            playing: bool,
            looping: bool,
            apply_pc: bool,
            missing_ch: bool,
            pos_sec: f64,
            dur_sec: f64,
            used_ch_count: u32,
            used_ch_mask: u32,
            ch_mask: u32,
            err_msg: &str,
        );

        #[wasm_bindgen(js_namespace = tscLibrary, js_name = takeLoaded)]
        fn library_take_loaded() -> Option<String>;
        #[wasm_bindgen(js_namespace = tscLibrary, js_name = save)]
        fn library_save(json: &str);
    }

    /// Batches `ChipSink::write_reg` calls into compact `(offset << 8) | val` words
    /// for zero-overhead `MessagePort` transfer to the AudioWorklet.
    struct RemoteChipSink {
        regs: Vec<u32>,
        voice_mask: u16,
    }

    impl RemoteChipSink {
        fn new() -> Self {
            Self {
                regs: Vec::with_capacity(256),
                voice_mask: 0,
            }
        }

        fn flush(&mut self) {
            if !self.regs.is_empty() {
                audio_send_regs(&self.regs);
                self.regs.clear();
            }
        }
    }

    impl ChipSink for RemoteChipSink {
        fn write_reg(&mut self, offset: u16, value: u8) {
            self.regs.push(((offset as u32) << 8) | (value as u32));
        }

        fn is_voice_active(&self, voice: usize) -> bool {
            voice < 16 && ((self.voice_mask >> voice) & 1) != 0
        }
    }

    const CHIP_BLOCKS_PER_SEC: f64 = 48_000.0 / 32.0;

    pub struct TscWebApp {
        shared: Arc<Mutex<SharedState>>,
        ui_state: UiState,
        sink: RemoteChipSink,
        smf: SmfPlayer,
        smf_error: String,
        smf_pending_upload: Option<(u32, bool)>,
        smf_use_midi_out: bool,
        smf_ch_mask: u16,
        smf_vis_idx: usize,
        smf_vis_notes: [[bool; 128]; 16],
        midi_active_notes: [[bool; 128]; 16],
        populated_slots: [bool; 64],
        last_midi_channels: [tsc_ui::bank::MidiChannelConfig; 16],
        enabled_ch_mask: u16,
        base_octave: i8,
        active_mouse_note: Option<u8>,
        held_keys: [bool; 128],
        kbd_channel: u8,
        active_audition_prog: u8,
        last_sent_audition_prog: Option<u8>,
        last_pcm: Vec<u8>,
        initial_uploaded: bool,
    }

    impl TscWebApp {
        pub fn new() -> Self {
            Self {
                shared: Arc::new(Mutex::new(SharedState::new())),
                ui_state: UiState::default(),
                sink: RemoteChipSink::new(),
                smf: SmfPlayer::new(),
                smf_error: String::new(),
                smf_pending_upload: None,
                smf_use_midi_out: false,
                smf_ch_mask: 0xFFFF,
                smf_vis_idx: 0,
                smf_vis_notes: [[false; 128]; 16],
                midi_active_notes: [[false; 128]; 16],
                populated_slots: [false; 64],
                last_midi_channels: [tsc_ui::bank::MidiChannelConfig::default(); 16],
                enabled_ch_mask: 0,
                base_octave: 2,
                active_mouse_note: None,
                held_keys: [false; 128],
                kbd_channel: 15, // Default MIDI Ch 16 so SMF tracks on Ch 1.. aren't disturbed
                active_audition_prog: 0,
                last_sent_audition_prog: None,
                last_pcm: Vec::new(),
                initial_uploaded: false,
            }
        }

        fn sync_bank_and_routing(&mut self) {
            let Ok(mut st) = self.shared.lock() else {
                return;
            };
            let need_full_bank = st.bank_dirty || !self.initial_uploaded;
            let need_routing = st.routing_dirty || !self.initial_uploaded;
            let mut routing_changed = false;
            let mut smf_routing_changed = false;
            if need_full_bank || need_routing {
                let aud = st
                    .audition_source
                    .and_then(|(ub, sl)| st.library.get_patch(ub, sl))
                    .cloned();
                let (bnk, _packed) = st.bank.to_fm1_bnk_bytes_with_audition(aud.as_ref());
                if need_full_bank {
                    // Upload the exact same .tscbnk layout that RP2350 loads (header, meta, patch, sample, pcm)
                    let pcm_len = u32::from_le_bytes([bnk[8], bnk[9], bnk[10], bnk[11]]) as usize;
                    let pcm_slice = &bnk[9280..9280 + pcm_len];
                    if !self.initial_uploaded || pcm_slice != self.last_pcm.as_slice() {
                        audio_send_bulk(DataTarget::Pcm as u8, 0, pcm_slice);
                        self.last_pcm.clear();
                        self.last_pcm.extend_from_slice(pcm_slice);
                    }
                    audio_send_bulk(DataTarget::SampleTable as u8, 0, &bnk[5184..9280]);
                    audio_send_bulk(DataTarget::Patch as u8, 0, &bnk[1088..5184]);
                }
                let mut programs = [0u8; 16];
                for (c, cfg) in st.bank.midi_channels.iter().enumerate() {
                    programs[c] = cfg.program.min(63);
                }
                audio_send_bank_meta(
                    &bnk[0..64],
                    &bnk[64..1088],
                    &programs,
                    st.bank.master_vol.min(127),
                    need_routing,
                );
                let mut ch_mask = 0u16;
                for ch in 0..16 {
                    if bnk[16 + ch] > 0 {
                        ch_mask |= 1u16 << ch;
                    }
                }
                self.enabled_ch_mask = ch_mask;
                st.bank_dirty = false;
                st.global_dirty = false;
                if st.routing_dirty {
                    st.routing_dirty = false;
                    routing_changed = true;
                    if st.bank.midi_channels != self.last_midi_channels || self.initial_uploaded {
                        self.last_midi_channels = st.bank.midi_channels;
                        smf_routing_changed = true;
                    }
                }
                self.initial_uploaded = true;
            } else if st.global_dirty {
                // Fast path for MASTER / REV / TIME / DAMP / PRE knob changes:
                // write only the 5 global registers so audio & SMF playback stay glitch-free.
                self.sink.write_reg(0x040, st.bank.master_vol.min(127));
                self.sink.write_reg(0x041, st.bank.rev_level.min(127));
                self.sink.write_reg(0x042, st.bank.rev_time.min(127));
                self.sink.write_reg(0x043, st.bank.rev_damp.min(127));
                self.sink.write_reg(0x044, st.bank.rev_predly.min(100));
                st.global_dirty = false;
            }
            if let Some((patch_slot, key_on)) = st.preview_cmd.take() {
                audio_start();
                audio_send_audition(patch_slot.min(63), 69, 110, key_on);
            }
            if let Some(json) = library_take_loaded() {
                if let Some(lib) = tsc_ui::bank::UserLibrary::from_json(&json) {
                    st.library = lib;
                }
            }
            if st.library_dirty {
                if let Some(json) = st.library.to_json() {
                    library_save(&json);
                }
                st.library_dirty = false;
            }
            self.active_audition_prog =
                st.active_audition_program(self.ui_state.active_bank, self.ui_state.active_patch);
            if routing_changed || self.last_sent_audition_prog != Some(self.active_audition_prog) {
                let prog = self.active_audition_prog.min(63);
                audio_send_midi(&[midi_word(0xC0 | (self.kbd_channel & 0x0f), prog, 0)]);
                self.last_sent_audition_prog = Some(self.active_audition_prog);
            }

            for i in 0..64 {
                self.populated_slots[i] = st.bank.patches.get(i).and_then(|p| p.as_ref()).is_some();
            }
            drop(st);

            if smf_routing_changed
                && !self.smf_use_midi_out
                && self.smf.song.is_some()
                && self.smf_pending_upload.is_none()
            {
                let cur_block = audio_smf_get_block();
                self.smf_pending_upload = Some((cur_block, self.smf.playing));
            }
            if let Some((start_block, playing)) = self.smf_pending_upload.take() {
                // Flush any pending bank/routing/reverb register writes before starting SMF
                self.sink.flush();
                if self.smf_use_midi_out {
                    let start_sec = start_block as f64 / CHIP_BLOCKS_PER_SEC;
                    self.upload_smf_to_midi_out(start_sec, playing);
                } else {
                    self.compile_and_upload_smf(start_block, playing);
                }
            }
        }

        fn smf_event_to_word(
            apply_pc: bool,
            ch_mask: u16,
            populated_slots: &[bool; 64],
            ev: &SmfEvent,
        ) -> Option<u32> {
            match ev.kind {
                SmfEventKind::NoteOn { ch, note, vel } => {
                    if (ch_mask & (1u16 << (ch & 0x0f))) != 0 {
                        Some(midi_word(0x90 | (ch & 0x0f), note, vel))
                    } else {
                        None
                    }
                }
                SmfEventKind::NoteOff { ch, note } => {
                    Some(midi_word(0x80 | (ch & 0x0f), note, 0))
                }
                SmfEventKind::ControlChange { ch, cc, val } => {
                    Some(midi_word(0xB0 | (ch & 0x0f), cc, val))
                }
                SmfEventKind::ProgramChange { ch, program } => {
                    let idx = program as usize;
                    if apply_pc && idx < 64 && populated_slots[idx] {
                        Some(midi_word(0xC0 | (ch & 0x0f), program, 0))
                    } else {
                        None
                    }
                }
                SmfEventKind::PitchBend { ch, normalized } => {
                    let raw14 = ((normalized + 1.0) * 8192.0).round().clamp(0.0, 16383.0) as u16;
                    Some(midi_word(
                        0xE0 | (ch & 0x0f),
                        (raw14 & 0x7f) as u8,
                        ((raw14 >> 7) & 0x7f) as u8,
                    ))
                }
            }
        }

        fn build_smf_state_regs(&self, target_sec: f64) -> Vec<u32> {
            let Some(song) = &self.smf.song else {
                return Vec::new();
            };
            let mut words = Vec::new();
            let idx = song.events.partition_point(|e| e.time_sec < target_sec);
            for ev in &song.events[..idx] {
                match ev.kind {
                    SmfEventKind::ControlChange { .. }
                    | SmfEventKind::ProgramChange { .. }
                    | SmfEventKind::PitchBend { .. } => {
                        if let Some(w) = Self::smf_event_to_word(
                            self.smf.apply_program_change,
                            self.smf_ch_mask,
                            &self.populated_slots,
                            ev,
                        ) {
                            words.push(w);
                        }
                    }
                    SmfEventKind::NoteOn { .. } | SmfEventKind::NoteOff { .. } => {}
                }
            }
            words
        }

        /// Pre-compile the loaded SMF into a chip-block-timed USB-MIDI packet stream
        /// (`[block, count, word0, ...]`) and transfer it to the AudioWorklet for
        /// zero-jitter 32-sample-accurate playback through the shared Aun midi.aun engine.
        fn compile_and_upload_smf(&mut self, start_block: u32, playing: bool) {
            let Some(song) = &self.smf.song else {
                return;
            };
            let ano_regs: Vec<u32> = Vec::new();

            let mut stream: Vec<u32> = Vec::with_capacity(song.events.len() * 2);
            let mut ev_words: Vec<u32> = Vec::new();
            let mut cur_blk: Option<u32> = None;

            for ev in &song.events {
                let blk = (ev.time_sec * CHIP_BLOCKS_PER_SEC).round().max(0.0) as u32;
                if let Some(prev) = cur_blk {
                    if blk != prev && !ev_words.is_empty() {
                        stream.push(prev);
                        stream.push(ev_words.len() as u32);
                        stream.extend_from_slice(&ev_words);
                        ev_words.clear();
                    }
                }
                cur_blk = Some(blk);
                if let Some(w) = Self::smf_event_to_word(
                    self.smf.apply_program_change,
                    self.smf_ch_mask,
                    &self.populated_slots,
                    ev,
                ) {
                    ev_words.push(w);
                }
            }
            if let Some(last) = cur_blk {
                if !ev_words.is_empty() {
                    stream.push(last);
                    stream.push(ev_words.len() as u32);
                    stream.extend_from_slice(&ev_words);
                }
            }

            let duration_blocks = (song.duration_sec * CHIP_BLOCKS_PER_SEC).round().max(1.0) as u32;
            let end_blocks = duration_blocks;
            let (loop_start_blocks, loop_end_blocks) =
                match (song.loop_start_sec, song.loop_end_sec) {
                    (Some(a_sec), Some(b_sec)) if b_sec > a_sec => {
                        let a_blk = (a_sec * CHIP_BLOCKS_PER_SEC).round().max(0.0) as u32;
                        let b_blk = (b_sec * CHIP_BLOCKS_PER_SEC)
                            .round()
                            .max((a_blk + 1) as f64) as u32;
                        (a_blk.min(duration_blocks), b_blk.min(duration_blocks))
                    }
                    _ => (0, 0),
                };
            let clamped_start = start_block.min(duration_blocks);
            let state_regs = if clamped_start > 0 {
                self.build_smf_state_regs(clamped_start as f64 / CHIP_BLOCKS_PER_SEC)
            } else {
                Vec::new()
            };

            audio_smf_load(
                &stream,
                &ano_regs,
                &state_regs,
                duration_blocks,
                end_blocks,
                loop_start_blocks,
                loop_end_blocks,
                clamped_start,
                playing,
                self.smf.looping,
            );
            self.smf.pos_sec = clamped_start as f64 / CHIP_BLOCKS_PER_SEC;
            self.smf.playing = playing;
        }

        fn encode_smf_event_midi(&self, ev: &SmfEvent) -> Option<[u8; 3]> {
            match ev.kind {
                SmfEventKind::NoteOn { ch, note, vel } => {
                    if (self.smf_ch_mask & (1u16 << (ch & 0x0f))) == 0 {
                        return None;
                    }
                    Some([0x90 | (ch & 0x0f), note & 0x7f, vel & 0x7f])
                }
                SmfEventKind::NoteOff { ch, note } => Some([0x80 | (ch & 0x0f), note & 0x7f, 0]),
                SmfEventKind::ControlChange { ch, cc, val } => {
                    Some([0xB0 | (ch & 0x0f), cc & 0x7f, val & 0x7f])
                }
                SmfEventKind::ProgramChange { ch, program } => {
                    if self.smf.apply_program_change {
                        Some([0xC0 | (ch & 0x0f), program & 0x7f, 0])
                    } else {
                        None
                    }
                }
                SmfEventKind::PitchBend { ch, normalized } => {
                    let raw14 = ((normalized + 1.0) * 8192.0).round().clamp(0.0, 16383.0) as u16;
                    Some([
                        0xE0 | (ch & 0x0f),
                        (raw14 & 0x7f) as u8,
                        ((raw14 >> 7) & 0x7f) as u8,
                    ])
                }
            }
        }

        fn build_midi_out_state(&self, target_sec: f64) -> Vec<u8> {
            let Some(song) = &self.smf.song else {
                return Vec::new();
            };
            let mut out = Vec::new();
            let idx = song.events.partition_point(|e| e.time_sec < target_sec);
            for ev in &song.events[..idx] {
                match ev.kind {
                    SmfEventKind::ControlChange { .. }
                    | SmfEventKind::ProgramChange { .. }
                    | SmfEventKind::PitchBend { .. } => {
                        if let Some(bytes) = self.encode_smf_event_midi(ev) {
                            out.extend_from_slice(&bytes);
                        }
                    }
                    SmfEventKind::NoteOn { .. } | SmfEventKind::NoteOff { .. } => {}
                }
            }
            out
        }

        fn upload_smf_to_midi_out(&mut self, start_sec: f64, playing: bool) {
            let Some(song) = &self.smf.song else {
                return;
            };
            let mut flat: Vec<f64> = Vec::with_capacity(song.events.len() * 4);
            for ev in &song.events {
                if let Some([st, d1, d2]) = self.encode_smf_event_midi(ev) {
                    flat.push(ev.time_sec);
                    flat.push(st as f64);
                    flat.push(d1 as f64);
                    flat.push(d2 as f64);
                }
            }
            let clamped = start_sec.clamp(0.0, song.duration_sec);
            let state_bytes = if clamped > 0.0 {
                self.build_midi_out_state(clamped)
            } else {
                Vec::new()
            };
            let (loop_start_sec, loop_end_sec) = match (song.loop_start_sec, song.loop_end_sec) {
                (Some(a), Some(b)) if b > a => (a, b.min(song.duration_sec)),
                _ => (0.0, 0.0),
            };
            smf_midi_out_load(
                &flat,
                &state_bytes,
                song.duration_sec,
                loop_start_sec,
                loop_end_sec,
                clamped,
                playing,
                self.smf.looping,
            );
            self.smf.pos_sec = clamped;
            self.smf.playing = playing;
        }

        fn current_smf_pos_block(&self) -> u32 {
            if self.smf_use_midi_out {
                (smf_midi_out_get_pos_sec() * CHIP_BLOCKS_PER_SEC)
                    .round()
                    .max(0.0) as u32
            } else {
                audio_smf_get_block()
            }
        }

        fn load_smf_bytes(&mut self, name: String, bytes: &[u8]) {
            self.smf_vis_idx = 0;
            self.smf_vis_notes = [[false; 128]; 16];
            match self.smf.load(name.clone(), bytes) {
                Ok(()) => {
                    self.smf_error.clear();
                    if !self.smf_use_midi_out {
                        audio_start();
                    }
                    self.smf_pending_upload = Some((0, true));
                    if let Some(song) = &self.smf.song {
                        let n_ch = song.used_channels.count_ones();
                        self.ui_state.status = format!(
                            "Playing MIDI: {} ({}, {} ch)",
                            song.name,
                            format_time(song.duration_sec),
                            n_ch
                        );
                    }
                }
                Err(e) => {
                    self.smf_error = format!("Load error: {e}");
                    self.ui_state.status = format!("MIDI load error ({name}): {e}");
                }
            }
        }

        fn auto_route_for_smf(&mut self) {
            let Some(song) = &self.smf.song else {
                return;
            };
            let used = song.used_channels;
            let max_poly = song.channel_max_poly;
            if used == 0 {
                return;
            }
            let Ok(mut st) = self.shared.lock() else {
                return;
            };

            let active_chs: Vec<usize> = (0..16).filter(|c| (used & (1u16 << c)) != 0).collect();
            let mut alloc = [0u8; 16];
            let mut remaining = 16usize;

            // Guarantee 1 voice per active channel first
            for &ch in &active_chs {
                if remaining > 0 {
                    alloc[ch] = 1;
                    remaining -= 1;
                }
            }
            // Distribute remaining voices toward channels that need higher polyphony
            while remaining > 0 {
                let mut best: Option<(usize, u8)> = None;
                for &ch in &active_chs {
                    let want = max_poly[ch].max(1);
                    if alloc[ch] < want {
                        let deficit = want - alloc[ch];
                        if best.map_or(true, |(_, d)| deficit > d) {
                            best = Some((ch, deficit));
                        }
                    }
                }
                let Some((ch, _)) = best else {
                    break;
                };
                alloc[ch] += 1;
                remaining -= 1;
            }

            // Pick sensible fallback patches from populated bank slots for newly enabled channels
            let populated: Vec<u8> = (0..64)
                .filter(|&i| st.bank.patches.get(i).and_then(|p| p.as_ref()).is_some())
                .map(|i| i as u8)
                .collect();
            let drum_slot = if populated.contains(&11) {
                11
            } else {
                *populated.last().unwrap_or(&0)
            };
            let melodic: Vec<u8> = populated
                .iter()
                .copied()
                .filter(|&s| !(11..=13).contains(&s))
                .collect();

            let mut mel_idx = 0usize;
            for ch in 0..16 {
                if alloc[ch] > 0 {
                    let was_enabled = st.bank.midi_channels[ch].enabled;
                    let program = if was_enabled {
                        st.bank.midi_channels[ch].program
                    } else if ch == 9 {
                        drum_slot
                    } else if !melodic.is_empty() {
                        let p = melodic[mel_idx % melodic.len()];
                        mel_idx += 1;
                        p
                    } else {
                        0
                    };
                    st.bank.midi_channels[ch].enabled = true;
                    st.bank.midi_channels[ch].fm_2op = false;
                    st.bank.midi_channels[ch].polyphony = alloc[ch];
                    st.bank.midi_channels[ch].program = program;
                } else {
                    st.bank.midi_channels[ch].enabled = false;
                    st.bank.midi_channels[ch].polyphony = 0;
                }
            }
            st.routing_dirty = true;
            drop(st);
            self.ui_state.status = format!(
                "Auto-routed 16 voices across {} active MIDI channels",
                active_chs.len()
            );
        }

        fn process_smf(&mut self) {
            if self.smf.song.is_none() || self.smf_pending_upload.is_some() {
                return;
            }
            if self.smf_use_midi_out {
                self.smf.pos_sec = smf_midi_out_get_pos_sec();
                self.smf.playing = smf_midi_out_is_playing();
            } else {
                let block = audio_smf_get_block();
                self.smf.pos_sec = (block as f64) / CHIP_BLOCKS_PER_SEC;
                self.smf.playing = audio_smf_is_playing();
            }

            if !self.smf.playing {
                if self.smf_vis_idx != 0 {
                    self.smf_vis_idx = 0;
                    self.smf_vis_notes = [[false; 128]; 16];
                }
                return;
            }

            let Some(song) = &self.smf.song else {
                return;
            };
            let target_sec = self.smf.pos_sec;
            if self.smf_vis_idx > song.events.len()
                || (self.smf_vis_idx > 0 && song.events[self.smf_vis_idx - 1].time_sec > target_sec)
            {
                self.smf_vis_idx = 0;
                self.smf_vis_notes = [[false; 128]; 16];
            }
            while self.smf_vis_idx < song.events.len()
                && song.events[self.smf_vis_idx].time_sec <= target_sec
            {
                match song.events[self.smf_vis_idx].kind {
                    SmfEventKind::NoteOn { ch, note, vel } => {
                        let c = (ch & 0x0f) as usize;
                        let n = (note & 0x7f) as usize;
                        self.smf_vis_notes[c][n] = vel > 0;
                    }
                    SmfEventKind::NoteOff { ch, note } => {
                        let c = (ch & 0x0f) as usize;
                        let n = (note & 0x7f) as usize;
                        self.smf_vis_notes[c][n] = false;
                    }
                    SmfEventKind::ControlChange {
                        ch,
                        cc: 120 | 123,
                        ..
                    } => {
                        let c = (ch & 0x0f) as usize;
                        self.smf_vis_notes[c] = [false; 128];
                    }
                    _ => {}
                }
                self.smf_vis_idx += 1;
            }
        }

        fn poll_smf_commands(&mut self) {
            loop {
                let val = smf_take_command();
                if val.is_null() || val.is_undefined() {
                    break;
                }
                let kind = js_sys::Reflect::get(&val, &"kind".into())
                    .ok()
                    .and_then(|v| v.as_string())
                    .unwrap_or_default();
                match kind.as_str() {
                    "load" => {
                        let name = js_sys::Reflect::get(&val, &"name".into())
                            .ok()
                            .and_then(|v| v.as_string())
                            .unwrap_or_else(|| "song.mid".into());
                        let bytes = js_sys::Reflect::get(&val, &"bytes".into())
                            .ok()
                            .map(|v| js_sys::Uint8Array::new(&v).to_vec())
                            .unwrap_or_default();
                        self.load_smf_bytes(name, &bytes);
                    }
                    "togglePlay" => {
                        if self.smf.playing {
                            self.smf.playing = false;
                            if self.smf_use_midi_out {
                                smf_midi_out_pause();
                            } else {
                                audio_smf_pause();
                            }
                        } else if self.smf.song.is_some() {
                            self.smf.playing = true;
                            if self.smf_use_midi_out {
                                smf_midi_out_play();
                            } else {
                                audio_start();
                                audio_smf_play();
                            }
                        }
                    }
                    "stop" => {
                        self.smf.stop();
                        if self.smf_use_midi_out {
                            smf_midi_out_stop();
                        } else {
                            audio_smf_stop();
                        }
                    }
                    "seek" => {
                        let pos = js_sys::Reflect::get(&val, &"value".into())
                            .ok()
                            .and_then(|v| v.as_f64())
                            .unwrap_or(0.0);
                        if let Some(dur) = self.smf.song.as_ref().map(|s| s.duration_sec) {
                            let clamped = pos.clamp(0.0, dur);
                            if self.smf_use_midi_out {
                                let state_bytes = self.build_midi_out_state(clamped);
                                smf_midi_out_seek(clamped, &state_bytes);
                            } else {
                                let block =
                                    (clamped * CHIP_BLOCKS_PER_SEC).round().max(0.0) as u32;
                                let state_regs = self.build_smf_state_regs(clamped);
                                audio_smf_seek(block, &state_regs);
                            }
                            self.smf.pos_sec = clamped;
                        }
                    }
                    "toggleLoop" => {
                        self.smf.looping = !self.smf.looping;
                        audio_smf_set_loop(self.smf.looping);
                        smf_midi_out_set_loop(self.smf.looping);
                    }
                    "togglePc" => {
                        self.smf.apply_program_change = !self.smf.apply_program_change;
                        if self.smf.song.is_some() {
                            let cur_block = self.current_smf_pos_block();
                            self.smf_pending_upload = Some((cur_block, self.smf.playing));
                        }
                    }
                    "autoRoute" => {
                        self.auto_route_for_smf();
                    }
                    "setOutput" => {
                        let target = js_sys::Reflect::get(&val, &"name".into())
                            .ok()
                            .and_then(|v| v.as_string())
                            .unwrap_or_else(|| "wasm".into());
                        let next_is_midi = target.starts_with("midi:");
                        let cur_block = self.current_smf_pos_block();
                        let was_playing = self.smf.playing;
                        if self.smf_use_midi_out {
                            smf_midi_out_stop();
                        } else {
                            audio_smf_pause();
                        }
                        self.smf_use_midi_out = next_is_midi;
                        if !next_is_midi && was_playing {
                            audio_start();
                        }
                        if self.smf.song.is_some() {
                            self.smf_pending_upload = Some((cur_block, was_playing));
                        }
                    }
                    "toggleCh" => {
                        let ch = js_sys::Reflect::get(&val, &"value".into())
                            .ok()
                            .and_then(|v| v.as_f64())
                            .unwrap_or(0.0) as u8;
                        if ch < 16 {
                            self.smf_ch_mask ^= 1u16 << ch;
                            if self.smf.song.is_some() {
                                let cur_block = self.current_smf_pos_block();
                                self.smf_pending_upload = Some((cur_block, self.smf.playing));
                            }
                        }
                    }
                    "soloCh" => {
                        let ch = js_sys::Reflect::get(&val, &"value".into())
                            .ok()
                            .and_then(|v| v.as_f64())
                            .unwrap_or(0.0) as u8;
                        if ch < 16 {
                            let solo_bit = 1u16 << ch;
                            self.smf_ch_mask = if self.smf_ch_mask == solo_bit {
                                0xFFFF
                            } else {
                                solo_bit
                            };
                            if self.smf.song.is_some() {
                                let cur_block = self.current_smf_pos_block();
                                self.smf_pending_upload = Some((cur_block, self.smf.playing));
                            }
                        }
                    }
                    "unmuteAll" => {
                        self.smf_ch_mask = 0xFFFF;
                        if self.smf.song.is_some() {
                            let cur_block = self.current_smf_pos_block();
                            self.smf_pending_upload = Some((cur_block, self.smf.playing));
                        }
                    }
                    "sendBankToFm1" => {
                        if let Ok(st) = self.shared.lock() {
                            let (bnk_bytes, _packed) = st.bank.to_fm1_bnk_bytes();
                            drop(st);
                            smf_send_bank_sysex(&bnk_bytes);
                        }
                    }
                    _ => {}
                }
            }
        }

        fn push_smf_dom_state(&self) {
            if let Some(song) = &self.smf.song {
                let missing_ch = (song.used_channels & !self.enabled_ch_mask) != 0;
                smf_set_state(
                    true,
                    &song.name,
                    self.smf.playing,
                    self.smf.looping,
                    self.smf.apply_program_change,
                    missing_ch,
                    self.smf.pos_sec,
                    song.duration_sec,
                    song.used_channels.count_ones(),
                    song.used_channels as u32,
                    self.smf_ch_mask as u32,
                    &self.smf_error,
                );
            } else {
                smf_set_state(
                    false,
                    "",
                    false,
                    self.smf.looping,
                    self.smf.apply_program_change,
                    false,
                    0.0,
                    0.0,
                    0,
                    0,
                    self.smf_ch_mask as u32,
                    &self.smf_error,
                );
            }
        }

        fn process_web_midi(&mut self) {
            let msgs = midi_drain();
            if !msgs.is_empty() {
                audio_start();
            }
            let mut batch: Vec<u32> = Vec::with_capacity(msgs.len());
            for packed in msgs {
                let status = ((packed >> 16) & 0xff) as u8;
                let d1 = ((packed >> 8) & 0xff) as u8;
                let d2 = (packed & 0xff) as u8;
                let kind = status & 0xf0;
                let ch = status & 0x0f;
                match kind {
                    0x90 => {
                        let c = (ch & 0x0f) as usize;
                        let n = (d1 & 0x7f) as usize;
                        self.midi_active_notes[c][n] = d2 > 0;
                        batch.push(midi_word(status, d1, d2));
                    }
                    0x80 => {
                        self.midi_active_notes[(ch & 0x0f) as usize][(d1 & 0x7f) as usize] = false;
                        batch.push(midi_word(status, d1, d2));
                    }
                    0xB0 => {
                        if matches!(d1, 120 | 123) {
                            self.midi_active_notes[(ch & 0x0f) as usize] = [false; 128];
                        }
                        batch.push(midi_word(status, d1, d2));
                    }
                    0xC0 | 0xE0 => {
                        batch.push(midi_word(status, d1, d2));
                    }
                    _ => {}
                }
            }
            if !batch.is_empty() {
                audio_send_midi(&batch);
            }
        }

        fn poll_file_results(&mut self) {
            loop {
                let val = files_take_result();
                if val.is_null() || val.is_undefined() {
                    break;
                }
                let kind = js_sys::Reflect::get(&val, &"kind".into())
                    .ok()
                    .and_then(|v| v.as_string())
                    .unwrap_or_default();
                let slot = js_sys::Reflect::get(&val, &"slot".into())
                    .ok()
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as usize;
                let name = js_sys::Reflect::get(&val, &"name".into())
                    .ok()
                    .and_then(|v| v.as_string())
                    .unwrap_or_default();
                let bytes = js_sys::Reflect::get(&val, &"bytes".into())
                    .ok()
                    .map(|v| js_sys::Uint8Array::new(&v).to_vec())
                    .unwrap_or_default();

                match kind.as_str() {
                    "midi" => {
                        self.load_smf_bytes(name, &bytes);
                        continue;
                    }
                    "patch" => match String::from_utf8(bytes) {
                        Ok(json) => gui::apply_file_result(
                            &mut self.ui_state,
                            &self.shared,
                            FileResult::PatchLoaded { slot, json },
                        ),
                        Err(e) => gui::apply_file_result(
                            &mut self.ui_state,
                            &self.shared,
                            FileResult::Status(format!("UTF-8 error: {e}")),
                        ),
                    },
                    "wav" => gui::apply_file_result(
                        &mut self.ui_state,
                        &self.shared,
                        FileResult::WavImported { slot, name, bytes },
                    ),
                    "bank" => match String::from_utf8(bytes) {
                        Ok(json) => gui::apply_file_result(
                            &mut self.ui_state,
                            &self.shared,
                            FileResult::BankLoaded { name, json },
                        ),
                        Err(e) => gui::apply_file_result(
                            &mut self.ui_state,
                            &self.shared,
                            FileResult::Status(format!("UTF-8 error: {e}")),
                        ),
                    },
                    _ => continue,
                }
            }
        }

        fn dispatch_file_request(&mut self, req: FileRequest) {
            match req {
                FileRequest::LoadPatch { slot } => {
                    files_pick_file("patch", slot as u32, ".tscpatch,.json");
                }
                FileRequest::SavePatch { filename, json } => {
                    files_download_bytes(&filename, json.as_bytes(), "application/json");
                    self.ui_state.status = format!("Downloaded {filename}");
                }
                FileRequest::ImportWav { slot } => {
                    files_pick_file("wav", slot as u32, ".wav,audio/wav");
                }
                FileRequest::ExportWav { filename, bytes } => {
                    files_download_bytes(&filename, &bytes, "audio/wav");
                    self.ui_state.status = format!("Downloaded {filename}");
                }
                FileRequest::ExportChipRom {
                    pcm,
                    samples,
                    patches,
                } => {
                    files_download_bytes("pcm.bin", &pcm, "application/octet-stream");
                    files_download_bytes("samples.bin", &samples, "application/octet-stream");
                    files_download_bytes("patches.bin", &patches, "application/octet-stream");
                    self.ui_state.status =
                        "Downloaded pcm.bin, samples.bin, patches.bin".to_string();
                }
                FileRequest::SaveBank { filename, json } => {
                    files_download_bytes(&filename, json.as_bytes(), "application/json");
                    self.ui_state.status = format!("Downloaded {filename}");
                }
                FileRequest::LoadBank => {
                    files_pick_file("bank", 0, ".tscbank,.json");
                }
            }
        }

        fn has_channel_voices(&self, ch: u8) -> bool {
            (self.enabled_ch_mask & (1u16 << (ch & 0x0f))) != 0
        }

        fn kbd_note_on(&mut self, note: u8, velocity: u8) {
            let active_prog = self.active_audition_program().min(63);
            let ch = self.kbd_channel & 0x0f;
            if self.has_channel_voices(ch) {
                if !self.smf.playing {
                    // Reset SMF-modified volume/expression/pitch-bend before live keyboard play
                    audio_send_midi(&[
                        midi_word(0xB0 | ch, 7, 127),
                        midi_word(0xB0 | ch, 11, 127),
                        midi_word(0xE0 | ch, 0, 64),
                        midi_word(0xC0 | ch, active_prog, 0),
                        midi_word(0x90 | ch, note, velocity),
                    ]);
                } else {
                    audio_send_midi(&[
                        midi_word(0xC0 | ch, active_prog, 0),
                        midi_word(0x90 | ch, note, velocity),
                    ]);
                }
            } else {
                audio_send_audition(active_prog, note, velocity, true);
            }
        }

        fn kbd_note_off(&mut self, note: u8) {
            let active_prog = self.active_audition_program().min(63);
            let ch = self.kbd_channel & 0x0f;
            if self.has_channel_voices(ch) {
                audio_send_midi(&[midi_word(0x80 | ch, note, 0)]);
            } else {
                audio_send_audition(active_prog, note, 0, false);
            }
        }

        fn release_all_kbd_notes(&mut self) {
            if let Some(old) = self.active_mouse_note.take() {
                self.kbd_note_off(old);
            }
            for note in 0..128u8 {
                if self.held_keys[note as usize] {
                    self.held_keys[note as usize] = false;
                    self.kbd_note_off(note);
                }
            }
        }

        fn handle_computer_keyboard(&mut self, ctx: &egui::Context) {
            if ctx.wants_keyboard_input() {
                return;
            }
            const KEY_MAP: &[(egui::Key, i8)] = &[
                (egui::Key::Z, 0),
                (egui::Key::S, 1),
                (egui::Key::X, 2),
                (egui::Key::D, 3),
                (egui::Key::C, 4),
                (egui::Key::V, 5),
                (egui::Key::G, 6),
                (egui::Key::B, 7),
                (egui::Key::H, 8),
                (egui::Key::N, 9),
                (egui::Key::J, 10),
                (egui::Key::M, 11),
                (egui::Key::Q, 12),
                (egui::Key::Num2, 13),
                (egui::Key::W, 14),
                (egui::Key::Num3, 15),
                (egui::Key::E, 16),
                (egui::Key::R, 17),
                (egui::Key::Num5, 18),
                (egui::Key::T, 19),
                (egui::Key::Num6, 20),
                (egui::Key::Y, 21),
                (egui::Key::Num7, 22),
                (egui::Key::U, 23),
                (egui::Key::I, 24),
            ];
            let base = (self.base_octave as i32 + 1) * 12;

            let mut to_on: Vec<u8> = Vec::new();
            let mut to_off: Vec<u8> = Vec::new();
            ctx.input(|inp| {
                for &(key, semi) in KEY_MAP {
                    let note = (base + semi as i32).clamp(0, 127) as u8;
                    let down = inp.key_down(key);
                    if down && !self.held_keys[note as usize] {
                        self.held_keys[note as usize] = true;
                        to_on.push(note);
                    } else if !down && self.held_keys[note as usize] {
                        self.held_keys[note as usize] = false;
                        to_off.push(note);
                    }
                }
            });
            for note in to_on {
                audio_start();
                self.kbd_note_on(note, 110);
            }
            for note in to_off {
                self.kbd_note_off(note);
            }
        }

        fn active_audition_program(&self) -> u8 {
            self.active_audition_prog
        }

        fn draw_web_header_controls(ui: &mut egui::Ui) {
            let running = audio_is_running();
            let sr = audio_sample_rate() as u32;
            let audio_btn = if running {
                egui::Button::new(
                    egui::RichText::new(format!("Audio ON ({sr} Hz)"))
                        .size(10.5)
                        .color(egui::Color32::WHITE),
                )
                .fill(egui::Color32::from_rgb(35, 110, 75))
            } else {
                egui::Button::new(
                    egui::RichText::new("▶ Start Audio")
                        .size(10.5)
                        .color(egui::Color32::WHITE),
                )
                .fill(egui::Color32::from_rgb(79, 143, 247))
            };
            if ui.add(audio_btn).clicked() {
                audio_start();
            }
            let err = audio_error();
            if !err.is_empty() {
                ui.colored_label(egui::Color32::from_rgb(248, 113, 113), err);
            }
            ui.label(
                egui::RichText::new(midi_status())
                    .size(10.0)
                    .color(egui::Color32::from_rgb(148, 156, 170)),
            );
        }

        fn draw_web_keyboard_controls(&mut self, ui: &mut egui::Ui) {
            let label_color = egui::Color32::from_rgb(148, 156, 170);
            let stepper_frame = egui::Frame::NONE
                .fill(egui::Color32::from_rgb(26, 29, 36))
                .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(52, 58, 70)))
                .corner_radius(3.0)
                .inner_margin(egui::Margin::symmetric(2, 1));

            ui.vertical(|ui| {
                ui.add_space(1.0);
                ui.spacing_mut().item_spacing.y = 7.0;

                // Row 1: Octave stepper
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.add_sized(
                        [24.0, 18.0],
                        egui::Label::new(egui::RichText::new("Oct").small().color(label_color)),
                    );
                    stepper_frame.show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 1.0;
                        if ui.add(egui::Button::new("−").small().frame(false)).clicked() {
                            self.base_octave = (self.base_octave - 1).clamp(1, 5);
                        }
                        ui.add_sized(
                            [24.0, 16.0],
                            egui::Label::new(
                                egui::RichText::new(format!("C{}", self.base_octave))
                                    .monospace()
                                    .strong()
                                    .small()
                                    .color(egui::Color32::from_rgb(228, 232, 238)),
                            ),
                        );
                        if ui.add(egui::Button::new("+").small().frame(false)).clicked() {
                            self.base_octave = (self.base_octave + 1).clamp(1, 5);
                        }
                    });
                });

                // Row 2: MIDI Channel stepper
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.add_sized(
                        [24.0, 18.0],
                        egui::Label::new(egui::RichText::new("Ch").small().color(label_color)),
                    )
                    .on_hover_text("Target MIDI channel for PATCH Program Change & keyboard playback");
                    let old_ch = self.kbd_channel;
                    let mut new_ch = old_ch;
                    let ch_tip = if self.has_channel_voices(old_ch) {
                        format!("MIDI Ch {} (routed)", old_ch + 1)
                    } else {
                        format!(
                            "MIDI Ch {} (0 voices routed -> audition fallback on Voice 16)",
                            old_ch + 1
                        )
                    };
                    stepper_frame.show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 1.0;
                        if ui.add(egui::Button::new("−").small().frame(false)).clicked() {
                            new_ch = old_ch.saturating_sub(1);
                        }
                        ui.add_sized(
                            [24.0, 16.0],
                            egui::Label::new(
                                egui::RichText::new(format!("{:02}", old_ch + 1))
                                    .monospace()
                                    .strong()
                                    .small()
                                    .color(egui::Color32::from_rgb(228, 232, 238)),
                            ),
                        )
                        .on_hover_text(ch_tip);
                        if ui.add(egui::Button::new("+").small().frame(false)).clicked() {
                            new_ch = (old_ch + 1).min(15);
                        }
                    });
                    if new_ch != old_ch {
                        self.release_all_kbd_notes();
                        self.kbd_channel = new_ch;
                        let prog = self.active_audition_prog.min(63);
                        audio_send_midi(&[midi_word(0xC0 | (self.kbd_channel & 0x0f), prog, 0)]);
                        self.last_sent_audition_prog = Some(self.active_audition_prog);
                    }
                });
            });

            ui.separator();
            self.draw_mini_piano(ui);
        }

        fn draw_mini_piano(&mut self, ui: &mut egui::Ui) {
            // 4 octaves + top C (49 semitones, 29 white keys)
            let white_semis: [u8; 29] = [
                0, 2, 4, 5, 7, 9, 11, // oct 0
                12, 14, 16, 17, 19, 21, 23, // oct 1
                24, 26, 28, 29, 31, 33, 35, // oct 2
                36, 38, 40, 41, 43, 45, 47, // oct 3
                48, // top C
            ];
            let black_after: [(usize, u8); 20] = [
                (0, 1),
                (1, 3),
                (3, 6),
                (4, 8),
                (5, 10),
                (7, 13),
                (8, 15),
                (10, 18),
                (11, 20),
                (12, 22),
                (14, 25),
                (15, 27),
                (17, 30),
                (18, 32),
                (19, 34),
                (21, 37),
                (22, 39),
                (24, 42),
                (25, 44),
                (26, 46),
            ];
            let w_key = 24.5f32;
            let h_key = 48.0f32;
            let total_w = w_key * white_semis.len() as f32;
            let (rect, resp) =
                ui.allocate_exact_size(egui::vec2(total_w, h_key), egui::Sense::click_and_drag());
            let painter = ui.painter_at(rect);
            let base = ((self.base_octave as i32 + 1) * 12).clamp(0, 78) as u8;

            // Hit test (black keys take precedence)
            let mut hovered_note: Option<u8> = None;
            if let Some(pos) = resp.interact_pointer_pos() {
                if rect.contains(pos) {
                    for &(w_idx, semi) in &black_after {
                        let x0 = rect.left() + (w_idx as f32 + 0.65) * w_key;
                        let brect = egui::Rect::from_min_size(
                            egui::pos2(x0, rect.top()),
                            egui::vec2(w_key * 0.7, h_key * 0.6),
                        );
                        if brect.contains(pos) {
                            hovered_note = Some(base + semi);
                            break;
                        }
                    }
                    if hovered_note.is_none() {
                        let idx = ((pos.x - rect.left()) / w_key).floor() as usize;
                        if let Some(&semi) = white_semis.get(idx) {
                            hovered_note = Some(base + semi);
                        }
                    }
                }
            }

            let pointer_down = ui.input(|i| i.pointer.primary_down()) && hovered_note.is_some();
            if pointer_down {
                if self.active_mouse_note != hovered_note {
                    if let Some(old) = self.active_mouse_note.take() {
                        self.kbd_note_off(old);
                    }
                    if let Some(n) = hovered_note {
                        audio_start();
                        self.kbd_note_on(n, 110);
                        self.active_mouse_note = Some(n);
                    }
                }
            } else if let Some(old) = self.active_mouse_note.take() {
                self.kbd_note_off(old);
            }

            // Combine all-channel Note-On state from SMF + Web MIDI
            let mut ext_active = [false; 128];
            let mut below_range = false;
            let mut above_range = false;
            let top_note = base.saturating_add(48);
            for ch in 0..16 {
                let ch_enabled = (self.smf_ch_mask & (1u16 << ch)) != 0;
                for n in 0..128 {
                    if (ch_enabled && self.smf_vis_notes[ch][n]) || self.midi_active_notes[ch][n] {
                        ext_active[n] = true;
                        if (n as u8) < base {
                            below_range = true;
                        } else if (n as u8) > top_note {
                            above_range = true;
                        }
                    }
                }
            }

            // Draw white keys
            for (i, &semi) in white_semis.iter().enumerate() {
                let note = base + semi;
                let manual =
                    self.active_mouse_note == Some(note) || self.held_keys[note as usize];
                let ext = ext_active[note as usize];
                let krect = egui::Rect::from_min_size(
                    egui::pos2(rect.left() + i as f32 * w_key, rect.top()),
                    egui::vec2(w_key - 1.0, h_key),
                );
                let fill = if manual {
                    egui::Color32::from_rgb(79, 143, 247)
                } else if ext {
                    egui::Color32::from_rgb(56, 189, 248)
                } else {
                    egui::Color32::from_rgb(228, 232, 238)
                };
                painter.rect_filled(krect, 2.0, fill);
                painter.rect_stroke(
                    krect,
                    2.0,
                    egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(45, 50, 60)),
                    egui::StrokeKind::Inside,
                );
                if semi % 12 == 0 {
                    let oct = self.base_octave + (semi / 12) as i8;
                    painter.text(
                        egui::pos2(krect.center().x, krect.bottom() - 3.0),
                        egui::Align2::CENTER_BOTTOM,
                        format!("C{oct}"),
                        egui::FontId::monospace(8.5),
                        if manual || ext {
                            egui::Color32::WHITE
                        } else {
                            egui::Color32::from_rgb(95, 102, 116)
                        },
                    );
                }
            }
            // Draw black keys
            for &(w_idx, semi) in &black_after {
                let note = base + semi;
                let manual =
                    self.active_mouse_note == Some(note) || self.held_keys[note as usize];
                let ext = ext_active[note as usize];
                let x0 = rect.left() + (w_idx as f32 + 0.65) * w_key;
                let brect = egui::Rect::from_min_size(
                    egui::pos2(x0, rect.top()),
                    egui::vec2(w_key * 0.7, h_key * 0.6),
                );
                let fill = if manual {
                    egui::Color32::from_rgb(59, 123, 227)
                } else if ext {
                    egui::Color32::from_rgb(14, 165, 233)
                } else {
                    egui::Color32::from_rgb(28, 31, 38)
                };
                painter.rect_filled(brect, 2.0, fill);
            }
            // Out-of-range active note indicators on left/right keyboard edges
            if below_range {
                painter.rect_filled(
                    egui::Rect::from_min_size(rect.min, egui::vec2(3.5, h_key)),
                    1.0,
                    egui::Color32::from_rgb(56, 189, 248),
                );
            }
            if above_range {
                painter.rect_filled(
                    egui::Rect::from_min_size(
                        egui::pos2(rect.right() - 3.5, rect.top()),
                        egui::vec2(3.5, h_key),
                    ),
                    1.0,
                    egui::Color32::from_rgb(56, 189, 248),
                );
            }
        }
    }

    impl eframe::App for TscWebApp {
        fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
            gui::apply_theme(ctx);

            // Pull live active voice bitmask from AudioWorklet
            let mask = (audio_voice_mask() & 0xffff) as u16;
            self.sink.voice_mask = mask;
            if let Ok(st) = self.shared.lock() {
                st.voice_active_mask.store(mask, Ordering::Relaxed);
            }

            self.poll_file_results();
            self.poll_smf_commands();
            self.process_web_midi();
            self.process_smf();
            self.handle_computer_keyboard(ctx);

            let shared = self.shared.clone();
            let mut ui_state = std::mem::take(&mut self.ui_state);
            gui::draw_gui_with_host_slots(
                ctx,
                &shared,
                &mut ui_state,
                |ui| {
                    Self::draw_web_header_controls(ui);
                },
                |ui| {
                    self.draw_web_keyboard_controls(ui);
                },
            );
            self.ui_state = ui_state;

            if let Some(req) = self.ui_state.pending_file_req.take() {
                self.dispatch_file_request(req);
            }

            self.sync_bank_and_routing();
            self.push_smf_dom_state();
            self.sink.flush();

            // Keep refreshing smoothly for LED strip, MIDI polling & seek bar
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
    }

    pub fn run() {
        let web_options = eframe::WebOptions::default();
        wasm_bindgen_futures::spawn_local(async {
            let document = web_sys::window()
                .expect("no window")
                .document()
                .expect("no document");
            let canvas = document
                .get_element_by_id("tsc_canvas")
                .expect("missing #tsc_canvas")
                .dyn_into::<web_sys::HtmlCanvasElement>()
                .expect("#tsc_canvas is not a canvas");
            eframe::WebRunner::new()
                .start(
                    canvas,
                    web_options,
                    Box::new(|_cc| Ok(Box::new(TscWebApp::new()))),
                )
                .await
                .expect("failed to start eframe");
        });
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {
    web_app::run();
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    eprintln!("tsc-web is a wasm32 web application. Build with: cd crates/tsc-web && trunk serve");
}
