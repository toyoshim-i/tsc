//! TSC-16 VST3 / CLAP plugin wrapping the Aun-compiled sound core (`aun/synth/core.aun`)
//! and unified MIDI engine (`aun/synth/midi.aun`) via `tsc-synth-aun`.
//!
//! Supported on Aun's native AArch64 targets (macOS Apple Silicon and Linux AArch64).

pub use tsc_ui::{bank, gui, presets, wav};

#[cfg(all(any(target_os = "macos", target_os = "linux"), target_arch = "aarch64"))]
mod plugin {
    use super::{bank, gui};
    use gui::{FileRequest, FileResult, SharedState, UiState};
    use nih_plug::prelude::*;
    use nih_plug_egui::{EguiState, create_egui_editor};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use tsc_synth::{BLOCK_SIZE, BlockOutput, NUM_VOICES, SAMPLE_RATE};
    use tsc_synth_aun::AunSoundChip;

    #[inline]
    fn midi_word(status: u8, d1: u8, d2: u8) -> u32 {
        (((status >> 4) as u32) & 0x0f)
            | ((status as u32) << 8)
            | (((d1 & 0x7f) as u32) << 16)
            | (((d2 & 0x7f) as u32) << 24)
    }

    pub struct TscSynthPlugin {
        params: Arc<TscParams>,
        shared: Arc<Mutex<SharedState>>,
        chip: AunSoundChip,
        initial_uploaded: bool,

        // 32-sample block buffer & simple sample-rate adapter when DAW != 48 kHz
        block: BlockOutput,
        block_pos: usize,
        host_sr: f32,
        resample_phase: f64,
        prev_l: f32,
        prev_r: f32,
        cur_l: f32,
        cur_r: f32,
    }

    #[derive(Params)]
    pub struct TscParams {
        #[persist = "editor-state"]
        editor_state: Arc<EguiState>,

        #[persist = "bank-json"]
        bank_json: Mutex<String>,
    }

    impl Default for TscParams {
        fn default() -> Self {
            let default_bank = bank::PatchSet::default_bank();
            let json = serde_json::to_string(&default_bank).unwrap_or_default();
            Self {
                editor_state: EguiState::from_size(1180, 600),
                bank_json: Mutex::new(json),
            }
        }
    }

    impl Default for TscSynthPlugin {
        fn default() -> Self {
            let shared = Arc::new(Mutex::new(SharedState::new()));
            let mut chip = AunSoundChip::new();
            chip.midi_reset(false);
            let mut plugin = Self {
                params: Arc::new(TscParams::default()),
                shared,
                chip,
                initial_uploaded: false,
                block: BlockOutput::default(),
                block_pos: BLOCK_SIZE,
                host_sr: SAMPLE_RATE as f32,
                resample_phase: 0.0,
                prev_l: 0.0,
                prev_r: 0.0,
                cur_l: 0.0,
                cur_r: 0.0,
            };
            plugin.sync_from_gui();
            plugin
        }
    }

    impl TscSynthPlugin {
        fn next_chip_sample(&mut self) -> (f32, f32) {
            if self.block_pos >= BLOCK_SIZE {
                self.chip
                    .render_block_into(&mut self.block.l, &mut self.block.r, &mut self.block.m);
                self.block_pos = 0;

                // Publish active voice bitmask for GUI LED strip
                let mut mask = 0u16;
                for v in 0..NUM_VOICES {
                    if self.chip.is_voice_active(v) {
                        mask |= 1u16 << v;
                    }
                }
                if let Ok(st) = self.shared.try_lock() {
                    st.voice_active_mask.store(mask, Ordering::Relaxed);
                }
            }
            let l = self.block.l[self.block_pos] as f32 / 32768.0;
            let r = self.block.r[self.block_pos] as f32 / 32768.0;
            self.block_pos += 1;
            (l, r)
        }

