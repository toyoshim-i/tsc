//! Bit-exact voice synthesis: oscillator, FM, noise, TPT SVF, 5-stage EG,
//! modulation slots, portamento, LFO, and per-sample gain ramping.

use crate::registers::{NOISE_SAMPLE, Patch, SampleEntry, sat16};
use crate::tables::{EGT, EXPG, FINE, GT, KT, LFOINC, PANL, PANR, SEMI, SINT};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EgStage {
    Idle,
    Hold,
    Attack,
    Decay1,
    Decay2,
    Sustain,
    Release,
}

#[derive(Debug, Clone, Copy)]
struct EgState {
    stage: EgStage,
    v: i32,
    start: i32,
    target: i32,
    n: u32,
    total: u32,
}

impl Default for EgState {
    fn default() -> Self {
        Self {
            stage: EgStage::Idle,
            v: 0,
            start: 0,
            target: 0,
            n: 0,
            total: 0,
        }
    }
}

impl EgState {
    #[inline]
    fn keyscaled_time(c: u8, ks: u8, note: i32) -> u32 {
        if c == 0 {
            return 0;
        }
        let c_adj = (c as i32 - ((ks as i32) * (note - 60)) / 6).clamp(1, 127) as usize;
        EGT[c_adj]
    }

    fn key_on(&mut self, params: &crate::registers::EgParams, note: i32) {
        self.v = (params.level[0] as i32) * 256;
        self.enter_stage(EgStage::Hold, params, note);
    }

    fn key_off(&mut self, params: &crate::registers::EgParams, note: i32) {
        if self.stage == EgStage::Idle || self.stage == EgStage::Release {
            return;
        }
        self.enter_stage(EgStage::Release, params, note);
    }

    fn enter_stage(&mut self, mut stage: EgStage, params: &crate::registers::EgParams, note: i32) {
        loop {
            match stage {
                EgStage::Hold => {
                    let t = Self::keyscaled_time(params.time[0], params.ks, note);
                    if t == 0 {
                        stage = EgStage::Attack;
                        continue;
                    }
                    self.stage = EgStage::Hold;
                    self.start = self.v;
                    self.target = self.v;
                    self.n = 0;
                    self.total = t;
                    return;
                }
                EgStage::Attack => {
                    let t = Self::keyscaled_time(params.time[1], params.ks, note);
                    let target = (params.level[1] as i32) * 256;
                    if t == 0 {
                        self.v = target;
                        stage = EgStage::Decay1;
                        continue;
                    }
                    self.stage = EgStage::Attack;
                    self.start = self.v;
                    self.target = target;
                    self.n = 0;
                    self.total = t;
                    return;
                }
                EgStage::Decay1 => {
                    let t = Self::keyscaled_time(params.time[2], params.ks, note);
                    let target = (params.level[2] as i32) * 256;
                    if t == 0 {
                        self.v = target;
                        stage = EgStage::Decay2;
                        continue;
                    }
                    self.stage = EgStage::Decay1;
                    self.start = self.v;
                    self.target = target;
                    self.n = 0;
                    self.total = t;
                    return;
                }
                EgStage::Decay2 => {
                    let t = Self::keyscaled_time(params.time[3], params.ks, note);
                    let target = (params.level[3] as i32) * 256;
                    if t == 0 {
                        self.v = target;
                        self.stage = EgStage::Sustain;
                        self.start = target;
                        self.target = target;
                        self.n = 0;
                        self.total = 0;
                        return;
                    }
                    self.stage = EgStage::Decay2;
                    self.start = self.v;
                    self.target = target;
                    self.n = 0;
                    self.total = t;
                    return;
                }
                EgStage::Sustain => {
                    self.stage = EgStage::Sustain;
                    self.n = 0;
                    self.total = 0;
                    return;
                }
                EgStage::Release => {
                    let t = Self::keyscaled_time(params.time[4], params.ks, note);
                    let target = (params.level[4] as i32) * 256;
                    if t == 0 {
                        self.v = target;
                        self.stage = EgStage::Idle;
                        self.n = 0;
                        self.total = 0;
                        return;
                    }
                    self.stage = EgStage::Release;
                    self.start = self.v;
                    self.target = target;
                    self.n = 0;
                    self.total = t;
                    return;
                }
                EgStage::Idle => {
                    self.stage = EgStage::Idle;
                    return;
                }
            }
        }
    }

