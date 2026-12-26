//! Virtual Cartridge Expansion Sound Chip (sound block register interface + bit-exact DSP).

use crate::registers::{
    BLOCK_SIZE, DataTarget, NOISE_SAMPLE, NUM_VOICES, PATCH_COUNT, PATCH_SIZE, PATCH_TABLE_SIZE,
    PCM_SIZE, PCM_TOTAL_SIZE, Patch, SAMPLE_ENTRY_SIZE, SAMPLE_TABLE_ENTRIES, SAMPLE_TABLE_SIZE,
    SEQ_SIZE, SampleEntry, builtin_sample_entry, fill_builtin_pcm, reg, soft_clip16,
};
use crate::reverb::Reverb;
use crate::tables::EXPG;
use crate::voice::Voice;

/// Output of one 32-sample synthesis block (48kHz, int16 L/R/Mono).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockOutput {
    pub l: [i16; BLOCK_SIZE],
    pub r: [i16; BLOCK_SIZE],
    pub m: [i16; BLOCK_SIZE],
}

impl Default for BlockOutput {
    fn default() -> Self {
        Self {
            l: [0; BLOCK_SIZE],
            r: [0; BLOCK_SIZE],
            m: [0; BLOCK_SIZE],
        }
    }
}

/// Bit-exact virtual sound chip exposing the sound block register interface (`+$000..=+$1FF`).
#[derive(Debug, Clone)]
pub struct SoundChip {
    // Internal SRAM regions accessible directly via DATA_ADDR / DATA_TGT / DATA
    pcm: Vec<u8>,
    sample_table: Vec<u8>,
    patch_table: Vec<u8>,
    seq_data: Vec<u8>,

    // Sound block status & error
    snd_status: u8,
    snd_errcode: u8,

    // Global synthesis registers
    master_vol: u8,
    rev_level: u8,
    rev_time: u8,
    rev_damp: u8,
    rev_predly: u8,

    // SFX registers & round-robin state
    sfx_ctrl: u8,
    sfx_volpan: u8,
    sfx_group: [u16; 4],
    sfx_group_lo: [u8; 4],
    sfx_rr: [usize; 4],

    // Sequencer registers (playback runs in the RP2350 firmware)
    seq_cmd: u8,
    seq_flags: u8,
    seq_addr_latch: [u8; 2],
    seq_addr: u32,

    // Data port state (direct byte-wise write to PCM / SampleTable / Patch / Seq)
    data_addr: u32,
    data_addr_latch: [u8; 2],
    data_tgt: u8,

    // Mirrored voice registers for immediate side-effect-free read_reg()
    voice_reg_mirror: [[u8; reg::VOICE_STRIDE as usize]; NUM_VOICES],

    // Queued register writes applied in arrival order at the start of each block
    event_queue: Vec<(u16, u8)>,

    // 16 voices & 24kHz FDN reverb
    voices: Vec<Voice>,
    reverb: Reverb,

    // Synth core telemetry (updated at end of each 32-sample block; zero read side effects)
    voice_active_mask: u16,
    master_peak_l: u8,
    master_peak_r: u8,
    master_peak_m: u8,
    scope_seq: u8,
    telem_tick: u8,
    voice_peak: [u8; NUM_VOICES],
    voice_meter: [u8; NUM_VOICES],
    voice_trig_seq: [u8; NUM_VOICES],
    scope_wave: [u8; 64],
}

impl Default for SoundChip {
    fn default() -> Self {
        Self::new()
    }
}

