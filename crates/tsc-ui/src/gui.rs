//! Landscape hardware-synth-style egui interface with tick-marked rotary knobs.

use crate::bank::{PackedBank, PatchSet, StandalonePatch, StandaloneSample};
use crate::wav;
use egui::{
    self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Shape, Stroke, StrokeKind,
    Vec2,
};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use tsc_synth::{PATCH_COUNT, PCM_SIZE};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewTab {
    Patch,
    Waveform,
    PatchSet,
    Routing,
}

/// Shared state between GUI and audio processor.
pub struct SharedState {
    pub bank: PatchSet,
    pub packed: PackedBank,
    pub bank_dirty: bool,
    pub routing_dirty: bool,
    pub preview_cmd: Option<(u8, bool)>,
    pub voice_active_mask: Arc<AtomicU16>,
}

impl SharedState {
    pub fn new() -> Self {
        let bank = PatchSet::default_bank();
        let packed = bank.pack();
        Self {
            bank,
            packed,
            bank_dirty: true,
            routing_dirty: true,
            preview_cmd: None,
            voice_active_mask: Arc::new(AtomicU16::new(0)),
        }
    }

    pub fn repack(&mut self) {
        self.packed = self.bank.pack();
        self.bank_dirty = true;
        self.routing_dirty = true;
    }
}

impl Default for SharedState {
    fn default() -> Self {
        Self::new()
    }
}

/// Platform-agnostic file I/O requests emitted by the GUI so native (`rfd`)
/// and Web (`<input type="file">` / Blob download) hosts can fulfill them.
#[derive(Debug, Clone)]
pub enum FileRequest {
    LoadPatch { slot: usize },
    SavePatch { filename: String, json: String },
    ImportWav { slot: usize },
    ExportWav { filename: String, bytes: Vec<u8> },
    ExportChipRom { pcm: Vec<u8>, samples: Vec<u8>, patches: Vec<u8> },
    SaveBank { filename: String, json: String },
    LoadBank,
}

/// Completed asynchronous/synchronous file I/O result delivered back to the GUI.
#[derive(Debug, Clone)]
pub enum FileResult {
    PatchLoaded { slot: usize, json: String },
    WavImported { slot: usize, name: String, bytes: Vec<u8> },
    BankLoaded { name: String, json: String },
    Status(String),
}

/// Apply a completed `FileResult` to `UiState` and `SharedState`.
pub fn apply_file_result(ui_state: &mut UiState, shared: &Arc<Mutex<SharedState>>, res: FileResult) {
    let Ok(mut st) = shared.lock() else {
        return;
    };
    match res {
        FileResult::PatchLoaded { slot, json } => {
            match serde_json::from_str::<StandalonePatch>(&json) {
                Ok(patch) => {
                    ui_state.status = format!("Loaded patch '{}'", patch.name);
                    if slot < PATCH_COUNT {
                        st.bank.patches[slot] = Some(patch);
                        st.repack();
                    }
                }
                Err(e) => ui_state.status = format!("Load failed: {e}"),
            }
        }
        FileResult::WavImported { slot, name, bytes } => match wav::import_wav_bytes(&name, &bytes) {
            Ok(smpl) => {
                ui_state.status = format!(
                    "Imported {} ({:.1} KB)",
                    smpl.name,
                    smpl.pcm.len() as f32 / 1024.0
                );
                if let Some(Some(patch)) = st.bank.patches.get_mut(slot) {
                    patch.sample = Some(smpl);
                    patch.use_noise = false;
                    st.repack();
                }
            }
            Err(e) => ui_state.status = e,
        },
        FileResult::BankLoaded { name, json } => match serde_json::from_str::<PatchSet>(&json) {
            Ok(bank) => {
                st.bank = bank;
                ui_state.status = format!("Loaded {name}");
                st.repack();
            }
            Err(e) => ui_state.status = format!("Load failed: {e}"),
        },
        FileResult::Status(msg) => {
            ui_state.status = msg;
        }
    }
}

/// Local UI-only state (selected tab, patch, EG tab, status bar text).
pub struct UiState {
    pub tab: ViewTab,
    pub active_patch: usize,
    pub active_eg: usize,
    pub bank_selected_slot: usize,
    pub status: String,
    pub previewing: bool,
    pub pending_file_req: Option<FileRequest>,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            tab: ViewTab::Patch,
            active_patch: 0,
            active_eg: 0,
            bank_selected_slot: 0,
            status: "Ready".to_string(),
            previewing: false,
            pending_file_req: None,
        }
    }
}

const ACCENT: Color32 = Color32::from_rgb(79, 143, 247);
const PANEL_BG: Color32 = Color32::from_rgb(30, 33, 39);
const CARD_BG: Color32 = Color32::from_rgb(38, 42, 50);
const BORDER_COL: Color32 = Color32::from_rgb(62, 68, 80);
const MUTED_COL: Color32 = Color32::from_rgb(148, 156, 170);
const SERIES_COLORS: [Color32; 6] = [
    Color32::from_rgb(79, 143, 247),
    Color32::from_rgb(52, 211, 153),
    Color32::from_rgb(251, 191, 36),
    Color32::from_rgb(249, 115, 22),
    Color32::from_rgb(168, 85, 247),
    Color32::from_rgb(236, 72, 153),
];

