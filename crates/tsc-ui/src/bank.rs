//! Standalone patch (.tscpatch), patch set (.tscbank), and 256 KB chip SRAM packer.
//!
//! Standalone patches own relative waveform data with no global Sample Table index or
//! SRAM address. Addresses and Sample Table indices (0..=254) are assigned exclusively
//! when packing a `PatchSet` into a `PackedBank`.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tsc_synth::{
    BUILTIN_SAMPLE_START, DataTarget, EgParams, LfoParams, NOISE_SAMPLE, PATCH_COUNT, PATCH_SIZE,
    PATCH_TABLE_SIZE, PCM_SIZE, PCM_TOTAL_SIZE, Patch, SAMPLE_ENTRY_SIZE, SAMPLE_TABLE_SIZE,
    SampleEntry, builtin_sample_entry, fill_builtin_pcm, reg,
};
use crate::ChipSink;

/// Standalone waveform owned by a single patch (relative sample offsets, no SRAM address).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StandaloneSample {
    pub name: String,
    /// Raw PCM bytes: signed 8-bit (`i8`) or little-endian signed 16-bit (`i16`).
    pub pcm: Vec<u8>,
    pub is_16bit: bool,
    pub loop_enabled: bool,
    pub ping_pong: bool,
    /// Relative sample index (0-based).
    pub start: u32,
    /// Relative sample index (0-based).
    pub loop_start: u32,
    /// Exclusive relative sample index.
    pub loop_end: u32,
    /// Original / target sample rate in Hz.
    pub source_rate: u32,
    /// Recorded MIDI root note (default 69 = A4).
    pub root_note: u8,
    /// Fine tuning offset in cents (-100..=100).
    pub fine_cents: i16,
    /// Non-destructive target bit depth when packing to chip PCM SRAM (`None` = same as source).
    #[serde(default)]
    pub pack_16bit: Option<bool>,
    /// Non-destructive target sample rate in Hz when packing to chip PCM SRAM (`None` = original).
    #[serde(default)]
    pub pack_rate: Option<u32>,
}

impl StandaloneSample {
    pub fn sample_count(&self) -> u32 {
        if self.is_16bit {
            (self.pcm.len() / 2) as u32
        } else {
            self.pcm.len() as u32
        }
    }

    pub fn computed_rate(&self) -> u32 {
        let semitone_diff = (69.0 - self.root_note as f64) * 100.0 - self.fine_cents as f64;
        let r = (self.source_rate as f64) * 2.0f64.powf(semitone_diff / 1200.0);
        r.round().clamp(1.0, 16_777_215.0) as u32
    }

    pub fn flags(&self) -> u8 {
        let mut f = 0u8;
        if self.loop_enabled {
            f |= SampleEntry::FLAG_LOOP;
        }
        if self.ping_pong {
            f |= SampleEntry::FLAG_PING_PONG;
        }
        if self.is_16bit {
            f |= SampleEntry::FLAG_16BIT;
        }
        f
    }

    pub fn effective_pack_16bit(&self) -> bool {
        self.pack_16bit.unwrap_or(self.is_16bit)
    }

    pub fn effective_pack_rate(&self) -> u32 {
        self.pack_rate.unwrap_or(self.source_rate)
    }

    /// Estimated byte size in chip PCM SRAM after applying non-destructive pack settings.
    pub fn packed_byte_len(&self) -> usize {
        let src_len = self.sample_count() as f64;
        let target_rate = self.effective_pack_rate();
        let dst_len = if target_rate == self.source_rate || self.source_rate == 0 {
            self.sample_count() as usize
        } else {
            (src_len * (target_rate as f64) / (self.source_rate as f64))
                .round()
                .max(2.0) as usize
        };
        if self.effective_pack_16bit() {
            dst_len * 2
        } else {
            dst_len
        }
    }

    /// Non-destructively materialize the sample in its target pack format (rate + bit depth).
    pub fn materialize_for_pack(&self) -> Self {
        let target_16 = self.effective_pack_16bit();
        let target_rate = self.effective_pack_rate();
        let mut out = self.clone();
        if target_rate != out.source_rate && target_rate > 0 {
            crate::wav::resample(&mut out, target_rate);
        }
        if target_16 != out.is_16bit {
            crate::wav::convert_bit_depth(&mut out, target_16);
        }
        out.pack_16bit = None;
        out.pack_rate = None;
        out
    }

    /// Built-in 1024-sample 16-bit sine cycle (L0 = 1024, RATE = 450,560 Hz at A4).
    pub fn builtin_sine_1024() -> Self {
        let mut pcm = Vec::with_capacity(1024 * 2);
        for i in 0..1024 {
            let s = (32000.0 * (2.0 * std::f64::consts::PI * (i as f64) / 1024.0).sin()).round()
                as i16;
            pcm.extend_from_slice(&s.to_le_bytes());
        }
        Self {
            name: "Sine_1024".to_string(),
            pcm,
            is_16bit: true,
            loop_enabled: true,
            ping_pong: false,
            start: 0,
            loop_start: 0,
            loop_end: 1024,
            source_rate: 440 * 1024,
            root_note: 69,
            fine_cents: 0,
            pack_16bit: None,
            pack_rate: None,
        }
    }