impl SoundChip {
    /// Creates a new virtual sound chip initialized to spec reset values.
    pub fn new() -> Self {
        let mut voices = Vec::with_capacity(NUM_VOICES);
        for i in 0..NUM_VOICES {
            voices.push(Voice::new(i));
        }
        let mut voice_reg_mirror = [[0u8; reg::VOICE_STRIDE as usize]; NUM_VOICES];
        for m in &mut voice_reg_mirror {
            m[reg::voice::VOLUME as usize] = 127;
            m[reg::voice::SEND as usize] = 127;
        }
        let mut pcm = vec![0u8; PCM_TOTAL_SIZE];
        fill_builtin_pcm(&mut pcm);
        Self {
            pcm,
            sample_table: vec![0u8; SAMPLE_TABLE_SIZE],
            patch_table: vec![0u8; PATCH_TABLE_SIZE],
            seq_data: vec![0u8; SEQ_SIZE],

            snd_status: 0,
            snd_errcode: 0,

            master_vol: 127,
            rev_level: 0,
            rev_time: 0,
            rev_damp: 0,
            rev_predly: 0,

            sfx_ctrl: 0,
            sfx_volpan: 0,
            sfx_group: [0; 4],
            sfx_group_lo: [0; 4],
            sfx_rr: [0; 4],

            seq_cmd: 0,
            seq_flags: 0,
            seq_addr_latch: [0; 2],
            seq_addr: 0,

            data_addr: 0,
            data_addr_latch: [0; 2],
            data_tgt: 0,

            voice_reg_mirror,
            event_queue: Vec::with_capacity(64),
            voices,
            reverb: Reverb::new(),

            voice_active_mask: 0,
            master_peak_l: 0,
            master_peak_r: 0,
            master_peak_m: 0,
            scope_seq: 0,
            telem_tick: 0,
            voice_peak: [0; NUM_VOICES],
            voice_meter: [0; NUM_VOICES],
            voice_trig_seq: [0; NUM_VOICES],
            scope_wave: [0; 64],
        }
    }

    /// Resets all registers, voice states, and reverb delay buffers to boot defaults.
    /// Does not clear PCM / sample table / patch / sequencer SRAM contents.
    pub fn reset(&mut self) {
        self.snd_status = 0;
        self.snd_errcode = 0;

        self.master_vol = 127;
        self.rev_level = 0;
        self.rev_time = 0;
        self.rev_damp = 0;
        self.rev_predly = 0;

        self.sfx_ctrl = 0;
        self.sfx_volpan = 0;
        self.sfx_group = [0; 4];
        self.sfx_group_lo = [0; 4];
        self.sfx_rr = [0; 4];

        self.seq_cmd = 0;
        self.seq_flags = 0;
        self.seq_addr_latch = [0; 2];
        self.seq_addr = 0;

        self.data_addr = 0;
        self.data_addr_latch = [0; 2];
        self.data_tgt = 0;

        for m in &mut self.voice_reg_mirror {
            m.fill(0);
            m[reg::voice::VOLUME as usize] = 127;
            m[reg::voice::SEND as usize] = 127;
        }

        self.event_queue.clear();
        for v in &mut self.voices {
            v.reset();
        }
        self.reverb.reset();

        self.voice_active_mask = 0;
        self.master_peak_l = 0;
        self.master_peak_r = 0;
        self.master_peak_m = 0;
        self.scope_seq = 0;
        self.telem_tick = 0;
        self.voice_peak = [0; NUM_VOICES];
        self.voice_meter = [0; NUM_VOICES];
        self.voice_trig_seq = [0; NUM_VOICES];
        self.scope_wave = [0; 64];
    }

    /// Stops every voice at once and empties the reverb, before their data changes.
    pub fn silence(&mut self) {
        for v in &mut self.voices {
            v.stop();
        }
        self.reverb.reset();
    }

    fn update_voice_mirror(&mut self, voice_idx: usize, field: u16, value: u8) {
        if field > reg::voice::LINK {
            return;
        }
        let mirrored = match field {
            reg::voice::PATCH => value.min((PATCH_COUNT - 1) as u8),
            reg::voice::VOLUME | reg::voice::SEND => value.min(127),
            reg::voice::PAN | reg::voice::FILTER_OFS => (value as i8).clamp(-64, 63) as u8,
            reg::voice::LINK => {
                if voice_idx == 0 {
                    0
                } else {
                    value & 1
                }
            }
            _ => value,
        };
        self.voice_reg_mirror[voice_idx][field as usize] = mirrored;
    }

