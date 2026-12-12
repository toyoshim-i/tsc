//! Static 16-MIDI-channel to 16-hardware-voice router for TSC-16.
//!
//! Each MIDI channel owns a static, contiguous pool of hardware voices (1 voice/note for Normal,
//! 2 adjacent voices `(mod, car)` per note for FM 2-op). All voices within a MIDI channel share
//! that channel's current Program (changeable mid-song via MIDI Program Change).

use crate::bank::{MidiChannelConfig, PackedBank, PatchSet};
use crate::ChipSink;
use tsc_synth::{NUM_VOICES, reg};

#[derive(Debug, Clone, Copy, Default)]
struct SlotVoiceState {
    note: Option<u8>,
    age: u64,
    velocity: u8,
}

#[derive(Debug, Clone, Copy)]
struct MidiChannelRuntime {
    program: u8,
    cc_volume: u8,
    cc_expr: u8,
    cc_pan: i8,
    cc_send: u8,
    cc_cutoff_ofs: i8,
    cc_lfo_amp: i8,
    cc_lfo_rate: i8,
    pitch_bend: f32,
    bend_semitones: u8,
    bend_cents: u8,
    rpn_msb: u8,
    rpn_lsb: u8,
}

impl Default for MidiChannelRuntime {
    fn default() -> Self {
        Self {
            program: 0,
            cc_volume: 127,
            cc_expr: 127,
            cc_pan: 0,
            cc_send: 127,
            cc_cutoff_ofs: 0,
            cc_lfo_amp: 0,
            cc_lfo_rate: 0,
            pitch_bend: 0.0,
            bend_semitones: 2,
            bend_cents: 0,
            rpn_msb: 127,
            rpn_lsb: 127,
        }
    }
}

impl MidiChannelRuntime {
    fn bend_q8(self) -> i16 {
        let range_q8 = u16::from(self.bend_semitones) * 256
            + (u16::from(self.bend_cents) * 256 + 50) / 100;
        (self.pitch_bend * f32::from(range_q8)).round() as i16
    }
}

/// Program ID reserved for auditioning an unassigned patch from the unlimited Patch Pool.
pub const AUDITION_PROGRAM: u8 = 64;

/// Routes MIDI events into `SoundChip` register writes according to a `PatchSet`'s static routing.
#[derive(Debug, Clone)]
pub struct MidiRouter {
    configs: [MidiChannelConfig; 16],
    ranges: [Option<(usize, usize)>; 16],
    slot_carrier_hw: [u8; 64],
    slot_mod_hw: [Option<u8>; 64],
    fm_pitch_offset: [i16; 64],
    audition_carrier_hw: u8,
    audition_mod_hw: Option<u8>,
    audition_fm_offset: i16,
    ch_state: [MidiChannelRuntime; 16],
    voice_state: [SlotVoiceState; NUM_VOICES],
    clock: u64,
}

impl Default for MidiRouter {
    fn default() -> Self {
        Self::new()
    }
}

impl MidiRouter {
    pub fn new() -> Self {
        let mut slot_carrier_hw = [0u8; 64];
        for (i, v) in slot_carrier_hw.iter_mut().enumerate() {
            *v = i as u8;
        }
        Self {
            configs: [MidiChannelConfig::default(); 16],
            ranges: [None; 16],
            slot_carrier_hw,
            slot_mod_hw: [None; 64],
            fm_pitch_offset: [0; 64],
            audition_carrier_hw: 0,
            audition_mod_hw: None,
            audition_fm_offset: 0,
            ch_state: [MidiChannelRuntime::default(); 16],
            voice_state: [SlotVoiceState::default(); NUM_VOICES],
            clock: 0,
        }
    }