    /// Built-in 1024-sample 16-bit sawtooth cycle for rich filtered sounds out of the box.
    pub fn builtin_saw_1024() -> Self {
        let mut pcm = Vec::with_capacity(1024 * 2);
        for i in 0..1024 {
            // Band-limited-ish additive saw (first 24 harmonics)
            let phase = 2.0 * std::f64::consts::PI * (i as f64) / 1024.0;
            let mut acc = 0.0;
            for h in 1..=24 {
                acc += (phase * h as f64).sin() / (h as f64);
            }
            let s = (acc * 18000.0).round().clamp(-32768.0, 32767.0) as i16;
            pcm.extend_from_slice(&s.to_le_bytes());
        }
        Self {
            name: "Saw_1024".to_string(),
            pcm,
            is_16bit: true,
            loop_enabled: true,
            ping_pong: false,
            start: 0,
            loop_start: 0,
            loop_end: 1024,
            source_rate: 440 * 1024,
            root_note: 69,
            fine_cents: 0,
            pack_16bit: None,
            pack_rate: None,
        }
    }
}

/// Returns decoded `f32` preview samples (`-1.0..1.0`) for built-in chip ROM waveforms `240..=254`.
pub fn builtin_waveform_preview_f32(snum: u8) -> Option<(Vec<f32>, bool, u32)> {
    let entry = builtin_sample_entry(snum)?;
    let mut pcm = vec![0u8; PCM_TOTAL_SIZE];
    fill_builtin_pcm(&mut pcm);
    let start = entry.start as usize;
    let end = entry.loop_end as usize;
    if entry.is_16bit() {
        let mut out = Vec::with_capacity((end - start) / 2);
        for chunk in pcm[start..end].chunks_exact(2) {
            let s = i16::from_le_bytes([chunk[0], chunk[1]]);
            out.push(s as f32 / 32768.0);
        }
        Some((out, true, entry.rate))
    } else {
        let mut out = Vec::with_capacity(end - start);
        for &b in &pcm[start..end] {
            out.push((b as i8) as f32 / 128.0);
        }
        Some((out, false, entry.rate))
    }
}

/// Self-contained FM modulator operator embedded inside a 2-op `StandalonePatch`.
/// Holds its own synthesis parameters, waveform, and pitch offset relative to the carrier,
/// with no dependency on global Patch Set slot indices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FmModulator {
    /// Modulator pitch offset in 1/256 semitones (0 = x1, 3072 = x2, 4869 = x3, 6144 = x4).
    pub pitch_offset: i16,
    #[serde(default)]
    pub builtin_sample: Option<u8>,
    #[serde(default)]
    pub use_noise: bool,
    pub params: PatchParams,
    pub sample: Option<StandaloneSample>,
}

impl FmModulator {
    pub fn effective_builtin(&self) -> Option<u8> {
        self.builtin_sample
            .or(if self.use_noise { Some(NOISE_SAMPLE) } else { None })
    }

    pub fn default_sine() -> Self {
        let mut params = PatchParams {
            level: 24,
            send: 0,
            ..PatchParams::default()
        };
        params.eg_time[0] = [0, 4, 46, 60, 32];
        params.eg_level[0] = [0, 127, 64, 32, 0];
        Self {
            pitch_offset: 0,
            builtin_sample: Some(240), // Built-in ROM Sine (FM, 0 KB user SRAM)
            use_noise: false,
            params,
            sample: None,
        }
    }
}

impl Default for FmModulator {
    fn default() -> Self {
        Self::default_sine()
    }
}

/// All hardware patch synthesis parameters except the packed `SAMPLE` index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchParams {
    pub level: u8,
    pub filter_cutoff: u16,
    pub filter_mode: u8,
    pub filter_keytrack: i8,
    pub filter_reso: u8,
    pub pan: i8,
    pub send: u8,
    pub porta_time: u8,
    pub porta_mode: u8,
    pub lfo_mode: u8,
    pub lfo_rate: u8,
    pub lfo_amp: u8,
    pub lfo_pitch_depth: u8,
    pub lfo_amp_depth: u8,
    pub eg_time: [[u8; 5]; 3],
    pub eg_level: [[i8; 5]; 3],
    pub eg_ks: [u8; 3],
    pub slot_eg: [u8; 8],
    pub slot_dest: [u8; 8],
    pub slot_depth: [i8; 8],
}