/// Tick-marked rotary knob widget (vertical drag + double-click reset).
#[allow(clippy::too_many_arguments)]
fn rotary_knob(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut i32,
    min: i32,
    max: i32,
    default_val: i32,
    size: f32,
    bipolar: bool,
    fmt: impl Fn(i32) -> String,
) -> bool {
    let mut changed = false;
    let col_w = (size + 10.0).max(44.0);
    let col_h = size + 28.0;
    ui.allocate_ui_with_layout(
        Vec2::new(col_w, col_h),
        egui::Layout::top_down(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(egui::RichText::new(label).size(9.5).color(MUTED_COL));

            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click_and_drag());
            if resp.dragged() {
                let dy = -resp.drag_delta().y;
                let span = (max - min) as f32;
                let delta = (dy / 120.0 * span).round() as i32;
                if delta != 0 {
                    let next = (*value + delta).clamp(min, max);
                    if next != *value {
                        *value = next;
                        changed = true;
                    }
                }
            }
            if resp.double_clicked() && *value != default_val {
                *value = default_val;
                changed = true;
            }

            let painter = ui.painter();
            let center = rect.center();
            let r = size * 0.34;
            let tick_r1 = size * 0.43;
            let tick_r2 = size * 0.49;

            // 11 tick marks from -135 deg to +135 deg
            for i in 0..=10 {
                let deg = -135.0f32 + (i as f32) * 27.0;
                let rad = (deg - 90.0).to_radians();
                let p1 = Pos2::new(
                    center.x + tick_r1 * rad.cos(),
                    center.y + tick_r1 * rad.sin(),
                );
                let p2 = Pos2::new(
                    center.x + tick_r2 * rad.cos(),
                    center.y + tick_r2 * rad.sin(),
                );
                let major = i % 5 == 0;
                painter.line_segment(
                    [p1, p2],
                    Stroke::new(
                        if major { 1.3_f32 } else { 0.8_f32 },
                        if major { MUTED_COL } else { BORDER_COL },
                    ),
                );
            }

            // Body
            painter.circle(center, r, CARD_BG, Stroke::new(1.3_f32, BORDER_COL));

            // Active arc
            let norm = ((*value - min) as f32 / (max - min).max(1) as f32).clamp(0.0, 1.0);
            let end_deg = -135.0 + norm * 270.0;
            let start_deg = if bipolar { 0.0 } else { -135.0 };
            let steps = 20;
            if (end_deg - start_deg).abs() > 1.0 {
                let mut pts = Vec::with_capacity(steps + 1);
                for s in 0..=steps {
                    let t = s as f32 / steps as f32;
                    let deg = start_deg + (end_deg - start_deg) * t;
                    let rad = (deg - 90.0).to_radians();
                    pts.push(Pos2::new(
                        center.x + (r + 1.8) * rad.cos(),
                        center.y + (r + 1.8) * rad.sin(),
                    ));
                }
                painter.add(Shape::line(pts, Stroke::new(2.0_f32, ACCENT)));
            }

            // Pointer
            let rad = (end_deg - 90.0).to_radians();
            let p1 = Pos2::new(
                center.x + r * 0.25 * rad.cos(),
                center.y + r * 0.25 * rad.sin(),
            );
            let p2 = Pos2::new(
                center.x + r * 0.86 * rad.cos(),
                center.y + r * 0.86 * rad.sin(),
            );
            painter.line_segment([p1, p2], Stroke::new(1.8_f32, Color32::WHITE));

            ui.label(egui::RichText::new(fmt(*value)).size(9.5).monospace());
        },
    );
    changed
}

fn module_frame() -> egui::Frame {
    egui::Frame::NONE
        .fill(PANEL_BG)
        .stroke(Stroke::new(1.0_f32, BORDER_COL))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(10.0)
}

/// Renders crisp bold text even with egui's Light-weight default font
/// by double-striking the laid-out galley with a subpixel horizontal offset.
fn bold_label(ui: &mut egui::Ui, text: &str, size: f32, color: Color32) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), FontId::proportional(size), color);
    let (rect, _) = ui.allocate_exact_size(galley.size() + Vec2::new(1.0, 0.0), Sense::hover());
    ui.painter().galley(rect.min, galley.clone(), color);
    ui.painter()
        .galley(rect.min + Vec2::new(0.7, 0.0), galley, color);
}

fn bold_mono_label(ui: &mut egui::Ui, text: &str, size: f32, color: Color32) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), FontId::monospace(size), color);
    let (rect, _) = ui.allocate_exact_size(galley.size() + Vec2::new(1.0, 0.0), Sense::hover());
    ui.painter().galley(rect.min, galley.clone(), color);
    ui.painter()
        .galley(rect.min + Vec2::new(0.7, 0.0), galley, color);
}

fn section_title(ui: &mut egui::Ui, title: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (dot_rect, _) = ui.allocate_exact_size(Vec2::new(4.0, 12.0), Sense::hover());
        ui.painter()
            .rect_filled(dot_rect, CornerRadius::same(2), ACCENT);
        bold_label(ui, title, 11.5, Color32::from_rgb(242, 246, 252));
    });
}

fn pill_btn(ui: &mut egui::Ui, selected: bool, label: &str) -> egui::Response {
    let (fill, stroke, text_col) = if selected {
        (ACCENT, Stroke::new(1.0_f32, ACCENT), Color32::WHITE)
    } else {
        (
            CARD_BG,
            Stroke::new(1.0_f32, BORDER_COL),
            Color32::from_rgb(210, 216, 226),
        )
    };
    ui.add(
        egui::Button::new(egui::RichText::new(label).size(11.0).color(text_col))
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(4)),
    )
}

fn dark_synth_visuals() -> egui::Visuals {
    let mut v = egui::Visuals::dark();
    v.panel_fill = PANEL_BG;
    v.window_fill = PANEL_BG;
    v.extreme_bg_color = Color32::from_rgb(20, 22, 27);
    v.faint_bg_color = CARD_BG;
    v.override_text_color = Some(Color32::from_rgb(228, 232, 240));
    v.selection.bg_fill = ACCENT;
    v.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.noninteractive.bg_fill = PANEL_BG;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_COL);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(210, 216, 226));
    v.widgets.noninteractive.corner_radius = CornerRadius::same(4);
    v.widgets.inactive.bg_fill = CARD_BG;
    v.widgets.inactive.weak_bg_fill = CARD_BG;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_COL);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(224, 228, 236));
    v.widgets.inactive.corner_radius = CornerRadius::same(4);
    v.widgets.hovered.bg_fill = Color32::from_rgb(50, 56, 68);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(50, 56, 68);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.hovered.corner_radius = CornerRadius::same(4);
    v.widgets.active.bg_fill = ACCENT;
    v.widgets.active.weak_bg_fill = ACCENT;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.active.corner_radius = CornerRadius::same(4);
    v
}

pub fn apply_theme(ctx: &egui::Context) {
    ctx.set_visuals(dark_synth_visuals());
    ctx.style_mut(|s| {
        s.spacing.item_spacing = Vec2::new(8.0, 5.0);
        s.spacing.button_padding = Vec2::new(8.0, 3.5);
        s.spacing.interact_size = Vec2::new(32.0, 22.0);
        s.spacing.slider_width = 160.0;
        s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(11.5));
        s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(11.0));
        s.text_styles.insert(egui::TextStyle::Monospace, FontId::monospace(11.0));
        s.text_styles.insert(egui::TextStyle::Small, FontId::proportional(10.0));
    });
}

