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
    pub audition_pool_idx: Option<usize>,
    pub voice_active_mask: Arc<AtomicU16>,
}

impl SharedState {
    pub fn new() -> Self {
        let bank = PatchSet::default_bank();
        let packed = bank.pack_with_audition(Some(0));
        Self {
            bank,
            packed,
            bank_dirty: true,
            routing_dirty: true,
            preview_cmd: None,
            audition_pool_idx: Some(0),
            voice_active_mask: Arc::new(AtomicU16::new(0)),
        }
    }

    pub fn repack(&mut self) {
        self.packed = self.bank.pack_with_audition(self.audition_pool_idx);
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
                    st.bank.ensure_pool_initialized();
                    ui_state.status = format!("Loaded patch '{}'", patch.name);
                    if ui_state.tab == ViewTab::PatchSet && slot < PATCH_COUNT {
                        let pi = st.bank.add_to_pool(patch);
                        st.bank.assign_pool_to_slot(slot, pi);
                        st.repack();
                    } else if slot < st.bank.pool.len() {
                        st.bank.pool[slot] = patch;
                        st.bank.sync_pool_to_slots(slot);
                        st.bank.apply_patch_reverb(slot);
                        st.repack();
                    } else {
                        let pi = st.bank.add_to_pool(patch);
                        ui_state.active_patch = pi;
                        st.audition_pool_idx = Some(pi);
                        st.bank.apply_patch_reverb(pi);
                        st.repack();
                    }
                }
                Err(e) => ui_state.status = format!("Load failed: {e}"),
            }
        }
        FileResult::WavImported { slot, name, bytes } => match wav::import_wav_bytes(&name, &bytes) {
            Ok(smpl) => {
                st.bank.ensure_pool_initialized();
                ui_state.status = format!(
                    "Imported {} ({:.1} KB)",
                    smpl.name,
                    smpl.pcm.len() as f32 / 1024.0
                );
                if let Some(patch) = st.bank.pool.get_mut(slot) {
                    if ui_state.editing_modulator {
                        if let Some(m) = patch.fm_mod.as_mut() {
                            m.sample = Some(smpl);
                            m.builtin_sample = None;
                            m.use_noise = false;
                        }
                    } else {
                        patch.sample = Some(smpl);
                        patch.builtin_sample = None;
                        patch.use_noise = false;
                    }
                    st.bank.sync_pool_to_slots(slot);
                    st.repack();
                }
            }
            Err(e) => ui_state.status = e,
        },
        FileResult::BankLoaded { name, json } => match serde_json::from_str::<PatchSet>(&json) {
            Ok(mut bank) => {
                bank.ensure_pool_initialized();
                st.bank = bank;
                if ui_state.active_patch >= st.bank.pool.len() {
                    ui_state.active_patch = 0;
                }
                st.audition_pool_idx = Some(ui_state.active_patch);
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
    pub editing_modulator: bool,
    pub active_eg: usize,
    pub bank_selected_slot: usize,
    pub status: String,
    pub previewing: bool,
    pub pending_file_req: Option<FileRequest>,
    pub wave_zoom: f32,
    pub wave_pan: f32,
    pub wave_drag: Option<u8>,
    logo_tex: Option<egui::TextureHandle>,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            tab: ViewTab::Patch,
            active_patch: 0,
            editing_modulator: false,
            active_eg: 0,
            bank_selected_slot: 0,
            status: "Ready".to_string(),
            previewing: false,
            pending_file_req: None,
            wave_zoom: 1.0,
            wave_pan: 0.0,
            wave_drag: None,
            logo_tex: None,
        }
    }
}

const LOGO_PNG_BYTES: &[u8] = include_bytes!("../../../assets/tsc16-logo-ui.png");

fn load_logo_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(LOGO_PNG_BYTES));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let buf_size = reader.output_buffer_size()?;
    let mut buf = vec![0u8; buf_size];
    let info = reader.next_frame(&mut buf).ok()?;
    let bytes = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for rgb in bytes.chunks_exact(3) {
                out.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
            }
            out
        }
        _ => return None,
    };
    let img = egui::ColorImage::from_rgba_unmultiplied(
        [info.width as usize, info.height as usize],
        &rgba,
    );
    Some(ctx.load_texture("tsc16_logo", img, egui::TextureOptions::LINEAR))
}

const ACCENT: Color32 = Color32::from_rgb(79, 143, 247);
const BG_DARK: Color32 = Color32::from_rgb(22, 24, 29);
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
    let enabled = ui.is_enabled();
    let mut changed = false;
    let col_w = (size + 10.0).max(44.0);
    let col_h = size + 28.0;
    ui.allocate_ui_with_layout(
        Vec2::new(col_w, col_h),
        egui::Layout::top_down(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let lbl_col = if enabled {
                MUTED_COL
            } else {
                Color32::from_rgb(92, 98, 110)
            };
            ui.label(egui::RichText::new(label).size(9.5).color(lbl_col));

            let sense = if enabled {
                Sense::click_and_drag()
            } else {
                Sense::hover()
            };
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), sense);
            if enabled && resp.dragged() {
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
            if enabled && resp.double_clicked() && *value != default_val {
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
                let arc_col = if enabled { ACCENT } else { BORDER_COL };
                painter.add(Shape::line(pts, Stroke::new(2.0_f32, arc_col)));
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
            let needle_col = if enabled { Color32::WHITE } else { MUTED_COL };
            painter.line_segment([p1, p2], Stroke::new(1.8_f32, needle_col));

            let val_rt = egui::RichText::new(fmt(*value)).size(9.5).monospace();
            ui.label(if enabled {
                val_rt
            } else {
                val_rt.color(Color32::from_rgb(92, 98, 110))
            });
        },
    );
    changed
}