    /// Synchronize static routing, default programs, and packed hardware carrier/modulator indices.
    pub fn sync_from_bank<C: ChipSink>(
        &mut self,
        bank: &PatchSet,
        packed: &PackedBank,
        chip: &mut C,
    ) {
        self.configs = bank.midi_channels;
        let (ranges, _) = bank.compute_voice_ranges();
        self.ranges = ranges;

        for i in 0..64 {
            self.slot_carrier_hw[i] = packed.slot_carrier_hw[i].unwrap_or(0);
            self.slot_mod_hw[i] = packed.slot_mod_hw[i];
            self.fm_pitch_offset[i] = bank
                .patches
                .get(i)
                .and_then(|s| s.as_ref())
                .and_then(|p| p.fm_mod.as_ref())
                .map(|m| m.pitch_offset)
                .unwrap_or(0);
        }
        self.audition_carrier_hw = packed.audition_carrier_hw.unwrap_or(0);
        self.audition_mod_hw = packed.audition_mod_hw;
        self.audition_fm_offset = packed.audition_fm_offset;

        for ch in 0..16 {
            self.ch_state[ch].program = self.configs[ch].program.min(63);
            if let Some((start, count)) = self.ranges[ch] {
                if self.configs[ch].fm_2op {
                    let pairs = count / 2;
                    for p in 0..pairs {
                        let mod_v = start + p * 2;
                        let car_v = mod_v + 1;
                        chip.write_reg(reg::voice_reg(mod_v, reg::voice::LINK), 0);
                        chip.write_reg(reg::voice_reg(car_v, reg::voice::LINK), 1);
                    }
                } else {
                    for v in start..start + count {
                        chip.write_reg(reg::voice_reg(v, reg::voice::LINK), 0);
                    }
                }
            }
        }

        // Global Master & Reverb
        chip.write_reg(reg::MASTER_VOL, bank.master_vol.min(127));
        chip.write_reg(reg::REV_LEVEL, bank.rev_level.min(127));
        chip.write_reg(reg::REV_TIME, bank.rev_time.min(127));
        chip.write_reg(reg::REV_DAMP, bank.rev_damp.min(127));
        chip.write_reg(reg::REV_PREDLY, bank.rev_predly.min(100));
    }

    pub fn note_on<C: ChipSink>(&mut self, channel: u8, note: u8, velocity: u8, chip: &mut C) {
        if velocity == 0 {
            self.note_off(channel, note, chip);
            return;
        }
        let ch = (channel & 0x0F) as usize;
        let Some((start, count)) = self.ranges[ch] else {
            return;
        };
        let fm = self.configs[ch].fm_2op;
        let step = if fm { 2 } else { 1 };
        let slots = count / step;
        if slots == 0 {
            return;
        }

        // 1. Prefer an inactive voice; 2. otherwise steal oldest voice in this channel's pool.
        let mut chosen_slot = 0usize;
        let mut found_free = false;
        let mut oldest_age = u64::MAX;

        for s in 0..slots {
            let car_v = start + s * step + if fm { 1 } else { 0 };
            if self.voice_state[car_v].note.is_none() {
                chosen_slot = s;
                found_free = true;
                break;
            }
        }
        if !found_free {
            for s in 0..slots {
                let car_v = start + s * step + if fm { 1 } else { 0 };
                if self.voice_state[car_v].age < oldest_age {
                    oldest_age = self.voice_state[car_v].age;
                    chosen_slot = s;
                }
            }
        }

        self.clock += 1;
        let car_v = start + chosen_slot * step + if fm { 1 } else { 0 };
        self.voice_state[car_v] = SlotVoiceState {
            note: Some(note),
            age: self.clock,
            velocity,
        };

        let st = self.ch_state[ch];
        let (car_hw, mod_hw_opt, fm_ofs) = if st.program == AUDITION_PROGRAM {
            (
                self.audition_carrier_hw,
                self.audition_mod_hw,
                self.audition_fm_offset,
            )
        } else {
            let prog = st.program.min(63) as usize;
            (
                self.slot_carrier_hw[prog],
                self.slot_mod_hw[prog],
                self.fm_pitch_offset[prog],
            )
        };
        let pitch = (note as u16) << 8;
        let vol = Self::compute_volume(velocity, st.cc_volume, st.cc_expr);

        if fm {
            if let Some(mod_hw) = mod_hw_opt {
                let mod_v = car_v - 1;
                let mod_pitch = (pitch as i32 + fm_ofs as i32).clamp(0, 32_767) as u16;
                self.write_voice_params(
                    mod_v,
                    mod_hw,
                    mod_pitch,
                    127,
                    0,
                    0,
                    0,
                    st.bend_q8(),
                    0,
                    0,
                    chip,
                );
                chip.write_reg(reg::voice_reg(mod_v, reg::voice::LINK), 0);
                chip.write_reg(reg::voice_reg(car_v, reg::voice::LINK), 1);
            } else {
                chip.write_reg(reg::voice_reg(car_v, reg::voice::LINK), 0);
            }
        } else {
            chip.write_reg(reg::voice_reg(car_v, reg::voice::LINK), 0);
        }

        self.write_voice_params(
            car_v,
            car_hw,
            pitch,
            vol,
            st.cc_pan,
            st.cc_cutoff_ofs,
            st.cc_send,
            st.bend_q8(),
            st.cc_lfo_amp,
            st.cc_lfo_rate,
            chip,
        );
        chip.write_reg(reg::voice_reg(car_v, reg::voice::KEY), 0x80);
    }