    /// Write a byte to a sound block register (`offset` in `0x000..=0x1FF`).
    ///
    /// All writes (including data port `DATA_ADDR` / `DATA_TGT` / `DATA`) are queued and applied
    /// in exact arrival order at the start of the next `render_block()` call. Voice registers
    /// (`0x100..=0x1FF`) are also immediately reflected in the readback mirror.
    pub fn write_reg(&mut self, offset: u16, value: u8) {
        if (0x100..=0x1FF).contains(&offset) {
            let voice_idx = ((offset - reg::VOICE_BASE) / reg::VOICE_STRIDE) as usize;
            let field = (offset - reg::VOICE_BASE) % reg::VOICE_STRIDE;
            self.update_voice_mirror(voice_idx, field, value);
        }
        self.event_queue.push((offset, value));
    }

    /// Side-effect-free read from a sound block register (`offset` in `0x000..=0x1FF`).
    pub fn read_reg(&self, offset: u16) -> u8 {
        match offset {
            reg::SND_STATUS => self.snd_status,
            reg::SND_ERRCODE => self.snd_errcode,
            reg::VOICE_ACTIVE_LO => (self.voice_active_mask & 0xFF) as u8,
            reg::VOICE_ACTIVE_HI => (self.voice_active_mask >> 8) as u8,
            reg::MASTER_PEAK_L => self.master_peak_l,
            reg::MASTER_PEAK_R => self.master_peak_r,
            reg::MASTER_PEAK_M => self.master_peak_m,
            reg::SCOPE_SEQ => self.scope_seq,
            reg::XFER_CTRL => 0, // No QSPI flash transfer in host virtual chip
            0x080..=0x08F => self.voice_meter[(offset - 0x080) as usize],
            0x090..=0x09F => self.voice_trig_seq[(offset - 0x090) as usize],
            0x0C0..=0x0FF => self.scope_wave[(offset - 0x0C0) as usize],
            0x100..=0x1FF => {
                let voice_idx = ((offset - reg::VOICE_BASE) / reg::VOICE_STRIDE) as usize;
                let field = ((offset - reg::VOICE_BASE) % reg::VOICE_STRIDE) as usize;
                self.voice_reg_mirror[voice_idx][field]
            }
            _ => 0,
        }
    }

    /// Read-only accessors for inspecting internal SRAM regions.
    pub fn pcm(&self) -> &[u8] {
        &self.pcm
    }
    pub fn sample_table(&self) -> &[u8] {
        &self.sample_table
    }
    pub fn patch_table(&self) -> &[u8] {
        &self.patch_table
    }
    pub fn seq_data(&self) -> &[u8] {
        &self.seq_data
    }

    /// Direct bulk write into an internal SRAM region (used by Flash XFER emulation).
    pub fn load_region(&mut self, target: DataTarget, offset: usize, data: &[u8]) -> bool {
        let dst: &mut [u8] = match target {
            DataTarget::Pcm => &mut self.pcm[..PCM_SIZE],
            DataTarget::SampleTable => &mut self.sample_table,
            DataTarget::Patch => &mut self.patch_table,
            DataTarget::Seq => &mut self.seq_data,
        };
        if offset + data.len() > dst.len() {
            self.snd_status |= 0x80;
            self.snd_errcode = 2;
            return false;
        }
        dst[offset..offset + data.len()].copy_from_slice(data);
        true
    }

    /// Returns whether voice `n` (0..16) is currently active.
    pub fn is_voice_active(&self, voice: usize) -> bool {
        self.voices.get(voice).is_some_and(|v| v.active)
    }