impl Default for PatchParams {
    fn default() -> Self {
        let mut slot_eg = [3u8; 8];
        let mut slot_dest = [0u8; 8];
        let mut slot_depth = [0i8; 8];
        slot_eg[0] = 0;
        slot_dest[0] = 1; // Volume EG0
        slot_depth[0] = 127;

        Self {
            level: 8,
            filter_cutoff: 100 * 256,
            filter_mode: 0,
            filter_keytrack: 0,
            filter_reso: 0,
            pan: 0,
            send: 32,
            porta_time: 0,
            porta_mode: 0,
            lfo_mode: 1 << 3, // Sine, key sync
            lfo_rate: 84,
            lfo_amp: 0,
            lfo_pitch_depth: 8,
            lfo_amp_depth: 0,
            eg_time: [[0, 6, 40, 60, 36], [0, 12, 48, 64, 40], [0, 0, 0, 0, 0]],
            eg_level: [
                [0, 127, 100, 96, 0],
                [0, 127, 64, 40, 0],
                [0, 0, 0, 0, 0],
            ],
            eg_ks: [0, 0, 0],
            slot_eg,
            slot_dest,
            slot_depth,
        }
    }
}

impl PatchParams {
    pub fn to_chip_patch(&self, sample_idx: u8) -> Patch {
        let mut eg = [EgParams::default(); 3];
        for (i, slot) in eg.iter_mut().enumerate() {
            *slot = EgParams {
                time: self.eg_time[i],
                level: self.eg_level[i],
                ks: self.eg_ks[i].min(3),
            };
        }
        let mut slots = [tsc_synth::registers::Slot::default(); 8];
        for (i, slot) in slots.iter_mut().enumerate() {
            *slot = tsc_synth::registers::Slot {
                eg: self.slot_eg[i].min(3),
                dest: self.slot_dest[i],
                depth: self.slot_depth[i],
            };
        }
        Patch {
            sample: sample_idx,
            level: self.level.min(127),
            filter_cutoff: self.filter_cutoff,
            filter_mode: self.filter_mode,
            filter_keytrack: self.filter_keytrack,
            filter_reso: self.filter_reso.min(127),
            pan: self.pan.clamp(-64, 63),
            send: self.send.min(127),
            porta_time: self.porta_time.min(127),
            porta_mode: self.porta_mode,
            lfo: LfoParams {
                mode: self.lfo_mode,
                rate: self.lfo_rate.min(127),
                amp: self.lfo_amp.min(127),
                pitch_depth: self.lfo_pitch_depth.min(127),
                amp_depth: self.lfo_amp_depth.min(127),
            },
            eg,
            slots,
        }
    }
}

/// Per-patch saved reverb settings applied to the global FDN reverb when selected in `PATCH`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchReverb {
    pub level: u8,
    pub time: u8,
    pub damp: u8,
    pub predly: u8,
}

impl Default for PatchReverb {
    fn default() -> Self {
        Self {
            level: 72,
            time: 64,
            damp: 32,
            predly: 16,
        }
    }
}

/// Standalone VST patch (`.tscpatch`), completely independent of any global SRAM or Patch Set layout.
/// May be 1-op (`fm_mod: None`) or 2-op FM (`fm_mod: Some(...)` with embedded modulator operator).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandalonePatch {
    pub name: String,
    #[serde(default)]
    pub builtin_sample: Option<u8>,
    #[serde(default)]
    pub use_noise: bool,
    pub params: PatchParams,
    pub sample: Option<StandaloneSample>,
    #[serde(default)]
    pub fm_mod: Option<FmModulator>,
    #[serde(default)]
    pub reverb: PatchReverb,
}

impl StandalonePatch {
    pub fn effective_builtin(&self) -> Option<u8> {
        self.builtin_sample
            .or(if self.use_noise { Some(NOISE_SAMPLE) } else { None })
    }

    pub fn default_sine(name: &str) -> Self {
        Self {
            name: name.to_string(),
            builtin_sample: None,
            use_noise: false,
            params: PatchParams::default(),
            sample: Some(StandaloneSample::builtin_sine_1024()),
            fm_mod: None,
            reverb: PatchReverb::default(),
        }
    }

    pub fn default_saw_pad() -> Self {
        let mut params = PatchParams {
            level: 12,
            filter_mode: 1, // LP
            filter_cutoff: 72 * 256,
            filter_keytrack: 32,
            filter_reso: 28,
            send: 72,
            ..PatchParams::default()
        };
        params.eg_time[0] = [0, 44, 52, 60, 56];
        params.eg_level[0] = [0, 127, 110, 100, 0];
        params.slot_eg[1] = 1;
        params.slot_dest[1] = 3; // Cutoff
        params.slot_depth[1] = 40;
        Self {
            name: "Warm Pad".to_string(),
            builtin_sample: None,
            use_noise: false,
            params,
            sample: Some(StandaloneSample::builtin_saw_1024()),
            fm_mod: None,
            reverb: PatchReverb::default(),
        }
    }

    pub fn default_noise() -> Self {
        let mut params = PatchParams {
            level: 14,
            filter_mode: 2, // BP
            filter_cutoff: 80 * 256,
            filter_reso: 64,
            ..PatchParams::default()
        };
        params.eg_time[0] = [0, 2, 36, 48, 30];
        params.eg_level[0] = [0, 127, 40, 0, 0];
        Self {
            name: "Noise Perc".to_string(),
            builtin_sample: Some(NOISE_SAMPLE),
            use_noise: true,
            params,
            sample: None,
            fm_mod: None,
            reverb: PatchReverb::default(),
        }
    }
}