pub fn draw_gui(ctx: &egui::Context, shared: &Arc<Mutex<SharedState>>, ui_state: &mut UiState) {
    apply_theme(ctx);
    let Ok(mut st) = shared.lock() else {
        return;
    };

    let mut need_repack = false;
    let mut need_routing = false;

    // Ensure active_patch has a patch when editing
    if st.bank.patches[ui_state.active_patch].is_none() {
        st.bank.patches[ui_state.active_patch] = Some(StandalonePatch::default_sine(&format!(
            "Patch {:02}",
            ui_state.active_patch
        )));
        need_repack = true;
    }

    // ---- TOP BAR ----
    egui::TopBottomPanel::top("top_bar")
        .frame(
            egui::Frame::NONE
                .fill(PANEL_BG)
                .stroke(Stroke::new(1.0_f32, BORDER_COL))
                .inner_margin(egui::Margin::symmetric(10, 6)),
        )
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                // Brand + Nav
                egui::Frame::NONE
                    .fill(ACCENT)
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        bold_mono_label(ui, "TSC-16", 12.5, Color32::WHITE);
                    });

                ui.add_space(4.0);
                for (tab, title) in [
                    (ViewTab::Patch, "PATCH"),
                    (ViewTab::Waveform, "WAVEFORM"),
                    (ViewTab::PatchSet, "PATCH SET"),
                    (ViewTab::Routing, "ROUTING"),
                ] {
                    if pill_btn(ui, ui_state.tab == tab, title).clicked() {
                        ui_state.tab = tab;
                    }
                }

                ui.separator();

                // Active standalone patch selector
                if ui.button("◀").clicked() {
                    ui_state.active_patch = (ui_state.active_patch + PATCH_COUNT - 1) % PATCH_COUNT;
                }
                let cur_name = st.bank.patches[ui_state.active_patch]
                    .as_ref()
                    .map(|p| format!("{:02}: {}", ui_state.active_patch, p.name))
                    .unwrap_or_else(|| format!("{:02}: (Empty)", ui_state.active_patch));
                egui::ComboBox::from_id_salt("active_patch_cb")
                    .selected_text(cur_name)
                    .width(145.0)
                    .show_ui(ui, |ui| {
                        for i in 0..PATCH_COUNT {
                            let lbl = st.bank.patches[i]
                                .as_ref()
                                .map(|p| format!("{:02}: {}", i, p.name))
                                .unwrap_or_else(|| format!("{:02}: —", i));
                            if ui.selectable_value(&mut ui_state.active_patch, i, lbl).clicked() {}
                        }
                    });
                if ui.button("▶").clicked() {
                    ui_state.active_patch = (ui_state.active_patch + 1) % PATCH_COUNT;
                }

                if ui.button("Load").clicked() {
                    ui_state.pending_file_req = Some(FileRequest::LoadPatch {
                        slot: ui_state.active_patch,
                    });
                }
                if ui.button("Save").clicked() {
                    if let Some(patch) = &st.bank.patches[ui_state.active_patch] {
                        match serde_json::to_string_pretty(patch) {
                            Ok(json) => {
                                ui_state.pending_file_req = Some(FileRequest::SavePatch {
                                    filename: format!("{}.tscpatch", patch.name),
                                    json,
                                });
                            }
                            Err(e) => ui_state.status = format!("Save failed: {e}"),
                        }
                    }
                }
                if ui.button("Init").clicked() {
                    st.bank.patches[ui_state.active_patch] =
                        Some(StandalonePatch::default_sine(&format!(
                            "Init {:02}",
                            ui_state.active_patch
                        )));
                    ui_state.status = format!("Initialized patch {:02}", ui_state.active_patch);
                    need_repack = true;
                }
                ui.menu_button("Presets", |ui| {
                    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        for (pi, fp) in crate::presets::factory_patches().into_iter().enumerate() {
                            if ui.button(format!("{pi:02}: {}", fp.name)).clicked() {
                                ui_state.status = format!(
                                    "Loaded preset '{}' into slot {:02}",
                                    fp.name, ui_state.active_patch
                                );
                                st.bank.patches[ui_state.active_patch] = Some(fp);
                                need_repack = true;
                                ui.close_menu();
                            }
                        }
                    });
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut pre = st.bank.rev_predly as i32;
                    if rotary_knob(ui, "PRE", &mut pre, 0, 100, 16, 32.0, false, |v| {
                        format!("{v}ms")
                    }) {
                        st.bank.rev_predly = pre as u8;
                        need_routing = true;
                    }
                    let mut damp = st.bank.rev_damp as i32;
                    if rotary_knob(ui, "DAMP", &mut damp, 0, 127, 32, 32.0, false, |v| {
                        let fc = 12000.0 * 2.0f32.powf(-(v as f32) / 24.0);
                        if fc >= 1000.0 {
                            format!("{:.1}k", fc / 1000.0)
                        } else {
                            format!("{:.0}", fc)
                        }
                    }) {
                        st.bank.rev_damp = damp as u8;
                        need_routing = true;
                    }
                    let mut rtime = st.bank.rev_time as i32;
                    if rotary_knob(ui, "TIME", &mut rtime, 0, 127, 64, 32.0, false, |v| {
                        format!("{:.1}s", 0.2 * 2.0f32.powf((v as f32) / 24.0))
                    }) {
                        st.bank.rev_time = rtime as u8;
                        need_routing = true;
                    }
                    let mut rlvl = st.bank.rev_level as i32;
                    if rotary_knob(ui, "REV", &mut rlvl, 0, 127, 72, 32.0, false, |v| {
                        if v == 0 {
                            "OFF".to_string()
                        } else {
                            format!("{:.0}dB", -((127 - v) as f32) * 0.376)
                        }
                    }) {
                        st.bank.rev_level = rlvl as u8;
                        need_routing = true;
                    }
                    let mut mvol = st.bank.master_vol as i32;
                    if rotary_knob(ui, "MASTER", &mut mvol, 0, 127, 127, 32.0, false, |v| {
                        if v == 0 {
                            "-inf".to_string()
                        } else {
                            format!("{:.0}dB", -((127 - v) as f32) * 0.376)
                        }
                    }) {
                        st.bank.master_vol = mvol as u8;
                        need_routing = true;
                    }
                });
            });
        });

    // ---- DEDICATED BOTTOM STATUS BAR ----
    egui::TopBottomPanel::bottom("status_bar")
        .frame(
            egui::Frame::NONE
                .fill(PANEL_BG)
                .stroke(Stroke::new(1.0_f32, BORDER_COL))
                .inner_margin(egui::Margin::symmetric(10, 4)),
        )
        .show(ctx, |ui| {
            let (_, used_voices) = st.bank.compute_voice_ranges();
            let used_kb = st.packed.used_pcm_bytes as f32 / 1024.0;
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(&ui_state.status).monospace().color(MUTED_COL));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let sram_col = if st.packed.overflow_pcm || st.packed.overflow_samples {
                        Color32::from_rgb(248, 113, 113)
                    } else {
                        MUTED_COL
                    };
                    ui.label(
                        egui::RichText::new(format!(
                            "VOICES {used_voices}/16 · PCM {used_kb:.1}/256.0 KB"
                        ))
                        .monospace()
                        .color(sram_col),
                    );
                });
            });
        });

    // ---- CENTRAL VIEW ----
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(Color32::from_rgb(22, 24, 29)).inner_margin(10.0))
        .show(ctx, |ui| match ui_state.tab {
            ViewTab::Patch => draw_patch_view(ui, &mut st, ui_state, &mut need_repack),
            ViewTab::Waveform => draw_waveform_view(ui, &mut st, ui_state, &mut need_repack),
            ViewTab::PatchSet => {
                draw_patch_set_view(ui, &mut st, ui_state, &mut need_repack, &mut need_routing)
            }
            ViewTab::Routing => draw_routing_view(ui, &mut st, &mut need_routing),
        });

    if need_repack {
        st.repack();
    } else if need_routing {
        st.routing_dirty = true;
    }
}