    fn write_data_port_byte(&mut self, value: u8) {
        let addr = self.data_addr as usize;
        match DataTarget::from_u8(self.data_tgt) {
            Some(DataTarget::Pcm) => {
                if addr < PCM_SIZE {
                    self.pcm[addr] = value;
                } else {
                    self.snd_status |= 0x80;
                    self.snd_errcode = 2;
                }
            }
            Some(DataTarget::SampleTable) => {
                if addr < self.sample_table.len() {
                    self.sample_table[addr] = value;
                } else {
                    self.snd_status |= 0x80;
                    self.snd_errcode = 2;
                }
            }
            Some(DataTarget::Patch) => {
                if addr < self.patch_table.len() {
                    self.patch_table[addr] = value;
                } else {
                    self.snd_status |= 0x80;
                    self.snd_errcode = 2;
                }
            }
            Some(DataTarget::Seq) => {
                if addr < self.seq_data.len() {
                    self.seq_data[addr] = value;
                } else {
                    self.snd_status |= 0x80;
                    self.snd_errcode = 2;
                }
            }
            None => {
                self.snd_status |= 0x80;
                self.snd_errcode = 1;
            }
        }
        self.data_addr = self.data_addr.wrapping_add(1) & 0x00FF_FFFF;
    }

    fn decode_patch(&self, patch_num: u8) -> Patch {
        let idx = (patch_num.min((PATCH_COUNT - 1) as u8)) as usize;
        let start = idx * PATCH_SIZE;
        Patch::from_bytes(&self.patch_table[start..start + PATCH_SIZE])
    }

    fn decode_sample(&self, sample_num: u8) -> SampleEntry {
        if sample_num == NOISE_SAMPLE {
            return SampleEntry::default();
        }
        if let Some(builtin) = builtin_sample_entry(sample_num) {
            return builtin;
        }
        let idx = (sample_num as usize).min(SAMPLE_TABLE_ENTRIES - 1);
        let start = idx * SAMPLE_ENTRY_SIZE;
        SampleEntry::from_bytes(&self.sample_table[start..start + SAMPLE_ENTRY_SIZE])
    }

    fn apply_event(&mut self, offset: u16, value: u8) {
        // Any write to the sound block clears ERROR bit (bit 7).
        self.snd_status &= !0x80;

        match offset {
            reg::DATA_ADDR_0 => self.data_addr_latch[0] = value,
            reg::DATA_ADDR_1 => self.data_addr_latch[1] = value,
            reg::DATA_ADDR_2 => {
                self.data_addr = (self.data_addr_latch[0] as u32)
                    | ((self.data_addr_latch[1] as u32) << 8)
                    | ((value as u32) << 16);
            }
            reg::DATA_TGT => self.data_tgt = value,
            reg::DATA => self.write_data_port_byte(value),

            reg::SEQ_CMD => self.seq_cmd = value,
            reg::SEQ_FLAGS => self.seq_flags = value,
            reg::SEQ_ADDR_0 => self.seq_addr_latch[0] = value,
            reg::SEQ_ADDR_1 => self.seq_addr_latch[1] = value,
            reg::SEQ_ADDR_2 => {
                let [lo, mid] = self.seq_addr_latch;
                self.seq_addr = u32::from_le_bytes([lo, mid, value, 0]);
            }

            reg::SFX_CTRL => self.sfx_ctrl = value,
            reg::SFX_VOLPAN => self.sfx_volpan = value,
            reg::SFX_NUM => self.trigger_sfx(value),
            0x036..=0x03D => {
                let rel = (offset - reg::SFX_GROUP_BASE) as usize;
                let group = rel >> 1;
                if (rel & 1) == 0 {
                    self.sfx_group_lo[group] = value;
                } else {
                    self.sfx_group[group] =
                        u16::from_le_bytes([self.sfx_group_lo[group], value]);
                }
            }

            reg::MASTER_VOL => self.master_vol = value.min(127),
            reg::REV_LEVEL => self.rev_level = value.min(127),
            reg::REV_TIME => self.rev_time = value.min(127),
            reg::REV_DAMP => self.rev_damp = value.min(127),
            reg::REV_PREDLY => self.rev_predly = value.min(100),

            0x100..=0x1FF => {
                let voice_idx = ((offset - reg::VOICE_BASE) / reg::VOICE_STRIDE) as usize;
                let field = (offset - reg::VOICE_BASE) % reg::VOICE_STRIDE;
                self.apply_voice_event(voice_idx, field, value);
            }
            _ => {}
        }
    }