    pub fn note_off<C: ChipSink>(&mut self, channel: u8, note: u8, chip: &mut C) {
        let ch = (channel & 0x0F) as usize;
        let Some((start, count)) = self.ranges[ch] else {
            return;
        };
        let fm = self.configs[ch].fm_2op;
        let step = if fm { 2 } else { 1 };
        let slots = count / step;

        for s in 0..slots {
            let car_v = start + s * step + if fm { 1 } else { 0 };
            if self.voice_state[car_v].note == Some(note) {
                self.voice_state[car_v].note = None;
                chip.write_reg(reg::voice_reg(car_v, reg::voice::KEY), 0x00);
                if fm {
                    chip.write_reg(reg::voice_reg(car_v - 1, reg::voice::KEY), 0x00);
                }
            }
        }
    }

    pub fn program_change(&mut self, channel: u8, program: u8) {
        let ch = (channel & 0x0F) as usize;
        self.ch_state[ch].program = program.min(AUDITION_PROGRAM);
    }

    /// Pitch bend in normalized `-1.0..=1.0`, scaled by the channel sensitivity.
    pub fn pitch_bend<C: ChipSink>(&mut self, channel: u8, normalized: f32, chip: &mut C) {
        let ch = (channel & 0x0F) as usize;
        self.ch_state[ch].pitch_bend = normalized.clamp(-1.0, 1.0);
        self.apply_channel_bend(ch, chip);
    }

    fn apply_channel_bend<C: ChipSink>(&self, ch: usize, chip: &mut C) {
        let Some((start, count)) = self.ranges[ch] else {
            return;
        };
        let le = self.ch_state[ch].bend_q8().to_le_bytes();
        for v in start..start + count {
            chip.write_reg(reg::voice_reg(v, reg::voice::BEND_LO), le[0]);
            chip.write_reg(reg::voice_reg(v, reg::voice::BEND_HI), le[1]);
        }
    }

    pub fn control_change<C: ChipSink>(&mut self, channel: u8, cc: u8, value: u8, chip: &mut C) {
        let ch = (channel & 0x0F) as usize;
        let val = value.min(127);
        match cc {
            7 => {
                self.ch_state[ch].cc_volume = val;
                self.apply_channel_volume(ch, chip);
            }
            11 => {
                self.ch_state[ch].cc_expr = val;
                self.apply_channel_volume(ch, chip);
            }
            10 => {
                let pan = (val as i16 - 64).clamp(-64, 63) as i8;
                self.ch_state[ch].cc_pan = pan;
                self.apply_carrier_reg(ch, reg::voice::PAN, pan as u8, chip);
            }
            91 => {
                self.ch_state[ch].cc_send = val;
                self.apply_carrier_reg(ch, reg::voice::SEND, val, chip);
            }
            74 => {
                let ofs = (val as i16 - 64).clamp(-64, 63) as i8;
                self.ch_state[ch].cc_cutoff_ofs = ofs;
                self.apply_carrier_reg(ch, reg::voice::FILTER_OFS, ofs as u8, chip);
            }
            1 => {
                let amp = val as i8;
                self.ch_state[ch].cc_lfo_amp = amp;
                self.apply_carrier_reg(ch, reg::voice::LFO_AMP, amp as u8, chip);
            }
            76 => {
                let rate = (val as i16 - 64).clamp(-64, 63) as i8;
                self.ch_state[ch].cc_lfo_rate = rate;
                self.apply_carrier_reg(ch, reg::voice::LFO_RATE, rate as u8, chip);
            }
            101 => self.ch_state[ch].rpn_msb = val,
            100 => self.ch_state[ch].rpn_lsb = val,
            98 | 99 => {
                self.ch_state[ch].rpn_msb = 127;
                self.ch_state[ch].rpn_lsb = 127;
            }
            6 | 38 if self.ch_state[ch].rpn_msb == 0 && self.ch_state[ch].rpn_lsb == 0 => {
                if cc == 6 {
                    self.ch_state[ch].bend_semitones = val;
                } else {
                    self.ch_state[ch].bend_cents = val.min(99);
                }
                self.apply_channel_bend(ch, chip);
            }
            120 | 123 => {
                // All Sound Off / All Notes Off
                if let Some((start, count)) = self.ranges[ch] {
                    for v in start..start + count {
                        self.voice_state[v].note = None;
                        chip.write_reg(reg::voice_reg(v, reg::voice::KEY), 0x00);
                    }
                }
            }
            _ => {}
        }
    }