fn draw_patch_view(
    ui: &mut egui::Ui,
    st: &mut SharedState,
    ui_state: &mut UiState,
    need_repack: &mut bool,
) {
    let Some(patch) = st.bank.patches[ui_state.active_patch].as_mut() else {
        return;
    };

    // Row 1: OSC / FILTER / LFO / FM
    ui.columns(4, |cols| {
        // Col 0: OSC / SAMPLE
        module_frame().show(&mut cols[0], |ui| {
            ui.set_min_height(176.0);
            ui.horizontal(|ui| {
                section_title(ui, "OSC / SAMPLE");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Wave").clicked() {
                        ui_state.tab = ViewTab::Waveform;
                    }
                    if ui.checkbox(&mut patch.use_noise, "Noise").changed() {
                        *need_repack = true;
                    }
                });
            });
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Name");
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut patch.name)
                            .desired_width(ui.available_width()),
                    )
                    .changed()
                {
                    *need_repack = true;
                }
            });
            let info = if patch.use_noise {
                "Built-in Noise (255)".to_string()
            } else if let Some(s) = &patch.sample {
                format!(
                    "{} · {}b · {:.1}KB",
                    s.name,
                    if s.is_16bit { 16 } else { 8 },
                    s.pcm.len() as f32 / 1024.0
                )
            } else {
                "(No Sample)".to_string()
            };
            ui.label(egui::RichText::new(info).size(10.0).monospace().color(MUTED_COL));

            ui.horizontal(|ui| {
                let mut lvl = patch.params.level as i32;
                if rotary_knob(ui, "LEVEL", &mut lvl, 0, 127, 8, 38.0, false, |v| {
                    format!("-{:.1}", v as f32 * 0.75)
                }) {
                    patch.params.level = lvl as u8;
                    *need_repack = true;
                }
                let mut pan = patch.params.pan as i32;
                if rotary_knob(ui, "PAN", &mut pan, -64, 63, 0, 38.0, true, |v| {
                    if v == 0 {
                        "C".to_string()
                    } else if v < 0 {
                        format!("L{}", -v)
                    } else {
                        format!("R{v}")
                    }
                }) {
                    patch.params.pan = pan as i8;
                    *need_repack = true;
                }
                let mut send = patch.params.send as i32;
                if rotary_knob(ui, "SEND", &mut send, 0, 127, 32, 38.0, false, |v| {
                    v.to_string()
                }) {
                    patch.params.send = send as u8;
                    *need_repack = true;
                }
                let mut porta = patch.params.porta_time as i32;
                if rotary_knob(ui, "PORTA", &mut porta, 0, 127, 0, 38.0, false, |v| {
                    v.to_string()
                }) {
                    patch.params.porta_time = porta as u8;
                    *need_repack = true;
                }
            });
            let mut leg = (patch.params.porta_mode & 1) != 0;
            if ui.checkbox(&mut leg, "Legato").changed() {
                patch.params.porta_mode = if leg { 1 } else { 0 };
                *need_repack = true;
            }
        });

        // Col 1: FILTER (SVF)
        module_frame().show(&mut cols[1], |ui| {
            ui.set_min_height(176.0);
            section_title(ui, "FILTER (SVF)");
            ui.separator();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (m, lbl) in [(0, "OFF"), (1, "LP"), (2, "BP"), (3, "HP"), (4, "NT")] {
                    if pill_btn(ui, patch.params.filter_mode == m, lbl).clicked() {
                        patch.params.filter_mode = m;
                        *need_repack = true;
                    }
                }
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 18.0;
                ui.add_space(14.0);
                let mut cut = (patch.params.filter_cutoff >> 8) as i32;
                if rotary_knob(ui, "CUTOFF", &mut cut, 0, 135, 100, 42.0, false, |v| {
                    format!("{:.0}Hz", 440.0 * 2.0f32.powf((v as f32 - 69.0) / 12.0))
                }) {
                    patch.params.filter_cutoff = (cut as u16) << 8;
                    *need_repack = true;
                }
                let mut reso = patch.params.filter_reso as i32;
                if rotary_knob(ui, "RESO", &mut reso, 0, 127, 0, 42.0, false, |v| {
                    format!("Q{:.1}", 0.5 * 40.0f32.powf(v as f32 / 127.0))
                }) {
                    patch.params.filter_reso = reso as u8;
                    *need_repack = true;
                }
                let mut kt = patch.params.filter_keytrack as i32;
                if rotary_knob(ui, "KEYTRK", &mut kt, -128, 127, 0, 42.0, true, |v| {
                    format!("{}%", (v * 100) / 64)
                }) {
                    patch.params.filter_keytrack = kt as i8;
                    *need_repack = true;
                }
            });
        });

        // Col 2: LFO
        module_frame().show(&mut cols[2], |ui| {
            ui.set_min_height(176.0);
            ui.horizontal(|ui| {
                section_title(ui, "LFO");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut a_on = (patch.params.lfo_mode & (1 << 5)) != 0;
                    let mut p_on = (patch.params.lfo_mode & (1 << 4)) != 0;
                    let mut sync = (patch.params.lfo_mode & (1 << 3)) != 0;
                    if ui.checkbox(&mut a_on, "A").changed()
                        | ui.checkbox(&mut p_on, "P").changed()
                        | ui.checkbox(&mut sync, "Sync").changed()
                    {
                        patch.params.lfo_mode = (patch.params.lfo_mode & 0x07)
                            | if sync { 1 << 3 } else { 0 }
                            | if p_on { 1 << 4 } else { 0 }
                            | if a_on { 1 << 5 } else { 0 };
                        *need_repack = true;
                    }
                });
            });
            ui.separator();
            let waves = ["Sine", "Triangle", "Saw Up", "Saw Down", "Square", "S&H"];
            let mut wf = (patch.params.lfo_mode & 0x07).min(5) as usize;
            egui::ComboBox::from_id_salt("lfo_wave_cb")
                .selected_text(waves[wf])
                .width(120.0)
                .show_ui(ui, |ui| {
                    for (i, w) in waves.iter().enumerate() {
                        if ui.selectable_value(&mut wf, i, *w).changed() {
                            patch.params.lfo_mode = (patch.params.lfo_mode & !0x07) | (wf as u8);
                            *need_repack = true;
                        }
                    }
                });
            ui.horizontal(|ui| {
                let mut rate = patch.params.lfo_rate as i32;
                if rotary_knob(ui, "RATE", &mut rate, 0, 127, 84, 36.0, false, |v| {
                    format!("{:.1}Hz", 0.03 * 2.0f32.powf(v as f32 / 12.0))
                }) {
                    patch.params.lfo_rate = rate as u8;
                    *need_repack = true;
                }
                let mut amp = patch.params.lfo_amp as i32;
                if rotary_knob(ui, "AMP", &mut amp, 0, 127, 0, 36.0, false, |v| {
                    v.to_string()
                }) {
                    patch.params.lfo_amp = amp as u8;
                    *need_repack = true;
                }
                let mut pd = patch.params.lfo_pitch_depth as i32;
                if rotary_knob(ui, "P.DEP", &mut pd, 0, 127, 8, 36.0, false, |v| {
                    v.to_string()
                }) {
                    patch.params.lfo_pitch_depth = pd as u8;
                    *need_repack = true;
                }
                let mut ad = patch.params.lfo_amp_depth as i32;
                if rotary_knob(ui, "A.DEP", &mut ad, 0, 127, 0, 36.0, false, |v| {
                    v.to_string()
                }) {
                    patch.params.lfo_amp_depth = ad as u8;
                    *need_repack = true;
                }
            });
        });

        // Col 3: FM MODULATOR PAIRING
        module_frame().show(&mut cols[3], |ui| {
            ui.set_min_height(176.0);
            section_title(ui, "FM MOD PAIR");
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Mod");
                let mut mp = patch.fm_pair.mod_patch as usize;
                egui::ComboBox::from_id_salt("fm_mod_cb")
                    .selected_text(format!("P{:02}", mp))
                    .width(90.0)
                    .show_ui(ui, |ui| {
                        for i in 0..PATCH_COUNT {
                            if ui
                                .selectable_value(&mut mp, i, format!("P{:02}", i))
                                .changed()
                            {
                                patch.fm_pair.mod_patch = mp as u8;
                                *need_repack = true;
                            }
                        }
                    });
            });
            let ratios: &[(&str, i16)] = &[
                ("×0.5", -3072),
                ("×1.0", 0),
                ("×2.0", 3072),
                ("×3.0", 4869),
                ("×4.0", 6144),
            ];
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                for &(lbl, ofs) in ratios {
                    if pill_btn(ui, patch.fm_pair.pitch_offset == ofs, lbl).clicked() {
                        patch.fm_pair.pitch_offset = ofs;
                        *need_repack = true;
                    }
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space((ui.available_width() - 52.0).max(0.0) * 0.5);
                let mut po = patch.fm_pair.pitch_offset as i32;
                if rotary_knob(ui, "OFFSET", &mut po, -6144, 6144, 0, 38.0, true, |v| {
                    format!("{:+.1}st", v as f32 / 256.0)
                }) {
                    patch.fm_pair.pitch_offset = po as i16;
                    *need_repack = true;
                }
            });
        });
    });

    ui.add_space(8.0);

    // Row 2: 5-STAGE EG x3 (Left) + MOD SLOTS x8 (Right)
    ui.columns(2, |cols| {
        module_frame().show(&mut cols[0], |ui| {
            ui.set_min_height(266.0);
            ui.horizontal(|ui| {
                section_title(ui, "5-STAGE EG");
                ui.add_space(6.0);
                for i in 0..3 {
                    if pill_btn(ui, ui_state.active_eg == i, &format!("EG {i}")).clicked() {
                        ui_state.active_eg = i;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let eg_i = ui_state.active_eg;
                    let mut ks = patch.params.eg_ks[eg_i];
                    egui::ComboBox::from_id_salt("eg_ks_cb")
                        .selected_text(format!("KS {ks}"))
                        .width(64.0)
                        .show_ui(ui, |ui| {
                            for k in 0..=3 {
                                if ui.selectable_value(&mut ks, k, format!("KS {k}")).changed() {
                                    patch.params.eg_ks[eg_i] = ks;
                                    *need_repack = true;
                                }
                            }
                        });
                });
            });
            ui.separator();

            let eg_i = ui_state.active_eg;
            draw_eg_curve(ui, &patch.params.eg_time[eg_i], &patch.params.eg_level[eg_i]);

            let gap = ((ui.available_width() - 42.0 - 5.0 * 48.0) / 4.0).clamp(12.0, 48.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.add_sized(
                    [34.0, 60.0],
                    egui::Label::new(
                        egui::RichText::new("TIME").size(9.5).monospace().color(MUTED_COL),
                    ),
                );
                for (k, lbl) in ["HOLD", "ATK", "DCY1", "DCY2", "REL"].iter().enumerate() {
                    let mut v = patch.params.eg_time[eg_i][k] as i32;
                    if rotary_knob(ui, lbl, &mut v, 0, 127, 24, 38.0, false, |x| x.to_string()) {
                        patch.params.eg_time[eg_i][k] = v as u8;
                        *need_repack = true;
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.add_sized(
                    [34.0, 60.0],
                    egui::Label::new(
                        egui::RichText::new("LVL").size(9.5).monospace().color(MUTED_COL),
                    ),
                );
                for (k, lbl) in ["INIT", "ATK L", "DCY1 L", "SUS L", "REL L"]
                    .iter()
                    .enumerate()
                {
                    let mut v = patch.params.eg_level[eg_i][k] as i32;
                    if rotary_knob(ui, lbl, &mut v, -128, 127, 0, 38.0, true, |x| {
                        x.to_string()
                    }) {
                        patch.params.eg_level[eg_i][k] = v as i8;
                        *need_repack = true;
                    }
                }
            });
        });

        module_frame().show(&mut cols[1], |ui| {
            ui.set_min_height(266.0);
            section_title(ui, "MOD SLOTS (×8)");
            ui.separator();
            let dests = [
                "None", "Volume", "Pitch", "Cutoff", "Reso", "Pan", "Send", "LFO Rate", "LFO Amp",
            ];
            egui::Grid::new("mod_slots_grid")
                .striped(true)
                .spacing([10.0, 4.0])
                .show(ui, |ui| {
                    bold_label(ui, "SLOT", 10.0, MUTED_COL);
                    bold_label(ui, "SOURCE", 10.0, MUTED_COL);
                    bold_label(ui, "TARGET", 10.0, MUTED_COL);
                    bold_label(ui, "DEPTH", 10.0, MUTED_COL);
                    ui.end_row();

                    for s in 0..8 {
                        ui.label(egui::RichText::new(format!("S{s}")).monospace().color(MUTED_COL));
                        let mut src = patch.params.slot_eg[s].min(3);
                        egui::ComboBox::from_id_salt(format!("slot_eg_{s}"))
                            .selected_text(if src < 3 {
                                format!("EG {src}")
                            } else {
                                "Off".to_string()
                            })
                            .width(68.0)
                            .show_ui(ui, |ui| {
                                for e in 0..=3 {
                                    let t = if e < 3 {
                                        format!("EG {e}")
                                    } else {
                                        "Off".to_string()
                                    };
                                    if ui.selectable_value(&mut src, e, t).changed() {
                                        patch.params.slot_eg[s] = src;
                                        *need_repack = true;
                                    }
                                }
                            });

                        let mut dst = (patch.params.slot_dest[s] as usize).min(dests.len() - 1);
                        egui::ComboBox::from_id_salt(format!("slot_dst_{s}"))
                            .selected_text(dests[dst])
                            .width(100.0)
                            .show_ui(ui, |ui| {
                                for (di, d) in dests.iter().enumerate() {
                                    if ui.selectable_value(&mut dst, di, *d).changed() {
                                        patch.params.slot_dest[s] = dst as u8;
                                        *need_repack = true;
                                    }
                                }
                            });

                        let mut depth = patch.params.slot_depth[s];
                        if ui
                            .add(egui::Slider::new(&mut depth, -128..=127).show_value(true))
                            .changed()
                        {
                            patch.params.slot_depth[s] = depth;
                            *need_repack = true;
                        }
                        ui.end_row();
                    }
                });
        });
    });
}