    fn key_on_voice(&mut self, v: usize) {
        let patch = self.decode_patch(self.voices[v].reg_patch);
        let sample = self.decode_sample(patch.sample);
        self.voices[v].trigger_key_on(patch, sample);
        if self.voices[v].active {
            self.voice_trig_seq[v] = self.voice_trig_seq[v].wrapping_add(1);
        }
    }

    /// Ends the FM pairing whose carrier is voice `c`. The modulator stops
    /// unless `keep_mod` is set because it is being keyed on.
    fn end_fm_pair(&mut self, c: usize, keep_mod: bool) {
        if c > 0 && self.voices[c].fm_car {
            self.voices[c].fm_car = false;
            self.voices[c - 1].fm_mod = false;
            if !keep_mod {
                self.voices[c - 1].stop();
            }
        }
    }

    /// Key-on of voice `v`. FM is 2-operator only: the note is an FM note when
    /// LINK of `v` is set and LINK of `v-1` is not; voice `v-1` is then keyed
    /// on first and serves as its modulator until the pairing ends.
    fn fm_key_on(&mut self, v: usize) {
        let fm = v > 0 && self.voices[v].link_enabled() && !self.voices[v - 1].link_enabled();
        if fm {
            // Voice v-1 starts a plain note, ending its own pairing.
            self.end_fm_pair(v - 1, false);
            self.end_fm_pair(v, true);
            self.key_on_voice(v - 1);
            // Voice v stops modulating v+1 (no chains).
            if v + 1 < NUM_VOICES {
                self.end_fm_pair(v + 1, true);
            }
            self.voices[v].fm_car = true;
            self.voices[v - 1].fm_mod = true;
        } else {
            self.end_fm_pair(v, false);
        }
        self.key_on_voice(v);
    }

    fn apply_voice_event(&mut self, voice_idx: usize, field: u16, value: u8) {
        self.update_voice_mirror(voice_idx, field, value);
        match field {
            reg::voice::KEY => {
                self.voices[voice_idx].reg_key = value;
                if (value & 0x80) != 0 {
                    self.fm_key_on(voice_idx);
                } else {
                    self.voices[voice_idx].trigger_key_off();
                }
            }
            reg::voice::PATCH => {
                self.voices[voice_idx].reg_patch = value.min((PATCH_COUNT - 1) as u8);
            }
            reg::voice::PITCH_LO => {
                self.voices[voice_idx].reg_pitch_lo = value;
            }
            reg::voice::PITCH_HI => {
                let lo = self.voices[voice_idx].reg_pitch_lo;
                self.voices[voice_idx].reg_pitch = u16::from_le_bytes([lo, value]);
            }
            reg::voice::VOLUME => {
                self.voices[voice_idx].reg_volume = value.min(127);
            }
            reg::voice::PAN => {
                self.voices[voice_idx].reg_pan = (value as i8).clamp(-64, 63);
            }
            reg::voice::FILTER_OFS => {
                self.voices[voice_idx].reg_filter_ofs = (value as i8).clamp(-64, 63);
            }
            reg::voice::SEND => {
                self.voices[voice_idx].reg_send = value.min(127);
            }
            reg::voice::BEND_LO => {
                self.voices[voice_idx].reg_bend_lo = value;
            }
            reg::voice::BEND_HI => {
                let lo = self.voices[voice_idx].reg_bend_lo;
                self.voices[voice_idx].reg_bend = i16::from_le_bytes([lo, value]);
            }
            reg::voice::LFO_AMP => {
                self.voices[voice_idx].reg_lfo_amp = value as i8;
            }
            reg::voice::LFO_RATE => {
                self.voices[voice_idx].reg_lfo_rate = value as i8;
            }
            reg::voice::LINK => {
                self.voices[voice_idx].reg_link = if voice_idx == 0 { 0 } else { value & 1 };
            }
            _ => {}
        }
    }