    fn advance(&mut self, params: &crate::registers::EgParams, note: i32) {
        match self.stage {
            EgStage::Idle | EgStage::Sustain => {}
            EgStage::Hold | EgStage::Attack | EgStage::Decay1 | EgStage::Decay2 | EgStage::Release => {
                self.n += 1;
                if self.stage != EgStage::Hold {
                    self.v = self.start
                        + (((self.target - self.start) as i64 * self.n as i64) / self.total as i64)
                            as i32;
                }
                if self.n >= self.total {
                    let next = match self.stage {
                        EgStage::Hold => EgStage::Attack,
                        EgStage::Attack => EgStage::Decay1,
                        EgStage::Decay1 => EgStage::Decay2,
                        EgStage::Decay2 => EgStage::Sustain,
                        EgStage::Release => EgStage::Idle,
                        _ => EgStage::Idle,
                    };
                    self.enter_stage(next, params, note);
                }
            }
        }
    }
}

/// Complete register and synthesis state for a single voice (0..15).
#[derive(Debug, Clone)]
pub struct Voice {
    pub index: usize,

    // Mirrored host registers
    pub reg_key: u8,
    pub reg_patch: u8,
    pub reg_pitch: u16,
    pub reg_pitch_lo: u8,
    pub reg_volume: u8,
    pub reg_pan: i8,
    pub reg_filter_ofs: i8,
    pub reg_send: u8,
    pub reg_bend: i16,
    pub reg_bend_lo: u8,
    pub reg_lfo_amp: i8,
    pub reg_lfo_rate: i8,
    pub reg_link: u8,

    /// FM pairing: carrier of an FM note (modulated by voice `n-1`) / modulator of voice `n+1`'s FM note.
    pub fm_car: bool,
    pub fm_mod: bool,

    // Active playback state
    pub active: bool,
    key_on_held: bool,
    was_active_before_block: bool,
    was_key_on_before_block: bool,
    pending_key_on: bool,
    pending_key_off: bool,

    // Latched patch index & current patch view (refreshed from patch_table each block)
    pub active_patch: u8,
    pub patch: Patch,
    sample_entry: SampleEntry,
    is_noise: bool,
    base_inc_q20: u64,
    has_vol_eg: bool,
    vol_eg_mask: u8,

    // SFX override state
    pub(crate) is_sfx: bool,
    sfx_vol: u8,
    sfx_pan: i8,

    // Oscillator & noise
    pos: u64,
    inc: u32,
    sample_ended: bool,
    noise_state: u32,
    noise_osc: i16,

    // Portamento
    prev_pitch: u16,
    pg: i32,
    porta_start: i32,
    porta_target: i32,
    porta_n: u32,
    porta_total: u32,

    // EGs
    eg: [EgState; 3],

    // LFO
    lfo_phi: u32,
    lfo_hold: i16,

    // TPT SVF state & block coefficients
    ic1: i64,
    ic2: i64,
    svf_k: i64,
    svf_a1: i64,
    svf_a2: i64,
    svf_a3: i64,

    // Gain ramping (Q16)
    prev_gl: i64,
    prev_gr: i64,
    prev_gm: i64,
    prev_gs: i64,
    target_gl: i64,
    target_gr: i64,
    pub(crate) target_gm: i64,
    target_gs: i64,
}