/// Horizontal inline tick-marked rotary knob: `[label] [dial] [value]` on a single row,
/// with label and numeric readout cleanly bottom-aligned to the dial.
#[allow(clippy::too_many_arguments)]
fn inline_rotary_knob(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut i32,
    min: i32,
    max: i32,
    default_val: i32,
    size: f32,
    bipolar: bool,
    val_w: f32,
    fmt: impl Fn(i32) -> String,
) -> bool {
    let enabled = ui.is_enabled();
    let mut changed = false;
    let dim_col = Color32::from_rgb(92, 98, 110);
    let lbl_galley = ui.painter().layout_no_wrap(
        label.to_string(),
        FontId::proportional(10.0),
        if enabled { MUTED_COL } else { dim_col },
    );
    let lbl_w = lbl_galley.size().x;
    let gap = 5.0_f32;
    let total_w = lbl_w + gap + size + gap + val_w;
    let (row_rect, _) = ui.allocate_exact_size(Vec2::new(total_w, size), Sense::hover());

    let dial_rect = Rect::from_min_size(
        Pos2::new(row_rect.left() + lbl_w + gap, row_rect.top()),
        Vec2::splat(size),
    );
    let sense = if enabled {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let resp = ui.interact(dial_rect, ui.id().with(label), sense);
    if enabled && resp.dragged() {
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
    if enabled && resp.double_clicked() && *value != default_val {
        *value = default_val;
        changed = true;
    }

    let painter = ui.painter();
    let baseline_y = row_rect.bottom() - 4.0;
    // Left label (bottom-aligned)
    painter.galley(
        Pos2::new(row_rect.left(), baseline_y - lbl_galley.size().y),
        lbl_galley,
        if enabled { MUTED_COL } else { dim_col },
    );

    // Center tick-marked dial
    let center = dial_rect.center();
    let r = size * 0.34;
    let tick_r1 = size * 0.43;
    let tick_r2 = size * 0.49;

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

    painter.circle(center, r, CARD_BG, Stroke::new(1.3_f32, BORDER_COL));

    let norm = ((*value - min) as f32 / (max - min).max(1) as f32).clamp(0.0, 1.0);
    let end_deg = -135.0 + norm * 270.0;
    let start_deg = if bipolar { 0.0 } else { -135.0 };
    if (end_deg - start_deg).abs() > 1.0 {
        let steps = 20;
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
        painter.add(Shape::line(
            pts,
            Stroke::new(2.0_f32, if enabled { ACCENT } else { BORDER_COL }),
        ));
    }

    let rad = (end_deg - 90.0).to_radians();
    painter.line_segment(
        [
            Pos2::new(
                center.x + r * 0.25 * rad.cos(),
                center.y + r * 0.25 * rad.sin(),
            ),
            Pos2::new(
                center.x + r * 0.86 * rad.cos(),
                center.y + r * 0.86 * rad.sin(),
            ),
        ],
        Stroke::new(1.8_f32, if enabled { Color32::WHITE } else { MUTED_COL }),
    );

    // Right value readout (bottom-aligned on the exact same baseline as the label)
    let val_col = if enabled {
        Color32::from_rgb(228, 232, 240)
    } else {
        dim_col
    };
    painter.text(
        Pos2::new(dial_rect.right() + gap, baseline_y),
        Align2::LEFT_BOTTOM,
        fmt(*value),
        FontId::monospace(10.0),
        val_col,
    );
    changed
}

/// Compact single-line rotary dial + value readout (22 px tall) for dense lists and toolbars.
fn mini_knob(
    ui: &mut egui::Ui,
    value: &mut i32,
    min: i32,
    max: i32,
    default_val: i32,
    bipolar: bool,
) -> bool {
    mini_knob_fmt(ui, value, min, max, default_val, bipolar, 48.0, |v| {
        format!("{v:+}")
    })
}

fn mini_knob_fmt(
    ui: &mut egui::Ui,
    value: &mut i32,
    min: i32,
    max: i32,
    default_val: i32,
    bipolar: bool,
    total_w: f32,
    fmt: impl Fn(i32) -> String,
) -> bool {
    let enabled = ui.is_enabled();
    let mut changed = false;
    let dial_size = 18.0_f32;
    let sense = if enabled {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(total_w, 22.0), sense);
    if enabled && resp.dragged() {
        let dy = -resp.drag_delta().y;
        let span = (max - min).max(1) as f32;
        let delta = (dy / 100.0 * span).round() as i32;
        if delta != 0 {
            let next = (*value + delta).clamp(min, max);
            if next != *value {
                *value = next;
                changed = true;
            }
        }
    }
    if enabled && resp.double_clicked() && *value != default_val {
        *value = default_val;
        changed = true;
    }

    let p = ui.painter();
    let center = Pos2::new(rect.left() + dial_size * 0.5, rect.center().y);
    let r = dial_size * 0.42;
    let border = if enabled && (resp.hovered() || resp.dragged()) {
        ACCENT
    } else {
        BORDER_COL
    };
    p.circle(center, r, CARD_BG, Stroke::new(1.2_f32, border));

    let norm = ((*value - min) as f32 / (max - min).max(1) as f32).clamp(0.0, 1.0);
    let end_deg = -135.0 + norm * 270.0;
    let start_deg = if bipolar { 0.0 } else { -135.0 };
    if (end_deg - start_deg).abs() > 1.0 {
        let steps = 12;
        let mut pts = Vec::with_capacity(steps + 1);
        for s in 0..=steps {
            let t = s as f32 / steps as f32;
            let deg = start_deg + (end_deg - start_deg) * t;
            let rad = (deg - 90.0).to_radians();
            pts.push(Pos2::new(
                center.x + (r + 1.4) * rad.cos(),
                center.y + (r + 1.4) * rad.sin(),
            ));
        }
        let arc_col = if enabled { ACCENT } else { BORDER_COL };
        p.add(Shape::line(pts, Stroke::new(1.8_f32, arc_col)));
    }
    let rad = (end_deg - 90.0).to_radians();
    let needle_col = if enabled { Color32::WHITE } else { MUTED_COL };
    p.line_segment(
        [
            Pos2::new(
                center.x + r * 0.2 * rad.cos(),
                center.y + r * 0.2 * rad.sin(),
            ),
            Pos2::new(
                center.x + r * 0.85 * rad.cos(),
                center.y + r * 0.85 * rad.sin(),
            ),
        ],
        Stroke::new(1.6_f32, needle_col),
    );

    let val_col = if !enabled {
        Color32::from_rgb(92, 98, 110)
    } else if *value == 0 {
        MUTED_COL
    } else {
        Color32::from_rgb(232, 236, 244)
    };
    p.text(
        Pos2::new(rect.right(), rect.center().y),
        Align2::RIGHT_CENTER,
        fmt(*value),
        FontId::monospace(10.0),
        val_col,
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

/// Sleek compact downward dropdown triangle shared by every ComboBox and menu button in the UI.
fn paint_sleek_arrow(
    ui: &egui::Ui,
    rect: Rect,
    visuals: &egui::style::WidgetVisuals,
    _is_open: bool,
    _above_or_below: egui::AboveOrBelow,
) {
    let c = rect.center();
    let hw = 3.0_f32;
    let hh = 1.8_f32;
    let pts = vec![
        Pos2::new(c.x - hw, c.y - hh),
        Pos2::new(c.x + hw, c.y - hh),
        Pos2::new(c.x, c.y + hh),
    ];
    ui.painter()
        .add(Shape::convex_polygon(pts, visuals.fg_stroke.color, Stroke::NONE));
}

fn synth_combo(id: impl std::hash::Hash) -> egui::ComboBox {
    egui::ComboBox::from_id_salt(id).icon(paint_sleek_arrow)
}

/// Menu button with the exact same sleek dropdown triangle as `synth_combo`.
fn dropdown_menu(ui: &mut egui::Ui, label: &str, add_contents: impl FnOnce(&mut egui::Ui)) {
    let resp = ui.menu_button(format!("{label}    "), add_contents);
    let r = resp.response.rect;
    let icon_rect = Rect::from_center_size(Pos2::new(r.right() - 8.5, r.center().y), Vec2::splat(10.0));
    let visuals = ui.style().interact(&resp.response);
    paint_sleek_arrow(ui, icon_rect, visuals, false, egui::AboveOrBelow::Below);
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

/// Compact connected sub-tab for switching sub-panes (e.g. EG 0/1/2, CARRIER/MODULATOR).
fn sub_tab(ui: &mut egui::Ui, selected: bool, title: &str) -> egui::Response {
    sub_tab_styled(ui, selected, title, CARD_BG, 22.0)
}

fn sub_tab_styled(
    ui: &mut egui::Ui,
    selected: bool,
    title: &str,
    active_bg: Color32,
    tab_h: f32,
) -> egui::Response {
    let enabled = ui.is_enabled();
    let text_col = if !enabled {
        Color32::from_rgb(92, 98, 110)
    } else if selected {
        Color32::WHITE
    } else {
        MUTED_COL
    };
    let galley = ui
        .painter()
        .layout_no_wrap(title.to_string(), FontId::proportional(10.5), text_col);
    let tab_w = (galley.size().x + 14.0).max(28.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(tab_w, tab_h), sense);
    let p = ui.painter();
    let radius = CornerRadius {
        nw: 4,
        ne: 4,
        sw: 0,
        se: 0,
    };
    if selected && enabled {
        p.rect_filled(rect, radius, active_bg);
        p.line_segment(
            [Pos2::new(rect.left(), rect.top() + 2.0), rect.left_bottom()],
            Stroke::new(1.0_f32, BORDER_COL),
        );
        p.line_segment(
            [Pos2::new(rect.right(), rect.top() + 2.0), rect.right_bottom()],
            Stroke::new(1.0_f32, BORDER_COL),
        );
        p.rect_filled(
            Rect::from_min_size(rect.min, Vec2::new(rect.width(), 2.0)),
            CornerRadius {
                nw: 3,
                ne: 3,
                sw: 0,
                se: 0,
            },
            ACCENT,
        );
    } else if enabled && resp.hovered() {
        p.rect_filled(rect, radius, Color32::from_rgb(44, 49, 58));
    }
    let draw_col = if !enabled {
        Color32::from_rgb(92, 98, 110)
    } else if selected || resp.hovered() {
        Color32::WHITE
    } else {
        MUTED_COL
    };
    let text_pos = Pos2::new(
        rect.center().x - galley.size().x * 0.5,
        rect.center().y - galley.size().y * 0.5 + 1.0,
    );
    p.galley(text_pos, galley.clone(), draw_col);
    if selected && enabled {
        p.galley(text_pos + Vec2::new(0.6, 0.0), galley, draw_col);
    }
    resp
}

/// True workspace pane tab: flush to the bottom edge of the header strip,
/// with a top accent indicator and seamless surface connection when active.
fn pane_tab(ui: &mut egui::Ui, selected: bool, title: &str) -> egui::Response {
    let text_col = if selected {
        Color32::WHITE
    } else {
        MUTED_COL
    };
    let galley = ui
        .painter()
        .layout_no_wrap(title.to_string(), FontId::proportional(11.5), text_col);
    let tab_w = (galley.size().x + 28.0).max(88.0);
    let tab_h = 30.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(tab_w, tab_h), Sense::click());
    let p = ui.painter();

    let radius = CornerRadius {
        nw: 5,
        ne: 5,
        sw: 0,
        se: 0,
    };
    if selected {
        p.rect_filled(rect, radius, PANEL_BG);
        // Side + top border (open at bottom to merge into toolbar below)
        p.line_segment(
            [Pos2::new(rect.left(), rect.top() + 2.0), rect.left_bottom()],
            Stroke::new(1.0_f32, BORDER_COL),
        );
        p.line_segment(
            [Pos2::new(rect.right(), rect.top() + 2.0), rect.right_bottom()],
            Stroke::new(1.0_f32, BORDER_COL),
        );
        // Top accent bar
        p.rect_filled(
            Rect::from_min_size(rect.min, Vec2::new(rect.width(), 2.5)),
            CornerRadius {
                nw: 4,
                ne: 4,
                sw: 0,
                se: 0,
            },
            ACCENT,
        );
    } else if resp.hovered() {
        p.rect_filled(rect, radius, Color32::from_rgb(32, 36, 44));
    }

    let text_pos = Pos2::new(
        rect.center().x - galley.size().x * 0.5,
        rect.center().y - galley.size().y * 0.5 + 1.0,
    );
    let draw_col = if selected || resp.hovered() {
        Color32::WHITE
    } else {
        MUTED_COL
    };
    p.galley(text_pos, galley.clone(), draw_col);
    if selected {
        p.galley(text_pos + Vec2::new(0.7, 0.0), galley, draw_col);
    }
    resp
}

pub fn draw_gui(ctx: &egui::Context, shared: &Arc<Mutex<SharedState>>, ui_state: &mut UiState) {
    draw_gui_with_host_slots(ctx, shared, ui_state, |_| {}, |_| {});
}

pub fn draw_gui_with_host_slots(
    ctx: &egui::Context,
    shared: &Arc<Mutex<SharedState>>,
    ui_state: &mut UiState,
    top_right: impl FnOnce(&mut egui::Ui),
    bottom_left: impl FnOnce(&mut egui::Ui),
) {
    apply_theme(ctx);
    let Ok(mut st) = shared.lock() else {
        return;
    };

    let mut need_repack = false;
    let mut need_routing = false;

    st.bank.ensure_pool_initialized();
    if ui_state.active_patch >= st.bank.pool.len() {
        ui_state.active_patch = st.bank.pool.len().saturating_sub(1);
    }

    // ---- GLOBAL HEADER: BRAND + 4 WORKSPACE PANE TABS (CLEAN SINGLE STRIP) ----
    egui::TopBottomPanel::top("nav_bar")
        .exact_height(38.0)
        .frame(
            egui::Frame::NONE
                .fill(Color32::from_rgb(19, 21, 26))
                .inner_margin(egui::Margin {
                    left: 12,
                    right: 12,
                    top: 6,
                    bottom: 0,
                }),
        )
        .show(ctx, |ui| {
            let panel_rect = ui.max_rect();
            ui.painter().line_segment(
                [
                    Pos2::new(panel_rect.left() - 12.0, panel_rect.bottom()),
                    Pos2::new(panel_rect.right() + 12.0, panel_rect.bottom()),
                ],
                Stroke::new(1.0_f32, BORDER_COL),
            );

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if ui_state.logo_tex.is_none() {
                    ui_state.logo_tex = load_logo_texture(ctx);
                }
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if let Some(tex) = &ui_state.logo_tex {
                        ui.add(
                            egui::Image::new((tex.id(), Vec2::new(36.0, 28.0)))
                                .fit_to_exact_size(Vec2::new(36.0, 28.0)),
                        );
                    }
                    bold_mono_label(ui, "TSC-16", 13.0, Color32::WHITE);
                    ui.add_space(6.0);
                });

                for (tab, title) in [
                    (ViewTab::Patch, "PATCH"),
                    (ViewTab::PatchSet, "PATCH SET"),
                    (ViewTab::Routing, "ROUTING"),
                ] {
                    if pane_tab(ui, ui_state.tab == tab, title).clicked() {
                        ui_state.tab = tab;
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    top_right(ui);
                });
            });
        });

    // ---- BOTTOM GLOBAL BAR: HOST/KEYBOARD CONTROLS (LEFT) | MASTER & REVERB KNOBS (RIGHT) ----
    egui::TopBottomPanel::bottom("global_output_bar")
        .exact_height(64.0)
        .frame(
            egui::Frame::NONE
                .fill(Color32::from_rgb(24, 27, 32))
                .stroke(Stroke::new(1.0_f32, BORDER_COL))
                .inner_margin(egui::Margin::symmetric(12, 4)),
        )
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                bottom_left(ui);

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;

                    let mut pre = st.bank.rev_predly as i32;
                    if rotary_knob(ui, "PRE", &mut pre, 0, 100, 16, 30.0, false, |v| {
                        format!("{v}ms")
                    }) {
                        st.bank.rev_predly = pre as u8;
                        if ui_state.tab == ViewTab::Patch {
                            if let Some(p) = st.bank.pool.get_mut(ui_state.active_patch) {
                                p.reverb.predly = pre as u8;
                            }
                        }
                        need_routing = true;
                    }
                    let mut damp = st.bank.rev_damp as i32;
                    if rotary_knob(ui, "DAMP", &mut damp, 0, 127, 32, 30.0, false, |v| {
                        let fc = 12000.0 * 2.0f32.powf(-(v as f32) / 24.0);
                        if fc >= 1000.0 {
                            format!("{:.1}k", fc / 1000.0)
                        } else {
                            format!("{:.0}", fc)
                        }
                    }) {
                        st.bank.rev_damp = damp as u8;
                        if ui_state.tab == ViewTab::Patch {
                            if let Some(p) = st.bank.pool.get_mut(ui_state.active_patch) {
                                p.reverb.damp = damp as u8;
                            }
                        }
                        need_routing = true;
                    }
                    let mut rtime = st.bank.rev_time as i32;
                    if rotary_knob(ui, "TIME", &mut rtime, 0, 127, 64, 30.0, false, |v| {
                        format!("{:.1}s", 0.2 * 2.0f32.powf((v as f32) / 24.0))
                    }) {
                        st.bank.rev_time = rtime as u8;
                        if ui_state.tab == ViewTab::Patch {
                            if let Some(p) = st.bank.pool.get_mut(ui_state.active_patch) {
                                p.reverb.time = rtime as u8;
                            }
                        }
                        need_routing = true;
                    }
                    let mut rlvl = st.bank.rev_level as i32;
                    if rotary_knob(ui, "REV", &mut rlvl, 0, 127, 72, 30.0, false, |v| {
                        if v == 0 {
                            "OFF".to_string()
                        } else {
                            format!("{:.0}dB", -((127 - v) as f32) * 0.376)
                        }
                    }) {
                        st.bank.rev_level = rlvl as u8;
                        if ui_state.tab == ViewTab::Patch {
                            if let Some(p) = st.bank.pool.get_mut(ui_state.active_patch) {
                                p.reverb.level = rlvl as u8;
                            }
                        }
                        need_routing = true;
                    }

                    ui.separator();

                    let mut mvol = st.bank.master_vol as i32;
                    if rotary_knob(ui, "MASTER", &mut mvol, 0, 127, 127, 30.0, false, |v| {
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

    // ---- CENTRAL VIEW ----
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(BG_DARK).inner_margin(8.0))
        .show(ctx, |ui| match ui_state.tab {
            ViewTab::Patch => {
                draw_patch_view(ui, &mut st, ui_state, &mut need_repack, &mut need_routing)
            }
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
    need_routing: &mut bool,
) {
    st.bank.ensure_pool_initialized();
    let pool_len = st.bank.pool.len();
    if ui_state.active_patch >= pool_len {
        ui_state.active_patch = pool_len.saturating_sub(1);
    }
    let prev_active = ui_state.active_patch;

    // Row 0: Unlimited Patch Pool Selector & Name Bar
    egui::Frame::NONE
        .fill(PANEL_BG)
        .stroke(Stroke::new(1.0_f32, BORDER_COL))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                section_title(ui, "PATCH");
                if ui.button("◀").clicked() && pool_len > 0 {
                    ui_state.active_patch = (ui_state.active_patch + pool_len - 1) % pool_len;
                }
                let cur_name = st
                    .bank
                    .pool
                    .get(ui_state.active_patch)
                    .map(|p| format!("{:03}: {}", ui_state.active_patch, p.name))
                    .unwrap_or_else(|| format!("{:03}: (Empty)", ui_state.active_patch));
                synth_combo("active_patch_cb")
                    .selected_text(cur_name)
                    .width(175.0)
                    .show_ui(ui, |ui| {
                        for (i, p) in st.bank.pool.iter().enumerate() {
                            let lbl = format!("{i:03}: {}", p.name);
                            if ui.selectable_value(&mut ui_state.active_patch, i, lbl).clicked() {}
                        }
                    });
                if ui.button("▶").clicked() && pool_len > 0 {
                    ui_state.active_patch = (ui_state.active_patch + 1) % pool_len;
                }

                // Pool management: + New / Dup / Del
                if ui.button("+").on_hover_text("New patch in pool").clicked() {
                    let idx = st.bank.add_to_pool(StandalonePatch::default_sine(&format!(
                        "Init {:03}",
                        st.bank.pool.len()
                    )));
                    ui_state.active_patch = idx;
                    *need_repack = true;
                }
                if ui.button("Dup").on_hover_text("Duplicate current patch").clicked() {
                    if let Some(mut copy) = st.bank.pool.get(ui_state.active_patch).cloned() {
                        copy.name = format!("{} Copy", copy.name);
                        let idx = st.bank.add_to_pool(copy);
                        ui_state.active_patch = idx;
                        *need_repack = true;
                    }
                }
                ui.add_enabled_ui(st.bank.pool.len() > 1, |ui| {
                    if ui.button("Del").on_hover_text("Delete patch from pool").clicked() {
                        st.bank.remove_from_pool(ui_state.active_patch);
                        if ui_state.active_patch >= st.bank.pool.len() {
                            ui_state.active_patch = st.bank.pool.len().saturating_sub(1);
                        }
                        *need_repack = true;
                    }
                });

                ui.separator();
                ui.label(egui::RichText::new("Name").size(10.5).color(MUTED_COL));
                if let Some(patch) = st.bank.pool.get_mut(ui_state.active_patch) {
                    if ui
                        .add(egui::TextEdit::singleline(&mut patch.name).desired_width(140.0))
                        .changed()
                    {
                        *need_repack = true;
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Init").clicked() {
                        if let Some(dst) = st.bank.pool.get_mut(ui_state.active_patch) {
                            *dst = StandalonePatch::default_sine(&format!(
                                "Init {:03}",
                                ui_state.active_patch
                            ));
                            ui_state.status =
                                format!("Initialized patch {:03}", ui_state.active_patch);
                            st.bank.apply_patch_reverb(ui_state.active_patch);
                            *need_repack = true;
                        }
                    }
                    if ui.button("Save .tscpatch").clicked() {
                        if let Some(patch) = st.bank.pool.get(ui_state.active_patch) {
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
                    if ui.button("Load .tscpatch").clicked() {
                        ui_state.pending_file_req = Some(FileRequest::LoadPatch {
                            slot: ui_state.active_patch,
                        });
                    }
                });
            });
        });

    if ui_state.active_patch != prev_active || st.audition_pool_idx != Some(ui_state.active_patch) {
        if ui_state.active_patch != prev_active {
            ui_state.wave_zoom = 1.0;
            ui_state.wave_pan = 0.0;
            ui_state.wave_drag = None;
        }
        st.audition_pool_idx = Some(ui_state.active_patch);
        st.bank.apply_patch_reverb(ui_state.active_patch);
        *need_routing = true;
        if st.bank.find_slot_for_pool(ui_state.active_patch).is_none() {
            *need_repack = true;
        }
    }

    ui.add_space(6.0);

    // Lightweight index of pool patches that own a waveform (Built-in ROM or PCM) for "Import from -> Patch"
    let other_patch_waves: Vec<(usize, String)> = st
        .bank
        .pool
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let wave_lbl = if let Some(bid) = p.effective_builtin() {
                tsc_synth::builtin_sample_name(bid)
                    .unwrap_or("Built-in")
                    .to_string()
            } else if let Some(s) = p.sample.as_ref() {
                s.name.clone()
            } else {
                return None;
            };
            Some((i, format!("{i:03}: {} ({wave_lbl})", p.name)))
        })
        .collect();
    let mut copy_wave_from_patch: Option<usize> = None;

    let Some(patch) = st.bank.pool.get_mut(ui_state.active_patch) else {
        return;
    };

    if patch.fm_mod.is_none() {
        ui_state.editing_modulator = false;
    }
    let fm_enabled = patch.fm_mod.is_some();
    let fm_pitch_offset = patch.fm_mod.as_ref().map(|m| m.pitch_offset).unwrap_or(0);
    let mut toggle_fm: Option<bool> = None;
    let mut new_fm_offset: Option<i16> = None;

    // ---- OPERATOR TAB GROUP (wraps OSC/WAVEFORM + FILTER + LFO + EG + MOD SLOTS) ----
    const OP_GROUP_BG: Color32 = Color32::from_rgb(26, 29, 36);
    let mut active_op_tab_x: Option<(f32, f32)> = None;

    ui.spacing_mut().item_spacing.y = 0.0;
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), 30.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let car_sel = !ui_state.editing_modulator;
            let car_resp = sub_tab_styled(ui, car_sel, "CARRIER", OP_GROUP_BG, 30.0);
            if car_resp.clicked() {
                ui_state.editing_modulator = false;
            }
            if car_sel {
                active_op_tab_x = Some((car_resp.rect.left() + 1.0, car_resp.rect.right() - 1.0));
            }

            let mod_sel = fm_enabled && ui_state.editing_modulator;
            let mod_resp = ui
                .add_enabled_ui(fm_enabled, |ui| {
                    sub_tab_styled(ui, mod_sel, "MODULATOR", OP_GROUP_BG, 30.0)
                })
                .inner;
            if mod_resp.clicked() {
                ui_state.editing_modulator = true;
            }
            if mod_sel {
                active_op_tab_x = Some((mod_resp.rect.left() + 1.0, mod_resp.rect.right() - 1.0));
            }

            ui.add_space(12.0);
            ui.allocate_ui_with_layout(
                Vec2::new(42.0, 30.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    let mut en = fm_enabled;
                    if ui.checkbox(&mut en, "FM").changed() {
                        toggle_fm = Some(en);
                    }
                },
            );
            ui.add_space(8.0);
            ui.add_enabled_ui(fm_enabled, |ui| {
                let mut po = fm_pitch_offset as i32;
                if inline_rotary_knob(
                    ui,
                    "FM OFS",
                    &mut po,
                    -12288,
                    12288,
                    0,
                    30.0,
                    true,
                    48.0,
                    |v| format!("{:+.1}st", v as f32 / 256.0),
                ) {
                    new_fm_offset = Some(po as i16);
                }
            });
        },
    );

    let (op_builtin, op_use_noise, op_params, op_sample) = if ui_state.editing_modulator {
        let m = patch.fm_mod.as_mut().unwrap();
        (
            &mut m.builtin_sample,
            &mut m.use_noise,
            &mut m.params,
            &mut m.sample,
        )
    } else {
        (
            &mut patch.builtin_sample,
            &mut patch.use_noise,
            &mut patch.params,
            &mut patch.sample,
        )
    };
    let active_builtin = op_builtin.or(if *op_use_noise {
        Some(tsc_synth::NOISE_SAMPLE)
    } else {
        None
    });

    let op_frame_resp = egui::Frame::NONE
        .fill(OP_GROUP_BG)
        .stroke(Stroke::new(1.0_f32, BORDER_COL))
        .corner_radius(CornerRadius {
            nw: 0,
            ne: 6,
            sw: 6,
            se: 6,
        })
        .inner_margin(6.0)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            let total_w = ui.available_width();
            let total_h = ui.available_height();
            let gap = 8.0;

            // ---- 2-COLUMN MAIN BODY:
            //      LEFT: Wide & tall OSC / WAVEFORM (gets all remaining width!)
            //      RIGHT TOP: FILTER (exact 3-knob width) + LFO (exact 4-knob width)
            //      RIGHT BOTTOM: EG (fixed 5-knob width) + MOD SLOTS (fits remaining right width)
            let body_h = total_h.max(388.0);
            let w_eg = 256.0_f32; // Exact width for 5 EG knobs (5*44 + 4*4 + 20 = 256)
            let w_slots = 202.0_f32; // Exact width for idx(8) + EG(50) + Dest(70) + mini_knob(48) + gaps + margin
            let w_right = w_eg + gap + w_slots; // 466 px
            let w_osc = (total_w - gap - w_right).max(560.0); // ~678 px on 1180px chassis
            let w_flt = 174.0_f32; // Exact width for 3 FILTER knobs (3*44 + 2*6 + 20 = 164)
            let w_lfo = w_right - gap - w_flt; // 284 px (exact fit for 58px wave preview + 4 LFO knobs)
            let top_sub_h = 124.0_f32;
            let bot_sub_h = (body_h - gap - top_sub_h).max(256.0);

            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;

        // LEFT: Tall OSC / WAVEFORM (full body height!)
        ui.allocate_ui_with_layout(
            Vec2::new(w_osc, body_h),
            egui::Layout::top_down(egui::Align::LEFT),
            |ui| {
                module_frame().show(ui, |ui| {
                    ui.set_min_size(Vec2::new(w_osc - 20.0, body_h - 20.0));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        section_title(ui, "OSC / WAVEFORM");

                        // Unified waveform loader menu: Import from -> Built-in (Chip ROM) / Patch / WAV File...
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            dropdown_menu(ui, "Import from", |ui| {
                                ui.menu_button("Built-in (ROM)", |ui| {
                                    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                                        for bid in tsc_synth::BUILTIN_SAMPLE_START..=255u8 {
                                            if let Some(name) = tsc_synth::builtin_sample_name(bid)
                                            {
                                                let sel = active_builtin == Some(bid);
                                                if ui
                                                    .selectable_label(
                                                        sel,
                                                        format!("{bid}: {name}"),
                                                    )
                                                    .clicked()
                                                {
                                                    *op_builtin = Some(bid);
                                                    *op_use_noise = bid == tsc_synth::NOISE_SAMPLE;
                                                    *need_repack = true;
                                                    ui.close_menu();
                                                }
                                            }
                                        }
                                    });
                                });
                                ui.menu_button("Patch", |ui| {
                                    egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                                        for (pi, lbl) in &other_patch_waves {
                                            if ui.button(lbl).clicked() {
                                                copy_wave_from_patch = Some(*pi);
                                                ui.close_menu();
                                            }
                                        }
                                    });
                                });
                                ui.separator();
                                if ui.button("WAV File...").clicked() {
                                    ui_state.pending_file_req = Some(FileRequest::ImportWav {
                                        slot: ui_state.active_patch,
                                    });
                                    ui.close_menu();
                                }
                            });
                        });
                    });
                    ui.separator();

                    // Tall hero waveform canvas (interactive markers + horizontal zoom/pan)
                    let wave_h = (body_h - 148.0).max(180.0);
                    if draw_inline_waveform_canvas(
                        ui,
                        op_sample.as_mut(),
                        active_builtin,
                        wave_h,
                        &mut ui_state.wave_zoom,
                        &mut ui_state.wave_pan,
                        &mut ui_state.wave_drag,
                    ) {
                        *need_repack = true;
                    }

                    // Compact Loop, Zoom & DSP strip (PCM samples only; Built-in ROM waveforms are fixed)
                    if active_builtin.is_none() {
                        if let Some(sample) = op_sample.as_mut() {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if ui.checkbox(&mut sample.loop_enabled, "Loop").changed()
                                    | ui.checkbox(&mut sample.ping_pong, "Ping-Pong").changed()
                                {
                                    *need_repack = true;
                                }
                                ui.separator();
                                ui.spacing_mut().item_spacing.x = 3.0;
                                if ui.small_button("−").on_hover_text("Zoom out").clicked() {
                                    let old_span = 1.0 / ui_state.wave_zoom;
                                    let center = ui_state.wave_pan + old_span * 0.5;
                                    ui_state.wave_zoom = (ui_state.wave_zoom / 1.6).clamp(1.0, 64.0);
                                    let new_span = 1.0 / ui_state.wave_zoom;
                                    ui_state.wave_pan =
                                        (center - new_span * 0.5).clamp(0.0, (1.0 - new_span).max(0.0));
                                }
                                let z_lbl = if ui_state.wave_zoom <= 1.01 {
                                    "1x".to_string()
                                } else {
                                    format!("{:.1}x", ui_state.wave_zoom)
                                };
                                if ui.small_button(&z_lbl).on_hover_text("Reset zoom (1x)").clicked()
                                {
                                    ui_state.wave_zoom = 1.0;
                                    ui_state.wave_pan = 0.0;
                                }
                                if ui.small_button("+").on_hover_text("Zoom in").clicked() {
                                    let old_span = 1.0 / ui_state.wave_zoom;
                                    let center = ui_state.wave_pan + old_span * 0.5;
                                    ui_state.wave_zoom = (ui_state.wave_zoom * 1.6).clamp(1.0, 64.0);
                                    let new_span = 1.0 / ui_state.wave_zoom;
                                    ui_state.wave_pan =
                                        (center - new_span * 0.5).clamp(0.0, (1.0 - new_span).max(0.0));
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 3.0;
                                        if ui.small_button("0-X").clicked() {
                                            wav::snap_loops_to_zero_crossing(sample);
                                            *need_repack = true;
                                        }
                                        if ui.small_button("DC").clicked() {
                                            wav::remove_dc(sample);
                                            *need_repack = true;
                                        }
                                        if ui.small_button("Norm").clicked() {
                                            wav::normalize(sample);
                                            *need_repack = true;
                                        }
                                        if ui.small_button("Trim").clicked() {
                                            wav::trim_to_markers(sample);
                                            *need_repack = true;
                                        }
                                    },
                                );
                            });
                        }
                    }

                    // Combined OSC + Portamento + Sample Tuning + Pack Format knobs (fits strictly within w_osc)
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let mut lvl = op_params.level as i32;
                        if rotary_knob(ui, "LEVEL", &mut lvl, 0, 127, 8, 30.0, false, |v| {
                            format!("-{:.1}", v as f32 * 0.75)
                        }) {
                            op_params.level = lvl as u8;
                            *need_repack = true;
                        }
                        let mut pan = op_params.pan as i32;
                        if rotary_knob(ui, "PAN", &mut pan, -64, 63, 0, 30.0, true, |v| {
                            if v == 0 {
                                "C".to_string()
                            } else if v < 0 {
                                format!("L{}", -v)
                            } else {
                                format!("R{v}")
                            }
                        }) {
                            op_params.pan = pan as i8;
                            *need_repack = true;
                        }
                        let mut send = op_params.send as i32;
                        if rotary_knob(ui, "SEND", &mut send, 0, 127, 32, 30.0, false, |v| {
                            v.to_string()
                        }) {
                            op_params.send = send as u8;
                            *need_repack = true;
                        }

                        ui.separator();

                        let mut porta = op_params.porta_time as i32;
                        if rotary_knob(ui, "PORTA", &mut porta, 0, 127, 0, 30.0, false, |v| {
                            v.to_string()
                        }) {
                            op_params.porta_time = porta as u8;
                            *need_repack = true;
                        }
                        ui.allocate_ui_with_layout(
                            Vec2::new(58.0, 58.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                let mut leg = (op_params.porta_mode & 1) != 0;
                                if ui.checkbox(&mut leg, "Legato").changed() {
                                    op_params.porta_mode = if leg { 1 } else { 0 };
                                    *need_repack = true;
                                }
                            },
                        );

                        ui.separator();

                        if active_builtin.is_none() {
                            if let Some(sample) = op_sample.as_mut() {
                                let max_smpl = sample.sample_count().max(1) as i32;
                                let mut s = sample.start as i32;
                                if rotary_knob(
                                    ui,
                                    "START",
                                    &mut s,
                                    0,
                                    max_smpl - 1,
                                    0,
                                    30.0,
                                    false,
                                    |v| v.to_string(),
                                ) {
                                    sample.start = s as u32;
                                    *need_repack = true;
                                }
                                let mut ls = sample.loop_start as i32;
                                if rotary_knob(
                                    ui,
                                    "LOOP S",
                                    &mut ls,
                                    0,
                                    max_smpl - 1,
                                    0,
                                    30.0,
                                    false,
                                    |v| v.to_string(),
                                ) {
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
                                    30.0,
                                    false,
                                    |v| v.to_string(),
                                ) {
                                    sample.loop_end = le as u32;
                                    *need_repack = true;
                                }
                                let mut root = sample.root_note as i32;
                                if rotary_knob(
                                    ui,
                                    "ROOT",
                                    &mut root,
                                    0,
                                    127,
                                    69,
                                    30.0,
                                    false,
                                    |v| format!("N{v}"),
                                ) {
                                    sample.root_note = root as u8;
                                    *need_repack = true;
                                }
                                let mut fine = sample.fine_cents as i32;
                                if rotary_knob(
                                    ui,
                                    "FINE",
                                    &mut fine,
                                    -100,
                                    100,
                                    0,
                                    30.0,
                                    true,
                                    |v| format!("{v:+}c"),
                                ) {
                                    sample.fine_cents = fine as i16;
                                    *need_repack = true;
                                }

                                ui.separator();

                                // Non-destructive Pack Format settings (BIT + RATE ComboBoxes)
                                ui.allocate_ui_with_layout(
                                    Vec2::new(98.0, 58.0),
                                    egui::Layout::top_down(egui::Align::LEFT),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.y = 4.0;
                                        ui.add_space(3.0);
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            ui.add_sized(
                                                Vec2::new(26.0, 22.0),
                                                egui::Label::new(
                                                    egui::RichText::new("BIT")
                                                        .size(9.5)
                                                        .color(MUTED_COL),
                                                ),
                                            );
                                            let cur_b = sample.effective_pack_16bit();
                                            let bit_lbl = if cur_b { "16-bit" } else { "8-bit" };
                                            ui.allocate_ui_with_layout(
                                                Vec2::new(66.0, 22.0),
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    ui.spacing_mut().button_padding.x = 4.0;
                                                    synth_combo("pack_bit_cb")
                                                        .selected_text(bit_lbl)
                                                        .width(66.0)
                                                        .truncate()
                                                        .show_ui(ui, |ui| {
                                                            if ui
                                                                .selectable_label(cur_b, "16-bit")
                                                                .clicked()
                                                                && !cur_b
                                                            {
                                                                sample.pack_16bit = Some(true);
                                                                *need_repack = true;
                                                            }
                                                            if ui
                                                                .selectable_label(!cur_b, "8-bit")
                                                                .clicked()
                                                                && cur_b
                                                            {
                                                                sample.pack_16bit = Some(false);
                                                                *need_repack = true;
                                                            }
                                                        });
                                                },
                                            );
                                        });
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            ui.add_sized(
                                                Vec2::new(26.0, 22.0),
                                                egui::Label::new(
                                                    egui::RichText::new("RATE")
                                                        .size(9.5)
                                                        .color(MUTED_COL),
                                                ),
                                            );
                                            let rate_lbl = match sample.pack_rate {
                                                None => "Orig".to_string(),
                                                Some(r) => format!("{} kHz", r / 1000),
                                            };
                                            ui.allocate_ui_with_layout(
                                                Vec2::new(66.0, 22.0),
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    ui.spacing_mut().button_padding.x = 4.0;
                                                    synth_combo("pack_rate_cb")
                                                        .selected_text(rate_lbl)
                                                        .width(66.0)
                                                        .truncate()
                                                        .show_ui(ui, |ui| {
                                                            if ui
                                                                .selectable_label(
                                                                    sample.pack_rate.is_none(),
                                                                    "Orig",
                                                                )
                                                                .clicked()
                                                                && sample.pack_rate.is_some()
                                                            {
                                                                sample.pack_rate = None;
                                                                *need_repack = true;
                                                            }
                                                            for sr in [
                                                                48_000u32, 32_000, 24_000, 16_000,
                                                                12_000,
                                                            ] {
                                                                let sel =
                                                                    sample.pack_rate == Some(sr);
                                                                if ui
                                                                    .selectable_label(
                                                                        sel,
                                                                        format!("{} kHz", sr / 1000),
                                                                    )
                                                                    .clicked()
                                                                    && !sel
                                                                {
                                                                    sample.pack_rate = Some(sr);
                                                                    *need_repack = true;
                                                                }
                                                            }
                                                        });
                                                },
                                            );
                                        });
                                    },
                                );
                            }
                        }
                    });
                });
            },
        );

        // RIGHT COLUMN: Top = FILTER + LFO | Bottom = 5-STAGE EG (2-row knobs) + MOD SLOTS (8-row list)
        ui.allocate_ui_with_layout(
            Vec2::new(w_right, body_h),
            egui::Layout::top_down(egui::Align::LEFT),
            |ui| {
                ui.spacing_mut().item_spacing.y = gap;

                // Top: FILTER (left) + LFO (right)
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;

                    // FILTER (SVF)
                    ui.allocate_ui_with_layout(
                        Vec2::new(w_flt, top_sub_h),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            module_frame().show(ui, |ui| {
                                ui.set_min_size(Vec2::new(w_flt - 20.0, top_sub_h - 20.0));
                                ui.horizontal(|ui| {
                                    section_title(ui, "FILTER");
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let modes = ["OFF", "LP", "BP", "HP", "Notch"];
                                            let mut fm = (op_params.filter_mode as usize).min(4);
                                            synth_combo("filter_mode_cb")
                                                .selected_text(modes[fm])
                                                .width(68.0)
                                                .show_ui(ui, |ui| {
                                                    for (i, lbl) in modes.iter().enumerate() {
                                                        if ui
                                                            .selectable_value(&mut fm, i, *lbl)
                                                            .changed()
                                                        {
                                                            op_params.filter_mode = fm as u8;
                                                            *need_repack = true;
                                                        }
                                                    }
                                                });
                                        },
                                    );
                                });
                                ui.separator();
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let mut cut = (op_params.filter_cutoff >> 8) as i32;
                                    if rotary_knob(
                                        ui,
                                        "CUTOFF",
                                        &mut cut,
                                        0,
                                        135,
                                        100,
                                        34.0,
                                        false,
                                        |v| {
                                            format!(
                                                "{:.0}Hz",
                                                440.0 * 2.0f32.powf((v as f32 - 69.0) / 12.0)
                                            )
                                        },
                                    ) {
                                        op_params.filter_cutoff = (cut as u16) << 8;
                                        *need_repack = true;
                                    }
                                    let mut reso = op_params.filter_reso as i32;
                                    if rotary_knob(
                                        ui,
                                        "RESO",
                                        &mut reso,
                                        0,
                                        127,
                                        0,
                                        34.0,
                                        false,
                                        |v| format!("Q{:.1}", 0.5 * 40.0f32.powf(v as f32 / 127.0)),
                                    ) {
                                        op_params.filter_reso = reso as u8;
                                        *need_repack = true;
                                    }
                                    let mut kt = op_params.filter_keytrack as i32;
                                    if rotary_knob(
                                        ui,
                                        "KEYTRK",
                                        &mut kt,
                                        -128,
                                        127,
                                        0,
                                        34.0,
                                        true,
                                        |v| format!("{}%", (v * 100) / 64),
                                    ) {
                                        op_params.filter_keytrack = kt as i8;
                                        *need_repack = true;
                                    }
                                });
                            });
                        },
                    );

                    // LFO
                    ui.allocate_ui_with_layout(
                        Vec2::new(w_lfo, top_sub_h),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            module_frame().show(ui, |ui| {
                                ui.set_min_size(Vec2::new(w_lfo - 20.0, top_sub_h - 20.0));
                                ui.horizontal(|ui| {
                                    section_title(ui, "LFO");
                                    let waves =
                                        ["Sine", "Tri", "Saw+", "Saw-", "Sqr", "S&H"];
                                    let mut wf = (op_params.lfo_mode & 0x07).min(5) as usize;
                                    synth_combo("lfo_wave_cb")
                                        .selected_text(waves[wf])
                                        .width(54.0)
                                        .show_ui(ui, |ui| {
                                            for (i, w) in waves.iter().enumerate() {
                                                if ui.selectable_value(&mut wf, i, *w).changed() {
                                                    op_params.lfo_mode =
                                                        (op_params.lfo_mode & !0x07) | (wf as u8);
                                                    *need_repack = true;
                                                }
                                            }
                                        });
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            let mut a_on = (op_params.lfo_mode & (1 << 5)) != 0;
                                            let mut p_on = (op_params.lfo_mode & (1 << 4)) != 0;
                                            let mut sync = (op_params.lfo_mode & (1 << 3)) != 0;
                                            if ui.checkbox(&mut a_on, "Amp").changed()
                                                | ui.checkbox(&mut p_on, "Pitch").changed()
                                                | ui.checkbox(&mut sync, "Sync").changed()
                                            {
                                                op_params.lfo_mode = (op_params.lfo_mode & 0x07)
                                                    | if sync { 1 << 3 } else { 0 }
                                                    | if p_on { 1 << 4 } else { 0 }
                                                    | if a_on { 1 << 5 } else { 0 };
                                                *need_repack = true;
                                            }
                                        },
                                    );
                                });
                                ui.separator();
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    // Compact LFO waveform visual preview on left of knob row (click to cycle)
                                    let wf = (op_params.lfo_mode & 0x07).min(5) as usize;
                                    if draw_lfo_wave_preview(ui, wf, 58.0, 44.0).clicked() {
                                        let next_wf = ((wf + 1) % 6) as u8;
                                        op_params.lfo_mode = (op_params.lfo_mode & !0x07) | next_wf;
                                        *need_repack = true;
                                    }
                                    let mut rate = op_params.lfo_rate as i32;
                                    if rotary_knob(
                                        ui,
                                        "RATE",
                                        &mut rate,
                                        0,
                                        127,
                                        84,
                                        34.0,
                                        false,
                                        |v| format!("{:.1}Hz", 0.03 * 2.0f32.powf(v as f32 / 12.0)),
                                    ) {
                                        op_params.lfo_rate = rate as u8;
                                        *need_repack = true;
                                    }
                                    let mut amp = op_params.lfo_amp as i32;
                                    if rotary_knob(ui, "AMP", &mut amp, 0, 127, 0, 34.0, false, |v| {
                                        v.to_string()
                                    }) {
                                        op_params.lfo_amp = amp as u8;
                                        *need_repack = true;
                                    }
                                    ui.add_space(8.0);
                                    ui.separator();
                                    ui.add_space(8.0);
                                    let mut pd = op_params.lfo_pitch_depth as i32;
                                    if rotary_knob(
                                        ui,
                                        "P.DEP",
                                        &mut pd,
                                        0,
                                        127,
                                        8,
                                        34.0,
                                        false,
                                        |v| v.to_string(),
                                    ) {
                                        op_params.lfo_pitch_depth = pd as u8;
                                        *need_repack = true;
                                    }
                                    let mut ad = op_params.lfo_amp_depth as i32;
                                    if rotary_knob(
                                        ui,
                                        "A.DEP",
                                        &mut ad,
                                        0,
                                        127,
                                        0,
                                        34.0,
                                        false,
                                        |v| v.to_string(),
                                    ) {
                                        op_params.lfo_amp_depth = ad as u8;
                                        *need_repack = true;
                                    }
                                });
                            });
                        },
                    );
                });

                // Bottom of Right: 5-STAGE EG (2-row knobs, half width) | MOD SLOTS (8-row list w/ inline mini_knobs)
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;

                    // 5-STAGE EG
                    ui.allocate_ui_with_layout(
                        Vec2::new(w_eg, bot_sub_h),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            module_frame().show(ui, |ui| {
                                ui.set_min_size(Vec2::new(w_eg - 20.0, bot_sub_h - 20.0));
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 3.0;
                                    section_title(ui, "EG");
                                    ui.add_space(4.0);
                                    for i in 0..3 {
                                        if sub_tab(ui, ui_state.active_eg == i, &format!("{i}"))
                                            .clicked()
                                        {
                                            ui_state.active_eg = i;
                                        }
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let eg_i = ui_state.active_eg;
                                            let mut ks = op_params.eg_ks[eg_i];
                                            synth_combo("eg_ks_cb")
                                                .selected_text(format!("KS{ks}"))
                                                .width(50.0)
                                                .show_ui(ui, |ui| {
                                                    for k in 0..=3 {
                                                        if ui
                                                            .selectable_value(
                                                                &mut ks,
                                                                k,
                                                                format!("KS {k}"),
                                                            )
                                                            .changed()
                                                        {
                                                            op_params.eg_ks[eg_i] = ks;
                                                            *need_repack = true;
                                                        }
                                                    }
                                                });
                                        },
                                    );
                                });
                                // Flush tab-bar baseline right under the EG 0/1/2 tabs
                                let line_y = ui.cursor().top() - 5.0;
                                let r = ui.available_rect_before_wrap();
                                ui.painter().line_segment(
                                    [Pos2::new(r.left(), line_y), Pos2::new(r.right(), line_y)],
                                    Stroke::new(1.0_f32, BORDER_COL),
                                );
                                ui.add_space(2.0);

                                let eg_i = ui_state.active_eg;
                                let curve_h = (bot_sub_h - 178.0).max(66.0);
                                draw_eg_curve(
                                    ui,
                                    &op_params.eg_time[eg_i],
                                    &op_params.eg_level[eg_i],
                                    curve_h,
                                );

                                // 2 compact rows: TIME (top) + LEVEL (bottom)
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    for (k, lbl) in
                                        ["HLD", "ATK", "DC1", "DC2", "REL"].iter().enumerate()
                                    {
                                        let mut v = op_params.eg_time[eg_i][k] as i32;
                                        if rotary_knob(
                                            ui,
                                            lbl,
                                            &mut v,
                                            0,
                                            127,
                                            24,
                                            30.0,
                                            false,
                                            |x| x.to_string(),
                                        ) {
                                            op_params.eg_time[eg_i][k] = v as u8;
                                            *need_repack = true;
                                        }
                                    }
                                });
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    for (k, lbl) in
                                        ["INI", "ALV", "D1L", "SUS", "RLV"].iter().enumerate()
                                    {
                                        let mut v = op_params.eg_level[eg_i][k] as i32;
                                        if rotary_knob(
                                            ui,
                                            lbl,
                                            &mut v,
                                            -128,
                                            127,
                                            0,
                                            30.0,
                                            true,
                                            |x| x.to_string(),
                                        ) {
                                            op_params.eg_level[eg_i][k] = v as i8;
                                            *need_repack = true;
                                        }
                                    }
                                });
                            });
                        },
                    );

                    // MOD SLOTS (x8): sleek 8-row vertical list fitted to w_slots
                    ui.allocate_ui_with_layout(
                        Vec2::new(w_slots, bot_sub_h),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            egui::Frame::NONE
                                .fill(PANEL_BG)
                                .stroke(Stroke::new(1.0_f32, BORDER_COL))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(8.0)
                                .show(ui, |ui| {
                                    ui.set_min_size(Vec2::new(w_slots - 16.0, bot_sub_h - 16.0));
                                    section_title(ui, "MOD SLOTS");
                                    ui.separator();
                                    let dests = [
                                        "None", "Vol", "Pitch", "Cutoff", "Reso", "Pan", "Send",
                                        "LFO R", "LFO A",
                                    ];
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    // Column headers aligned with SRC / DST / DEPTH controls below
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 3.0;
                                        ui.add_space(8.0);
                                        for (w, lbl) in [
                                            (50.0_f32, "SOURCE"),
                                            (70.0_f32, "DESTINATION"),
                                            (49.0_f32, "DEPTH"),
                                        ] {
                                            ui.allocate_ui_with_layout(
                                                Vec2::new(w, 12.0),
                                                egui::Layout::top_down(egui::Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        egui::RichText::new(lbl)
                                                            .size(8.5)
                                                            .monospace()
                                                            .color(MUTED_COL),
                                                    );
                                                },
                                            );
                                        }
                                    });
                                    for s in 0..8 {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 3.0;
                                            ui.add_sized(
                                                Vec2::new(8.0, 22.0),
                                                egui::Label::new(
                                                    egui::RichText::new(format!("{s}"))
                                                        .size(9.5)
                                                        .monospace()
                                                        .color(MUTED_COL),
                                                ),
                                            );
                                            let mut src = op_params.slot_eg[s].min(3);
                                            ui.allocate_ui_with_layout(
                                                Vec2::new(50.0, 22.0),
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    ui.spacing_mut().button_padding.x = 3.0;
                                                    ui.spacing_mut().icon_spacing = 2.0;
                                                    synth_combo(format!("slot_eg_{s}"))
                                                    .selected_text(if src < 3 {
                                                        format!("EG{src}")
                                                    } else {
                                                        "—".to_string()
                                                    })
                                                    .width(50.0)
                                                    .truncate()
                                                    .show_ui(ui, |ui| {
                                                        for e in 0..=3 {
                                                            let t = if e < 3 {
                                                                format!("EG {e}")
                                                            } else {
                                                                "Off".to_string()
                                                            };
                                                            if ui
                                                                .selectable_value(&mut src, e, t)
                                                                .changed()
                                                            {
                                                                op_params.slot_eg[s] = src;
                                                                *need_repack = true;
                                                            }
                                                        }
                                                    });
                                                },
                                            );

                                            let mut dst = (op_params.slot_dest[s] as usize)
                                                .min(dests.len() - 1);
                                            ui.allocate_ui_with_layout(
                                                Vec2::new(70.0, 22.0),
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    ui.spacing_mut().button_padding.x = 3.0;
                                                    ui.spacing_mut().icon_spacing = 2.0;
                                                    synth_combo(format!("slot_dst_{s}"))
                                                    .selected_text(dests[dst])
                                                    .width(70.0)
                                                    .truncate()
                                                    .show_ui(ui, |ui| {
                                                        for (di, d) in dests.iter().enumerate() {
                                                            if ui
                                                                .selectable_value(&mut dst, di, *d)
                                                                .changed()
                                                            {
                                                                op_params.slot_dest[s] = dst as u8;
                                                                *need_repack = true;
                                                            }
                                                        }
                                                    });
                                                },
                                            );

                                            ui.add_space(1.0);
                                            let mut depth = op_params.slot_depth[s] as i32;
                                            if mini_knob(ui, &mut depth, -128, 127, 0, true) {
                                                op_params.slot_depth[s] = depth as i8;
                                                *need_repack = true;
                                            }
                                        });
                                    }
                                });
                        },
                    );
                });
            },
        );
    });
    });

    // Erase the top border segment of the outer operator container under the active CARRIER/MODULATOR tab
    if let Some((x0, x1)) = active_op_tab_x {
        let y = op_frame_resp.response.rect.top();
        ui.painter().line_segment(
            [Pos2::new(x0, y), Pos2::new(x1, y)],
            Stroke::new(2.0_f32, OP_GROUP_BG),
        );
    }

    if let Some(en) = toggle_fm {
        if en {
            if patch.fm_mod.is_none() {
                patch.fm_mod = Some(crate::bank::FmModulator::default_sine());
                *need_repack = true;
            }
        } else {
            patch.fm_mod = None;
            ui_state.editing_modulator = false;
            *need_repack = true;
        }
    }
    if let Some(ofs) = new_fm_offset {
        if let Some(m) = patch.fm_mod.as_mut() {
            m.pitch_offset = ofs;
            *need_repack = true;
        }
    }
    if let Some(src_idx) = copy_wave_from_patch {
        let copied = st
            .bank
            .pool
            .get(src_idx)
            .map(|p| (p.effective_builtin(), p.sample.clone()));
        if let Some((copied_builtin, copied_sample)) = copied {
            if let Some(dst_patch) = st.bank.pool.get_mut(ui_state.active_patch) {
                if ui_state.editing_modulator {
                    if let Some(m) = dst_patch.fm_mod.as_mut() {
                        m.builtin_sample = copied_builtin;
                        m.use_noise = copied_builtin == Some(tsc_synth::NOISE_SAMPLE);
                        if copied_builtin.is_none() {
                            m.sample = copied_sample;
                        }
                    }
                } else {
                    dst_patch.builtin_sample = copied_builtin;
                    dst_patch.use_noise = copied_builtin == Some(tsc_synth::NOISE_SAMPLE);
                    if copied_builtin.is_none() {
                        dst_patch.sample = copied_sample;
                    }
                }
                *need_repack = true;
            }
        }
    }
    if *need_repack {
        st.bank.sync_pool_to_slots(ui_state.active_patch);
    }
}