    fn trigger_sfx(&mut self, sample_num: u8) {
        if sample_num == NOISE_SAMPLE {
            return;
        }
        let mut sample = self.decode_sample(sample_num);
        sample.flags &= SampleEntry::FLAG_16BIT;
        if !sample.is_valid() {
            return;
        }

        let group = (self.sfx_ctrl & 0x03) as usize;
        let overwrite = (self.sfx_ctrl & 0x80) != 0;
        let mask = self.sfx_group[group];
        if mask == 0 {
            return;
        }

        // First search for an inactive channel in the group mask.
        let mut chosen: Option<usize> = None;
        for vi in 0..NUM_VOICES {
            if (mask & (1u16 << vi)) != 0 && !self.voices[vi].active {
                chosen = Some(vi);
                break;
            }
        }

        // Otherwise, if overwrite is enabled, pick via per-group round-robin.
        if chosen.is_none() && overwrite {
            let start = self.sfx_rr[group];
            for step in 0..NUM_VOICES {
                let vi = (start + step) % NUM_VOICES;
                if (mask & (1u16 << vi)) != 0 {
                    chosen = Some(vi);
                    self.sfx_rr[group] = (vi + 1) % NUM_VOICES;
                    break;
                }
            }
        }

        if let Some(vi) = chosen {
            let vol = (self.sfx_volpan >> 4) & 0x0F;
            let raw_pan = (self.sfx_volpan & 0x0F) as i8;
            // Sign-extend 4-bit signed (-8..+7), with -8 treated as -7.
            let pan = if raw_pan >= 8 { raw_pan - 16 } else { raw_pan }.max(-7);
            // SFX ends any FM pairing that uses voice vi.
            self.end_fm_pair(vi, false);
            if vi + 1 < NUM_VOICES {
                self.end_fm_pair(vi + 1, true);
            }
            self.voices[vi].trigger_sfx(sample_num, sample, vol, pan);
            self.voice_trig_seq[vi] = self.voice_trig_seq[vi].wrapping_add(1);
            let a4_le = (69u16 * 256).to_le_bytes();
            let m = &mut self.voice_reg_mirror[vi];
            m[reg::voice::PITCH_LO as usize] = a4_le[0];
            m[reg::voice::PITCH_HI as usize] = a4_le[1];
            m[reg::voice::BEND_LO as usize] = 0;
            m[reg::voice::BEND_HI as usize] = 0;
            m[reg::voice::SEND as usize] = 0;
            m[reg::voice::LINK as usize] = 0;
        }
    }

    /// Synthesizes one 32-sample block (0.667ms at 48kHz) with bit-exact integer arithmetic.
    pub fn render_block(&mut self) -> BlockOutput {
        let mut out = BlockOutput::default();
        self.render_block_into(&mut out.l, &mut out.r, &mut out.m);
        out
    }