impl Voice {
    pub fn new(index: usize) -> Self {
        let mut v = Self {
            index,
            reg_key: 0,
            reg_patch: 0,
            reg_pitch: 0,
            reg_pitch_lo: 0,
            reg_volume: 127,
            reg_pan: 0,
            reg_filter_ofs: 0,
            reg_send: 127,
            reg_bend: 0,
            reg_bend_lo: 0,
            reg_lfo_amp: 0,
            reg_lfo_rate: 0,
            reg_link: 0,

            fm_car: false,
            fm_mod: false,

            active: false,
            key_on_held: false,
            was_active_before_block: false,
            was_key_on_before_block: false,
            pending_key_on: false,
            pending_key_off: false,

            active_patch: 0,
            patch: Patch::default(),
            sample_entry: SampleEntry::default(),
            is_noise: false,
            base_inc_q20: 1 << 20,
            has_vol_eg: false,
            vol_eg_mask: 0,

            is_sfx: false,
            sfx_vol: 0,
            sfx_pan: 0,

            pos: 0,
            inc: 0,
            sample_ended: false,
            noise_state: 0x1234_5678u32 ^ ((index as u32).wrapping_mul(0x9E37_79B9u32)),
            noise_osc: 0,

            prev_pitch: 0,
            pg: 0,
            porta_start: 0,
            porta_target: 0,
            porta_n: 0,
            porta_total: 0,

            eg: [EgState::default(); 3],

            lfo_phi: 0,
            lfo_hold: 0,

            ic1: 0,
            ic2: 0,
            svf_k: 0,
            svf_a1: 0,
            svf_a2: 0,
            svf_a3: 0,

            prev_gl: 0,
            prev_gr: 0,
            prev_gm: 0,
            prev_gs: 0,
            target_gl: 0,
            target_gr: 0,
            target_gm: 0,
            target_gs: 0,
        };
        v.reset();
        v
    }

    pub fn reset(&mut self) {
        self.reg_key = 0;
        self.reg_patch = 0;
        self.reg_pitch = 0;
        self.reg_pitch_lo = 0;
        self.reg_volume = 127;
        self.reg_pan = 0;
        self.reg_filter_ofs = 0;
        self.reg_send = 127;
        self.reg_bend = 0;
        self.reg_bend_lo = 0;
        self.reg_lfo_amp = 0;
        self.reg_lfo_rate = 0;
        self.reg_link = 0;

        self.active = false;
        self.key_on_held = false;
        self.was_active_before_block = false;
        self.was_key_on_before_block = false;
        self.pending_key_on = false;
        self.pending_key_off = false;

        self.active_patch = 0;
        self.patch = Patch::default();
        self.sample_entry = SampleEntry::default();
        self.is_noise = false;
        self.base_inc_q20 = 1 << 20;
        self.has_vol_eg = false;
        self.vol_eg_mask = 0;

        self.is_sfx = false;
        self.sfx_vol = 0;
        self.sfx_pan = 0;

        self.pos = 0;
        self.inc = 0;
        self.sample_ended = false;
        self.noise_state = 0x1234_5678u32 ^ ((self.index as u32).wrapping_mul(0x9E37_79B9u32));
        self.noise_osc = 0;

        self.prev_pitch = 0;
        self.pg = 0;
        self.porta_start = 0;
        self.porta_target = 0;
        self.porta_n = 0;
        self.porta_total = 0;

        self.eg = [EgState::default(); 3];
        self.lfo_phi = 0;
        self.lfo_hold = 0;

        self.ic1 = 0;
        self.ic2 = 0;
        self.svf_k = 0;
        self.svf_a1 = 0;
        self.svf_a2 = 0;
        self.svf_a3 = 0;

        self.prev_gl = 0;
        self.prev_gr = 0;
        self.prev_gm = 0;
        self.prev_gs = 0;
        self.target_gl = 0;
        self.target_gr = 0;
        self.target_gm = 0;
        self.target_gs = 0;
    }

    #[inline]
    pub fn link_enabled(&self) -> bool {
        self.index > 0 && (self.reg_link & 1) != 0
    }

    #[inline]
    fn next_noise(&mut self) -> i16 {
        let mut x = self.noise_state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.noise_state = x;
        (x >> 16) as i16
    }

    /// Snapshot pre-event active/key-on flags at the start of a block.
    pub fn begin_block_events(&mut self) {
        self.was_active_before_block = self.active;
        self.was_key_on_before_block = self.key_on_held;
        self.pending_key_on = false;
        self.pending_key_off = false;
    }