fn draw_eg_curve(ui: &mut egui::Ui, time: &[u8; 5], level: &[i8; 5]) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 90.0), Sense::hover());
    let p = ui.painter();
    p.rect(rect, CornerRadius::same(4), CARD_BG, Stroke::new(1.0_f32, BORDER_COL), StrokeKind::Outside);

    let y_of = |v: i8| -> f32 {
        let norm = (v as f32 + 128.0) / 255.0;
        rect.bottom() - 8.0 - norm * (rect.height() - 16.0)
    };
    let z = y_of(0);
    p.line_segment(
        [Pos2::new(rect.left(), z), Pos2::new(rect.right(), z)],
        Stroke::new(1.0_f32, BORDER_COL),
    );

    let tot = (time[0] as f32 + time[1] as f32 + time[2] as f32 + time[3] as f32 + 40.0 + time[4] as f32)
        .max(1.0);
    let w = rect.width() - 20.0;
    let mut x = rect.left() + 10.0;
    let mut pts = vec![Pos2::new(x, y_of(level[0]))];
    x += (time[0] as f32 / tot) * w;
    pts.push(Pos2::new(x, y_of(level[0])));
    x += (time[1] as f32 / tot) * w;
    pts.push(Pos2::new(x, y_of(level[1])));
    x += (time[2] as f32 / tot) * w;
    pts.push(Pos2::new(x, y_of(level[2])));
    x += (time[3] as f32 / tot) * w;
    pts.push(Pos2::new(x, y_of(level[3])));
    x += (40.0 / tot) * w;
    pts.push(Pos2::new(x, y_of(level[3])));
    x += (time[4] as f32 / tot) * w;
    pts.push(Pos2::new(x, y_of(level[4])));

    p.add(Shape::line(pts.clone(), Stroke::new(2.0_f32, ACCENT)));
    for pt in pts {
        p.circle_filled(pt, 3.0, ACCENT);
    }
}