/// Static allocation config for one MIDI channel (1..=16).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MidiChannelConfig {
    pub enabled: bool,
    pub fm_2op: bool,
    pub polyphony: u8,
    pub program: u8,
}

impl Default for MidiChannelConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            fm_2op: false,
            polyphony: 1,
            program: 0,
        }
    }
}

/// Song / cartridge Patch Set (`.tscbank`) holding an unlimited Patch Pool (`pool`),
/// up to 64 hardware Patch Set slots (`patches`), and global MIDI routing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PatchSet {
    /// Unlimited library/pool of standalone patches editable in the `PATCH` tab.
    #[serde(default)]
    pub pool: Vec<StandalonePatch>,
    /// Optional link from each of the 64 hardware `PATCH SET` slots to an index in `pool`.
    #[serde(default)]
    pub slot_refs: Vec<Option<usize>>,
    /// The 64 hardware `PATCH SET` slots packed into the chip's 64-entry Patch Table.
    pub patches: Vec<Option<StandalonePatch>>,
    pub master_vol: u8,
    pub rev_level: u8,
    pub rev_time: u8,
    pub rev_damp: u8,
    pub rev_predly: u8,
    pub midi_channels: [MidiChannelConfig; 16],
}

impl Default for PatchSet {
    fn default() -> Self {
        Self::default_bank()
    }
}

impl PatchSet {
    pub fn default_bank() -> Self {
        let pool = crate::presets::factory_patches();
        let mut patches: Vec<Option<StandalonePatch>> = vec![None; PATCH_COUNT];
        let mut slot_refs: Vec<Option<usize>> = vec![None; PATCH_COUNT];
        for (i, p) in pool.iter().enumerate() {
            if i < PATCH_COUNT {
                patches[i] = Some(p.clone());
                slot_refs[i] = Some(i);
            }
        }

        let mut midi_channels = [MidiChannelConfig::default(); 16];
        // Ch 1: FM E.Piano (FM 2-op x 2 poly = 4 voices)
        midi_channels[0] = MidiChannelConfig {
            enabled: true,
            fm_2op: true,
            polyphony: 2,
            program: 0,
        };
        // Ch 2: Warm Saw Pad (Normal x 4 poly = 4 voices)
        midi_channels[1] = MidiChannelConfig {
            enabled: true,
            fm_2op: false,
            polyphony: 4,
            program: 6,
        };
        // Ch 3: NES Pulse 25% (Normal x 2 poly = 2 voices)
        midi_channels[2] = MidiChannelConfig {
            enabled: true,
            fm_2op: false,
            polyphony: 2,
            program: 3,
        };
        // Ch 4: Sub Triangle Bass (Normal x 1 poly = 1 voice)
        midi_channels[3] = MidiChannelConfig {
            enabled: true,
            fm_2op: false,
            polyphony: 1,
            program: 5,
        };
        // Ch 5..7: Kick / Snare / HiHat (3 voices; 2 voices left for SFX)
        midi_channels[4] = MidiChannelConfig {
            enabled: true,
            fm_2op: false,
            polyphony: 1,
            program: 11,
        };
        midi_channels[5] = MidiChannelConfig {
            enabled: true,
            fm_2op: false,
            polyphony: 1,
            program: 12,
        };
        midi_channels[6] = MidiChannelConfig {
            enabled: true,
            fm_2op: false,
            polyphony: 1,
            program: 13,
        };

        Self {
            pool,
            slot_refs,
            patches,
            master_vol: 127,
            rev_level: 72,
            rev_time: 64,
            rev_damp: 32,
            rev_predly: 16,
            midi_channels,
        }
    }

    /// Ensures `pool` and `slot_refs` are initialized (e.g. after deserializing a legacy `.tscbank`).
    pub fn ensure_pool_initialized(&mut self) {
        if self.patches.len() < PATCH_COUNT {
            self.patches.resize(PATCH_COUNT, None);
        }
        if self.slot_refs.len() < PATCH_COUNT {
            self.slot_refs.resize(PATCH_COUNT, None);
        }
        if self.pool.is_empty() {
            for i in 0..PATCH_COUNT {
                if let Some(p) = &self.patches[i] {
                    let idx = self.pool.len();
                    self.pool.push(p.clone());
                    self.slot_refs[i] = Some(idx);
                }
            }
            if self.pool.is_empty() {
                self.pool.push(StandalonePatch::default_sine("Init 00"));
            }
        }
    }

    /// Applies the saved reverb settings of `pool[pool_idx]` to the global FDN reverb registers.
    pub fn apply_patch_reverb(&mut self, pool_idx: usize) {
        if let Some(p) = self.pool.get(pool_idx) {
            self.rev_level = p.reverb.level;
            self.rev_time = p.reverb.time;
            self.rev_damp = p.reverb.damp;
            self.rev_predly = p.reverb.predly;
        }
    }