    /// Trigger key-on using the voice's currently selected patch.
    pub fn trigger_key_on(&mut self, patch: Patch, sample_entry: SampleEntry) {
        self.is_sfx = false;
        self.sample_ended = false;
        self.active_patch = self.reg_patch & 0x3F;
        self.patch = patch;
        self.is_noise = patch.sample == NOISE_SAMPLE;

        if self.is_noise {
            self.sample_entry = SampleEntry::default();
            self.base_inc_q20 = 1 << 20; // RATE = 48000
            self.pos = 0;
            self.active = true;
        } else {
            self.sample_entry = sample_entry;
            if !sample_entry.is_valid() {
                self.active = false;
                self.key_on_held = false;
                return;
            }
            self.base_inc_q20 = sample_entry.base_inc_q20();
            self.pos = (sample_entry.start_samples() as u64) << 32;
            self.active = true;
        }

        self.vol_eg_mask = 0;
        for s in &self.patch.slots {
            if s.eg < 3 && s.dest == 1 {
                self.vol_eg_mask |= 1 << s.eg;
            }
        }
        self.has_vol_eg = self.vol_eg_mask != 0;

        self.ic1 = 0;
        self.ic2 = 0;
        self.prev_gl = 0;
        self.prev_gr = 0;
        self.prev_gm = 0;
        self.prev_gs = 0;

        self.key_on_held = true;
        self.pending_key_on = true;
        self.pending_key_off = false;
    }

    /// Trigger key-off on this voice.
    /// Stop the voice at once (a modulator whose FM pairing ended).
    pub fn stop(&mut self) {
        self.active = false;
        self.key_on_held = false;
    }

    pub fn trigger_key_off(&mut self) {
        let was_held = self.key_on_held;
        self.key_on_held = false;
        if self.active {
            if !self.has_vol_eg && (self.is_noise || self.sample_entry.is_loop()) {
                self.active = false;
            } else if was_held {
                self.pending_key_off = true;
            }
        }
    }

    /// Trigger SFX one-shot playback on this voice, overwriting channel state as specified.
    pub fn trigger_sfx(
        &mut self,
        sample_num: u8,
        mut sample_entry: SampleEntry,
        vol: u8,
        pan: i8,
    ) {
        sample_entry.flags &= SampleEntry::FLAG_16BIT;
        if sample_num == NOISE_SAMPLE || !sample_entry.is_valid() {
            return;
        }
        self.reg_pitch = 69 * 256; // A4
        self.reg_pitch_lo = 0;
        self.reg_bend = 0;
        self.reg_bend_lo = 0;
        self.reg_send = 0;
        self.reg_link = 0;

        self.patch = Patch::sfx_oneshot(sample_num);
        self.sample_entry = sample_entry;
        self.is_noise = false;
        self.base_inc_q20 = sample_entry.base_inc_q20();
        self.has_vol_eg = false;
        self.vol_eg_mask = 0;

        self.is_sfx = true;
        self.sample_ended = false;
        self.sfx_vol = vol & 0x0F;
        self.sfx_pan = pan.clamp(-7, 7);

        self.pos = (sample_entry.start_samples() as u64) << 32;
        self.pg = self.reg_pitch as i32;
        self.prev_pitch = self.reg_pitch;
        self.porta_n = 0;
        self.porta_total = 0;

        self.ic1 = 0;
        self.ic2 = 0;
        self.prev_gl = 0;
        self.prev_gr = 0;
        self.prev_gm = 0;
        self.prev_gs = 0;

        self.active = true;
        self.key_on_held = true;
        self.pending_key_on = true;
        self.pending_key_off = false;
    }