fn draw_waveform_view(
    ui: &mut egui::Ui,
    st: &mut SharedState,
    ui_state: &mut UiState,
    need_repack: &mut bool,
) {
    let Some(patch) = st.bank.patches[ui_state.active_patch].as_mut() else {
        return;
    };

    // Top action bar for this standalone patch's sample
    module_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            if let Some(s) = &patch.sample {
                ui.strong(&s.name);
                ui.label(
                    egui::RichText::new(format!(
                        "{} Hz · {}-bit · {:.1} KB ({} smpl)",
                        s.source_rate,
                        if s.is_16bit { 16 } else { 8 },
                        s.pcm.len() as f32 / 1024.0,
                        s.sample_count()
                    ))
                    .monospace()
                    .color(MUTED_COL),
                );
            } else {
                ui.strong("(No Waveform)");
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let prev_lbl = if ui_state.previewing {
                    "■ Stop"
                } else {
                    "▶ Preview"
                };
                if ui.button(prev_lbl).clicked() {
                    ui_state.previewing = !ui_state.previewing;
                    st.preview_cmd = Some((ui_state.active_patch as u8, ui_state.previewing));
                }
                if ui.button("Export WAV").clicked() {
                    if let Some(s) = &patch.sample {
                        match wav::export_wav_bytes(s) {
                            Ok(bytes) => {
                                ui_state.pending_file_req = Some(FileRequest::ExportWav {
                                    filename: format!("{}.wav", s.name),
                                    bytes,
                                });
                            }
                            Err(e) => ui_state.status = e,
                        }
                    }
                }
                if ui.button("Import WAV").clicked() {
                    ui_state.pending_file_req = Some(FileRequest::ImportWav {
                        slot: ui_state.active_patch,
                    });
                }
                ui.menu_button("Built-in", |ui| {
                    for (name, gen_fn) in crate::presets::builtin_waveforms() {
                        if ui.button(name).clicked() {
                            let smpl = gen_fn();
                            ui_state.status = format!(
                                "Loaded built-in '{}' ({:.1} KB)",
                                smpl.name,
                                smpl.pcm.len() as f32 / 1024.0
                            );
                            patch.sample = Some(smpl);
                            patch.use_noise = false;
                            *need_repack = true;
                            ui.close_menu();
                        }
                    }
                });
            });
        });
    });

    ui.add_space(8.0);

    let Some(sample) = patch.sample.as_mut() else {
        if ui.button("Create Built-in Sine 1024").clicked() {
            patch.sample = Some(StandaloneSample::builtin_sine_1024());
            *need_repack = true;
        }
        return;
    };

    // Waveform display canvas
    module_frame().show(ui, |ui| {
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 190.0), Sense::hover());
        let p = ui.painter();
        p.rect(
            rect,
            CornerRadius::same(4),
            CARD_BG,
            Stroke::new(1.0_f32, BORDER_COL),
            StrokeKind::Outside,
        );

        let data = wav::decode_f32(sample);
        let len = data.len().max(1) as f32;
        let x_of = |idx: u32| rect.left() + (idx as f32 / len).clamp(0.0, 1.0) * rect.width();

        // Loop shade
        if sample.loop_enabled && sample.loop_end > sample.loop_start {
            let lr = Rect::from_min_max(
                Pos2::new(x_of(sample.loop_start), rect.top()),
                Pos2::new(x_of(sample.loop_end), rect.bottom()),
            );
            p.rect_filled(lr, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(79, 143, 247, 36));
        }

        // Waveform polyline
        let cols = (rect.width() as usize).max(1);
        let mid = rect.center().y;
        let amp = rect.height() * 0.44;
        let mut pts = Vec::with_capacity(cols);
        for c in 0..cols {
            let idx = (c * data.len()) / cols;
            let v = data.get(idx).copied().unwrap_or(0.0);
            pts.push(Pos2::new(rect.left() + c as f32, mid - v * amp));
        }
        p.add(Shape::line(pts, Stroke::new(1.2_f32, Color32::from_rgb(220, 226, 238))));

        // Markers (staggered Y and right-aligned near right edge to prevent overlap/clipping)
        for (row, (pos, col, lbl)) in [
            (sample.start, SERIES_COLORS[1], "START"),
            (sample.loop_start, SERIES_COLORS[0], "LOOP_S"),
            (sample.loop_end, SERIES_COLORS[3], "LOOP_E"),
        ]
        .into_iter()
        .enumerate()
        {
            let x = x_of(pos);
            p.line_segment(
                [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
                Stroke::new(1.8_f32, col),
            );
            let near_right = x > rect.right() - 56.0;
            let (tx, align) = if near_right {
                (x - 3.0, Align2::RIGHT_TOP)
            } else {
                (x + 3.0, Align2::LEFT_TOP)
            };
            p.text(
                Pos2::new(tx, rect.top() + 4.0 + row as f32 * 13.0),
                align,
                lbl,
                FontId::monospace(10.0),
                col,
            );
        }
    });

    ui.add_space(8.0);

    // Bottom controls: Loop & Tuning (Left) | Process & Format (Right)
    let max_smpl = sample.sample_count().max(1) as i32;
    ui.columns(2, |cols| {
        module_frame().show(&mut cols[0], |ui| {
            ui.set_min_height(152.0);
            ui.horizontal(|ui| {
                section_title(ui, "LOOP & TUNING");
                ui.add_space(8.0);
                if ui.checkbox(&mut sample.loop_enabled, "Loop").changed()
                    | ui.checkbox(&mut sample.ping_pong, "Ping-Pong").changed()
                {
                    *need_repack = true;
                }
            });
            ui.separator();
            let gap = ((ui.available_width() - 5.0 * 50.0) / 4.0).clamp(10.0, 56.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let mut s = sample.start as i32;
                if rotary_knob(ui, "START", &mut s, 0, max_smpl - 1, 0, 40.0, false, |v| {
                    v.to_string()
                }) {
                    sample.start = s as u32;
                    *need_repack = true;
                }
                let mut ls = sample.loop_start as i32;
                if rotary_knob(ui, "LOOP S", &mut ls, 0, max_smpl - 1, 0, 40.0, false, |v| {
                    v.to_string()
                }) {
                    sample.loop_start = ls as u32;
                    *need_repack = true;
                }
                let mut le = sample.loop_end as i32;
                if rotary_knob(
                    ui,
                    "LOOP E",
                    &mut le,
                    1,
                    max_smpl,
                    max_smpl,
                    40.0,
                    false,
                    |v| v.to_string(),
                ) {
                    sample.loop_end = le as u32;
                    *need_repack = true;
                }
                let mut root = sample.root_note as i32;
                if rotary_knob(ui, "ROOT", &mut root, 0, 127, 69, 40.0, false, |v| {
                    format!("N{v}")
                }) {
                    sample.root_note = root as u8;
                    *need_repack = true;
                }
                let mut fine = sample.fine_cents as i32;
                if rotary_knob(ui, "FINE", &mut fine, -100, 100, 0, 40.0, true, |v| {
                    format!("{v:+}c")
                }) {
                    sample.fine_cents = fine as i16;
                    *need_repack = true;
                }
            });
            ui.label(
                egui::RichText::new(format!("RATE (A4): {} Hz", sample.computed_rate()))
                    .monospace()
                    .color(ACCENT),
            );
        });

        module_frame().show(&mut cols[1], |ui| {
            ui.set_min_height(152.0);
            section_title(ui, "PROCESS / FORMAT");
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Resample");
                for sr in [48_000u32, 32_000, 24_000, 16_000, 12_000] {
                    if pill_btn(ui, sample.source_rate == sr, &format!("{}k", sr / 1000)).clicked() {
                        wav::resample(sample, sr);
                        ui_state.status = format!("Resampled to {sr} Hz");
                        *need_repack = true;
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label("Depth");
                if pill_btn(ui, sample.is_16bit, "16-bit").clicked() && !sample.is_16bit {
                    wav::convert_bit_depth(sample, true);
                    *need_repack = true;
                }
                if pill_btn(ui, !sample.is_16bit, "8-bit").clicked() && sample.is_16bit {
                    wav::convert_bit_depth(sample, false);
                    *need_repack = true;
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Trim").clicked() {
                    wav::trim_to_markers(sample);
                    ui_state.status = "Trimmed waveform to START..LOOP_END".to_string();
                    *need_repack = true;
                }
                if ui.button("Normalize").clicked() {
                    wav::normalize(sample);
                    ui_state.status = "Normalized peak amplitude".to_string();
                    *need_repack = true;
                }
                if ui.button("DC Remove").clicked() {
                    wav::remove_dc(sample);
                    ui_state.status = "Removed DC offset".to_string();
                    *need_repack = true;
                }
                if ui.button("0-Cross Snap").clicked() {
                    wav::snap_loops_to_zero_crossing(sample);
                    ui_state.status = "Snapped loop points to zero-crossings".to_string();
                    *need_repack = true;
                }
            });
        });
    });
}