    /// Returns true if the given MIDI channel (`0..16`) currently has at least one voice allocated.
    pub fn has_channel_voices(&self, channel: u8) -> bool {
        self.ranges[(channel & 0x0F) as usize].is_some()
    }

    /// Trigger an audition note on voice 15 (or 14->15 for 2-op FM) for a given program (`0..63`
    /// or `AUDITION_PROGRAM`), used as fallback when the target keyboard channel has 0 voices.
    pub fn trigger_audition_note<C: ChipSink>(
        &mut self,
        program: u8,
        note: u8,
        velocity: u8,
        key_on: bool,
        chip: &mut C,
    ) {
        let car_v = NUM_VOICES - 1;
        let mod_v = NUM_VOICES - 2;
        if key_on {
            let (car_hw, mod_hw_opt, fm_ofs) = if program == AUDITION_PROGRAM {
                (
                    self.audition_carrier_hw,
                    self.audition_mod_hw,
                    self.audition_fm_offset,
                )
            } else {
                let slot = program.min(63) as usize;
                (
                    self.slot_carrier_hw[slot],
                    self.slot_mod_hw[slot],
                    self.fm_pitch_offset[slot],
                )
            };
            let pitch = (note as u16) * 256;
            if let Some(mod_hw) = mod_hw_opt {
                let mod_pitch = (pitch as i32 + fm_ofs as i32).clamp(0, 32_767) as u16;
                self.write_voice_params(mod_v, mod_hw, mod_pitch, 127, 0, 0, 0, 0, 0, 0, chip);
                chip.write_reg(reg::voice_reg(mod_v, reg::voice::LINK), 0);
                chip.write_reg(reg::voice_reg(car_v, reg::voice::LINK), 1);
            } else {
                chip.write_reg(reg::voice_reg(car_v, reg::voice::LINK), 0);
            }
            self.write_voice_params(car_v, car_hw, pitch, velocity.min(127), 0, 0, 32, 0, 0, 0, chip);
            chip.write_reg(reg::voice_reg(car_v, reg::voice::KEY), 0x80);
        } else {
            chip.write_reg(reg::voice_reg(car_v, reg::voice::KEY), 0x00);
            chip.write_reg(reg::voice_reg(mod_v, reg::voice::KEY), 0x00);
        }
    }

    /// Trigger a quick preview of a specific patch slot at A4 on voice 15 (or 14->15 for 2-op FM).
    pub fn trigger_preview<C: ChipSink>(&mut self, patch_slot: u8, key_on: bool, chip: &mut C) {
        self.trigger_audition_note(patch_slot.min(63), 69, 110, key_on, chip);
    }

    fn compute_volume(vel: u8, cc_vol: u8, cc_expr: u8) -> u8 {
        let v = ((vel as u32) * (cc_vol as u32) * (cc_expr as u32)) / (127 * 127);
        v.min(127) as u8
    }