    /// Propagates edits to `pool[pool_idx]` into every `PATCH SET` slot referencing it.
    pub fn sync_pool_to_slots(&mut self, pool_idx: usize) {
        let Some(p) = self.pool.get(pool_idx).cloned() else {
            return;
        };
        if self.slot_refs.len() < PATCH_COUNT {
            self.slot_refs.resize(PATCH_COUNT, None);
        }
        for s in 0..PATCH_COUNT {
            if self.slot_refs[s] == Some(pool_idx) {
                self.patches[s] = Some(p.clone());
            }
        }
    }

    /// Assigns `pool[pool_idx]` to hardware `PATCH SET` slot `0..64`.
    pub fn assign_pool_to_slot(&mut self, slot: usize, pool_idx: usize) {
        if slot >= PATCH_COUNT {
            return;
        }
        if let Some(p) = self.pool.get(pool_idx).cloned() {
            if self.slot_refs.len() < PATCH_COUNT {
                self.slot_refs.resize(PATCH_COUNT, None);
            }
            self.patches[slot] = Some(p);
            self.slot_refs[slot] = Some(pool_idx);
        }
    }

    /// Clears hardware `PATCH SET` slot `0..64`.
    pub fn clear_slot(&mut self, slot: usize) {
        if slot >= PATCH_COUNT {
            return;
        }
        if self.slot_refs.len() < PATCH_COUNT {
            self.slot_refs.resize(PATCH_COUNT, None);
        }
        self.patches[slot] = None;
        self.slot_refs[slot] = None;
    }

    /// Appends a new patch to the unlimited pool and returns its index.
    pub fn add_to_pool(&mut self, patch: StandalonePatch) -> usize {
        let idx = self.pool.len();
        self.pool.push(patch);
        idx
    }

    /// Removes `pool[pool_idx]` (keeping at least 1 patch in pool) and updates `slot_refs`.
    pub fn remove_from_pool(&mut self, pool_idx: usize) {
        if self.pool.len() <= 1 || pool_idx >= self.pool.len() {
            return;
        }
        self.pool.remove(pool_idx);
        for r in &mut self.slot_refs {
            match *r {
                Some(idx) if idx == pool_idx => *r = None,
                Some(idx) if idx > pool_idx => *r = Some(idx - 1),
                _ => {}
            }
        }
    }

    /// Returns the first `PATCH SET` slot (`0..64`) currently referencing `pool_idx`, if any.
    pub fn find_slot_for_pool(&self, pool_idx: usize) -> Option<usize> {
        self.slot_refs
            .iter()
            .take(PATCH_COUNT)
            .position(|r| *r == Some(pool_idx))
    }

    /// Ensures `patches[slot]` exists in `pool` and returns its `pool` index (for `Edit` in `PATCH SET`).
    pub fn ensure_slot_in_pool(&mut self, slot: usize) -> Option<usize> {
        if slot >= PATCH_COUNT {
            return None;
        }
        if self.slot_refs.len() < PATCH_COUNT {
            self.slot_refs.resize(PATCH_COUNT, None);
        }
        if let Some(pi) = self.slot_refs[slot] {
            if pi < self.pool.len() {
                return Some(pi);
            }
        }
        let p = self.patches[slot].clone()?;
        let pi = self.add_to_pool(p);
        self.slot_refs[slot] = Some(pi);
        Some(pi)
    }

    /// Computes contiguous hardware voice assignments `(start_voice, count)` for each MIDI ch.
    pub fn compute_voice_ranges(&self) -> ([Option<(usize, usize)>; 16], usize) {
        let mut ranges = [None; 16];
        let mut cursor = 0usize;
        for (i, ch) in self.midi_channels.iter().enumerate() {
            if !ch.enabled {
                continue;
            }
            let per_note = if ch.fm_2op { 2 } else { 1 };
            let needed = (ch.polyphony.max(1) as usize) * per_note;
            if cursor + needed <= tsc_synth::NUM_VOICES {
                ranges[i] = Some((cursor, needed));
                cursor += needed;
            }
        }
        (ranges, cursor)
    }

    pub fn pack(&self) -> PackedBank {
        self.pack_with_audition(None)
    }

