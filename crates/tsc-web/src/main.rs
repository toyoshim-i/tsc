//! TSC-16 Web Synthesizer: shared `tsc-ui` (egui via `eframe`) + Aun `wasm32` AudioWorklet
//! + Web MIDI + interactive on-screen/computer keyboard.

#[cfg(target_arch = "wasm32")]
mod web_app {
    use eframe::egui;
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, Mutex};
    use tsc_synth::DataTarget;
    use tsc_ui::gui::{self, FileRequest, FileResult, SharedState, UiState};
    use tsc_ui::router::MidiRouter;
    use tsc_ui::ChipSink;
    use wasm_bindgen::prelude::*;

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
        #[wasm_bindgen(js_namespace = tscAudio, js_name = sendBulk)]
        fn audio_send_bulk(target: u8, addr: u32, bytes: &[u8]);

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

    pub struct TscWebApp {
        shared: Arc<Mutex<SharedState>>,
        ui_state: UiState,
        router: MidiRouter,
        sink: RemoteChipSink,
        base_octave: i8,
        active_mouse_note: Option<u8>,
        held_keys: [bool; 128],
        kbd_channel: u8,
        active_audition_prog: u8,
        initial_uploaded: bool,
    }

    impl TscWebApp {
        pub fn new() -> Self {
            Self {
                shared: Arc::new(Mutex::new(SharedState::new())),
                ui_state: UiState::default(),
                router: MidiRouter::new(),
                sink: RemoteChipSink::new(),
                base_octave: 2,
                active_mouse_note: None,
                held_keys: [false; 128],
                kbd_channel: 0,
                active_audition_prog: 0,
                initial_uploaded: false,
            }
        }

        fn sync_bank_and_routing(&mut self) {
            let Ok(mut st) = self.shared.lock() else {
                return;
            };
            if st.bank_dirty || !self.initial_uploaded {
                // Use fast bulk upload for PCM/SampleTable/PatchTable
                audio_send_bulk(DataTarget::Pcm as u8, 0, &st.packed.pcm);
                audio_send_bulk(DataTarget::SampleTable as u8, 0, &st.packed.sample_table);
                audio_send_bulk(DataTarget::Patch as u8, 0, &st.packed.patch_table);
                st.bank_dirty = false;
                self.initial_uploaded = true;
            }
            if st.routing_dirty {
                self.router
                    .sync_from_bank(&st.bank, &st.packed, &mut self.sink);
                st.routing_dirty = false;
            }
            if let Some((patch_slot, key_on)) = st.preview_cmd.take() {
                audio_start();
                self.router
                    .trigger_preview(patch_slot, key_on, &mut self.sink);
            }
            self.active_audition_prog = st
                .bank
                .find_slot_for_pool(self.ui_state.active_patch)
                .map(|s| s as u8)
                .unwrap_or(tsc_ui::router::AUDITION_PROGRAM);
        }

        fn process_web_midi(&mut self) {
            let msgs = midi_drain();
            if !msgs.is_empty() {
                audio_start();
            }
            for packed in msgs {
                let status = ((packed >> 16) & 0xff) as u8;
                let d1 = ((packed >> 8) & 0xff) as u8;
                let d2 = (packed & 0xff) as u8;
                let kind = status & 0xf0;
                let ch = status & 0x0f;
                match kind {
                    0x90 => {
                        if d2 > 0 {
                            self.router.note_on(ch, d1, d2, &mut self.sink);
                        } else {
                            self.router.note_off(ch, d1, &mut self.sink);
                        }
                    }
                    0x80 => self.router.note_off(ch, d1, &mut self.sink),
                    0xB0 => self.router.control_change(ch, d1, d2, &mut self.sink),
                    0xC0 => self.router.program_change(ch, d1),
                    0xE0 => {
                        let raw14 = (d1 as u16) | ((d2 as u16) << 7);
                        let norm = (raw14 as f32 / 8192.0) - 1.0;
                        self.router.pitch_bend(ch, norm, &mut self.sink);
                    }
                    _ => {}
                }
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

                let res = match kind.as_str() {
                    "patch" => match String::from_utf8(bytes) {
                        Ok(json) => FileResult::PatchLoaded { slot, json },
                        Err(e) => FileResult::Status(format!("UTF-8 error: {e}")),
                    },
                    "wav" => FileResult::WavImported { slot, name, bytes },
                    "bank" => match String::from_utf8(bytes) {
                        Ok(json) => FileResult::BankLoaded { name, json },
                        Err(e) => FileResult::Status(format!("UTF-8 error: {e}")),
                    },
                    _ => continue,
                };
                gui::apply_file_result(&mut self.ui_state, &self.shared, res);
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
            let active_prog = self.active_audition_program();
            let ch = self.kbd_channel;

            ctx.input(|inp| {
                for &(key, semi) in KEY_MAP {
                    let note = (base + semi as i32).clamp(0, 127) as u8;
                    let down = inp.key_down(key);
                    if down && !self.held_keys[note as usize] {
                        self.held_keys[note as usize] = true;
                        audio_start();
                        self.router.program_change(ch, active_prog);
                        self.router.note_on(ch, note, 110, &mut self.sink);
                    } else if !down && self.held_keys[note as usize] {
                        self.held_keys[note as usize] = false;
                        self.router.note_off(ch, note, &mut self.sink);
                    }
                }
            });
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
            ui.label(egui::RichText::new("Oct").small());
            if ui.small_button("−").clicked() {
                self.base_octave = (self.base_octave - 1).clamp(1, 5);
            }
            ui.label(format!("C{}", self.base_octave));
            if ui.small_button("+").clicked() {
                self.base_octave = (self.base_octave + 1).clamp(1, 5);
            }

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
            let active_prog = self.active_audition_program();
            let ch = self.kbd_channel;
            if pointer_down {
                if self.active_mouse_note != hovered_note {
                    if let Some(old) = self.active_mouse_note.take() {
                        self.router.note_off(ch, old, &mut self.sink);
                    }
                    if let Some(n) = hovered_note {
                        audio_start();
                        self.router.program_change(ch, active_prog);
                        self.router.note_on(ch, n, 110, &mut self.sink);
                        self.active_mouse_note = Some(n);
                    }
                }
            } else if let Some(old) = self.active_mouse_note.take() {
                self.router.note_off(ch, old, &mut self.sink);
            }

            // Draw white keys
            for (i, &semi) in white_semis.iter().enumerate() {
                let note = base + semi;
                let pressed =
                    self.active_mouse_note == Some(note) || self.held_keys[note as usize];
                let krect = egui::Rect::from_min_size(
                    egui::pos2(rect.left() + i as f32 * w_key, rect.top()),
                    egui::vec2(w_key - 1.0, h_key),
                );
                let fill = if pressed {
                    egui::Color32::from_rgb(79, 143, 247)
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
                        if pressed {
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
                let pressed =
                    self.active_mouse_note == Some(note) || self.held_keys[note as usize];
                let x0 = rect.left() + (w_idx as f32 + 0.65) * w_key;
                let brect = egui::Rect::from_min_size(
                    egui::pos2(x0, rect.top()),
                    egui::vec2(w_key * 0.7, h_key * 0.6),
                );
                let fill = if pressed {
                    egui::Color32::from_rgb(59, 123, 227)
                } else {
                    egui::Color32::from_rgb(28, 31, 38)
                };
                painter.rect_filled(brect, 2.0, fill);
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
            self.process_web_midi();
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
            self.sink.flush();

            // Keep refreshing smoothly for LED strip & MIDI polling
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