    fn apply_channel_volume<C: ChipSink>(&self, ch: usize, chip: &mut C) {
        let Some((start, count)) = self.ranges[ch] else {
            return;
        };
        let fm = self.configs[ch].fm_2op;
        let step = if fm { 2 } else { 1 };
        let st = self.ch_state[ch];
        for s in 0..(count / step) {
            let car_v = start + s * step + if fm { 1 } else { 0 };
            let vel = self.voice_state[car_v].velocity.max(1);
            let vol = Self::compute_volume(vel, st.cc_volume, st.cc_expr);
            chip.write_reg(reg::voice_reg(car_v, reg::voice::VOLUME), vol);
        }
    }

    fn apply_carrier_reg<C: ChipSink>(&self, ch: usize, field: u16, value: u8, chip: &mut C) {
        let Some((start, count)) = self.ranges[ch] else {
            return;
        };
        let fm = self.configs[ch].fm_2op;
        let step = if fm { 2 } else { 1 };
        for s in 0..(count / step) {
            let car_v = start + s * step + if fm { 1 } else { 0 };
            chip.write_reg(reg::voice_reg(car_v, field), value);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn write_voice_params(
        &self,
        v: usize,
        patch: u8,
        pitch: u16,
        volume: u8,
        pan: i8,
        filter_ofs: i8,
        send: u8,
        bend: i16,
        lfo_amp: i8,
        lfo_rate: i8,
        chip: &mut impl ChipSink,
    ) {
        let p_le = pitch.to_le_bytes();
        let b_le = bend.to_le_bytes();
        chip.write_reg(reg::voice_reg(v, reg::voice::PATCH), patch);
        chip.write_reg(reg::voice_reg(v, reg::voice::PITCH_LO), p_le[0]);
        chip.write_reg(reg::voice_reg(v, reg::voice::PITCH_HI), p_le[1]);
        chip.write_reg(reg::voice_reg(v, reg::voice::VOLUME), volume);
        chip.write_reg(reg::voice_reg(v, reg::voice::PAN), pan as u8);
        chip.write_reg(reg::voice_reg(v, reg::voice::FILTER_OFS), filter_ofs as u8);
        chip.write_reg(reg::voice_reg(v, reg::voice::SEND), send);
        chip.write_reg(reg::voice_reg(v, reg::voice::BEND_LO), b_le[0]);
        chip.write_reg(reg::voice_reg(v, reg::voice::BEND_HI), b_le[1]);
        chip.write_reg(reg::voice_reg(v, reg::voice::LFO_AMP), lfo_amp as u8);
        chip.write_reg(reg::voice_reg(v, reg::voice::LFO_RATE), lfo_rate as u8);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsc_synth::SoundChip;

    #[test]
    fn rpn_pitch_bend_sensitivity_is_channel_local() {
        let mut router = MidiRouter::new();
        let mut chip = SoundChip::new();
        router.ranges[0] = Some((0, 2));
        router.ranges[1] = Some((2, 1));
        router.configs[0].fm_2op = false;
        router.configs[1].fm_2op = false;
        let bend = |chip: &SoundChip, voice| {
            i16::from_le_bytes([
                chip.read_reg(reg::voice_reg(voice, reg::voice::BEND_LO)),
                chip.read_reg(reg::voice_reg(voice, reg::voice::BEND_HI)),
            ])
        };

        router.note_on(0, 60, 127, &mut chip);
        router.note_on(1, 60, 127, &mut chip);
        router.pitch_bend(0, 0.5, &mut chip);
        router.pitch_bend(1, 0.5, &mut chip);
        router.control_change(0, 6, 12, &mut chip);
        assert_eq!(bend(&chip, 0), 256);

        for (cc, value) in [(101, 0), (100, 0), (6, 12), (38, 50)] {
            router.control_change(0, cc, value, &mut chip);
        }
        assert_eq!(bend(&chip, 0), 1600);
        assert_eq!(bend(&chip, 2), 256);
        router.note_on(0, 62, 127, &mut chip);
        assert_eq!(bend(&chip, 1), 1600);

        for (cc, value) in [
            (101, 127), (100, 127), (6, 24), (101, 0), (100, 0), (99, 1), (6, 24),
        ] {
            router.control_change(0, cc, value, &mut chip);
        }
        router.pitch_bend(0, -1.0, &mut chip);
        assert_eq!(bend(&chip, 0), -3200);
    }
}