fn draw_patch_set_view(
    ui: &mut egui::Ui,
    st: &mut SharedState,
    ui_state: &mut UiState,
    need_repack: &mut bool,
    _need_routing: &mut bool,
) {
    // Top 256KB SRAM layout bar + Set Save/Load/Export ROM
    module_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            section_title(ui, "PACKED CHIP MEMORY (256 KB PCM)");
            ui.label(
                egui::RichText::new(format!(
                    "PCM {:.1}/256.0 KB · Samples {}/255 · Patches {}/64",
                    st.packed.used_pcm_bytes as f32 / 1024.0,
                    st.packed.used_samples,
                    st.packed.used_patches
                ))
                .monospace()
                .color(MUTED_COL),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Export ROM Bin").clicked() {
                    ui_state.pending_file_req = Some(FileRequest::ExportChipRom {
                        pcm: st.packed.pcm.clone(),
                        samples: st.packed.sample_table.clone(),
                        patches: st.packed.patch_table.clone(),
                    });
                }
                if ui.button("Save Set").clicked() {
                    match serde_json::to_string_pretty(&st.bank) {
                        Ok(json) => {
                            ui_state.pending_file_req = Some(FileRequest::SaveBank {
                                filename: "bank.tscbank".to_string(),
                                json,
                            });
                        }
                        Err(e) => ui_state.status = format!("Save failed: {e}"),
                    }
                }
                if ui.button("Load Set").clicked() {
                    ui_state.pending_file_req = Some(FileRequest::LoadBank);
                }
            });
        });

        // Visual 256 KB bar
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 18.0), Sense::hover());
        let p = ui.painter();
        p.rect(
            rect,
            CornerRadius::same(3),
            CARD_BG,
            Stroke::new(1.0_f32, BORDER_COL),
            StrokeKind::Outside,
        );
        for (i, s) in st.packed.samples.iter().enumerate() {
            let x0 = rect.left() + (s.sram_offset as f32 / PCM_SIZE as f32) * rect.width();
            let max_w = (rect.right() - x0).max(0.0);
            let w = ((s.byte_len as f32 / PCM_SIZE as f32) * rect.width())
                .max(2.0)
                .min(max_w);
            let sr = Rect::from_min_size(Pos2::new(x0, rect.top()), Vec2::new(w, rect.height()));
            p.rect_filled(sr, CornerRadius::ZERO, SERIES_COLORS[i % SERIES_COLORS.len()]);
        }
    });

    ui.add_space(8.0);

    ui.columns(2, |cols| {
        // Left: 64 Patch Slots
        module_frame().show(&mut cols[0], |ui| {
            ui.horizontal(|ui| {
                section_title(ui, "PATCH SLOTS (00–63)");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Clear").clicked() {
                        st.bank.patches[ui_state.bank_selected_slot] = None;
                        *need_repack = true;
                    }
                    if ui.button("Edit").clicked() {
                        ui_state.active_patch = ui_state.bank_selected_slot;
                        ui_state.tab = ViewTab::Patch;
                    }
                });
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("patch_slots_scroll")
                .max_height(355.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                for i in 0..PATCH_COUNT {
                    let selected = ui_state.bank_selected_slot == i;
                    let text = match &st.bank.patches[i] {
                        Some(p) => {
                            let s_tag = match st.packed.patch_to_sample[i] {
                                Some(255) => "NOISE".to_string(),
                                Some(id) => format!("S{id:03}"),
                                None => "—".to_string(),
                            };
                            format!("{i:02}: {:<18} [{s_tag}]", p.name)
                        }
                        None => format!("{i:02}: —"),
                    };
                    if ui
                        .selectable_label(selected, egui::RichText::new(text).monospace())
                        .clicked()
                    {
                        ui_state.bank_selected_slot = i;
                    }
                }
            });
        });

        // Right: Auto-Packed Sample Table (000..=254)
        module_frame().show(&mut cols[1], |ui| {
            section_title(ui, "PACKED SAMPLE TABLE (000–254)");
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("sample_table_scroll")
                .max_height(355.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                for s in &st.packed.samples {
                    let refs: Vec<String> = s.ref_patches.iter().map(|r| format!("P{r:02}")).collect();
                    ui.label(
                        egui::RichText::new(format!(
                            "S{:03} ${:05X}  {:>5.1}KB  {}b  {:<14} {}",
                            s.id,
                            s.sram_offset,
                            s.byte_len as f32 / 1024.0,
                            if s.is_16bit { 16 } else { 8 },
                            s.name,
                            refs.join(",")
                        ))
                        .monospace(),
                    );
                }
            });
        });
    });
}