fn draw_inline_waveform_canvas(
    ui: &mut egui::Ui,
    sample: Option<&mut StandaloneSample>,
    builtin_id: Option<u8>,
    height: f32,
    wave_zoom: &mut f32,
    wave_pan: &mut f32,
    wave_drag: &mut Option<u8>,
) -> bool {
    let mut changed = false;
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), height),
        Sense::click_and_drag(),
    );
    let p = ui.painter_at(rect);
    p.rect(
        rect,
        CornerRadius::same(4),
        CARD_BG,
        Stroke::new(1.0_f32, BORDER_COL),
        StrokeKind::Outside,
    );

    if let Some(bid) = builtin_id {
        if bid == tsc_synth::NOISE_SAMPLE {
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "BUILT-IN #255: 32-BIT XORSHIFT NOISE (0 KB SRAM)",
                FontId::monospace(11.0),
                MUTED_COL,
            );
            return false;
        }
        if let Some((data, is_16, rate)) = crate::bank::builtin_waveform_preview_f32(bid) {
            let cols = (rect.width() as usize).max(1);
            let mid = rect.center().y;
            let amp = rect.height() * 0.42;
            let mut pts = Vec::with_capacity(cols);
            for c in 0..cols {
                let idx = (c * data.len()) / cols;
                let v = data.get(idx).copied().unwrap_or(0.0);
                pts.push(Pos2::new(rect.left() + c as f32, mid - v * amp));
            }
            p.add(Shape::line(
                pts,
                Stroke::new(1.4_f32, Color32::from_rgb(220, 226, 238)),
            ));

            let name = tsc_synth::builtin_sample_name(bid).unwrap_or("Built-in");
            let bit_lbl = if is_16 { "16-bit" } else { "8-bit" };
            let src_info = format!(
                "BUILTIN #{bid}: {name} · {bit_lbl} · {:.1} kHz · {} smpl",
                rate as f32 / 1000.0,
                data.len()
            );
            let badge_bg = Color32::from_rgba_unmultiplied(22, 24, 29, 200);
            let src_galley = p.layout_no_wrap(src_info, FontId::monospace(9.5), MUTED_COL);
            let src_rect = Rect::from_min_size(
                Pos2::new(rect.left() + 5.0, rect.bottom() - src_galley.size().y - 6.0),
                src_galley.size() + Vec2::new(6.0, 3.0),
            );
            p.rect_filled(src_rect, CornerRadius::same(3), badge_bg);
            p.galley(src_rect.min + Vec2::new(3.0, 1.5), src_galley, MUTED_COL);

            let rom_galley = p.layout_no_wrap(
                "CHIP ROM (0 KB SRAM)".to_string(),
                FontId::monospace(9.5),
                ACCENT,
            );
            let rom_rect = Rect::from_min_size(
                Pos2::new(
                    rect.right() - rom_galley.size().x - 11.0,
                    rect.bottom() - rom_galley.size().y - 6.0,
                ),
                rom_galley.size() + Vec2::new(6.0, 3.0),
            );
            p.rect_filled(rom_rect, CornerRadius::same(3), badge_bg);
            p.galley(rom_rect.min + Vec2::new(3.0, 1.5), rom_galley, ACCENT);
            return false;
        }
    }

    let Some(sample) = sample else {
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "(No Waveform — choose Import from)",
            FontId::monospace(10.5),
            MUTED_COL,
        );
        return false;
    };

    let data = wav::decode_f32(sample);
    let total_samples = data.len().max(1);
    let len_f = total_samples as f32;

    // Horizontal zoom (mouse wheel / pinch) & horizontal pan (two-finger swipe)
    *wave_zoom = (*wave_zoom).clamp(1.0, 64.0);
    let mut span = 1.0 / *wave_zoom;
    *wave_pan = (*wave_pan).clamp(0.0, (1.0 - span).max(0.0));

    if resp.hovered() {
        let (scroll, zoom_delta, hover_pos) = ui.input(|i| {
            (
                i.smooth_scroll_delta,
                i.zoom_delta(),
                i.pointer.hover_pos(),
            )
        });
        let anchor_t = hover_pos
            .map(|hp| ((hp.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0))
            .unwrap_or(0.5);
        let zoom_factor = if (zoom_delta - 1.0).abs() > 0.001 {
            zoom_delta
        } else if scroll.y.abs() > 0.1 {
            (1.0 + scroll.y * 0.004).clamp(0.5, 2.0)
        } else {
            1.0
        };
        if (zoom_factor - 1.0).abs() > 0.001 {
            let anchor_sample = *wave_pan + anchor_t * span;
            *wave_zoom = (*wave_zoom * zoom_factor).clamp(1.0, 64.0);
            span = 1.0 / *wave_zoom;
            *wave_pan = (anchor_sample - anchor_t * span).clamp(0.0, (1.0 - span).max(0.0));
        }
        if scroll.x.abs() > 0.1 && *wave_zoom > 1.0 {
            let dpan = (-scroll.x / rect.width().max(1.0)) * span;
            *wave_pan = (*wave_pan + dpan).clamp(0.0, (1.0 - span).max(0.0));
        }
    }

    let view_start = *wave_pan * len_f;
    let view_len = (span * len_f).max(2.0);
    let x_of = |idx: u32| rect.left() + ((idx as f32 - view_start) / view_len) * rect.width();
    let sample_of_x = |x: f32| -> u32 {
        let t = ((x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        ((view_start + t * view_len).round() as i64).clamp(0, total_samples as i64) as u32
    };

    // Marker handle flag rectangles (stacked rows so START & LOOP_S are always individually grabbable even at 0)
    let (cur_start, cur_ls, cur_le) = (sample.start, sample.loop_start, sample.loop_end);
    let marker_flag_rect = |row: usize, x: f32| -> Rect {
        let w = 44.0_f32;
        let h = 12.0_f32;
        let y = rect.top() + 4.0 + row as f32 * 14.0;
        let x0 = if x > rect.right() - w - 4.0 {
            (x - w).max(rect.left())
        } else {
            x.min(rect.right() - w)
        };
        Rect::from_min_size(Pos2::new(x0, y), Vec2::new(w, h))
    };

    // Hit-test draggable markers: 0 = START, 1 = LOOP_S, 2 = LOOP_E, 3 = background pan
    let hit_marker = |pos: Pos2| -> Option<u8> {
        let markers = [(0u8, 0usize, cur_start), (1u8, 1usize, cur_ls), (2u8, 2usize, cur_le)];
        // 1. Check colored flag tags first (unambiguous even when START == LOOP_S == 0)
        for &(id, row, idx) in &markers {
            let mx = x_of(idx);
            if mx >= rect.left() - 2.0 && mx <= rect.right() + 2.0 {
                if marker_flag_rect(row, mx).expand(2.0).contains(pos) {
                    return Some(id);
                }
            }
        }
        // 2. Fallback to vertical line proximity (±7px)
        let mut best: Option<(u8, f32)> = None;
        for &(id, _, idx) in &markers {
            let mx = x_of(idx);
            let dist = (pos.x - mx).abs();
            if dist <= 7.0 && best.map(|(_, bd)| dist < bd).unwrap_or(true) {
                best = Some((id, dist));
            }
        }
        best.map(|(id, _)| id)
    };

    let (primary_pressed, primary_down, press_origin) = ui.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.pointer.press_origin(),
        )
    });
    if (primary_pressed && resp.is_pointer_button_down_on())
        || (resp.drag_started() && wave_drag.is_none())
    {
        if let Some(pos) = press_origin.or_else(|| resp.interact_pointer_pos()) {
            *wave_drag = hit_marker(pos).or(if *wave_zoom > 1.0 { Some(3) } else { None });
        }
    }
    if primary_down {
        if let Some(mode) = *wave_drag {
            if mode == 3 {
                if resp.dragged() {
                    let dpan = (-resp.drag_delta().x / rect.width().max(1.0)) * span;
                    *wave_pan = (*wave_pan + dpan).clamp(0.0, (1.0 - span).max(0.0));
                }
            } else if let Some(pos) = resp
                .interact_pointer_pos()
                .or_else(|| ui.input(|i| i.pointer.latest_pos()))
            {
                let s_idx = sample_of_x(pos.x);
                let max_u32 = total_samples as u32;
                match mode {
                    0 => {
                        let next = s_idx.min(max_u32.saturating_sub(1));
                        if next != sample.start {
                            sample.start = next;
                            changed = true;
                        }
                    }
                    1 => {
                        let next = s_idx.min(sample.loop_end.saturating_sub(1));
                        if next != sample.loop_start {
                            sample.loop_start = next;
                            changed = true;
                        }
                    }
                    2 => {
                        let next = s_idx.clamp(sample.loop_start + 1, max_u32);
                        if next != sample.loop_end {
                            sample.loop_end = next;
                            changed = true;
                        }
                    }
                    _ => {}
                }
            }
        }
    } else {
        *wave_drag = None;
    }
    if resp.double_clicked() {
        let on_marker = resp
            .interact_pointer_pos()
            .and_then(|p| hit_marker(p))
            .is_some();
        if !on_marker {
            *wave_zoom = 1.0;
            *wave_pan = 0.0;
            *wave_drag = None;
        }
    }

    // Cursor feedback on hover / drag
    if let Some(mode) = *wave_drag {
        ui.ctx().set_cursor_icon(if mode == 3 {
            egui::CursorIcon::Grabbing
        } else {
            egui::CursorIcon::ResizeHorizontal
        });
    } else if resp.hovered() {
        if let Some(pos) = resp.hover_pos() {
            if hit_marker(pos).is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            } else if *wave_zoom > 1.0 {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
        }
    }

    // Recompute view after any pan/zoom change
    let span = 1.0 / *wave_zoom;
    let view_start = *wave_pan * len_f;
    let view_len = (span * len_f).max(2.0);
    let x_of = |idx: u32| rect.left() + ((idx as f32 - view_start) / view_len) * rect.width();

    // Loop highlight region
    if sample.loop_enabled && sample.loop_end > sample.loop_start {
        let lx0 = x_of(sample.loop_start).clamp(rect.left(), rect.right());
        let lx1 = x_of(sample.loop_end).clamp(rect.left(), rect.right());
        if lx1 > lx0 {
            let lr = Rect::from_min_max(Pos2::new(lx0, rect.top()), Pos2::new(lx1, rect.bottom()));
            p.rect_filled(
                lr,
                CornerRadius::ZERO,
                Color32::from_rgba_unmultiplied(79, 143, 247, 36),
            );
        }
    }

    // Center zero-line
    let mid = rect.center().y;
    let amp = rect.height() * 0.42;
    p.line_segment(
        [Pos2::new(rect.left(), mid), Pos2::new(rect.right(), mid)],
        Stroke::new(0.8_f32, Color32::from_rgb(48, 54, 66)),
    );

    // Waveform rendering: min/max vertical bars when zoomed out, smooth polyline when zoomed in
    let cols = (rect.width() as usize).max(1);
    let wave_col = Color32::from_rgb(220, 226, 238);
    if view_len > cols as f32 * 1.5 {
        for c in 0..cols {
            let s0 = ((view_start + (c as f32 / cols as f32) * view_len).floor() as usize)
                .min(total_samples - 1);
            let s1 = ((view_start + ((c + 1) as f32 / cols as f32) * view_len).ceil() as usize)
                .clamp(s0 + 1, total_samples);
            let mut mn = 1.0f32;
            let mut mx = -1.0f32;
            for &v in &data[s0..s1] {
                if v < mn {
                    mn = v;
                }
                if v > mx {
                    mx = v;
                }
            }
            let x = rect.left() + c as f32;
            let y0 = mid - mx * amp;
            let y1 = (mid - mn * amp).max(y0 + 1.0);
            p.line_segment([Pos2::new(x, y0), Pos2::new(x, y1)], Stroke::new(1.1_f32, wave_col));
        }
    } else {
        let s0 = (view_start.floor() as usize).min(total_samples - 1);
        let s1 = ((view_start + view_len).ceil() as usize).min(total_samples);
        let mut pts = Vec::with_capacity(s1.saturating_sub(s0) + 1);
        for idx in s0..s1 {
            let x = rect.left() + ((idx as f32 - view_start) / view_len) * rect.width();
            pts.push(Pos2::new(x, mid - data[idx] * amp));
        }
        if pts.len() >= 2 {
            p.add(Shape::line(pts.clone(), Stroke::new(1.3_f32, wave_col)));
        }
        if view_len < cols as f32 * 0.25 {
            for pt in pts {
                p.circle_filled(pt, 2.0, ACCENT);
            }
        }
    }

    // Draggable START / LOOP_S / LOOP_E vertical markers
    for (row, (id, pos, col, lbl)) in [
        (0u8, sample.start, SERIES_COLORS[1], "START"),
        (1u8, sample.loop_start, SERIES_COLORS[0], "LOOP_S"),
        (2u8, sample.loop_end, SERIES_COLORS[3], "LOOP_E"),
    ]
    .into_iter()
    .enumerate()
    {
        let x = x_of(pos);
        if x < rect.left() - 2.0 || x > rect.right() + 2.0 {
            continue;
        }
        let active = *wave_drag == Some(id);
        let stroke_w = if active { 2.4_f32 } else { 1.6_f32 };
        p.line_segment(
            [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
            Stroke::new(stroke_w, col),
        );
        let flag = marker_flag_rect(row, x);
        let flag_bg = if active {
            col
        } else {
            Color32::from_rgba_unmultiplied(22, 24, 29, 215)
        };
        let txt_col = if active { Color32::BLACK } else { col };
        p.rect(
            flag,
            CornerRadius::same(2),
            flag_bg,
            Stroke::new(1.0_f32, col),
            StrokeKind::Inside,
        );
        p.text(
            flag.center(),
            Align2::CENTER_CENTER,
            lbl,
            FontId::monospace(8.5),
            txt_col,
        );
    }

    // Subtle viewport overview scrollbar along top edge when zoomed in
    if *wave_zoom > 1.01 {
        let bar_x0 = rect.left() + *wave_pan * rect.width();
        let bar_w = (span * rect.width()).max(14.0);
        p.rect_filled(
            Rect::from_min_size(Pos2::new(bar_x0, rect.top() + 1.0), Vec2::new(bar_w, 2.5)),
            CornerRadius::same(1),
            ACCENT,
        );
    }

    // Bottom-left: Original waveform format metadata; Bottom-right: Packed SRAM format & size
    let src_bit = if sample.is_16bit { "16-bit" } else { "8-bit" };
    let src_rate = if sample.source_rate >= 1000 {
        format!("{:.1} kHz", sample.source_rate as f32 / 1000.0)
    } else {
        format!("{} Hz", sample.source_rate)
    };
    let src_info = format!(
        "SRC: {} · {} · {} · {} smpl",
        sample.name,
        src_bit,
        src_rate,
        sample.sample_count()
    );
    let pack_kb = sample.packed_byte_len() as f32 / 1024.0;
    let pack_bit = if sample.effective_pack_16bit() {
        "16b"
    } else {
        "8b"
    };
    let pack_rate = match sample.pack_rate {
        None => "Orig".to_string(),
        Some(r) => format!("{}k", r / 1000),
    };
    let pack_info = format!("PACK: {pack_bit} · {pack_rate} · {pack_kb:.1} KB");

    let badge_bg = Color32::from_rgba_unmultiplied(22, 24, 29, 200);
    let src_galley = p.layout_no_wrap(src_info, FontId::monospace(9.5), MUTED_COL);
    let src_rect = Rect::from_min_size(
        Pos2::new(rect.left() + 5.0, rect.bottom() - src_galley.size().y - 6.0),
        src_galley.size() + Vec2::new(6.0, 3.0),
    );
    p.rect_filled(src_rect, CornerRadius::same(3), badge_bg);
    p.galley(src_rect.min + Vec2::new(3.0, 1.5), src_galley, MUTED_COL);

    let pack_col = if sample.pack_16bit.is_some() || sample.pack_rate.is_some() {
        ACCENT
    } else {
        MUTED_COL
    };
    let pack_galley = p.layout_no_wrap(pack_info, FontId::monospace(9.5), pack_col);
    let pack_rect = Rect::from_min_size(
        Pos2::new(
            rect.right() - pack_galley.size().x - 11.0,
            rect.bottom() - pack_galley.size().y - 6.0,
        ),
        pack_galley.size() + Vec2::new(6.0, 3.0),
    );
    p.rect_filled(pack_rect, CornerRadius::same(3), badge_bg);
    p.galley(pack_rect.min + Vec2::new(3.0, 1.5), pack_galley, pack_col);
    changed
}