    /// Step 2: Control-rate processing for the upcoming 32-sample block.
    /// Order: Portamento -> EG -> LFO rate/amp -> LFO -> Slots -> Inc / Filter / Gains.
    pub fn update_control_rate(&mut self) {
        if !self.active {
            self.prev_pitch = self.reg_pitch;
            return;
        }

        // 1. Portamento
        if self.is_sfx {
            self.pg = self.reg_pitch as i32;
            self.porta_n = 0;
            self.porta_total = 0;
        } else {
            if self.reg_pitch != self.prev_pitch {
                let legato_only = (self.patch.porta_mode & 1) != 0;
                let can_porta = self.was_active_before_block
                    && self.patch.porta_time > 0
                    && (!legato_only || self.was_key_on_before_block);
                if can_porta {
                    self.porta_start = self.pg;
                    self.porta_target = self.reg_pitch as i32;
                    self.porta_total = EGT[self.patch.porta_time as usize];
                    self.porta_n = 0;
                } else {
                    self.pg = self.reg_pitch as i32;
                    self.porta_n = 0;
                    self.porta_total = 0;
                }
            } else if self.pending_key_on
                && (!self.was_active_before_block || self.patch.porta_time == 0)
            {
                self.pg = self.reg_pitch as i32;
                self.porta_n = 0;
                self.porta_total = 0;
            }

            if self.porta_n < self.porta_total {
                self.porta_n += 1;
                self.pg = self.porta_start
                    + (((self.porta_target - self.porta_start) as i64 * self.porta_n as i64)
                        / self.porta_total as i64) as i32;
            }
        }
        self.prev_pitch = self.reg_pitch;

        let pk = self.pg + (self.reg_bend as i32);
        let note = pk >> 8;

        // 2. EG
        if !self.is_sfx {
            for i in 0..3 {
                if self.pending_key_on {
                    self.eg[i].key_on(&self.patch.eg[i], note);
                    if self.pending_key_off {
                        self.eg[i].key_off(&self.patch.eg[i], note);
                    }
                } else if self.pending_key_off
                    && self.eg[i].stage != EgStage::Release
                    && self.eg[i].stage != EgStage::Idle
                {
                    self.eg[i].key_off(&self.patch.eg[i], note);
                } else {
                    self.eg[i].advance(&self.patch.eg[i], note);
                }
            }
        }

        // Check EG-based voice release
        if self.has_vol_eg {
            let mut any_running = false;
            for i in 0..3 {
                if (self.vol_eg_mask & (1 << i)) != 0 && self.eg[i].stage != EgStage::Idle {
                    any_running = true;
                }
            }
            if !any_running {
                self.active = false;
                return;
            }
        }

        // 3. Slots (EG0..EG2)
        let mut slot_sum = [0i64; 9];
        let mut has_s8 = false;
        if !self.is_sfx {
            for s in &self.patch.slots {
                if s.eg >= 3 {
                    continue;
                }
                let v = self.eg[s.eg as usize].v as i64;
                let d = s.depth as i64;
                match s.dest {
                    1 | 6 => {
                        let vc = v.clamp(0, 32_512);
                        let dc = d.clamp(0, 127);
                        slot_sum[s.dest as usize] += 4096 - (vc * dc * 4096) / 4_129_024;
                    }
                    2 => slot_sum[2] += (v * d * 12_288) / 4_129_024,
                    3 => slot_sum[3] += (v * d * 24_576) / 4_129_024,
                    4 => slot_sum[4] += (v * d * 127) / 4_129_024,
                    5 => slot_sum[5] += (v * d * 127) / 4_129_024,
                    7 => slot_sum[7] += (v * d * 96) / 4_129_024,
                    8 => {
                        has_s8 = true;
                        slot_sum[8] += (v * d * 32_767) / 4_129_024;
                    }
                    _ => {}
                }
            }
        }

        // 4. LFO (skipped entirely when all target depths are 0)
        let mut lfo_pitch = 0i64;
        let mut lfo_att = 0i64;
        let lpdep = self.patch.lfo.pitch_depth as i64;
        let ladep = self.patch.lfo.amp_depth as i64;
        let lcdep = self.patch.lfo.cutoff_depth as i64;
        if !self.is_sfx && (lpdep | ladep | lcdep) != 0 {
            let c = (self.patch.lfo.rate as i64 + self.reg_lfo_rate as i64 + slot_sum[7])
                .clamp(0, 127) as usize;
            if self.pending_key_on && self.patch.lfo.key_sync() {
                self.lfo_phi = 0;
            }
            let old = self.lfo_phi;
            self.lfo_phi = self.lfo_phi.wrapping_add(LFOINC[c]);

            let w: i32 = match self.patch.lfo.waveform() {
                0 => SINT[(self.lfo_phi >> 24) as usize] as i32,
                1 => {
                    let u = (self.lfo_phi >> 16) as i32;
                    if u < 32_768 {
                        2 * u - 32_768
                    } else {
                        98_303 - 2 * u
                    }
                }
                2 => (self.lfo_phi >> 16) as i32 - 32_768,
                3 => 32_767 - (self.lfo_phi >> 16) as i32,
                4 => {
                    if self.lfo_phi < 0x8000_0000 {
                        32_767
                    } else {
                        -32_768
                    }
                }
                5 => {
                    if self.lfo_phi < old || self.pending_key_on {
                        self.lfo_hold = self.next_noise();
                    }
                    self.lfo_hold as i32
                }
                _ => 0,
            };

            let (a, o) = if has_s8 {
                let a = (self.reg_lfo_amp as i64 * 258 + slot_sum[8]).clamp(0, 32_767);
                (a, (w as i64 * a) >> 15)
            } else {
                (32_767i64, w as i64)
            };

            if lpdep != 0 {
                lfo_pitch = (o * lpdep * 32) >> 15;
            }
            if ladep != 0 {
                lfo_att = ((a - o) * ladep * 16) >> 16;
            }
            if lcdep != 0 {
                slot_sum[3] += (o * lcdep * 192) >> 15;
            }
        }

        // 5. Oscillator increment (Q10.22)
        let p = (pk as i64 + slot_sum[2] + lfo_pitch).clamp(0, 32_767) as i32;
        let d = p - 17_664;
        let q = d.div_euclid(3072);
        let r = (d - q * 3072) as usize;
        let e = ((SEMI[r >> 8] as u64) * (FINE[r & 255] as u64)) >> 30;
        let shift = (28 - q) as u32;
        self.inc = ((((self.base_inc_q20 as u128) * (e as u128)) >> shift)
            .min(0xFFFF_FFFF)) as u32;

        // 6. TPT SVF coefficients (a modulator has no filter)
        if !self.is_sfx && !self.fm_mod && self.patch.filter_mode != 0 {
            let fc = (self.patch.filter_cutoff as i64
                + (((pk as i64 - 15_360) * self.patch.filter_keytrack as i64) >> 6)
                + (self.reg_filter_ofs as i64) * 64
                + slot_sum[3])
                .clamp(0, 34_815) as usize;
            let idx = fc >> 6;
            let frac = (fc & 63) as i64;
            let g = GT[idx] as i64 + (((GT[idx + 1] - GT[idx]) as i64 * frac) >> 6);
            let k = KT[(self.patch.filter_reso as i64 + slot_sum[4]).clamp(0, 127) as usize] as i64;
            let denom = (1i64 << 28) + ((g * (g + k)) >> 28);
            let a1 = (1i64 << 56) / denom;
            let a2 = (g * a1) >> 28;
            let a3 = (g * a2) >> 28;
            self.svf_k = k;
            self.svf_a1 = a1;
            self.svf_a2 = a2;
            self.svf_a3 = a3;
        }

        // 7. Volume, Pan, Send gains (Q16)
        if self.is_sfx {
            let att = (15 - self.sfx_vol as i64) * 128;
            let gain = if self.sfx_vol == 0 || att >= 4096 {
                0
            } else {
                (EXPG[(att & 255) as usize] >> (att >> 8)) as i64
            };
            let pan_idx = ((self.sfx_pan as i64) * 9).clamp(-64, 63) + 64;
            self.target_gl = (gain * PANL[pan_idx as usize] as i64) >> 16;
            self.target_gr = (gain * PANR[pan_idx as usize] as i64) >> 16;
            self.target_gm = gain;
            self.target_gs = 0;
        } else {
            let att = (self.patch.level as i64) * 32
                + (127 - self.reg_volume as i64) * 16
                + slot_sum[1]
                + lfo_att;
            let gain = if self.reg_volume == 0 || att >= 4096 {
                0
            } else {
                let att = att.max(0);
                (EXPG[(att & 255) as usize] >> (att >> 8)) as i64
            };
            self.target_gm = gain;
            if self.fm_mod {
                // A modulator only feeds its carrier: no pan, no send.
                self.target_gl = 0;
                self.target_gr = 0;
                self.target_gs = 0;
                return;
            }
            let pan_idx =
                (self.patch.pan as i64 + self.reg_pan as i64 + slot_sum[5]).clamp(-64, 63) + 64;
            self.target_gl = (gain * PANL[pan_idx as usize] as i64) >> 16;
            self.target_gr = (gain * PANR[pan_idx as usize] as i64) >> 16;

            let satt = (127 - self.patch.send as i64) * 16
                + (127 - self.reg_send as i64) * 16
                + slot_sum[6];
            self.target_gs = if self.patch.send == 0 || self.reg_send == 0 || satt >= 4096 {
                0
            } else {
                let satt = satt.max(0);
                let sg = (EXPG[(satt & 255) as usize] >> (satt >> 8)) as i64;
                (gain * sg) >> 16
            };
        }
    }