    /// Packs up to 64 `PATCH SET` slots into the hardware 256 KB PCM buffer,
    /// Sample Table (`0..=239`, `240..=255` built-in ROM), and 64×65 B Patch Table.
    /// If `audition_pool_idx` points to a pool patch not yet assigned to any `PATCH SET` slot,
    /// also packs it into an ephemeral audition slot for live keyboard preview in `PATCH`.
    pub fn pack_with_audition(&self, audition_pool_idx: Option<usize>) -> PackedBank {
        #[derive(PartialEq, Eq, Hash)]
        struct SampleKey {
            pcm: Vec<u8>,
            flags: u8,
            start: u32,
            loop_start: u32,
            loop_end: u32,
            rate: u32,
        }

        let mut pcm = Vec::<u8>::new();
        let mut sample_table = vec![0u8; SAMPLE_TABLE_SIZE];
        let mut patch_table = vec![0u8; PATCH_TABLE_SIZE];
        let mut samples = Vec::<PackedSampleInfo>::new();
        let mut dedup: HashMap<SampleKey, u8> = HashMap::new();
        let mut pcm_dedup: HashMap<(Vec<u8>, bool), usize> = HashMap::new();
        let mut patch_to_sample = [None; PATCH_COUNT];
        let mut slot_carrier_hw = [None; PATCH_COUNT];
        let mut slot_mod_hw = [None; PATCH_COUNT];
        let mut next_hw_patch = 0usize;
        let mut overflow_pcm = false;
        let mut overflow_samples = false;
        let mut overflow_patches = false;

        let mut pack_sample = |builtin_id: Option<u8>,
                               smpl_opt: Option<&StandaloneSample>,
                               ref_slot: u8|
         -> u8 {
            if let Some(id) = builtin_id {
                return id;
            }
            let Some(raw_smpl) = smpl_opt else {
                return 0;
            };
            let smpl = raw_smpl.materialize_for_pack();
            let rate = smpl.computed_rate();
            let flags = smpl.flags();
            let key = SampleKey {
                pcm: smpl.pcm.clone(),
                flags,
                start: smpl.start,
                loop_start: smpl.loop_start,
                loop_end: smpl.loop_end,
                rate,
            };
            if let Some(&existing_id) = dedup.get(&key) {
                let refs = &mut samples[existing_id as usize].ref_patches;
                if !refs.contains(&ref_slot) {
                    refs.push(ref_slot);
                }
                existing_id
            } else if samples.len() >= BUILTIN_SAMPLE_START as usize {
                overflow_samples = true;
                0
            } else {
                let pcm_key = (smpl.pcm.clone(), smpl.is_16bit);
                let base_offset = if let Some(&existing_off) = pcm_dedup.get(&pcm_key) {
                    existing_off
                } else {
                    if smpl.is_16bit && (pcm.len() & 1) != 0 {
                        pcm.push(0);
                    }
                    let off = pcm.len();
                    if off + smpl.pcm.len() > PCM_SIZE {
                        overflow_pcm = true;
                        return 0;
                    }
                    pcm.extend_from_slice(&smpl.pcm);
                    pcm_dedup.insert(pcm_key, off);
                    off
                };

                let id = samples.len() as u8;
                let shift = if smpl.is_16bit { 1 } else { 0 };
                let entry = SampleEntry {
                    start: (base_offset as u32) + (smpl.start << shift),
                    loop_start: (base_offset as u32) + (smpl.loop_start << shift),
                    loop_end: (base_offset as u32) + (smpl.loop_end << shift),
                    rate,
                    flags,
                };
                let t_off = (id as usize) * SAMPLE_ENTRY_SIZE;
                sample_table[t_off..t_off + SAMPLE_ENTRY_SIZE]
                    .copy_from_slice(&entry.to_bytes());

                samples.push(PackedSampleInfo {
                    id,
                    name: smpl.name.clone(),
                    sram_offset: base_offset as u32,
                    byte_len: smpl.pcm.len() as u32,
                    is_16bit: smpl.is_16bit,
                    rate,
                    ref_patches: vec![ref_slot],
                });
                dedup.insert(key, id);
                id
            }
        };

        for (slot_idx, slot) in self.patches.iter().take(PATCH_COUNT).enumerate() {
            let Some(patch) = slot else {
                continue;
            };
            let car_sample_idx =
                pack_sample(patch.effective_builtin(), patch.sample.as_ref(), slot_idx as u8);
            patch_to_sample[slot_idx] = Some(car_sample_idx);

            if next_hw_patch < PATCH_COUNT {
                let hw_idx = next_hw_patch;
                next_hw_patch += 1;
                slot_carrier_hw[slot_idx] = Some(hw_idx as u8);
                let chip_patch = patch.params.to_chip_patch(car_sample_idx);
                let p_off = hw_idx * PATCH_SIZE;
                patch_table[p_off..p_off + PATCH_SIZE].copy_from_slice(&chip_patch.to_bytes());
            } else {
                overflow_patches = true;
            }

            if let Some(fm_mod) = &patch.fm_mod {
                let mod_sample_idx = pack_sample(
                    fm_mod.effective_builtin(),
                    fm_mod.sample.as_ref(),
                    slot_idx as u8,
                );
                if next_hw_patch < PATCH_COUNT {
                    let hw_idx = next_hw_patch;
                    next_hw_patch += 1;
                    slot_mod_hw[slot_idx] = Some(hw_idx as u8);
                    let chip_patch = fm_mod.params.to_chip_patch(mod_sample_idx);
                    let p_off = hw_idx * PATCH_SIZE;
                    patch_table[p_off..p_off + PATCH_SIZE]
                        .copy_from_slice(&chip_patch.to_bytes());
                } else {
                    overflow_patches = true;
                }
            }
        }

        let used_patches = next_hw_patch;

        // Optional audition patch for editing pool patches not yet assigned to any PATCH SET slot
        let mut audition_carrier_hw: Option<u8> = None;
        let mut audition_mod_hw: Option<u8> = None;
        let mut audition_fm_offset: i16 = 0;
        if let Some(pi) = audition_pool_idx {
            if self.find_slot_for_pool(pi).is_none() {
                if let Some(patch) = self.pool.get(pi) {
                    let car_s = pack_sample(patch.effective_builtin(), patch.sample.as_ref(), 63);
                    let car_hw = if next_hw_patch < PATCH_COUNT {
                        let h = next_hw_patch;
                        next_hw_patch += 1;
                        h
                    } else {
                        PATCH_COUNT - 1
                    };
                    let chip_patch = patch.params.to_chip_patch(car_s);
                    let p_off = car_hw * PATCH_SIZE;
                    patch_table[p_off..p_off + PATCH_SIZE].copy_from_slice(&chip_patch.to_bytes());
                    audition_carrier_hw = Some(car_hw as u8);

                    if let Some(fm_mod) = &patch.fm_mod {
                        let mod_s =
                            pack_sample(fm_mod.effective_builtin(), fm_mod.sample.as_ref(), 63);
                        let mod_hw = if next_hw_patch < PATCH_COUNT {
                            next_hw_patch
                        } else {
                            PATCH_COUNT - 2
                        };
                        let chip_patch = fm_mod.params.to_chip_patch(mod_s);
                        let p_off = mod_hw * PATCH_SIZE;
                        patch_table[p_off..p_off + PATCH_SIZE]
                            .copy_from_slice(&chip_patch.to_bytes());
                        audition_mod_hw = Some(mod_hw as u8);
                        audition_fm_offset = fm_mod.pitch_offset;
                    }
                }
            }
        }

        let used_pcm_bytes = pcm.len();
        let used_samples = samples.len();

        PackedBank {
            pcm,
            sample_table,
            patch_table,
            samples,
            patch_to_sample,
            slot_carrier_hw,
            slot_mod_hw,
            audition_carrier_hw,
            audition_mod_hw,
            audition_fm_offset,
            used_pcm_bytes,
            used_samples,
            used_patches,
            overflow_pcm,
            overflow_samples,
            overflow_patches,
        }
    }