    /// Synthesizes one 32-sample block into caller-provided buffers.
    pub fn render_block_into(
        &mut self,
        out_l: &mut [i16; BLOCK_SIZE],
        out_r: &mut [i16; BLOCK_SIZE],
        out_m: &mut [i16; BLOCK_SIZE],
    ) {
        // Step 1: Apply queued events in arrival order.
        for v in &mut self.voices {
            v.begin_block_events();
        }
        let events = std::mem::take(&mut self.event_queue);
        for (offset, value) in events.iter().copied() {
            self.apply_event(offset, value);
        }
        // Keep allocation for reuse
        self.event_queue = events;
        self.event_queue.clear();

        // Step 2: Control-rate processing for voices 0..15.
        // Active non-SFX voices read their latched patch index directly from patch_table.
        let decay = (self.telem_tick & 1) == 0;
        for i in 0..NUM_VOICES {
            if self.voices[i].active && !self.voices[i].is_sfx {
                let p = self.decode_patch(self.voices[i].active_patch);
                self.voices[i].patch = p;
            }
            self.voices[i].update_control_rate();
            let cur_v = if self.voices[i].active {
                ((self.voices[i].target_gm >> 9) as i32).clamp(0, 127) as u8
            } else {
                0
            };
            if decay && self.voice_peak[i] > 0 {
                self.voice_peak[i] -= 1;
            }
            if cur_v > self.voice_peak[i] {
                self.voice_peak[i] = cur_v;
            }
        }

        // Modulators of active FM pairings are excluded from the output mix.
        let mut is_modulator = [false; NUM_VOICES];
        let mut is_fm = [false; NUM_VOICES];
        for i in 0..NUM_VOICES {
            is_modulator[i] = self.voices[i].fm_mod;
            is_fm[i] = self.voices[i].fm_car;
        }

        // Master gain (Q16)
        let matt = (127 - self.master_vol as usize) * 16;
        let mg = if self.master_vol == 0 {
            0i64
        } else {
            (EXPG[matt & 255] >> (matt >> 8)) as i64
        };

        // Step 3: Process 32 samples.
        let mut bus_s_even = 0i64;
        for n in 0..BLOCK_SIZE {
            let mut bus_l = 0i64;
            let mut bus_r = 0i64;
            let mut bus_m = 0i64;
            let mut bus_s = 0i64;
            let mut prev_y = 0i16;

            for (i, &is_mod) in is_modulator.iter().enumerate() {
                let fm_in = if is_fm[i] {
                    prev_y
                } else {
                    0
                };
                let (y, vl, vr, vs) = self.voices[i].render_sample(n, &self.pcm, fm_in);
                prev_y = y;

                if !is_mod {
                    bus_l += vl;
                    bus_r += vr;
                    bus_m += y as i64;
                    bus_s += vs;
                }
            }

            let (rev_l, rev_r) = if (n & 1) == 0 {
                bus_s_even = bus_s;
                self.reverb.output_even()
            } else {
                let pair = self.reverb.output_odd();
                self.reverb.process_24k(
                    bus_s_even,
                    bus_s,
                    self.rev_level,
                    self.rev_time,
                    self.rev_damp,
                    self.rev_predly,
                );
                pair
            };

            out_l[n] = soft_clip16(((bus_l + rev_l) * mg) >> 16);
            out_r[n] = soft_clip16(((bus_r + rev_r) * mg) >> 16);
            out_m[n] = soft_clip16(((bus_m + ((rev_l + rev_r) >> 1)) * mg) >> 16);
        }

        let mut active_mask: u16 = 0;
        for (i, v) in self.voices.iter_mut().enumerate() {
            v.end_block();
            if v.active {
                active_mask |= 1u16 << i;
                self.voice_meter[i] = 0x80 | self.voice_peak[i];
            } else {
                self.voice_meter[i] = self.voice_peak[i];
            }
        }
        self.voice_active_mask = active_mask;

        // Master L/R/M peak-hold + 24 kHz mono scope ring (oldest -> newest)
        let mut blk_l: i32 = 0;
        let mut blk_r: i32 = 0;
        let mut blk_m: i32 = 0;
        for n in 0..BLOCK_SIZE {
            let al = (out_l[n] as i32).abs();
            let ar = (out_r[n] as i32).abs();
            let am = (out_m[n] as i32).abs();
            if al > blk_l {
                blk_l = al;
            }
            if ar > blk_r {
                blk_r = ar;
            }
            if am > blk_m {
                blk_m = am;
            }
        }
        let pl = (blk_l >> 8).min(127) as u8;
        let pr = (blk_r >> 8).min(127) as u8;
        let pm = (blk_m >> 8).min(127) as u8;
        if decay {
            if self.master_peak_l > 0 {
                self.master_peak_l -= 1;
            }
            if self.master_peak_r > 0 {
                self.master_peak_r -= 1;
            }
            if self.master_peak_m > 0 {
                self.master_peak_m -= 1;
            }
        }
        if pl > self.master_peak_l {
            self.master_peak_l = pl;
        }
        if pr > self.master_peak_r {
            self.master_peak_r = pr;
        }
        if pm > self.master_peak_m {
            self.master_peak_m = pm;
        }

        self.scope_wave.copy_within(16..64, 0);
        for i in 0..16 {
            self.scope_wave[48 + i] = ((out_m[i * 2] >> 8) as i8) as u8;
        }
        self.scope_seq = self.scope_seq.wrapping_add(1);
        self.telem_tick = self.telem_tick.wrapping_add(1);
    }
}