    /// Commit gain ramp targets as `prev` at the end of a 32-sample block.
    pub fn end_block(&mut self) {
        if self.active {
            self.prev_gl = self.target_gl;
            self.prev_gr = self.target_gr;
            self.prev_gm = self.target_gm;
            self.prev_gs = self.target_gs;
        }
    }

    #[inline]
    fn read_pcm_sample(&self, pcm: &[u8], idx: i64) -> i64 {
        if idx < 0 {
            return 0;
        }
        if self.sample_entry.is_16bit() {
            let byte_off = (idx as usize) << 1;
            if byte_off + 1 < pcm.len() {
                i16::from_le_bytes([pcm[byte_off], pcm[byte_off + 1]]) as i64
            } else {
                0
            }
        } else {
            let byte_off = idx as usize;
            if byte_off < pcm.len() {
                ((pcm[byte_off] as i8) as i64) << 8
            } else {
                0
            }
        }
    }

    #[inline]
    fn fetch_sample(&self, pcm: &[u8], j: i64, pos_int: i64, fm_zero: bool) -> i64 {
        let s = self.sample_entry.start_samples();
        let ls = self.sample_entry.loop_start_samples();
        let le = self.sample_entry.loop_end_samples();

        if self.sample_entry.is_loop() {
            let l = le - ls;
            if pos_int < ls && j < ls {
                let idx = if j < s { s } else { j };
                return self.read_pcm_sample(pcm, idx);
            }
            if self.sample_entry.is_ping_pong() {
                let k = (j - ls).rem_euclid(2 * l);
                let idx = if k < l { ls + k } else { ls + 2 * l - 1 - k };
                self.read_pcm_sample(pcm, idx)
            } else {
                let idx = ls + (j - ls).rem_euclid(l);
                self.read_pcm_sample(pcm, idx)
            }
        } else {
            if fm_zero {
                if j < s {
                    return self.read_pcm_sample(pcm, s);
                }
                if j >= le {
                    return 0;
                }
                self.read_pcm_sample(pcm, j)
            } else {
                let idx = s + (j - s).rem_euclid(le - s);
                self.read_pcm_sample(pcm, idx)
            }
        }
    }