fn draw_lfo_wave_preview(ui: &mut egui::Ui, wf: usize, w: f32, h: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h + 12.0), Sense::click());
    let box_rect = Rect::from_center_size(rect.center(), Vec2::new(w, h));
    let p = ui.painter();
    let border = if resp.hovered() { ACCENT } else { BORDER_COL };
    p.rect(
        box_rect,
        CornerRadius::same(4),
        CARD_BG,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );

    // Subtle center zero line
    let mid_y = box_rect.center().y;
    p.line_segment(
        [
            Pos2::new(box_rect.left() + 4.0, mid_y),
            Pos2::new(box_rect.right() - 4.0, mid_y),
        ],
        Stroke::new(0.8_f32, BORDER_COL),
    );

    let x0 = box_rect.left() + 5.0;
    let w = box_rect.width() - 10.0;
    let amp = box_rect.height() * 0.34;
    let mut pts = Vec::with_capacity(33);
    match wf {
        0 => {
            // Sine
            for i in 0..=32 {
                let t = i as f32 / 32.0;
                let y = mid_y - (t * std::f32::consts::TAU).sin() * amp;
                pts.push(Pos2::new(x0 + t * w, y));
            }
        }
        1 => {
            // Triangle
            for &(tx, ty) in &[(0.0, 0.0), (0.25, 1.0), (0.75, -1.0), (1.0, 0.0)] {
                pts.push(Pos2::new(x0 + tx * w, mid_y - ty * amp));
            }
        }
        2 => {
            // Saw Up
            for &(tx, ty) in &[(0.0, -1.0), (0.98, 1.0), (1.0, -1.0)] {
                pts.push(Pos2::new(x0 + tx * w, mid_y - ty * amp));
            }
        }
        3 => {
            // Saw Down
            for &(tx, ty) in &[(0.0, 1.0), (0.98, -1.0), (1.0, 1.0)] {
                pts.push(Pos2::new(x0 + tx * w, mid_y - ty * amp));
            }
        }
        4 => {
            // Square
            for &(tx, ty) in &[
                (0.0, 1.0),
                (0.5, 1.0),
                (0.5, -1.0),
                (1.0, -1.0),
            ] {
                pts.push(Pos2::new(x0 + tx * w, mid_y - ty * amp));
            }
        }
        _ => {
            // Sample & Hold (stepped)
            let steps = [0.6_f32, -0.4, 0.9, -0.8, 0.2];
            let seg = 1.0 / steps.len() as f32;
            for (i, &val) in steps.iter().enumerate() {
                let a = i as f32 * seg;
                let b = (i + 1) as f32 * seg;
                pts.push(Pos2::new(x0 + a * w, mid_y - val * amp));
                pts.push(Pos2::new(x0 + b * w, mid_y - val * amp));
            }
        }
    }
    p.add(Shape::line(pts, Stroke::new(1.8_f32, ACCENT)));
    resp
}