        fn sync_from_gui(&mut self) {
            if let Ok(mut st) = self.shared.try_lock() {
                let bank_was_dirty = st.bank_dirty;
                let routing_was_dirty = st.routing_dirty || !self.initial_uploaded;
                if st.bank_dirty || routing_was_dirty {
                    let (bnk, _packed) = st.bank.to_fm1_bnk_bytes();
                    let mut programs = [0u8; 16];
                    for (c, cfg) in st.bank.midi_channels.iter().enumerate() {
                        programs[c] = cfg.program.min(63);
                    }
                    if routing_was_dirty {
                        self.chip
                            .upload_bank_bnk(&bnk, &programs, st.bank.master_vol.min(127));
                    } else {
                        let pcm_len =
                            u32::from_le_bytes([bnk[8], bnk[9], bnk[10], bnk[11]]) as usize;
                        self.chip.write_bulk(0, 0, &bnk[9280..9280 + pcm_len]);
                        self.chip.write_bulk(1, 0, &bnk[5184..9280]);
                        self.chip.write_bulk(2, 0, &bnk[1088..5184]);
                        for (i, &b) in bnk[0..64].iter().enumerate() {
                            self.chip.midi_set_bank_header_byte(i as u32, b);
                        }
                        for (i, &b) in bnk[64..1088].iter().enumerate() {
                            self.chip.midi_set_bank_meta_byte(i as u32, b);
                        }
                        self.chip.midi_set_bank_loaded(true);
                        self.chip.write_reg(0x040, st.bank.master_vol.min(127));
                        self.chip.write_reg(0x041, st.bank.rev_level.min(127));
                        self.chip.write_reg(0x042, st.bank.rev_time.min(127));
                        self.chip.write_reg(0x043, st.bank.rev_damp.min(127));
                        self.chip.write_reg(0x044, st.bank.rev_predly.min(100));
                    }
                    st.bank_dirty = false;
                    st.routing_dirty = false;
                    st.global_dirty = false;
                    self.initial_uploaded = true;
                    if bank_was_dirty {
                        if let Ok(mut pj) = self.params.bank_json.try_lock() {
                            if let Ok(s) = serde_json::to_string(&st.bank) {
                                *pj = s;
                            }
                        }
                    }
                } else if st.global_dirty {
                    self.chip.write_reg(0x040, st.bank.master_vol.min(127));
                    self.chip.write_reg(0x041, st.bank.rev_level.min(127));
                    self.chip.write_reg(0x042, st.bank.rev_time.min(127));
                    self.chip.write_reg(0x043, st.bank.rev_damp.min(127));
                    self.chip.write_reg(0x044, st.bank.rev_predly.min(100));
                    st.global_dirty = false;
                }
                if let Some((patch_slot, key_on)) = st.preview_cmd.take() {
                    self.chip
                        .midi_trigger_audition(patch_slot.min(63), 69, 110, key_on);
                }
            }
        }
    }

    impl Plugin for TscSynthPlugin {
        const NAME: &'static str = "TSC-16 Cartridge Synth";
        const VENDOR: &'static str = "TOYOSHIMA-HOUSE";
        const URL: &'static str = "";
        const EMAIL: &'static str = "";
        const VERSION: &'static str = env!("CARGO_PKG_VERSION");