    /// Exports this `PatchSet` as a packed M-VAVE FM-1 `TSC16.BNK` binary image
    /// matching `fm1/tsc16/tsc_bank.h` (`TSCB` v1 format, max 272,384 bytes).
    pub fn to_fm1_bnk_bytes(&self) -> (Vec<u8>, PackedBank) {
        const META_OFF: usize = 0x0040;
        const PTBL_OFF: usize = 0x0440;
        const STBL_OFF: usize = 0x1480;
        const PCM_OFF: usize = 0x2480;
        const MAX_PCM: usize = 262_144;

        let packed = self.pack();
        let pcm_len = packed.used_pcm_bytes.min(MAX_PCM);
        let raw_len = PCM_OFF + pcm_len;
        // Pad to 512-byte FAT12 sector boundary
        let total_len = (raw_len + 511) & !511;
        let mut out = vec![0u8; total_len];

        // Track which hardware patch slots (0..64) are occupied by carriers or modulators
        let mut used_slot = [false; PATCH_COUNT];
        for (i, slot) in self.patches.iter().take(PATCH_COUNT).enumerate() {
            if slot.is_some() {
                used_slot[i] = true;
            }
        }

        // Default init sine patch bytes for empty slots
        let default_hw = PatchParams::default().to_chip_patch(240).to_bytes();

        // Populate 64 x 16 B Patch Meta and 64 x 65 B Hardware Patch Table
        for i in 0..PATCH_COUNT {
            let meta_off = META_OFF + i * 16;
            let p_off = PTBL_OFF + i * PATCH_SIZE;

            if let Some(Some(patch)) = self.patches.get(i) {
                // Name: up to 11 ASCII bytes + NUL
                let name_bytes: Vec<u8> = patch
                    .name
                    .bytes()
                    .map(|b| if (0x20..=0x7E).contains(&b) { b } else { b' ' })
                    .take(11)
                    .collect();
                out[meta_off..meta_off + name_bytes.len()].copy_from_slice(&name_bytes);

                // Carrier hardware patch at bank_patches[i]
                if let Some(hw_c) = packed.slot_carrier_hw[i] {
                    let src = (hw_c as usize) * PATCH_SIZE;
                    out[p_off..p_off + PATCH_SIZE]
                        .copy_from_slice(&packed.patch_table[src..src + PATCH_SIZE]);
                } else {
                    out[p_off..p_off + PATCH_SIZE].copy_from_slice(&default_hw);
                }

                let smp = out[p_off];
                let flags: u8 = if smp == NOISE_SAMPLE {
                    0x08
                } else if smp >= BUILTIN_SAMPLE_START {
                    0x01
                } else {
                    0x02
                };

                // Optional FM modulator
                let mut fm_link = 0u8;
                let mut fm_ratio = 0i8;
                let mut mod_slot = ((i + 32) & 63) as u8;
                if let (Some(fm_mod), Some(hw_m)) = (&patch.fm_mod, packed.slot_mod_hw[i]) {
                    // Allocate a free slot for modulator (prefer (i + 32) & 63, else scan 63..=0)
                    let pref = (i + 32) & 63;
                    let chosen = if !used_slot[pref] {
                        Some(pref)
                    } else {
                        (0..PATCH_COUNT).rev().find(|&s| !used_slot[s])
                    };
                    if let Some(ms) = chosen {
                        used_slot[ms] = true;
                        mod_slot = ms as u8;
                        fm_link = 1;
                        fm_ratio = ((fm_mod.pitch_offset as f32) / 256.0)
                            .round()
                            .clamp(-128.0, 127.0) as i8;
                        let src = (hw_m as usize) * PATCH_SIZE;
                        let dst = PTBL_OFF + ms * PATCH_SIZE;
                        out[dst..dst + PATCH_SIZE]
                            .copy_from_slice(&packed.patch_table[src..src + PATCH_SIZE]);
                    }
                }

                out[meta_off + 12] = fm_link;
                out[meta_off + 13] = fm_ratio as u8;
                out[meta_off + 14] = mod_slot;
                out[meta_off + 15] = flags;
            } else {
                // Empty slot: only fill default patch if not later claimed as a modulator
                let name = b"---";
                out[meta_off..meta_off + name.len()].copy_from_slice(name);
                out[meta_off + 14] = ((i + 32) & 63) as u8;
                out[meta_off + 15] = 0x01;
                if !used_slot[i] {
                    out[p_off..p_off + PATCH_SIZE].copy_from_slice(&default_hw);
                }
            }
        }

        // Sample Table (4096 B)
        out[STBL_OFF..STBL_OFF + SAMPLE_TABLE_SIZE].copy_from_slice(&packed.sample_table);

        // Packed User PCM Data
        out[PCM_OFF..PCM_OFF + pcm_len].copy_from_slice(&packed.pcm[..pcm_len]);

        // Header (64 B)
        out[0..4].copy_from_slice(b"TSCB");
        out[4..8].copy_from_slice(&1u32.to_le_bytes());
        out[8..12].copy_from_slice(&(pcm_len as u32).to_le_bytes());
        out[12] = self.rev_level;
        out[13] = self.rev_time;
        out[14] = self.rev_damp;
        out[15] = self.rev_predly;

        // CRC32 over payload (0x0040..raw_len)
        let mut crc: u32 = 0xFFFF_FFFF;
        for &b in &out[META_OFF..raw_len] {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xEDB8_8320u32 & (0u32.wrapping_sub(crc & 1)));
            }
        }
        crc = !crc;
        out[60..64].copy_from_slice(&crc.to_le_bytes());

        (out, packed)
    }
}