    /// Step 3 (per sample n = 0..32): compute oscillator, filter, and ramped outputs.
    /// Returns `(y_mono_i16, out_l, out_r, out_s)` where `y_mono_i16` is also used as FM modulator input.
    pub fn render_sample(
        &mut self,
        sample_idx: usize,
        pcm: &[u8],
        fm_mod_y: i16,
    ) -> (i16, i64, i64, i64) {
        if !self.active {
            return (0, 0, 0, 0);
        }

        // Oscillator
        let osc: i16 = if self.sample_ended {
            0
        } else if self.is_noise {
            let old_int = self.pos >> 32;
            self.pos = self.pos.wrapping_add((self.inc as u64) << 10);
            if (self.pos >> 32) != old_int {
                self.noise_osc = self.next_noise();
            }
            self.noise_osc
        } else {
            let fm_shift: i64 = (fm_mod_y as i64) << 29;
            let pos_int = (self.pos >> 32) as i64;
            let m = (self.pos as i64).wrapping_add(fm_shift);
            let j0 = m >> 32;
            let t = ((m as u32) >> 17) as i64;
            let fm_zero = fm_shift == 0;

            let b = self.fetch_sample(pcm, j0, pos_int, fm_zero);
            let out_osc = if self.fm_mod {
                // A modulator reads the nearest sample without interpolation.
                sat16(b)
            } else {
                let a = self.fetch_sample(pcm, j0 - 1, pos_int, fm_zero);
                let c = self.fetch_sample(pcm, j0 + 1, pos_int, fm_zero);
                let d = self.fetch_sample(pcm, j0 + 2, pos_int, fm_zero);

                let c1 = c - a;
                let c2 = 2 * a - 5 * b + 4 * c - d;
                let c3 = (d - a) + 3 * (b - c);
                let u = (c3 * t) >> 15;
                let u = ((u + c2) * t) >> 15;
                let u = ((u + c1) * t) >> 16;
                sat16(b + u)
            };

            // Advance phase & wrap/end
            self.pos = self.pos.wrapping_add((self.inc as u64) << 10);
            let ls = self.sample_entry.loop_start_samples() as u64;
            let le = self.sample_entry.loop_end_samples() as u64;
            if self.sample_entry.is_loop() {
                let l_q32 = (le - ls) << 32;
                if self.sample_entry.is_ping_pong() {
                    let limit = (ls << 32) + 2 * l_q32;
                    while self.pos >= limit {
                        self.pos -= 2 * l_q32;
                    }
                } else {
                    let limit = le << 32;
                    while self.pos >= limit {
                        self.pos -= l_q32;
                    }
                }
            } else if (self.pos >> 32) >= le {
                self.sample_ended = true;
                if !self.has_vol_eg {
                    self.active = false;
                }
            }

            out_osc
        };

        // TPT SVF
        let filt: i16 = if self.is_sfx || self.fm_mod || self.patch.filter_mode == 0 {
            osc
        } else {
            let x = (osc as i64) << 8;
            let v3 = x - self.ic2;
            let v1 = (self.svf_a1 * self.ic1 + self.svf_a2 * v3) >> 28;
            let v2 = self.ic2 + ((self.svf_a2 * self.ic1 + self.svf_a3 * v3) >> 28);
            self.ic1 = (2 * v1 - self.ic1).clamp(-(1i64 << 30), (1i64 << 30) - 1);
            self.ic2 = (2 * v2 - self.ic2).clamp(-(1i64 << 30), (1i64 << 30) - 1);
            let kv = (self.svf_k * v1) >> 28;
            let selected = match self.patch.filter_mode {
                1 => v2,           // LP
                2 => v1,           // BP
                3 => x - kv - v2,  // HP
                4 => x - kv,       // Notch
                _ => x,            // fallback through
            };
            sat16(selected >> 8)
        };

        // Per-sample gain interpolation (n = 0..31)
        let n1 = (sample_idx + 1) as i64;
        let gl_n = self.prev_gl + (((self.target_gl - self.prev_gl) * n1) >> 5);
        let gr_n = self.prev_gr + (((self.target_gr - self.prev_gr) * n1) >> 5);
        let gm_n = self.prev_gm + (((self.target_gm - self.prev_gm) * n1) >> 5);
        let gs_n = self.prev_gs + (((self.target_gs - self.prev_gs) * n1) >> 5);

        let f64 = filt as i64;
        let y = sat16((f64 * gm_n) >> 16);
        let out_l = (f64 * gl_n) >> 16;
        let out_r = (f64 * gr_n) >> 16;
        let out_s = (f64 * gs_n) >> 16;

        (y, out_l, out_r, out_s)
    }
}