        const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
            main_input_channels: None,
            main_output_channels: NonZeroU32::new(2),
            ..AudioIOLayout::const_default()
        }];

        const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
        const SAMPLE_ACCURATE_AUTOMATION: bool = false;

        type SysExMessage = ();
        type BackgroundTask = ();

        fn params(&self) -> Arc<dyn Params> {
            self.params.clone()
        }

        fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
            let shared = self.shared.clone();
            let file_results: Arc<Mutex<Vec<FileResult>>> = Arc::new(Mutex::new(Vec::new()));
            let dialog_in_flight = Arc::new(AtomicBool::new(false));
            create_egui_editor(
                self.params.editor_state.clone(),
                UiState::default(),
                |_, _| {},
                move |egui_ctx, _setter, ui_state| {
                    if let Ok(mut results) = file_results.lock() {
                        for res in results.drain(..) {
                            gui::apply_file_result(ui_state, &shared, res);
                        }
                    }

                    gui::draw_gui(egui_ctx, &shared, ui_state);

                    if let Some(req) = ui_state.pending_file_req.take() {
                        if dialog_in_flight
                            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                            .is_ok()
                        {
                            let results = file_results.clone();
                            let in_flight = dialog_in_flight.clone();
                            std::thread::spawn(move || {
                                struct ResetFlag(Arc<AtomicBool>);
                                impl Drop for ResetFlag {
                                    fn drop(&mut self) {
                                        self.0.store(false, Ordering::Release);
                                    }
                                }
                                let _guard = ResetFlag(in_flight);
                                if let Some(res) = handle_native_file_request(req) {
                                    if let Ok(mut guard) = results.lock() {
                                        guard.push(res);
                                    }
                                }
                            });
                        }
                    }
                },
            )
        }

        fn initialize(
            &mut self,
            _audio_io_layout: &AudioIOLayout,
            buffer_config: &BufferConfig,
            _context: &mut impl InitContext<Self>,
        ) -> bool {
            self.host_sr = buffer_config.sample_rate;
            self.block_pos = BLOCK_SIZE;
            self.resample_phase = 0.0;

            // Restore persisted bank if DAW loaded saved state
            if let Ok(pj) = self.params.bank_json.lock() {
                if let Ok(restored) = serde_json::from_str::<bank::PatchSet>(&pj) {
                    if let Ok(mut st) = self.shared.lock() {
                        st.bank = restored;
                        st.repack();
                    }
                }
            }
            self.sync_from_gui();
            true
        }

        fn reset(&mut self) {
            self.chip.midi_reset(false);
            self.block_pos = BLOCK_SIZE;
            self.resample_phase = 0.0;
            self.initial_uploaded = false;
            self.sync_from_gui();
        }

        fn process(
            &mut self,
            buffer: &mut Buffer,
            _aux: &mut AuxiliaryBuffers,
            context: &mut impl ProcessContext<Self>,
        ) -> ProcessStatus {
            self.sync_from_gui();

            let mut next_event = context.next_event();
            let exact_48k = (self.host_sr - SAMPLE_RATE as f32).abs() < 1.0;
            let step = (SAMPLE_RATE as f64) / (self.host_sr.max(1.0) as f64);

            for (sample_id, channel_samples) in buffer.iter_samples().enumerate() {
                while let Some(event) = next_event {
                    if event.timing() > sample_id as u32 {
                        break;
                    }
                    match event {
                        NoteEvent::NoteOn {
                            channel,
                            note,
                            velocity,
                            ..
                        } => {
                            let vel = (velocity.clamp(0.0, 1.0) * 127.0).round() as u8;
                            self.chip
                                .midi_packet(midi_word(0x90 | (channel & 0x0f), note, vel));
                        }
                        NoteEvent::NoteOff { channel, note, .. } => {
                            self.chip
                                .midi_packet(midi_word(0x80 | (channel & 0x0f), note, 0));
                        }
                        NoteEvent::MidiCC {
                            channel, cc, value, ..
                        } => {
                            let v = (value.clamp(0.0, 1.0) * 127.0).round() as u8;
                            self.chip
                                .midi_packet(midi_word(0xB0 | (channel & 0x0f), cc, v));
                        }
                        NoteEvent::MidiPitchBend { channel, value, .. } => {
                            let raw14 = (value.clamp(0.0, 1.0) * 16383.0).round() as u16;
                            self.chip.midi_packet(midi_word(
                                0xE0 | (channel & 0x0f),
                                (raw14 & 0x7f) as u8,
                                ((raw14 >> 7) & 0x7f) as u8,
                            ));
                        }
                        NoteEvent::MidiProgramChange {
                            channel, program, ..
                        } => {
                            self.chip
                                .midi_packet(midi_word(0xC0 | (channel & 0x0f), program, 0));
                        }
                        _ => {}
                    }
                    next_event = context.next_event();
                }

                let (out_l, out_r) = if exact_48k {
                    self.next_chip_sample()
                } else {
                    while self.resample_phase >= 1.0 {
                        self.resample_phase -= 1.0;
                        self.prev_l = self.cur_l;
                        self.prev_r = self.cur_r;
                        let (nl, nr) = self.next_chip_sample();
                        self.cur_l = nl;
                        self.cur_r = nr;
                    }
                    let f = self.resample_phase as f32;
                    let l = self.prev_l + (self.cur_l - self.prev_l) * f;
                    let r = self.prev_r + (self.cur_r - self.prev_r) * f;
                    self.resample_phase += step;
                    (l, r)
                };

                let mut iter = channel_samples.into_iter();
                if let Some(l) = iter.next() {
                    *l = out_l;
                }
                if let Some(r) = iter.next() {
                    *r = out_r;
                }
            }

            ProcessStatus::Normal
        }
    }

    impl ClapPlugin for TscSynthPlugin {
        const CLAP_ID: &'static str = "io.github.toyoshim-i.tsc-16";
        const CLAP_DESCRIPTION: Option<&'static str> =
            Some("Bit-exact 16-voice cartridge expansion sound chip");
        const CLAP_MANUAL_URL: Option<&'static str> = None;
        const CLAP_SUPPORT_URL: Option<&'static str> = None;
        const CLAP_FEATURES: &'static [ClapFeature] = &[
            ClapFeature::Instrument,
            ClapFeature::Synthesizer,
            ClapFeature::Stereo,
        ];
    }

    impl Vst3Plugin for TscSynthPlugin {
        const VST3_CLASS_ID: [u8; 16] = *b"TSC16CartSynth01";
        const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] =
            &[Vst3SubCategory::Instrument, Vst3SubCategory::Synth];
    }

    fn handle_native_file_request(req: FileRequest) -> Option<FileResult> {
        match req {
            FileRequest::LoadPatch { slot } => {
                let path = rfd::FileDialog::new()
                    .add_filter("TSC Patch", &["tscpatch", "json"])
                    .pick_file()?;
                match std::fs::read_to_string(&path) {
                    Ok(json) => Some(FileResult::PatchLoaded { slot, json }),
                    Err(e) => Some(FileResult::Status(format!("Load failed: {e}"))),
                }
            }
            FileRequest::SavePatch { filename, json } => {
                let path = rfd::FileDialog::new()
                    .set_file_name(&filename)
                    .add_filter("TSC Patch", &["tscpatch"])
                    .save_file()?;
                match std::fs::write(&path, json) {
                    Ok(()) => Some(FileResult::Status(format!("Saved {}", path.display()))),
                    Err(e) => Some(FileResult::Status(format!("Save failed: {e}"))),
                }
            }
            FileRequest::ImportWav { slot } => {
                let path = rfd::FileDialog::new()
                    .add_filter("WAV", &["wav"])
                    .pick_file()?;
                let name = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Imported.wav")
                    .to_string();
                match std::fs::read(&path) {
                    Ok(bytes) => Some(FileResult::WavImported { slot, name, bytes }),
                    Err(e) => Some(FileResult::Status(format!("WAV open failed: {e}"))),
                }
            }
            FileRequest::ExportWav { filename, bytes } => {
                let path = rfd::FileDialog::new()
                    .set_file_name(&filename)
                    .add_filter("WAV", &["wav"])
                    .save_file()?;
                match std::fs::write(&path, bytes) {
                    Ok(()) => Some(FileResult::Status(format!("Exported {}", path.display()))),
                    Err(e) => Some(FileResult::Status(format!("Export failed: {e}"))),
                }
            }
            FileRequest::ExportChipRom {
                pcm,
                samples,
                patches,
            } => {
                let dir = rfd::FileDialog::new().pick_folder()?;
                let r1 = std::fs::write(dir.join("pcm.bin"), &pcm);
                let r2 = std::fs::write(dir.join("samples.bin"), &samples);
                let r3 = std::fs::write(dir.join("patches.bin"), &patches);
                match (r1, r2, r3) {
                    (Ok(()), Ok(()), Ok(())) => Some(FileResult::Status(format!(
                        "Exported ROM binaries to {}",
                        dir.display()
                    ))),
                    _ => Some(FileResult::Status("ROM export failed".to_string())),
                }
            }
            FileRequest::SaveBank { filename, json } => {
                let path = rfd::FileDialog::new()
                    .set_file_name(&filename)
                    .add_filter("TSC Bank", &["tscbank"])
                    .save_file()?;
                match std::fs::write(&path, json) {
                    Ok(()) => Some(FileResult::Status(format!("Saved {}", path.display()))),
                    Err(e) => Some(FileResult::Status(format!("Save failed: {e}"))),
                }
            }
            FileRequest::LoadBank => {
                let path = rfd::FileDialog::new()
                    .add_filter("TSC Bank", &["tscbank", "json"])
                    .pick_file()?;
                let name = path.display().to_string();
                match std::fs::read_to_string(&path) {
                    Ok(json) => Some(FileResult::BankLoaded { name, json }),
                    Err(e) => Some(FileResult::Status(format!("Load failed: {e}"))),
                }
            }
        }
    }

    nih_export_clap!(TscSynthPlugin);
    nih_export_vst3!(TscSynthPlugin);
}

#[cfg(all(any(target_os = "macos", target_os = "linux"), target_arch = "aarch64"))]
pub use plugin::{TscParams, TscSynthPlugin};