/// Metadata for a packed sample inside the 256 KB chip SRAM.
#[derive(Debug, Clone)]
pub struct PackedSampleInfo {
    pub id: u8,
    pub name: String,
    pub sram_offset: u32,
    pub byte_len: u32,
    pub is_16bit: bool,
    pub rate: u32,
    pub ref_patches: Vec<u8>,
}

/// Result of packing a `PatchSet` into hardware SRAM images.
#[derive(Debug, Clone)]
pub struct PackedBank {
    pub pcm: Vec<u8>,
    pub sample_table: Vec<u8>,
    pub patch_table: Vec<u8>,
    pub samples: Vec<PackedSampleInfo>,
    pub patch_to_sample: [Option<u8>; PATCH_COUNT],
    pub slot_carrier_hw: [Option<u8>; PATCH_COUNT],
    pub slot_mod_hw: [Option<u8>; PATCH_COUNT],
    pub audition_carrier_hw: Option<u8>,
    pub audition_mod_hw: Option<u8>,
    pub audition_fm_offset: i16,
    pub used_pcm_bytes: usize,
    pub used_samples: usize,
    pub used_patches: usize,
    pub overflow_pcm: bool,
    pub overflow_samples: bool,
    pub overflow_patches: bool,
}

impl PackedBank {
    /// Uploads PCM, Sample Table, and Patch Table into a `ChipSink` exclusively via
    /// the chip's register data port (`DATA_TGT`, `DATA_ADDR`, `DATA`).
    pub fn upload_to_chip<C: ChipSink>(&self, chip: &mut C) {
        fn write_region<C: ChipSink>(chip: &mut C, target: DataTarget, bytes: &[u8]) {
            chip.write_reg(reg::DATA_TGT, target as u8);
            chip.write_reg(reg::DATA_ADDR_0, 0);
            chip.write_reg(reg::DATA_ADDR_1, 0);
            chip.write_reg(reg::DATA_ADDR_2, 0);
            for &b in bytes {
                chip.write_reg(reg::DATA, b);
            }
        }
        write_region(chip, DataTarget::Pcm, &self.pcm);
        write_region(chip, DataTarget::SampleTable, &self.sample_table);
        write_region(chip, DataTarget::Patch, &self.patch_table);
    }
}