fn draw_routing_view(ui: &mut egui::Ui, st: &mut SharedState, need_routing: &mut bool) {
    let (ranges, used) = st.bank.compute_voice_ranges();
    let active_mask = st.voice_active_mask.load(Ordering::Relaxed);

    // 16-Voice Hardware Strip
    module_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            section_title(ui, "HARDWARE VOICES (V0–V15)");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(format!("BGM {used}/16 · SFX {}", 16 - used)).monospace(),
                );
            });
        });
        ui.add_space(4.0);

        let mut owner: [Option<(usize, &'static str)>; 16] = [None; 16];
        for (ch, r) in ranges.iter().enumerate() {
            if let Some((start, count)) = r {
                let fm = st.bank.midi_channels[ch].fm_2op;
                for k in 0..*count {
                    let role = if fm {
                        if k % 2 == 0 { "M→" } else { "C" }
                    } else {
                        "PCM"
                    };
                    owner[*start + k] = Some((ch, role));
                }
            }
        }

        ui.columns(16, |cols| {
            for (v, col) in cols.iter_mut().enumerate() {
                let is_active = (active_mask & (1u16 << v)) != 0;
                let border = match owner[v] {
                    Some((ch, _)) => SERIES_COLORS[ch % SERIES_COLORS.len()],
                    None => BORDER_COL,
                };
                egui::Frame::NONE
                    .fill(if is_active { ACCENT } else { CARD_BG })
                    .stroke(Stroke::new(1.5_f32, border))
                    .corner_radius(CornerRadius::same(3))
                    .inner_margin(3.0)
                    .show(col, |ui| {
                        ui.vertical_centered(|ui| {
                            let fg = if is_active {
                                Color32::WHITE
                            } else {
                                Color32::from_rgb(228, 232, 240)
                            };
                            let sub_fg = if is_active {
                                Color32::from_rgb(235, 242, 255)
                            } else {
                                MUTED_COL
                            };
                            ui.label(
                                egui::RichText::new(format!("V{v}"))
                                    .size(10.0)
                                    .monospace()
                                    .color(fg),
                            );
                            let sub = match owner[v] {
                                Some((ch, role)) => format!("{} {}", ch + 1, role),
                                None => "SFX".to_string(),
                            };
                            ui.label(
                                egui::RichText::new(sub)
                                    .size(8.5)
                                    .monospace()
                                    .color(sub_fg),
                            );
                        });
                    });
            }
        });
    });

    ui.add_space(8.0);

    // 16 MIDI channels in 2 side-by-side columns (Ch 1-8 | Ch 9-16)
    ui.columns(2, |cols| {
        for (half, col) in cols.iter_mut().enumerate() {
            module_frame().show(col, |ui| {
                ui.set_min_width(ui.available_width());
                egui::Grid::new(format!("midi_grid_{half}"))
                    .striped(true)
                    .spacing([18.0, 6.0])
                    .show(ui, |ui| {
                        bold_label(ui, "CH", 10.5, MUTED_COL);
                        bold_label(ui, "ON", 10.5, MUTED_COL);
                        bold_label(ui, "MODE", 10.5, MUTED_COL);
                        bold_label(ui, "POLY", 10.5, MUTED_COL);
                        bold_label(ui, "VOICES", 10.5, MUTED_COL);
                        bold_label(ui, "PROG", 10.5, MUTED_COL);
                        ui.end_row();

                        for (ch, range) in ranges
                            .iter()
                            .enumerate()
                            .skip(half * 8)
                            .take(8)
                        {
                            let cfg = &mut st.bank.midi_channels[ch];
                            ui.label(egui::RichText::new(format!("{:02}", ch + 1)).monospace());
                            if ui.checkbox(&mut cfg.enabled, "").changed() {
                                *need_routing = true;
                            }
                            let mode_lbl = if cfg.fm_2op { "FM 2-op" } else { "Normal" };
                            if ui.button(mode_lbl).clicked() {
                                cfg.fm_2op = !cfg.fm_2op;
                                *need_routing = true;
                            }
                            let mut poly = cfg.polyphony;
                            if ui
                                .add(egui::DragValue::new(&mut poly).range(1..=16))
                                .changed()
                            {
                                cfg.polyphony = poly;
                                *need_routing = true;
                            }
                            let range_str = match range {
                                Some((s, 1)) => format!("V{s}"),
                                Some((s, c)) => format!("V{s}-{}", s + c - 1),
                                None if cfg.enabled => "OVER".to_string(),
                                None => "—".to_string(),
                            };
                            ui.label(egui::RichText::new(range_str).monospace());

                            let mut prog = cfg.program;
                            if ui
                                .add(egui::DragValue::new(&mut prog).range(0..=63))
                                .changed()
                            {
                                cfg.program = prog;
                                *need_routing = true;
                            }
                            ui.end_row();
                        }
                    });
            });
        }
    });
}