fn draw_eg_curve(ui: &mut egui::Ui, time: &[u8; 5], level: &[i8; 5], height: f32) {
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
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
                    "PCM {:.1}/256.0 KB · Samples {}/240 · Patches {}/64",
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
        // Left: 64 Patch Slots (each slot has its own Assign / Edit / Clear controls)
        module_frame().show(&mut cols[0], |ui| {
            section_title(ui, "PATCH SLOTS (00–63)");
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("patch_slots_scroll")
                .max_height(380.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for i in 0..PATCH_COUNT {
                        let selected = ui_state.bank_selected_slot == i;
                        let s_tag = match st.packed.patch_to_sample[i] {
                            Some(255) => "NOISE".to_string(),
                            Some(id) => format!("S{id:03}"),
                            None => "—".to_string(),
                        };
                        let lbl = {
                            let pname = st.bank.patches[i]
                                .as_ref()
                                .map(|p| p.name.as_str())
                                .unwrap_or("(Empty)");
                            let fm_tag = if st.packed.slot_mod_hw[i].is_some() {
                                " 2OP"
                            } else {
                                ""
                            };
                            format!("{i:02}: {pname:<17} [{s_tag}]{fm_tag}")
                        };
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if ui
                                .selectable_label(selected, egui::RichText::new(lbl).monospace())
                                .clicked()
                            {
                                ui_state.bank_selected_slot = i;
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    if ui.small_button("Edit").clicked() {
                                        ui_state.bank_selected_slot = i;
                                        if let Some(pi) = st.bank.ensure_slot_in_pool(i) {
                                            ui_state.active_patch = pi;
                                            st.audition_pool_idx = Some(pi);
                                            st.bank.apply_patch_reverb(pi);
                                            *_need_routing = true;
                                            ui_state.tab = ViewTab::Patch;
                                        }
                                    }
                                    ui.push_id(i, |ui| {
                                        dropdown_menu(ui, "Assign", |ui| {
                                            ui.menu_button("From Pool", |ui| {
                                                egui::ScrollArea::vertical()
                                                    .max_height(280.0)
                                                    .show(ui, |ui| {
                                                        let pool_items: Vec<(usize, String)> = st
                                                            .bank
                                                            .pool
                                                            .iter()
                                                            .enumerate()
                                                            .map(|(pi, p)| {
                                                                (pi, format!("{pi:03}: {}", p.name))
                                                            })
                                                            .collect();
                                                        for (pi, plbl) in pool_items {
                                                            if ui.button(plbl).clicked() {
                                                                st.bank.assign_pool_to_slot(i, pi);
                                                                *need_repack = true;
                                                                ui.close_menu();
                                                            }
                                                        }
                                                    });
                                            });
                                            if ui.button("Load .tscpatch...").clicked() {
                                                ui_state.pending_file_req =
                                                    Some(FileRequest::LoadPatch { slot: i });
                                                ui.close_menu();
                                            }
                                            ui.separator();
                                            if ui.button("Clear slot").clicked() {
                                                st.bank.clear_slot(i);
                                                *need_repack = true;
                                                ui.close_menu();
                                            }
                                        });
                                    });
                                },
                            );
                        });
                    }
                });
        });

        // Right: Auto-Packed Sample Table (000..=239; 240..=255 are Built-in Chip ROM)
        module_frame().show(&mut cols[1], |ui| {
            section_title(ui, "PACKED SAMPLE TABLE (000–239)");
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("sample_table_scroll")
                .max_height(380.0)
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

    // Snapshot patch names from PATCH SET for named PROG selection in ROUTING
    let patch_labels: Vec<String> = (0..PATCH_COUNT)
        .map(|i| match &st.bank.patches[i] {
            Some(p) => format!("{i:02}: {}", p.name),
            None => format!("{i:02}: —"),
        })
        .collect();

    // 16 MIDI channels in 2 side-by-side columns (Ch 1-8 | Ch 9-16)
    ui.columns(2, |cols| {
        for (half, col) in cols.iter_mut().enumerate() {
            module_frame().show(col, |ui| {
                ui.set_min_width(ui.available_width());
                egui::Grid::new(format!("midi_grid_{half}"))
                    .striped(true)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        bold_label(ui, "CH", 10.5, MUTED_COL);
                        bold_label(ui, "ON", 10.5, MUTED_COL);
                        bold_label(ui, "MODE", 10.5, MUTED_COL);
                        bold_label(ui, "POLY", 10.5, MUTED_COL);
                        bold_label(ui, "VOICES", 10.5, MUTED_COL);
                        bold_label(ui, "PATCH SET PROG", 10.5, MUTED_COL);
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

                            let mut prog = (cfg.program as usize).min(PATCH_COUNT - 1);
                            synth_combo(format!("routing_prog_{ch}"))
                                .selected_text(&patch_labels[prog])
                                .width(155.0)
                                .show_ui(ui, |ui| {
                                    for (pi, plbl) in patch_labels.iter().enumerate() {
                                        if ui.selectable_value(&mut prog, pi, plbl).changed() {
                                            cfg.program = prog as u8;
                                            *need_routing = true;
                                        }
                                    }
                                });
                            ui.end_row();
                        }
                    });
            });
        }
    });
}
